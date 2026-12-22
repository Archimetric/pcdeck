//! 작업 모드 엔진의 작업 스레드 — 엔진 호출은 **화면 스레드 밖**에서 한다(닫기마다 최대 8초 대기, 보호 판정의 카메라
//! 확인 최대 1초).
//!
//! ## 구조
//! - 엔진 하나(`Engine::production`, 화면·수집기와 **별도 DB 연결**)를 `Arc` 로 두 스레드가 나눠 쓴다. 엔진은 자기
//!   잠금(`gate`→`db`)으로 동시 호출을 다룬다(core `modes/engine.rs` 머리말).
//!   - 느린 줄(`pcdeck-mode-slow`): 적용·되돌리기·그대로 두기·완료로 표시·다시 실행·시작 시 복구 — 한 번에 하나씩.
//!   - 빠른 줄(`pcdeck-mode-quick`): 목록·후보·저장·삭제·미리보기·기록·복구 목록·카운트다운 취소 — 적용이 몇 초
//!     걸리는 동안에도 대시보드 목록·미리보기가 막히지 않게.
//! - 요청마다 번호를 붙이고, 응답 콜백은 **화면 스레드의 표**(`PENDING`, thread_local)에 둔다 — 콜백이 `Send` 일
//!   필요가 없다(대시보드는 웹뷰 개체를 잡은 콜백을 넘길 수 있다).
//! - 작업 스레드는 결과를 공유 큐에 넣고 주 창에 `WM_APP_MODE` 를 게시한다. 주 창이 [`on_done`] 으로 큐를 비우며
//!   콜백을 **앱 상태를 빌리지 않은 채로** 부른다.
//! - 엔진이 없으면(안전 모드·DB 를 못 엶) 요청은 곧바로 오류 응답(같은 게시 경로 — 언제나 비동기).
//!
//! ## 일괄 최적화 (R2c-T3a)
//! - `optimize.*`(IF-09)도 같은 두 줄을 탄다: `optimize.apply`(① 은 "10초 뒤" 값을 기다려 10초 이상, ② 는 닫기 대기)와
//!   `optimize.baseline_apply`(닫기 + ①, R-048)는 느린 줄, 나머지(미리보기·목록·저장·기록)는 빠른 줄. 처리는 core `modes::optimize::handler::handle` 한 곳 — 실행 함수를
//!   직접 부르지 않는다(core 시험 `only_the_screen_command_handler_calls_the_optimize_apply_functions`).
//! - ① 의 5분 뒤 값(F-18.7·D-3)은 **느린 줄의 한 번짜리 예약**([`schedule_trim_recheck`])이다. 새 스레드·타이머를
//!   만들지 않는다: 느린 줄이 예약 목록을 들고 `recv_timeout` 으로 가장 이른 시각까지 기다린다(상주 메모리 —
//!   MASTERPLAN §5). 종료하면 예약은 버린다 → core 가 그 실행을 `Missed`(NULL) 로 둔다(시작 시 메우지 않음).
//!
//! ## 시험 전용 중단 주입 (AC-08 실앱 경로)
//! 시험 모드에서만 엔진에 중단 훅을 단다. 제어 명령 `mode crashat <지점>`(예: `AfterActionRecorded(2)`)을 걸면 엔진이
//! 그 경계에 닿는 순간 **이 프로세스 자신이** 종료 코드 [`TEST_MODE_CRASH_EXIT_CODE`] 로 끝난다(정상 종료 표식을 남기지
//! 않음 = 비정상 종료). `--test-crash` 와 같은 방식이며 다른 프로세스를 끊는 호출이 아니다. 운영 모드에는 훅이 없다.

use crate::app;
use pcdeck_core::db::Database;
use pcdeck_core::error::{CoreError, ErrorCode};
use pcdeck_core::home::{DataHome, RunMode};
use pcdeck_core::ipc::modes::{ModeCommand, ModePayload};
use pcdeck_core::ipc::optimize::{OptimizeCommand, OptimizePayload};
use pcdeck_core::modes::engine::TrimRecheck;
use pcdeck_core::modes::fault::FaultPoint;
use pcdeck_core::modes::optimize::handler as optimize_handler;
use pcdeck_core::modes::{Engine, TriggerSource, handler};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// 시험 전용 중단 주입으로 끝날 때의 종료 코드(`--test-crash` 86 과 구분).
pub const TEST_MODE_CRASH_EXIT_CODE: i32 = 87;
/// 종료할 때 진행 중인 적용·되돌리기를 기다리는 최대 시간(넘으면 기다리지 않는다 — 다음 시작의 복구가 마무리).
const QUIT_WAIT: Duration = Duration::from_secs(10);

pub type ModeResult = Result<ModePayload, CoreError>;
pub type OptimizeResult = Result<OptimizePayload, CoreError>;
pub type RecheckResult = Result<TrimRecheck, CoreError>;
/// 응답 콜백 — 화면 스레드에서, 앱 상태를 빌리지 않은 채로 불린다.
pub type Reply = Box<dyn FnOnce(ModeResult)>;
pub type OptimizeReply = Box<dyn FnOnce(OptimizeResult)>;
pub type RecheckReply = Box<dyn FnOnce(RecheckResult)>;

/// 작업 한 건.
#[derive(Clone, Debug)]
pub enum Job {
    Command(ModeCommand),
    /// 막대 카운트다운의 자동 적용·[취소] (R7 S4 — S3 넘김): 사건 출처(`trigger::auto_source` — 예약이면 `Schedule`, 그 밖 `Auto`)를
    /// 실어 코어 `handler::handle_with_auto_source` 로 — 예약 자동 적용·취소가 `trigger_source=schedule` 로 기록된다
    CountdownCommand(ModeCommand, TriggerSource),
    /// 시작 시 한 번 (F-02.13) — 응답은 `ModePayload::Recovery`
    Recover,
    /// 설정이 바뀐 뒤 `protected_extra_json` 적용 확인 (IF-08, `Engine::ack_settings`) — 응답 없음, 기록만
    AckSettings,
    /// 일괄 최적화 IF-09 `optimize.*` (R2c-T3a) — 응답은 `OptimizePayload`
    Optimize(OptimizeCommand),
    /// 일괄 최적화 ① 의 5분 뒤 값 — 느린 줄이 `due_at_ms` 까지 미뤄 두었다가 한 번 부른다(머리말 "일괄 최적화")
    TrimRecheck { run_id: i64, due_at_ms: i64 },
}

impl Job {
    fn slow(&self) -> bool {
        match self {
            Job::Recover | Job::TrimRecheck { .. } => true,
            Job::AckSettings => false,
            Job::Optimize(c) => matches!(c, OptimizeCommand::Apply { .. } | OptimizeCommand::BaselineApply { .. }),
            Job::Command(c) | Job::CountdownCommand(c, _) => matches!(
                c,
                ModeCommand::Apply { .. }
                    | ModeCommand::Revert { .. }
                    | ModeCommand::Keep { .. }
                    | ModeCommand::MarkDone { .. }
                    | ModeCommand::Relaunch { .. }
            ),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Job::Recover => "recover",
            Job::AckSettings => "ack_settings",
            Job::Command(c) | Job::CountdownCommand(c, _) => c.name(),
            Job::Optimize(c) => c.name(),
            Job::TrimRecheck { .. } => "optimize.trim_recheck",
        }
    }

    fn kind(&self) -> OutKind {
        match self {
            Job::Optimize(_) => OutKind::Optimize,
            Job::TrimRecheck { .. } => OutKind::Recheck,
            _ => OutKind::Mode,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutKind {
    Mode,
    Optimize,
    Recheck,
}

/// 작업 결과 (종류별).
enum Out {
    Mode(ModeResult),
    Optimize(OptimizeResult),
    Recheck(RecheckResult),
}

impl Out {
    fn err(kind: OutKind, e: CoreError) -> Out {
        match kind {
            OutKind::Mode => Out::Mode(Err(e)),
            OutKind::Optimize => Out::Optimize(Err(e)),
            OutKind::Recheck => Out::Recheck(Err(e)),
        }
    }

    fn error(&self) -> Option<&CoreError> {
        match self {
            Out::Mode(r) => r.as_ref().err(),
            Out::Optimize(r) => r.as_ref().err(),
            Out::Recheck(r) => r.as_ref().err(),
        }
    }
}

/// 응답 콜백 (종류별).
enum Callback {
    Mode(Reply),
    Optimize(OptimizeReply),
    Recheck(RecheckReply),
}

struct Done {
    seq: u64,
    name: &'static str,
    result: Out,
    elapsed_ms: u128,
}

struct Lanes {
    quick: Sender<(u64, Job)>,
    slow: Sender<(u64, Job)>,
    slow_busy: Arc<AtomicBool>,
    joins: Vec<JoinHandle<()>>,
}

thread_local! {
    static LANES: RefCell<Option<Lanes>> = const { RefCell::new(None) };
    static PENDING: RefCell<HashMap<u64, Callback>> = RefCell::new(HashMap::new());
    static SEQ: RefCell<u64> = const { RefCell::new(0) };
    /// 엔진 없이 곧바로 끝난 요청(같은 게시 경로로 돌려준다)
    static LOCAL_DONE: RefCell<VecDeque<Done>> = const { RefCell::new(VecDeque::new()) };
    static UNAVAILABLE: RefCell<Option<Unavail>> = const { RefCell::new(None) };
}

static DONE: Mutex<VecDeque<Done>> = Mutex::new(VecDeque::new());
static CRASH_AT: Mutex<Option<String>> = Mutex::new(None);
static STOPPING: AtomicBool = AtomicBool::new(false);
/// `WM_APP_MODE` (주 창 메시지 번호 — `start` 가 넣는다)
static DONE_MSG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn post_done() {
    unsafe {
        let _ = PostMessageW(Some(app::main_hwnd()), DONE_MSG.load(Ordering::SeqCst), WPARAM(0), LPARAM(0));
    }
}

fn crash_hook(p: FaultPoint) -> bool {
    let want = lock(&CRASH_AT).clone();
    if want.as_deref() == Some(format!("{p:?}").as_str()) {
        app::log(&format!("mode-test-crash at={p:?} exit_code={TEST_MODE_CRASH_EXIT_CODE} (test only - leaves the running marker)"));
        std::process::exit(TEST_MODE_CRASH_EXIT_CODE);
    }
    false
}

/// 시험 전용: 중단 지점 설정 (`None` = 끔).
pub fn set_crash_at(point: Option<String>) {
    *lock(&CRASH_AT) = point;
}

/// 예약된 ① 의 5분 뒤 값 (느린 줄 안에서만 쓴다): (부를 시각 ms, 요청 번호, 실행 번호).
type Scheduled = (i64, u64, i64);

/// 다음 예약까지 기다릴 시간 (예약이 없으면 None = 요청이 올 때까지).
fn next_wait(scheduled: &[Scheduled], now_ms: i64) -> Option<Duration> {
    scheduled.iter().map(|s| s.0).min().map(|due| Duration::from_millis((due - now_ms).max(0) as u64))
}

/// 때가 된 예약을 꺼낸다(나머지는 남긴다).
fn take_due(scheduled: &mut Vec<Scheduled>, now_ms: i64) -> Vec<Scheduled> {
    let (due, later): (Vec<_>, Vec<_>) = scheduled.drain(..).partition(|s| s.0 <= now_ms);
    *scheduled = later;
    due
}

fn run_job(engine: &Engine, job: &Job) -> Out {
    match job {
        Job::AckSettings => Out::Mode(Ok(ModePayload::Recovery(Vec::new()))), // 부르지 않음(아래 분기)
        Job::Recover => Out::Mode(engine.recover().map(ModePayload::Recovery).map_err(|e| e.to_core_error())),
        Job::Command(c) => Out::Mode(handler::handle(engine, c.clone())),
        Job::CountdownCommand(c, src) => Out::Mode(handler::handle_with_auto_source(engine, c.clone(), *src)),
        Job::Optimize(c) => Out::Optimize(optimize_handler::handle(engine, c.clone())),
        Job::TrimRecheck { run_id, .. } => {
            Out::Recheck(engine.optimize_trim_recheck(*run_id, pcdeck_core::now_ms()).map_err(|e| e.to_core_error()))
        }
    }
}

fn finish(seq: u64, name: &'static str, result: Out, started: Instant) {
    lock(&DONE).push_back(Done { seq, name, result, elapsed_ms: started.elapsed().as_millis() });
    post_done();
}

fn spawn_lane(name: &str, engine: Arc<Engine>, busy: Option<Arc<AtomicBool>>) -> std::io::Result<(Sender<(u64, Job)>, JoinHandle<()>)> {
    let (tx, rx) = channel::<(u64, Job)>();
    let join = std::thread::Builder::new().name(name.to_owned()).spawn(move || {
        let mut scheduled: Vec<Scheduled> = Vec::new();
        loop {
            // 1. 때가 된 ① 의 5분 뒤 값 (느린 줄만 예약을 갖는다)
            for (due, seq, run_id) in take_due(&mut scheduled, pcdeck_core::now_ms()) {
                if STOPPING.load(Ordering::SeqCst) {
                    return;
                }
                let started = Instant::now();
                let out = run_job(&engine, &Job::TrimRecheck { run_id, due_at_ms: due });
                if let Out::Recheck(Ok(TrimRecheck::NotDue { due_at_ms })) = out {
                    // 시계가 앞서 있었다 — 그 시각으로 다시 미룬다(한 번짜리 예약은 그대로 하나)
                    scheduled.push((due_at_ms, seq, run_id));
                    continue;
                }
                finish(seq, "optimize.trim_recheck", out, started);
            }
            // 2. 다음 요청 (예약이 있으면 그 시각까지만 기다린다)
            let got = match next_wait(&scheduled, pcdeck_core::now_ms()) {
                Some(wait) => match rx.recv_timeout(wait) {
                    Ok(x) => Some(x),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                },
                None => match rx.recv() {
                    Ok(x) => Some(x),
                    Err(_) => break,
                },
            };
            let Some((seq, job)) = got else { continue };
            if STOPPING.load(Ordering::SeqCst) {
                break; // 종료 중 — 줄에 남은 요청은 시작하지 않는다(예약도 버린다 → core 가 Missed 로 둔다)
            }
            if let Job::TrimRecheck { run_id, due_at_ms } = job {
                app::log(&format!("optimize-recheck-scheduled seq={seq} run={run_id} due_at_ms={due_at_ms} lane={}", std::thread::current().name().unwrap_or("")));
                scheduled.push((due_at_ms, seq, run_id));
                continue;
            }
            let started = Instant::now();
            if matches!(job, Job::AckSettings) {
                // IF-08: 응답을 기다리는 사람이 없다 — 결과는 기록만
                let r = engine.ack_settings();
                app::log(&format!("mode-engine-ack-settings result={r:?} elapsed_ms={}", started.elapsed().as_millis()));
                continue;
            }
            if let Some(b) = &busy {
                b.store(true, Ordering::SeqCst);
            }
            let result = run_job(&engine, &job);
            if let Some(b) = &busy {
                b.store(false, Ordering::SeqCst);
            }
            finish(seq, job.name(), result, started);
        }
    })?;
    Ok((tx, join))
}

/// 응답 게시에 쓸 주 창 메시지 번호(`WM_APP_MODE`)를 넣는다. **엔진을 만들지 않는 경우(안전 모드)에도** 불러야 한다 —
/// 엔진 없이 곧바로 끝난 요청(`LOCAL_REFUSED`)도 같은 메시지로 돌려주기 때문이다(R2-T3c: 이것이 빠져 안전 모드의
/// 대시보드 적용·되돌리기 요청이 응답 없이 사라졌다 — 메시지 0 = WM_NULL 로 게시됨).
pub fn set_done_msg(done_msg: u32) {
    DONE_MSG.store(done_msg, Ordering::SeqCst);
}

/// 엔진·작업 스레드 시작. 실패하면 이유를 남기고 모드 기능 없이 계속(막대는 그대로). 반환 = 시작했는가.
pub fn start(home: &DataHome, done_msg: u32) -> bool {
    set_done_msg(done_msg);
    let db = match Database::open(home, pcdeck_core::APP_VERSION, pcdeck_core::now_ms()) {
        Ok(d) => d,
        Err(e) => {
            app::log(&format!("mode-engine-db-open-failed err={e}"));
            set_unavailable(Some(Unavail::DataOpenFailed));
            return false;
        }
    };
    let mut engine = Engine::production(db);
    if home.mode() == RunMode::Test {
        engine = engine.with_fault_hook(Box::new(crash_hook));
    }
    let engine = Arc::new(engine);
    // 대시보드(R2-T3b)도 같은 엔진을 쓴다 — 복구 대기·진행 중 실행(엔진 안의 gate)이 패널과 대시보드에서 같게 보이도록.
    crate::dashboard::set_mode_engine(engine.clone());
    let slow_busy = Arc::new(AtomicBool::new(false));
    let lanes = spawn_lane("pcdeck-mode-quick", engine.clone(), None)
        .and_then(|q| spawn_lane("pcdeck-mode-slow", engine, Some(slow_busy.clone())).map(|s| (q, s)));
    match lanes {
        Ok(((quick, jq), (slow, js))) => {
            LANES.with(|l| *l.borrow_mut() = Some(Lanes { quick, slow, slow_busy, joins: vec![jq, js] }));
            set_unavailable(None);
            app::log("mode-engine started (worker threads: quick and slow, separate DB connections)");
            true
        }
        Err(e) => {
            app::log(&format!("mode-engine-thread-failed err={e}"));
            set_unavailable(Some(Unavail::ThreadFailed));
            false
        }
    }
}

pub fn set_unavailable(why: Option<Unavail>) {
    UNAVAILABLE.with(|u| *u.borrow_mut() = why);
}

/// 엔진을 못 쓰는 이유 (None = 쓸 수 있음).
pub fn unavailable() -> Option<Unavail> {
    UNAVAILABLE.with(|u| *u.borrow())
}

/// 엔진을 못 쓰는 이유 — 글자가 아니라 이유 값으로 들고 있다가 보일 때 지금 언어로 푼다(언어가 바뀌어도 맞다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unavail {
    SafeMode,
    DataOpenFailed,
    ThreadFailed,
    Stopped,
    Quitting,
}

impl Unavail {
    pub fn key(self) -> &'static str {
        match self {
            Unavail::SafeMode => "native.modes.unavail.safe_mode",
            Unavail::DataOpenFailed => "native.modes.unavail.data",
            Unavail::ThreadFailed => "native.modes.unavail.thread",
            Unavail::Stopped => "native.modes.unavail.stopped",
            Unavail::Quitting => "native.modes.unavail.quitting",
        }
    }

    /// 지금 언어의 글자.
    pub fn text(self) -> &'static str {
        crate::ui_text::text(self.key())
    }
}

/// 요청 한 건. **화면 스레드에서만.** 응답은 언제나 나중에(`WM_APP_MODE`) — 부르는 쪽이 앱 상태를 빌린 중이어도 된다.
/// `optimize.*`·5분 뒤 값은 [`submit_optimize`]·[`schedule_trim_recheck`] (응답 모양이 다르다).
pub fn submit(job: Job, reply: Reply) {
    debug_assert_eq!(job.kind(), OutKind::Mode, "optimize jobs go through submit_optimize / schedule_trim_recheck");
    enqueue(job, Callback::Mode(reply));
}

/// IF-09 `optimize.*` 한 건 (R2c-T3a). `optimize.apply` 는 느린 줄(10초 이상), 나머지는 빠른 줄.
pub fn submit_optimize(command: OptimizeCommand, reply: OptimizeReply) {
    enqueue(Job::Optimize(command), Callback::Optimize(reply));
}

/// 일괄 최적화 ① 의 5분 뒤 값 — `due_at_ms`(① 결과의 `recheck_due_at_ms`)에 느린 줄이 한 번 부른다. 새 스레드 없음.
/// pcdeck 이 그 전에 끝나면 아무것도 하지 않는다(core 가 그 실행을 `Missed` 로 둔다).
pub fn schedule_trim_recheck(run_id: i64, due_at_ms: i64, reply: RecheckReply) {
    enqueue(Job::TrimRecheck { run_id, due_at_ms }, Callback::Recheck(reply));
}

fn enqueue(job: Job, callback: Callback) {
    let seq = SEQ.with(|s| {
        let mut s = s.borrow_mut();
        *s += 1;
        *s
    });
    PENDING.with(|p| p.borrow_mut().insert(seq, callback));
    let name = job.name();
    let kind = job.kind();
    let sent = LANES.with(|l| {
        let l = l.borrow();
        let lanes = l.as_ref()?;
        let tx = if job.slow() { &lanes.slow } else { &lanes.quick };
        Some(tx.send((seq, job)).is_ok())
    });
    if sent != Some(true) {
        let why = unavailable().unwrap_or(Unavail::Stopped);
        let result = Out::err(kind, CoreError::localized(ErrorCode::LocalRefused, pcdeck_core::i18n::Msg::new(why.key())));
        LOCAL_DONE.with(|d| d.borrow_mut().push_back(Done { seq, name, result, elapsed_ms: 0 }));
        post_done();
    }
}

/// 시험·기록용: 그 단계의 `optimize.apply` 가 느린 줄로 가는가 (UI 스레드 금지 — 10초 이상).
#[cfg(test)]
pub fn optimize_apply_is_slow(step: pcdeck_core::modes::optimize::Step) -> bool {
    Job::Optimize(OptimizeCommand::Apply { step, preview_token: None, confirm_meeting: false }).slow()
}

/// 설정이 바뀌었다 (IF-08 — `protected_extra_json` 은 엔진이 판정 때마다 새로 읽으므로 확인만). 엔진이 없으면 아무것도 안 함.
pub fn ack_settings() {
    LANES.with(|l| {
        if let Some(lanes) = l.borrow().as_ref() {
            let _ = lanes.quick.send((0, Job::AckSettings));
        }
    });
}

/// 느린 줄이 지금 일하는 중인가 (적용·되돌리기·복구).
pub fn slow_busy() -> bool {
    LANES.with(|l| l.borrow().as_ref().is_some_and(|x| x.slow_busy.load(Ordering::SeqCst)))
}

/// `WM_APP_MODE`: 끝난 요청들의 콜백을 부른다(빌림 밖). 반환 = 처리한 (이름, 성공 여부) 목록.
pub fn on_done() -> Vec<(&'static str, bool)> {
    let mut batch: Vec<Done> = lock(&DONE).drain(..).collect();
    batch.extend(LOCAL_DONE.with(|d| d.borrow_mut().drain(..).collect::<Vec<_>>()));
    let mut out = Vec::with_capacity(batch.len());
    for d in batch {
        let ok = d.result.error().is_none();
        app::log(&format!(
            "mode-job-done seq={} cmd={} ok={ok} elapsed_ms={}{}",
            d.seq,
            d.name,
            d.elapsed_ms,
            d.result.error().map(|e| format!(" code={:?} msg={}", e.code, e.message_ko)).unwrap_or_default()
        ));
        out.push((d.name, ok));
        match (PENDING.with(|p| p.borrow_mut().remove(&d.seq)), d.result) {
            (Some(Callback::Mode(f)), Out::Mode(r)) => f(r),
            (Some(Callback::Optimize(f)), Out::Optimize(r)) => f(r),
            (Some(Callback::Recheck(f)), Out::Recheck(r)) => f(r),
            (None, _) => {}
            (Some(_), _) => app::log(&format!("mode-job-done seq={} cmd={} reply-kind-mismatch (dropped)", d.seq, d.name)),
        }
    }
    out
}

/// 종료: 새 요청을 받지 않고, 진행 중인 적용·되돌리기가 있으면 최대 [`QUIT_WAIT`] 기다린다.
pub fn stop() {
    let Some(lanes) = LANES.with(|l| l.borrow_mut().take()) else { return };
    STOPPING.store(true, Ordering::SeqCst);
    let busy = lanes.slow_busy.clone();
    drop(lanes.quick);
    drop(lanes.slow);
    let deadline = Instant::now() + QUIT_WAIT;
    while busy.load(Ordering::SeqCst) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let waited_out = busy.load(Ordering::SeqCst);
    if waited_out {
        app::log("mode-engine-stop slow lane still busy after 10s - not waiting (recovery at the next start finishes it)");
    } else {
        for j in lanes.joins {
            let _ = j.join();
        }
        app::log("mode-engine-stop joined");
    }
    set_unavailable(Some(Unavail::Quitting));
}

#[cfg(test)]
mod tests {
    use super::*;
    use pcdeck_core::modes::optimize::Step;

    #[test]
    fn optimize_apply_goes_to_slow_lane_and_reads_stay_quick() {
        assert!(optimize_apply_is_slow(Step::Trim), "① 은 10초 뒤 값을 기다린다 — UI 스레드·빠른 줄 금지");
        assert!(optimize_apply_is_slow(Step::Close));
        for c in [
            OptimizeCommand::Preview { step: Step::Trim },
            OptimizeCommand::Preview { step: Step::Close },
            OptimizeCommand::HeavyList,
            OptimizeCommand::ProtectedList,
            OptimizeCommand::Runs { limit: 5 },
        ] {
            assert!(!Job::Optimize(c.clone()).slow(), "{c:?} 는 빠른 줄");
        }
        assert!(Job::TrimRecheck { run_id: 1, due_at_ms: 0 }.slow(), "5분 뒤 값은 느린 줄의 예약");
        assert_eq!(Job::TrimRecheck { run_id: 1, due_at_ms: 0 }.kind(), OutKind::Recheck);
        assert_eq!(Job::Optimize(OptimizeCommand::HeavyList).kind(), OutKind::Optimize);
        assert_eq!(Job::Recover.kind(), OutKind::Mode);
    }

    #[test]
    fn schedule_waits_for_earliest_and_takes_only_due() {
        let mut s: Vec<Scheduled> = vec![(10_000, 1, 7), (5_000, 2, 8)];
        assert_eq!(next_wait(&s, 1_000), Some(Duration::from_millis(4_000)), "가장 이른 예약까지");
        assert_eq!(next_wait(&s, 9_000), Some(Duration::ZERO), "지난 예약은 바로");
        assert_eq!(next_wait(&[], 0), None, "예약이 없으면 요청을 기다린다");
        assert!(take_due(&mut s, 4_999).is_empty());
        assert_eq!(take_due(&mut s, 5_000), vec![(5_000, 2, 8)]);
        assert_eq!(s, vec![(10_000, 1, 7)], "남은 예약은 그대로");
    }
}
