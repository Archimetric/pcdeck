//! 알림 말풍선의 내용·배치 — Win32 호출 없는 순수 계산.
//!
//! 막대(알약) 바로 아래 6 DIP, 너비 = 알약 너비, 높이 90 DIP(본문 두 줄). 위에서 아래로: 제목(색 점 + "메모리 위험") /
//! 본문 한 줄 / 오른쪽 아래 [나중에] [닫기]. 창 사각형 = 이 크기 그대로(투명 여백 없음 — 오버레이 플레이북).
//! 압박 알림(`pressure_commit`, F-01.5)만 왼쪽 아래에 [일괄 최적화 열기](F-18.9 — 미리보기를 열 뿐 실행하지 않는다, R2c-T3a).
//! 저장공간 알림 2종(R3-T4 — `ledger_mismatch` 원장 불일치·`quarantine_volume_detached` 보관함 드라이브 분리)은 같은 자리에
//! [저장공간 열기](대시보드 `#storage` — 여는 것뿐, 아무것도 고치지 않음)와 [닫기]만([1시간 뒤에] 없음 — 24시간 쿨다운 사건형).
//! 타이머 끝(F-10.1, R2b)도 같은 말풍선을 쓴다 — 제목 "타이머 끝", 본문 "25분 타이머가 끝났습니다", [닫기]만([1시간 뒤에] 없음 —
//! `alerts` 행이 아니라 미룰 것이 없다). 발표 모드면 띄우지 않고 막대 색 변화만(F-01.15, `widgets_ui`).

use super::peers_model::PeerKind;
use crate::ui_text;
use crate::win::px;
use pcdeck_core::alerts::{EventRuleKey, RuleKey};
use pcdeck_core::model::GaugeLevel;
use windows::Win32::Foundation::{POINT, RECT};

/// 높이 — 본문 두 줄(영어 알림 문장이 한 줄에 안 들어가 말줄임으로 잘리던 것을 줄바꿈으로, F-36.4)을 위해 72 → 90 DIP.
pub const BUBBLE_H_DIP: f64 = 90.0;
pub const BUBBLE_GAP_DIP: f64 = 6.0;
/// 손대지 않으면 이만큼 뒤 말풍선만 닫는다(알림 행은 `open` 그대로 — 트레이 툴팁·대시보드에 남음).
pub const AUTO_CLOSE_MS: u32 = 30_000;
/// [나중에] 문구 — core `alerts::SNOOZE_MS`(1시간)와 맞춘다. 지금 언어.
pub fn later_label() -> &'static str {
    ui_text::text("native.notify.later")
}

pub fn close_label() -> &'static str {
    ui_text::text("native.modes.card.close")
}

/// 압박 알림의 링크 (F-18.9)
pub fn optimize_label() -> &'static str {
    ui_text::text("native.notify.open_optimize")
}

/// 저장공간 알림의 링크 (R3-T4 — 대시보드 저장공간 탭)
pub fn storage_label() -> &'static str {
    ui_text::text("native.notify.open_storage")
}

/// 설정 되돌려짐 알림의 링크 [다시 적용](R13 T-C — 대시보드 Windows 설정 탭을 연다. 적용은 거기서 일반 흐름으로 — 말풍선은 실행하지 않는다)
pub fn reapply_label() -> &'static str {
    ui_text::text("native.notify.reapply")
}

/// 설정 되돌려짐 알림의 가운데 버튼 [무시]([1시간 뒤에] 자리)
pub fn ignore_label() -> &'static str {
    ui_text::text("native.notify.ignore")
}

/// 알림 규칙의 제목·본문 — 코어 규칙 표(`title_ko`·`message_ko`, 한국어만)의 같은 뜻을 지금 언어로.
fn rule_texts(key: &str) -> (&'static str, &'static str) {
    match key {
        "pressure_commit" => (ui_text::text("native.notify.rule.pressure_commit.title"), ui_text::text("native.notify.rule.pressure_commit.message")),
        "disk_low" => (ui_text::text("native.notify.rule.disk_low.title"), ui_text::text("native.notify.rule.disk_low.message")),
        "ledger_mismatch" => (ui_text::text("native.notify.rule.ledger_mismatch.title"), ui_text::text("native.notify.rule.ledger_mismatch.message")),
        "quarantine_volume_detached" => {
            (ui_text::text("native.notify.rule.volume_detached.title"), ui_text::text("native.notify.rule.volume_detached.message"))
        }
        _ => ("", ""),
    }
}

/// 알림 창 제목 — 지금 언어.
pub fn window_title() -> &'static str {
    ui_text::text("native.notify.title")
}

/// 말풍선이 무엇을 알리는가. `id` 는 알림이면 `alerts.id`, 타이머면 `widget_timers.id` 다(둘을 섞어 비교하지 않는다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BubbleSource {
    Alert(RuleKey),
    /// 끝난 타이머 (분)
    Timer { minutes: i64 },
    /// 저장공간 사건형 알림(R3-T4) — `id` 는 `alerts.id`
    Storage(EventRuleKey),
    /// 내 기기 알림(R5-T7b) — `id` 는 `notify::peers` 대기열 id(알림 행도 타이머도 아니다). 문구·이름은 대기열에 있다.
    Peer(PeerKind),
    /// 설정 되돌려짐(R13 T-C, `settings_reverted`) — `id` 는 `alerts.id`. 본문("설정 N개가 …")은 그 행에 키+인자로 저장돼 있다.
    Drift,
}

impl BubbleSource {
    pub fn name(&self) -> &'static str {
        match self {
            BubbleSource::Alert(r) => r.as_str(),
            BubbleSource::Timer { .. } => "timer_done",
            BubbleSource::Storage(r) => r.as_str(),
            BubbleSource::Peer(k) => k.as_str(),
            BubbleSource::Drift => pcdeck_core::alerts::rule::SETTINGS_REVERTED.key,
        }
    }

    pub fn rule(&self) -> Option<RuleKey> {
        match self {
            BubbleSource::Alert(r) => Some(*r),
            BubbleSource::Timer { .. } | BubbleSource::Storage(_) | BubbleSource::Peer(_) | BubbleSource::Drift => None,
        }
    }

    pub fn peer(&self) -> Option<PeerKind> {
        match self {
            BubbleSource::Peer(k) => Some(*k),
            _ => None,
        }
    }

    pub fn storage(&self) -> Option<EventRuleKey> {
        match self {
            BubbleSource::Storage(r) => Some(*r),
            _ => None,
        }
    }

    /// `alerts` 행에 묶인 말풍선인가(개요 규칙 또는 저장공간 사건형).
    pub fn is_alert_row(&self) -> bool {
        !matches!(self, BubbleSource::Timer { .. } | BubbleSource::Peer(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BubbleButton {
    Close,
    Later,
    /// 왼쪽 아래 링크 — 압박 알림 [일괄 최적화 열기](패널 미리보기 카드, 실행 없음) / 저장공간 알림 [저장공간 열기](대시보드 탭)
    Link,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BubbleContent {
    pub title: String,
    pub body: String,
    /// 머리 기호의 상태. `None` = 정보용(타이머 끝 — 경고가 아니다): 상태 기호 대신 작은 중립 점([`head_mark`]).
    pub level: Option<GaugeLevel>,
    /// 왼쪽 아래 링크 글자(압박 알림 = [일괄 최적화 열기], 저장공간 알림 = [저장공간 열기], 그 밖 없음)
    pub link: Option<&'static str>,
    /// [1시간 뒤에] 를 보일까 (알림만 — 타이머는 미룰 것이 없다)
    pub later: bool,
    /// 가운데 자리에 [1시간 뒤에] 대신 [무시] 를 보일까(설정 되돌려짐 알림만 — 누르면 `ACT_LATER`)
    pub ignore: bool,
}

impl BubbleContent {
    /// 가운데 버튼 글자(없으면 `None`) — [무시] 가 [1시간 뒤에] 보다 앞선다.
    pub fn middle_label(&self) -> Option<&'static str> {
        if self.ignore {
            Some(ignore_label())
        } else if self.later {
            Some(later_label())
        } else {
            None
        }
    }
}

/// 설정 되돌려짐 알림(R13 T-C) — 본문은 그 알림 행에서 지금 언어로 푼 글자(`alerts::store::message_of`). [다시 적용] 링크 + [무시] + [닫기].
pub fn drift_content(body: String) -> BubbleContent {
    BubbleContent {
        title: ui_text::text("native.notify.rule.settings_reverted.title").to_owned(),
        body,
        // 주의 ▲ + 주의색 — 초록 ●(정상)이 아니다. 대시보드 되돌려짐 줄의 주의색 선과 같다(T-F 2, 기호 사전 `level_mark.rs`)
        level: Some(GaugeLevel::Caution),
        link: Some(reapply_label()),
        later: false,
        ignore: true,
    }
}

pub fn content(rule: RuleKey, reminder: bool) -> BubbleContent {
    let spec = rule.spec();
    let (rule_title, rule_message) = rule_texts(spec.key);
    let title = if reminder { ui_text::format("native.notify.reminder", &[("t", rule_title)]) } else { rule_title.to_owned() };
    let level = match rule {
        RuleKey::PressureCommit => GaugeLevel::Danger,
        RuleKey::DiskLow => GaugeLevel::Caution,
    };
    BubbleContent {
        title,
        body: rule_message.to_owned(),
        level: Some(level),
        link: (rule == RuleKey::PressureCommit).then(optimize_label),
        later: true,
        ignore: false,
    }
}

/// 알림·타이머 공통 입구.
pub fn content_for(source: BubbleSource, reminder: bool) -> BubbleContent {
    match source {
        BubbleSource::Alert(rule) => content(rule, reminder),
        BubbleSource::Timer { minutes } => BubbleContent {
            title: ui_text::text("native.widgets.alert_title").to_owned(),
            body: ui_text::format("native.widgets.alert_body", &[("minutes", &minutes.to_string())]),
            level: None,
            link: None,
            later: false,
            ignore: false,
        },
        BubbleSource::Storage(rule) => {
            let spec = rule.spec();
            let (rule_title, rule_message) = rule_texts(spec.key);
            BubbleContent {
                title: rule_title.to_owned(),
                body: rule_message.to_owned(),
                level: Some(match rule {
                    EventRuleKey::LedgerMismatch => GaugeLevel::Caution,
                    EventRuleKey::QuarantineVolumeDetached => GaugeLevel::Normal,
                }),
                link: Some(storage_label()),
                later: false,
                ignore: false,
            }
        }
        // 실제 내용은 대기열의 알림에서 만든다(`notify::peers::content_for`) — 여기는 대기열을 모르는 쪽(시험·덤프)의 자리 표시.
        BubbleSource::Peer(kind) => BubbleContent {
            title: kind.as_str().to_owned(),
            body: String::new(),
            level: Some(GaugeLevel::Unknown),
            link: None,
            later: false,
            ignore: false,
        },
        // 실제 본문은 알림 행에서 푼다(`flow::show_bubble` → [`drift_content`]) — 여기는 행을 모르는 쪽(시험·덤프)의 자리 표시.
        BubbleSource::Drift => drift_content(String::new()),
    }
}

/// 말풍선 머리 기호 — (모양, 색, 칸 대비 크기 %). 상태가 있으면 그 상태의 기호 도형(경고 ▲·위험 원+"!" 구멍 …)을 상태 색으로,
/// 정보용(`None` — 타이머 끝)은 경고처럼 보이지 않게 **작은 중립 점**(강조색 ●, 크기 70%)이다. 기호가 없어지지는 않는다 — 제목 줄 배치가 그대로다.
pub fn head_mark(level: Option<GaugeLevel>) -> (GaugeLevel, (u8, u8, u8), i32) {
    match level {
        Some(l) => (l, crate::theme::level_rgb(l), 120),
        None => (GaugeLevel::Normal, crate::theme::get(crate::theme::Color::Accent), 70),
    }
}

/// 창 텍스트 = 접근성 이름 = 그린 글자.
pub fn accessible_text(c: &BubbleContent) -> String {
    let link = c.link.map(|l| format!("{l} · ")).unwrap_or_default();
    let later = c.middle_label().map(|m| format!("{m} · ")).unwrap_or_default();
    let buttons = format!("{link}{later}{}", close_label());
    ui_text::format("native.notify.accessible", &[("title", &c.title), ("body", &c.body), ("buttons", &buttons)])
}

#[derive(Clone, Debug, PartialEq)]
pub struct BubbleLayout {
    pub w: i32,
    pub h: i32,
    pub dot: RECT,
    pub title: RECT,
    pub body: RECT,
    pub later: RECT,
    pub close: RECT,
    /// [일괄 최적화 열기] 자리 (왼쪽 아래 — 압박 알림에서만 그리고 누른다)
    pub optimize: RECT,
    pub radius: i32,
}

/// `w` = 알약 너비(물리 px).
pub fn layout(dpi: u32, w: i32) -> BubbleLayout {
    let p = |v: f64| px(dpi, v);
    let pad = p(12.0);
    let h = p(BUBBLE_H_DIP);
    let btn_h = p(22.0);
    let btn_y = h - pad / 2 - btn_h;
    let close = RECT { left: w - pad - p(56.0), top: btn_y, right: w - pad, bottom: btn_y + btn_h };
    let later = RECT { left: close.left - p(6.0) - p(76.0), top: btn_y, right: close.left - p(6.0), bottom: btn_y + btn_h };
    let optimize = RECT { left: pad, top: btn_y, right: (pad + p(112.0)).min(later.left - p(6.0)), bottom: btn_y + btn_h };
    BubbleLayout {
        w,
        h,
        dot: RECT { left: pad, top: p(8.0), right: pad + p(10.0), bottom: p(26.0) },
        title: RECT { left: pad + p(16.0), top: p(6.0), right: w - pad, bottom: p(26.0) },
        body: RECT { left: pad, top: p(24.0), right: w - pad, bottom: btn_y },
        later,
        close,
        optimize,
        radius: p(10.0),
    }
}

/// 말풍선 창 사각형: 보이는 알약 바로 아래, 같은 너비·같은 가로 위치.
pub fn bubble_rect(pill: RECT, dpi: u32) -> RECT {
    let top = pill.bottom + px(dpi, BUBBLE_GAP_DIP);
    RECT { left: pill.left, top, right: pill.right, bottom: top + px(dpi, BUBBLE_H_DIP) }
}

pub fn hit(l: &BubbleLayout, c: &BubbleContent, pt: POINT) -> Option<BubbleButton> {
    if crate::win::rect_contains(&l.close, pt) {
        Some(BubbleButton::Close)
    } else if c.middle_label().is_some() && crate::win::rect_contains(&l.later, pt) {
        Some(BubbleButton::Later)
    } else if c.link.is_some() && crate::win::rect_contains(&l.optimize, pt) {
        Some(BubbleButton::Link)
    } else {
        None
    }
}

/// 시험 제어: 글자로 버튼 가운데 지점 찾기.
pub fn button_center(l: &BubbleLayout, c: &BubbleContent, label: &str) -> Option<POINT> {
    let r = if c.middle_label() == Some(label) {
        l.later
    } else if label == close_label() {
        l.close
    } else if c.link == Some(label) {
        l.optimize
    } else {
        return None;
    };
    Some(POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sits_below_pill_with_same_width() {
        let pill = RECT { left: 735, top: 0, right: 1185, bottom: 35 };
        let r = bubble_rect(pill, 120);
        assert_eq!((r.left, r.right), (735, 1185));
        assert_eq!(r.top, 35 + 8);
        assert_eq!(r.bottom - r.top, px(120, BUBBLE_H_DIP)); // 90 DIP x 1.25
    }

    #[test]
    fn layout_fits_and_buttons_hit() {
        for dpi in [96, 120, 144, 192] {
            let w = px(dpi, 360.0);
            let l = layout(dpi, w);
            for r in [l.dot, l.title, l.body, l.later, l.close, l.optimize] {
                assert!(r.left >= 0 && r.right <= l.w && r.top >= 0 && r.bottom <= l.h && r.left < r.right && r.top < r.bottom, "dpi {dpi}: {r:?}");
            }
            assert!(l.later.right <= l.close.left);
            assert!(l.optimize.right <= l.later.left, "링크가 [1시간 뒤에] 와 겹치지 않는다");
            let p = content(RuleKey::PressureCommit, false);
            let d = content(RuleKey::DiskLow, false);
            assert_eq!(hit(&l, &p, POINT { x: l.close.left + 1, y: l.close.top + 1 }), Some(BubbleButton::Close));
            assert_eq!(hit(&l, &p, POINT { x: l.later.right - 1, y: l.later.bottom - 1 }), Some(BubbleButton::Later));
            assert_eq!(hit(&l, &p, POINT { x: 2, y: 2 }), None);
            let o = button_center(&l, &p, optimize_label()).unwrap();
            assert_eq!(hit(&l, &p, o), Some(BubbleButton::Link));
            assert_eq!(hit(&l, &d, o), None, "디스크 알림에는 링크가 없다");
            assert!(button_center(&l, &d, optimize_label()).is_none());
        }
    }

    #[test]
    fn texts() {
        let c = content(RuleKey::PressureCommit, false);
        assert_eq!(c.title, "메모리 위험");
        assert_eq!(c.level, Some(GaugeLevel::Danger));
        assert!(accessible_text(&c).contains("85%"));
        assert!(c.link == Some(optimize_label()) && accessible_text(&c).ends_with("| 일괄 최적화 열기 · 1시간 뒤에 · 닫기"), "F-18.9 링크");
        assert_eq!(content(RuleKey::DiskLow, true).title, "저장 공간 부족 (다시 알림)");
        assert!(content(RuleKey::DiskLow, false).link.is_none());
        assert!(!accessible_text(&content(RuleKey::DiskLow, false)).contains("일괄 최적화"));
    }

    /// 타이머 끝은 정보용 — 경고 ▲ 가 아니라 작은 중립 점(T-B1 넘긴 낮음 ③). 알림 규칙 말풍선은 상태 기호 그대로.
    #[test]
    fn timer_done_head_is_a_small_neutral_dot_not_a_warning_mark() {
        let t = content_for(BubbleSource::Timer { minutes: 25 }, false);
        assert_eq!(t.level, None);
        let (shape, rgb, pct) = head_mark(t.level);
        assert_eq!(shape, GaugeLevel::Normal, "●");
        assert_ne!(shape, GaugeLevel::Caution);
        assert_eq!(rgb, crate::theme::get(crate::theme::Color::Accent));
        assert_ne!(rgb, crate::theme::level_rgb(GaugeLevel::Caution), "주의 색과 다르다");
        assert!(pct < 100, "상태 기호보다 작다");
        let (s, c, p) = head_mark(content(RuleKey::DiskLow, false).level);
        assert_eq!((s, c, p), (GaugeLevel::Caution, crate::theme::level_rgb(GaugeLevel::Caution), 120), "알림은 그대로");
    }

    /// R2b 타이머 끝: [닫기]만 — [1시간 뒤에] 자리를 눌러도 아무것도 아니다, 링크 없음.
    #[test]
    fn timer_done_bubble_has_close_only() {
        let c = content_for(BubbleSource::Timer { minutes: 25 }, false);
        assert_eq!((c.title.as_str(), c.body.as_str()), ("타이머 끝", "25분 타이머가 끝났습니다"));
        assert_eq!(accessible_text(&c), "pcdeck 알림 — 타이머 끝 | 25분 타이머가 끝났습니다 | 닫기");
        let l = layout(96, 360);
        assert_eq!(hit(&l, &c, button_center(&l, &c, close_label()).unwrap()), Some(BubbleButton::Close));
        assert!(button_center(&l, &c, later_label()).is_none());
        assert_eq!(hit(&l, &c, POINT { x: (l.later.left + l.later.right) / 2, y: (l.later.top + l.later.bottom) / 2 }), None);
        assert_eq!(content_for(BubbleSource::Alert(RuleKey::DiskLow), false), content(RuleKey::DiskLow, false));
        assert_eq!(BubbleSource::Timer { minutes: 25 }.rule(), None);
    }

    /// R3-T4 저장공간 알림 2종: [저장공간 열기] + [닫기]만, 문구는 core 규칙 그대로(경로 없음).
    #[test]
    fn storage_bubbles_link_to_the_storage_tab() {
        for rule in EventRuleKey::ALL {
            let src = BubbleSource::Storage(rule);
            let c = content_for(src, false);
            assert_eq!(c.title, rule.spec().title_ko());
            assert_eq!((c.link, c.later), (Some(storage_label()), false));
            assert!(accessible_text(&c).ends_with("| 저장공간 열기 · 닫기"), "{}", accessible_text(&c));
            assert!(!c.body.contains(":\\"), "문구에 경로 없음");
            assert_eq!((src.rule(), src.storage(), src.is_alert_row(), src.name()), (None, Some(rule), true, rule.as_str()));
            assert_eq!(rule.link_tab(), "storage");
            let l = layout(120, px(120, 360.0));
            let p = button_center(&l, &c, storage_label()).unwrap();
            assert_eq!(hit(&l, &c, p), Some(BubbleButton::Link));
            assert!(button_center(&l, &c, later_label()).is_none());
            assert!(button_center(&l, &c, optimize_label()).is_none());
        }
        assert_eq!(content_for(BubbleSource::Storage(EventRuleKey::LedgerMismatch), false).title, "원장 불일치");
        assert!(!BubbleSource::Timer { minutes: 1 }.is_alert_row());
    }

    /// R13 T-C 설정 되돌려짐: [다시 적용] 링크 + 가운데 [무시](누르면 `Later` 자리 = ACT_LATER) + [닫기], [1시간 뒤에] 없음. 알림 행에 묶인 말풍선.
    #[test]
    fn drift_bubble_has_reapply_ignore_and_close() {
        let c = drift_content("설정 2개가 원래대로 돌아갔습니다".to_owned());
        assert_eq!(c.title, "설정이 원래대로 돌아감");
        assert_eq!((c.link, c.middle_label(), c.later), (Some(reapply_label()), Some(ignore_label()), false));
        assert_eq!(accessible_text(&c), "pcdeck 알림 — 설정이 원래대로 돌아감 | 설정 2개가 원래대로 돌아갔습니다 | 다시 적용… · 무시 · 닫기");
        // T-F 2: 머리 기호 = 주의 ▲ + 주의색(초록 ● 정상이 아니다) — 대시보드 "원래대로 돌아간 설정" 줄의 주의색과 같다
        assert_eq!(c.level, Some(GaugeLevel::Caution));
        let (shape, rgb, pct) = head_mark(c.level);
        assert_eq!((shape, rgb, pct), (GaugeLevel::Caution, crate::theme::level_rgb(GaugeLevel::Caution), 120));
        assert_ne!(shape, GaugeLevel::Normal, "정상 기호 ● 가 아니다");
        let src = BubbleSource::Drift;
        assert_eq!((src.rule(), src.storage(), src.peer(), src.is_alert_row(), src.name()), (None, None, None, true, "settings_reverted"));
        for dpi in [96, 120, 144, 192] {
            let l = layout(dpi, px(dpi, 360.0));
            assert_eq!(hit(&l, &c, button_center(&l, &c, reapply_label()).unwrap()), Some(BubbleButton::Link), "dpi {dpi}");
            assert_eq!(hit(&l, &c, button_center(&l, &c, ignore_label()).unwrap()), Some(BubbleButton::Later), "dpi {dpi}");
            assert_eq!(hit(&l, &c, button_center(&l, &c, close_label()).unwrap()), Some(BubbleButton::Close), "dpi {dpi}");
            assert!(button_center(&l, &c, later_label()).is_none(), "[1시간 뒤에] 는 없다");
        }
    }

    /// R5-T7b 내 기기 알림: 알림 행도 타이머도 아니다. [이 PC 도 맞추기] 링크는 [닫기] 와 겹치지 않고, [1시간 뒤에] 는 없다.
    #[test]
    fn peer_bubbles_are_neither_alert_rows_nor_timers() {
        use super::super::peers_model::{PeerKind, hq_label};
        let src = BubbleSource::Peer(PeerKind::HqAnnounced);
        assert_eq!((src.rule(), src.storage(), src.peer(), src.is_alert_row(), src.name()), (None, None, Some(PeerKind::HqAnnounced), false, "peer_hq_announced"));
        assert_eq!(BubbleSource::Alert(RuleKey::DiskLow).peer(), None);
        for dpi in [96, 120, 144, 192] {
            let l = layout(dpi, px(dpi, 360.0));
            let c = BubbleContent {
                title: "메인 변경".into(),
                body: "x".into(),
                level: Some(GaugeLevel::Normal),
                link: Some(hq_label()),
                later: false,
                ignore: false,
            };
            let p = button_center(&l, &c, hq_label()).unwrap();
            assert_eq!(hit(&l, &c, p), Some(BubbleButton::Link), "dpi {dpi}");
            assert!(button_center(&l, &c, later_label()).is_none());
            assert_eq!(hit(&l, &c, POINT { x: (l.later.left + l.later.right) / 2, y: (l.later.top + l.later.bottom) / 2 }), None);
            assert_eq!(hit(&l, &c, button_center(&l, &c, close_label()).unwrap()), Some(BubbleButton::Close));
        }
    }
}
