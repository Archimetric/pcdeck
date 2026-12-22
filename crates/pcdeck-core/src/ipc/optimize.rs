//! IF-09 일괄 최적화 명령 (03 §5.10 "일괄 최적화" 행, R2c-T2) — 요청 해석과 응답 직렬화. 처리는
//! [`crate::modes::optimize::handler`].
//!
//! | 명령 | 인자 | 응답 `ok` |
//! |---|---|---|
//! | `optimize.preview` | `step`(`trim`/`close`) | ① 대상 수·작업 집합 합·제외 이유별 개수·경고·토큰 / ② 고른 목록·각 커밋·예상 확보·건너뜀 이유·토큰 + 공통 메모리 |
//! | `optimize.apply` | `step`, `preview_token`, `confirm_meeting`(①, 기본 false) | `{step, run_id, state, summary, 전후 값, recheck_due_at_ms}` |
//! | `optimize.heavy_list` | 없음 | 저장된 ② 목록 + 실행 중 후보(커밋 순, 미리 체크 없음) |
//! | `optimize.heavy_save` | `items`(닫기 항목 배열) | `{preset_id}` |
//! | `optimize.protected_list` | 없음 | 내장 표(이름·행동·시스템) + 사용자 추가 + 안내 문구 |
//! | `optimize.runs` | `limit`(1~200, 기본 20) | `{runs, total_phys_bytes}` — ①·② 실행 기록(① 의 5분 뒤 값 포함) + **응답 시점** 전체 물리 메모리 — 03 표에 없는 조회(문서 행 추가 대기) |
//! | `optimize.baseline_info` | 없음 | `{baseline}` — 저장한 기준의 시각·커밋·사용 중 메모리·프로그램 수(없으면 null) (R-048) |
//! | `optimize.baseline_save` | `replace`(기본 false) | 저장한 기준. 이미 있는데 `replace` 가 없으면 거부 |
//! | `optimize.baseline_preview` | 없음 | 기준에 없는 닫을 수 있는 프로그램(커밋 순)·보이지 않는 수·건드리지 않는 수·토큰 + 메모리 |
//! | `optimize.baseline_apply` | `preview_token`, `names`(1개 이상) | `{close, trim, baseline, 전후 값}` |
//!
//! **이 명령은 화면에서만 들어온다**(F-18.9). 요청자는 언제나 화면의 사용자이고 `trigger` 인자가 없다 — 자동·알림·원격
//! 경로로 실행을 만들 수 없다. 원격 메시지 처리기(R5)에는 대응 경로가 없다.
//!
//! 봉투는 [`super::request::decode_envelope`] 와 같다. `decode_any`(R1+`modes.*`)는 바꾸지 않았다 — 앱 크레이트가
//! 그 열거형을 빠짐없이 match 하므로, 화면 다리(R2c-T3)가 `optimize.` 로 시작하는 명령을 [`OptimizeRequest::decode`] 로 먼저
//! 가른다. 응답은 `Response::ok(id, Payload::Optimize(p))`.

mod payload;

pub use payload::OptimizePayload;

use super::modes::{only_keys, opt_bool, opt_str, opt_u32, parse_item};
use super::request::{RequestError, envelope};
use crate::error::{CoreError, ErrorCode};
use crate::json::{Object, Value};
use crate::modes::optimize::Step;
use crate::modes::optimize::baseline::BASELINE_LINES_MAX;
use crate::modes::store::ItemInput;
use crate::modes::validate::is_exe_name;

pub const RUNS_DEFAULT: u32 = 20;
pub const RUNS_MAX: u32 = 200;
/// `optimize.heavy_save` 항목 상한(작업 모드 저장 검사 `validate::ITEMS_MAX` 와 같다).
pub const HEAVY_ITEMS_MAX: usize = crate::modes::validate::ITEMS_MAX;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OptimizeCommand {
    Preview { step: Step },
    Apply { step: Step, preview_token: Option<String>, confirm_meeting: bool },
    HeavyList,
    HeavySave { items: Vec<ItemInput> },
    ProtectedList,
    Runs { limit: u32 },
    BaselineInfo,
    BaselineSave { replace: bool },
    BaselinePreview,
    BaselineApply { preview_token: Option<String>, names: Vec<String> },
}

impl OptimizeCommand {
    pub const NAMES: [&'static str; 10] = [
        "optimize.preview",
        "optimize.apply",
        "optimize.heavy_list",
        "optimize.heavy_save",
        "optimize.protected_list",
        "optimize.runs",
        "optimize.baseline_info",
        "optimize.baseline_save",
        "optimize.baseline_preview",
        "optimize.baseline_apply",
    ];

    pub fn name(&self) -> &'static str {
        match self {
            OptimizeCommand::Preview { .. } => "optimize.preview",
            OptimizeCommand::Apply { .. } => "optimize.apply",
            OptimizeCommand::HeavyList => "optimize.heavy_list",
            OptimizeCommand::HeavySave { .. } => "optimize.heavy_save",
            OptimizeCommand::ProtectedList => "optimize.protected_list",
            OptimizeCommand::Runs { .. } => "optimize.runs",
            OptimizeCommand::BaselineInfo => "optimize.baseline_info",
            OptimizeCommand::BaselineSave { .. } => "optimize.baseline_save",
            OptimizeCommand::BaselinePreview => "optimize.baseline_preview",
            OptimizeCommand::BaselineApply { .. } => "optimize.baseline_apply",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptimizeRequest {
    pub id: i64,
    pub command: OptimizeCommand,
}

impl OptimizeRequest {
    /// `optimize.*` 명령 해석(다른 명령이면 `UNSUPPORTED_TYPE`).
    pub fn decode(text: &str) -> Result<OptimizeRequest, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        super::tools::refuse_off_dashboard(id, &cmd, &args)?; // 대시보드 전용 문지기(R12 M-6) — 대시보드는 `tools.*` 를 이 앞에서 가른다
        let command = parse(&cmd, &args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(OptimizeRequest { id, command })
    }
}

fn step_arg(args: &Object) -> Result<Step, CoreError> {
    opt_str(args, "step")?
        .and_then(|s| Step::parse(&s))
        .ok_or_else(|| CoreError::invalid_text("request.step_values"))
}

fn parse(cmd: &str, args: &Object) -> Result<OptimizeCommand, CoreError> {
    match cmd {
        "optimize.preview" => {
            only_keys(args, &["step"])?;
            Ok(OptimizeCommand::Preview { step: step_arg(args)? })
        }
        "optimize.apply" => {
            only_keys(args, &["step", "preview_token", "confirm_meeting"])?;
            let step = step_arg(args)?;
            let confirm_meeting = opt_bool(args, "confirm_meeting", false)?;
            if step == Step::Close && confirm_meeting {
                return Err(CoreError::invalid_text("request.confirm_meeting_trim_only"));
            }
            Ok(OptimizeCommand::Apply { step, preview_token: opt_str(args, "preview_token")?, confirm_meeting })
        }
        "optimize.heavy_list" | "optimize.protected_list" => {
            only_keys(args, &[])?;
            Ok(if cmd == "optimize.heavy_list" { OptimizeCommand::HeavyList } else { OptimizeCommand::ProtectedList })
        }
        "optimize.heavy_save" => {
            only_keys(args, &["items"])?;
            let Some(Value::Array(list)) = args.get("items") else {
                return Err(CoreError::invalid_text("request.items_array"));
            };
            if list.len() > HEAVY_ITEMS_MAX {
                return Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.items_max").with("heavy_items_max", HEAVY_ITEMS_MAX.to_string())));
            }
            Ok(OptimizeCommand::HeavySave { items: list.iter().map(parse_heavy_item).collect::<Result<_, _>>()? })
        }
        "optimize.runs" => {
            only_keys(args, &["limit"])?;
            let n = opt_u32(args, "limit", RUNS_DEFAULT)?;
            if !(1..=RUNS_MAX).contains(&n) {
                return Err(CoreError::invalid_text("request.limit_200"));
            }
            Ok(OptimizeCommand::Runs { limit: n })
        }
        "optimize.baseline_info" | "optimize.baseline_preview" => {
            only_keys(args, &[])?;
            Ok(if cmd == "optimize.baseline_info" { OptimizeCommand::BaselineInfo } else { OptimizeCommand::BaselinePreview })
        }
        "optimize.baseline_save" => {
            only_keys(args, &["replace"])?;
            Ok(OptimizeCommand::BaselineSave { replace: opt_bool(args, "replace", false)? })
        }
        "optimize.baseline_apply" => {
            only_keys(args, &["preview_token", "names"])?;
            Ok(OptimizeCommand::BaselineApply { preview_token: opt_str(args, "preview_token")?, names: baseline_names(args)? })
        }
        _ => Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    }
}

/// 닫을 이름 — 실행 파일 이름 모양 1개 이상, 카드 한 장의 줄 수까지.
fn baseline_names(args: &Object) -> Result<Vec<String>, CoreError> {
    let bad = || CoreError::invalid_text("request.baseline_names");
    let list = args.get("names").and_then(Value::as_array).ok_or_else(bad)?;
    if list.is_empty() || list.len() > BASELINE_LINES_MAX {
        return Err(bad());
    }
    list.iter().map(|v| v.as_str().filter(|n| is_exe_name(n)).map(str::to_owned).ok_or_else(bad)).collect()
}

/// ② 목록 항목 — 작업 모드 항목과 같은 모양이고 `item_type` 은 생략하거나 `close_app` 만.
fn parse_heavy_item(v: &Value) -> Result<ItemInput, CoreError> {
    let Value::Object(o) = v else { return Err(CoreError::invalid_text("request.item_object")) };
    let mut o = o.clone();
    match o.get("item_type") {
        None => {
            o.insert("item_type".into(), Value::from("close_app"));
        }
        Some(Value::String(t)) if t == "close_app" => {}
        Some(_) => return Err(CoreError::invalid_text("request.optimize_close_only")),
    }
    parse_item(&Value::Object(o))
}
