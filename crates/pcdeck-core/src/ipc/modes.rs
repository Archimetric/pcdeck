//! IF-09 모드 명령 (03 §5.10 "모드" 행: `modes.list/save/delete`, `modes.preview`, `modes.apply`,
//! `modes.revert`, `modes.runs` → IF-06) — 요청 해석과 응답 직렬화.
//!
//! 봉투는 [`super::request::decode_envelope`] 와 같다. 화면 쪽 다리는 [`decode_any`] 하나로 R1 명령과 모드 명령을
//! 함께 받는다(R1 의 [`super::Command`] 열거형은 앱 크레이트가 빠짐없이 match 하므로 거기에 변형을 더하지 않고
//! 묶음을 나눴다).
//!
//! 03 §5.10 표에 없는데 화면이 꼭 필요해 더한 명령(문서 행 추가 대기): `modes.candidates`(편집 후보 F-02.1·18),
//! `modes.recovery`·`modes.keep`(시작 시 복구 F-02.13 의 안내·[그대로 두기] — [되돌리기] 는 `modes.revert`),
//! `modes.mark_done`(revert_failed 의 [완료로 표시], 03 §4.4), `modes.relaunch`(복원 정책 ask 의 [다시 실행]),
//! `modes.countdown_cancel`(F-02.14 카운트다운 [취소] 기록), `modes.power_plans`(R2-T3c — 편집 화면의 전원 계획 선택칸,
//! F-02.8 "PC 에 계획이 2개 이상일 때만": 이름·식별자·현재 여부 읽기, 관리자 불필요).
//!
//! 트리거 항목 키는 `type`·`param` 둘뿐이다(R7 S3 도 넓히지 않음). 예약은 `{"type":"schedule","param":"days=1,3,5;at=10:00;before=10"}`
//! — `param` 검사는 저장 검사(`modes::validate`), 정규화(요일 오름차순·`before` 명시)는 저장(`modes::store::triggers_to_json`)이
//! 한다. `modes.list` 는 저장된 정규형을 그대로 돌려준다(왕복 = 같은 문자열).

use super::request::{RequestError, envelope};
use super::Request;
use crate::error::CoreError;
use crate::json::{Object, Value};
use crate::modes::plan::{Plan, PowerNote};
use crate::modes::store::{ItemInput, PresetInput};
use crate::modes::summary::{ResultSummary, SummaryItem};
use crate::modes::types::*;
use crate::modes::validate::is_exe_name;
use crate::modes::{ApplyOutcome, Candidate, PowerPlans, Preview, RecoveryItem, RevertOutcome, RunView};

pub const CANDIDATES_DEFAULT: u8 = 20;
pub const CANDIDATES_MAX: u8 = 50;
pub const RUNS_DEFAULT: u32 = 20;
pub const RUNS_MAX: u32 = 200;

/// 화면이 고를 수 있는 적용 경로 — 원격(`remote`)·일정(`schedule`)은 화면 명령으로 만들 수 없다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenTrigger {
    /// 패널의 모드 버튼(미리보기 토큰 필요)
    Manual,
    /// 알림의 모드 버튼(미리보기 토큰 필요)
    AlertClick,
    /// `auto_apply` 카운트다운이 끝남(토큰 없음 — 카운트다운이 확인)
    Auto,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModeCommand {
    /// `modes.list`
    List,
    /// `modes.candidates` — 인자 `limit`(1~50, 기본 20)
    Candidates { limit: u8 },
    /// `modes.save` — 인자 `preset`
    Save(PresetInput),
    /// `modes.delete` — 인자 `id`
    Delete { id: i64 },
    /// `modes.preview` — 인자 `preset_id`
    Preview { preset_id: i64 },
    /// `modes.apply` — 인자 `preset_id`, `preview_token`(수동·알림), `trigger`(`manual` 기본/`alert_click`/`auto`)
    Apply { preset_id: i64, preview_token: Option<String>, trigger: ScreenTrigger },
    /// `modes.revert` — 인자 `run_id` (복구 안내의 [되돌리기]·[이어서 되돌리기] 도 이것)
    Revert { run_id: i64 },
    /// `modes.runs` — 인자 `limit`(1~200, 기본 20)
    Runs { limit: u32 },
    /// `modes.recovery` — 복구 안내 목록
    Recovery,
    /// `modes.keep` — 복구 안내의 [그대로 두기]
    Keep { run_id: i64 },
    /// `modes.mark_done` — revert_failed 의 [완료로 표시]
    MarkDone { run_id: i64 },
    /// `modes.relaunch` — 복원 정책 ask 항목 [다시 실행], 인자 `action_id`
    Relaunch { action_id: i64 },
    /// `modes.countdown_cancel` — 인자 `preset_id`, `trigger_source`(`auto`)
    CountdownCancel { preset_id: i64 },
    /// `modes.power_plans` — 이 PC 의 전원 계획 목록(읽기만, 인자 없음)
    PowerPlans,
}

impl ModeCommand {
    pub const NAMES: [&'static str; 14] = [
        "modes.list",
        "modes.candidates",
        "modes.save",
        "modes.delete",
        "modes.preview",
        "modes.apply",
        "modes.revert",
        "modes.runs",
        "modes.recovery",
        "modes.keep",
        "modes.mark_done",
        "modes.relaunch",
        "modes.countdown_cancel",
        "modes.power_plans",
    ];

    pub fn name(&self) -> &'static str {
        match self {
            ModeCommand::List => "modes.list",
            ModeCommand::Candidates { .. } => "modes.candidates",
            ModeCommand::Save(_) => "modes.save",
            ModeCommand::Delete { .. } => "modes.delete",
            ModeCommand::Preview { .. } => "modes.preview",
            ModeCommand::Apply { .. } => "modes.apply",
            ModeCommand::Revert { .. } => "modes.revert",
            ModeCommand::Runs { .. } => "modes.runs",
            ModeCommand::Recovery => "modes.recovery",
            ModeCommand::Keep { .. } => "modes.keep",
            ModeCommand::MarkDone { .. } => "modes.mark_done",
            ModeCommand::Relaunch { .. } => "modes.relaunch",
            ModeCommand::CountdownCancel { .. } => "modes.countdown_cancel",
            ModeCommand::PowerPlans => "modes.power_plans",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModeRequest {
    pub id: i64,
    pub command: ModeCommand,
}

/// R1 명령 또는 모드 명령.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnyRequest {
    Core(Request),
    Mode(ModeRequest),
}

/// 화면 다리의 단일 입구 — `modes.` 로 시작하면 모드 명령, 아니면 R1 명령으로 해석한다.
pub fn decode_any(text: &str) -> Result<AnyRequest, RequestError> {
    let (id, cmd, args) = envelope(text)?;
    // 대시보드 전용 문지기(R12 M-6): 대시보드 다리는 `tools.*`·위험 토큰 실행을 이 앞에서 먼저 가르므로 여기까지 오지 않는다
    super::tools::refuse_off_dashboard(id, &cmd, &args)?;
    if cmd.starts_with("modes.") {
        let command = parse(&cmd, &args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(AnyRequest::Mode(ModeRequest { id, command }))
    } else {
        Request::decode(text).map(AnyRequest::Core)
    }
}

impl ModeRequest {
    /// 모드 명령만 해석(다른 명령이면 `UNSUPPORTED_TYPE`).
    pub fn decode(text: &str) -> Result<ModeRequest, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        super::tools::refuse_off_dashboard(id, &cmd, &args)?; // 대시보드 전용 문지기(R12 M-6)
        let command = parse(&cmd, &args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(ModeRequest { id, command })
    }
}

// ---------------- 해석 ----------------

pub(super) fn only_keys(args: &Object, allowed: &[&str]) -> Result<(), CoreError> {
    if args.keys().any(|k| !allowed.contains(&k.as_str())) {
        return Err(CoreError::invalid_text("request.args_unknown_key"));
    }
    Ok(())
}

fn req_id(args: &Object, key: &str) -> Result<i64, CoreError> {
    match args.get(key).and_then(Value::as_i64) {
        Some(n) if n >= 1 => Ok(n),
        _ => Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.int_min1").with("key", key.to_string()))),
    }
}

pub(super) fn opt_str(o: &Object, key: &str) -> Result<Option<String>, CoreError> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.string").with("key", key.to_string()))),
    }
}

pub(super) fn opt_bool(o: &Object, key: &str, default: bool) -> Result<bool, CoreError> {
    match o.get(key) {
        None => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.bool").with("key", key.to_string()))),
    }
}

pub(super) fn opt_u32(o: &Object, key: &str, default: u32) -> Result<u32, CoreError> {
    match o.get(key) {
        None => Ok(default),
        Some(v) => v
            .as_i64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| CoreError::invalid_msg(crate::i18n::Msg::new("request.int_min0").with("key", key.to_string()))),
    }
}

fn parse(cmd: &str, args: &Object) -> Result<ModeCommand, CoreError> {
    match cmd {
        "modes.list" | "modes.recovery" | "modes.power_plans" => {
            only_keys(args, &[])?;
            Ok(match cmd {
                "modes.list" => ModeCommand::List,
                "modes.recovery" => ModeCommand::Recovery,
                _ => ModeCommand::PowerPlans,
            })
        }
        "modes.candidates" => {
            only_keys(args, &["limit"])?;
            let n = opt_u32(args, "limit", u32::from(CANDIDATES_DEFAULT))?;
            if !(1..=u32::from(CANDIDATES_MAX)).contains(&n) {
                return Err(CoreError::invalid_text("request.limit_50"));
            }
            Ok(ModeCommand::Candidates { limit: n as u8 })
        }
        "modes.save" => {
            only_keys(args, &["preset"])?;
            let Some(Value::Object(p)) = args.get("preset") else {
                return Err(CoreError::invalid_text("request.preset_object"));
            };
            Ok(ModeCommand::Save(parse_preset(p)?))
        }
        "modes.delete" => {
            only_keys(args, &["id"])?;
            Ok(ModeCommand::Delete { id: req_id(args, "id")? })
        }
        "modes.preview" => {
            only_keys(args, &["preset_id"])?;
            Ok(ModeCommand::Preview { preset_id: req_id(args, "preset_id")? })
        }
        "modes.apply" => {
            only_keys(args, &["preset_id", "preview_token", "trigger"])?;
            let trigger = match opt_str(args, "trigger")?.as_deref() {
                None | Some("manual") => ScreenTrigger::Manual,
                Some("alert_click") => ScreenTrigger::AlertClick,
                Some("auto") => ScreenTrigger::Auto,
                Some(_) => return Err(CoreError::invalid_text("request.trigger_values")),
            };
            Ok(ModeCommand::Apply {
                preset_id: req_id(args, "preset_id")?,
                preview_token: opt_str(args, "preview_token")?,
                trigger,
            })
        }
        "modes.revert" | "modes.keep" | "modes.mark_done" => {
            only_keys(args, &["run_id"])?;
            let run_id = req_id(args, "run_id")?;
            Ok(match cmd {
                "modes.revert" => ModeCommand::Revert { run_id },
                "modes.keep" => ModeCommand::Keep { run_id },
                _ => ModeCommand::MarkDone { run_id },
            })
        }
        "modes.runs" => {
            only_keys(args, &["limit"])?;
            let n = opt_u32(args, "limit", RUNS_DEFAULT)?;
            if !(1..=RUNS_MAX).contains(&n) {
                return Err(CoreError::invalid_text("request.limit_200"));
            }
            Ok(ModeCommand::Runs { limit: n })
        }
        "modes.relaunch" => {
            only_keys(args, &["action_id"])?;
            Ok(ModeCommand::Relaunch { action_id: req_id(args, "action_id")? })
        }
        "modes.countdown_cancel" => {
            only_keys(args, &["preset_id"])?;
            Ok(ModeCommand::CountdownCancel { preset_id: req_id(args, "preset_id")? })
        }
        _ => Err(CoreError::text(crate::error::ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    }
}

fn parse_preset(p: &Object) -> Result<PresetInput, CoreError> {
    only_keys(
        p,
        &["id", "name", "kind", "enabled", "triggers", "auto_apply", "countdown_sec", "power_plan_guid", "keep_awake", "pause_cloud", "items"],
    )?;
    let id = match p.get("id") {
        None | Some(Value::Null) => None,
        Some(_) => Some(req_id(p, "id")?),
    };
    let name = opt_str(p, "name")?.ok_or_else(|| CoreError::invalid_text("request.name_required"))?;
    let kind = match opt_str(p, "kind")? {
        None => PresetKind::Custom,
        Some(k) => PresetKind::parse(&k).ok_or_else(|| CoreError::invalid_text("request.kind_invalid"))?,
    };
    let triggers = match p.get("triggers") {
        None => Vec::new(),
        Some(Value::Array(items)) => items.iter().map(parse_trigger).collect::<Result<_, _>>()?,
        Some(_) => return Err(CoreError::invalid_text("request.triggers_array")),
    };
    let items = match p.get("items") {
        None => Vec::new(),
        Some(Value::Array(items)) => items.iter().map(parse_item).collect::<Result<_, _>>()?,
        Some(_) => return Err(CoreError::invalid_text("request.items_array")),
    };
    Ok(PresetInput {
        id,
        name,
        kind,
        enabled: opt_bool(p, "enabled", true)?,
        triggers,
        auto_apply: opt_bool(p, "auto_apply", false)?,
        countdown_sec: opt_u32(p, "countdown_sec", 10)?,
        power_plan_guid: opt_str(p, "power_plan_guid")?.map(|g| g.to_ascii_lowercase()),
        keep_awake: opt_bool(p, "keep_awake", false)?,
        pause_cloud: opt_bool(p, "pause_cloud", false)?,
        items,
    })
}

fn parse_trigger(v: &Value) -> Result<Trigger, CoreError> {
    let Value::Object(o) = v else { return Err(CoreError::invalid_text("request.trigger_object")) };
    only_keys(o, &["type", "param"])?;
    let kind = opt_str(o, "type")?
        .and_then(|t| TriggerKind::parse(&t))
        .ok_or_else(|| CoreError::invalid_text("request.trigger_type_values"))?;
    Ok(Trigger { kind, param: opt_str(o, "param")? })
}

pub(super) fn parse_item(v: &Value) -> Result<ItemInput, CoreError> {
    let Value::Object(o) = v else { return Err(CoreError::invalid_text("request.item_object")) };
    only_keys(
        o,
        &["item_type", "exe_name", "display_name", "exe_path", "custom_args", "restore_policy", "close_timeout_ms", "enabled"],
    )?;
    let item_type = opt_str(o, "item_type")?
        .and_then(|t| ItemType::parse(&t))
        .ok_or_else(|| CoreError::invalid_text("request.item_type_values"))?;
    let exe_name = opt_str(o, "exe_name")?.ok_or_else(|| CoreError::invalid_text("request.exe_name_required"))?;
    if !is_exe_name(&exe_name) {
        return Err(CoreError::invalid_text("request.exe_name_shape"));
    }
    let restore_policy = match opt_str(o, "restore_policy")? {
        None => RestorePolicy::Relaunch,
        Some(r) => RestorePolicy::parse(&r).ok_or_else(|| CoreError::invalid_text("request.restore_policy_invalid"))?,
    };
    Ok(ItemInput {
        item_type,
        exe_name,
        display_name: opt_str(o, "display_name")?,
        exe_path: opt_str(o, "exe_path")?,
        custom_args: opt_str(o, "custom_args")?,
        restore_policy,
        close_timeout_ms: opt_u32(o, "close_timeout_ms", 8000)?,
        enabled: opt_bool(o, "enabled", true)?,
    })
}

// ---------------- 응답 ----------------

/// 모드 명령의 성공 결과 (응답 `ok` 의 내용).
#[derive(Clone, Debug, PartialEq)]
pub enum ModePayload {
    Presets(Vec<Preset>),
    Candidates(Vec<Candidate>),
    Saved { id: i64 },
    Deleted { id: i64, existed: bool },
    Preview(Box<Preview>),
    Applied(ApplyOutcome),
    Reverted(RevertOutcome),
    Runs { runs: Vec<RunView>, recovery: Vec<RecoveryItem>, busy_run: Option<i64> },
    Recovery(Vec<RecoveryItem>),
    Kept(ApplyOutcome),
    Relaunched { launched: bool },
    CountdownCancelled,
    PowerPlans(PowerPlans),
}

fn opt_i64(v: Option<i64>) -> Value {
    Value::from(v)
}

pub(super) fn preset_value(p: &Preset) -> Value {
    let triggers: Vec<Value> = p
        .triggers
        .iter()
        .map(|t| Value::object([("type", Value::from(t.kind.as_str())), ("param", Value::from(t.param.clone()))]))
        .collect();
    let items: Vec<Value> = p
        .items
        .iter()
        .map(|i| {
            Value::object([
                ("id", Value::from(i.id)),
                ("seq", Value::from(i.seq)),
                ("item_type", Value::from(i.item_type.as_str())),
                ("exe_name", Value::from(i.exe_name.as_str())),
                ("display_name", Value::from(i.display_name.clone())),
                ("exe_path", Value::from(i.exe_path.clone())),
                ("custom_args", Value::from(i.custom_args.clone())),
                ("restore_policy", Value::from(i.restore_policy.as_str())),
                ("close_timeout_ms", Value::from(i.close_timeout_ms)),
                ("enabled", Value::from(i.enabled)),
            ])
        })
        .collect();
    Value::object([
        ("id", Value::from(p.id)),
        ("name", Value::from(p.name.as_str())),
        ("kind", Value::from(p.kind.as_str())),
        ("enabled", Value::from(p.enabled)),
        ("triggers", Value::Array(triggers)),
        ("auto_apply", Value::from(p.auto_apply)),
        ("countdown_sec", Value::from(p.countdown_sec)),
        ("power_plan_guid", Value::from(p.power_plan_guid.clone())),
        ("keep_awake", Value::from(p.keep_awake)),
        ("pause_cloud", Value::from(p.pause_cloud)),
        ("created_at_ms", Value::from(p.created_at_ms)),
        ("updated_at_ms", Value::from(p.updated_at_ms)),
        ("items", Value::Array(items)),
    ])
}

fn item_value(i: &SummaryItem) -> Value {
    Value::object([
        ("action_id", Value::from(i.action_id)),
        ("seq", Value::from(i.seq)),
        ("action_type", Value::from(i.action_type.as_str())),
        ("target", Value::from(i.target.as_str())),
        ("status", Value::from(i.status.as_str())),
        ("reason", Value::from(i.reason.clone())),
        // 이유 문구 — `reason` 은 코드라 언어 중립 문구 칸 이름은 `reason_text`(SPEC-R13 D-2)
        ("reason_text", Value::from(i.reason.as_deref().map(|r| crate::modes::reason_text(r).now()))),
        ("reason_ko", Value::from(i.reason_ko)),
    ])
}

fn summary_value(s: &ResultSummary) -> Value {
    Value::object([
        ("success", Value::from(s.success)),
        ("refused", Value::from(s.refused)),
        ("failed", Value::from(s.failed)),
        ("skipped", Value::from(s.skipped)),
        ("asked", Value::from(s.asked)),
        ("text", Value::from(s.text(crate::i18n::current()))),
        ("text_ko", Value::from(s.text_ko())),
        ("items", Value::Array(s.items.iter().map(item_value).collect())),
        ("needs_attention", Value::Array(s.needs_attention.iter().map(|t| Value::from(t.as_str())).collect())),
        // 복원 안내는 한 가지뿐(`plan::NOTE_RESTORE`) — 언어 중립 칸은 지금 언어, `_ko` 는 한국어
        ("restore_note", Value::from(s.restore_note.map(|_| crate::i18n::table::native_modes::NOTE_RESTORE.now()))),
        ("restore_note_ko", Value::from(s.restore_note)),
        ("ask_user", Value::Array(s.ask_user.iter().map(|i| Value::from(*i)).collect())),
    ])
}

fn power_value(p: &PowerNote) -> Value {
    let (state, from, to) = match p {
        PowerNote::NotRequested => ("not_requested", None, None),
        PowerNote::SinglePlanOnly => ("single_plan_only", None, None),
        PowerNote::UnknownScheme => ("unknown_scheme", None, None),
        PowerNote::AlreadyActive => ("already_active", None, None),
        PowerNote::Change { from, to } => ("change", Some(from.as_str()), Some(to.as_str())),
        PowerNote::ReadFailed => ("read_failed", None, None),
    };
    Value::object([("state", Value::from(state)), ("from", Value::from(from)), ("to", Value::from(to))])
}

/// `modes.power_plans` 응답 — `selectable` 이 거짓이면 화면은 선택칸 대신 `message_ko` 를 보인다(F-02.8).
fn power_plans_value(p: &PowerPlans) -> Value {
    let plans: Vec<Value> = p
        .plans
        .iter()
        .map(|x| {
            Value::object([
                ("guid", Value::from(x.guid.as_str())),
                ("name", Value::from(x.name.clone())),
                ("active", Value::from(x.active)),
            ])
        })
        .collect();
    Value::object([
        ("plans", Value::Array(plans)),
        ("selectable", Value::from(p.selectable())),
        ("message", Value::from(p.message_text().map(|t| t.now()))),
        ("message_ko", Value::from(p.message_ko())),
    ])
}

fn plan_value(plan: &Plan) -> Value {
    let actions: Vec<Value> = plan
        .actions
        .iter()
        .map(|a| {
            Value::object([
                ("seq", Value::from(a.seq)),
                ("action_type", Value::from(a.action_type.as_str())),
                ("target", Value::from(a.target.as_str())),
                ("label", Value::from(a.label.as_str())),
                ("status", Value::from(a.status.as_str())),
                ("reason", Value::from(a.reason)),
                ("reason_text", Value::from(a.reason.map(|r| crate::modes::reason_text(r).now()))),
                ("reason_ko", Value::from(a.reason.map(reason_ko))),
                ("protect_label", Value::from(a.protect_label)),
                ("commit_bytes", opt_i64(a.commit_bytes)),
            ])
        })
        .collect();
    Value::object([
        ("preset_id", Value::from(plan.preset_id)),
        ("preset_name", Value::from(plan.preset_name.as_str())),
        ("close_count", Value::from(plan.close_count() as i64)),
        ("throttle_count", Value::from(plan.throttle_count() as i64)),
        ("keep_awake", Value::from(plan.keep_awake())),
        ("cloud", Value::Array(plan.cloud_targets().into_iter().map(Value::from).collect())),
        ("power", power_value(&plan.power)),
        ("expected_freed_commit_bytes", Value::from(plan.expected_freed_commit())),
        ("protected_count", Value::from(plan.protected_count() as i64)),
        ("actions", Value::Array(actions)),
    ])
}

pub(super) fn apply_value(o: &ApplyOutcome) -> Value {
    Value::object([
        ("run_id", Value::from(o.run_id)),
        ("state", Value::from(o.state.as_str())),
        ("existing", Value::from(o.existing)),
        ("summary", summary_value(&o.summary)),
        ("commit_before_bytes", opt_i64(o.commit_before)),
        ("commit_after_bytes", opt_i64(o.commit_after)),
        ("avail_phys_before_bytes", opt_i64(o.avail_before)),
        ("avail_phys_after_bytes", opt_i64(o.avail_after)),
    ])
}

fn revert_value(o: &RevertOutcome) -> Value {
    Value::object([
        ("run_id", Value::from(o.run_id)),
        ("state", Value::from(o.state.as_str())),
        ("already", Value::from(o.already)),
        ("in_progress", Value::from(o.in_progress)),
        ("summary", summary_value(&o.summary)),
        ("leftover", Value::Array(o.leftover.iter().map(item_value).collect())),
    ])
}

pub(super) fn run_value(v: &RunView) -> Value {
    let r = &v.run;
    Value::object([
        ("run_id", Value::from(r.id)),
        ("preset_id", opt_i64(r.preset_id)),
        ("preset_name", Value::from(r.preset_name.as_str())),
        ("trigger_source", Value::from(r.trigger_source.as_str())),
        ("auto_applied", Value::from(r.auto_applied)),
        ("state", Value::from(r.state.as_str())),
        ("started_at_ms", Value::from(r.started_at_ms)),
        ("applied_at_ms", opt_i64(r.applied_at_ms)),
        ("reverted_at_ms", opt_i64(r.reverted_at_ms)),
        ("recovered_at_ms", opt_i64(r.recovered_at_ms)),
        ("commit_before_bytes", opt_i64(r.commit_before_bytes)),
        ("commit_after_bytes", opt_i64(r.commit_after_bytes)),
        ("avail_phys_before_bytes", opt_i64(r.avail_phys_before_bytes)),
        ("avail_phys_after_bytes", opt_i64(r.avail_phys_after_bytes)),
        ("refused_count", Value::from(r.refused_count)),
        ("failed_count", Value::from(r.failed_count)),
        ("apply", summary_value(&v.apply)),
        ("revert", v.revert.as_ref().map_or(Value::Null, summary_value)),
    ])
}

fn recovery_value(r: &RecoveryItem) -> Value {
    Value::object([
        ("run_id", Value::from(r.run_id)),
        ("preset_id", opt_i64(r.preset_id)),
        ("preset_name", Value::from(r.preset_name.as_str())),
        ("found_state", Value::from(r.found_state.as_str())),
        ("started_at_ms", Value::from(r.started_at_ms)),
        ("done_count", Value::from(r.done_count)),
        ("interrupted_count", Value::from(r.interrupted_count)),
        ("uncertain_count", Value::from(r.uncertain_count)),
        ("can_keep", Value::from(r.can_keep)),
        ("message", Value::from(crate::i18n::table::resp_modes::RECOVERY_PENDING.now())),
        ("message_ko", Value::from(crate::i18n::table::resp_modes::RECOVERY_PENDING.ko)),
    ])
}

impl ModePayload {
    pub fn to_value(&self) -> Value {
        match self {
            ModePayload::Presets(list) => {
                Value::object([("presets", Value::Array(list.iter().map(preset_value).collect()))])
            }
            ModePayload::Candidates(list) => Value::object([(
                "candidates",
                Value::Array(
                    list.iter()
                        .map(|c| {
                            Value::object([
                                ("exe_name", Value::from(c.exe_name.as_str())),
                                ("process_count", Value::from(c.process_count)),
                                ("commit_bytes", Value::from(c.commit_bytes)),
                                ("protected", Value::from(c.protected)),
                                ("checked", Value::from(false)),
                                ("warning", Value::from(crate::i18n::table::native_modes::WARN_UNSAVED.now())),
                                ("warning_ko", Value::from(crate::modes::plan::WARN_UNSAVED)),
                            ])
                        })
                        .collect(),
                ),
            )]),
            ModePayload::Saved { id } => Value::object([("id", Value::from(*id))]),
            ModePayload::Deleted { id, existed } => {
                Value::object([("id", Value::from(*id)), ("existed", Value::from(*existed))])
            }
            ModePayload::Preview(p) => Value::object([
                ("plan", plan_value(&p.plan)),
                ("preview_token", Value::from(p.token.as_str())),
                ("commit_now_bytes", opt_i64(p.commit_now)),
                ("avail_phys_now_bytes", opt_i64(p.avail_now)),
                ("warnings", Value::Array(p.warnings.iter().map(|w| Value::from(*w)).collect())),
            ]),
            ModePayload::Applied(o) | ModePayload::Kept(o) => apply_value(o),
            ModePayload::Reverted(o) => revert_value(o),
            ModePayload::Runs { runs, recovery, busy_run } => Value::object([
                ("runs", Value::Array(runs.iter().map(run_value).collect())),
                ("recovery", Value::Array(recovery.iter().map(recovery_value).collect())),
                ("busy_run", opt_i64(*busy_run)),
            ]),
            ModePayload::Recovery(list) => {
                Value::object([("recovery", Value::Array(list.iter().map(recovery_value).collect()))])
            }
            ModePayload::Relaunched { launched } => Value::object([("launched", Value::from(*launched))]),
            ModePayload::CountdownCancelled => Value::object([("recorded", Value::from(true))]),
            ModePayload::PowerPlans(p) => power_plans_value(p),
        }
    }
}

