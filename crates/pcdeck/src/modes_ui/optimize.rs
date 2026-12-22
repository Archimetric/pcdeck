//! 일괄 최적화 화면 흐름 (R2c-T3a, 03 F-18.1~F-18.10, IF-09 `optimize.*`) — 모두 화면 스레드에서, **앱 상태를 빌리지 않은
//! 채로** 부른다(카드 창을 만들고 옮기는 호출이 있다).
//!
//! - 패널 [일괄 최적화] · 압박 알림 [일괄 최적화 열기] → [`open`] → **아무것도 실행하지 않고** `optimize.preview(trim)` ·
//!   `optimize.preview(close)` 를 빠른 줄로 묻고 미리보기 카드(작업 모드 미리보기와 같은 카드 자리)를 띄운다.
//! - [① 실행] → (미리보기의 `meeting_warning` 이면 한 번 더 확인 카드 → [그래도 ① 실행] 이 `confirm_meeting:true`)
//!   → [`start_apply`] → 느린 줄 `optimize.apply` (UI 스레드 금지 — 10초 이상). 그동안 `Busy::Optimizing` 이라 패널의 다른 모드
//!   버튼·[일괄 최적화] 는 누를 수 없다.
//! - 결과 카드 "커밋 차지 A → B GB · 사용 중 메모리 X → Y GB" + 요약. ① 은 F-18.4 문구를 다시 보이고, 결과의
//!   `recheck_due_at_ms` 에 느린 줄 한 번짜리 예약을 건다 — 응답 처리는 [`super::optimize_result`]. 5분 뒤 값이 오면 결과
//!   카드가 열려 있을 때만 줄을 덧붙이고, 닫혀 있으면 기록만 남는다(DB 에는 core 가 썼다 — 대시보드 기록에서 보인다).
//! - ② 는 `active` 로 끝나고 막대 "일괄 최적화 ② N분"·패널·트레이 [되돌리기] 는 작업 모드(R2)와 같은 길(`flow::request_revert`).
//! - [고르러 가기] → 대시보드 "일괄 최적화" 탭(`#optimize`, T3b). 실행은 이 카드에서만 한다(대시보드는 목록·보호·기록만).
//!
//! **수동 전용(F-18.9)**: `OptimizeCommand::Apply` 를 만드는 곳은 이 파일의 [`start_apply`] 하나이고, 그 함수를 부르는 곳은
//! 카드 버튼 처리([`on_button`]) 뿐이다. [`open`](알림 링크·패널·시험 제어가 부름)은 미리보기만 묻는다 — 아래 시험이 소스로
//! 확인한다.
//!
//! 기준 상태로 되돌리기(R-048)는 같은 카드의 갈래다 — 흐름 [`super::optimize_baseline`], 글 [`super::optimize_baseline_model`].
//! 그 실행 명령(`BaselineApply`)도 그 파일의 비공개 함수 한 곳에서만 만들고, 아래 시험이 함께 본다.
//!
//! 나눈 파일(R2c-T4 A3 — 동작 변화 없음): 카드 상태 [`super::optimize_state`], 실행 응답·결과·5분 뒤 값
//! [`super::optimize_result`]. 둘 다 실행 명령을 만들지 않는다(아래 시험이 함께 본다).

use super::card::{BTN_DPI, BTN_TIMEOUT, CardKind};
use super::flow::{changed, close_card, put_card};
use super::model::Busy;
use super::optimize_model as om;
use super::{optimize_baseline as baseline, optimize_baseline_model as bm};
use super::optimize_result::on_applied;
use super::worker::{self, OptimizeResult};
use crate::app::{self, log, with};
use crate::links::{self, DashboardTab};
use pcdeck_core::ipc::optimize::{OptimizeCommand, OptimizePayload};
use pcdeck_core::modes::optimize::{ClosePreview, OptimizePreview, Step, TrimPreview};

pub use super::optimize_state::{OptPhase, OptimizeCtx};

// ---------------------------------------------------------------- 열기·미리보기

/// [일괄 최적화] (패널) · [일괄 최적화 열기] (압박 알림) · 시험 제어 `optimize open`. **실행하지 않는다** — 미리보기만 묻는다.
pub fn open(source: &str) {
    let Some(generation) = with(|a| {
        if a.modes.busy.is_some() {
            return None;
        }
        a.modes.preview_gen += 1;
        a.modes.preview_ctx = None; // 같은 카드 자리 — 작업 모드 미리보기는 거둔다
        a.modes.optimize = Some(OptimizeCtx::new(a.modes.preview_gen, OptPhase::Preview, None));
        Some(a.modes.preview_gen)
    })
    .flatten() else {
        log(&format!("optimize-open-refused source={source} (apply, undo or run in progress)"));
        return;
    };
    log(&format!("optimize-open source={source} generation={generation}"));
    if !render() {
        return;
    }
    request_previews(generation);
}

pub(super) fn request_previews(generation: u64) {
    for step in [Step::Trim, Step::Close] {
        worker::submit_optimize(OptimizeCommand::Preview { step }, Box::new(move |r| on_preview(generation, step, r)));
    }
    baseline::request_info(generation);
}

fn on_preview(generation: u64, step: Step, r: OptimizeResult) {
    let section = match r {
        Ok(OptimizePayload::Preview(p)) => match *p {
            OptimizePreview::Trim(t) => Ok(Preview2::Trim(t)),
            OptimizePreview::Close(c) => Ok(Preview2::Close(c)),
        },
        Ok(other) => Err(crate::ui_text::format("native.optimize.unexpected_reply", &[("other", &format!("{other:?}"))])),
        Err(e) => Err(e.message(crate::ui_text::lang())),
    };
    let live = with(|a| {
        let Some(c) = a.modes.optimize.as_mut().filter(|c| c.generation == generation) else { return false };
        if !matches!(c.phase, OptPhase::Preview | OptPhase::ConfirmMeeting | OptPhase::BaselineReplace | OptPhase::BaselinePreview) {
            return false;
        }
        match (&section, step) {
            (Ok(Preview2::Trim(t)), _) => c.trim = Some(Ok(t.clone())),
            (Ok(Preview2::Close(p)), _) => {
                a.modes.optimize_preset_id = Some(p.preset_id);
                c.close = Some(Ok(p.clone()));
            }
            (Err(e), Step::Trim) => c.trim = Some(Err(e.clone())),
            (Err(e), Step::Close) => c.close = Some(Err(e.clone())),
        }
        true
    })
    .unwrap_or(false);
    match &section {
        Ok(Preview2::Trim(p)) => log(&format!(
            "optimize-preview-ready step=trim generation={generation} live={live} targets={} ws_total={} excluded={:?} refused={} foreground_unknown={} meeting_warning={} blocked={:?} token={} button={:?} memory={:?}",
            p.plan.targets.len(),
            p.plan.working_set_total(),
            p.plan.excluded,
            p.plan.refused.len(),
            p.plan.foreground_unknown,
            p.meeting_warning,
            p.blocked.as_ref().map(|b| b.code()),
            p.token.is_some(),
            om::trim_button(p),
            p.memory
        )),
        Ok(Preview2::Close(p)) => log(&format!(
            "optimize-preview-ready step=close generation={generation} live={live} preset={} empty={} lines={:?} freed={} token={} enabled={}",
            p.preset_id,
            p.empty,
            p.lines.iter().map(|l| format!("{}:{}:{}", l.exe_name, l.will_close, l.reason.unwrap_or(""))).collect::<Vec<_>>(),
            p.expected_freed_commit_bytes,
            p.token.is_some(),
            om::close_enabled(p)
        )),
        Err(e) => log(&format!("optimize-preview-failed step={} generation={generation} live={live} msg={e}", step.as_str())),
    }
    // 기준 상태 갈래에 있는 동안 온 값은 담아만 둔다([돌아가기] 로 갈 카드)
    if live && with(|a| a.modes.optimize.as_ref().is_some_and(|c| matches!(c.phase, OptPhase::Preview | OptPhase::ConfirmMeeting))) == Some(true) {
        render();
    }
}

enum Preview2 {
    Trim(TrimPreview),
    Close(ClosePreview),
}

/// 지금 단계의 카드를 띄운다(없으면 만들고). 막대가 안 보이면 상태를 거두고 false.
pub(super) fn render() -> bool {
    let Some(Some(card)) = with(|a| {
        let c = a.modes.optimize.as_ref()?;
        let masked = a.presentation_active;
        let card = match &c.phase {
            OptPhase::Preview => bm::with_baseline(om::preview_card(&c.trim, &c.close, masked, c.note.as_deref()), &c.baseline),
            OptPhase::ConfirmMeeting => match &c.trim {
                Some(Ok(p)) => om::confirm_card(p),
                _ => om::preview_card(&c.trim, &c.close, masked, c.note.as_deref()),
            },
            OptPhase::Running(s) => om::running_card(*s),
            OptPhase::Result(v) => om::result_card(v, masked),
            OptPhase::BaselineReplace => bm::replace_card(&c.baseline),
            OptPhase::BaselinePreview => bm::preview_card(&c.baseline, masked),
            OptPhase::BaselineRunning => bm::running_card(),
            OptPhase::BaselineResult(v) => bm::result_card(v, masked),
        };
        Some(card)
    }) else {
        return false;
    };
    if !put_card(CardKind::Preview, card, None) {
        with(|a| a.modes.optimize = None);
        return false;
    }
    true
}

// ---------------------------------------------------------------- 카드 버튼

/// 카드 버튼 (`flow::on_card_message` 가 일괄 최적화 카드일 때 넘긴다).
pub fn on_button(id: u8) {
    log(&format!("optimize-card-action button={id}"));
    match id {
        om::BTN_TRIM => {
            let Some(Some((token, confirm))) = with(|a| {
                let c = a.modes.optimize.as_mut()?;
                let Some(Ok(p)) = &c.trim else { return None };
                let b = om::trim_button(p);
                if !b.enabled || c.phase != OptPhase::Preview {
                    return None;
                }
                if b.needs_confirm {
                    c.phase = OptPhase::ConfirmMeeting; // F-18.10 — 바로 실행하지 않는다
                    return Some((String::new(), true));
                }
                Some((p.token.clone()?, false))
            }) else {
                return log("optimize-trim-ignored (step 1 is not available)");
            };
            if confirm {
                log("optimize-trim-confirm-required (meeting_warning - asks once more)");
                render();
            } else {
                start_apply(Step::Trim, token, false);
            }
        }
        om::BTN_TRIM_CONFIRM => {
            let token = with(|a| {
                let c = a.modes.optimize.as_ref()?;
                let Some(Ok(p)) = &c.trim else { return None };
                (c.phase == OptPhase::ConfirmMeeting && om::trim_button(p).enabled).then(|| p.token.clone()).flatten()
            })
            .flatten();
            match token {
                Some(t) => start_apply(Step::Trim, t, true),
                None => log("optimize-trim-confirm-ignored"),
            }
        }
        om::BTN_BACK => {
            with(|a| {
                if let Some(c) = a.modes.optimize.as_mut() {
                    c.phase = OptPhase::Preview;
                }
            });
            render();
        }
        om::BTN_CLOSE => {
            let token = with(|a| {
                let c = a.modes.optimize.as_ref()?;
                let Some(Ok(p)) = &c.close else { return None };
                (c.phase == OptPhase::Preview && om::close_enabled(p)).then(|| p.token.clone()).flatten()
            })
            .flatten();
            match token {
                Some(t) => start_apply(Step::Close, t, false),
                None => log("optimize-close-ignored (step 2 is not available - empty list and so on)"),
            }
        }
        om::BTN_PICK => {
            close_card(CardKind::Preview, "optimize_pick");
            app::close_panel("open_dashboard_optimize");
            links::open_dashboard(DashboardTab::Optimize);
        }
        id if bm::owns(id) => baseline::on_button(id),
        BTN_DPI => close_card(CardKind::Preview, "dpi_changed"),
        BTN_TIMEOUT => close_card(CardKind::Preview, "timeout"),
        _ => close_card(CardKind::Preview, "optimize_dismiss"),
    }
}

// ---------------------------------------------------------------- 실행·결과

/// 실행 요청 (느린 줄). **카드 버튼에서만** 불린다(머리말 "수동 전용").
fn start_apply(step: Step, token: String, confirm_meeting: bool) {
    let total = with(|a| {
        let c = a.modes.optimize.as_mut()?;
        let total = match (&c.trim, &c.close) {
            (Some(Ok(t)), _) if t.memory.total_phys_bytes.is_some() => t.memory.total_phys_bytes,
            (_, Some(Ok(p))) => p.memory.total_phys_bytes,
            _ => None,
        };
        c.phase = OptPhase::Running(step);
        c.note = None;
        a.modes.busy = Some(Busy::Optimizing(step));
        if step == Step::Close {
            a.modes.attention.clear();
        }
        total
    })
    .flatten();
    log(&format!("optimize-apply-start step={} confirm_meeting={confirm_meeting} total_phys={total:?}", step.as_str()));
    changed();
    render();
    worker::submit_optimize(
        OptimizeCommand::Apply { step, preview_token: Some(token), confirm_meeting },
        Box::new(move |r| on_applied(step, total, r)),
    );
}

#[cfg(test)]
mod tests {
    /// F-18.9 정적 확인: `OptimizeCommand::Apply` 를 만드는 곳은 이 파일의 `start_apply` 하나, `start_apply` 를 부르는 곳은
    /// 카드 버튼 처리(`on_button`)뿐. 알림·트리거·패널 동작·시험 제어 파일에는 실행 경로가 없다. 음성 대조군 포함.
    fn body_of<'a>(src: &'a str, sig: &str) -> &'a str {
        let start = src.find(sig).unwrap_or_else(|| panic!("{sig} 없음"));
        let rest = &src[start..];
        let end = ["\nfn ", "\npub fn ", "\npub(super) fn ", "\nenum ", "\nconst "]
            .iter()
            .filter_map(|n| rest[1..].find(n))
            .min()
            .map(|e| e + 1)
            .unwrap_or(rest.len());
        &rest[..end]
    }

    /// 실행 명령을 만들거나 보내는 줄이 있는가. `start_apply` 는 이 파일의 비공개 함수라 다른 파일은 부를 수 없다(컴파일러가 막는다).
    fn uses_apply(src: &str) -> bool {
        src.lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .any(|l| l.contains("OptimizeCommand::Apply") || l.contains("\"optimize.apply\"") || l.contains("optimize::start_apply"))
    }

    #[test]
    fn only_card_buttons_reach_the_apply_command() {
        let me = include_str!("optimize.rs");
        let code = &me[..me.find("#[cfg(test)]").unwrap()];
        let apply_lines: Vec<&str> =
            code.lines().filter(|l| !l.trim_start().starts_with("//") && l.contains("OptimizeCommand::Apply")).collect();
        assert_eq!(apply_lines.len(), 1, "Apply 를 만드는 줄은 하나: {apply_lines:?}");
        assert!(body_of(code, "fn start_apply(").contains("OptimizeCommand::Apply"));
        let callers: Vec<&str> = code
            .lines()
            .filter(|l| !l.trim_start().starts_with("//") && l.contains("start_apply(") && !l.contains("fn start_apply("))
            .collect();
        assert_eq!(callers.len(), 3, "① 바로·① 확인 뒤·② — 셋 다 버튼 처리 안: {callers:?}");
        let buttons = body_of(code, "pub fn on_button(");
        assert_eq!(buttons.matches("start_apply(").count(), 3);
        assert!(!uses_apply(body_of(code, "pub fn open(")) && !body_of(code, "pub fn open(").contains("start_apply("), "열기는 미리보기만");
        assert!(!uses_apply(body_of(code, "fn request_previews(")) && !body_of(code, "fn request_previews(").contains("start_apply("));
        assert!(code.contains("\nfn start_apply("), "start_apply 는 비공개(pub 아님) — 다른 파일에서 부를 수 없다");
        for (name, src) in [
            ("notify/flow.rs", include_str!("../notify/flow.rs")),
            ("notify/mod.rs", include_str!("../notify/mod.rs")),
            ("app/actions.rs", include_str!("../app/actions.rs")),
            ("app/test_control.rs", include_str!("../app/test_control.rs")),
            ("modes_ui/triggers.rs", include_str!("triggers.rs")),
            ("modes_ui/flow.rs", include_str!("flow.rs")),
            ("modes_ui/optimize_result.rs", include_str!("optimize_result.rs")),
            ("modes_ui/optimize_state.rs", include_str!("optimize_state.rs")),
            ("modes_ui/optimize_baseline.rs", include_str!("optimize_baseline.rs")),
            ("app/tray_menu.rs", include_str!("../app/tray_menu.rs")),
            ("links.rs", include_str!("../links.rs")),
        ] {
            assert!(!uses_apply(src), "{name} 에 일괄 최적화 실행 경로가 있다");
        }
        // 음성 대조군: 알림 처리에 실행 한 줄을 넣으면 걸린다
        let injected = "fn on_alert() {\n    worker::submit_optimize(OptimizeCommand::Apply { step: Step::Trim, preview_token: None, confirm_meeting: true }, cb);\n}\n";
        assert!(uses_apply(injected));
        assert!(uses_apply("    let x = r#\"{\"cmd\":\"optimize.apply\"}\"#;"));
    }

    /// 실행 명령을 **만드는** 줄인가(`OptimizeCommand::Apply { step…` 처럼 필드를 채움, 또는 `"optimize.apply"` 문자열을 씀).
    /// `matches!(c, OptimizeCommand::Apply { .. })` 같은 모양 비교는 만드는 것이 아니다.
    fn constructs_apply(line: &str) -> bool {
        let t = line.trim_start();
        if t.starts_with("//") {
            return false;
        }
        if line.contains("\"optimize.apply\"") || line.contains("optimize::start_apply") {
            return true;
        }
        line.match_indices("OptimizeCommand::Apply").any(|(i, m)| {
            let rest = line[i + m.len()..].trim_start();
            // `{ step…` 또는 줄 끝 `{`(여러 줄로 채움) = 만들기, `{ .. }` = 모양 비교
            rest.strip_prefix('{').is_some_and(|r| r.trim_start().chars().next().is_none_or(|c| c.is_ascii_alphabetic()))
        })
    }

    /// 기준 상태 쪽 명령을 만드는 줄인가 — `{ .. }` 모양 비교는 아니다.
    fn constructs(line: &str, variant: &str, wire: &str) -> bool {
        if line.trim_start().starts_with("//") {
            return false;
        }
        line.contains(wire)
            || line.match_indices(variant).any(|(i, m)| {
                let rest = line[i + m.len()..].trim_start();
                rest.strip_prefix('{').is_some_and(|r| r.trim_start().chars().next().is_none_or(|c| c.is_ascii_alphabetic()))
            })
    }

    /// R-048: 기준 상태 실행·저장 명령도 앱 크레이트 전체에서 만드는 곳이 하나씩이고, 그 함수를 부르는 곳은 카드 버튼 처리뿐이다.
    #[test]
    fn whole_app_crate_builds_the_baseline_commands_only_behind_card_buttons() {
        let mut files = Vec::new();
        product_sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        for (variant, wire) in [
            ("OptimizeCommand::BaselineApply", "\"optimize.baseline_apply\""),
            ("OptimizeCommand::BaselineSave", "\"optimize.baseline_save\""),
        ] {
            let hits: Vec<String> = files
                .iter()
                .flat_map(|(n, code)| code.lines().filter(|l| constructs(l, variant, wire)).map(move |l| format!("{n}: {}", l.trim())))
                .collect();
            assert_eq!(hits.len(), 1, "{variant}: {hits:?}");
            assert!(hits[0].starts_with("src/modes_ui/optimize_baseline.rs:"), "{hits:?}");
            // 대조군
            assert!(constructs(&format!("    submit({variant} {{ x }});"), variant, wire));
            assert!(constructs(&format!("    submit({variant} {{"), variant, wire));
            assert!(constructs(&format!("    let r = {wire};"), variant, wire));
            assert!(!constructs(&format!("    matches!(c, {variant} {{ .. }})"), variant, wire));
        }
        let me = include_str!("optimize_baseline.rs");
        assert!(body_of(me, "fn start_run(").contains("OptimizeCommand::BaselineApply"));
        assert!(me.contains("\nfn start_run(") && me.contains("\nfn save("), "비공개 — 다른 파일에서 부를 수 없다");
        let buttons = body_of(me, "pub(super) fn on_button(");
        let calls = |src: &str, f: &str| {
            src.lines().filter(|l| !l.trim_start().starts_with("//") && l.contains(f) && !l.contains(&format!("fn {f}"))).count()
        };
        assert_eq!((calls(me, "start_run("), calls(buttons, "start_run(")), (1, 1));
        assert_eq!((calls(me, "save("), calls(buttons, "save(")), (2, 2), "없을 때 바로 · 확인 뒤");
        // 카드 버튼 처리로 들어오는 길도 하나
        let entry: usize = files.iter().map(|(_, code)| calls(code, "baseline::on_button(")).sum();
        assert_eq!(entry, 1);
        let mine = &include_str!("optimize.rs")[..include_str!("optimize.rs").find("#[cfg(test)]").unwrap()];
        assert_eq!(calls(body_of(mine, "pub fn on_button("), "baseline::on_button("), 1);
    }

    /// `#[cfg(test)]` 이 붙은 항목(시험 모듈·시험 전용 함수·`mod x;`)만 뺀 제품 코드. 항목 끝은 중괄호 짝으로 찾는다
    /// (문자열 안 중괄호는 세지 않는 단순 셈 — 이 크레이트의 시험 전용 항목에는 충분하다).
    fn strip_test_items(src: &str) -> String {
        let mut out = String::new();
        let mut lines = src.lines();
        while let Some(l) = lines.next() {
            if l.trim() != "#[cfg(test)]" {
                out.push_str(l);
                out.push('\n');
                continue;
            }
            let mut depth = 0i32;
            let mut opened = false;
            for item in lines.by_ref() {
                depth += item.matches('{').count() as i32 - item.matches('}').count() as i32;
                opened |= item.contains('{');
                if (!opened && item.trim_end().ends_with(';')) || (opened && depth <= 0) {
                    break;
                }
            }
        }
        out
    }

    fn product_sources(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                product_sources(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") && !p.file_name().unwrap().to_string_lossy().ends_with("_tests.rs") {
                let src = std::fs::read_to_string(&p).unwrap();
                out.push((p.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap().to_string_lossy().replace('\\', "/"), strip_test_items(&src)));
            }
        }
    }

    /// R2c-T4 §8.4 "일괄 최적화 경로": 위 시험은 정해 둔 파일만 본다 — 앱 크레이트의 **모든** 제품 소스를 훑어 실행 명령을
    /// 만드는 줄이 `modes_ui/optimize.rs` 의 한 줄뿐인지 본다(타이머·알림·트리거·대시보드·작업 큐·시험 제어 어디든). 음성 대조군 포함.
    #[test]
    fn whole_app_crate_has_exactly_one_apply_construction() {
        let mut files = Vec::new();
        product_sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        assert!(files.len() > 40, "제품 소스를 찾지 못함: {}", files.len());
        let hits: Vec<String> = files
            .iter()
            .flat_map(|(name, code)| code.lines().filter(|l| constructs_apply(l)).map(move |l| format!("{name}: {}", l.trim())))
            .collect();
        assert_eq!(hits.len(), 1, "실행 명령을 만드는 줄은 하나: {hits:?}");
        assert!(hits[0].starts_with("src/modes_ui/optimize.rs:"), "{hits:?}");
        // 대조군: 모양 비교는 걸리지 않고, 만들기·문자열은 걸린다
        assert!(!constructs_apply("            Job::Optimize(c) => matches!(c, OptimizeCommand::Apply { .. }),"));
        assert!(constructs_apply("    submit(Job::Optimize(OptimizeCommand::Apply { step: Step::Trim, preview_token: t, confirm_meeting: true }));"));
        assert!(constructs_apply("    submit(OptimizeCommand::Apply {"), "여러 줄로 채우는 만들기");
        assert!(constructs_apply("    let r = \"{\\\"cmd\\\":\\\"optimize.apply\\\"}\";") || constructs_apply("cmd(\"optimize.apply\")"));
        assert!(!constructs_apply("    // OptimizeCommand::Apply { step } 는 카드에서만"));
        // 대조군: 시험 전용 항목은 빠지고 그 뒤 제품 코드는 남는다
        let s = strip_test_items("fn a() {}\n#[cfg(test)]\npub fn t() {\n    OptimizeCommand::Apply { step };\n}\nfn b() { OptimizeCommand::Apply { step } }\n#[cfg(test)]\nmod x;\nfn c() {}\n");
        assert!(s.contains("fn a()") && s.contains("fn b()") && s.contains("fn c()") && !s.contains("fn t()") && !s.contains("mod x;"), "{s}");
        assert_eq!(s.lines().filter(|l| constructs_apply(l)).count(), 1);
    }
}
