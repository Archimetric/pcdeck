//! 알림 → 말풍선 흐름 (R1-T4) — 알림 엔진 사건을 받아 말풍선을 띄우고·미루고·닫는다. UI 스레드에서만.
//!
//! - [`handle_alert_events`]: `AlertEngine` 이 낸 `Show`·`Closed` 를 창 동작으로 바꾼다.
//! - [`show_bubble`]: 띄울지 판단(발표 모드면 띄우지 않음, 패널이 열렸거나 막대가 안 보이면 미룸) → 창 생성·캡처 제외·표시.
//! - [`flush_pending_bubble`]: 미룬 말풍선을, 그 알림이 아직 떠 있어야 할 때만 띄운다(패널 닫힘·막대 다시 보임).
//! - [`on_bubble_action`]: [닫기]·[1시간 뒤에]·30초 초과·DPI 변경·[일괄 최적화 열기](압박 알림 — 미리보기만, F-18.9) (`WM_APP_BUBBLE`).
//! - 끝난 타이머(R2b, `widgets_ui::on_expired`)도 [`show_bubble`] 로 들어온다(`BubbleSource::Timer`). [닫기] = 막대의 끝남 표시도
//!   지움, 30초 = 말풍선만 닫음(막대 표시는 5분 뒤 저절로). 알림 말풍선이 떠 있을 때 타이머가 끝나면 타이머가 그 자리를 쓰고
//!   알림은 미룬 말풍선으로 돌렸다가 타이머 말풍선이 닫히면 다시 띄운다(알림이 아직 열려 있을 때만).
//! - 내 기기 알림(R5-T7b, `BubbleSource::Peer`)은 `notify::peers` 대기열이 원본이다 — 틱이 맨 앞을 [`show_bubble`] 로 보내고, 버튼은
//!   `peers::on_bubble_action` 이 처리한다(대기열에서 빼는 것은 [닫기]·30초·링크뿐, 덮이거나 DPI 로 닫힌 것은 남아 다시 뜬다).
//! - [`release_alert_blocks`]: 트레이 "알림 다시 받기" (F-00.10 해제 요소).
//!
//! 앱 상태 빌림 규칙은 `app.rs` 머리말 그대로 — 창을 만들고 부수는 호출은 `with` 바깥에서 한다.

use crate::app::{PendingBubble, capture_exclude_for_new_window, log, refresh, with};
use crate::bar;
use crate::notify::model::BubbleSource;
use crate::notify::{self, BubbleState};
use crate::win;
use pcdeck_core::alerts::{AlertEvent, EventRuleKey, store as alert_store};
use pcdeck_core::alerts::engine::CloseReason;
use windows::Win32::Foundation::{HINSTANCE, RECT};
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, GetForegroundWindow, IsWindow, IsWindowVisible};


pub fn handle_alert_events(events: Vec<AlertEvent>) {
    for ev in events {
        log(&format!("alert-event {ev:?}"));
        match ev {
            AlertEvent::Show { id, rule, reminder } => {
                show_bubble(PendingBubble { id, source: BubbleSource::Alert(rule), reminder });
                // R2-T3a: 압박 알림이 새로 열리면 작업 모드 트리거(F-02.14) — 다시 알림은 트리거가 아니다
                if rule == pcdeck_core::alerts::RuleKey::PressureCommit && !reminder {
                    crate::modes_ui::triggers::on_pressure_alert();
                }
            }
            AlertEvent::Closed { id, reason, .. } => {
                let showing = with(|a| {
                    if a.pending_bubble.is_some_and(|p| p.id == id && p.source.rule().is_some()) {
                        a.pending_bubble = None;
                    }
                    a.bubble.as_ref().is_some_and(|b| b.id == id && b.source.rule().is_some())
                });
                if showing == Some(true) {
                    close_bubble(match reason {
                        CloseReason::Expired => "alert_expired",
                        CloseReason::Dismissed => "dismissed",
                        CloseReason::Snoozed => "snoozed",
                    });
                }
            }
        }
    }
}

enum BubblePlan {
    Skip(&'static str),
    Pend(&'static str),
    Show { pill: RECT, dpi: u32, hinst: HINSTANCE },
}

/// 말풍선을 띄운다. 발표 모드면 띄우지 않고(막대 색 변화만 — 커밋은 막대가 이미 "위험" 색, 디스크는 칩이 강제로
/// 나타나 위험 점을 보인다, F-01.15), 패널이 열려 있거나 막대가 안 보이면 미뤄 둔다.
pub fn show_bubble(p: PendingBubble) {
    let plan = with(|a| {
        if a.quitting || a.safe_mode() {
            return BubblePlan::Skip("not_running_bar");
        }
        if a.presentation_active {
            return BubblePlan::Skip("presentation_mode_color_only");
        }
        if a.panel.is_some() {
            a.pending_bubble = Some(p);
            return BubblePlan::Pend("panel_open");
        }
        match a.bar.as_ref() {
            Some(b) if unsafe { IsWindowVisible(b.hwnd) }.as_bool() => {
                BubblePlan::Show { pill: b.geometry.pill_rect(), dpi: b.geometry.dpi, hinst: a.hinst }
            }
            _ => {
                a.pending_bubble = Some(p);
                BubblePlan::Pend("bar_not_visible")
            }
        }
    });
    let (pill, dpi, hinst) = match plan {
        Some(BubblePlan::Show { pill, dpi, hinst }) => (pill, dpi, hinst),
        Some(BubblePlan::Skip(why)) => return log(&format!("bubble-skipped id={} rule={} why={why}", p.id, p.source.name())),
        Some(BubblePlan::Pend(why)) => return log(&format!("bubble-pending id={} rule={} why={why}", p.id, p.source.name())),
        None => return,
    };
    // 내 기기 알림(R5-T7b)은 대기열에서 문구를 만든다 — 이미 닫혀 대기열에 없으면 창을 만들기 전에 그만둔다
    let content = match p.source {
        BubbleSource::Peer(_) => match notify::peers::content_for(p.id) {
            Some(c) => c,
            None => return log(&format!("bubble-skipped id={} rule={} why=not_queued", p.id, p.source.name())),
        },
        // 설정 되돌려짐(R13 T-C): 본문 "설정 N개가 …" 은 알림 행의 키+인자를 지금 언어로 푼 것 — 행이 없으면 띄우지 않는다
        BubbleSource::Drift => match with(|a| alert_store::message_of(a.db.conn(), p.id, pcdeck_core::i18n::current())) {
            Some(Ok(Some(body))) => notify::model::drift_content(body),
            _ => return log(&format!("bubble-skipped id={} rule={} why=no_alert_row", p.id, p.source.name())),
        },
        _ => notify::model::content_for(p.source, p.reminder),
    };
    let replaced = if with(|a| a.bubble.is_some()) == Some(true) { close_bubble("replaced") } else { None };
    let rect = notify::model::bubble_rect(pill, dpi);
    let layout = notify::model::layout(dpi, rect.right - rect.left);
    let hwnd = match notify::create(hinst, &rect, &layout) {
        Ok(h) => h,
        Err(e) => return log(&format!("bubble-create-failed {e}")),
    };
    let aff = capture_exclude_for_new_window(hwnd);
    let text = notify::model::accessible_text(&content);
    with(|a| {
        a.bubble = Some(BubbleState::new(hwnd, p.id, p.source, dpi, layout, content));
        a.pending_bubble = None;
        a.capture.bubble = Some(aff);
        // 타이머 말풍선이 알림 말풍선 자리를 쓰면 알림은 미뤄 둔다(타이머 말풍선이 닫히면 다시 — 머리말)
        if let Some(r) = replaced.filter(|r| r.source.is_alert_row() && !p.source.is_alert_row()) {
            a.pending_bubble = Some(r);
        }
    });
    bar::set_text_and_redraw(hwnd, &text);
    let fg_before = unsafe { GetForegroundWindow() };
    notify::show(hwnd);
    let fg_after = unsafe { GetForegroundWindow() };
    let (kind, rbox) = win::region_box(hwnd);
    log(&format!(
        "bubble-shown id={} rule={} reminder={} hwnd=0x{:x} rect={} rgn_type={kind} rgn_box={} {} {} foreground_changed={}",
        p.id,
        p.source.name(),
        p.reminder,
        win::raw(hwnd),
        win::rect_str(&win::window_rect(hwnd)),
        win::rect_str(&rbox),
        win::describe_styles(hwnd),
        aff.describe(),
        fg_before != fg_after
    ));
    crate::modes_ui::flow::relayout_cards(); // 작업 모드 카드는 알림 말풍선 아래로
}

/// 말풍선 창만 닫는다(알림 행 상태는 부르는 쪽이 정함). 반환 = 닫은 말풍선의 알림.
pub fn close_bubble(reason: &str) -> Option<PendingBubble> {
    let b = with(|a| a.bubble.take()).flatten()?;
    let hwnd = b.hwnd;
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    let alive = unsafe { IsWindow(Some(hwnd)) }.as_bool();
    log(&format!(
        "bubble-destroyed reason={reason} id={} rule={} hwnd=0x{:x} is_window_after={alive}",
        b.id,
        b.source.name(),
        win::raw(hwnd)
    ));
    crate::modes_ui::flow::relayout_cards();
    Some(PendingBubble { id: b.id, source: b.source, reminder: false })
}

/// 미뤄 둔 말풍선 — 그 알림이 아직 떠 있어야 하는 상태(열림, 미룬 시각을 기다리지 않음)일 때만 띄운다.
pub fn flush_pending_bubble() {
    let p = with(|a| {
        let p = a.pending_bubble?;
        let live = match p.source {
            BubbleSource::Alert(rule) => {
                let s = a.alerts.state(rule);
                s.open.is_some_and(|o| o.id == p.id && !(o.snoozed && o.snoozed_until_ms.is_some()))
            }
            // 끝난 타이머: 막대의 끝남 표시가 아직 살아 있을 때만(닫기·5분이 지나면 띄우지 않는다)
            BubbleSource::Timer { .. } => a.widgets.done_live_for(p.id, pcdeck_core::now_ms()),
            // 저장공간 알림(R3-T4)·설정 되돌려짐(R13 T-C): 그 행이 아직 `open` 일 때만
            BubbleSource::Storage(_) | BubbleSource::Drift => {
                matches!(alert_store::row_state(a.db.conn(), p.id), Ok(Some((ref s, ..))) if s == "open")
            }
            // 내 기기 알림(R5-T7b): 아직 대기열에 있을 때만
            BubbleSource::Peer(_) => notify::peers::contains(p.id),
        };
        if !live {
            a.pending_bubble = None;
            return None;
        }
        Some(p)
    })
    .flatten();
    if let Some(p) = p {
        show_bubble(p);
    }
}

/// 말풍선 버튼·시간 초과 (`WM_APP_BUBBLE`).
pub fn on_bubble_action(act: usize) {
    let Some(Some((id, source))) = with(|a| a.bubble.as_ref().map(|b| (b.id, b.source))) else { return };
    if let Some(kind) = source.peer() {
        notify::peers::on_bubble_action(act, id, kind);
        return flush_pending_bubble();
    }
    if let Some(rule) = source.storage() {
        return on_storage_bubble_action(act, id, rule);
    }
    if source == BubbleSource::Drift {
        return crate::app::drift::on_bubble_action(act, id);
    }
    let Some(rule) = source.rule() else { return on_timer_bubble_action(act, id) };
    match act {
        notify::ACT_CLOSE | notify::ACT_LATER => {
            let ev = with(|a| {
                let now = pcdeck_core::now_ms();
                let ev = if act == notify::ACT_CLOSE { a.alerts.dismiss(a.db.conn(), id) } else { a.alerts.snooze(a.db.conn(), id, now) };
                let open = a.alerts.open_count();
                if let Some(c) = a.collector() {
                    c.set_open_alert_count(open);
                }
                if let Some(u) = a.latest.as_mut() {
                    u.overview.open_alert_count = open;
                }
                ev
            })
            .flatten();
            log(&format!("bubble-action act={act} id={id} rule={} result={ev:?}", rule.as_str()));
            close_bubble(if act == notify::ACT_CLOSE { "user_close" } else { "user_later" });
            refresh(); // disk_low 를 닫으면 강제 칩이 사라진다
        }
        notify::ACT_TIMEOUT => {
            close_bubble("timeout_30s");
        }
        notify::ACT_OPTIMIZE => {
            // F-18.9: 알림은 미리보기를 열어 줄 뿐 실행하지 않는다. 알림 행은 그대로 둔다(닫기·미룸이 아님 — 말풍선만 닫음).
            log(&format!("bubble-action act=open_optimize id={id} rule={} (nothing is run - preview only)", rule.as_str()));
            close_bubble("open_optimize");
            crate::app::perform(crate::app::Action::OpenOptimize);
        }
        _ => {
            close_bubble("dpi_changed");
        }
    }
}

/// 타이머 끝 말풍선 (R2b): [닫기] = 막대 끝남 표시까지 지움, 30초·DPI = 말풍선만. 닫힌 뒤 미뤄 둔 알림이 있으면 띄운다.
fn on_timer_bubble_action(act: usize, id: i64) {
    let reason = match act {
        notify::ACT_CLOSE => "user_close",
        notify::ACT_TIMEOUT => "timeout_30s",
        notify::ACT_DPI => "dpi_changed",
        _ => "ignored",
    };
    log(&format!("bubble-action act={act} id={id} rule=timer_done reason={reason}"));
    if reason == "ignored" {
        return; // [1시간 뒤에]·[일괄 최적화 열기] 는 타이머 말풍선에 없다 — 시험 제어가 보내도 아무것도 안 함
    }
    close_bubble(reason);
    if act == notify::ACT_CLOSE {
        crate::widgets_ui::ack_done("bubble_close");
    }
    flush_pending_bubble();
}

/// 저장공간 알림 말풍선(R3-T4): [닫기] = 알림 행 `dismissed`, [저장공간 열기] = 말풍선만 닫고 대시보드 `#storage`(행은 그대로 —
/// 아무것도 고치거나 지우지 않는다), 30초·DPI = 말풍선만. [1시간 뒤에] 는 없다(시험 제어가 보내도 무시).
fn on_storage_bubble_action(act: usize, id: i64, rule: EventRuleKey) {
    match act {
        notify::ACT_CLOSE => {
            let r = with(|a| alert_store::dismiss(a.db.conn(), id));
            log(&format!("bubble-action act=close id={id} rule={} dismissed={r:?}", rule.as_str()));
            close_bubble("user_close");
        }
        notify::ACT_OPTIMIZE => {
            log(&format!("bubble-action act=open_storage id={id} rule={} tab={}", rule.as_str(), rule.link_tab()));
            close_bubble("open_storage");
            crate::app::perform(crate::app::Action::OpenDashboard(crate::links::DashboardTab::Storage));
        }
        notify::ACT_TIMEOUT => {
            close_bubble("timeout_30s");
        }
        notify::ACT_DPI => {
            close_bubble("dpi_changed");
        }
        _ => log(&format!("bubble-action act={act} id={id} rule={} ignored", rule.as_str())),
    }
    flush_pending_bubble();
}

pub fn release_alert_blocks() {
    let events = with(|a| a.alerts.release_blocks(a.db.conn(), pcdeck_core::now_ms())).unwrap_or_default();
    log(&format!("alerts-release events={}", events.len()));
    handle_alert_events(events);
}
