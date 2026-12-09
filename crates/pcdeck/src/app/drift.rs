//! 되돌려짐 점검 예약과 알림 말풍선 (R13 T-C — F-37.2·37.3, SPEC-R13 D-13). 점검 본체는 코어 `Engine::check_drift`(읽기만).
//!
//! - **시점**: 막대를 처음 보인 뒤 60초에 1회(로그인 직후 시작 시간 보호 — N-03), 그 뒤 24시간마다(`winset::drift::next_due`). 막대가 없으면
//!   (안전 모드·만들기 실패) 첫 표시가 없어 점검도 없다. 적용·되돌리기 중이라 `BUSY` 면 1분 뒤 다시.
//! - **스레드**: 주 창 0.5초 틱이 [`on_tick`] 으로 메모리 값만 비교하고, 때가 되면 그 일만 하는 스레드 하나를 띄운다(상시 스레드 0 —
//!   `app/storage.rs` 와 같은 방식). 결과는 다음 틱이 꺼내 말풍선을 띄운다(새 창 메시지 없음).
//! - **설정** `settings_drift_watch`(기본 1): [`apply_setting`] 이 예약에 반영하고 ack(소비 모듈 `winset_engine`). 0 이면 점검 0.
//! - **말풍선**: "설정 N개가 원래대로 돌아갔습니다" + [다시 적용](대시보드 Windows 설정 탭을 연다 — 실행은 그 탭의 일반 적용 흐름, 위험 항목은
//!   경고 창·1회용 토큰) · [무시](그 알림까지 발견한 행 `drift_dismissed=1` + 알림 닫기) · [닫기](알림만 닫기 — 행은 탭에 남음).
//!   **자동 재적용 0** — 이 파일에는 적용을 부르는 길이 없다.

use super::{PendingBubble, log, with};
use crate::notify::model::BubbleSource;
use crate::notify::{self, flow};
use pcdeck_core::alerts::store as alert_store;
use pcdeck_core::error::ErrorCode;
use pcdeck_core::winset::DriftReport;
use pcdeck_core::winset::drift::{BUSY_RETRY_MS, ack_watch, next_due, watch_enabled};
use pcdeck_core::winset::store::drift as drift_store;
use std::sync::{Mutex, MutexGuard, PoisonError};
use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

type Outcome = Result<Option<DriftReport>, ErrorCode>;

struct Sched {
    /// 설정이 켜져 있는가([`apply_setting`] 이 채운다 — 그 전에는 점검하지 않는다)
    enabled: bool,
    first_shown_ms: Option<i64>,
    last_done_ms: Option<i64>,
    retry_at_ms: Option<i64>,
    /// 2초 상한으로 멈춘 곳(다음 회차는 그 다음 항목부터)
    cursor: Option<String>,
    running: bool,
    finished: Option<Outcome>,
}

static SCHED: Mutex<Sched> = Mutex::new(Sched {
    enabled: false,
    first_shown_ms: None,
    last_done_ms: None,
    retry_at_ms: None,
    cursor: None,
    running: false,
    finished: None,
});

fn sched() -> MutexGuard<'static, Sched> {
    SCHED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 설정을 예약에 반영하고(켬·끔) 적용 대기면 ack 한다 — 시작 때와 설정이 바뀔 때(`settings_apply.rs`). 앱 상태를 빌린 안에서 부른다.
pub(super) fn apply_setting(db: &mut pcdeck_core::db::Database) {
    use pcdeck_core::settings::{ApplyState, store};
    let on = watch_enabled(db.conn());
    sched().enabled = on;
    let key = pcdeck_core::settings::defs::SETTINGS_DRIFT_WATCH_KEY;
    if store::entry(db.conn(), key).is_ok_and(|e| e.state == Some(ApplyState::Pending)) {
        match ack_watch(db.conn_mut(), on, pcdeck_core::now_ms()) {
            Ok(o) => log(&format!("setting-ack key={key} effective={} outcome={o:?}", u8::from(on))),
            Err(_) => log(&format!("setting-ack-failed key={key}")),
        }
    }
}

/// 시험 명령 `drift inject`(`test_drift.rs`) 전용: 점검을 **지금 한 번** 걸어 둔다 — 다음 틱(0.5초)이 일반 길(`check_drift`, 읽기만)로 돌린다.
/// 설정이 꺼져 있으면(`enabled=false`) 걸지 않고 `false`. 막대 첫 표시 60초 기다림은 건너뛴다. 시험 기능 빌드·앱 단위 시험에만 있다.
#[cfg(any(test, feature = "test-winset"))]
pub(super) fn request_check_now() -> bool {
    let mut s = sched();
    if !s.enabled {
        return false;
    }
    s.first_shown_ms.get_or_insert(0);
    s.retry_at_ms = Some(0);
    true
}

/// 주 창 틱(0.5초): 끝난 회차를 꺼내 처리하고, 때가 되면 점검 스레드 하나.
pub(super) fn on_tick() {
    let now = pcdeck_core::now_ms();
    let done = sched().finished.take();
    if let Some(outcome) = done {
        finish(outcome, now);
    }
    let (enabled, running, first) = {
        let s = sched();
        (s.enabled, s.running, s.first_shown_ms)
    };
    if !enabled || running {
        return;
    }
    if first.is_none() {
        // 막대 첫 표시(F-37.3) — 보이는 막대가 있을 때부터 60초를 센다
        let shown = with(|a| a.bar.as_ref().is_some_and(|b| unsafe { IsWindowVisible(b.hwnd) }.as_bool())).unwrap_or(false);
        if shown {
            sched().first_shown_ms = Some(now);
            log("winset-drift first-bar-shown (first check in 60s)");
        }
        return;
    }
    let cursor = {
        let mut s = sched();
        let Some(due) = s.retry_at_ms.or_else(|| next_due(s.first_shown_ms, s.last_done_ms)) else { return };
        if now < due {
            return;
        }
        s.running = true;
        s.retry_at_ms = None;
        s.cursor.clone()
    };
    let spawned = std::thread::Builder::new().name("pcdeck-drift".to_owned()).spawn(move || {
        let outcome = crate::dashboard::winset_job::check_drift(cursor).map_err(|e| e.code);
        sched().finished = Some(outcome);
    });
    if let Err(e) = spawned {
        log(&format!("winset-drift spawn-failed err={e}"));
        let mut s = sched();
        s.running = false;
        s.retry_at_ms = Some(now.saturating_add(BUSY_RETRY_MS));
    }
}

/// 한 회차가 끝났다(UI 스레드). 기록에는 수만 — 항목 키·값 없음.
fn finish(outcome: Outcome, now: i64) {
    let alert = {
        let mut s = sched();
        s.running = false;
        match outcome {
            Err(ErrorCode::Busy) => {
                s.retry_at_ms = Some(now.saturating_add(BUSY_RETRY_MS));
                log("winset-drift busy (retry in 60s)");
                None
            }
            Err(code) => {
                s.last_done_ms = Some(now); // 다음 날 다시 — 실패가 막는 상태로 남지 않는다
                log(&format!("winset-drift failed code={}", code.as_str()));
                None
            }
            Ok(None) => {
                s.last_done_ms = Some(now);
                log("winset-drift skipped (off or no service)");
                None
            }
            Ok(Some(r)) => {
                s.last_done_ms = Some(now);
                s.cursor = r.cursor.clone();
                log(&format!(
                    "winset-drift checked={} drifted={} skipped={} deferred={} alert={:?}",
                    r.checked, r.drifted, r.skipped, r.deferred, r.alert_id
                ));
                r.alert_id
            }
        }
    };
    if let Some(id) = alert {
        flow::show_bubble(PendingBubble { id, source: BubbleSource::Drift, reminder: false });
    }
}

/// 말풍선 버튼(`WM_APP_BUBBLE`) — 머리말의 세 버튼. 닫힌 뒤 미뤄 둔 말풍선이 있으면 띄운다.
pub(crate) fn on_bubble_action(act: usize, id: i64) {
    match act {
        notify::ACT_CLOSE => {
            let r = with(|a| alert_store::dismiss(a.db.conn(), id));
            log(&format!("bubble-action act=close id={id} rule=settings_reverted dismissed={r:?}"));
            flow::close_bubble("user_close");
        }
        notify::ACT_LATER => {
            // [무시]: 이 알림을 만들 때까지 발견한 행은 다시 알리지 않는다(F-37.2 `drift_dismissed=1`)
            let r = with(|a| {
                let conn = a.db.conn();
                let created = alert_store::rule_and_created(conn, id).ok().flatten().map(|(_, at)| at);
                let n = created.map(|at| drift_store::dismiss_detected_up_to(conn, at));
                let _ = alert_store::dismiss(conn, id);
                n
            });
            log(&format!("bubble-action act=ignore id={id} rule=settings_reverted rows={r:?}"));
            flow::close_bubble("user_ignore");
        }
        notify::ACT_OPTIMIZE => {
            // [다시 적용]: 탭을 열 뿐 — 실행은 대시보드의 일반 적용 흐름(위험 항목은 경고 창). 알림 행은 그대로
            log(&format!("bubble-action act=open_winset id={id} rule=settings_reverted (nothing is applied here)"));
            flow::close_bubble("open_winset");
            crate::app::perform(crate::app::Action::OpenDashboard(crate::links::DashboardTab::Winset));
        }
        notify::ACT_TIMEOUT => {
            flow::close_bubble("timeout_30s");
        }
        notify::ACT_DPI => {
            flow::close_bubble("dpi_changed");
        }
        _ => log(&format!("bubble-action act={act} id={id} rule=settings_reverted ignored")),
    }
    flow::flush_pending_bubble();
}
