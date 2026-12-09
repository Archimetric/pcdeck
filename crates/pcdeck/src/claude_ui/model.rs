//! Claude 칩·카드의 글과 색 (순수 — 단위 시험). MASTERPLAN-R4 D-7(칩)·D-8(카드), 03 §2.1 ③·F-04.1·F-04.8·F-01.15.
//!
//! 칩 규칙(D-7):
//! - 숫자 N = `ended` 가 아닌 세션 수. 모두 `unknown` 이면 "Claude ?".
//! - 색: 입력 대기 1개 이상 = 주의 색(주황) / 아니고 작업 중 1개 이상 = 파랑 / 그 밖 = 회색. **색만으로 구분하지 않는다** —
//!   접근성 이름(막대 창 텍스트)에 "Claude 2 — 입력 대기 1, 작업 중 1" 처럼 종류별 수를 적는다.
//! - 짧은 글자 "C N"(색 점은 유지) — 막대가 좁으면 디스크 → 타이머 짧게 → 타이머 → Claude 짧게 순서로 줄인다(`bar/layout.rs`).
//! - 막대에는 숫자와 색만(세션·폴더 이름은 카드에만 — MASTERPLAN-R4 §0 "단위·문구").

use crate::modes_ui::model::{CardText, Tone};
use crate::theme;
use crate::ui_text;
use pcdeck_core::claude::SessionStatus;
use pcdeck_core::model::GaugeLevel;

/// 칩 점 색 역할.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipTone {
    /// 입력 대기 1개 이상 — 주의 색
    Waiting,
    /// 작업 중 1개 이상 — 파랑
    Working,
    /// 완료·유휴·알 수 없음·세션 없음 — 회색
    Quiet,
}

impl ChipTone {
    /// 점 모양 — 색만으로 구분하지 않게 모양도 다르다(SPEC-R13 D-10): 입력 대기 ▲ · 작업 중 ● · 그 밖 ○.
    pub fn glyph(self) -> &'static str {
        match self {
            ChipTone::Waiting => "▲",
            ChipTone::Working => "●",
            ChipTone::Quiet => "○",
        }
    }
}

pub fn tone_rgb(t: ChipTone) -> (u8, u8, u8) {
    match t {
        ChipTone::Waiting => theme::level_rgb(GaugeLevel::Caution),
        // 작업 중 파랑 — 바탕 위 점으로만 쓴다(글자색 아님). 테마 표 `working`
        ChipTone::Working => theme::get(theme::Color::Working),
        ChipTone::Quiet => theme::level_rgb(GaugeLevel::Unknown),
    }
}

/// 상태별 세션 수 (`ended` 는 세지 않는다).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub working: u32,
    pub waiting: u32,
    pub done: u32,
    pub idle: u32,
    pub unknown: u32,
}

impl Counts {
    pub fn from_statuses(it: impl IntoIterator<Item = SessionStatus>) -> Counts {
        let mut c = Counts::default();
        for s in it {
            match s {
                SessionStatus::Working => c.working += 1,
                SessionStatus::WaitingInput => c.waiting += 1,
                SessionStatus::Done => c.done += 1,
                SessionStatus::Idle => c.idle += 1,
                SessionStatus::Unknown => c.unknown += 1,
                SessionStatus::Ended => {}
            }
        }
        c
    }

    pub fn total(&self) -> u32 {
        self.working + self.waiting + self.done + self.idle + self.unknown
    }
}

/// 막대 ③ 자리 값.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaudeChip {
    /// "Claude 2" / "Claude ?"
    pub text: String,
    /// "C 2" / "C ?"
    pub short: String,
    pub tone: ChipTone,
    /// 접근성 이름 조각 "Claude 2 — 입력 대기 1, 작업 중 1"
    pub accessible: String,
    pub counts: Counts,
}

/// 세션 상태 글자 — 지금 언어(색만으로 구분하지 않는다, F-39.4).
pub fn status_text(s: SessionStatus) -> &'static str {
    ui_text::text(match s {
        SessionStatus::Working => "native.session.status.working",
        SessionStatus::WaitingInput => "native.session.status.waiting",
        SessionStatus::Done => "native.session.status.done",
        SessionStatus::Idle => "native.session.status.idle",
        SessionStatus::Ended => "native.session.status.ended",
        SessionStatus::Unknown => "native.session.status.unknown",
    })
}

pub fn chip(c: Counts) -> ClaudeChip {
    let total = c.total();
    let all_unknown = total > 0 && c.unknown == total;
    let n = if all_unknown { "?".to_owned() } else { total.to_string() };
    let tone = if c.waiting > 0 {
        ChipTone::Waiting
    } else if c.working > 0 {
        ChipTone::Working
    } else {
        ChipTone::Quiet
    };
    let parts: Vec<String> = [
        (c.waiting, SessionStatus::WaitingInput),
        (c.working, SessionStatus::Working),
        (c.done, SessionStatus::Done),
        (c.idle, SessionStatus::Idle),
        (c.unknown, SessionStatus::Unknown),
    ]
    .into_iter()
    .filter(|(k, _)| *k > 0)
    .map(|(k, s)| format!("{} {k}", status_text(s)))
    .collect();
    let detail = if parts.is_empty() { ui_text::text("native.session.none").to_owned() } else { parts.join(", ") };
    ClaudeChip {
        text: format!("Claude {n}"),
        short: format!("C {n}"),
        tone,
        accessible: format!("Claude {n} — {detail}"),
        counts: c,
    }
}

/// 가장 넓은 칩(최악 폭 자기 검사·시험) — "Claude 12", 입력 대기 색.
pub fn worst_chip() -> ClaudeChip {
    chip(Counts { waiting: 12, ..Counts::default() })
}

/// 카드 한 줄의 입력.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardRow {
    /// 폴더 이름(코어가 이미 가림 처리한 `cwd_label`) 또는 세션 이름
    pub label: Option<String>,
    pub status: SessionStatus,
    /// 마지막 신호 시각 (Unix ms)
    pub last_seen_ms: i64,
    /// 두 출처 값이 다르면 (훅, 세션 파일) — F-04.7
    pub sources: Option<(SessionStatus, SessionStatus)>,
}

/// 카드에 보이는 최대 줄 수 (D-8).
pub const MAX_ROWS: usize = 6;
pub fn estimate_line() -> &'static str {
    ui_text::text("native.session.estimate")
}

pub fn empty_line() -> &'static str {
    ui_text::text("native.session.empty")
}

/// F-04.9 — 표시까지만
pub fn display_only_line() -> &'static str {
    ui_text::text("native.session.display_only")
}

pub fn btn_close_label() -> &'static str {
    ui_text::text("native.modes.card.close")
}

pub fn btn_settings_label() -> &'static str {
    ui_text::text("native.session.open_settings")
}

fn n_text(key: &'static str, n: i64) -> String {
    ui_text::format(key, &[("n", &n.to_string())])
}

/// "방금" / "N분 전" / "N시간 전" / "N일 전".
pub fn ago(now_ms: i64, at_ms: i64) -> String {
    let d = now_ms.saturating_sub(at_ms).max(0) / 1000;
    if d < 60 {
        ui_text::text("native.session.ago_now").to_owned()
    } else if d < 3600 {
        n_text("native.session.ago_min", d / 60)
    } else if d < 86_400 {
        n_text("native.session.ago_hour", d / 3600)
    } else {
        n_text("native.session.ago_day", d / 86_400)
    }
}

/// 줄 순서: 입력 대기 → 작업 중 → 완료 → 알 수 없음 → 유휴, 같은 상태면 최근 신호 먼저.
fn rank(s: SessionStatus) -> u8 {
    match s {
        SessionStatus::WaitingInput => 0,
        SessionStatus::Working => 1,
        SessionStatus::Done => 2,
        SessionStatus::Unknown => 3,
        SessionStatus::Idle => 4,
        SessionStatus::Ended => 5,
    }
}

pub fn sort_rows(rows: &mut [CardRow]) {
    rows.sort_by(|a, b| rank(a.status).cmp(&rank(b.status)).then(b.last_seen_ms.cmp(&a.last_seen_ms)));
}

/// 카드 글. `rows` 는 `ended` 가 아닌 세션(정렬은 여기서). `masked` = 발표 모드(F-01.15 — 폴더·세션 이름을 "●●●").
pub fn card_text(rows: &[CardRow], estimate: bool, masked: bool, now_ms: i64) -> CardText {
    let mut rows: Vec<CardRow> = rows.iter().filter(|r| r.status != SessionStatus::Ended).cloned().collect();
    sort_rows(&mut rows);
    let mut lines = Vec::new();
    if estimate {
        lines.push((estimate_line().to_owned(), Tone::Muted));
    }
    if rows.is_empty() {
        lines.push((empty_line().to_owned(), Tone::Muted));
    }
    for r in rows.iter().take(MAX_ROWS) {
        let label = if masked {
            crate::text::MASK.to_owned()
        } else {
            r.label.clone().filter(|l| !l.is_empty()).unwrap_or_else(|| ui_text::text("native.session.no_name").to_owned())
        };
        let mut line = format!("{label} · {} · {}", status_text(r.status), ago(now_ms, r.last_seen_ms));
        if let Some((h, f)) = r.sources
            && h != f
        {
            line.push_str(&ui_text::format("native.session.sources", &[("h", status_text(h)), ("f", status_text(f))]));
        }
        let tone = if r.status == SessionStatus::WaitingInput { Tone::Warn } else { Tone::Normal };
        lines.push((line, tone));
    }
    if rows.len() > MAX_ROWS {
        lines.push((crate::agenda_ui::more_text(rows.len() - MAX_ROWS), Tone::Muted));
    }
    lines.push((display_only_line().to_owned(), Tone::Muted));
    CardText { title: ui_text::format("native.session.card_title", &[("n", &rows.len().to_string())]), lines }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SessionStatus::*;

    #[test]
    fn chip_number_color_and_accessible_name() {
        let c = chip(Counts::from_statuses([Working, WaitingInput, Ended, Ended]));
        assert_eq!((c.text.as_str(), c.short.as_str(), c.tone), ("Claude 2", "C 2", ChipTone::Waiting));
        assert_eq!(c.accessible, "Claude 2 — 입력 대기 1, 작업 중 1");
        let c = chip(Counts::from_statuses([Working, Idle]));
        assert_eq!((c.text.as_str(), c.tone), ("Claude 2", ChipTone::Working));
        let c = chip(Counts::from_statuses([Done, Idle, Unknown]));
        assert_eq!((c.text.as_str(), c.tone), ("Claude 3", ChipTone::Quiet));
        assert_eq!(c.accessible, "Claude 3 — 완료 1, 유휴 1, 알 수 없음 1");
        // 모두 알 수 없음 → "?"
        let c = chip(Counts::from_statuses([Unknown, Unknown]));
        assert_eq!((c.text.as_str(), c.short.as_str(), c.tone), ("Claude ?", "C ?", ChipTone::Quiet));
        assert_eq!(c.accessible, "Claude ? — 알 수 없음 2");
        // 세션 없음
        let c = chip(Counts::from_statuses([Ended]));
        assert_eq!((c.text.as_str(), c.accessible.as_str()), ("Claude 0", "Claude 0 — 열린 세션 없음"));
        assert_eq!(worst_chip().text, "Claude 12");
    }

    /// 색만으로 구분하지 않는다: 세 색의 칩은 접근성 이름이 서로 다르고, 색 이름이 아니라 상태 글자를 담는다.
    #[test]
    fn tones_are_distinct_and_named_in_text() {
        let w = chip(Counts { waiting: 1, ..Counts::default() });
        let k = chip(Counts { working: 1, ..Counts::default() });
        let q = chip(Counts { idle: 1, ..Counts::default() });
        assert!(w.accessible.contains("입력 대기") && k.accessible.contains("작업 중") && q.accessible.contains("유휴"));
        let rgbs = [tone_rgb(w.tone), tone_rgb(k.tone), tone_rgb(q.tone)];
        assert!(rgbs[0] != rgbs[1] && rgbs[1] != rgbs[2] && rgbs[0] != rgbs[2]);
    }

    #[test]
    fn ago_buckets() {
        assert_eq!(ago(100_000, 100_000 - 5_000), "방금");
        assert_eq!(ago(10_000_000, 10_000_000 - 3 * 60_000), "3분 전");
        assert_eq!(ago(100_000_000, 100_000_000 - 2 * 3_600_000), "2시간 전");
        assert_eq!(ago(1_000_000_000, 1_000_000_000 - 3 * 86_400_000), "3일 전");
        assert_eq!(ago(0, 5_000), "방금", "시계가 거꾸로여도 음수 없음");
    }

    fn row(label: &str, status: SessionStatus, ago_min: i64) -> CardRow {
        CardRow { label: Some(label.into()), status, last_seen_ms: 10_000_000 - ago_min * 60_000, sources: None }
    }

    #[test]
    fn card_rows_sorted_capped_and_masked() {
        let now = 10_000_000;
        let mut rows = vec![row("idle-a", Idle, 1), row("work-a", Working, 2), row("wait-a", WaitingInput, 9), row("gone", Ended, 0)];
        rows[0].sources = Some((Idle, Working));
        let t = card_text(&rows, true, false, now);
        assert_eq!(t.title, "Claude 세션 3");
        let texts: Vec<&str> = t.lines.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(
            texts,
            [
                estimate_line(),
                "wait-a · 입력 대기 · 9분 전",
                "work-a · 작업 중 · 2분 전",
                "idle-a · 유휴 · 1분 전 (훅 유휴 / 세션 파일 작업 중)",
                display_only_line()
            ]
        );
        assert_eq!(t.lines[1].1, Tone::Warn);
        // 발표 모드: 이름 가림(접근성 = 그린 글자이므로 창 텍스트에도 없다)
        let m = card_text(&rows, false, true, now);
        assert!(m.lines.iter().all(|(l, _)| !l.contains("wait-a") && !l.contains("work-a") && !l.contains("idle-a")));
        assert!(m.lines.iter().filter(|(l, _)| l.starts_with(crate::text::MASK)).count() == 3);
        // 6줄 상한 + "외 N개"
        let many: Vec<CardRow> = (0..9).map(|i| row(&format!("s{i}"), Idle, i)).collect();
        let t = card_text(&many, false, false, now);
        assert_eq!(t.lines.iter().filter(|(l, _)| l.contains(" · 유휴 · ")).count(), MAX_ROWS);
        assert!(t.lines.iter().any(|(l, _)| l == "외 3개"));
        // 세션 없음
        let t = card_text(&[], false, false, now);
        assert_eq!(t.lines[0].0, empty_line());
        assert_eq!(t.title, "Claude 세션 0");
    }
}
