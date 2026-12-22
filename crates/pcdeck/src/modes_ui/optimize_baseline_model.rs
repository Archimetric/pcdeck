//! 기준 상태로 되돌리기 카드의 글·버튼 (R-048, 03 F-18.11~F-18.14) — Win32 창 호출 없는 계산(단위 시험 대상. 저장 시각만 이 PC 의
//! 시간대로 바꾼다).
//!
//! 일괄 최적화 카드와 같은 자리에서 단계만 바뀐다:
//!
//! | 단계 | 카드 | 버튼 |
//! |---|---|---|
//! | 일괄 최적화 미리보기 | 기존 카드 + 저장한 기준 한 줄([`with_baseline`]) | 둘째 줄에 [기준 상태로](기준이 있을 때) [지금을 기준으로 저장] |
//! | 덮어쓰기 확인 | 지금 기준이 사라진다는 것 | [새 기준으로 바꾸기] [돌아가기] |
//! | 기준 상태 미리보기 | 저장한 기준·지금 값·새로 켠 앱(누르면 체크가 바뀌는 줄)·예상 확보·건드리지 않는 수·저장 안내 | [체크한 앱 닫기] [돌아가기] [닫기] |
//! | 실행 중 | 무엇을 하는 중인지 | [닫기](카드만 닫음) |
//! | 결과 | 전 → 후·기준 값·닫은 수·못 닫은 앱과 이유·① 결과 | [닫기] |
//!
//! - 닫을 수 있는 이름은 core 미리보기가 준 줄뿐이고, 그 줄은 모두 카드에 보인다(core 상한 10줄). 나머지는 "외 N개".
//! - 발표 모드에서는 이름이 가려져 무엇을 닫는지 볼 수 없다 → 줄은 [`crate::text::MASK`] 로 보이고 실행·체크는 막는다(발표 모드를
//!   끄면 바로 쓸 수 있다).

use super::card::Card;
use super::model::{CardText, Tone, attention_text, mask, optimize_name, reason_text};
use super::optimize_model::{BTN_BACK, BTN_DISMISS, Section, back_label, dismiss_label, gb_or_dash, memory_now_line};
use super::optimize_result_model::{Recheck, before_after_line, recheck_line};
use super::optimize_text as otext;
use crate::dashboard::history_job::LocalOffset;
use crate::{text, ui_text};
use pcdeck_core::modes::ActionStatus;
use pcdeck_core::modes::optimize::{BaselineApplied, BaselineLine, BaselinePreview, BaselineSummary, TrimPart, TrimSkip};
use std::collections::BTreeSet;

pub const BTN_OPEN: u8 = 16;
pub const BTN_SAVE: u8 = 17;
pub const BTN_REPLACE: u8 = 18;
pub const BTN_RUN: u8 = 19;
/// 앱 줄의 번호 = `LINE_FIRST + 줄 순서`
pub const LINE_FIRST: u8 = 32;
const LINE_LAST: u8 = LINE_FIRST + pcdeck_core::modes::optimize::baseline::BASELINE_LINES_MAX as u8 - 1;
/// 결과 카드에서 이름으로 보이는 못 닫은 앱 수
const LEFT_MAX: usize = 5;

/// 이 카드 갈래의 번호인가.
pub fn owns(id: u8) -> bool {
    matches!(id, BTN_OPEN..=BTN_RUN | LINE_FIRST..=LINE_LAST)
}

/// 기준 상태 쪽 화면 값 (`OptimizeCtx::baseline`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BaselineUi {
    /// 저장한 기준 — `None` = 읽는 중, `Some(Ok(None))` = 없음
    pub info: Section<Option<BaselineSummary>>,
    pub preview: Section<BaselinePreview>,
    /// 체크를 끈 이름(소문자). 미리보기를 다시 받아도 남긴다 — 꺼 둔 앱이 저절로 다시 체크되지 않게
    pub unchecked: BTreeSet<String>,
    /// 저장 결과·실행 오류 한 줄
    pub note: Option<(String, Tone)>,
    /// 미리보기 요청 번호 — 늦게 온 앞 응답을 버린다
    pub seq: u32,
}

impl BaselineUi {
    pub fn is_checked(&self, l: &BaselineLine) -> bool {
        !self.unchecked.contains(&l.exe_name.to_ascii_lowercase())
    }

    /// 체크된 줄들.
    pub fn picked(&self) -> Vec<&BaselineLine> {
        match &self.preview {
            Some(Ok(p)) => p.lines.iter().filter(|l| self.is_checked(l)).collect(),
            _ => Vec::new(),
        }
    }

    /// 줄 번호의 체크를 바꾼다. 그 줄이 없으면 거짓.
    pub fn toggle(&mut self, id: u8) -> bool {
        let Some(Ok(p)) = &self.preview else { return false };
        let Some(l) = id.checked_sub(LINE_FIRST).and_then(|i| p.lines.get(usize::from(i))) else { return false };
        let key = l.exe_name.to_ascii_lowercase();
        if !self.unchecked.remove(&key) {
            self.unchecked.insert(key);
        }
        true
    }

    /// 실행에 넘길 (토큰, 이름들) — 실행할 수 없으면 `None`.
    pub fn runnable(&self, masked: bool) -> Option<(String, Vec<String>)> {
        let Some(Ok(p)) = &self.preview else { return None };
        let names: Vec<String> = self.picked().iter().map(|l| l.exe_name.clone()).collect();
        (!masked && !names.is_empty()).then(|| p.token.clone().map(|t| (t, names))).flatten()
    }

    /// 기록용 (`optimize dump`).
    pub fn describe(&self) -> String {
        let preview = match &self.preview {
            None => "none".to_owned(),
            Some(Err(e)) => format!("error({e})"),
            Some(Ok(p)) => format!(
                "lines={:?} hidden={} skipped={:?} replaces_run={} token={}",
                p.lines.iter().map(|l| format!("{}:{}:{}", l.exe_name, l.commit_bytes, self.is_checked(l))).collect::<Vec<_>>(),
                p.hidden,
                p.skipped,
                p.replaces_run,
                p.token.is_some()
            ),
        };
        format!("info={:?} preview=[{preview}] note={:?}", self.info, self.note)
    }
}

/// 결과 카드에 필요한 값.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaselineResult {
    pub applied: BaselineApplied,
    pub recheck: Recheck,
}

/// 현지 시각 "2026-12-22 09:10" (읽지 못하면 "—").
pub fn local_stamp(ms: i64) -> String {
    LocalOffset::new()
        .local(ms)
        .map(|t| format!("{:04}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute))
        .unwrap_or_else(|| "—".to_owned())
}

/// "저장한 기준: 2026-12-22 09:10 · 커밋 8.1 GB".
pub fn saved_line(b: &BaselineSummary) -> String {
    ui_text::format("native.optimize.baseline.saved", &[("when", &local_stamp(b.saved_at_ms)), ("commit", &gb_or_dash(b.commit_bytes))])
}

/// 일괄 최적화 미리보기 카드에 기준 한 줄과 둘째 버튼 줄을 붙인다 (F-18.11).
pub fn with_baseline(mut card: Card, b: &BaselineUi) -> Card {
    let lines = &mut card.text.lines;
    lines.push((ui_text::text("native.optimize.baseline.head").to_owned(), Tone::Normal));
    if let Some(n) = &b.note {
        lines.push((format!("  {}", n.0), n.1));
    }
    lines.push(match &b.info {
        None => (ui_text::text("native.optimize.baseline.reading").to_owned(), Tone::Muted),
        Some(Err(why)) => (format!("  {why}"), Tone::Warn),
        Some(Ok(None)) => (ui_text::text("native.optimize.baseline.none").to_owned(), Tone::Muted),
        Some(Ok(Some(s))) => (format!("  {}", saved_line(s)), Tone::Normal),
    });
    let save = (BTN_SAVE, ui_text::text("native.optimize.baseline.btn.save"), matches!(b.info, Some(Ok(_))));
    if matches!(b.info, Some(Ok(Some(_)))) {
        card.with_row(&[(BTN_OPEN, ui_text::text("native.optimize.baseline.btn.open"), true), save])
    } else {
        card.with_row(&[save])
    }
}

/// 덮어쓰기 전 한 번 확인.
pub fn replace_card(b: &BaselineUi) -> Card {
    let mut lines = Vec::new();
    if let Some(Ok(Some(s))) = &b.info {
        lines.push((saved_line(s), Tone::Normal));
    }
    lines.push((ui_text::text("native.optimize.baseline.replace_line").to_owned(), Tone::Warn));
    Card::new(
        CardText { title: ui_text::text("native.optimize.baseline.replace_title").to_owned(), lines },
        &[(BTN_REPLACE, ui_text::text("native.optimize.baseline.btn.replace"), true), (BTN_BACK, back_label(), true)],
    )
}

/// 기준 상태 미리보기 카드 (F-18.12).
pub fn preview_card(b: &BaselineUi, masked: bool) -> Card {
    let mut lines: Vec<(String, Tone)> = Vec::new();
    let mut clicks = Vec::new();
    if let Some(n) = &b.note {
        lines.push(n.clone());
    }
    lines.push((ui_text::text("native.optimize.baseline.nothing_run").to_owned(), Tone::Muted));
    match &b.preview {
        None => lines.push((ui_text::text("native.optimize.building").to_owned(), Tone::Muted)),
        Some(Err(why)) => lines.push((why.clone(), Tone::Warn)),
        Some(Ok(p)) => {
            lines.push((saved_line(&p.baseline), Tone::Normal));
            lines.push((memory_now_line(p.memory.commit_bytes, p.memory.in_use_bytes()), Tone::Normal));
            if p.lines.is_empty() {
                lines.push((ui_text::text("native.optimize.baseline.empty").to_owned(), Tone::Normal));
            } else {
                lines.push(if masked {
                    (ui_text::text("native.optimize.baseline.masked").to_owned(), Tone::Warn)
                } else {
                    (ui_text::text("native.optimize.baseline.hint").to_owned(), Tone::Muted)
                });
                for (l, id) in p.lines.iter().zip(LINE_FIRST..=LINE_LAST) {
                    let on = b.is_checked(l);
                    if !masked {
                        clicks.push((lines.len(), id));
                    }
                    let mark = if on { "■" } else { "□" };
                    let row = format!("{mark} {} · {} GB", mask(&l.exe_name, masked), text::fmt_gb(l.commit_bytes));
                    lines.push((row, if on { Tone::Normal } else { Tone::Muted }));
                }
                if p.hidden > 0 {
                    lines.push((ui_text::format("native.optimize.baseline.hidden", &[("n", &p.hidden.to_string())]), Tone::Muted));
                }
                let picked = b.picked();
                let sum = picked.iter().map(|l| l.commit_bytes).sum();
                lines.push((
                    ui_text::format(
                        "native.optimize.baseline.freed",
                        &[("n", &picked.len().to_string()), ("gb", &text::fmt_gb(sum))],
                    ),
                    Tone::Normal,
                ));
            }
            let s = &p.skipped;
            if s.total() > 0 {
                lines.push((
                    ui_text::format(
                        "native.optimize.baseline.skipped",
                        &[
                            ("total", &s.total().to_string()),
                            ("p", &s.protected.to_string()),
                            ("w", &s.no_window.to_string()),
                            ("a", &s.permission.to_string()),
                        ],
                    ),
                    Tone::Muted,
                ));
            }
            if !p.lines.is_empty() {
                lines.push((otext::row_warning().to_owned(), Tone::Muted));
                lines.push((ui_text::text("native.optimize.baseline.then_trim").to_owned(), Tone::Muted));
                if p.replaces_run {
                    lines.push((
                        ui_text::format("native.optimize.baseline.replaces_run", &[("name", optimize_name())]),
                        Tone::Warn,
                    ));
                }
            }
        }
    }
    let on = b.runnable(masked).is_some();
    let mut card = Card::new(
        CardText { title: ui_text::text("native.optimize.baseline.title").to_owned(), lines },
        &[
            (BTN_RUN, ui_text::text("native.optimize.baseline.btn.run"), on),
            (BTN_BACK, back_label(), true),
            (BTN_DISMISS, dismiss_label(), true),
        ],
    );
    card.clicks = clicks;
    card
}

pub fn running_card() -> Card {
    Card::new(
        CardText {
            title: ui_text::text("native.optimize.baseline.running").to_owned(),
            lines: vec![
                (ui_text::text("native.optimize.running.close").to_owned(), Tone::Normal),
                (ui_text::text("native.optimize.running.close_ask").to_owned(), Tone::Muted),
                (ui_text::text("native.optimize.baseline.running_after").to_owned(), Tone::Muted),
            ],
        },
        &[(BTN_DISMISS, dismiss_label(), true)],
    )
}

fn trim_text(t: &TrimPart) -> (String, Tone) {
    let why = match t {
        TrimPart::Ran { outcome, .. } => {
            let n = outcome.summary.success.to_string();
            return (ui_text::format("native.optimize.baseline.trim_ran", &[("n", &n)]), Tone::Normal);
        }
        TrimPart::Skipped(TrimSkip::Meeting) => ui_text::text("native.optimize.baseline.skip.meeting").to_owned(),
        TrimPart::Skipped(TrimSkip::ModeActive(name)) => {
            ui_text::format("native.optimize.baseline.skip.mode", &[("name", &super::model::display_mode_name(name))])
        }
        TrimPart::Skipped(TrimSkip::Nothing) => ui_text::text("native.optimize.baseline.skip.nothing").to_owned(),
        TrimPart::Skipped(TrimSkip::Failed(_)) => ui_text::text("native.optimize.baseline.skip.failed").to_owned(),
    };
    (ui_text::format("native.optimize.baseline.trim_skipped", &[("why", &why)]), Tone::Muted)
}

/// 결과 카드 (F-18.13).
pub fn result_card(v: &BaselineResult, masked: bool) -> Card {
    let a = &v.applied;
    let used = |avail: Option<i64>| Some(a.total_phys_bytes? - avail?);
    let (commit_after, avail_after) = a.after();
    let b = &a.baseline;
    let mut lines = vec![
        (before_after_line((a.close.commit_before, commit_after), (used(a.close.avail_before), used(avail_after))), Tone::Normal),
        (
            ui_text::format(
                "native.optimize.baseline.result_saved",
                &[("when", &local_stamp(b.saved_at_ms)), ("commit", &gb_or_dash(b.commit_bytes)), ("inuse", &gb_or_dash(b.in_use_bytes))],
            ),
            Tone::Muted,
        ),
        (closed_text(a), Tone::Normal),
    ];
    let s = &a.close.summary;
    let left: Vec<_> = s.items.iter().filter(|i| i.status != ActionStatus::Done).collect();
    for i in left.iter().take(LEFT_MAX) {
        let why = i.reason.as_deref().map(reason_text).unwrap_or_else(|| ui_text::text("native.optimize.skip_default"));
        lines.push((format!("  {} — {why}", mask(&i.target, masked)), Tone::Muted));
    }
    if left.len() > LEFT_MAX {
        lines.push((ui_text::format("native.modes.pv.more", &[("n", &(left.len() - LEFT_MAX).to_string())]), Tone::Muted));
    }
    if !s.needs_attention.is_empty() {
        lines.push((ui_text::format("native.modes.not_forced", &[("a", &attention_text(&s.needs_attention, masked))]), Tone::Warn));
    }
    lines.push(trim_text(&a.trim));
    if let Some(l) = recheck_line(&v.recheck, avail_after, a.total_phys_bytes) {
        lines.push((l, Tone::Normal));
    }
    lines.push((ui_text::format("native.optimize.result.revert_hint", &[("name", optimize_name())]), Tone::Muted));
    Card::new(
        CardText { title: ui_text::text("native.optimize.baseline.result_title").to_owned(), lines },
        &[(BTN_DISMISS, dismiss_label(), true)],
    )
}

fn closed_text(a: &BaselineApplied) -> String {
    let s = &a.close.summary;
    let left = s.items.iter().filter(|i| i.status != ActionStatus::Done).count();
    ui_text::format("native.optimize.baseline.closed", &[("ok", &s.success.to_string()), ("left", &left.to_string())])
}

/// 패널 결과 한 줄.
pub fn result_line(a: &BaselineApplied) -> String {
    ui_text::format("native.optimize.baseline.result_line", &[("s", &closed_text(a))])
}

#[cfg(test)]
#[path = "optimize_baseline_model_tests.rs"]
mod tests;
