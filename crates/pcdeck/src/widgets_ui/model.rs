//! 위젯 화면 값 — Win32 호출 없는 순수 계산(단위 시험 대상). 막대 ⑤ 자리 글자, 패널 위젯 칸 글자·버튼, 만료 표시 기간.
//!
//! - 막대 ⑤ 타이머 (03 §2.1): 실행 중 "남은 18분", 일시정지 "멈춤 18분", 끝난 뒤 [`DONE_SHOW_MS`] 동안 "타이머 끝"(주의 색).
//!   발표 모드에서 끝난 표시는 글자 없이 주의 색 점 하나(F-01.15 — 알림은 말풍선 대신 막대 색 변화). 진행 중 글자("남은 18분")는
//!   민감 문자열(세션·폴더·메모·곡·기기 이름)이 아니라 가리지 않는다.
//! - 분은 올림(`Timer::display_minutes`) — 막대는 표시가 바뀌는 분 경계에서만 다시 그린다.
//! - 패널 위젯 칸 (03 §2.2 ⑥): 타이머 줄 + 메모 빠른 입력 + 안내 문구(F-10.2 원문) + 최근 메모 한 줄. 발표 모드면 최근 메모는
//!   "●●●", 입력 칸은 가림 문자(`note_edit`).

use crate::panel::model::PanelButton;
use crate::ui_text;
use pcdeck_core::error::CoreError;
use pcdeck_core::widgets::notes::Note;
use pcdeck_core::widgets::timer::{CHOICES_MINUTES, DEFAULT_MINUTES, MINUTE_MS, Timer, TimerState};

/// 끝난 타이머를 막대에 보이는 시간. 말풍선 [닫기]·타이머 버튼을 누르면 먼저 지운다(탈출구 — 래치 없음).
pub const DONE_SHOW_MS: i64 = 5 * 60_000;
pub const MASK: &str = "●●●";

/// 문구 — 지금 언어(그릴 때마다 찾는다, R13 T-B1).
pub fn note_save_label() -> &'static str {
    ui_text::text("native.widgets.note_save")
}

pub fn pause_label() -> &'static str {
    ui_text::text("native.widgets.pause")
}

pub fn resume_label() -> &'static str {
    ui_text::text("native.widgets.resume")
}

pub fn cancel_label() -> &'static str {
    ui_text::text("native.widgets.cancel")
}

pub fn note_label() -> &'static str {
    ui_text::text("native.widgets.note")
}

pub fn note_none() -> &'static str {
    ui_text::text("native.widgets.note_none")
}

/// 입력 칸 아래 안내 (F-10.2 원문) — 코어 `WARNING_KO` 의 지금 언어판.
pub fn note_warning() -> &'static str {
    ui_text::text("native.widgets.note_warning")
}

/// 메모 저장 뒤 한 마디 — 값으로 들고 있다가 보일 때 지금 언어로 푼다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteStatus {
    Saved,
    Failed(CoreError),
}

impl NoteStatus {
    pub fn text(&self) -> String {
        match self {
            NoteStatus::Saved => ui_text::text("native.widgets.note_saved").to_owned(),
            NoteStatus::Failed(e) => e.message(ui_text::lang()),
        }
    }
}

fn minutes_text(key: &'static str, m: impl std::fmt::Display) -> String {
    ui_text::format(key, &[("m", &m.to_string())])
}

/// 끝난 타이머 표시 (막대 색 변화·패널 한 줄). 앱 메모리에만 있다 — 재시작하면 없다(만료 알림은 한 번).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DoneFlag {
    pub timer_id: i64,
    pub minutes: i64,
    pub until_ms: i64,
}

impl DoneFlag {
    pub fn new(t: &Timer, now_ms: i64) -> DoneFlag {
        DoneFlag { timer_id: t.id, minutes: t.duration_ms / MINUTE_MS, until_ms: now_ms.saturating_add(DONE_SHOW_MS) }
    }

    pub fn live(&self, now_ms: i64) -> bool {
        now_ms < self.until_ms
    }
}

/// 막대 ⑤ 자리.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarTimer {
    pub text: String,
    /// 막대가 좁을 때 대신 쓰는 짧은 글자("18분"·"‖18분"·"끝") — 디스크 칩을 빼도 모자랄 때만(`bar::layout::arrange`)
    pub short: Option<String>,
    /// 끝남 표시(주의 색)
    pub done: bool,
}

pub fn bar_timer(timer: Option<&Timer>, done: Option<&DoneFlag>, masked: bool, now_ms: i64) -> Option<BarTimer> {
    if let Some(t) = timer.filter(|t| t.is_active()) {
        let m = t.display_minutes(now_ms);
        let (text, short) = match t.state {
            TimerState::Paused => (minutes_text("native.widgets.bar_paused", m), minutes_text("native.widgets.bar_paused_short", m)),
            _ => (minutes_text("native.widgets.bar_left", m), minutes_text("native.widgets.bar_left_short", m)),
        };
        return Some(BarTimer { text, short: Some(short), done: false });
    }
    done.filter(|d| d.live(now_ms))?;
    Some(if masked {
        BarTimer { text: "●".to_owned(), short: None, done: true }
    } else {
        BarTimer {
            text: ui_text::text("native.widgets.bar_done").to_owned(),
            short: Some(ui_text::text("native.widgets.bar_done_short").to_owned()),
            done: true,
        }
    })
}

/// 막대 자기 검사의 가장 긴 ⑤ 글자 (`MAX_MINUTES` = 180 → "남은 180분").
pub fn worst_bar_timer() -> BarTimer {
    let m = pcdeck_core::widgets::timer::MAX_MINUTES;
    BarTimer { text: minutes_text("native.widgets.bar_left", m), short: Some(minutes_text("native.widgets.bar_left_short", m)), done: false }
}

/// 패널 위젯 칸.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WidgetPanel {
    /// 타이머 줄 왼쪽 글자
    pub timer_text: String,
    /// 타이머 줄 오른쪽 버튼 (왼쪽 → 오른쪽)
    pub timer_buttons: Vec<(PanelButton, String)>,
    /// 최근 메모 한 줄 ("최근 메모: …" / 가림 / 없음)
    pub note_line: String,
    /// 저장 결과·오류 한 마디 (없으면 None)
    pub note_status: Option<String>,
    /// 발표 모드 — 입력 칸을 가림 문자로
    pub masked: bool,
    /// 위젯을 쓸 수 있는가 (DB 를 못 읽으면 false — 버튼을 그리지 않음)
    pub available: bool,
    /// 덱 타이머 링 (R7-S1) — 진행 중일 때만. 남은 몫·mm:ss 는 그릴 때 시각으로 계산한다(내용 비교가 초마다 흔들리지 않게).
    pub ring: Option<TimerRing>,
}

/// 덱 타이머 링 값 (진행 중 타이머의 고정 값 — 초마다 바뀌지 않는다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimerRing {
    pub duration_ms: i64,
    /// 실행 중이면 끝나는 시각(UTC ms)
    pub ends_at_ms: i64,
    /// 일시정지면 남은 ms
    pub paused_remaining_ms: Option<i64>,
}

impl TimerRing {
    pub fn remaining_ms(&self, now_ms: i64) -> i64 {
        self.paused_remaining_ms.unwrap_or_else(|| self.ends_at_ms.saturating_sub(now_ms)).clamp(0, self.duration_ms.max(0))
    }

    /// 남은 몫 0~1
    pub fn share(&self, now_ms: i64) -> f64 {
        if self.duration_ms <= 0 {
            return 0.0;
        }
        self.remaining_ms(now_ms) as f64 / self.duration_ms as f64
    }

    /// "18:42" — 초 올림(막대의 분 올림과 맞춘다: 남은 0.4초는 "00:01")
    pub fn clock(&self, now_ms: i64) -> String {
        let s = (self.remaining_ms(now_ms) + 999) / 1000;
        format!("{:02}:{:02}", s / 60, s % 60)
    }

    pub fn paused(&self) -> bool {
        self.paused_remaining_ms.is_some()
    }
}

pub fn minutes_label(m: u32) -> String {
    minutes_text("native.widgets.start_choice", m)
}

pub fn panel(
    timer: Option<&Timer>,
    done: Option<&DoneFlag>,
    latest: Option<&Note>,
    status: Option<&NoteStatus>,
    masked: bool,
    now_ms: i64,
) -> WidgetPanel {
    let start_buttons = || CHOICES_MINUTES.iter().map(|m| (PanelButton::TimerStart(*m), minutes_label(*m))).collect::<Vec<_>>();
    let (timer_text, timer_buttons) = match timer.filter(|t| t.is_active()) {
        Some(t) if t.state == TimerState::Paused => (
            minutes_text("native.widgets.panel_paused", t.display_minutes(now_ms)),
            vec![(PanelButton::TimerResume, resume_label().to_owned()), (PanelButton::TimerCancel, cancel_label().to_owned())],
        ),
        Some(t) => (
            minutes_text("native.widgets.panel_running", t.display_minutes(now_ms)),
            vec![(PanelButton::TimerPause, pause_label().to_owned()), (PanelButton::TimerCancel, cancel_label().to_owned())],
        ),
        None => match done.filter(|d| d.live(now_ms)) {
            Some(d) => (minutes_text("native.widgets.panel_done", d.minutes), start_buttons()),
            None => (ui_text::text("native.panel.timer_header").to_owned(), start_buttons()),
        },
    };
    let note_line = match latest {
        Some(_) if masked => format!("{}{MASK}", ui_text::text("native.widgets.note_line_prefix")),
        Some(n) => format!("{}{}", ui_text::text("native.widgets.note_line_prefix"), n.body),
        None => note_none().to_owned(),
    };
    let ring = timer.filter(|t| t.is_active()).map(|t| TimerRing {
        duration_ms: t.duration_ms,
        ends_at_ms: t.ends_at_ms,
        paused_remaining_ms: (t.state == TimerState::Paused).then(|| t.remaining_at(now_ms)),
    });
    WidgetPanel { timer_text, timer_buttons, note_line, note_status: status.map(NoteStatus::text), masked, available: true, ring }
}

/// 패널 창 텍스트(접근성 이름)에 들어갈 위젯 칸 문구 — 그린 글자와 같은 순서.
pub fn accessible_parts(w: &WidgetPanel) -> Vec<String> {
    if !w.available {
        return Vec::new();
    }
    let mut v = vec![w.timer_text.clone()];
    if !w.timer_buttons.is_empty() {
        v.push(w.timer_buttons.iter().map(|(_, l)| l.as_str()).collect::<Vec<_>>().join(" · "));
    }
    v.push(ui_text::format("native.widgets.note_a11y", &[("note", note_label()), ("save", note_save_label())]));
    v.push(note_warning().to_owned());
    v.push(w.note_line.clone());
    if let Some(s) = &w.note_status {
        v.push(s.clone());
    }
    v
}

/// 기본 길이 버튼인가 (강조색)
pub fn is_default_choice(b: PanelButton) -> bool {
    b == PanelButton::TimerStart(DEFAULT_MINUTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_762_400_000_000;

    fn running(minutes: i64, started: i64) -> Timer {
        Timer {
            id: 7,
            duration_ms: minutes * MINUTE_MS,
            started_at_ms: started,
            ends_at_ms: started + minutes * MINUTE_MS,
            remaining_ms: None,
            state: TimerState::Running,
        }
    }

    fn note(body: &str) -> Note {
        Note { id: 3, body: body.into(), pinned: false, created_at_ms: T0, updated_at_ms: T0 }
    }

    #[test]
    fn bar_text_running_paused_done() {
        let t = running(25, T0);
        assert_eq!(bar_timer(Some(&t), None, false, T0 + 7 * MINUTE_MS), Some(BarTimer { text: "남은 18분".into(), short: Some("18분".into()), done: false }));
        assert_eq!(bar_timer(Some(&t), None, true, T0 + 7 * MINUTE_MS).unwrap().text, "남은 18분", "진행 글자는 가리지 않는다");
        let p = Timer { state: TimerState::Paused, remaining_ms: Some(18 * MINUTE_MS), ..t.clone() };
        assert_eq!(bar_timer(Some(&p), None, false, T0 + 99 * MINUTE_MS).unwrap().text, "멈춤 18분");
        assert_eq!(bar_timer(Some(&p), None, false, T0).unwrap().short.as_deref(), Some("‖18분"));
        let d = DoneFlag::new(&t, T0);
        assert_eq!(bar_timer(None, Some(&d), false, T0 + 1), Some(BarTimer { text: "타이머 끝".into(), short: Some("끝".into()), done: true }));
        assert_eq!(bar_timer(None, Some(&d), true, T0 + 1), Some(BarTimer { text: "●".into(), short: None, done: true }), "발표 모드 = 색 변화만");
        assert_eq!(bar_timer(None, Some(&d), false, T0 + DONE_SHOW_MS), None, "5분 뒤 저절로 사라진다");
        assert_eq!(bar_timer(None, None, false, T0), None, "타이머가 없으면 자리도 없다");
    }

    #[test]
    fn panel_rows_and_mask() {
        let idle = panel(None, None, None, None, false, T0);
        assert_eq!(idle.timer_text, "타이머");
        assert_eq!(
            idle.timer_buttons,
            vec![(PanelButton::TimerStart(15), "15분".into()), (PanelButton::TimerStart(25), "25분".into()), (PanelButton::TimerStart(50), "50분".into())]
        );
        assert_eq!(idle.note_line, note_none());
        let t = running(25, T0);
        let run = panel(Some(&t), None, Some(&note("장보기")), Some(&NoteStatus::Saved), false, T0 + 12 * MINUTE_MS);
        assert_eq!(run.timer_text, "타이머 · 남은 13분");
        assert_eq!(run.timer_buttons.iter().map(|(b, _)| *b).collect::<Vec<_>>(), [PanelButton::TimerPause, PanelButton::TimerCancel]);
        assert_eq!(run.note_line, "최근 메모: 장보기");
        let parts = accessible_parts(&run).join(" | ");
        assert!(parts.contains(note_warning()) && parts.contains("저장했습니다") && parts.contains("일시정지 · 취소"), "{parts}");
        let masked = panel(Some(&t), None, Some(&note("장보기")), None, true, T0);
        assert_eq!(masked.note_line, "최근 메모: ●●●");
        assert!(!accessible_parts(&masked).join(" ").contains("장보기"), "AC-54: 발표 모드면 메모 본문이 접근성 문구에도 없다");
        let d = DoneFlag::new(&t, T0);
        assert_eq!(panel(None, Some(&d), None, None, false, T0 + 1).timer_text, "타이머 끝 (25분)");
    }

    /// R7-S1 덱 링: 남은 몫·mm:ss 는 그릴 때 시각으로 (내용 값은 초마다 안 바뀐다). 일시정지면 멈춘 값.
    #[test]
    fn ring_share_and_clock() {
        let t = running(25, T0);
        let p = panel(Some(&t), None, None, None, false, T0);
        let r = p.ring.unwrap();
        assert_eq!(panel(Some(&t), None, None, None, false, T0 + 61_000).ring, Some(r), "진행 중 링 값은 시각과 무관");
        assert_eq!(r.clock(T0), "25:00");
        assert_eq!(r.clock(T0 + 6 * MINUTE_MS + 18_000), "18:42");
        assert_eq!(r.clock(T0 + 25 * MINUTE_MS - 400), "00:01", "초 올림");
        assert_eq!(r.clock(T0 + 30 * MINUTE_MS), "00:00");
        assert!((r.share(T0 + 5 * MINUTE_MS) - 0.8).abs() < 1e-9);
        let paused = Timer { state: TimerState::Paused, remaining_ms: Some(10 * MINUTE_MS), ..t.clone() };
        let pr = panel(Some(&paused), None, None, None, false, T0).ring.unwrap();
        assert!(pr.paused());
        assert_eq!(pr.clock(T0 + 99 * MINUTE_MS), "10:00");
        assert_eq!(panel(None, None, None, None, false, T0).ring, None, "쉬는 타이머는 링 없음");
    }
}
