//! 일괄 최적화 결과 카드의 글 (R2c-T3a, 03 F-18.4·F-18.7) — Win32 호출 없는 순수 계산(단위 시험 대상).
//!
//! 결과 카드 = "커밋 차지 A → B GB · 사용 중 메모리 X → Y GB" + 요약 (① 은 F-18.4 문구 + 5분 뒤 값, ② 는 되돌리기 안내).
//! 단위 GB = 2^30, 소수 한 자리([`crate::text::fmt_gb`]). 미리보기 카드·버튼은 [`super::optimize_model`].
//! (R2c-T4 A3: `optimize_model.rs` 에서 책임 단위로 나눔 — 동작 변화 없음)

use super::card::Card;
use super::model::{CardText, Tone, attention_text, optimize_name, reason_line, step_mark, summary_text};
use super::optimize_model::{BTN_DISMISS, dismiss_label, gb_or_dash};
use super::optimize_text as otext;
use crate::{text, ui_text};
use pcdeck_core::modes::optimize::{OptimizeApplied, Step};

/// 5분 뒤 값의 상태 (① 결과 카드).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recheck {
    /// ② — 해당 없음
    NotApplicable,
    /// 예약됨 (분)
    Waiting { minutes: i64 },
    /// 다시 잰 가용 메모리 바이트
    Filled { minutes: i64, avail: i64 },
    /// 그 시각에 재지 못함(늦음)
    Missed { minutes: i64 },
    Failed { minutes: i64, why: String },
}

/// 결과 카드에 필요한 값.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultView {
    pub applied: OptimizeApplied,
    /// 사용 중 메모리 = 전체 − 가용 (미리보기의 전체 물리 메모리)
    pub total_phys: Option<i64>,
    pub recheck: Recheck,
}

/// F-18.7 "커밋 차지 21.5 → 21.3 GB · 사용 중 메모리 14.9 → 12.1 GB".
pub fn before_after_line(commit: (Option<i64>, Option<i64>), in_use: (Option<i64>, Option<i64>)) -> String {
    ui_text::format(
        "native.optimize.before_after",
        &[
            ("c0", &gb_or_dash(commit.0)),
            ("c1", &gb_or_dash(commit.1)),
            ("m0", &gb_or_dash(in_use.0)),
            ("m1", &gb_or_dash(in_use.1)),
        ],
    )
}

fn in_use(total: Option<i64>, avail: Option<i64>) -> Option<i64> {
    Some(total? - avail?)
}

/// "5분 뒤 사용 중 메모리 Z GB (다시 늘어난 양 W GB)" (F-18.7). 다시 늘어난 양 = 10초 뒤 가용 − 5분 뒤 가용.
pub fn recheck_line(r: &Recheck, avail_after: Option<i64>, total: Option<i64>) -> Option<String> {
    Some(match r {
        Recheck::NotApplicable => return None,
        Recheck::Waiting { minutes } => ui_text::format("native.optimize.recheck.waiting", &[("minutes", &minutes.to_string())]),
        Recheck::Filled { minutes, avail } => {
            let regrow = avail_after.map(|a| a - avail);
            let tail = match regrow {
                Some(w) if w > 0 => ui_text::format("native.optimize.recheck.regrow", &[("gb", &text::fmt_gb(w))]),
                Some(_) => ui_text::text("native.optimize.recheck.no_regrow").to_owned(),
                None => ui_text::text("native.optimize.recheck.unknown_regrow").to_owned(),
            };
            ui_text::format(
                "native.optimize.recheck.filled",
                &[("minutes", &minutes.to_string()), ("gb", &gb_or_dash(in_use(total, Some(*avail)))), ("tail", &tail)],
            )
        }
        Recheck::Missed { minutes } => ui_text::format("native.optimize.recheck.missed", &[("minutes", &minutes.to_string())]),
        Recheck::Failed { minutes, why } => {
            ui_text::format("native.optimize.recheck.failed", &[("minutes", &minutes.to_string()), ("why", why)])
        }
    })
}

/// 결과 카드 (F-18.7 + ① 은 F-18.4 문구 다시, ② 는 되돌리기 안내).
pub fn result_card(v: &ResultView, masked: bool) -> Card {
    let o = &v.applied.outcome;
    let step = v.applied.step;
    let mut lines = Vec::new();
    if o.existing {
        lines.push((ui_text::text("native.optimize.result.existing").to_owned(), Tone::Muted));
    } else {
        lines.push((
            before_after_line(
                (o.commit_before, o.commit_after),
                (in_use(v.total_phys, o.avail_before), in_use(v.total_phys, o.avail_after)),
            ),
            Tone::Normal,
        ));
        lines.push((summary_text(&o.summary), Tone::Normal));
        if !o.summary.needs_attention.is_empty() {
            lines.push((ui_text::format("native.modes.not_forced", &[("a", &attention_text(&o.summary.needs_attention, masked))]), Tone::Warn));
        } else if let Some(r) = reason_line(&o.summary, masked) {
            lines.push((r, Tone::Muted));
        }
    }
    match step {
        Step::Trim => {
            lines.push((otext::trim_notice().to_owned(), Tone::Muted));
            if let Some(l) = recheck_line(&v.recheck, o.avail_after, v.total_phys) {
                lines.push((l, Tone::Normal));
            }
        }
        Step::Close => lines.push((ui_text::format("native.optimize.result.revert_hint", &[("name", optimize_name())]), Tone::Muted)),
    }
    Card::new(
        CardText { title: ui_text::format("native.optimize.result.title", &[("step", step_mark(step))]), lines },
        &[(BTN_DISMISS, dismiss_label(), true)],
    )
}

/// 패널 결과 한 줄.
pub fn result_line(a: &OptimizeApplied) -> String {
    ui_text::format(
        "native.optimize.result.line",
        &[("step", step_mark(a.step)), ("s", &summary_text(&a.outcome.summary))],
    )
}

/// 5분 뒤 값 예약까지의 분 (화면 표시용 — 설정 `optimize_trim_recheck_sec` 이 바뀌어도 맞게, 반올림, 최소 1).
pub fn minutes_until(due_at_ms: i64, now_ms: i64) -> i64 {
    (((due_at_ms - now_ms).max(0) + 30_000) / 60_000).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modes_ui::card::CardKind;
    use crate::modes_ui::optimize_model::memory_now_line;
    use pcdeck_core::modes::summary::ResultSummary;
    use pcdeck_core::modes::{ApplyOutcome, RunState};

    const G: i64 = 1 << 30;

    fn all_text(c: &Card) -> String {
        c.accessible_text(CardKind::Preview)
    }

    fn applied(step: Step, avail_before: i64, avail_after: i64, due: Option<i64>) -> OptimizeApplied {
        OptimizeApplied {
            step,
            outcome: ApplyOutcome {
                run_id: 5,
                state: if step == Step::Trim { RunState::Completed } else { RunState::Active },
                existing: false,
                summary: ResultSummary {
                    success: 3,
                    refused: 1,
                    failed: 0,
                    skipped: 0,
                    asked: 0,
                    items: Vec::new(),
                    needs_attention: Vec::new(),
                    restore_note: None,
                    ask_user: Vec::new(),
                },
                commit_before: Some(21 * G + G / 2),
                commit_after: Some(21 * G + G * 3 / 10 + 100),
                avail_before: Some(avail_before),
                avail_after: Some(avail_after),
            },
            recheck_due_at_ms: due,
        }
    }

    #[test]
    fn trim_result_has_gb_line_notice_and_recheck() {
        // 16 GB 중 가용 1.1 → 3.9 GB: 사용 중 14.9 → 12.1
        let a = applied(Step::Trim, G + G / 10 - 100, 3 * G + G * 9 / 10 - 100, Some(300_000));
        let mut v = ResultView { applied: a, total_phys: Some(16 * G), recheck: Recheck::Waiting { minutes: 5 } };
        let t = all_text(&result_card(&v, false));
        assert!(t.contains("커밋 차지 21.5 → 21.3 GB · 사용 중 메모리 14.9 → 12.1 GB"), "F-18.7 예시와 같은 모양: {t}");
        assert!(t.contains("성공 3 · 거부 1 · 실패 0 · 건너뜀 0"));
        assert!(t.contains(otext::trim_notice()), "결과에도 F-18.4 문구");
        assert!(t.contains("5분 뒤 사용 중 메모리를 한 번 더 잽니다"));
        v.recheck = Recheck::Filled { minutes: 5, avail: 2 * G + G / 2 - 1000 };
        let t = all_text(&result_card(&v, false));
        assert!(t.contains("5분 뒤 사용 중 메모리 13.5 GB (다시 늘어난 양 1.4 GB)"), "{t}");
        v.recheck = Recheck::Missed { minutes: 5 };
        assert!(all_text(&result_card(&v, false)).contains("5분 뒤 값 없음"));
        v.recheck = Recheck::Filled { minutes: 5, avail: 4 * G };
        assert!(all_text(&result_card(&v, false)).contains("다시 늘어나지 않음"));
        assert_eq!(result_card(&v, false).text.title, "일괄 최적화 ① 결과");
    }

    #[test]
    fn close_result_mentions_revert_and_no_notice() {
        let v = ResultView { applied: applied(Step::Close, G, 3 * G, None), total_phys: Some(16 * G), recheck: Recheck::NotApplicable };
        let c = result_card(&v, false);
        let t = all_text(&c);
        assert_eq!(c.text.title, "일괄 최적화 ② 결과");
        assert!(t.contains("[되돌리기]") && !t.contains(otext::trim_notice()) && !t.contains("분 뒤"), "{t}");
        assert!(t.contains("사용 중 메모리 15.0 → 13.0 GB"), "{t}");
        assert_eq!(result_line(&v.applied), "일괄 최적화 ②: 성공 3 · 거부 1 · 실패 0 · 건너뜀 0");
    }

    #[test]
    fn gb_is_two_pow_thirty_one_decimal() {
        assert_eq!(before_after_line((Some(G), Some(G / 2)), (None, Some(100 * G))), "커밋 차지 1.0 → 0.5 GB · 사용 중 메모리 — → 100 GB");
        assert_eq!(memory_now_line(Some(1_500_000_000), None), "지금 커밋 차지 1.3 GB · 사용 중 메모리 — GB", "10^9 가 아니라 2^30");
        assert_eq!(minutes_until(300_000, 10_000), 5);
        assert_eq!(minutes_until(60_000, 10_000), 1);
        assert_eq!(minutes_until(0, 10_000), 1);
    }
}
