//! 값 공급원 — 공급원 선택(실제 수집기 / `--fake-data`)·개요 수신(`WM_APP_FEED`)·수집기에 화면 상태 알리기.
//!
//! 공급원 선택은 [`start_source`] 한 곳. 개요가 오면 [`on_feed`] 가 알림 판정 → 발표 모드 → 막대·패널·트레이 갱신 →
//! 대시보드 푸시 → 말풍선 흐름 순서로 처리한다.

use super::view::apply_refresh;
use super::{App, log, with};
use crate::args::Options;
use crate::feed::{self, FakeSource, Running, UiUpdate};
use crate::notify::flow::{close_bubble, handle_alert_events};
use pcdeck_core::alerts::Input;
use pcdeck_core::collector::{self, CollectorHandle, CollectorOptions};
use pcdeck_core::db::Database;
use pcdeck_core::home::DataHome;
use pcdeck_core::model::Overview;

/// 값 공급원 (`start_source` 한 곳에서 고른다).
pub enum Supplier {
    /// 실제 수집기 (core `collector`) — 기본
    Collector(CollectorHandle),
    /// `--fake-data` (시험·데모)
    Fake(Running),
}

impl Supplier {
    pub(crate) fn collector(&self) -> Option<&CollectorHandle> {
        match self {
            Supplier::Collector(h) => Some(h),
            Supplier::Fake(_) => None,
        }
    }

    pub(super) fn stop(self) {
        match self {
            Supplier::Collector(h) => h.stop(),
            Supplier::Fake(mut r) => r.stop(),
        }
    }
}

impl App {
    pub(crate) fn collector(&self) -> Option<&CollectorHandle> {
        self.supplier.as_ref().and_then(Supplier::collector)
    }
}

/// R1-T5: 대시보드 창이 열리고 닫힐 때 부른다 (`app_self_samples.dashboard_open`).
pub fn set_dashboard_open(open: bool) {
    with(|a| {
        if let Some(c) = a.supplier.as_ref().and_then(Supplier::collector) {
            c.set_dashboard_open(open);
        }
    });
}

/// R1-T5 진단 화면용: 수집기 통계 (가짜 공급원·안전 모드면 None).
#[allow(dead_code)] // R1-T5 연결 지점
pub fn collector_stats() -> Option<collector::CollectorStats> {
    with(|a| a.supplier.as_ref().and_then(Supplier::collector).map(CollectorHandle::stats)).flatten()
}

pub(super) fn on_feed() {
    let r = with(|a| {
        let Some(mut u) = a.feed.latest() else { return (Vec::new(), Vec::new()) };
        // 실제 수집기는 개요만 보낸다 — 프로세스 표는 마지막 표본 시각의 묶음 (패널·발표 모드 auto_apps 용)
        if u.processes.is_none() {
            u.processes = a.collector().and_then(CollectorHandle::latest_processes);
        }
        // 알림 판정 (F-01.5·F-01.13) — 시각 = 지금(벽시계, DB `created_at_ms` 와 같은 기준)
        let events = a.alerts.observe(a.db.conn(), &Input::from(&u.overview), pcdeck_core::now_ms());
        let open = a.alerts.open_count();
        u.overview.open_alert_count = open;
        if let Some(c) = a.collector() {
            c.set_open_alert_count(open);
        }
        a.latest = Some(u);
        a.recompute_presentation();
        (a.refresh_views(), events)
    });
    if let Some((list, events)) = r {
        apply_refresh(list);
        crate::dashboard::on_overview(); // 대시보드가 열려 있고 구독 중이면 같은 개요를 푸시 (홈 값 = 막대 값)
        handle_alert_events(events);
        // `auto_apps` 발표 모드가 방금 켜졌으면 떠 있는 말풍선을 닫는다 (F-01.15)
        if with(|a| a.presentation_active && a.bubble.is_some()) == Some(true) {
            close_bubble("presentation_mode");
        }
        crate::modes_ui::flow::sync_presentation(); // 작업 모드 카드도 같은 규칙
        crate::widgets_ui::sync_note_mask(); // 메모 입력 칸 가림 (auto_apps 발표 모드)
        crate::widgets_ui::on_feed_tick(); // 타이머가 늦게 깼으면(잠자기 뒤 등) 여기서 — 메모리 값만 본다
    }
}

/// 값 공급원 시작 — **공급원 선택은 여기 한 곳**. 기본 = 실제 수집기(core `collector`, 별도 DB 연결),
/// `--fake-data` = 시험용 가짜. 안전 모드에서는 공급원을 띄우지 않는다(어디서 죽는지 모르므로 최소 구성).
pub(super) fn start_source(opts: &Options, home: &DataHome, safe_mode: bool, tx: feed::FeedSender) -> Option<Supplier> {
    if safe_mode {
        log("source none (safe mode - no collector or alerts)");
        return None;
    }
    if let Some(s) = opts.fake {
        return match Running::spawn(Box::new(FakeSource::new(s)), tx) {
            Ok(r) => {
                log(&format!("source fake scenario={s:?}"));
                Some(Supplier::Fake(r))
            }
            Err(e) => {
                log(&format!("source-start-failed err={e}"));
                None
            }
        };
    }
    // 수집기 전용 연결 (WAL — 화면 쪽 연결의 읽기·알림 쓰기와 서로 막지 않는다, core `db` 머리말)
    let db = match Database::open(home, pcdeck_core::APP_VERSION, pcdeck_core::now_ms()) {
        Ok(d) => d,
        Err(e) => {
            log(&format!("collector-db-open-failed err={e} - the bar shows an unknown memory value"));
            return None;
        }
    };
    // 싱크: 틱(5초)마다 개요만 넘긴다 — 막대 표시값·다시 그리기 판단은 화면 쪽 refresh_views 한 곳.
    let sink: collector::Sink = Box::new(move |overview: Overview| {
        let _ = tx.send(UiUpdate { overview, processes: None });
    });
    match collector::spawn(db, CollectorOptions::default(), Some(sink)) {
        Ok(h) => {
            log("source collector (5 s tick, sample interval = sample_interval_sec)");
            Some(Supplier::Collector(h))
        }
        Err(e) => {
            log(&format!("collector-spawn-failed err={e}"));
            None
        }
    }
}
