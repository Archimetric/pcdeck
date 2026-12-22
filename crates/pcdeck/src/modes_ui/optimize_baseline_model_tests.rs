//! 기준 상태 카드 시험 (R-048) — 글·버튼·체크·막대 너비 안 배치.

use super::*;
use crate::modes_ui::card::{self, CardKind};
use crate::modes_ui::optimize_model as om;
use crate::text::MASK;
use crate::win::px;
use pcdeck_core::i18n::Lang;
use pcdeck_core::modes::optimize::baseline::BASELINE_LINES_MAX;
use pcdeck_core::modes::optimize::{BaselineSkipped, MemoryNow};
use pcdeck_core::modes::summary::{ResultSummary, SummaryItem};
use pcdeck_core::modes::{ApplyOutcome, RunState};

const G: i64 = 1 << 30;
const SAVED_MS: i64 = 1_766_362_200_000;

fn summary() -> BaselineSummary {
    BaselineSummary { saved_at_ms: SAVED_MS, commit_bytes: Some(8 * G), in_use_bytes: Some(5 * G), name_count: 90 }
}

fn ui(lines: &[(&str, i64)]) -> BaselineUi {
    BaselineUi {
        info: Some(Ok(Some(summary()))),
        preview: Some(Ok(BaselinePreview {
            baseline: summary(),
            lines: lines.iter().map(|(n, gb)| BaselineLine { exe_name: (*n).into(), commit_bytes: gb * G }).collect(),
            hidden: 0,
            skipped: BaselineSkipped { protected: 2, no_window: 5, permission: 1 },
            replaces_run: false,
            token: (!lines.is_empty()).then(|| "ob1".to_owned()),
            memory: MemoryNow { commit_bytes: Some(20 * G), avail_phys_bytes: Some(4 * G), total_phys_bytes: Some(16 * G) },
        })),
        ..BaselineUi::default()
    }
}

fn edit(b: &mut BaselineUi, f: impl FnOnce(&mut BaselinePreview)) {
    if let Some(Ok(p)) = &mut b.preview {
        f(p);
    }
}

fn all(c: &Card) -> String {
    c.accessible_text(CardKind::Preview)
}

fn labels(c: &Card) -> Vec<(&str, bool)> {
    c.buttons.iter().map(|b| (b.label.as_str(), b.enabled)).collect()
}

#[test]
fn main_card_offers_save_and_only_then_the_way_back() {
    let base = || om::preview_card(&None, &None, false, None);
    let c = with_baseline(base(), &BaselineUi::default());
    assert_eq!(labels(&c).last(), Some(&("지금을 기준으로 저장", false)), "읽는 중에는 저장도 꺼 둔다");
    let none = BaselineUi { info: Some(Ok(None)), ..BaselineUi::default() };
    let c = with_baseline(base(), &none);
    assert_eq!(labels(&c)[3..], [("지금을 기준으로 저장", true)]);
    assert!(all(&c).contains("저장한 기준이 없습니다"));
    let c = with_baseline(base(), &ui(&[]));
    assert_eq!(labels(&c)[3..], [("기준 상태로", true), ("지금을 기준으로 저장", true)]);
    assert!(all(&c).contains(&format!("저장한 기준: {} · 커밋 8.0 GB", local_stamp(SAVED_MS))), "{}", all(&c));
    assert!(local_stamp(SAVED_MS).starts_with("2025-12-2"), "{}", local_stamp(SAVED_MS));
    let bad = BaselineUi { info: Some(Err("읽지 못함".into())), ..BaselineUi::default() };
    assert_eq!(labels(&with_baseline(base(), &bad))[3..], [("지금을 기준으로 저장", false)]);
}

#[test]
fn replacing_asks_once_and_says_what_is_lost() {
    let c = replace_card(&ui(&[]));
    assert_eq!(labels(&c), [("새 기준으로 바꾸기", true), ("돌아가기", true)]);
    assert!(all(&c).contains("앞서 저장한 기준은 사라집니다"));
}

#[test]
fn every_closable_app_starts_checked_and_lines_toggle_the_estimate() {
    let mut b = ui(&[("big.exe", 3), ("small.exe", 1)]);
    edit(&mut b, |p| p.hidden = 4);
    let c = preview_card(&b, false);
    let t = all(&c);
    for want in [
        "아직 아무것도 닫지 않았습니다",
        "■ big.exe · 3.0 GB",
        "■ small.exe · 1.0 GB",
        "외 4개 — 이번에는 닫지 않습니다",
        "체크 2개 · 예상 확보 커밋 4.0 GB",
        "건드리지 않음 8개 (보호 2 · 보이는 창 없음 5 · 권한 1)",
        "지금 커밋 차지 20.0 GB · 사용 중 메모리 12.0 GB",
        otext::row_warning(),
    ] {
        assert!(t.contains(want), "{want}: {t}");
    }
    assert!(!t.contains("더 이상 되돌릴 수 없습니다"));
    assert_eq!(labels(&c), [("체크한 앱 닫기", true), ("돌아가기", true), ("닫기", true)]);
    // 보이는 앱 줄과 누를 수 있는 줄이 하나씩 맞는다
    assert_eq!(c.clicks.len(), 2);
    for (i, id) in &c.clicks {
        assert!(c.text.lines[*i].0.starts_with('■') && owns(*id));
    }
    assert!(b.toggle(LINE_FIRST));
    let t = all(&preview_card(&b, false));
    assert!(t.contains("□ big.exe") && t.contains("■ small.exe") && t.contains("체크 1개 · 예상 확보 커밋 1.0 GB"), "{t}");
    assert_eq!(b.runnable(false), Some(("ob1".into(), vec!["small.exe".into()])), "체크를 끈 이름은 넘기지 않는다");
    assert!(b.toggle(LINE_FIRST + 1));
    assert_eq!(b.runnable(false), None);
    assert!(!preview_card(&b, false).buttons[0].enabled, "아무것도 체크하지 않으면 실행할 수 없다");
    assert!(b.toggle(LINE_FIRST) && b.is_checked(&BaselineLine { exe_name: "BIG.exe".into(), commit_bytes: 0 }));
    assert!(!b.toggle(LINE_FIRST + 2) && !b.toggle(BTN_RUN), "없는 줄");
}

#[test]
fn a_fresh_preview_keeps_what_the_user_unchecked() {
    let mut b = ui(&[("big.exe", 3), ("small.exe", 1)]);
    b.toggle(LINE_FIRST);
    b.preview = ui(&[("small.exe", 1), ("Big.exe", 3), ("later.exe", 1)]).preview; // 순서·표기가 달라져도
    assert_eq!(b.runnable(false).unwrap().1, ["small.exe", "later.exe"]);
}

#[test]
fn an_earlier_run_is_announced_and_nothing_new_disables_the_run() {
    let mut b = ui(&[("a.exe", 1)]);
    edit(&mut b, |p| p.replaces_run = true);
    assert!(all(&preview_card(&b, false)).contains("앞서 한 '일괄 최적화 ②' 는 더 이상 되돌릴 수 없습니다"));
    let c = preview_card(&ui(&[]), false);
    assert!(all(&c).contains("닫을 수 있는 것이 없습니다") && !c.buttons[0].enabled && c.clicks.is_empty());
    let c = preview_card(&BaselineUi { preview: Some(Err("엔진 오류".into())), ..BaselineUi::default() }, false);
    assert!(all(&c).contains("엔진 오류") && !c.buttons[0].enabled && c.buttons[1].enabled);
}

#[test]
fn presentation_mode_hides_names_and_blocks_the_run() {
    let b = ui(&[("chrome.exe", 1)]);
    let c = preview_card(&b, true);
    let t = all(&c);
    assert!(!t.to_lowercase().contains("chrome") && t.contains(MASK) && t.contains("발표 모드를 끄면"), "{t}");
    assert!(!c.buttons[0].enabled && c.clicks.is_empty());
    assert_eq!(b.runnable(true), None);
}

fn applied(trim: TrimPart) -> BaselineApplied {
    let item = |id: i64, target: &str, status, reason: Option<&str>| SummaryItem {
        action_id: id,
        target: target.into(),
        status,
        reason: reason.map(str::to_owned),
        seq: id,
        action_type: pcdeck_core::modes::types::ActionType::CloseApp,
        reason_ko: None,
    };
    BaselineApplied {
        baseline: summary(),
        close: ApplyOutcome {
            run_id: 7,
            state: RunState::Active,
            existing: false,
            summary: ResultSummary {
                success: 1,
                refused: 1,
                failed: 0,
                skipped: 0,
                asked: 0,
                items: vec![
                    item(1, "a.exe", ActionStatus::Done, None),
                    item(2, "editor.exe", ActionStatus::Refused, Some(pcdeck_core::modes::types::reason::DIALOG_SUSPECTED)),
                ],
                needs_attention: vec!["editor.exe".into()],
                restore_note: None,
                ask_user: Vec::new(),
            },
            commit_before: Some(20 * G),
            commit_after: Some(12 * G),
            avail_before: Some(4 * G),
            avail_after: Some(8 * G),
        },
        trim,
        total_phys_bytes: Some(16 * G),
    }
}

#[test]
fn result_shows_change_baseline_and_who_stayed_open() {
    let skipped = |s| BaselineResult { applied: applied(TrimPart::Skipped(s)), recheck: Recheck::NotApplicable };
    let t = all(&result_card(&skipped(TrimSkip::Meeting), false));
    for want in [
        "커밋 차지 20.0 → 12.0 GB · 사용 중 메모리 12.0 → 8.0 GB",
        "커밋 8.0 GB · 사용 중 메모리 5.0 GB",
        "닫은 앱 1개 · 닫지 못한 앱 1개",
        "editor.exe — ",
        "강제로 닫지 않았습니다",
        "건너뛰었습니다 — 회의·녹화 중이거나",
        "[되돌리기]",
    ] {
        assert!(t.contains(want), "{want}: {t}");
    }
    assert!(all(&result_card(&skipped(TrimSkip::ModeActive("수업".into())), false)).contains("[수업] 모드가 켜져 있습니다"));
    let mut trimmed = applied(TrimPart::Skipped(TrimSkip::Nothing));
    let outcome = ApplyOutcome { run_id: 8, commit_after: Some(12 * G), avail_after: Some(10 * G), ..trimmed.close.clone() };
    trimmed.trim = TrimPart::Ran { outcome, recheck_due_at_ms: Some(1) };
    let t = all(&result_card(&BaselineResult { applied: trimmed, recheck: Recheck::Waiting { minutes: 5 } }, false));
    assert!(t.contains("사용 중 메모리 12.0 → 6.0 GB") && t.contains("5분 뒤"), "① 뒤 값으로: {t}");
    assert!(!all(&result_card(&skipped(TrimSkip::Nothing), true)).contains("editor"), "발표 모드 가림");
}

/// 가장 긴 카드도 막대 너비(360 DIP)에서 버튼이 카드 안에 있고 겹치지 않는다 — 두 언어.
#[test]
fn cards_fit_the_bar_width_in_both_languages() {
    let names: Vec<String> = (0..BASELINE_LINES_MAX).map(|i| format!("app{i}.exe")).collect();
    let rows: Vec<(&str, i64)> = names.iter().map(|n| (n.as_str(), 1)).collect();
    for lang in [Lang::Ko, Lang::En] {
        crate::ui_text::with_lang(lang, || {
            let b = ui(&rows);
            let main = with_baseline(om::preview_card(&None, &None, false, None), &b);
            let p = preview_card(&b, false);
            assert_eq!(p.clicks.last().map(|c| c.1), Some(LINE_LAST));
            for c in [&main, &p, &replace_card(&b), &running_card()] {
                for dpi in [96, 120, 144, 192] {
                    let w = px(dpi, 360.0);
                    let l = card::layout(dpi, w, c);
                    assert_eq!(l.buttons.len(), c.buttons.len());
                    for (_, r) in &l.buttons {
                        assert!(r.left >= 0 && r.right <= w && r.bottom <= l.h, "{lang:?} dpi {dpi}: {r:?}");
                    }
                    for pair in l.buttons.windows(2) {
                        assert!(pair[0].1.right <= pair[1].1.left || pair[0].1.bottom <= pair[1].1.top);
                    }
                }
            }
        });
    }
}

/// 문구는 기준 상태가 재부팅 직후와 똑같아진다고 약속하지 않는다.
#[test]
fn texts_do_not_promise_a_fresh_boot() {
    for lang in [Lang::Ko, Lang::En] {
        crate::ui_text::with_lang(lang, || {
            let b = ui(&[("a.exe", 1)]);
            let t = format!("{}{}", all(&preview_card(&b, false)), all(&with_baseline(om::preview_card(&None, &None, false, None), &b)));
            for bad in ["똑같", "완전히", "same as after a restart", "exactly"] {
                assert!(!t.contains(bad), "{bad}: {t}");
            }
        });
    }
}

/// 버튼이 화면 밖으로 나가지 않게: 실제 글꼴로 잰 가장 긴 카드가 1080p·배율 150% 의 작업 영역(1032 px) 안에 든다.
#[test]
fn the_tallest_cards_fit_a_small_work_area() {
    let names: Vec<String> = (0..BASELINE_LINES_MAX).map(|i| format!("app{i}.exe")).collect();
    let rows: Vec<(&str, i64)> = names.iter().map(|n| (n.as_str(), 1)).collect();
    for lang in [Lang::Ko, Lang::En] {
        crate::ui_text::with_lang(lang, || {
            let mut b = ui(&rows);
            edit(&mut b, |p| {
                p.hidden = 12;
                p.replaces_run = true;
            });
            b.note = Some((crate::ui_text::format("native.optimize.baseline.run_failed", &[("why", "x")]), Tone::Warn));
            let none = BaselineUi { info: Some(Ok(None)), ..BaselineUi::default() };
            for (what, c) in [
                ("미리보기", preview_card(&b, false)),
                ("일괄 최적화", with_baseline(om::tallest_preview_for_test(), &none)),
            ] {
                let l = card::layout_measured(144, px(144, 360.0), &c);
                println!("{lang:?} {what}: {} px", l.h);
                assert!(l.h <= 1032, "{lang:?} {what}: {} px", l.h);
            }
        });
    }
}
