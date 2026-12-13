//! 시작과 메시지 루프 — [`run`]: 창 클래스·주 창 → 안전 모드 시작 기록 → 공급원·설정·알림 상태 → 앱 상태 →
//! 트레이 → 전역 단축키 → (안전 모드면 트레이만 / 아니면 막대 → 작업 모드 엔진·복구) → 타이머 → 메시지 루프 → 정리.
//!
//! 순서가 동작이다 — 트레이를 먼저 둬서 막대를 못 만들어도 다시 만드는 길·안전 모드를 푸는 길이 있다.

use super::main_window::{
    MAIN_CLASS, MAIN_TICK, MSG_SECOND, MSG_TASKBAR, TEST_CRASH_AFTER_MS, TEST_CRASH_TIMER, TICK_MS, WM_APP_FEED,
    WM_APP_MODE, WM_APP_STORAGE, WM_APP_TRAY, register_main_class,
};
use super::settings_apply::apply_settings;
use super::shutdown::after_loop;
use super::supplier::{on_feed, start_source};
use super::view::refresh_tray;
use super::visibility::{apply_visibility, check_fullscreen};
use super::{APP, App, CaptureState, HideFlags, MAIN_HWND, log, safe_mode, with};
use crate::args::Options;
use crate::bar::{self, BarState};
use crate::feed;
use crate::harness::Control;
use crate::hotkey::{self, HotkeyId};
use crate::notify;
use crate::panel;
use crate::tray::Tray;
use crate::{instance, win};
use pcdeck_core::alerts::AlertEngine;
use pcdeck_core::claude::receiver::{self as hook_receiver, DbSink, Receiver, ReceiverConfig, SinkFailures, StartError};
use pcdeck_core::db::Database;
use pcdeck_core::event_log::{Actor, EventKind, EventRecord, Level};
use pcdeck_core::home::{DataHome, RunMode};
use pcdeck_core::model::{CapabilityStatus, ProbeResult};
use pcdeck_core::safemode::StartOutcome;
use pcdeck_core::settings::{Settings, store};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::HINSTANCE;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, GetMessageW, MSG, RegisterWindowMessageW, SetTimer, TranslateMessage,
    WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{PCWSTR, w};

/// Claude Code 훅 수신기(R4-T2, MASTERPLAN-R4 D-2). 시작 = [`start_claude_receiver`](막대·작업 모드·저장공간 뒤,
/// **R4-T4a: `claude_ui::init` 이 켜짐이라고 할 때만** — 안전 모드 아님 AND `claude_chip_enabled` AND Claude 홈 있음, F-04.1),
/// 멈춤 = [`stop_claude_receiver`](`shutdown::after_loop` — 메시지 루프가 끝난 뒤). 상태 변화 알림(칩 다시 그리기·3초 강조)은
/// `DbSink::new` 의 두 번째 인자 = `claude_ui::applied_hook`.
/// 수신기와 그 Sink 의 쓰기 실패 횟수(정지 기록에 함께 남긴다 — R-045 지적 31).
static CLAUDE_RECEIVER: Mutex<Option<(Receiver, Arc<SinkFailures>)>> = Mutex::new(None);

fn start_claude_receiver(home: &DataHome) {
    let db = match Database::open(home, pcdeck_core::APP_VERSION, pcdeck_core::now_ms()) {
        Ok(db) => db,
        Err(e) => {
            log(&format!("claude-receiver db-open-failed {e} - continuing without hook signals"));
            return;
        }
    };
    let cfg = ReceiverConfig::new(hook_receiver::run_dir(home.root()));
    // 종류마다 첫 쓰기 실패 한 번 — 종류 이름과 SQLite 코드만(값·본문·경로 없음). 운영 기록은 Sink 가 internal_error 로 남긴다.
    let sink = DbSink::new(db, Some(crate::claude_ui::applied_hook()))
        .with_error_log(Box::new(|kind, code| log(&format!("claude-receiver sink-error kind={kind} code={code:?}"))));
    let failures = sink.failures();
    match Receiver::start(cfg, Box::new(sink)) {
        Ok(r) => {
            let rep = r.report();
            log(&format!("claude-receiver started token_created={} names_taken={}", rep.token_created, rep.names_taken));
            *CLAUDE_RECEIVER.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((r, failures));
            crate::claude_ui::set_receiving(true);
        }
        Err(e) => {
            log(&format!("claude-receiver-failed {e} - continuing without hook signals (Claude Code is not affected)"));
            let code = match e {
                StartError::Security(c) | StartError::CreatePipe(c) => i64::from(c),
                StartError::Io(_) => 1,
                StartError::Token(_) => 2,
                StartError::NameTaken => 3,
                StartError::Thread => 4,
            };
            with(|a| {
                let rec = EventRecord::new(EventKind::InternalError, Level::Error, Actor::System, pcdeck_core::now_ms())
                    .detail("module", "claude_receiver")
                    .detail("code", code);
                a.write_event(&rec);
            });
        }
    }
}

/// 수신기를 멈춘다(멈춤 이벤트 → 걸린 입출력 취소 → 스레드 끝 대기 → 남은 `hook_rejected` 집계 쓰기). 두 번 불러도 된다.
pub(super) fn stop_claude_receiver() {
    let r = CLAUDE_RECEIVER.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    crate::claude_ui::set_receiving(false);
    if let Some((r, failures)) = r {
        match r.stop() {
            Some(s) => log(&format!(
                "claude-receiver stopped accepted={} rejected={} timed_out={} dead={} revived={} wait_failed={} ingest_failed={} reject_write_failed={}",
                s.accepted,
                s.rejected,
                s.timed_out,
                s.dead_instances,
                s.revived,
                s.wait_failed,
                failures.ingest(),
                failures.reject_write()
            )),
            None => log("claude-receiver stopped (no thread result)"),
        }
    }
}

/// `first_run` 1행(03 §4.5, R6 S6) — 설치 뒤 처음 시작할 때 `event_log` 에 `first_run` 행이 없을 때만. **그 데이터 폴더 기준**이라 운영 모드·시험 모드 모두
/// 같은 규칙이고, 두 번째 시작부터는 쓰지 않는다(코어가 확인과 쓰기를 한 트랜잭션으로). 값은 `app_version`·`os_build`(빌드 번호 — 못 읽었으면 키를 뺀다)뿐.
/// 안전 모드로 시작해도 쓴다(설치 시각의 유일한 보존처 — 제거까지 영구).
fn record_first_run() {
    let build = pcdeck_core::update::osbuild::current();
    let os_build = (build != 0).then(|| build.to_string());
    match with(|a| pcdeck_core::event_log::record_first_run(a.db.conn(), pcdeck_core::APP_VERSION, os_build.as_deref(), pcdeck_core::now_ms())) {
        Some(Ok(true)) => log("first-run recorded"),
        Some(Ok(false)) | None => {}
        Some(Err(e)) => log(&format!("first-run-failed {e}")),
    }
}

/// 내 기기 서비스(R5-T6, MASTERPLAN-R5 D-1 `peers::PeerService`). 시작 = [`start_peers`](막대·작업 모드·저장공간·Claude 수신기
/// 뒤, 안전 모드에서는 켜지 않는다), 멈춤 = [`stop_peers`](`shutdown::after_loop`). 새 데이터 폴더(키 없음·연결 기기 없음)에서는
/// 시작해도 키·소켓·DB 쓰기 0(사양 §3.1 P-1·AC-70) — 소켓은 [새 기기 추가]·신뢰 기기가 생길 때만 열린다. 대시보드 다리(T7a)는
/// [`with_peers`] 로 IF-09 `peers.*`·`pairing.*` 를 넘긴다 — 자리 잠금은 꺼내는 동안만 쥔다(R5-T7c, [`peer_slot`]).
static PEERS: peer_slot::SharedSlot<pcdeck_core::peers::PeerService> = peer_slot::SharedSlot::new();

/// `state_request`·`cleanup_summary_request` 응답의 로컬 상태 공급원(R5-T6b — 수집기·모드 엔진·저장공간 엔진 값).
mod peer_info;

/// 서비스 자리 — 명령이 서비스 잠금을 쥐지 않게(R5-T7c).
mod peer_slot;

/// 한 PC 두 인스턴스 화면 시험용 시작(R5-T7c) — 기능 빌드 + 시험 모드에서만 부른다.
#[cfg(feature = "test-loopback")]
mod peers_loopback;

/// 시작 결과: `None` = 켜지 않음(기능 빌드의 운영 모드), `Some(Ok((서비스, 기록 줄 꼬리)))`, `Some(Err)`.
type PeersStart = Option<Result<(pcdeck_core::peers::PeerService, String), pcdeck_core::peers::StartError>>;

fn start_peers(home: &DataHome) {
    let info: std::sync::Arc<dyn pcdeck_core::peers::LocalInfo> = std::sync::Arc::new(peer_info::AppPeerInfo::new(home));
    // 기능 빌드는 루프백을 허용한다(코어 `LoopbackPolicy::for_this_build`) — 시험 모드에서만 루프백 서비스로 시작하고, 운영 모드
    // (실제 데이터 폴더)에서는 내 기기를 켜지 않는다. 운영 결과물에는 그 길 자체가 없다(아래 두 줄 중 하나만 컴파일된다).
    #[cfg(feature = "test-loopback")]
    let started: PeersStart = (home.mode() == RunMode::Test).then(|| peers_loopback::start(home, info));
    #[cfg(not(feature = "test-loopback"))]
    let started: PeersStart = Some(start_production(home, info));
    match started {
        // 기능 빌드의 운영 모드에서만 오는 갈래 — 운영 결과물에 기능 이름이 남지 않게 중립 문구(이유는 위 주석).
        None => log("peers not-started mode=production"),
        Some(Ok((s, tail))) => {
            log(&format!("peers started key={:?} listen_open={}{tail}", key_label(&s), s.core().listen_info().open));
            PEERS.put(s);
        }
        Some(Err(e)) => log(&format!("peers-start-failed {e} - continuing without the my-devices feature")),
    }
}

/// 운영 시작 — 실제 시계·어댑터·로컬 상태(앱 공급원).
#[cfg(not(feature = "test-loopback"))]
fn start_production(
    home: &DataHome,
    info: std::sync::Arc<dyn pcdeck_core::peers::LocalInfo>,
) -> Result<(pcdeck_core::peers::PeerService, String), pcdeck_core::peers::StartError> {
    let name = std::env::var("COMPUTERNAME").ok().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| crate::ui_text::text("native.name.my_pc").to_owned());
    pcdeck_core::peers::PeerService::start_with_info(home, &name, info).map(|s| (s, String::new()))
}

fn key_label(s: &pcdeck_core::peers::PeerService) -> &'static str {
    match s.core().key_status() {
        pcdeck_core::peers::KeyStatus::NotCreated => "not_created",
        pcdeck_core::peers::KeyStatus::Ready { .. } => "ready",
        pcdeck_core::peers::KeyStatus::Unreadable(_) => "unreadable",
    }
}

/// 멈춘 뒤 처리 중이던 명령이 끝나기를 기다리는 상한.
const PEERS_IN_FLIGHT_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// 내 기기 서비스를 멈춘다(진행 중 페어링 중단·수신 소켓 닫기·남은 거부 집계 기록). 두 번 불러도 된다. 다른 스레드가 아직
/// 명령을 처리 중이어도 멈춤 자체는 바로 한다(`PeerService::shutdown(&self)` — R5-T7c). 그 뒤 그 명령들이 서비스를 놓을 때까지
/// 최대 [`PEERS_IN_FLIGHT_WAIT`] 기다린다 — [새 열쇠 만들기]·[연결 끊기]처럼 파일·DB 를 쓰는 명령이 프로세스 끝에 잘리지 않게
/// (T7a 까지는 서비스 잠금이 같은 일을 상한 없이 했다). 상한이 지나면 기다리지 않고 남은 수를 기록한다(래치 아님 — 종료는 계속).
pub(super) fn stop_peers() {
    if let Some(s) = PEERS.take() {
        #[cfg(feature = "test-loopback")]
        log(&format!("peers loopback-check {}", peers_loopback::send_report()));
        s.shutdown();
        let end = std::time::Instant::now() + PEERS_IN_FLIGHT_WAIT;
        while std::sync::Arc::strong_count(&s) > 1 && std::time::Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        log(&format!("peers stopped in_flight_left={}", std::sync::Arc::strong_count(&s) - 1));
    }
}

/// 내 기기 서비스가 돌고 있으면 `f` 를 부른다(대시보드 다리 — T7a). 화면 스레드에서 부르지 않는다(네트워크·DB). 자리 잠금은
/// 서비스를 꺼내는 동안만 쥔다 — `f` 가 몇 초 걸려도(발견·걸기·켜짐 확인) 다른 명령은 기다리지 않는다(R5-T7c).
pub(crate) fn with_peers<R>(f: impl FnOnce(&pcdeck_core::peers::PeerService) -> R) -> Option<R> {
    PEERS.with(f)
}

/// 설정이 바뀌었다(`apply_settings`) — 내 기기 수신기 소비 설정(`peer_lan_listen`)을 다시 읽고 ack 하게 한다(IF-08, R5-T6b).
/// 화면 스레드에서 불리므로 DB·bind 는 짧은 스레드 하나에서 한다. 서비스가 없으면(안전 모드·시작 실패) 아무것도 하지 않는다.
pub(super) fn peers_settings_changed() {
    let spawned = std::thread::Builder::new().name("pcdeck-peers-settings".into()).spawn(|| {
        with_peers(|s| s.core().settings_changed());
    });
    if let Err(e) = spawned {
        log(&format!("peers-settings-thread-failed err={e}"));
    }
}

fn system_drive() -> String {
    std::env::var("SystemDrive")
        .ok()
        .filter(|d| d.len() == 2 && d.ends_with(':') && d.as_bytes()[0].is_ascii_alphabetic())
        .map(|d| d.to_ascii_uppercase())
        .unwrap_or_else(|| "C:".to_owned())
}

/// 실행. 반환 = 프로세스 종료 코드. `safe` = 안전 모드 판정(main.rs, DB 열기 전에 함).
pub fn run(
    opts: Options,
    home: &DataHome,
    db: Database,
    dpi_aware: bool,
    instance_key: &str,
    safe: Option<StartOutcome>,
) -> i32 {
    let hinst: HINSTANCE = match unsafe { GetModuleHandleW(None) } {
        Ok(h) => h.into(),
        Err(e) => {
            log(&format!("GetModuleHandleW failed {e}"));
            return 3;
        }
    };
    let classes = register_main_class(hinst)
        .and_then(|_| bar::register_class(hinst))
        .and_then(|_| panel::register_class(hinst))
        .and_then(|_| notify::register_class(hinst))
        .and_then(|_| crate::modes_ui::card::register_class(hinst));
    if let Err(e) = classes {
        log(&format!("register-class-failed {e}"));
        return 3;
    }
    bar::set_wide(opts.wide_window);
    let title = win::wide(&instance::main_title(instance_key));
    let main = match unsafe {
        CreateWindowExW(WS_EX_TOOLWINDOW, MAIN_CLASS, PCWSTR(title.as_ptr()), WS_POPUP, 0, 0, 0, 0, None, None, Some(hinst), None)
    } {
        Ok(h) => h,
        Err(e) => {
            log(&format!("main-window-create-failed {e}"));
            return 3;
        }
    };
    MAIN_HWND.store(win::raw(main), Ordering::SeqCst);
    crate::dashboard::init(home.root().to_path_buf());
    MSG_SECOND.store(instance::second_instance_message(), Ordering::SeqCst);
    MSG_TASKBAR.store(unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }, Ordering::SeqCst);

    let safe_mode = safe.is_some_and(|o| o.safe_mode);
    safe_mode::record_start(&db, safe);

    let (tx, rx) = feed::channel_for(main, WM_APP_FEED);
    let supplier = start_source(&opts, home, safe_mode, tx);
    let (settings, issues) = store::load(db.conn()).unwrap_or_else(|e| {
        log(&format!("settings-load-failed err={e} - starting with defaults"));
        (Settings::default(), Vec::new())
    });
    for i in issues {
        log(&format!("setting-issue {i:?}"));
    }
    let alerts = AlertEngine::load(db.conn()).unwrap_or_else(|e| {
        log(&format!("alerts-load-failed err={e} - starting empty (no cooldown baseline)"));
        AlertEngine::new()
    });
    let control = (home.mode() == RunMode::Test).then(|| Control::new(home.root()));
    // Claude 홈 결정은 여기서 한 번(R4-T5a): 막대 쪽(`claude_ui::init`)과 대시보드 연결 카드(`dashboard::claude_job`)가 같은 값을 쓴다.
    // 경로는 기록하지 않는다 — 이유 이름만.
    let claude_start = crate::claude_ui::home::decide_at_startup(home.mode(), opts.claude_home.as_deref());
    log(&format!("claude-home decided mode={:?} reason={}", claude_start.mode, claude_start.home.reason()));
    let no_hotkeys = opts.no_hotkeys || safe_mode;
    let test_crash = opts.test_crash && home.mode() == RunMode::Test;
    let app = App {
        opts,
        hinst,
        main,
        db,
        settings,
        control,
        bar: None,
        bar_error: None,
        panel: None,
        tray: None,
        hotkeys: Vec::new(),
        latest: None,
        feed: rx,
        supplier,
        alerts,
        bubble: None,
        pending_bubble: None,
        safe,
        safe_cleared: false,
        hide: HideFlags::default(),
        presentation_active: false,
        capture: CaptureState::default(),
        drive: system_drive(),
        last_fullscreen: (None, String::new(), ""),
        fg_override: None,
        modes: crate::modes_ui::ModeUi::default(),
        widgets: crate::widgets_ui::WidgetUi::default(),
        claude: crate::claude_ui::ClaudeUi::default(),
        media: crate::media_ui::MediaUi::default(),
        agenda: crate::agenda_ui::AgendaUi::default(),
        ticks: 0,
        quitting: false,
    };
    APP.with(|c| *c.borrow_mut() = Some(app));
    record_first_run();
    // 시작 프로그램(R12-T1b): 서비스 만들기 + 중단된 시작 프로그램 변경 확정(F-24.8). Windows 설정보다 먼저(CTO 결정 2 — 두 재확정은 서로의
    // 행을 보지 않아 순서가 결과를 바꾸지 않는다). 시작 때 하는 일은 `pending` 행 재확정(읽기 + DB 기록)뿐, 시험 모드는 실제 뒷단을 만들지 않는다
    // R12-T2: 세 도구(시작 프로그램·기본 앱·예약 작업)의 변경 잠금은 하나 — 한 도구가 바꾸는 동안 다른 도구의 변경은 BUSY(SPEC-R12 M-10)
    let tools_lock = pcdeck_core::tools::lock::ToolsLock::new();
    crate::dashboard::startup_job::startup(home, &tools_lock);
    // 기본 앱(R12-T3): 서비스 만들기 + 중단된 제거의 행 확정(F-24.8). 시작 프로그램 다음·Windows 설정보다 먼저(세 재확정은 서로의 행을 보지
    // 않는다 — catalog_key 로 가름). 확정할 `pending` 행이 있을 때만 패키지를 열거(읽기)하고 제거는 하지 않는다. 시험 모드는 실제 뒷단을 만들지 않는다
    crate::dashboard::apps_job::startup(home, &tools_lock);
    // 예약 작업(R12-T2): 서비스 만들기 + 중단된 동작의 행 확정(F-24.8). 기본 앱 다음·Windows 설정보다 먼저. 확정할 `pending` 행이 있을 때만 작업을
    // 열거(읽기)하고 바꾸지 않는다. 시험 모드는 실제 뒷단을 만들지 않는다
    crate::dashboard::tasks_job::startup(home, &tools_lock);
    // Windows 설정(R9-T4): 화면 언어 결정(F-36.1) + 엔진 만들기 + 중단된 묶음 확정(F-24.8). 안전 모드에서도 켠다 — 레지스트리를 읽는 일은
    // 사용자가 화면에서 고른 항목뿐이고, 시작 때 하는 일은 `pending` 행 재확정(읽기 + DB 기록)뿐이다. 시험 모드는 실제 뒷단을 만들지 않는다
    crate::dashboard::winset_job::startup(home);
    // 화면 테마(R13-T-A2a, SPEC-R13 D-8): 저장 값 + Windows 고대비·앱 모드 → 지금 테마, ack. 트레이·막대를 만들기 전에 정한다(첫 그리기부터 그 색)
    super::theme_switch::startup();

    // 트레이 (막대를 다시 보이는 길·안전 모드를 푸는 길은 언제나 여기에 있다)
    with(|a| {
        let mut t = Tray::new(main, WM_APP_TRAY, win::monitor_dpi(win::primary_monitor()), super::theme_switch::tray_icon_theme());
        let ok = t.add();
        log(&format!("tray added={ok}"));
        a.tray = Some(t);
    });

    // 전역 단축키 (안전 모드에서는 등록하지 않는다 — 막대가 없다)
    if !no_hotkeys {
        with(|a| {
            for (id, cands) in [(HotkeyId::Glitch, hotkey::GLITCH_CANDIDATES), (HotkeyId::ToggleBar, hotkey::TOGGLE_BAR_CANDIDATES)] {
                let r = hotkey::register(main, id, cands);
                log(&format!("hotkey id={id:?} registered={:?} failures={:?}", r.combo.map(|c| c.label), r.failures));
                if r.combo.is_none() {
                    let status = CapabilityStatus {
                        capability: id.capability().into(),
                        result: ProbeResult::Error,
                        code: r.failures.last().map(|f| i64::from(f.1)),
                    };
                    if let Some(rec) = status.to_event(pcdeck_core::now_ms()) {
                        a.write_event(&rec);
                    }
                }
                a.hotkeys.push(r);
            }
        });
    } else {
        log(&format!("hotkey disabled (safe_mode={safe_mode})"));
    }

    if safe_mode {
        // F-01.10·AC-04: 막대 없이 트레이 + 대시보드 진입점 + 안내.
        log("safe-mode active - the bar is not created (tray: turn off safe mode / open dashboard / quit)");
        with(|a| {
            if let Some(t) = a.tray.as_mut() {
                let shown = t.warn(crate::ui_text::text("native.tray.safe_title"), crate::ui_text::text("native.tray.safe_body"));
                log(&format!("safe-mode notice tray_balloon={shown}"));
            }
        });
        refresh_tray();
        crate::modes_ui::flow::init(home, true, WM_APP_MODE);
        if let Some(opts) = with(|a| a.opts.clone()) {
            super::storage::init(home, &opts, true, win::raw(main), WM_APP_STORAGE);
        }
    } else {
        // 막대
        match bar::create(hinst) {
            Ok(hwnd) => {
                with(|a| a.bar = Some(BarState::new(hwnd, a.drive.clone())));
            }
            Err(e) => {
                log(&format!("bar-create-failed {e} - continuing with the tray only"));
                with(|a| {
                    let rec = EventRecord::new(EventKind::InternalError, Level::Error, Actor::System, pcdeck_core::now_ms())
                        .detail("module", "bar_window")
                        .detail("code", i64::from(e.code));
                    a.write_event(&rec);
                    a.bar_error = Some(e);
                    if let Some(t) = a.tray.as_mut() {
                        t.warn("pcdeck", crate::ui_text::text("native.tray.bar_failed"));
                    }
                });
            }
        }
        bar::relayout(None, "initial");
        apply_settings("startup");
        on_feed();
        check_fullscreen();
        apply_visibility();
        // 작업 모드 엔진(별도 DB 연결·작업 스레드) + 시작 시 복구(F-02.13) — 막대를 만든 뒤라 안내 말풍선을 띄울 자리가 있다
        crate::modes_ui::flow::init(home, false, WM_APP_MODE);
        // 위젯(R2b): 진행 중 타이머·최근 메모 읽기 + 꺼져 있던 사이에 끝난 타이머 알림 한 번(AC-50)
        crate::widgets_ui::init("startup");
        // 음악(R7-S2): 코어 미디어 작업 스레드 하나(MTA). 시험 모드는 가짜 공급자 — 실제 세션을 읽지도 누르지도 않는다(`media_ui` 머리말)
        let real_providers = with(|a| a.opts.test_real_providers).unwrap_or(false);
        crate::media_ui::start(home.mode() == RunMode::Test && !real_providers);
        // 구글 캘린더(R7 S4): 작업 스레드 하나. 기본 꺼짐이면 요청 0(코어 보장). 시험 기능 빌드 + 시험 모드면 가짜 가져오기(`calendar_ui` 머리말)
        let cal_enabled = with(|a| pcdeck_core::calendar::read_enabled(a.db.conn())).unwrap_or(false);
        crate::calendar_ui::start(home, cal_enabled, home.mode() == RunMode::Test && !real_providers);
        // 업데이트 확인(R6 S4·S6): 작업 스레드 하나 — 손잡이는 `dashboard::update_job` 이 쥔다(설정 탭·IF-09 `update.*`·설치기 실행·종료 때 멈춤).
        // 배포처 상수가 빈 빌드는 켜져 있어도 요청 0, `update_check_enabled` 가 0 이어도 요청 0(코어 보장). **시험 모드는 운영 배포처로 가지 않는다**
        // (코어 `start_app` — 시험 입구 폴더가 있는 시험 기능 빌드만 파일 전송자, 아니면 배포처 없음).
        crate::dashboard::update_job::start(home);
        // 저장공간(R3-T4): 엔진 하나 + 시작 순서(원장 복구 → 점검 → 클라우드 미측정 보충)는 그 일만 하는 스레드 하나
        if let Some(opts) = with(|a| a.opts.clone()) {
            super::storage::init(home, &opts, false, win::raw(main), WM_APP_STORAGE);
        }
        // Claude Code 훅 수신기(R4-T2): 이름 있는 파이프 스레드 하나 + 자기 DB 연결. 안전 모드에서는 켜지 않는다
        // (중계기는 공지 파일이 없거나 파이프가 없으면 즉시 끝나므로 Claude Code 에 영향 없음).
        // R4-T4a 시작 조건(F-04.1, T2 ⑤): 칩 설정이 켜져 있고 Claude 홈 폴더가 있을 때만 — 아니면 칩·카드·수신기·세션 폴링
        // 어느 것도 만들지 않는다. 설정이 바뀌면 다음 시작에 반영.
        if crate::claude_ui::init(home, claude_start, false) {
            start_claude_receiver(home);
        } else {
            log("claude-receiver not-started (F-04.1 - chip off or no Claude home)");
        }
        // 내 기기(R5-T6): 안전 모드가 아닐 때만. 새 데이터 폴더면 키·소켓 0.
        start_peers(home);
    }
    unsafe {
        SetTimer(Some(main), MAIN_TICK, TICK_MS, None);
        if test_crash {
            SetTimer(Some(main), TEST_CRASH_TIMER, TEST_CRASH_AFTER_MS, None);
        }
    }
    log(&format!(
        "ready pid={} mode={:?} dpi_awareness_set={dpi_aware} fake={:?} wide_window={} safe_mode={safe_mode} test_crash={test_crash} main=0x{:x}",
        std::process::id(),
        home.mode(),
        with(|a| a.opts.fake).flatten(),
        bar::is_wide(),
        win::raw(main)
    ));

    let mut msg = MSG::default();
    loop {
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    after_loop();
    0
}
