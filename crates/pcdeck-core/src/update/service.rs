//! 업데이트 작업 스레드와 앱이 쥐는 손잡이 [`UpdateHandle`] (SPEC-R6 §4.3·§4.4·§4.6).
//!
//! ## 언제 (§4.4)
//! `update_check_enabled` 가 1 이고 배포처 상수가 있을 때만: **시작 2분 뒤 1회 · 그 뒤 24시간마다 · [지금 확인]**(누른 뒤 10초 안의 다시
//! 누름은 거부 `[R-16]`). 0 이거나 배포처가 빈 빌드면 **어떤 요청도 없다** — 전송자도 만들지 않는다(처음 요청할 때 만든다). 연결
//! 실패는 다음 주기에 다시(막는 래치 없음 — 같은 사유 3번 연속은 안내 문구만).
//!
//! ## 끔 (요청 0)
//! [`UpdateHandle::set_enabled`]`(false)` 는 호출한 스레드에서 문(`Gate`) 잠금 아래 세대 번호를 올리고 제안·준비 파일을 버린다. 작업
//! 스레드는 요청을 시작할지 같은 잠금 아래에서 정하므로 그 호출이 돌아온 뒤에는 새 요청이 없다. 진행 중이던 요청(목록 최대 15초·설치
//! 파일 최대 180초)은 다른 스레드에서 끊지 않고(WinHTTP 동기 요청 — `fetch.rs` 머리) 끝난 뒤 세대 번호가 달라 **버린다**.
//!
//! ## 설치는 사용자가 누를 때만 (F-00.15·IF-07)
//! 확인은 목록만 받는다. 설치 파일은 [`UpdateHandle::install`](= [지금 설치]) 뒤에만 받고, 대조를 마친 파일은 핸들을 쥔 채
//! [`UpdateHandle::take_ready`] 로 넘긴다. 설치기 실행·앱 종료는 S5/S6.
//!
//! ## 시험 이음매
//! 전송자·키링·배포처·현재 버전·OS 빌드·주기를 넣는 [`UpdateHandle::start_test_seam`] 은 cargo 기능 `test-keys` 로만 열린다(release
//! 결과물에 없음 — `tools/check_forbidden_calls.py`). 운영 생성자 [`UpdateHandle::start_system`] 은 상수 배포처·운영 키링·WinHTTP·
//! 이 PC 의 OS 빌드로 고정이다.

use super::check::{self, CheckOutcome, DownloadFail};
use super::files::{self, ReadyInstaller};
use super::keys::Keyring;
use super::manifest::Offer;
use super::record;
use super::source::{self, Source};
use super::state::{Problem, Reason, STREAK_NOTICE_AT, State, UpdateStatus, text};
use super::transport::Transport;
use super::version::Version;
use crate::db::Database;
use crate::home::{DataHome, RunMode};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

const MIN: u64 = 60_000;

/// 주기(SPEC 값이 기본).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceOptions {
    /// 시작(또는 켬) 뒤 첫 확인까지(2분)
    pub first_delay_ms: u64,
    /// 확인 사이(24시간)
    pub interval_ms: u64,
    /// [지금 확인] 사이 최소 간격(10초 `[R-16]`)
    pub manual_gap_ms: u64,
    /// 한 번에 기다리는 최대 시간(1시간 — 절전 뒤에도 다시 본다)
    pub max_wait_ms: u64,
}

impl Default for ServiceOptions {
    fn default() -> Self {
        ServiceOptions { first_delay_ms: 2 * MIN, interval_ms: 24 * 60 * MIN, manual_gap_ms: 10_000, max_wait_ms: 60 * MIN }
    }
}

/// [지금 확인] 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckRequest {
    Started,
    /// 끔 — 요청 0
    Off,
    /// 배포처 없는 빌드 — 요청 0
    NoSource,
    /// 10초 안에 다시 누름
    TooSoon,
    /// 확인·내려받기 중이거나 준비된 설치 파일이 있다
    Busy,
}

/// [지금 설치] 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallRequest {
    Started,
    Off,
    /// 지금 제안 중인 버전이 아니다(`version` = `status.offered` 여야 함)
    NotOffered,
    Busy,
    /// 그 버전의 설치 파일이 이미 준비돼 있다(내려받기·대조 끝 — 아직 [`UpdateHandle::take_ready`] 전) → 앱이 바로 설치기를 띄운다(S6)
    Ready,
}

/// 시작 실패.
#[derive(Debug)]
pub enum UpdateError {
    Thread(std::io::Error),
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UpdateError::Thread(e) => write!(f, "update worker thread failed to start ({})", e.kind()),
        }
    }
}

impl std::error::Error for UpdateError {}

/// 전송자를 만드는 함수 — 처음 요청할 때 한 번 부른다(끔·배포처 없음이면 끝까지 부르지 않는다).
pub type TransportFactory = Box<dyn FnMut() -> Box<dyn Transport> + Send>;

/// 시험 이음매(cargo 기능 `test-keys` 에서만 — release 결과물에 없다).
#[cfg(feature = "test-keys")]
pub struct Seam {
    pub transport: TransportFactory,
    pub keys: Keyring,
    pub source: Option<Source>,
    pub current: Version,
    pub os_build: u32,
    pub options: ServiceOptions,
}

struct Gate {
    enabled: bool,
    generation: u64,
}

#[derive(Default)]
struct View {
    busy: Option<State>,
    offer: Option<Offer>,
    ready: Option<ReadyInstaller>,
    ready_taken: bool,
    last_check_ms: Option<i64>,
    problem: Option<Problem>,
    streak: Option<(Reason, u32)>,
    last_manual_mono: Option<u64>,
}

impl View {
    fn clear_offer(&mut self) {
        self.offer = None;
        self.ready = None;
        self.ready_taken = false;
        self.problem = None;
    }

    /// 확인을 건너뛰어야 하는 상태 — 받는 중·준비된 설치 파일·넘긴 설치 파일. [지금 확인] 응답과 작업 스레드가 같은 판정을 쓴다(R-045 #25).
    fn blocks_check(&self) -> bool {
        self.busy.is_some() || self.ready.is_some() || self.ready_taken
    }
}

struct Shared {
    gate: Mutex<Gate>,
    view: Mutex<View>,
    source_set: bool,
    current: Version,
    requests: AtomicU64,
    version: AtomicU64,
    stopping: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn mono_ms() -> u64 {
    // SAFETY: 인자 없는 조회 함수(단조, 절전 포함).
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

enum Msg {
    Config,
    Check,
    Install(Version),
    Shutdown,
}

type Notify = Arc<dyn Fn() + Send + Sync>;

/// 앱이 쥐는 업데이트 손잡이. 메서드는 막지 않는다(`shutdown` 의 합류 상한 3초).
pub struct UpdateHandle {
    tx: Sender<Msg>,
    shared: Arc<Shared>,
    manual_gap_ms: u64,
    join: Option<JoinHandle<()>>,
    done: Receiver<()>,
}

impl std::fmt::Debug for UpdateHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UpdateHandle(…)")
    }
}

struct Config {
    home: DataHome,
    enabled: bool,
    factory: TransportFactory,
    keys: Keyring,
    source: Option<Source>,
    current: Version,
    os_build: u32,
    options: ServiceOptions,
    notify: Notify,
}

impl UpdateHandle {
    /// 운영 시작: 상수 배포처([`source::configured`])·운영 키링·WinHTTP·이 PC 의 OS 빌드. `enabled` = 설정 `update_check_enabled`
    /// ([`super::read_enabled`]). 배포처가 빈 빌드는 켜져 있어도 요청 0. `notify` 는 작업 스레드에서 불린다(창에 메시지만 올릴 것).
    pub fn start_system(home: &DataHome, enabled: bool, notify: impl Fn() + Send + Sync + 'static) -> Result<UpdateHandle, UpdateError> {
        let current = Version::parse(crate::APP_VERSION).unwrap_or(Version(0, 0, 0));
        start(Config {
            home: home.clone(),
            enabled,
            factory: Box::new(|| Box::new(super::fetch::SystemTransport::new())),
            keys: Keyring::production(),
            source: source::configured(),
            current,
            os_build: super::osbuild::current(),
            options: ServiceOptions::default(),
            notify: Arc::new(notify),
        })
    }

    /// 앱 시작(S6). **운영 모드** = [`Self::start_system`] 그대로. **시험 모드는 운영 배포처로 가지 않는다**(시험이 실제 인터넷에 닿는 길 0) —
    /// 기능 `test-keys` 빌드이고 시험 폴더에 입구 폴더(`update-test\`)가 있으면 그 폴더의 파일을 읽는 시험 전송자(`super::app_seam`), 아니면
    /// 배포처 없음(요청 0)으로 시작해 화면 시험이 상태·버튼 모양만 본다.
    pub fn start_app(home: &DataHome, enabled: bool, notify: impl Fn() + Send + Sync + 'static) -> Result<UpdateHandle, UpdateError> {
        if home.mode() == RunMode::Production {
            return Self::start_system(home, enabled, notify);
        }
        let notify: Notify = Arc::new(notify);
        // (문지기 검사기는 이름이 든 줄의 바로 윗줄이 cfg 줄이기를 본다 — 그래서 한 줄씩 따로 문지기를 단다)
        #[cfg(feature = "test-keys")]
        let seam_started = super::app_seam::from_home(home).map(|s| { let n = notify.clone(); Self::start_test_seam(home, enabled, s, move || n()) });
        #[cfg(feature = "test-keys")]
        if let Some(started) = seam_started {
            return started;
        }
        let current = Version::parse(crate::APP_VERSION).unwrap_or(Version(0, 0, 0));
        start(Config {
            home: home.clone(),
            enabled,
            factory: Box::new(|| Box::new(super::fetch::SystemTransport::new())), // 배포처가 없어 만들어지지 않는다
            keys: Keyring::production(),
            source: None,
            current,
            os_build: super::osbuild::current(),
            options: ServiceOptions::default(),
            notify,
        })
    }

    /// 시험 이음매(cargo 기능 `test-keys` 에서만 — release 결과물에 없다).
    #[cfg(feature = "test-keys")]
    pub fn start_test_seam(
        home: &DataHome,
        enabled: bool,
        seam: Seam,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Result<UpdateHandle, UpdateError> {
        start(Config {
            home: home.clone(),
            enabled,
            factory: seam.transport,
            keys: seam.keys,
            source: seam.source,
            current: seam.current,
            os_build: seam.os_build,
            options: seam.options,
            notify: Arc::new(notify),
        })
    }

    /// 지금 상태(§4.5).
    pub fn status(&self) -> UpdateStatus {
        let enabled = lock(&self.shared.gate).enabled;
        let v = lock(&self.shared.view);
        let state = if let Some(b) = v.busy {
            b
        } else if v.ready.is_some() || v.ready_taken {
            State::Ready
        } else if v.problem.is_some() {
            State::Failed
        } else if v.offer.is_some() {
            State::Available
        } else {
            State::Idle
        };
        UpdateStatus {
            enabled,
            source_set: self.shared.source_set,
            state,
            current: self.shared.current,
            offered: v.offer.as_ref().map(|o| o.version),
            notes_ko: v.offer.as_ref().map(|o| o.notes_ko.clone()),
            last_check_ms: v.last_check_ms,
            problem: v.problem,
            notice_ko: v.streak.filter(|(_, n)| *n >= STREAK_NOTICE_AT).map(|_| text::STREAK),
        }
    }

    /// 화면 값이 바뀔 때마다 오르는 번호.
    pub fn version(&self) -> u64 {
        self.shared.version.load(Ordering::Acquire)
    }

    /// 지금까지 시작한 네트워크 작업 수(확인 + 내려받기 — 끔 뒤 요청 0 확인용).
    pub fn requests(&self) -> u64 {
        self.shared.requests.load(Ordering::Acquire)
    }

    /// 켬·끔(설정이 바뀐 뒤 — ack 는 [`super::ack_enabled`]). 끄면 진행 중 결과·제안·준비 파일(핸들)을 버린다.
    pub fn set_enabled(&self, on: bool) {
        {
            let mut g = lock(&self.shared.gate);
            if g.enabled == on {
                return;
            }
            g.enabled = on;
            g.generation = g.generation.wrapping_add(1);
            let mut v = lock(&self.shared.view);
            v.clear_offer();
            v.busy = None;
        }
        self.changed();
        let _ = self.tx.send(Msg::Config);
    }

    /// [지금 확인].
    pub fn check_now(&self) -> CheckRequest {
        let g = lock(&self.shared.gate);
        if !g.enabled {
            return CheckRequest::Off;
        }
        if !self.shared.source_set {
            return CheckRequest::NoSource;
        }
        let mut v = lock(&self.shared.view);
        if v.blocks_check() {
            return CheckRequest::Busy;
        }
        let now = mono_ms();
        if v.last_manual_mono.is_some_and(|t| now.saturating_sub(t) < self.manual_gap_ms) {
            return CheckRequest::TooSoon;
        }
        v.last_manual_mono = Some(now);
        drop(v);
        drop(g);
        let _ = self.tx.send(Msg::Check);
        CheckRequest::Started
    }

    /// [지금 설치] — `version` 이 지금 제안 중인 버전일 때만 내려받기를 시작한다.
    pub fn install(&self, version: &str) -> InstallRequest {
        let g = lock(&self.shared.gate);
        if !g.enabled || !self.shared.source_set {
            return InstallRequest::Off;
        }
        let v = lock(&self.shared.view);
        if v.busy.is_some() || v.ready_taken {
            return InstallRequest::Busy; // 받는 중이거나 준비 파일을 이미 설치 쪽으로 넘겼다(다시 받지 않는다)
        }
        let Some(want) = Version::parse(version) else {
            return InstallRequest::NotOffered;
        };
        if let Some(ready) = v.ready.as_ref() {
            // 준비된 설치 파일이 있다 — 같은 버전이면 다시 내려받지 않고 바로 설치기로(S6), 다른 버전이면 지금은 건드리지 않는다
            return if ready.version() == want { InstallRequest::Ready } else { InstallRequest::Busy };
        }
        if v.offer.as_ref().map(|o| o.version) != Some(want) || v.problem.is_some() {
            return InstallRequest::NotOffered;
        }
        drop(v);
        drop(g);
        let _ = self.tx.send(Msg::Install(want));
        InstallRequest::Started
    }

    /// 대조를 마친 설치 파일(경로 + 쥔 핸들)을 넘긴다 — 한 번만. 설치기 실행·앱 종료는 S5/S6.
    pub fn take_ready(&self) -> Option<ReadyInstaller> {
        let mut v = lock(&self.shared.view);
        let r = v.ready.take();
        if r.is_some() {
            v.ready_taken = true;
        }
        r
    }

    fn changed(&self) {
        self.shared.version.fetch_add(1, Ordering::AcqRel);
    }

    /// 작업 스레드가 아직 도는가.
    pub fn is_running(&self) -> bool {
        self.join.as_ref().is_some_and(|j| !j.is_finished())
    }

    /// 끝낸다. 요청 하나가 진행 중이면 최대 3초 기다리고, 그래도 안 끝나면 스레드를 놓아 둔다(결과는 세대 번호로 버려진다).
    pub fn shutdown(mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        self.shared.stopping.store(true, Ordering::Release);
        {
            let mut g = lock(&self.shared.gate);
            g.generation = g.generation.wrapping_add(1);
        }
        let _ = self.tx.send(Msg::Shutdown);
        if let Some(j) = self.join.take()
            && self.done.recv_timeout(Duration::from_secs(3)).is_ok()
        {
            let _ = j.join();
        }
    }
}

impl Drop for UpdateHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn start(cfg: Config) -> Result<UpdateHandle, UpdateError> {
    let shared = Arc::new(Shared {
        gate: Mutex::new(Gate { enabled: cfg.enabled, generation: 0 }),
        view: Mutex::new(View::default()),
        source_set: cfg.source.is_some(),
        current: cfg.current,
        requests: AtomicU64::new(0),
        version: AtomicU64::new(0),
        stopping: AtomicBool::new(false),
    });
    let (tx, rx) = mpsc::channel();
    let (done_tx, done) = mpsc::channel();
    let manual_gap_ms = cfg.options.manual_gap_ms;
    let worker = Worker {
        shared: shared.clone(),
        started_mono: mono_ms(),
        transport: None,
        next_due: None,
        seen_generation: 0,
        cfg,
    };
    let join = std::thread::Builder::new()
        .name("pcdeck-update".to_owned())
        .spawn(move || {
            worker.run(rx);
            let _ = done_tx.send(());
        })
        .map_err(UpdateError::Thread)?;
    Ok(UpdateHandle { tx, shared, manual_gap_ms, join: Some(join), done })
}

struct Worker {
    shared: Arc<Shared>,
    cfg: Config,
    started_mono: u64,
    transport: Option<Box<dyn Transport>>,
    next_due: Option<u64>,
    seen_generation: u64,
}

impl Worker {
    /// 요청해도 되는가(켬 + 배포처) — 문 잠금 아래에서 세대 번호와 함께.
    fn gate(&self) -> Option<u64> {
        let g = lock(&self.shared.gate);
        (g.enabled && self.cfg.source.is_some()).then_some(g.generation)
    }

    fn still(&self, generation: u64) -> bool {
        lock(&self.shared.gate).generation == generation && !self.shared.stopping.load(Ordering::Acquire)
    }

    fn publish(&self) {
        self.shared.version.fetch_add(1, Ordering::AcqRel);
        (self.cfg.notify)();
    }

    fn run(mut self, rx: Receiver<Msg>) {
        // 시작 정리(§4.6) — 켬·끔·배포처와 관계없이 우리 폴더의 지난 설치 파일·`.part` 만.
        if let Some(dir) = files::updates_dir(&self.cfg.home) {
            let _ = files::cleanup(&dir, self.cfg.current);
        }
        if self.gate().is_some() {
            self.next_due = Some(self.started_mono.saturating_add(self.cfg.options.first_delay_ms));
        }
        loop {
            if self.shared.stopping.load(Ordering::Acquire) {
                return;
            }
            loop {
                match rx.try_recv() {
                    Ok(m) => {
                        if !self.on_msg(m) {
                            return;
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            self.sync_config();
            let now = mono_ms();
            if self.next_due.is_some_and(|d| d <= now) {
                self.next_due = Some(now.saturating_add(self.cfg.options.interval_ms));
                self.check();
                continue;
            }
            let wait = self.next_due.map_or(self.cfg.options.max_wait_ms, |d| d.saturating_sub(now)).min(self.cfg.options.max_wait_ms);
            match rx.recv_timeout(Duration::from_millis(wait.max(1))) {
                Ok(m) => {
                    if !self.on_msg(m) {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn on_msg(&mut self, m: Msg) -> bool {
        match m {
            Msg::Config => self.sync_config(),
            Msg::Check => {
                self.sync_config();
                let now = mono_ms();
                self.next_due = self.gate().map(|_| now.saturating_add(self.cfg.options.interval_ms));
                self.check();
            }
            Msg::Install(v) => self.download(v),
            Msg::Shutdown => return false,
        }
        true
    }

    /// 손잡이가 세대 번호를 올렸으면(켬·끔) 주기를 다시 잡는다.
    fn sync_config(&mut self) {
        let generation = lock(&self.shared.gate).generation;
        if generation == self.seen_generation {
            return;
        }
        self.seen_generation = generation;
        self.next_due = self.gate().map(|_| mono_ms().saturating_add(self.cfg.options.first_delay_ms));
    }

    fn transport(&mut self) -> &mut dyn Transport {
        let factory = &mut self.cfg.factory;
        self.transport.get_or_insert_with(|| factory()).as_mut()
    }

    fn open_db(&self) -> Option<Database> {
        Database::open(&self.cfg.home, crate::APP_VERSION, crate::now_ms()).ok()
    }

    /// 확인 한 번(목록만 — 설치 단계 0).
    fn check(&mut self) {
        let Some(source) = self.cfg.source.clone() else {
            return; // 배포처 없는 빌드 — 요청 0
        };
        let generation = {
            let g = lock(&self.shared.gate);
            if !g.enabled {
                return;
            }
            let mut v = lock(&self.shared.view);
            if v.blocks_check() {
                return; // 받는 중·준비된 설치 파일이 있으면 확인은 건너뛴다
            }
            v.busy = Some(State::Checking);
            g.generation
        };
        self.publish();
        // 닫힌 실패(R6 S8-FIX2, 보안 검토 발견 4): "검증 통과 최고 버전" 기억(롤백 방지)을 읽을 DB 를 못 열면 바닥을 현재 버전으로 낮춰
        // 계속하지 않는다 — **요청을 보내기 전에** 이번 확인을 건너뛰고 상태를 실패로 둔다(요청 0). 다음 주기·[지금 확인] 은 그대로 다시 시도한다.
        let Some(db) = self.open_db() else {
            if self.still(generation) {
                let mut v = lock(&self.shared.view);
                v.busy = None;
                v.clear_offer();
                v.problem = Some(Problem::Record);
                drop(v);
                self.publish();
            }
            return;
        };
        self.shared.requests.fetch_add(1, Ordering::AcqRel);
        let highest = record::highest(db.conn());
        let (keys, current, os_build) = (self.cfg.keys.clone(), self.cfg.current, self.cfg.os_build);
        let report = check::check_list(self.transport(), &keys, &source, current, highest, os_build);
        if !self.still(generation) {
            return;
        }
        let now = crate::now_ms();
        if let Some(v) = report.verified {
            let _ = record::raise_highest(db.conn(), v, now);
        }
        {
            let mut v = lock(&self.shared.view);
            v.busy = None;
            v.last_check_ms = Some(now);
            match report.outcome {
                CheckOutcome::Available(offer) => {
                    v.clear_offer();
                    v.offer = Some(offer);
                    v.streak = None;
                }
                CheckOutcome::UpToDate => {
                    v.clear_offer();
                    v.streak = None;
                }
                CheckOutcome::Rejected { reason, offered, .. } => {
                    v.clear_offer();
                    v.problem = Some(Problem::Rejected(reason));
                    bump_streak(&mut v, reason);
                    let _ = record::reject(db.conn(), reason, offered, now);
                }
            }
        }
        self.publish();
    }

    /// [지금 설치] 뒤 내려받기 → 대조 → 준비 파일.
    fn download(&mut self, version: Version) {
        let (generation, offer) = {
            let g = lock(&self.shared.gate);
            if !(g.enabled && self.cfg.source.is_some()) {
                return;
            }
            let mut v = lock(&self.shared.view);
            let Some(offer) = v.offer.clone().filter(|o| o.version == version) else {
                return;
            };
            if v.busy.is_some() || v.ready.is_some() {
                return;
            }
            v.busy = Some(State::Downloading);
            self.shared.requests.fetch_add(1, Ordering::AcqRel);
            (g.generation, offer)
        };
        self.publish();
        let result = match files::updates_dir(&self.cfg.home) {
            Some(dir) => check::download(self.transport(), &offer, &dir),
            None => Err(DownloadFail::Disk(files::FileError::Io(0))),
        };
        if !self.still(generation) {
            return; // 끔 — 결과(준비 파일 핸들 포함)를 버린다
        }
        {
            let mut v = lock(&self.shared.view);
            v.busy = None;
            match result {
                Ok(ready) => {
                    v.ready = Some(ready);
                    v.streak = None;
                }
                Err(DownloadFail::Rejected(reason, _)) => {
                    v.problem = Some(Problem::Rejected(reason));
                    bump_streak(&mut v, reason);
                    if let Some(d) = self.open_db() {
                        let _ = record::reject(d.conn(), reason, Some(version), crate::now_ms());
                    }
                }
                Err(DownloadFail::Disk(_)) => v.problem = Some(Problem::Disk),
            }
        }
        self.publish();
    }
}

fn bump_streak(v: &mut View, reason: Reason) {
    v.streak = match v.streak {
        Some((r, n)) if r == reason => Some((r, n.saturating_add(1))),
        _ => Some((reason, 1)),
    };
}
