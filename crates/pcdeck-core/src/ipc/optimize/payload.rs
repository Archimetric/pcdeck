//! IF-09 `optimize.*` 응답 직렬화 (R2c-T2) — 응답 `ok` 의 모양. 문구는 `modes::optimize::text`(03 원문) 그대로 싣는다.

use super::super::modes::{apply_value, run_value};
use crate::i18n::table::{native_optimize as n, resp_optimize as r};
use crate::json::{Object, Value};
use crate::modes::optimize::{
    BaselineApplied, BaselinePreview, BaselineSummary, ClosePreview, HeavyList, MemoryNow, OptimizeApplied, OptimizePreview, OptimizeRun, ProtectedList, Step, TrimPart,
    TrimPreview, TrimSkip, text,
};
use crate::modes::types::{PresetItem, reason_ko};
use crate::protect::table;

/// 일괄 최적화 명령의 성공 결과 (응답 `ok` 의 내용).
#[derive(Clone, Debug, PartialEq)]
pub enum OptimizePayload {
    Preview(Box<OptimizePreview>),
    Applied(OptimizeApplied),
    HeavyList(HeavyList),
    HeavySaved { preset_id: i64 },
    ProtectedList(ProtectedList),
    /// 실행 기록 + 응답 시점의 전체 물리 메모리(화면의 "사용 중 메모리 = 전체 − 가용" 계산용).
    ///
    /// **한계**: `mode_runs` 에는 전체 용량 칸이 없다(컬럼 추가 없이 R2c-T4 결함 묶음 A1). 그래서 실행 시점이 아니라
    /// **이 응답을 만든 시점**의 값이다 — 그 사이 메모리를 바꿔 끼우지 않는 한 같은 값이고, 바뀌었다면 옛 실행의
    /// "사용 중 메모리" 는 지금 용량으로 계산된다. 읽지 못하면 `None`(화면은 "—").
    Runs { runs: Vec<OptimizeRun>, total_phys_bytes: Option<i64> },
    /// 저장한 기준(없으면 `None`) — R-048
    BaselineInfo(Option<BaselineSummary>),
    BaselineSaved(BaselineSummary),
    BaselinePreview(Box<BaselinePreview>),
    BaselineApplied(Box<BaselineApplied>),
}

fn baseline_value(b: &BaselineSummary) -> Value {
    Value::object([
        ("saved_at_ms", Value::from(b.saved_at_ms)),
        ("commit_bytes", Value::from(b.commit_bytes)),
        ("in_use_bytes", Value::from(b.in_use_bytes)),
        ("name_count", Value::from(b.name_count)),
    ])
}

fn baseline_preview_value(p: &BaselinePreview) -> Value {
    let items = p
        .lines
        .iter()
        .map(|l| {
            Value::object([("exe_name", Value::from(l.exe_name.as_str())), ("commit_bytes", Value::from(l.commit_bytes))])
        })
        .collect();
    Value::object([
        ("baseline", baseline_value(&p.baseline)),
        ("items", Value::Array(items)),
        ("hidden_count", Value::from(p.hidden)),
        (
            "skipped",
            Value::object([
                ("protected", Value::from(p.skipped.protected)),
                ("no_window", Value::from(p.skipped.no_window)),
                ("permission", Value::from(p.skipped.permission)),
            ]),
        ),
        ("replaces_run", Value::from(p.replaces_run)),
        ("row_warning", Value::from(n::ROW_WARNING.now())),
        ("row_warning_ko", Value::from(text::ROW_WARNING)),
        ("preview_token", Value::from(p.token.clone())),
        ("memory", memory_value(&p.memory)),
    ])
}

fn baseline_applied_value(a: &BaselineApplied) -> Value {
    let trim = match &a.trim {
        TrimPart::Ran { outcome, recheck_due_at_ms } => {
            Value::object([("result", apply_value(outcome)), ("recheck_due_at_ms", Value::from(*recheck_due_at_ms))])
        }
        TrimPart::Skipped(s) => Value::object([
            ("skipped", Value::from(s.code())),
            ("mode", Value::from(if let TrimSkip::ModeActive(name) = s { Some(name.clone()) } else { None })),
            ("error", Value::from(if let TrimSkip::Failed(code) = s { Some(*code) } else { None })),
        ]),
    };
    let (commit_after, avail_after) = a.after();
    Value::object([
        ("baseline", baseline_value(&a.baseline)),
        ("close", apply_value(&a.close)),
        ("trim", trim),
        ("commit_after_bytes", Value::from(commit_after)),
        ("avail_phys_after_bytes", Value::from(avail_after)),
        ("total_phys_bytes", Value::from(a.total_phys_bytes)),
    ])
}

fn memory_value(m: &MemoryNow) -> Value {
    Value::object([
        ("commit_bytes", Value::from(m.commit_bytes)),
        ("avail_phys_bytes", Value::from(m.avail_phys_bytes)),
        ("total_phys_bytes", Value::from(m.total_phys_bytes)),
        ("in_use_bytes", Value::from(m.in_use_bytes())),
    ])
}

fn trim_preview_value(p: &TrimPreview) -> Value {
    let ex = &p.plan.excluded;
    Value::object([
        ("step", Value::from("trim")),
        ("title", Value::from(n::TRIM_TITLE.now())),
        ("title_ko", Value::from(text::TRIM_TITLE)),
        ("notice", Value::from(n::TRIM_NOTICE.now())),
        ("notice_ko", Value::from(text::TRIM_NOTICE)),
        ("notice_emphasis", Value::from(r::TRIM_NOTICE_EMPHASIS.now())),
        ("notice_emphasis_ko", Value::from(text::TRIM_NOTICE_EMPHASIS)),
        ("target_count", Value::from(p.plan.targets.len() as i64)),
        ("working_set_total_bytes", Value::from(p.plan.working_set_total())),
        (
            "excluded",
            Value::object([
                ("protected", Value::from(ex.protected)),
                ("foreground", Value::from(ex.foreground)),
                ("playback", Value::from(ex.playback)),
                ("permission", Value::from(ex.permission)),
            ]),
        ),
        ("refused_count", Value::from(p.plan.refused.len() as i64)),
        ("foreground_unknown", Value::from(p.plan.foreground_unknown)),
        ("meeting_warning", Value::from(p.meeting_warning)),
        ("meeting_warning_text", Value::from(p.meeting_warning.then(|| n::MEETING_WARNING.now()))),
        ("meeting_warning_ko", Value::from(p.meeting_warning.then_some(text::MEETING_WARNING))),
        (
            "blocked",
            p.blocked.as_ref().map_or(Value::Null, |b| {
                Value::object([
                    ("code", Value::from(b.code())),
                    ("message", Value::from(b.msg().render_now())),
                    ("message_ko", Value::from(b.message_ko())),
                ])
            }),
        ),
        ("preview_token", Value::from(p.token.clone())),
        ("memory", memory_value(&p.memory)),
    ])
}

fn close_preview_value(p: &ClosePreview) -> Value {
    let items: Vec<Value> = p
        .lines
        .iter()
        .map(|l| {
            Value::object([
                ("exe_name", Value::from(l.exe_name.as_str())),
                ("label", Value::from(l.label.as_str())),
                ("commit_bytes", Value::from(l.commit_bytes)),
                ("will_close", Value::from(l.will_close)),
                ("reason", Value::from(l.reason)),
                ("reason_text", Value::from(l.reason.map(|x| crate::modes::reason_text(x).now()))),
                ("reason_ko", Value::from(l.reason.map(reason_ko))),
                ("protect_label", Value::from(l.protect_label)),
                ("skip", Value::from(l.protect_label.map(|x| text::protect_label_text(x).now()))),
                ("skip_ko", Value::from(l.protect_label.map(text::protect_label_ko))),
            ])
        })
        .collect();
    Value::object([
        ("step", Value::from("close")),
        ("title", Value::from(n::CLOSE_TITLE.now())),
        ("title_ko", Value::from(text::CLOSE_TITLE)),
        ("preset_id", Value::from(p.preset_id)),
        ("empty", Value::from(p.empty)),
        // `empty` 는 참/거짓이라 문구 칸은 `empty_text`
        ("empty_text", Value::from(p.empty.then(|| n::EMPTY_LIST.now()))),
        ("empty_ko", Value::from(p.empty.then_some(text::EMPTY_LIST))),
        ("items", Value::Array(items)),
        ("expected_freed_commit_bytes", Value::from(p.expected_freed_commit_bytes)),
        ("row_warning", Value::from(n::ROW_WARNING.now())),
        ("row_warning_ko", Value::from(text::ROW_WARNING)),
        ("browser_note", Value::from(r::BROWSER_NOTE.now())),
        ("browser_note_ko", Value::from(text::BROWSER_NOTE)),
        ("preview_token", Value::from(p.token.clone())),
        ("memory", memory_value(&p.memory)),
    ])
}

fn applied_value(a: &OptimizeApplied) -> Value {
    let mut o = match apply_value(&a.outcome) {
        Value::Object(o) => o,
        _ => Object::new(),
    };
    o.insert("step".into(), Value::from(a.step.as_str()));
    o.insert("recheck_due_at_ms".into(), Value::from(a.recheck_due_at_ms));
    o.insert("notice".into(), Value::from((a.step == Step::Trim).then(|| n::TRIM_NOTICE.now())));
    o.insert("notice_ko".into(), Value::from((a.step == Step::Trim).then_some(text::TRIM_NOTICE)));
    Value::Object(o)
}

fn item_value(i: &PresetItem) -> Value {
    Value::object([
        ("id", Value::from(i.id)),
        ("seq", Value::from(i.seq)),
        ("exe_name", Value::from(i.exe_name.as_str())),
        ("display_name", Value::from(i.display_name.clone())),
        ("exe_path", Value::from(i.exe_path.clone())),
        ("custom_args", Value::from(i.custom_args.clone())),
        ("restore_policy", Value::from(i.restore_policy.as_str())),
        ("close_timeout_ms", Value::from(i.close_timeout_ms)),
        ("enabled", Value::from(i.enabled)),
    ])
}

fn heavy_list_value(h: &HeavyList) -> Value {
    let candidates: Vec<Value> = h
        .candidates
        .iter()
        .map(|c| {
            let in_list = h.items.iter().any(|i| i.exe_name.eq_ignore_ascii_case(&c.exe_name));
            Value::object([
                ("exe_name", Value::from(c.exe_name.as_str())),
                ("process_count", Value::from(c.process_count)),
                ("commit_bytes", Value::from(c.commit_bytes)),
                ("protected", Value::from(c.protected)),
                ("protected_text", Value::from(c.protected.map(|x| text::protect_label_text(x).now()))),
                ("protected_ko", Value::from(c.protected.map(text::protect_label_ko))),
                ("in_list", Value::from(in_list)),
                ("checked", Value::from(false)),
            ])
        })
        .collect();
    Value::object([
        ("preset_id", Value::from(h.preset_id)),
        ("items", Value::Array(h.items.iter().map(item_value).collect())),
        ("candidates", Value::Array(candidates)),
        ("row_warning", Value::from(n::ROW_WARNING.now())),
        ("row_warning_ko", Value::from(text::ROW_WARNING)),
        ("browser_note", Value::from(r::BROWSER_NOTE.now())),
        ("browser_note_ko", Value::from(text::BROWSER_NOTE)),
        ("empty_text", Value::from(n::EMPTY_LIST.now())),
        ("empty_ko", Value::from(text::EMPTY_LIST)),
    ])
}

fn protected_list_value(p: &ProtectedList) -> Value {
    let builtin: Vec<Value> = table::WORK_LINK_NAMES
        .iter()
        .map(|(cat, names)| {
            Value::object([
                ("category", Value::from(cat.label_in(crate::i18n::current()))),
                ("category_ko", Value::from(cat.label())),
                ("meeting_or_recording", Value::from(cat.is_meeting_or_recording())),
                ("names", Value::Array(names.iter().map(|n| Value::from(*n)).collect())),
            ])
        })
        .collect();
    let system: Vec<Value> =
        table::SYSTEM_NAMES_F022.iter().chain(table::SECURITY_NAMES.iter()).map(|n| Value::from(*n)).collect();
    Value::object([
        ("notice", Value::from(r::PROTECTED_NOTICE.now())),
        ("notice_ko", Value::from(text::PROTECTED_NOTICE)),
        ("builtin", Value::Array(builtin)),
        ("behavior", Value::Array(table::BEHAVIOR_TEXTS.iter().map(|t| Value::from(t.now())).collect())),
        ("behavior_ko", Value::Array(table::BEHAVIOR_ROWS.iter().map(|r| Value::from(*r)).collect())),
        ("relation", Value::from(r::RELATION.now())),
        ("relation_ko", Value::from(r::RELATION.ko)),
        ("system", Value::Array(system)),
        ("user", Value::Array(p.user_names.iter().map(|n| Value::from(n.as_str())).collect())),
        ("user_list_error", Value::from(p.user_list_error)),
    ])
}

fn run_row(r: &OptimizeRun) -> Value {
    let mut o = match run_value(&r.view) {
        Value::Object(o) => o,
        _ => Object::new(),
    };
    o.insert("step".into(), Value::from(r.step.as_str()));
    o.insert("avail_phys_recheck_bytes".into(), Value::from(r.avail_phys_recheck_bytes));
    Value::Object(o)
}

impl OptimizePayload {
    pub fn to_value(&self) -> Value {
        match self {
            OptimizePayload::Preview(p) => match p.as_ref() {
                OptimizePreview::Trim(t) => trim_preview_value(t),
                OptimizePreview::Close(c) => close_preview_value(c),
            },
            OptimizePayload::Applied(a) => applied_value(a),
            OptimizePayload::HeavyList(h) => heavy_list_value(h),
            OptimizePayload::HeavySaved { preset_id } => Value::object([("preset_id", Value::from(*preset_id))]),
            OptimizePayload::BaselineInfo(b) => {
                Value::object([("baseline", b.as_ref().map_or(Value::Null, baseline_value))])
            }
            OptimizePayload::BaselineSaved(b) => Value::object([("baseline", baseline_value(b))]),
            OptimizePayload::BaselinePreview(p) => baseline_preview_value(p),
            OptimizePayload::BaselineApplied(a) => baseline_applied_value(a),
            OptimizePayload::ProtectedList(p) => protected_list_value(p),
            OptimizePayload::Runs { runs, total_phys_bytes } => Value::object([
                ("runs", Value::Array(runs.iter().map(run_row).collect())),
                ("total_phys_bytes", Value::from(*total_phys_bytes)),
            ]),
        }
    }
}
