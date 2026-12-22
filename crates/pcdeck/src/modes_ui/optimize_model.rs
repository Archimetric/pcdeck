//! 일괄 최적화 카드의 글·버튼 (R2c-T3a, 03 F-18.1·F-18.4·F-18.7·F-18.8·F-18.10) — Win32 호출 없는 순수 계산(단위 시험 대상).
//!
//! 카드 하나가 단계를 바꿔 가며 같은 자리(막대 → 패널 아래, 미리보기 카드 자리)에 뜬다:
//!
//! | 단계 | 카드 | 버튼 |
//! |---|---|---|
//! | 미리보기 | 지금 커밋 차지·사용 중 메모리 / ① 대상 수·작업 집합 합 + F-18.4 문구(+ F-18.10 경고·쓸 수 없는 이유) / ② 고른 목록·각 커밋·예상 확보 + 저장 안내 | [① 실행] [② 실행] ([고르러 가기]) [닫기] |
//! | 회의·녹화 확인 | F-18.10 경고 + F-18.4 문구 | [그래도 ① 실행] [돌아가기] |
//! | 실행 중 | 무엇을 하는 중인지 | [닫기](카드만 닫음) |
//! | 결과 | "커밋 차지 A → B GB · 사용 중 메모리 X → Y GB" + 요약 (① 은 F-18.4 문구 + 5분 뒤 값) | [닫기] |
//!
//! - **판단은 미리보기 필드로**(문자열 비교 없음): ① 버튼 = `blocked` 없음 + 토큰 있음 + 계획이 비지 않음, 추가 확인 =
//!   `meeting_warning`. ② 버튼 = `empty` 아님 + 토큰 있음 + 닫을 줄이 하나 이상. 빈 ② 면 [고르러 가기] 가 붙는다.
//! - 문구는 core `modes::optimize::text`(03 원문 상수)를 그대로 쓴다. 이 파일이 정한 말은 화면 안내(제목·단계 표시)뿐이다.
//! - 단위 GB = 2^30, 소수 한 자리([`crate::text::fmt_gb`] — 패널·막대와 같은 함수).
//! - 발표 모드(F-01.15): ② 의 프로그램 이름은 [`crate::text::MASK`].
//!
//! 결과 카드·5분 뒤 값 줄은 [`super::optimize_result_model`](R2c-T4 A3 — 책임 단위로 나눔, 동작 변화 없음). 부르는 쪽이
//! `om::` 하나로 쓰도록 여기서 다시 내보낸다.

use super::card::Card;
use super::model::{CardText, Tone, reason_text, step_mark};
use super::optimize_text as otext;
use crate::text::{self, MASK};
use crate::ui_text;
use pcdeck_core::modes::optimize::{ClosePreview, Step, TrimPreview};

pub use super::optimize_result_model::{Recheck, ResultView, minutes_until, recheck_line, result_card, result_line};

/// 카드 버튼 번호 (`WM_APP_MODE_UI` 의 아래 8비트). 2 = 닫기(다른 카드와 같은 번호 — 취소·닫기).
pub const BTN_TRIM: u8 = 11;
pub const BTN_CLOSE: u8 = 12;
pub const BTN_PICK: u8 = 13;
pub const BTN_TRIM_CONFIRM: u8 = 14;
pub const BTN_BACK: u8 = 15;
pub const BTN_DISMISS: u8 = 2;

pub fn trim_label() -> &'static str {
    ui_text::text("native.optimize.btn.trim")
}

pub fn close_label() -> &'static str {
    ui_text::text("native.optimize.btn.close")
}

pub fn pick_label() -> &'static str {
    ui_text::text("native.modes.empty_go")
}

pub fn dismiss_label() -> &'static str {
    ui_text::text("native.modes.card.close")
}

pub fn confirm_label() -> &'static str {
    ui_text::text("native.optimize.btn.confirm")
}

pub fn back_label() -> &'static str {
    ui_text::text("native.optimize.btn.back")
}

/// 패널 버튼·알림 링크가 여는 카드의 제목
pub fn preview_title() -> &'static str {
    ui_text::text("native.optimize.preview_title")
}

pub fn nothing_run() -> &'static str {
    ui_text::text("native.optimize.nothing_run")
}
/// ② 목록에서 이름으로 보이는 줄 수 (나머지는 "외 N개")
pub const CLOSE_LIST_MAX: usize = 4;

/// 미리보기 한 쪽 — `None` = 아직 받는 중, `Err` = 그 미리보기를 만들지 못한 이유(사용자 문구).
pub type Section<T> = Option<Result<T, String>>;

pub(super) fn gb_or_dash(v: Option<i64>) -> String {
    v.map(text::fmt_gb).unwrap_or_else(|| "—".to_owned())
}

/// "지금 커밋 차지 21.5 GB · 사용 중 메모리 14.9 GB".
pub fn memory_now_line(commit: Option<i64>, in_use: Option<i64>) -> String {
    ui_text::format("native.optimize.memory_now", &[("commit", &gb_or_dash(commit)), ("inuse", &gb_or_dash(in_use))])
}

/// ① 버튼 상태 — 미리보기 필드로만 정한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrimButton {
    pub enabled: bool,
    /// F-18.10 — 누르면 한 번 더 확인(`confirm_meeting:true`)
    pub needs_confirm: bool,
}

pub fn trim_button(p: &TrimPreview) -> TrimButton {
    TrimButton { enabled: p.blocked.is_none() && p.token.is_some() && !p.plan.is_empty(), needs_confirm: p.meeting_warning }
}

/// ② 버튼을 누를 수 있는가 (F-18.8 — 빈 목록이면 비활성).
pub fn close_enabled(p: &ClosePreview) -> bool {
    !p.empty && p.token.is_some() && p.lines.iter().any(|l| l.will_close)
}

fn close_name(label: &str, exe: &str, masked: bool) -> String {
    if masked {
        MASK.to_owned()
    } else if label.trim().is_empty() {
        text::readable_name(exe)
    } else {
        label.trim().to_owned()
    }
}

fn trim_lines(lines: &mut Vec<(String, Tone)>, s: &Section<TrimPreview>) {
    lines.push((format!("① {}", otext::trim_title()), Tone::Normal));
    match s {
        None => lines.push((ui_text::text("native.optimize.building").to_owned(), Tone::Muted)),
        Some(Err(why)) => lines.push((format!("  {why}"), Tone::Warn)),
        Some(Ok(p)) => {
            if p.plan.targets.is_empty() {
                lines.push((ui_text::text("native.optimize.trim_none").to_owned(), Tone::Normal));
            } else {
                lines.push((
                    ui_text::format(
                        "native.optimize.trim_counts",
                        &[("n", &p.plan.targets.len().to_string()), ("gb", &text::fmt_gb(p.plan.working_set_total()))],
                    ),
                    Tone::Normal,
                ));
            }
            let ex = &p.plan.excluded;
            let total = ex.protected + ex.foreground + ex.playback + ex.permission;
            if total > 0 {
                lines.push((
                    ui_text::format(
                        "native.optimize.trim_excluded",
                        &[
                            ("total", &total.to_string()),
                            ("p", &ex.protected.to_string()),
                            ("f", &ex.foreground.to_string()),
                            ("s", &ex.playback.to_string()),
                            ("a", &ex.permission.to_string()),
                        ],
                    ),
                    Tone::Muted,
                ));
            }
            lines.push((otext::trim_notice().to_owned(), Tone::Muted));
            if let Some(b) = &p.blocked {
                lines.push((otext::blocked_text(b), Tone::Warn));
            } else if p.meeting_warning {
                lines.push((otext::meeting_warning().to_owned(), Tone::Warn));
                lines.push((ui_text::text("native.optimize.trim_confirm_hint").to_owned(), Tone::Muted));
            }
        }
    }
}

fn close_lines(lines: &mut Vec<(String, Tone)>, s: &Section<ClosePreview>, masked: bool) {
    lines.push((format!("② {}", otext::close_title()), Tone::Normal));
    match s {
        None => lines.push((ui_text::text("native.optimize.building").to_owned(), Tone::Muted)),
        Some(Err(why)) => lines.push((format!("  {why}"), Tone::Warn)),
        Some(Ok(p)) if p.empty => lines.push((format!("  {}", otext::empty_list()), Tone::Warn)),
        Some(Ok(p)) => {
            for l in p.lines.iter().take(CLOSE_LIST_MAX) {
                let name = close_name(&l.label, &l.exe_name, masked);
                if l.will_close {
                    let size = l.commit_bytes.map(|b| format!(" · {} GB", text::fmt_gb(b))).unwrap_or_default();
                    lines.push((format!("  {name}{size}"), Tone::Normal));
                } else {
                    let why = l
                        .protect_label
                        .map(otext::protect_label)
                        .or_else(|| l.reason.map(reason_text))
                        .unwrap_or_else(|| ui_text::text("native.optimize.skip_default"));
                    lines.push((format!("  {name} — {why}"), Tone::Muted));
                }
            }
            if p.lines.len() > CLOSE_LIST_MAX {
                lines.push((ui_text::format("native.modes.pv.more", &[("n", &(p.lines.len() - CLOSE_LIST_MAX).to_string())]), Tone::Muted));
            }
            lines.push((
                ui_text::format("native.optimize.close_freed", &[("gb", &text::fmt_gb(p.expected_freed_commit_bytes))]),
                Tone::Normal,
            ));
            lines.push((otext::row_warning().to_owned(), Tone::Muted));
        }
    }
}

/// 미리보기 카드 (F-18.1). `note` = 직전 실행 시도의 오류(다시 판정한 미리보기와 함께 보인다).
pub fn preview_card(trim: &Section<TrimPreview>, close: &Section<ClosePreview>, masked: bool, note: Option<&str>) -> Card {
    let memory = match (trim, close) {
        (Some(Ok(t)), _) => Some(t.memory),
        (_, Some(Ok(c))) => Some(c.memory),
        _ => None,
    };
    let mut lines = Vec::new();
    if let Some(n) = note {
        lines.push((n.to_owned(), Tone::Warn));
    }
    lines.push((nothing_run().to_owned(), Tone::Muted));
    lines.push((
        match memory {
            Some(m) => memory_now_line(m.commit_bytes, m.in_use_bytes()),
            None => ui_text::text("native.optimize.memory_reading").to_owned(),
        },
        Tone::Normal,
    ));
    trim_lines(&mut lines, trim);
    close_lines(&mut lines, close, masked);
    let trim_on = matches!(trim, Some(Ok(p)) if trim_button(p).enabled);
    let close_on = matches!(close, Some(Ok(p)) if close_enabled(p));
    let empty = matches!(close, Some(Ok(p)) if p.empty);
    let mut buttons: Vec<(u8, &str, bool)> = vec![(BTN_TRIM, trim_label(), trim_on), (BTN_CLOSE, close_label(), close_on)];
    if empty {
        buttons.push((BTN_PICK, pick_label(), true));
    }
    buttons.push((BTN_DISMISS, dismiss_label(), true));
    Card::new(CardText { title: preview_title().to_owned(), lines }, &buttons)
}

/// F-18.10 — 회의·녹화 중(또는 판정 실패) ① 을 누르면 한 번 더 묻는 카드.
pub fn confirm_card(p: &TrimPreview) -> Card {
    let lines = vec![
        (otext::meeting_warning().to_owned(), Tone::Warn),
        (
            ui_text::format(
                "native.optimize.confirm_counts",
                &[("n", &p.plan.targets.len().to_string()), ("gb", &text::fmt_gb(p.plan.working_set_total()))],
            ),
            Tone::Normal,
        ),
        (otext::trim_notice().to_owned(), Tone::Muted),
    ];
    Card::new(
        CardText { title: ui_text::text("native.optimize.confirm_title").to_owned(), lines },
        &[(BTN_TRIM_CONFIRM, confirm_label(), true), (BTN_BACK, back_label(), true)],
    )
}

/// 실행 중 카드 (10초 이상 — 카드는 닫아도 실행은 계속되고 결과 카드가 다시 뜬다).
pub fn running_card(step: Step) -> Card {
    let lines = match step {
        Step::Trim => vec![
            (ui_text::text("native.optimize.running.trim").to_owned(), Tone::Normal),
            (ui_text::text("native.optimize.running.trim_after").to_owned(), Tone::Muted),
        ],
        Step::Close => vec![
            (ui_text::text("native.optimize.running.close").to_owned(), Tone::Normal),
            (ui_text::text("native.optimize.running.close_ask").to_owned(), Tone::Muted),
        ],
    };
    Card::new(
        CardText { title: ui_text::format("native.modes.bar.optimizing", &[("step", step_mark(step))]), lines },
        &[(BTN_DISMISS, dismiss_label(), true)],
    )
}

/// 가장 긴 미리보기(회의 경고 + 닫을 앱 넘침 + 직전 오류) — 카드 높이 시험용.
#[cfg(test)]
pub(super) fn tallest_preview_for_test() -> Card {
    tests::tallest()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modes_ui::card::{self, CardKind};
    use crate::win::px;
    use pcdeck_core::modes::optimize::{CloseLine, Excluded, MemoryNow, TrimBlock, TrimPlan, TrimTarget};

    const G: i64 = 1 << 30;

    fn mem() -> MemoryNow {
        MemoryNow { commit_bytes: Some(21 * G + G / 2), avail_phys_bytes: Some(G), total_phys_bytes: Some(16 * G) }
    }

    fn trim(targets: usize, warning: bool, blocked: bool) -> TrimPreview {
        TrimPreview {
            plan: TrimPlan {
                targets: (0..targets)
                    .map(|i| TrimTarget { pid: 100 + i as u32, created: 1, exe_name: format!("t{i}.exe"), working_set_bytes: G })
                    .collect(),
                refused: Vec::new(),
                excluded: Excluded { protected: 3, foreground: 1, playback: 0, permission: 2 },
                foreground_unknown: false,
            },
            meeting_warning: warning,
            blocked: blocked.then(|| TrimBlock::ModeActive("수업".into())),
            token: (!blocked).then(|| "ot1".to_owned()),
            memory: mem(),
        }
    }

    fn close(names: &[(&str, bool)]) -> ClosePreview {
        let lines: Vec<CloseLine> = names
            .iter()
            .map(|(n, will)| CloseLine {
                exe_name: (*n).into(),
                label: String::new(),
                commit_bytes: Some(2 * G),
                will_close: *will,
                reason: (!*will).then_some("not_running"),
                protect_label: None,
            })
            .collect();
        ClosePreview {
            preset_id: 9,
            empty: lines.is_empty(),
            expected_freed_commit_bytes: 2 * G * names.iter().filter(|x| x.1).count() as i64,
            token: (!lines.is_empty()).then(|| "oc1".to_owned()),
            lines,
            memory: mem(),
        }
    }

    pub(super) fn tallest() -> Card {
        let names = [("a.exe", true), ("b.exe", true), ("c.exe", false), ("d.exe", true), ("e.exe", true)];
        preview_card(&Some(Ok(trim(3, true, false))), &Some(Ok(close(&names))), false, Some("x"))
    }

    fn label_state(c: &Card) -> Vec<(String, bool)> {
        c.buttons.iter().map(|b| (b.label.clone(), b.enabled)).collect()
    }

    fn all_text(c: &Card) -> String {
        c.accessible_text(CardKind::Preview)
    }

    #[test]
    fn preview_shows_both_steps_with_notice_verbatim_and_separate_buttons() {
        let c = preview_card(&Some(Ok(trim(3, false, false))), &Some(Ok(close(&[("pcdeck-fixture-obey-a.exe", true)]))), false, None);
        let t = all_text(&c);
        assert!(t.contains(otext::trim_notice()), "F-18.4 원문 그대로: {t}");
        assert!(t.contains("① 앱은 그대로, 안 쓰는 메모리 내보내기"));
        assert!(t.contains("② 미리 고른 무거운 앱 닫기"));
        assert!(t.contains("대상 3개 · 작업 집합 3.0 GB"));
        assert!(t.contains("지금 커밋 차지 21.5 GB · 사용 중 메모리 15.0 GB"));
        assert!(t.contains("  pcdeck-fixture-obey-a.exe · 2.0 GB") || t.contains("pcdeck-fixture-obey-a.exe · 2.0 GB"), "{t}");
        assert!(t.contains("예상 확보 커밋 2.0 GB"));
        assert!(t.contains(otext::row_warning()), "저장 안내 한 줄");
        assert!(t.contains(nothing_run()), "아무것도 실행하지 않았다");
        assert_eq!(label_state(&c), [("① 실행".into(), true), ("② 실행".into(), true), ("닫기".into(), true)]);
    }

    #[test]
    fn empty_close_list_disables_two_and_offers_pick() {
        let c = preview_card(&Some(Ok(trim(1, false, false))), &Some(Ok(close(&[]))), false, None);
        let t = all_text(&c);
        assert!(t.contains(otext::empty_list()), "F-18.8 '닫을 앱을 먼저 고르세요': {t}");
        assert_eq!(
            label_state(&c),
            [("① 실행".into(), true), ("② 실행".into(), false), ("고르러 가기".into(), true), ("닫기".into(), true)]
        );
        assert!(t.contains("② 실행(누를 수 없음)"));
        // 목록은 있지만 지금 닫을 것이 없다(실행 중 아님) — ② 는 비활성, [고르러 가기] 는 없다
        let c = preview_card(&Some(Ok(trim(1, false, false))), &Some(Ok(close(&[("x.exe", false)]))), false, None);
        assert_eq!(label_state(&c)[1], ("② 실행".into(), false));
        assert!(!c.buttons.iter().any(|b| b.id == BTN_PICK));
    }

    #[test]
    fn meeting_warning_marks_trim_and_needs_second_confirm() {
        let p = trim(2, true, false);
        assert_eq!(trim_button(&p), TrimButton { enabled: true, needs_confirm: true });
        let c = preview_card(&Some(Ok(p.clone())), &Some(Ok(close(&[]))), false, None);
        assert!(all_text(&c).contains(otext::meeting_warning()), "① 에 경고 문구");
        let k = confirm_card(&p);
        assert_eq!(label_state(&k), [("그래도 ① 실행".into(), true), ("돌아가기".into(), true)]);
        assert!(all_text(&k).contains(otext::meeting_warning()) && all_text(&k).contains(otext::trim_notice()));
        assert!(!trim_button(&trim(2, false, false)).needs_confirm);
    }

    #[test]
    fn blocked_disables_trim_with_reason_and_no_latch() {
        let p = trim(2, true, true);
        let b = trim_button(&p);
        assert!(!b.enabled, "[수업] active 동안 ① 비활성");
        let c = preview_card(&Some(Ok(p)), &Some(Ok(close(&[]))), false, None);
        let t = all_text(&c);
        assert!(t.contains("[수업] 모드가 켜져 있는 동안에는 ① 을 쓸 수 없습니다"), "{t}");
        assert_eq!(label_state(&c)[0], ("① 실행".into(), false));
        // 탈출구: 다음 미리보기에서 blocked 가 없으면 바로 다시 누를 수 있다(카드 상태는 미리보기 값에서만 나온다)
        assert!(trim_button(&trim(2, false, false)).enabled);
        // 대상 0 → 비활성
        assert!(!trim_button(&trim(0, false, false)).enabled);
    }

    #[test]
    fn loading_and_error_sections() {
        let c = preview_card(&None, &Some(Err("엔진 오류".into())), false, Some("이전 실행 실패"));
        let t = all_text(&c);
        assert!(t.contains("미리보기를 만드는 중") && t.contains("엔진 오류") && t.starts_with("pcdeck 작업 모드 미리보기 | 일괄 최적화 미리보기 | 이전 실행 실패"));
        assert_eq!(label_state(&c)[..2], [("① 실행".into(), false), ("② 실행".into(), false)]);
    }

    #[test]
    fn presentation_mode_masks_close_names() {
        let c = preview_card(&Some(Ok(trim(1, false, false))), &Some(Ok(close(&[("chrome.exe", true)]))), true, None);
        let t = all_text(&c);
        assert!(!t.to_lowercase().contains("chrome") && t.contains(&format!("{MASK} · 2.0 GB")), "{t}");
    }

    #[test]
    fn preview_buttons_fit_card_width_at_all_dpi() {
        let c = preview_card(&Some(Ok(trim(1, false, false))), &Some(Ok(close(&[]))), false, None);
        for dpi in [96, 120, 144, 192] {
            let l = card::layout(dpi, px(dpi, 360.0), &c);
            assert_eq!(l.buttons.len(), 4);
            assert!(l.buttons[0].1.left >= 0, "dpi {dpi}: 버튼 4개가 카드 안에 {:?}", l.buttons);
            for w in l.buttons.windows(2) {
                assert!(w[0].1.right <= w[1].1.left);
            }
        }
    }
}
