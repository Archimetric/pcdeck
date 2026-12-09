//! 다른 회차와 만나는 자리. 알림 말풍선(R1-T4)은 `notify/` + `app.rs`, 대시보드(R1-T5)는 `dashboard/`,
//! 작업 모드 화면(R2-T3a)은 `modes_ui/`.
//!
//! ## R1-T5 — 대시보드 열기
//! 패널 [대시보드 열기]·[설정] 버튼과 트레이 메뉴 "대시보드 열기"(안전 모드 포함) 는 모두 [`open_dashboard`] 하나를
//! 거쳐 `dashboard::open` (WebView2 창, 열 때만)을 부른다. UI 스레드에서 불리고, 앱 상태(`app::with`)를 빌리지 않은
//! 채로 불린다(웹뷰 생성이 메시지를 돌려도 안전).
//!
//! 대시보드 다리(`dashboard/bridge.rs`)가 부르는 앱 쪽 (모두 `crate::app`):
//! - `config.set` 저장 후 → [`crate::app::notify_settings_changed`] (막대가 다시 읽고 ack, 수집기에도 알림)
//! - `safemode.clear` → [`crate::app::clear_safe_mode`]`("dashboard")` → `Payload::SafeModeCleared { was_active }`
//!   (`None` = 판정 파일을 못 씀 → `INTERNAL`). 상태 표시는 [`crate::app::safe_mode_status`] (만료 시각 포함).
//! - 창 열림/닫힘 → [`crate::app::set_dashboard_open`] (`app_self_samples.dashboard_open`)
//! - 진단: 수집기 통계·능력·최근 `app_self_samples` 는 `diagnostics.capabilities` 응답 하나(`RuntimeStatus` 포함)로 간다.
//! - 안전 모드에서는 수집기가 없다(개요·프로세스 값 없음) — 홈 화면은 "측정 꺼짐 — 안전 모드" 를 보여 준다.
//!
//! ## R1-T4 가 쓰는 것 (참고)
//! - 말풍선 위치 = 보이는 알약 바로 아래(`notify::model::bubble_rect`), 캡처 제외 = [`crate::app::capture_exclude_for_new_window`].
//! - 발표 모드면 말풍선 없이 막대 색 변화만(F-01.15) — 커밋은 막대가 이미 "위험" 색, 디스크는 강제 칩의 위험 점.
//!
//! ## R2-T3a — 작업 모드 (대시보드 R2-T3b 가 쓰는 연결 지점)
//! 엔진(`pcdeck_core::modes::Engine`)은 앱이 **하나만** 만든다(`modes_ui::worker`, 별도 DB 연결, 작업 스레드 2개). 만든 직후
//! `dashboard::set_mode_engine(engine.clone())` 으로 같은 `Arc<Engine>` 을 대시보드에 나눠 준다(T3b 가 만든 입구 — 그래서
//! 대시보드가 자기 엔진을 따로 만들지 않고, 복구 대기·진행 중 실행이 패널과 같다). 안전 모드에서는 엔진을 만들지 않으므로
//! 나눠 주지 않는다.
//!
//! 대시보드의 길(R2-T3c — `dashboard/bridge.rs` 머리말 표): 조회·편집은 대시보드 작업 스레드에서 같은 엔진을 직접 부르고,
//! 저장·삭제가 성공하면 UI 스레드에서 [`modes_changed_elsewhere`] 를 불러 막대·패널·트레이·트리거 감시 대상이 새 목록을
//! 읽게 한다. 적용·되돌리기·그대로 두기·완료로 표시·다시 실행은 [`mode_request`] 로 이 앱의 모드 작업 스레드에 보낸다(이
//! 경우는 저절로 다시 읽는다). 카운트다운 취소는 막대 말풍선 전용이라 대시보드에서 받지 않는다.
//!
//! - **[`mode_request`]**`(command, reply)`: IF-09 `modes.*` 명령 한 건(core `ipc::decode_any` 가 준 `ModeRequest.command`)을
//!   작업 스레드로 넘긴다. `reply(Result<ModePayload, CoreError>)` 는 **UI 스레드에서, 앱 상태를 빌리지 않은 채로, 언제나
//!   나중에**(같은 호출 안에서 부르지 않음) 불린다. 응답 문자열은 `Response::ok(id, Payload::Mode(p)).to_json()` /
//!   `Response::error(Some(id), e).to_json()`. 콜백은 `Send` 가 아니어도 된다(웹뷰 개체를 잡아도 됨).
//!   - `modes.apply`·`modes.revert` 는 닫기마다 최대 8초 걸린다 — 그동안 목록·미리보기·후보는 다른 줄에서 계속 답한다.
//!   - 대시보드가 보낸 적용·되돌리기·저장·삭제·그대로 두기도 막대·패널·트레이에 바로 반영된다(이 함수가 끝난 뒤 상태를
//!     다시 읽는다). 결과 말풍선은 띄우지 않는다(대시보드가 결과를 보여 준다) — 막대의 "직접 확인"은 그대로 켠다.
//!   - 안전 모드·엔진 없음: `LOCAL_REFUSED` "안전 모드에서는 작업 모드를 쓸 수 없습니다".
//!   - `modes.apply` 의 `trigger` 는 대시보드에서 언제나 `manual`(미리보기 토큰 필요). 카운트다운 자동 적용은 막대 쪽이 한다.
//! - **[`mode_status`]**: 지금 상태 한눈에(엔진 사용 가능 여부, 진행 중, 적용 중인 실행, 복구 대기 수) — 빌림 중이면 `None`.
//! - **[`on_mode_change`]**`(fn())`: 모드 상태가 바뀔 때마다(목록·실행 기록을 다시 읽은 뒤) UI 스레드에서 불린다. 대시보드가
//!   열려 있을 때 `modes.runs` 를 다시 묻거나 푸시하는 데 쓴다. 같은 함수를 두 번 넣어도 한 번만 불린다.
//! - 패널 [+]·미리보기 [편집] → [`open_dashboard`]`(`[`DashboardTab::Modes`]`)` (페이지 주소 조각 `#modes`).
//!
//! ## R2c-T3a — 일괄 최적화 (대시보드 R2c-T3b 와의 계약)
//! - 대시보드 "일괄 최적화" 탭의 주소 조각은 **`#optimize`** ([`DashboardTab::Optimize`]). 일괄 최적화 카드의 [고르러 가기]
//!   (② 목록이 비었을 때)가 이 탭을 연다. 탭 화면(② 목록 고르기·보호 목록·실행 기록)은 T3b 몫.
//! - **실행(①·② `optimize.apply`)·되돌리기는 패널 카드에서만** 한다(`modes_ui::optimize`). 이 파일에는 대시보드용 일괄 최적화
//!   실행 함수가 없다 — 대시보드는 목록 고르기(`optimize.heavy_list`/`heavy_save`)·보호 목록·기록(`optimize.runs`)만 쓴다.
//!   ② 의 되돌리기는 작업 모드와 같은 실행(`modes.revert` — 막대 "일괄 최적화 ② N분" + 패널·트레이 [되돌리기]).
//! - [`ModeStatus::busy`] 에 `"optimizing"`(① 또는 ② 실행 중)이 더해졌다.

//!
//! ## R3-T4 — 저장공간 (대시보드 R3-T5 와의 계약)
//! - 대시보드 "저장공간" 탭의 주소 조각은 **`#storage`** ([`DashboardTab::Storage`]). 저장공간 알림 말풍선 2종(`ledger_mismatch`
//!   원장 불일치·`quarantine_volume_detached` 보관함 드라이브 분리 — core `alerts::EventRuleKey`)의 [저장공간 열기] 가 이 탭을 연다.
//!   말풍선은 탭을 열 뿐 아무것도 고치거나 지우지 않는다(원장 점검은 읽기만 — F-03.11).
//! - 명령(`storage.*`·`quarantine.*`·`cloud.*`)은 대시보드 다리(`dashboard/bridge.rs` 머리말 "저장공간 명령")가 엔진
//!   (`app::storage_service`)에 넘긴다. 상태·취소는 화면 스레드에서 바로, 나머지는 대시보드 작업 스레드에서. 실행·격리는 화면이
//!   받은 미리보기 토큰으로만 — 막대·패널·트레이·원격 경로에는 저장공간 실행 함수가 없다.

use crate::modes_ui::{self, worker};
use pcdeck_core::error::CoreError;
use pcdeck_core::ipc::modes::{ModeCommand, ModePayload};
use pcdeck_core::modes::RunState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DashboardTab {
    Home,
    Settings,
    Diagnostics,
    /// 작업 모드 탭 (R2-T3b)
    Modes,
    /// 일괄 최적화 탭 (R2c-T3b — ② 목록 고르기·보호 목록·기록)
    Optimize,
    /// 저장공간 탭 (R3-T5 — 주소 조각 `#storage`). 저장공간 알림 말풍선의 [저장공간 열기]가 연다(R3-T4)
    Storage,
    /// Windows 설정 탭 (R9-T4 — 주소 조각 `#winset`). 설정 되돌려짐 알림의 [다시 적용]이 연다(R13 T-C — 적용은 그 탭의 일반 흐름)
    Winset,
}

impl DashboardTab {
    pub fn as_str(self) -> &'static str {
        match self {
            DashboardTab::Home => "home",
            DashboardTab::Settings => "settings",
            DashboardTab::Diagnostics => "diagnostics",
            DashboardTab::Modes => "modes",
            DashboardTab::Optimize => "optimize",
            DashboardTab::Storage => "storage",
            DashboardTab::Winset => "winset",
        }
    }
}

/// 덱 음악 타일 [YouTube Music 열기] (F-10.3 ④, R7-S2): **사용자가 누를 때만** 기본 브라우저로 고정 주소
/// `pcdeck_core::media::YOUTUBE_MUSIC_URL` 을 연다. 앱 자신은 아무 요청도 보내지 않는다(브라우저를 여는 것 — F-00.6 외부 통신 없음 유지).
/// 주소는 코어 상수 하나뿐이고 바깥에서 받은 글자를 넘기지 않는다. 시험 모드에서는 브라우저를 열지 않고 기록만 남긴다(시험이 사람
/// 화면에 브라우저를 띄우지 않게).
///
/// `[문서 대조]` learn.microsoft.com, 2026-11-19 원문 확인(evidence=3):
/// - `ShellExecuteW`(shellapi.h): 반환 값이 32 보다 크면 성공. "COM should be initialized before ShellExecute is called" — 셸 확장이
///   STA 를 요구할 수 있어 문서가 권하는 `CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)` 로 초기화한다
///   (UI 스레드 = 대시보드 WebView2 와 같은 STA — 이미 초기화돼 있으면 S_FALSE, 짝 해제는 하지 않는다: UI 스레드가 끝날 때까지 쓴다).
/// - "Launching Applications": 동사 "open" 은 그 항목의 기본 명령(대부분의 형식에서 기본 동사와 같음).
/// - "Registering an Application to a URI Scheme": ShellExecute 는 주소 체계(https)에 등록된 처리기(= 기본 브라우저)를 실행한다.
/// 이 호출은 막지 않는다(브라우저 시작을 기다리지 않음). 시험 모드에서는 부르지 않으므로 **실기 미실행**(`docs/r7/S1-RESULT.md`).
pub fn open_youtube_music(origin: &str) {
    // 주소는 IF-09 `widgets.media.open_youtube_music` 처리기가 주는 고정 값 하나(코어는 열지 않는다 — 여는 것은 이 함수)
    let url = match crate::media_ui::run(pcdeck_core::ipc::widgets::MediaWidgetCommand::OpenYoutubeMusic) {
        Some(pcdeck_core::ipc::widgets::MediaWidgetPayload::OpenYoutubeMusic { url }) => url,
        _ => pcdeck_core::media::YOUTUBE_MUSIC_URL,
    };
    open_fixed_url(origin, url, "youtube-music-open");
}

/// 덱 오늘 일정 칸 [Google 캘린더 열기] (R-023): [`open_youtube_music`] 와 같은 방식 — **사용자가 누를 때만** 기본 브라우저로 고정 주소
/// `pcdeck_core::calendar::GOOGLE_CALENDAR_URL`(첫 화면 하나) 을 연다. 앱 자신은 아무 요청도 보내지 않는다(브라우저를 여는 것 — F-00.6
/// 외부 통신 없음 유지). 일정 비공개 주소·계정 정보·쿼리 글자를 붙이지 않고, 구글 캘린더 연결(설정) 여부와도 무관하다. 시험 모드에서는
/// 브라우저를 열지 않고 기록만 남긴다.
///
/// `[문서 대조]` ShellExecuteW·COM 초기화·동사 "open"·주소 체계 처리기는 [`open_youtube_music`] 머리말의 learn.microsoft.com 대조와 같다
/// (같은 호출 모양 — 새 의미론 없음). 시험 모드에서는 부르지 않으므로 **실기 미실행**(`docs/r7/R023-RESULT.md`).
pub fn open_google_calendar(origin: &str) {
    open_fixed_url(origin, pcdeck_core::calendar::GOOGLE_CALENDAR_URL, "google-calendar-open");
}

/// 고정 주소를 기본 브라우저로 연다(시험 모드면 기록만). 주소는 호출하는 쪽의 코어 상수 하나 — 바깥에서 받은 글자는 넘기지 않는다.
fn open_fixed_url(origin: &str, url: &str, log_name: &str) {
    let test_mode = crate::app::with(|a| a.control.is_some()).unwrap_or(true);
    if test_mode {
        crate::app::log(&format!("{log_name} origin={origin} url={url} skipped=test_mode"));
        return;
    }
    let _ = unsafe {
        windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED | windows::Win32::System::Com::COINIT_DISABLE_OLE1DDE,
        )
    };
    let u = crate::win::wide(url);
    let r = unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(
            None,
            windows::core::w!("open"),
            windows::core::PCWSTR(u.as_ptr()),
            windows::core::PCWSTR::null(),
            windows::core::PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        )
    };
    crate::app::log(&format!("{log_name} origin={origin} ok={}", r.0 as isize > 32));
}

/// 대시보드를 연다(이미 열려 있으면 앞으로 가져오고 그 탭을 보여 준다).
pub fn open_dashboard(tab: DashboardTab) {
    crate::app::log(&format!("dashboard-open-requested tab={}", tab.as_str()));
    crate::dashboard::open(tab);
}

/// 모드 명령 응답 콜백 (UI 스레드, 빌림 밖, 언제나 나중에).
pub type ModeReply = Box<dyn FnOnce(Result<ModePayload, CoreError>)>;

/// IF-09 `modes.*` 한 건을 작업 스레드로 (머리말 "R2-T3a").
pub fn mode_request(command: ModeCommand, reply: ModeReply) {
    let name = command.name();
    // 적용·되돌리기는 막대·패널에 "적용 중"을 보이고, 끝나면 "직접 확인"·결과 한 줄을 갱신한다(말풍선은 없음).
    let tracked = match &command {
        ModeCommand::Apply { preset_id, .. } => {
            let n = crate::app::with(|a| a.modes.presets.iter().find(|p| p.id == *preset_id).map(|p| p.name.clone()))
                .flatten()
                .unwrap_or_else(|| crate::ui_text::text("native.modes.fallback_name").into());
            crate::app::with(|a| a.modes.busy = Some(modes_ui::model::Busy::Applying(n.clone())));
            Some((true, n))
        }
        ModeCommand::Revert { run_id } => {
            // R2c-T4 T4-2: 일괄 최적화 ② 는 막대·말풍선과 같게 "일괄 최적화 ②" 로
            let n = crate::app::with(|a| {
                a.modes.runs.iter().find(|r| r.run.id == *run_id).map(|r| {
                    modes_ui::model::revert_name(r.run.preset_id, &r.run.preset_name, &a.modes.presets, a.modes.optimize_preset_id)
                })
            })
                .flatten()
                .unwrap_or_else(|| crate::ui_text::text("native.modes.fallback_name").into());
            crate::app::with(|a| a.modes.busy = Some(modes_ui::model::Busy::Reverting(n.clone())));
            Some((false, n))
        }
        _ => None,
    };
    let changes_state = matches!(
        command,
        ModeCommand::Save(_)
            | ModeCommand::Delete { .. }
            | ModeCommand::Keep { .. }
            | ModeCommand::MarkDone { .. }
            | ModeCommand::Relaunch { .. }
    );
    // 대시보드가 [다시 실행] 한 항목은 막대 쪽 "다시 실행할까요?" 말풍선에서 뺀다
    let relaunched = match &command {
        ModeCommand::Relaunch { action_id } => Some(*action_id),
        _ => None,
    };
    crate::app::log(&format!("mode-request-from-dashboard cmd={name}"));
    if tracked.is_some() {
        modes_ui::flow::changed();
    }
    worker::submit(
        worker::Job::Command(command),
        Box::new(move |r| {
            match &tracked {
                Some((true, n)) => modes_ui::flow::on_apply_result(n, &r, false),
                Some((false, n)) => modes_ui::flow::on_revert_result(n, &r, false),
                None => {}
            }
            let resolved = relaunched.filter(|_| r.is_ok());
            reply(r);
            if let Some(action_id) = resolved {
                modes_ui::flow::forget_ask(action_id);
            }
            if changes_state {
                modes_ui::flow::refresh_state();
            }
        }),
    );
}

/// 지금 모드 상태 (대시보드 표시용).
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(dead_code)] // R2-T3b 연결 지점 (머리말)
pub struct ModeStatus {
    /// None = 쓸 수 있음, Some = 쓸 수 없는 이유(안전 모드 등)
    pub unavailable: Option<String>,
    /// 이 앱이 적용·되돌리기·일괄 최적화 실행 중 ("applying"·"reverting"·"optimizing")
    pub busy: Option<&'static str>,
    /// 화면이 다루는 실행 (적용 중·적용됨·되돌리기 실패) — (run_id, preset_id, 모드 이름, 상태, 적용 시각)
    pub current: Option<(i64, Option<i64>, String, RunState, Option<i64>)>,
    /// 복구 안내를 기다리는 실행 수
    pub recovery_pending: usize,
    /// 막대에 보이는 글자 ("수업 모드 12분") — 발표 모드 가림 적용
    pub bar_text: Option<String>,
}

/// 빌림 중(재진입)이면 `None` — 잠시 뒤 다시 묻는다.
#[allow(dead_code)] // R2-T3b 연결 지점 (머리말)
pub fn mode_status() -> Option<ModeStatus> {
    let unavailable = worker::unavailable().map(|u| u.text().to_owned());
    crate::app::with(|a| {
        let m = &a.modes;
        ModeStatus {
            unavailable,
            busy: m.busy.as_ref().map(|b| match b {
                modes_ui::model::Busy::Applying(_) => "applying",
                modes_ui::model::Busy::Reverting(_) => "reverting",
                modes_ui::model::Busy::Optimizing(_) => "optimizing",
            }),
            current: m
                .current_run()
                .map(|r| (r.run.id, r.run.preset_id, r.run.preset_name.clone(), r.run.state, r.run.applied_at_ms)),
            recovery_pending: m.recovery.len(),
            bar_text: m.bar_mode(a.presentation_active, pcdeck_core::now_ms()).map(|b| b.text),
        }
    })
}

/// 대시보드가 엔진을 직접 불러 모드 목록을 바꾼 뒤(저장·삭제 — `dashboard/mod.rs` 의 `WM_DASH_REPLY`, UI 스레드,
/// 빌림 밖) — 막대·패널·트레이가 다시 읽는다.
pub fn modes_changed_elsewhere() {
    modes_ui::flow::refresh_state();
}

/// 모드 상태가 바뀔 때마다 부를 함수를 등록한다 (머리말).
#[allow(dead_code)] // R2-T3b 연결 지점 (머리말)
pub fn on_mode_change(listener: fn()) {
    modes_ui::add_listener(listener);
}
