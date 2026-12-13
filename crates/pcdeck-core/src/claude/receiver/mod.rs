//! Claude Code 훅 수신기 (원장 R-006, MASTERPLAN-R4 R4-T2 — D-2 이름 있는 파이프, 03 IF-01 정정안 C-1).
//!
//! 흐름: Claude Code → `pcdeck-hook.exe`(중계기, 훅마다 새 프로세스) → **이 PC 안의 이름 있는 파이프** → [`Receiver`]
//! (코어의 스레드 하나) → [`wire::decode`] 검사 → [`Sink`](기본 [`DbSink`] = `ingest::ingest_hook` + `hook_rejected` 집계).
//!
//! | 파일 | 책임 |
//! |---|---|
//! | `mod.rs` | 시작·멈춤, 파이프 이름 만들기·`run/hook.pipe` 공지·읽기 |
//! | [`runfiles`] | `run/` 파일 읽기·쓰기(소유자 전용 ACL) — 수신기·토큰 쪽 유일한 파일 열기 지점 |
//! | [`server`] | 겹친 입출력 루프(인스턴스 4, 읽기 기한, 취소) |
//! | [`client`] | 중계기 쪽: 열기·바쁨 30 ms·서버 SID 확인·쓰기 |
//! | [`wire`] | 메시지 형식·허용 키 10개·거부 사유 |
//! | [`sink`] | 속도 제한(초당 50)·거부 1분 집계·DB 쓰기 |
//! | [`sec`] | 사용자 SID·SDDL 보안 기술자·상수 시간 비교·버퍼 지우기 |
//!
//! ## 보안 경계 (D-2)
//! - 파이프 보안 기술자 = SDDL `O:<사용자>D:P(A;;GA;;;<사용자>)` — 현재 사용자 SID 만, 상속 끊음. 다른 사용자는 열지도,
//!   인스턴스를 더 만들지도 못한다. 무결성 표지가 없어 보통(medium)으로 취급 → 낮은 무결성 프로세스는 쓰지 못한다.
//! - `PIPE_REJECT_REMOTE_CLIENTS` — 원격(SMB 경유) 연결 자동 거부. `FILE_FLAG_FIRST_PIPE_INSTANCE` — 같은 이름을 누가 먼저
//!   만들었으면 실패 → 새 난수 이름으로 다시(최대 [`NAME_ATTEMPTS`]번).
//! - 이름 = `\\.\pipe\pcdeck-hook-<난수 16진 16자>`, **시작마다 새로** 만들어 `run/hook.pipe`(비밀 아님)에 덮어쓴다.
//!   코어가 비정상 종료해 파일이 남아도 파이프는 프로세스와 함께 사라지므로 중계기는 `ERROR_FILE_NOT_FOUND` 로 즉시 끝난다.
//! - 중계기는 서버 프로세스의 사용자 SID 가 자기와 같을 때만 쓴다([`client`]). 수신기는 토큰을 상수 시간으로 비교한다.
//! - 한계(03 IF-01 그대로): 같은 사용자 권한의 악성 프로그램은 토큰을 풀 수 있고 인스턴스 4개를 붙잡아 둘 수 있다(같은
//!   신뢰 경계 — 영향은 칩이 틀리거나 늦는 정도, Claude Code 는 막히지 않는다). 같은 사용자의 다른 로그온 세션
//!   (예: 원격 데스크톱 두 번째 세션)도 사용자 SID 가 같아 열 수 있다 — 문서는 로그온 SID 를 권하지만, 그러면 세션마다
//!   다른 Claude Code 가 붙지 못한다. 사용자 SID 를 택했다.
//!
//! ## 공식 문서 대조 (learn.microsoft.com, 2026-11-12 원문 확인 — evidence=16)
//! 1. `CreateNamedPipeW`(namedpipeapi.h): 이름 형식 `\\.\pipe\<이름>`(256자 이하, 대소문자 무시) · `PIPE_ACCESS_INBOUND` =
//!    클라이언트→서버, 클라이언트는 `GENERIC_WRITE` 로 연다 · `FILE_FLAG_FIRST_PIPE_INSTANCE` = 두 번째 생성은
//!    `ERROR_ACCESS_DENIED` · `FILE_FLAG_OVERLAPPED` · `PIPE_TYPE_MESSAGE`+`PIPE_READMODE_MESSAGE`(메시지를 다 못 읽으면
//!    `ERROR_MORE_DATA`) · `PIPE_REJECT_REMOTE_CLIENTS`(0x8) = "Connections from remote clients are automatically
//!    rejected" · 인스턴스 1~255 · 버퍼 크기는 권고 값 · 보안 속성이 NULL 이면 기본 기술자가 **Everyone·anonymous 에 읽기**
//!    를 주므로 반드시 명시한다.
//! 2. Named Pipe Security and Access Rights: 서버 쪽 `CreateNamedPipe` 도 DACL 검사(`FILE_CREATE_PIPE_INSTANCE` 필요),
//!    `FILE_GENERIC_WRITE` 에 인스턴스 생성 권한이 섞여 있음(`FILE_APPEND_DATA` 와 같은 비트) — DACL 에 우리 사용자만
//!    두므로 인스턴스를 더 만들 수 있는 것도 우리 사용자뿐.
//! 3. `ConnectNamedPipe`: 겹친 모드에서 0 + `ERROR_IO_PENDING` 이 정상, 먼저 붙은 클라이언트면 0 + `ERROR_PIPE_CONNECTED`
//!    (이벤트는 켜지지 않음 → 우리가 켠다), 이전 클라이언트가 닫았는데 끊지 않았으면 `ERROR_NO_DATA`.
//! 4. `WaitNamedPipeW`: 인스턴스가 하나도 없으면 시간과 무관하게 즉시 반환, 시간 초과는 `ERROR_SEM_TIMEOUT`, 성공해도
//!    다음 `CreateFile` 이 실패할 수 있음.
//! 5. Named Pipe Client: 모든 인스턴스가 바쁘면 `CreateFile` → `ERROR_PIPE_BUSY` → `WaitNamedPipe`.
//! 6. `CreateFileW`: `SECURITY_SQOS_PRESENT` 와 함께 `SECURITY_IDENTIFICATION` = 서버는 식별 수준까지만 가장. 이미 있는
//!    파일을 열 때는 `lpSecurityDescriptor` 를 무시(토큰 파일 ACL 을 따로 다시 거는 근거).
//! 7. `GetNamedPipeServerProcessId`(winbase.h): 서버 프로세스 번호. 문서 문구는 "handle must be created by the
//!    CreateNamedPipe function" 이지만 클라이언트 핸들에서도 동작함을 실측 시험으로 확인(`claude_receiver.rs`
//!    `client_sees_server_pid_and_same_user`) — 문구와 실측이 다른 점으로 보고.
//! 8. `ConvertStringSecurityDescriptorToSecurityDescriptorW`(sddl.h): `SDDL_REVISION_1`, 결과는 `LocalFree`.
//! 9. Security Descriptor String Format: `D:P` = `SDDL_PROTECTED`. 10. ACE Strings: `GA` = `SDDL_GENERIC_ALL`.
//! 11. Mandatory Integrity Control: "Objects that lack an integrity label are treated as medium".
//! 12. `CryptProtectData`·13. `CryptUnprotectData`·14. `BCryptGenRandom` — [`super::token`] 머리말.
//! 15. `SetNamedSecurityInfoW`(aclapi.h): 성공 = `ERROR_SUCCESS`, DACL 을 바꾸려면 `WRITE_DAC` 또는 소유자.
//! 16. `SetFileSecurityW`(securitybaseapi.h): "This function is obsolete. Use the SetNamedSecurityInfo function instead"
//!     → 쓰지 않는다.
//!
//! 미대조(실측으로만 확인): `GetOverlappedResult`·`CancelIoEx` 의미(이 파일 밖 표준 사용법), 클라이언트가 쓰고 바로 닫아도
//! 서버가 그 메시지를 읽을 수 있음(시험 `accepted_roundtrip_message_after_client_closed`), 끊기와 연결 대기 사이에 붙어서
//! 쓰고 닫은 클라이언트에 `ConnectNamedPipe` 가 `ERROR_NO_DATA` 를 주고 그 메시지를 여전히 읽을 수 있음(시험
//! `concurrent_clients_lose_nothing` — 처음엔 실패로 처리해 인스턴스가 하나씩 죽었다), 선점자가 인스턴스 상한을 채웠을 때
//! 첫 인스턴스 생성이 `ERROR_ACCESS_DENIED` 가 아니라 `ERROR_PIPE_BUSY`(시험 `squatted_name_is_skipped`),
//! `\\127.0.0.1\pipe\…`·`\\localhost\pipe\…` 경로가 원격으로 취급돼 거부됨(시험 `remote_path_is_rejected` — SMB 서버
//! 서비스 상태에 따라 오류 코드가 다를 수 있어 "성공하지 않음" 만 판정).

pub mod client;
pub mod runfiles;
pub mod sec;
pub mod server;
pub mod sink;
pub mod wire;

pub use server::RunStats;
pub use sink::{AppliedHook, DbSink, RateWindow, RejectRow, RejectTally, Sink, SinkErrorLog, SinkFailures};
pub use wire::Reject;

use super::token::{self, TokenError};
use sec::{Owned, SecurityDescriptor};
use std::fmt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows::Win32::System::Threading::{CreateEventW, SetEvent};
use windows::core::HSTRING;

/// 파이프 이름 앞부분.
pub const PIPE_PREFIX: &str = r"\\.\pipe\pcdeck-hook-";
/// 이름 뒤 난수 16진 글자 수.
pub const PIPE_SUFFIX_HEX: usize = 16;
/// 파이프 이름 공지 파일(비밀 아님).
pub const PIPE_FILE: &str = "hook.pipe";
/// 공지 파일 크기 상한.
pub const PIPE_FILE_MAX: u64 = 256;
/// 인스턴스 수(동시 4세션 기준, D-2).
pub const DEFAULT_INSTANCES: u32 = 4;
/// 연결 뒤 메시지를 기다리는 기한(ms).
pub const DEFAULT_READ_DEADLINE_MS: u32 = 500;
/// 이름 선점 시 새 이름으로 다시 시도하는 횟수.
pub const NAME_ATTEMPTS: u32 = 3;

/// `<데이터 폴더>\run`.
pub fn run_dir(data_root: &Path) -> PathBuf {
    data_root.join(token::RUN_DIR)
}

/// 이름 모양 검사: 앞부분 + 16진 소문자 16자, 그 밖의 글자 없음.
pub fn valid_pipe_name(s: &str) -> bool {
    s.strip_prefix(PIPE_PREFIX)
        .is_some_and(|rest| rest.len() == PIPE_SUFFIX_HEX && rest.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

/// 새 난수 이름.
pub fn new_pipe_name() -> Result<String, StartError> {
    let mut r = [0u8; PIPE_SUFFIX_HEX / 2];
    // SAFETY: r 은 유효한 버퍼, 알고리즘 핸들 없음 + 시스템 기본 난수 플래그.
    let status = unsafe { BCryptGenRandom(None, &mut r, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status.is_err() {
        return Err(StartError::Token(TokenError::Random(status.0)));
    }
    let mut s = String::with_capacity(PIPE_PREFIX.len() + PIPE_SUFFIX_HEX);
    s.push_str(PIPE_PREFIX);
    for b in r {
        s.push_str(&format!("{b:02x}"));
    }
    Ok(s)
}

/// `run/hook.pipe` 를 읽는다(중계기). 크기·모양이 맞지 않으면 `None`.
pub fn read_pipe_name(run_dir: &Path) -> Option<String> {
    let bytes = runfiles::read_capped(&run_dir.join(PIPE_FILE), PIPE_FILE_MAX).ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    let name = text.strip_suffix('\n').unwrap_or(text);
    let name = name.strip_suffix('\r').unwrap_or(name);
    valid_pipe_name(name).then(|| name.to_owned())
}

/// `run/hook.pipe` 를 쓴다(덮어씀 — 비밀 아님, 한 번의 짧은 쓰기).
pub fn write_pipe_name(run_dir: &Path, name: &str) -> Result<(), runfiles::FileError> {
    runfiles::write_plain(&run_dir.join(PIPE_FILE), format!("{name}\n").as_bytes())
}

#[derive(Debug)]
pub enum StartError {
    /// `run` 폴더 만들기·공지 파일 쓰기 실패
    Io(std::io::ErrorKind),
    Token(TokenError),
    /// 사용자 SID·보안 기술자·이벤트 준비 실패(Win32 오류)
    Security(u32),
    /// 파이프 만들기 실패(Win32 오류)
    CreatePipe(u32),
    /// 새 이름으로 [`NAME_ATTEMPTS`]번 시도했지만 모두 선점됨
    NameTaken,
    /// 스레드를 만들지 못함
    Thread,
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartError::Io(k) => write!(f, "connection info folder I/O failed ({k:?})"),
            StartError::Token(e) => write!(f, "install token: {e}"),
            StartError::Security(c) => write!(f, "security descriptor setup failed ({c})"),
            StartError::CreatePipe(c) => write!(f, "pipe creation failed ({c})"),
            StartError::NameTaken => f.write_str("pipe name kept being taken"),
            StartError::Thread => f.write_str("could not create the receiver thread"),
        }
    }
}

impl std::error::Error for StartError {}

/// 시작 설정.
#[derive(Clone, Debug)]
pub struct ReceiverConfig {
    /// `<데이터 폴더>\run` (없으면 만든다)
    pub run_dir: PathBuf,
    pub instances: u32,
    pub read_deadline_ms: u32,
    /// 시험 전용: 이 이름을 먼저 시도한다(선점 시험). `None` = 난수.
    pub first_name: Option<String>,
}

impl ReceiverConfig {
    pub fn new(run_dir: PathBuf) -> ReceiverConfig {
        ReceiverConfig {
            run_dir,
            instances: DEFAULT_INSTANCES,
            read_deadline_ms: DEFAULT_READ_DEADLINE_MS,
            first_name: None,
        }
    }
}

/// 시작 결과 보고(진단용 — 값 없음).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartReport {
    /// 토큰 파일을 새로 만들었는가
    pub token_created: bool,
    /// 선점돼 버린 이름 수
    pub names_taken: u32,
}

/// 멈춤 이벤트(커널 개체) — 어느 스레드에서 `SetEvent`·닫기를 해도 된다.
struct StopEvent(Owned);
// SAFETY: 이벤트 커널 개체 핸들은 스레드와 무관하다. 닫기는 Drop 에서 한 번.
unsafe impl Send for StopEvent {}
// SAFETY: 위와 같음 — &StopEvent 로 하는 일은 SetEvent 뿐.
unsafe impl Sync for StopEvent {}

/// 실행 중인 수신기. [`Receiver::stop`] 또는 drop 에서 멈춘다.
pub struct Receiver {
    stop: Option<StopEvent>,
    thread: Option<std::thread::JoinHandle<RunStats>>,
    pipe_name: String,
    report: StartReport,
}

impl Receiver {
    /// 시작: `run` 폴더 → 토큰(없으면 만듦) → 보안 기술자 → 인스턴스 N개(첫 인스턴스는 선점 검사) → `run/hook.pipe` 공지 →
    /// 스레드. 공지는 인스턴스를 만든 **뒤에** 써서, 이름을 읽은 중계기가 늘 살아 있는 파이프를 본다.
    pub fn start(cfg: ReceiverConfig, sink: Box<dyn Sink>) -> Result<Receiver, StartError> {
        std::fs::create_dir_all(&cfg.run_dir).map_err(|e| StartError::Io(e.kind()))?;
        let (token, token_created) = token::load_or_create(&cfg.run_dir).map_err(StartError::Token)?;
        let user = sec::current_user().map_err(StartError::Security)?;
        let sid = user.sid_string().map_err(StartError::Security)?;
        let sd = SecurityDescriptor::from_sddl(&sec::pipe_sddl(&sid)).map_err(StartError::Security)?;
        let sa = sd.attributes();
        let instances = cfg.instances.clamp(1, 255);

        let mut names_taken = 0;
        let mut chosen: Option<(String, HSTRING, Owned)> = None;
        for attempt in 0..NAME_ATTEMPTS {
            let name = match (attempt, &cfg.first_name) {
                (0, Some(n)) => n.clone(),
                _ => new_pipe_name()?,
            };
            let wide = HSTRING::from(name.as_str());
            match server::create_instance(&wide, true, instances, &sa) {
                Ok(h) => {
                    chosen = Some((name, wide, h));
                    break;
                }
                // 문서상 선점 = ERROR_ACCESS_DENIED. 선점자가 인스턴스 상한을 다 채워 두었으면 ERROR_PIPE_BUSY 가 먼저 온다(실측).
                Err(c) if c == ERROR_ACCESS_DENIED.0 || c == ERROR_PIPE_BUSY.0 => names_taken += 1,
                Err(c) => return Err(StartError::CreatePipe(c)),
            }
        }
        let Some((name, wide, first)) = chosen else { return Err(StartError::NameTaken) };
        let mut list = vec![server::Instance::new(first).map_err(StartError::Security)?];
        for _ in 1..instances {
            let h = server::create_instance(&wide, false, instances, &sa).map_err(StartError::CreatePipe)?;
            list.push(server::Instance::new(h).map_err(StartError::Security)?);
        }
        // SAFETY: 이름 없는 수동 재설정 이벤트, 초기 꺼짐.
        let stop = Owned(unsafe { CreateEventW(None, true, false, None) }.map_err(|e| StartError::Security(sec::win32_of(&e)))?);
        write_pipe_name(&cfg.run_dir, &name).map_err(|_| StartError::Io(std::io::ErrorKind::Other))?;

        let lp = server::Loop {
            instances: list,
            stop: stop.0,
            token,
            sink,
            read_deadline_ms: i64::from(cfg.read_deadline_ms),
            now: crate::now_ms,
        };
        let thread = std::thread::Builder::new()
            .name("claude-hook-receiver".into())
            .stack_size(256 * 1024)
            .spawn(move || lp.run())
            .map_err(|_| StartError::Thread)?;
        Ok(Receiver { stop: Some(StopEvent(stop)), thread: Some(thread), pipe_name: name, report: StartReport { token_created, names_taken } })
    }

    /// 지금 쓰는 파이프 이름(비밀 아님).
    pub fn pipe_name(&self) -> &str {
        &self.pipe_name
    }

    pub fn report(&self) -> StartReport {
        self.report
    }

    /// 멈춘다: 멈춤 이벤트를 켜고 스레드가 걸린 입출력을 정리하고 끝날 때까지 기다린다.
    pub fn stop(mut self) -> Option<RunStats> {
        self.shutdown()
    }

    fn shutdown(&mut self) -> Option<RunStats> {
        if let Some(stop) = &self.stop {
            // SAFETY: 살아 있는 이벤트 핸들.
            unsafe {
                let _ = SetEvent(stop.0.0);
            }
        }
        let stats = self.thread.take().and_then(|t| t.join().ok());
        self.stop.take();
        stats
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.shutdown();
    }
}
