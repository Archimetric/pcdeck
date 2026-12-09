//! 파이프 서버 루프 — 스레드 하나가 겹친 입출력(overlapped)으로 인스턴스 N개(기본 4)를 돌린다.
//!
//! 인스턴스 하나의 수명: 연결 대기(`ConnectNamedPipe`) → 메시지 하나 읽기(`ReadFile`, 상한 8 KiB) → 검사·전달 →
//! 끊기(`DisconnectNamedPipe`) → 다시 연결 대기. 응답은 보내지 않는다(중계기는 쓰고 바로 끝난다 — 지연 최소).
//!
//! - 연결만 하고 쓰지 않는 클라이언트는 읽기 기한(`read_deadline_ms`, 기본 500 ms)이 지나면 `CancelIoEx` 로 끊는다 —
//!   인스턴스가 영영 묶이지 않는다.
//! - 메시지가 버퍼(8 KiB)보다 크면 `ERROR_MORE_DATA`(메시지 모드 문서) → 나머지를 읽지 않고 413 거부.
//! - 멈춤: 멈춤 이벤트가 켜지면 루프를 나와 걸린 입출력을 모두 취소·완료 대기한 뒤 핸들을 닫는다(OVERLAPPED 가 풀린 뒤
//!   커널이 쓰지 않게).
//!
//! 공식 문서 대조는 [`super`] 머리말.

use super::sec::{Owned, wipe, win32_of};
use super::sink::{RateWindow, Sink};
use super::wire::{self, MAX_MESSAGE, Reject};
use super::super::token::InstallToken;
use windows::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_MORE_DATA, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_INBOUND, ReadFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_MESSAGE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects};
use windows::core::HSTRING;

/// 서버 입력 버퍼 크기(권고 값 — 문서: 실제 크기는 시스템이 맞춘다). 메시지 상한의 2배.
const IN_BUFFER: u32 = 2 * MAX_MESSAGE as u32;
/// `WaitNamedPipeW(NMPWAIT_USE_DEFAULT_WAIT)` 용 기본 대기(ms). 중계기는 늘 명시 값(30 ms)을 준다.
const DEFAULT_TIMEOUT_MS: u32 = 30;
/// 기한이 없어도 이만큼마다 깨어 집계를 쓴다.
const TICK_MS: i64 = 1_000;

/// 인스턴스 하나를 만든다. `first` = 이 이름의 첫 인스턴스(`FILE_FLAG_FIRST_PIPE_INSTANCE` — 같은 이름을 다른 프로세스가
/// 먼저 만들었으면 `ERROR_ACCESS_DENIED` 로 실패한다).
pub(super) fn create_instance(name: &HSTRING, first: bool, max: u32, sa: &SECURITY_ATTRIBUTES) -> Result<Owned, u32> {
    let mut open = PIPE_ACCESS_INBOUND | FILE_FLAG_OVERLAPPED;
    if first {
        open |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let mode = PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    // SAFETY: name 은 NUL 로 끝나는 UTF-16, sa 는 호출 동안 살아 있는 보안 기술자를 가리킨다.
    let h = unsafe { CreateNamedPipeW(name, open, mode, max, 0, IN_BUFFER, DEFAULT_TIMEOUT_MS, Some(sa)) };
    if h == INVALID_HANDLE_VALUE || h.is_invalid() {
        return Err(win32_of(&windows::core::Error::from_thread()));
    }
    Ok(Owned(h))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// 연결 대기 중(`pending` = 겹친 입출력이 걸려 있음)
    Connecting { pending: bool },
    /// 메시지 읽는 중
    Reading { deadline_ms: i64 },
    /// 다시 연결하지 못함(이벤트는 꺼진 채 — 기다림에서 깨지 않는다)
    Dead,
}

/// 인스턴스. `OVERLAPPED` 의 주소가 입출력 동안 바뀌면 안 되므로 `Box` 로만 둔다.
pub(super) struct Instance {
    pipe: Owned,
    event: Owned,
    ov: OVERLAPPED,
    buf: Box<[u8]>,
    state: State,
}

impl Instance {
    pub(super) fn new(pipe: Owned) -> Result<Box<Instance>, u32> {
        // SAFETY: 이름 없는 수동 재설정 이벤트, 초기 꺼짐.
        let event = unsafe { CreateEventW(None, true, false, None) }.map_err(|e| win32_of(&e))?;
        Ok(Box::new(Instance {
            pipe,
            event: Owned(event),
            ov: OVERLAPPED::default(),
            buf: vec![0u8; MAX_MESSAGE].into_boxed_slice(),
            state: State::Dead,
        }))
    }

    fn pending(&self) -> bool {
        matches!(self.state, State::Connecting { pending: true } | State::Reading { .. })
    }

    /// 연결 대기를 건다.
    fn connect(&mut self) -> Result<(), u32> {
        self.ov = OVERLAPPED { hEvent: self.event.0, ..Default::default() };
        // SAFETY: 이벤트 핸들은 유효하다.
        unsafe { ResetEvent(self.event.0) }.map_err(|e| win32_of(&e))?;
        // SAFETY: pipe 는 겹친 입출력 모드 서버 핸들, ov 는 Box 안에 있어 입출력 동안 주소가 고정된다.
        match unsafe { ConnectNamedPipe(self.pipe.0, Some(&mut self.ov)) } {
            Ok(()) => {
                // 겹친 모드에서는 0 을 돌려주는 것이 정상이라 여기 오면 이미 연결된 것으로 본다.
                self.state = State::Connecting { pending: false };
                // SAFETY: 이벤트 핸들은 유효하다.
                unsafe { SetEvent(self.event.0) }.map_err(|e| win32_of(&e))?;
                Ok(())
            }
            Err(e) => match win32_of(&e) {
                c if c == ERROR_IO_PENDING.0 => {
                    self.state = State::Connecting { pending: true };
                    Ok(())
                }
                c if c == ERROR_PIPE_CONNECTED.0 || c == ERROR_NO_DATA.0 => {
                    // 문서: 함수를 부르기 전에 클라이언트가 붙었으면 0 + ERROR_PIPE_CONNECTED — 이벤트는 켜지지 않는다.
                    // ERROR_NO_DATA = 그 클라이언트가 이미 닫음(끊기와 연결 대기 사이에 붙어서 쓰고 닫은 중계기). 쓴 메시지는
                    // 버퍼에 남아 있을 수 있으므로 연결된 것으로 보고 읽는다 — 이것을 실패로 두면 인스턴스가 하나씩 죽는다
                    // (병렬 부하 시험에서 실측).
                    self.state = State::Connecting { pending: false };
                    // SAFETY: 이벤트 핸들은 유효하다.
                    unsafe { SetEvent(self.event.0) }.map_err(|e| win32_of(&e))?;
                    Ok(())
                }
                c => {
                    self.state = State::Dead;
                    Err(c)
                }
            },
        }
    }

    /// 읽기를 건다. 반환 = 즉시 처리할 결과가 있으면 그 결과.
    fn read(&mut self, deadline_ms: i64) -> Option<ReadOutcome> {
        self.ov = OVERLAPPED { hEvent: self.event.0, ..Default::default() };
        // SAFETY: 이벤트 핸들은 유효하다.
        if unsafe { ResetEvent(self.event.0) }.is_err() {
            return Some(ReadOutcome::Failed);
        }
        // SAFETY: buf·ov 는 Box 안에 있어 입출력 동안 주소가 고정된다. 바이트 수는 겹친 입출력이라 받지 않는다.
        match unsafe { ReadFile(self.pipe.0, Some(&mut self.buf), None, Some(&mut self.ov)) } {
            // 동기 완료여도 겹친 핸들에서는 이벤트가 켜지고 결과는 GetOverlappedResult 로 읽는다.
            Ok(()) => {
                self.state = State::Reading { deadline_ms };
                None
            }
            Err(e) => match win32_of(&e) {
                c if c == ERROR_IO_PENDING.0 => {
                    self.state = State::Reading { deadline_ms };
                    None
                }
                c if c == ERROR_MORE_DATA.0 => Some(ReadOutcome::TooLarge),
                c if c == ERROR_BROKEN_PIPE.0 => Some(ReadOutcome::Gone),
                _ => Some(ReadOutcome::Failed),
            },
        }
    }

    /// 걸린 입출력의 결과.
    fn overlapped_result(&mut self, wait: bool) -> Result<u32, u32> {
        let mut n = 0u32;
        // SAFETY: ov 는 이 핸들에 건 입출력의 OVERLAPPED, n 은 지역 변수.
        match unsafe { GetOverlappedResult(self.pipe.0, &self.ov, &mut n, wait) } {
            Ok(()) => Ok(n),
            Err(e) => Err(win32_of(&e)),
        }
    }

    /// 걸린 입출력을 취소하고 끝날 때까지 기다린다.
    fn cancel(&mut self) {
        if self.pending() {
            // SAFETY: ov 는 이 핸들에 건 입출력. 이미 끝났으면 실패(무시).
            unsafe {
                let _ = CancelIoEx(self.pipe.0, Some(&self.ov));
            }
            let _ = self.overlapped_result(true);
        }
    }

    /// 끊고 다시 연결 대기.
    fn recycle(&mut self) -> Result<(), u32> {
        // SAFETY: pipe 는 서버 핸들. 연결이 없으면 실패(무시).
        unsafe {
            let _ = DisconnectNamedPipe(self.pipe.0);
        }
        self.connect()
    }
}

enum ReadOutcome {
    Message(usize),
    TooLarge,
    Gone,
    Failed,
}

/// 실행 통계(진단용 — 값·본문 없음).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunStats {
    pub accepted: u64,
    pub rejected: u64,
    /// 읽기 기한이 지나 끊은 연결
    pub timed_out: u64,
    /// 다시 연결 대기에 실패해 쉬게 된 인스턴스(횟수)
    pub dead_instances: u64,
    /// 쉬던 인스턴스를 1초 틱에서 되살린 횟수
    pub revived: u64,
    /// 기다리기(WaitForMultipleObjects) 실패로 루프를 끝냄
    pub wait_failed: bool,
}

pub(super) struct Loop {
    pub instances: Vec<Box<Instance>>,
    pub stop: HANDLE,
    pub token: InstallToken,
    pub sink: Box<dyn Sink>,
    pub read_deadline_ms: i64,
    pub now: fn() -> i64,
}

// SAFETY: HANDLE 들은 이 루프 스레드만 쓴다(멈춤 이벤트는 커널 개체라 다른 스레드의 SetEvent 와 함께 써도 된다).
// OVERLAPPED 는 Box 안에서 주소가 고정된 채 이 스레드로 옮겨진 뒤에만 입출력에 쓰인다.
unsafe impl Send for Loop {}

impl Loop {
    pub(super) fn run(mut self) -> RunStats {
        let mut stats = RunStats::default();
        let mut rate = RateWindow::default();
        for inst in &mut self.instances {
            if inst.connect().is_err() {
                stats.dead_instances += 1;
            }
        }
        let mut last_tick = (self.now)();
        loop {
            let now = (self.now)();
            let mut timeout = TICK_MS;
            for inst in &self.instances {
                if let State::Reading { deadline_ms } = inst.state {
                    timeout = timeout.min(deadline_ms - now);
                }
            }
            let timeout = timeout.clamp(0, TICK_MS) as u32;
            let mut handles = Vec::with_capacity(self.instances.len() + 1);
            handles.push(self.stop);
            handles.extend(self.instances.iter().map(|i| i.event.0));
            // SAFETY: 모든 핸들은 살아 있는 이벤트(멈춤 + 인스턴스별).
            let r = unsafe { WaitForMultipleObjects(&handles, false, timeout) };
            if r == WAIT_OBJECT_0 {
                break;
            }
            let idx = r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
            if r != WAIT_TIMEOUT {
                if idx == 0 || idx > self.instances.len() {
                    stats.wait_failed = true;
                    break;
                }
                self.on_signal(idx - 1, &mut rate, &mut stats);
            }
            let now = (self.now)();
            for inst in &mut self.instances {
                if let State::Reading { deadline_ms } = inst.state
                    && deadline_ms <= now
                {
                    inst.cancel();
                    stats.timed_out += 1;
                    if inst.recycle().is_err() {
                        stats.dead_instances += 1;
                    }
                }
            }
            if now - last_tick >= TICK_MS {
                // 쉬게 된 인스턴스는 1초마다 다시 연결 대기를 걸어 본다 — 영구 고장(래치)으로 두지 않는다.
                for inst in &mut self.instances {
                    if inst.state == State::Dead && inst.recycle().is_ok() {
                        stats.revived += 1;
                    }
                }
                self.sink.tick(now);
                last_tick = now;
            }
        }
        for inst in &mut self.instances {
            inst.cancel();
        }
        self.sink.stopped((self.now)());
        stats
    }

    fn on_signal(&mut self, i: usize, rate: &mut RateWindow, stats: &mut RunStats) {
        let deadline = (self.now)() + self.read_deadline_ms;
        let Some(inst) = self.instances.get_mut(i) else { return };
        let outcome = match inst.state {
            State::Connecting { pending } => {
                if pending && inst.overlapped_result(false).is_err() {
                    if inst.recycle().is_err() {
                        stats.dead_instances += 1;
                    }
                    return;
                }
                match inst.read(deadline) {
                    None => return,
                    Some(o) => o,
                }
            }
            State::Reading { .. } => match inst.overlapped_result(false) {
                Ok(n) => ReadOutcome::Message(n as usize),
                Err(c) if c == ERROR_MORE_DATA.0 => ReadOutcome::TooLarge,
                Err(c) if c == ERROR_BROKEN_PIPE.0 => ReadOutcome::Gone,
                Err(_) => ReadOutcome::Failed,
            },
            State::Dead => {
                // 켜진 채 남은 이벤트가 기다리기를 헛돌게 하지 않도록 끈다(되살리기는 1초 틱).
                // SAFETY: 이벤트 핸들은 유효하다.
                unsafe {
                    let _ = ResetEvent(inst.event.0);
                }
                return;
            }
        };
        inst.state = State::Connecting { pending: false };
        let now = (self.now)();
        match outcome {
            ReadOutcome::Message(n) => {
                let n = n.min(inst.buf.len());
                let verdict = if !rate.admit(now) {
                    Err(Reject::RateLimited)
                } else {
                    inst.buf.get(..n).map_or(Err(Reject::TooLarge), |b| wire::decode(b, &self.token))
                };
                if let Some(b) = inst.buf.get_mut(..n) {
                    wipe(b);
                }
                match verdict {
                    Ok(sig) => {
                        stats.accepted += 1;
                        self.sink.accepted(sig, now);
                    }
                    Err(why) => {
                        stats.rejected += 1;
                        self.sink.rejected(why, now);
                    }
                }
            }
            ReadOutcome::TooLarge => {
                stats.rejected += 1;
                let why = if rate.admit(now) { Reject::TooLarge } else { Reject::RateLimited };
                wipe(&mut inst.buf);
                self.sink.rejected(why, now);
            }
            ReadOutcome::Gone | ReadOutcome::Failed => {}
        }
        if inst.recycle().is_err() {
            stats.dead_instances += 1;
        }
    }
}
