//! 작업 모드 화면의 문구·패널 버튼 줄 — Win32 호출 없는 순수 계산(단위 시험 대상).
//!
//! - 패널 버튼 줄(03 §2.2 ③): 내장 [수업] [녹화] [개발] + 사용자 모드(최대 [`MAX_CUSTOM_BUTTONS`]) + [+].
//!   적용 중이면 버튼 대신 "수업 모드 12분" + [되돌리기], 그 아래 결과 한 줄.
//! - 미리보기(F-02.3): 닫을 N · 효율 M · 전원 · 동기화 · 절전 방지 · 예상 확보 커밋 + 경고 문구(F-02.18 ①).
//! - 결과 요약(F-02.17): "성공 N · 거부 M · 실패 K · 건너뜀 L" + 항목 이유 + 되돌리기면 `restore_note`.
//! - 발표 모드(F-01.15): 프로그램 이름은 모두 [`crate::text::MASK`]. 모드 이름은 사용자가 정한 이름이라 그대로 둔다.
//!
//! 문구는 전부 문구 표 키(`native.modes.*`, R13 T-B1)다 — 그릴 때마다 지금 언어로 만든다(`ui_text`). 코어가 한국어로 만들어 주는 글자
//! (`ResultSummary::text_ko`·`reason_ko`·`WARN_*`·`NOTE_RESTORE`)는 쓰지 않고 같은 숫자·코드로 여기서 다시 만든다.

use crate::text::{self, MASK};
use crate::ui_text;
use pcdeck_core::ipc::modes::ScreenTrigger;
use pcdeck_core::modes::optimize::Step;
use pcdeck_core::modes::plan::{WARN_CLOUD, WARN_UNSAVED, PowerNote};
use pcdeck_core::modes::validate::OPTIMIZE_PRESET_NAME;
use pcdeck_core::modes::summary::ResultSummary;
use pcdeck_core::modes::{
    ActionStatus, ActionType, ApplyOutcome, Preset, PresetKind, Preview, RecoveryItem, RevertOutcome, RunState, RunView,
    reason,
};

/// 내장 모드 버튼의 종류(왼쪽부터).
pub const BUILTIN_KINDS: [PresetKind; 3] = [PresetKind::Class, PresetKind::Record, PresetKind::Dev];

/// 내장 모드 버튼 글자 — 지금 언어. 내장 종류가 아니면 빈 글자.
pub fn builtin_label(kind: PresetKind) -> &'static str {
    match kind {
        PresetKind::Class => ui_text::text("native.modes.btn.class"),
        PresetKind::Record => ui_text::text("native.modes.btn.record"),
        PresetKind::Dev => ui_text::text("native.modes.btn.dev"),
        _ => "",
    }
}

/// 패널에 버튼으로 보이는 사용자 모드 수 (나머지는 대시보드에서).
pub const MAX_CUSTOM_BUTTONS: usize = 2;
/// 미리보기에 이름으로 나열하는 닫을 프로그램 수 (나머지는 "외 N개").
pub const PREVIEW_LIST_MAX: usize = 4;

/// 비어 있는 모드 카드의 뒷말 (F-D19 — 미리 채우지 않는다. R2c UX-1: 카드는 "편집 화면"이 아니라 상태를 먼저 말한다)
pub fn empty_mode_tail() -> &'static str {
    ui_text::text("native.modes.empty_tail")
}

/// 비어 있는 모드 카드의 주 버튼 — 대시보드 작업 모드 탭을 연다
pub fn empty_mode_go_label() -> &'static str {
    ui_text::text("native.modes.empty_go")
}

/// 비어 있는 모드 카드의 보조 줄 (F-D19)
pub fn empty_mode_note() -> &'static str {
    ui_text::text("native.modes.empty_note")
}

/// 이름 끝의 "모드"/"mode"(대소문자 무시)를 뗀 이름. 없으면 그대로.
fn strip_mode_suffix(n: &str) -> &str {
    if let Some(s) = n.strip_suffix("모드") { // text-exempt: 저장된 모드 이름 끝의 "모드" 를 떼는 비교(화면 글자 아님)
        return s.trim_end();
    }
    let lower = n.to_lowercase();
    if lower.ends_with("mode") {
        // 소문자화로 바이트 길이가 달라지는 글자(드물다)가 있으면 건드리지 않는다
        if lower.len() == n.len() {
            return n[..n.len() - "mode".len()].trim_end();
        }
    }
    n
}

/// 내장 모드의 기본 이름이면 지금 언어의 버튼 이름으로, 사용자가 지은 이름이면 그대로(재감사 D). 저장된 모드 이름은 사용자 데이터라 처음 만든 언어의
/// 기본 이름("수업"·"Class")으로 남아 있을 수 있다 — 버튼("Class")과 상태 줄·제목("수업 모드")이 어긋나지 않게 같은 이름으로 보인다.
pub fn display_mode_name(name: &str) -> String {
    let n = name.trim();
    let kind = match n.to_lowercase().as_str() {
        "수업" | "class" => PresetKind::Class, // text-exempt: 저장된 내장 모드 기본 이름 비교(화면 글자 아님)
        "녹화" | "record" | "recording" => PresetKind::Record, // text-exempt: 저장된 내장 모드 기본 이름 비교(화면 글자 아님)
        "개발" | "dev" => PresetKind::Dev, // text-exempt: 저장된 내장 모드 기본 이름 비교(화면 글자 아님)
        _ => return n.to_owned(),
    };
    builtin_label(kind).to_owned()
}

/// 이름 끝의 "모드"/"mode" 를 떼고 기본 이름이면 번역한다(없으면 그대로).
fn base_name(n: &str) -> String {
    display_mode_name(strip_mode_suffix(n.trim()))
}

/// `[수업]` 처럼 대괄호에 넣을 모드 이름: 앞뒤 공백과 끝의 "모드"("mode") 를 뗀다(비면 "작업"/"Work").
pub fn bracket_name(name: &str) -> String {
    let n = base_name(name);
    if n.is_empty() { ui_text::text("native.modes.fallback_name").to_owned() } else { n }
}

/// 비어 있는 모드 카드의 제목: "[수업] 모드에 닫을 프로그램이 아직 없습니다".
pub fn empty_mode_head(name: &str) -> String {
    ui_text::format("native.modes.empty_head", &[("name", &bracket_name(name))])
}

/// 한 문장 전체: "[수업] 모드에 닫을 프로그램이 아직 없습니다 — 대시보드에서 고르세요".
/// 카드는 막대 너비(360 DIP)라 한 줄에 다 들어가지 않아 제목([`empty_mode_head`])과 첫 줄([`empty_mode_tail`])로 나눠 그린다.
pub fn empty_mode_sentence(name: &str) -> String {
    format!("{} — {}", empty_mode_head(name), empty_mode_tail())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeSlot {
    Builtin(PresetKind),
    Custom(i64),
}

/// 패널 "작업 모드" 칸.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModePanel {
    /// 적용 중이 아닐 때의 버튼 (자리, 글자)
    pub buttons: Vec<(ModeSlot, String)>,
    /// 적용 중(또는 복구 대기·되돌리기 실패)인 실행: "수업 모드 12분"
    pub active: Option<String>,
    /// [되돌리기] 글자 (None = 버튼 없음)
    pub revert_label: Option<&'static str>,
    /// 결과·진행 한 줄
    pub line: Option<String>,
    /// 버튼을 누를 수 있는가 (엔진 있음·진행 중 아님)
    pub enabled: bool,
    /// [일괄 최적화] 버튼을 보일까 (엔진 있음 — R2c-T3a). 누를 수 있는지는 `enabled`
    pub optimize: bool,
}

/// 막대 ② 자리 (03 §2.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarMode {
    /// "수업 모드 12분" / "수업 모드 적용 중"
    pub text: String,
    /// F-02.6 — 직접 확인이 필요한 대상이 있다 (막대에는 "직접 확인", 접근성 문구에는 전체 문장)
    pub attention: Option<String>,
}

/// 말풍선·미리보기 카드의 글 (제목 + 줄들).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardText {
    pub title: String,
    pub lines: Vec<(String, Tone)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Muted,
    Warn,
}

pub fn mask(name: &str, masked: bool) -> String {
    if masked { MASK.to_owned() } else { text::readable_name(name) }
}

/// 일괄 최적화 이름 — 지금 언어. 저장된 내장 모드 이름([`OPTIMIZE_PRESET_NAME`], 한국어)은 비교용이고 화면에는 이것을 쓴다.
pub fn optimize_name() -> &'static str {
    ui_text::text("native.modes.optimize_name")
}

/// "수업" → "수업 모드"("Class" → "Class mode"), 이미 "…모드"("…mode") 면 그대로. 일괄 최적화 내장 모드("일괄 최적화…")는 "모드" 를 붙이지
/// 않고 이름만 지금 언어로 바꾼다.
pub fn mode_title(name: &str) -> String {
    let n = name.trim();
    if let Some(rest) = n.strip_prefix(OPTIMIZE_PRESET_NAME) {
        return format!("{}{rest}", optimize_name());
    }
    // 기본 이름("수업"·"Class")은 지금 언어의 이름으로 — 이미 "…모드"/"…mode" 로 끝나면 그 뒤에 또 붙이지 않는다
    let translated = display_mode_name(strip_mode_suffix(n));
    if strip_mode_suffix(n).len() != n.len() {
        if translated == strip_mode_suffix(n) { n.to_owned() } else { ui_text::format("native.modes.title", &[("n", &translated)]) }
    } else {
        ui_text::format("native.modes.title", &[("n", &translated)])
    }
}

/// 일괄 최적화 단계 표시 "①"/"②".
pub fn step_mark(step: Step) -> &'static str {
    match step {
        Step::Trim => "①",
        Step::Close => "②",
    }
}

/// 이 실행이 일괄 최적화 ② 인가 (R2c-T3a). `modes.list` 는 내장 `optimize` 모드를 빼고 주므로: 아는 모드 번호(`known`,
/// ② 미리보기의 `preset_id`)와 같거나, 모드 목록에 없는 모드이면서 이름이 내장 이름으로 시작한다(사용자 모드는 그 이름으로
/// 시작할 수 없다 — core `validate`). ① 은 `completed` 로 끝나 화면이 다룰 실행이 되지 않는다.
pub fn is_optimize_run(r: &RunView, presets: &[Preset], known: Option<i64>) -> bool {
    is_optimize_preset(r.run.preset_id, &r.run.preset_name, presets, known)
}

/// [`is_optimize_run`] 의 판정을 모드 번호·이름만으로(복구 대기 항목에도 쓴다).
pub fn is_optimize_preset(preset_id: Option<i64>, preset_name: &str, presets: &[Preset], known: Option<i64>) -> bool {
    if known.is_some() && preset_id == known {
        return true;
    }
    preset_name.trim().starts_with(OPTIMIZE_PRESET_NAME) && !presets.iter().any(|p| Some(p.id) == preset_id)
}

/// 되돌리기 진행·결과 말풍선에 쓸 이름 — 일괄 최적화 ② 면 막대·패널과 같은 "일괄 최적화 ②"(R2c-T4 A2: 전에는 내장 모드
/// 이름 그대로라 "일괄 최적화 되돌림"), 나머지는 모드 이름. 일괄 최적화는 저장 이름(한국어)으로 돌려주고 [`mode_title`] 이 지금 언어로 바꾼다.
pub fn revert_name(preset_id: Option<i64>, preset_name: &str, presets: &[Preset], known: Option<i64>) -> String {
    if is_optimize_preset(preset_id, preset_name, presets, known) {
        format!("{OPTIMIZE_PRESET_NAME} {}", step_mark(Step::Close))
    } else {
        preset_name.to_owned()
    }
}

/// 막대·패널에 보이는 실행 이름: 일괄 최적화 ② 는 "일괄 최적화 ②", 나머지는 "수업 모드".
pub fn run_title(r: &RunView, optimize: bool) -> String {
    if optimize { mode_title(&format!("{OPTIMIZE_PRESET_NAME} {}", step_mark(Step::Close))) } else { mode_title(&r.run.preset_name) }
}

/// 막대 글자 "일괄 최적화 ② 12분" 의 앞부분 — 막대 자기 검사의 최악 폭 계산이 같은 글자를 만든다.
pub fn optimize_close_title() -> String {
    mode_title(&format!("{OPTIMIZE_PRESET_NAME} {}", step_mark(Step::Close)))
}

/// "{이름} {n}분" — 덱의 적용 중 글자.
pub fn elapsed_text(title: &str, minutes: i64) -> String {
    ui_text::format("native.modes.elapsed", &[("t", title), ("n", &minutes.to_string())])
}

/// 막대(·트레이)용 — 영어는 "12m" 으로 줄여 막대 최악 폭에 들어가게 한다.
pub fn elapsed_text_bar(title: &str, minutes: i64) -> String {
    ui_text::format("native.modes.elapsed_bar", &[("t", title), ("n", &minutes.to_string())])
}

/// 경과 분 (음수·시계 되돌림은 0).
pub fn elapsed_min(now_ms: i64, since_ms: i64) -> i64 {
    (now_ms - since_ms).max(0) / 60_000
}

/// 버튼 자리 → 모드. 내장은 그 종류의 켜진 모드 중 첫 번째(없으면 꺼진 것), 사용자 모드는 번호.
pub fn preset_for(presets: &[Preset], slot: ModeSlot) -> Option<&Preset> {
    match slot {
        ModeSlot::Builtin(kind) => {
            presets.iter().find(|p| p.kind == kind && p.enabled).or_else(|| presets.iter().find(|p| p.kind == kind))
        }
        ModeSlot::Custom(id) => presets.iter().find(|p| p.id == id),
    }
}

/// 모드에 할 일이 하나도 없는가 (닫기·효율 항목이 없고 전원·절전 방지·동기화도 꺼짐) — 미리보기를 묻기 전에 안내한다.
pub fn preset_is_empty(p: &Preset) -> bool {
    !p.items.iter().any(|i| i.enabled) && p.power_plan_guid.is_none() && !p.keep_awake && !p.pause_cloud
}

/// 지금 화면이 다룰 실행: 적용·되돌리기 중, 적용됨, 되돌리기 실패 중 가장 최근 것.
pub fn current_run(runs: &[RunView]) -> Option<&RunView> {
    runs.iter().find(|r| {
        matches!(r.run.state, RunState::Applying | RunState::Active | RunState::Reverting | RunState::RevertFailed)
    })
}

/// 진행 중인 요청 (이 화면이 보낸 것).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Busy {
    Applying(String),
    Reverting(String),
    /// 일괄 최적화 ①·② 실행 중 (R2c-T3a) — 그동안 다른 모드 버튼은 누를 수 없다(엔진 바쁨)
    Optimizing(Step),
    /// 기준 상태로 되돌리는 중 (R-048 — 닫기에 이어 ①)
    Baseline,
}

impl Busy {
    /// 막대 글자 "수업 모드 적용 중" / "일괄 최적화 ① 실행 중".
    pub fn bar_text(&self) -> String {
        match self {
            Busy::Applying(n) => ui_text::format("native.modes.bar.applying", &[("t", &mode_title(n))]),
            Busy::Reverting(n) => ui_text::format("native.modes.bar.reverting", &[("t", &mode_title(n))]),
            Busy::Baseline => ui_text::text("native.modes.bar.baseline").to_owned(),
            Busy::Optimizing(s) => ui_text::format("native.modes.bar.optimizing", &[("step", step_mark(*s))]),
        }
    }

    /// 패널 결과 줄.
    pub fn panel_line(&self) -> String {
        match self {
            Busy::Applying(n) => ui_text::format("native.modes.line.applying", &[("t", &mode_title(n))]),
            Busy::Reverting(n) => ui_text::format("native.modes.bar.reverting", &[("t", &mode_title(n))]),
            Busy::Optimizing(_) | Busy::Baseline => ui_text::format("native.modes.line.optimizing", &[("bar", &self.bar_text())]),
        }
    }
}

/// `optimize` = `run` 이 일괄 최적화 ② 인가([`is_optimize_run`]) — 막대 글자가 "일괄 최적화 ② 12분".
pub fn bar_mode(run: Option<&RunView>, busy: Option<&Busy>, attention: &[String], masked: bool, now_ms: i64, optimize: bool) -> Option<BarMode> {
    let attention = (!attention.is_empty()).then(|| attention_text(attention, masked));
    let text = match (busy, run) {
        (Some(b), _) => b.bar_text(),
        (None, Some(r)) => match r.run.state {
            RunState::Active => elapsed_text_bar(&run_title(r, optimize), elapsed_min(now_ms, r.run.applied_at_ms.unwrap_or(r.run.started_at_ms))),
            RunState::RevertFailed => ui_text::format("native.modes.revert_failed", &[("t", &run_title(r, optimize))]),
            _ => ui_text::format("native.modes.needs_check", &[("t", &run_title(r, optimize))]),
        },
        (None, None) => return None,
    };
    Some(BarMode { text, attention })
}

/// F-02.6 "X 가 확인을 기다립니다 (추정)".
pub fn attention_text(targets: &[String], masked: bool) -> String {
    let first = mask(&targets[0], masked);
    if targets.len() == 1 {
        ui_text::format("native.modes.attention_one", &[("first", &first)])
    } else {
        ui_text::format("native.modes.attention_many", &[("first", &first), ("n", &(targets.len() - 1).to_string())])
    }
}

pub fn panel_view(
    presets: &[Preset],
    run: Option<&RunView>,
    busy: Option<&Busy>,
    last_line: Option<&str>,
    unavailable: Option<&str>,
    now_ms: i64,
    optimize_run: bool,
) -> ModePanel {
    if let Some(why) = unavailable {
        return ModePanel { line: Some(why.to_owned()), ..ModePanel::default() };
    }
    let mut buttons: Vec<(ModeSlot, String)> = BUILTIN_KINDS.iter().map(|k| (ModeSlot::Builtin(*k), builtin_label(*k).to_owned())).collect();
    buttons.extend(
        presets
            .iter()
            .filter(|p| p.kind == PresetKind::Custom && p.enabled)
            .take(MAX_CUSTOM_BUTTONS)
            .map(|p| (ModeSlot::Custom(p.id), p.name.clone())),
    );
    let busy_line = busy.map(Busy::panel_line);
    let Some(r) = run else {
        return ModePanel {
            buttons,
            active: None,
            revert_label: None,
            line: busy_line.or_else(|| last_line.map(str::to_owned)),
            enabled: busy.is_none(),
            optimize: true,
        };
    };
    let name = run_title(r, optimize_run);
    let stuck = |key: &'static str| ui_text::format(key, &[("t", &name)]);
    let (active, revert_label) = match r.run.state {
        RunState::Active => (
            elapsed_text(&name, elapsed_min(now_ms, r.run.applied_at_ms.unwrap_or(r.run.started_at_ms))),
            Some(ui_text::text("native.modes.revert")),
        ),
        RunState::RevertFailed => (stuck("native.modes.stuck_revert_failed"), Some(ui_text::text("native.modes.revert_again"))),
        RunState::Reverting => (stuck("native.modes.stuck_reverting"), Some(ui_text::text("native.modes.revert_resume"))),
        _ => (stuck("native.modes.stuck_applying"), Some(ui_text::text("native.modes.revert"))),
    };
    ModePanel {
        buttons,
        active: Some(active),
        revert_label,
        line: busy_line.or_else(|| last_line.map(str::to_owned)),
        enabled: busy.is_none(),
        optimize: true,
    }
}

fn power_line(p: &PowerNote) -> &'static str {
    ui_text::text(match p {
        PowerNote::NotRequested => "native.modes.power.not_requested",
        PowerNote::SinglePlanOnly => "native.modes.power.single_plan",
        PowerNote::UnknownScheme => "native.modes.power.unknown_scheme",
        PowerNote::AlreadyActive => "native.modes.power.already_active",
        PowerNote::Change { .. } => "native.modes.power.change",
        PowerNote::ReadFailed => "native.modes.power.read_failed",
    })
}

/// 코어가 한국어로 만든 미리보기 경고(`plan::WARN_*`)를 같은 뜻의 지금 언어 문구로. 모르는 경고는 코어가 준 글자 그대로.
fn warning_text(w: &str) -> String {
    if w == WARN_UNSAVED {
        ui_text::text("native.modes.warn.unsaved").to_owned()
    } else if w == WARN_CLOUD {
        ui_text::text("native.modes.warn.cloud").to_owned()
    } else {
        w.to_owned()
    }
}

/// 미리보기 카드 글. `has_work` = [적용] 을 누를 수 있는가.
pub fn preview_text(name: &str, p: &Preview, masked: bool) -> (CardText, bool) {
    let plan = &p.plan;
    let mut lines = vec![(
        ui_text::format(
            "native.modes.pv.counts",
            &[("close", &plan.close_count().to_string()), ("throttle", &plan.throttle_count().to_string())],
        ),
        Tone::Normal,
    )];
    let closes: Vec<_> =
        plan.actions.iter().filter(|a| a.action_type == ActionType::CloseApp && a.status == ActionStatus::Pending).collect();
    for a in closes.iter().take(PREVIEW_LIST_MAX) {
        let size = a.commit_bytes.map(|b| format!(" · {} GB", text::fmt_gb(b))).unwrap_or_default();
        lines.push((format!("  {}{size}", mask(&a.label, masked)), Tone::Muted));
    }
    if closes.len() > PREVIEW_LIST_MAX {
        lines.push((ui_text::format("native.modes.pv.more", &[("n", &(closes.len() - PREVIEW_LIST_MAX).to_string())]), Tone::Muted));
    }
    lines.push((power_line(&plan.power).to_owned(), Tone::Normal));
    let cloud = plan.cloud_targets();
    lines.push((
        if cloud.is_empty() {
            ui_text::text("native.modes.pv.cloud_same").to_owned()
        } else {
            let names = cloud.iter().map(|c| mask(c, masked)).collect::<Vec<_>>().join(", ");
            ui_text::format("native.modes.pv.cloud_pause", &[("names", &names)])
        },
        Tone::Normal,
    ));
    let awake = ui_text::text(if plan.keep_awake() { "native.modes.on" } else { "native.modes.off" });
    lines.push((ui_text::format("native.modes.pv.awake", &[("v", awake)]), Tone::Normal));
    lines.push((ui_text::format("native.modes.pv.freed", &[("gb", &text::fmt_gb(plan.expected_freed_commit()))]), Tone::Normal));
    let protected = plan.protected_count();
    let not_run = plan.actions.iter().filter(|a| a.status != ActionStatus::Pending).count();
    if not_run > 0 {
        let extra = if protected > 0 { ui_text::format("native.modes.pv.protected_extra", &[("n", &protected.to_string())]) } else { String::new() };
        lines.push((ui_text::format("native.modes.pv.skipped", &[("n", &not_run.to_string()), ("extra", &extra)]), Tone::Muted));
    }
    for w in &p.warnings {
        lines.push((warning_text(w), Tone::Warn));
    }
    let has_work = plan.has_work();
    if !has_work {
        lines.push((ui_text::text("native.modes.pv.nothing").to_owned(), Tone::Warn));
    }
    (CardText { title: ui_text::format("native.modes.pv.title", &[("t", &mode_title(name))]), lines }, has_work)
}

/// 시험·기록용: 미리보기에서 실제로 실행될 대상 (이름 pid…). 화면 문구가 아니다 — 발표 모드와 무관하게 events.log 에만.
pub fn preview_targets(p: &Preview) -> Vec<String> {
    p.plan
        .actions
        .iter()
        .filter(|a| a.status == ActionStatus::Pending)
        .map(|a| {
            let pids: Vec<String> = match a.before.get("instances") {
                Some(pcdeck_core::json::Value::Array(list)) => {
                    list.iter().filter_map(|v| v.get("pid").and_then(pcdeck_core::json::Value::as_i64)).map(|p| p.to_string()).collect()
                }
                _ => Vec::new(),
            };
            format!("{}:{}[{}]", a.action_type.as_str(), a.target, pids.join(","))
        })
        .collect()
}

/// 이유 코드 → 쉬운 말(지금 언어). 코어 `modes::reason_ko` 와 같은 코드 → 같은 뜻.
pub fn reason_text(code: &str) -> &'static str {
    ui_text::text(match code {
        reason::PROTECTED_TARGET => "native.modes.reason.protected_target",
        reason::TIMEOUT => "native.modes.reason.timeout",
        reason::DIALOG_SUSPECTED => "native.modes.reason.dialog_suspected",
        reason::ACCESS_DENIED => "native.modes.reason.access_denied",
        reason::ELEVATED_PROCESS => "native.modes.reason.elevated_process",
        reason::INTERRUPTED => "native.modes.reason.interrupted",
        reason::NO_WINDOW => "native.modes.reason.no_window",
        reason::INTERRUPTED_MIDWAY => "native.modes.reason.interrupted_midway",
        reason::NOT_RUNNING => "native.modes.reason.not_running",
        reason::TARGET_GONE => "native.modes.reason.target_gone",
        reason::ALREADY_RUNNING => "native.modes.reason.already_running",
        reason::RESTORE_NONE => "native.modes.reason.restore_none",
        reason::ASK_USER => "native.modes.reason.ask_user",
        reason::NO_EXE_PATH => "native.modes.reason.no_exe_path",
        reason::BEFORE_UNREADABLE => "native.modes.reason.before_unreadable",
        reason::NOT_SUPPORTED => "native.modes.reason.not_supported",
        reason::BAD_BEFORE_STATE => "native.modes.reason.bad_before_state",
        reason::FOREGROUND_WINDOW => "native.modes.reason.foreground_window",
        _ => "native.modes.reason.other",
    })
}

/// "성공 N · 거부 M · 실패 K · 건너뜀 L" (+ 물어본 것이 있으면 " · 물어봄 A") — 코어 `ResultSummary::text_ko` 와 같은 숫자, 지금 언어.
pub fn summary_text(s: &ResultSummary) -> String {
    let mut out = ui_text::format(
        "native.modes.summary",
        &[
            ("ok", &s.success.to_string()),
            ("refused", &s.refused.to_string()),
            ("failed", &s.failed.to_string()),
            ("skipped", &s.skipped.to_string()),
        ],
    );
    if s.asked > 0 {
        out.push_str(&ui_text::format("native.modes.summary.asked", &[("n", &s.asked.to_string())]));
    }
    out
}

pub(super) fn reason_line(s: &ResultSummary, masked: bool) -> Option<String> {
    let it = s.items.iter().find(|i| {
        !matches!(i.status, ActionStatus::Done | ActionStatus::Reverted)
            && i.reason.as_deref().is_some_and(|r| r != reason::NOT_RUNNING && r != reason::RESTORE_NONE && r != reason::ASK_USER)
    })?;
    Some(format!("{}: {}", mask(&it.target, masked), it.reason.as_deref().map(reason_text).unwrap_or("")))
}

fn commit_line(before: Option<i64>, after: Option<i64>) -> Option<String> {
    Some(ui_text::format("native.modes.commit_line", &[("before", &text::fmt_gb(before?)), ("after", &text::fmt_gb(after?))]))
}

/// 적용 결과 말풍선 (F-02.17 + F-02.6 + F-02.10 전후 커밋).
pub fn apply_result(name: &str, o: &ApplyOutcome, masked: bool) -> CardText {
    if o.existing {
        return CardText {
            title: ui_text::format("native.modes.existing.title", &[("t", &mode_title(name))]),
            lines: vec![(ui_text::text("native.modes.existing.line").to_owned(), Tone::Muted)],
        };
    }
    let mut lines = vec![(summary_text(&o.summary), Tone::Normal)];
    if !o.summary.needs_attention.is_empty() {
        lines.push((ui_text::format("native.modes.not_forced", &[("a", &attention_text(&o.summary.needs_attention, masked))]), Tone::Warn));
    } else if let Some(r) = reason_line(&o.summary, masked) {
        lines.push((r, Tone::Muted));
    }
    if let Some(c) = commit_line(o.commit_before, o.commit_after) {
        lines.push((c, Tone::Muted));
    }
    CardText { title: ui_text::format("native.modes.apply.title", &[("t", &mode_title(name))]), lines }
}

/// 되돌리기 결과 말풍선 (F-02.17 — 다시 실행했으면 `restore_note`).
pub fn revert_result(name: &str, o: &RevertOutcome, masked: bool) -> CardText {
    let t = mode_title(name);
    if o.in_progress {
        return CardText {
            title: ui_text::format("native.modes.revert.in_progress", &[("t", &t)]),
            lines: vec![(ui_text::text("native.modes.revert.in_progress_line").to_owned(), Tone::Muted)],
        };
    }
    if o.already {
        return CardText {
            title: ui_text::format("native.modes.revert.already", &[("t", &t)]),
            lines: vec![(ui_text::text("native.modes.revert.already_line").to_owned(), Tone::Muted)],
        };
    }
    let mut lines = vec![(summary_text(&o.summary), Tone::Normal)];
    if !o.leftover.is_empty() {
        lines.push((ui_text::format("native.modes.revert.leftover", &[("n", &o.leftover.len().to_string())]), Tone::Warn));
    } else if let Some(r) = reason_line(&o.summary, masked) {
        lines.push((r, Tone::Muted));
    }
    if o.summary.restore_note.is_some() {
        lines.push((ui_text::text("native.modes.note.restore").to_owned(), Tone::Muted));
    }
    CardText { title: ui_text::format("native.modes.revert.title", &[("t", &t)]), lines }
}

/// 패널 결과 한 줄.
pub fn apply_line(o: &ApplyOutcome) -> String {
    let fail = o.summary.refused + o.summary.failed;
    if fail > 0 {
        ui_text::format("native.modes.apply_line_fail", &[("s", &summary_text(&o.summary)), ("n", &fail.to_string())])
    } else {
        summary_text(&o.summary)
    }
}

pub fn revert_line(o: &RevertOutcome) -> String {
    ui_text::format("native.modes.revert_line", &[("s", &summary_text(&o.summary))])
}

/// 복원 정책 `ask` 항목 (F-02.12).
pub fn ask_text(target: &str, masked: bool) -> CardText {
    CardText {
        title: ui_text::format("native.modes.ask.title", &[("app", &mask(target, masked))]),
        lines: vec![(ui_text::text("native.modes.ask.line").to_owned(), Tone::Muted)],
    }
}

fn state_text(s: RunState) -> &'static str {
    ui_text::text(match s {
        RunState::Applying => "native.modes.state.applying",
        RunState::Active => "native.modes.state.active",
        RunState::Reverting => "native.modes.state.reverting",
        _ => "native.modes.state.other",
    })
}

/// 시작 시 복구 안내 (F-02.13).
pub fn recovery_text(r: &RecoveryItem) -> CardText {
    let mut lines = vec![(
        ui_text::format("native.modes.recovery.line", &[("t", &mode_title(&r.preset_name)), ("state", state_text(r.found_state))]),
        Tone::Normal,
    )];
    let undo = r.done_count + r.uncertain_count;
    let extra = if r.uncertain_count > 0 {
        ui_text::format("native.modes.recovery.uncertain", &[("n", &r.uncertain_count.to_string())])
    } else {
        String::new()
    };
    lines.push((ui_text::format("native.modes.recovery.undo", &[("n", &undo.to_string()), ("extra", &extra)]), Tone::Muted));
    if !r.can_keep {
        lines.push((ui_text::text("native.modes.recovery.only_revert").to_owned(), Tone::Muted));
    }
    CardText { title: ui_text::text("native.modes.recovery.title").to_owned(), lines }
}

/// 트리거·해제 카드의 이유 줄: 프로그램이 시작됐다 / 메모리가 부족하다.
fn why_started(exe: Option<&str>, masked: bool) -> String {
    match exe {
        Some(e) => ui_text::format("native.modes.trigger.started", &[("app", &mask(e, masked))]),
        None => ui_text::text("native.modes.trigger.pressure").to_owned(),
    }
}

/// 트리거 알림 (F-02.14 "알림만").
pub fn trigger_text(name: &str, exe: Option<&str>, masked: bool) -> CardText {
    CardText {
        title: ui_text::format("native.modes.trigger.title", &[("t", &mode_title(name))]),
        lines: vec![(why_started(exe, masked), Tone::Normal), (ui_text::text("native.modes.trigger.preview_first").to_owned(), Tone::Muted)],
    }
}

/// 예약 알림 (F-15.1 — F-02.14 와 같은 카드, R7-S3). 제목 = "수업 — 예약 시각 10분 전"(코어 `schedule::card_title` 와 같은 틀, 지금 언어).
pub fn schedule_title(mode_name: &str, minutes_left: u16) -> String {
    if minutes_left == 0 {
        ui_text::format("native.modes.schedule.title_now", &[("t", mode_name)])
    } else {
        ui_text::format("native.modes.schedule.title", &[("t", mode_name), ("n", &minutes_left.to_string())])
    }
}

pub fn schedule_text(title: &str) -> CardText {
    CardText { title: title.to_owned(), lines: vec![(ui_text::text("native.modes.trigger.preview_first").to_owned(), Tone::Muted)] }
}

/// 해제 제안 (F-02.16).
pub fn release_text(name: &str, exe: &str, masked: bool) -> CardText {
    CardText {
        title: ui_text::format("native.modes.release.title", &[("t", &mode_title(name))]),
        lines: vec![(ui_text::format("native.modes.release.ended", &[("app", &mask(exe, masked))]), Tone::Normal)],
    }
}

/// 카운트다운 (F-02.14·F-02.16 `auto_apply=1`).
pub fn countdown_text(name: &str, left_sec: u32, release: bool, exe: Option<&str>, masked: bool) -> CardText {
    let why = match exe {
        Some(e) if release => ui_text::format("native.modes.release.ended", &[("app", &mask(e, masked))]),
        _ => why_started(exe, masked),
    };
    let key = if release { "native.modes.countdown.release" } else { "native.modes.countdown.apply" };
    CardText {
        title: ui_text::format(key, &[("n", &left_sec.to_string()), ("t", &mode_title(name))]),
        lines: vec![(why, Tone::Normal), (ui_text::text("native.modes.countdown.cancel").to_owned(), Tone::Muted)],
    }
}

pub fn trigger_name(t: ScreenTrigger) -> &'static str {
    match t {
        ScreenTrigger::Manual => "manual",
        ScreenTrigger::AlertClick => "alert_click",
        ScreenTrigger::Auto => "auto",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pcdeck_core::modes::{Run, TriggerSource};

    fn preset(id: i64, kind: PresetKind, name: &str, enabled: bool) -> Preset {
        Preset {
            id,
            name: name.into(),
            kind,
            enabled,
            triggers: Vec::new(),
            auto_apply: false,
            countdown_sec: 10,
            power_plan_guid: None,
            keep_awake: false,
            pause_cloud: false,
            created_at_ms: 0,
            updated_at_ms: 0,
            items: Vec::new(),
        }
    }

    fn run(state: RunState, name: &str, applied: Option<i64>) -> RunView {
        let empty = ResultSummary {
            success: 0,
            refused: 0,
            failed: 0,
            skipped: 0,
            asked: 0,
            items: Vec::new(),
            needs_attention: Vec::new(),
            restore_note: None,
            ask_user: Vec::new(),
        };
        RunView {
            run: Run {
                id: 7,
                preset_id: Some(1),
                preset_name: name.into(),
                trigger_source: TriggerSource::Manual,
                requested_by_device_id: None,
                auto_applied: false,
                state,
                started_at_ms: 1_000,
                applied_at_ms: applied,
                reverted_at_ms: None,
                recovered_at_ms: None,
                commit_before_bytes: None,
                commit_after_bytes: None,
                avail_phys_before_bytes: None,
                avail_phys_after_bytes: None,
                refused_count: 0,
                failed_count: 0,
                note: None,
            },
            apply: empty,
            revert: None,
        }
    }

    #[test]
    fn titles_and_elapsed() {
        assert_eq!(mode_title("수업"), "수업 모드");
        assert_eq!(mode_title("발표 모드"), "발표 모드");
        assert_eq!(elapsed_min(60_000 * 12 + 59_000, 0), 12);
        assert_eq!(elapsed_min(0, 5_000), 0, "시계가 되돌아가도 음수가 아니다");
    }

    #[test]
    fn builtin_slot_prefers_enabled_preset_of_that_kind() {
        let ps = vec![preset(1, PresetKind::Class, "꺼진 수업", false), preset(2, PresetKind::Class, "수업", true)];
        assert_eq!(preset_for(&ps, ModeSlot::Builtin(PresetKind::Class)).map(|p| p.id), Some(2));
        assert!(preset_for(&ps, ModeSlot::Builtin(PresetKind::Dev)).is_none(), "없으면 버튼은 '먼저 고르세요' 안내");
        assert!(preset_is_empty(&ps[1]));
    }

    #[test]
    fn panel_shows_builtins_customs_then_active_line() {
        let ps = vec![preset(3, PresetKind::Custom, "내 모드", true), preset(4, PresetKind::Custom, "꺼짐", false)];
        let v = panel_view(&ps, None, None, None, None, 0, false);
        let labels: Vec<&str> = v.buttons.iter().map(|(_, l)| l.as_str()).collect();
        assert_eq!(labels, ["수업", "녹화", "개발", "내 모드"]);
        assert!(v.active.is_none() && v.enabled && v.optimize);
        let r = run(RunState::Active, "수업", Some(1_000));
        let v = panel_view(&ps, Some(&r), None, Some("성공 2 · 거부 1 · 실패 0 · 건너뜀 0"), None, 1_000 + 12 * 60_000, false);
        assert_eq!(v.active.as_deref(), Some("수업 모드 12분"));
        assert_eq!(v.revert_label, Some("되돌리기"));
        let v = panel_view(&ps, None, Some(&Busy::Applying("수업".into())), None, None, 0, false);
        assert!(!v.enabled);
        assert!(v.line.unwrap().contains("적용 중"));
        let v = panel_view(&ps, None, None, None, Some("안전 모드"), 0, false);
        assert!(v.buttons.is_empty() && !v.enabled && !v.optimize, "엔진이 없으면 [일괄 최적화] 도 없다");
    }

    #[test]
    fn bar_mode_text_and_attention_masking() {
        let r = run(RunState::Active, "수업", Some(0));
        let b = bar_mode(Some(&r), None, &["pcdeck-fixture-dialog.exe".into()], false, 12 * 60_000, false).unwrap();
        assert_eq!(b.text, "수업 모드 12분");
        assert_eq!(b.attention.as_deref(), Some("pcdeck-fixture-dialog.exe 가 확인을 기다립니다 (추정)"));
        let m = bar_mode(Some(&r), None, &["chrome.exe".into(), "code.exe".into()], true, 0, false).unwrap();
        let a = m.attention.unwrap();
        assert!(a.starts_with(MASK) && !a.contains("Chrome") && a.contains("외 1개"));
        assert!(bar_mode(None, None, &[], false, 0, false).is_none());
        assert_eq!(bar_mode(None, Some(&Busy::Reverting("녹화".into())), &[], false, 0, false).unwrap().text, "녹화 모드 되돌리는 중");
    }

    #[test]
    fn optimize_close_run_reads_as_optimize_two_on_bar_and_panel() {
        let mut r = run(RunState::Active, "일괄 최적화", Some(0));
        r.run.preset_id = Some(42);
        let presets = vec![preset(1, PresetKind::Class, "수업", true)];
        assert!(is_optimize_run(&r, &presets, None), "모드 목록에 없고 내장 이름");
        assert!(is_optimize_run(&r, &presets, Some(42)));
        let b = bar_mode(Some(&r), None, &[], false, 12 * 60_000, true).unwrap();
        assert_eq!(b.text, "일괄 최적화 ② 12분");
        let v = panel_view(&presets, Some(&r), None, None, None, 3 * 60_000, true);
        assert_eq!(v.active.as_deref(), Some("일괄 최적화 ② 3분"));
        assert_eq!(v.revert_label, Some("되돌리기"), "② 는 R2 와 같은 [되돌리기]");
        // 사용자 모드는 내장 이름으로 시작해도 모드 목록에 있으면 일괄 최적화가 아니다(옛 이름 — core 가 내장 쪽에 번호를 붙임)
        let mut u = run(RunState::Active, "일괄 최적화", Some(0));
        u.run.preset_id = Some(1);
        let user = vec![preset(1, PresetKind::Custom, "일괄 최적화", true)];
        assert!(!is_optimize_run(&u, &user, None));
        assert!(!is_optimize_run(&run(RunState::Active, "수업", Some(0)), &presets, None));
        assert_eq!(mode_title("일괄 최적화"), "일괄 최적화", "'모드' 를 붙이지 않는다");
    }

    /// R2c-T4 A2: ② 되돌리기 진행·결과 말풍선도 막대·패널과 같은 "일괄 최적화 ②".
    #[test]
    fn optimize_close_revert_bubble_reads_as_optimize_two() {
        let presets = vec![preset(1, PresetKind::Class, "수업", true)];
        let name = revert_name(Some(42), "일괄 최적화", &presets, Some(42));
        assert_eq!(name, "일괄 최적화 ②");
        assert_eq!(revert_name(Some(42), "일괄 최적화", &presets, None), "일괄 최적화 ②", "번호를 몰라도 이름으로");
        assert_eq!(revert_name(Some(1), "수업", &presets, Some(42)), "수업", "작업 모드는 그대로");
        let r = run(RunState::Reverted, "x", None);
        let o = RevertOutcome { run_id: 7, state: RunState::Reverted, already: false, in_progress: false, summary: r.apply, leftover: Vec::new() };
        assert_eq!(revert_result(&name, &o, false).title, "일괄 최적화 ② 되돌림");
        assert_eq!(revert_result("수업", &o, false).title, "수업 모드 되돌림");
        assert_eq!(Busy::Reverting(name).bar_text(), "일괄 최적화 ② 되돌리는 중");
    }

    #[test]
    fn optimizing_busy_disables_mode_buttons_and_reads_on_bar() {
        let ps = vec![preset(3, PresetKind::Custom, "내 모드", true)];
        let busy = Busy::Optimizing(Step::Trim);
        let v = panel_view(&ps, None, Some(&busy), None, None, 0, false);
        assert!(!v.enabled, "① 실행 중에는 다른 모드 적용 버튼을 누를 수 없다");
        assert_eq!(v.line.as_deref(), Some("일괄 최적화 ① 실행 중 — 끝날 때까지 다른 모드는 누를 수 없습니다"));
        assert_eq!(bar_mode(None, Some(&busy), &[], false, 0, false).unwrap().text, "일괄 최적화 ① 실행 중");
        assert_eq!(Busy::Optimizing(Step::Close).bar_text(), "일괄 최적화 ② 실행 중");
    }

    #[test]
    fn current_run_skips_finished() {
        let runs = vec![run(RunState::Reverted, "a", None), run(RunState::Active, "b", Some(0))];
        assert_eq!(current_run(&runs).map(|r| r.run.preset_name.as_str()), Some("b"));
        assert!(current_run(&runs[..1]).is_none());
    }

    #[test]
    fn countdown_and_trigger_texts_mask_program_names() {
        let c = countdown_text("수업", 7, false, Some("zoom.exe"), true);
        assert_eq!(c.title, "7초 뒤 수업 모드를 적용합니다");
        assert!(!c.lines[0].0.contains("Zoom") && c.lines[0].0.contains(MASK));
        let t = trigger_text("수업", None, false);
        assert!(t.lines[0].0.contains("85%"));
        assert!(release_text("수업", "zoom.exe", false).lines[0].0.contains("Zoom"));
    }
}
