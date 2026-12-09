//! 요청 검사와 행 계획 — 미리보기와 [적용] 이 같은 계획을 쓴다(미리보기 = 실제, R-033 ①).
//!
//! 한 선택(항목·방향) → 몫마다 1행(혼합 항목은 사용자 몫·PC 몫 2행). 사용자 몫 행은 지금 값을 읽어 `before_json` 을 만들고,
//! 실행하지 않을 행은 [`Blocked`] 에 이유를 둔다.

use crate::error::CoreError;
use crate::winset::backend::{Backend, SystemInfo};
use crate::winset::catalog::{self, Action, Direction, Item, Op, ValueSpec};
use crate::winset::status::{ConditionMiss, conditions_met, ignored_here, read_scope};
use crate::winset::types::Scope;
use crate::winset::value::{self, Slot, target_slot};

/// 사용자가 고른 항목 하나.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub key: String,
    pub direction: String,
    /// `value = Number` 항목의 숫자(그 밖에는 `None`)
    pub number: Option<i64>,
}

/// 그 행을 실행하지 않는 이유.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// PC 전체 몫 — R9 에서 실행하지 않음(R10 관리자 도우미). 결과 `skipped`·`ELEVATION_REQUIRED`
    MachineScope,
    /// 나타나는 조건이 맞지 않음(F-24.12). 결과 `unsupported_here`
    Condition(ConditionMiss),
    /// Windows 가 이 PC 에서 무시하는 항목(F-24.9 `ignored_when`). 결과 `unsupported_here`
    IgnoredHere,
    /// 지금 값을 안전하게 기록할 수 없음(카탈로그 밖 문자열·형식 — F-24.18). 결과 `unsupported_here`
    BeforeUnrecordable,
    /// 지금 값을 읽지 못함(오류 코드 문자열). 결과 `failed` — 되돌릴 값 없이 바꾸지 않는다
    ReadFailed(String),
    /// 경고 창에서 사용자가 뺀 위험 항목(F-24.7). 결과 `skipped`
    ExcludedRisk,
}

impl Blocked {
    /// 문구 키 `winset.blocked.<이름>` 의 이름 — 오류 번호 같은 상세는 싣지 않는다(IF-09 응답에 경로·원문 0).
    pub fn code(&self) -> String {
        match self {
            Blocked::MachineScope => "machine_scope".to_owned(),
            Blocked::Condition(miss) => format!("condition_{}", miss.as_str()),
            Blocked::IgnoredHere => "ignored_here".to_owned(),
            Blocked::BeforeUnrecordable => "before_unrecordable".to_owned(),
            Blocked::ReadFailed(_) => "read_failed".to_owned(),
            Blocked::ExcludedRisk => "excluded_risk".to_owned(),
        }
    }
}

/// 실행 계획 한 행.
pub(super) struct RowPlan {
    pub item: &'static Item,
    /// 기록할 방향(되돌리기면 되돌리기 방향 — 그 등급으로 기록·경고)
    pub dir: &'static Direction,
    pub scope: Scope,
    pub actions: Vec<&'static Action>,
    pub before: Option<Vec<Slot>>,
    pub before_json: Option<String>,
    pub after: Vec<Slot>,
    pub after_json: String,
    pub blocked: Option<Blocked>,
    /// 위험 방향이고 확인 토큰으로 확인됨
    pub warned: bool,
    /// 되돌리기 행이면 원래 행 id
    pub original: Option<i64>,
}

/// 선택을 카탈로그에서 찾고 값을 검사한다 — 카탈로그 밖 키·없는 방향·허용 밖 숫자 = `INVALID_REQUEST`(불변식 5).
pub(super) fn resolve(catalog: &'static [Item], s: &Selection) -> Result<(&'static Item, &'static Direction), CoreError> {
    let item = catalog::find(catalog, &s.key).ok_or_else(|| CoreError::invalid_text("winset.err.not_in_catalog"))?;
    let dir = item.direction(&s.direction).ok_or_else(|| CoreError::invalid_text("winset.err.no_such_direction"))?;
    let wants_number = item.actions.iter().any(|a| a.op_for(dir.name) == Some(Op::SetNumber));
    match (wants_number, s.number, item.value) {
        (false, None, _) => {}
        (true, Some(n), ValueSpec::Number { min, max, step, .. }) if (min..=max).contains(&n) && n.checked_sub(min).is_some_and(|d| d % step == 0) => {}
        _ => return Err(CoreError::invalid_text("winset.err.value_not_allowed")),
    }
    Ok((item, dir))
}

/// 기계 몫 행의 `after_json`: 레지스트리 동작이면 값, 아니면 방향 이름(종류별 값 형식은 R10 이 정한다).
fn machine_after_json(actions: &[&Action], after: &[Option<Slot>], dir: &Direction) -> String {
    let all_reg = actions.iter().all(|a| a.target.registry().is_some());
    let slots: Option<Vec<Slot>> = after.iter().cloned().collect();
    match (all_reg, slots) {
        (true, Some(s)) => value::encode(actions, &s),
        _ => None,
    }
    .unwrap_or_else(|| crate::json::to_string(&crate::json::Value::object([("direction", crate::json::Value::from(dir.name))])))
}

/// 한 선택의 행 계획(지금 값 읽기 포함 — 쓰기 없음).
pub(super) fn plan_rows<B: Backend>(
    backend: &B,
    sys: &SystemInfo,
    item: &'static Item,
    dir: &'static Direction,
    number: Option<i64>,
) -> Result<Vec<RowPlan>, CoreError> {
    let mut rows = Vec::new();
    for scope in [Scope::User, Scope::Machine] {
        if !item.has_scope(scope) {
            continue;
        }
        let actions = item.actions_of(scope);
        let targets: Vec<Option<Slot>> = actions.iter().map(|a| target_slot(a, dir.name, number)).collect();
        let mut row = RowPlan {
            item,
            dir,
            scope,
            actions: actions.clone(),
            before: None,
            before_json: None,
            after: Vec::new(),
            after_json: String::new(),
            blocked: None,
            warned: false,
            original: None,
        };
        if scope == Scope::Machine {
            row.after_json = machine_after_json(&actions, &targets, dir);
            row.blocked = Some(Blocked::MachineScope);
            rows.push(row);
            continue;
        }
        // 사용자 몫: 정적 검사가 모든 방향의 레지스트리 연산을 보장한다 — 여기서 빠지면 내부 오류
        row.after = targets.into_iter().collect::<Option<Vec<_>>>().ok_or_else(|| super::internal("no operation"))?;
        row.after_json = value::encode(&actions, &row.after).ok_or_else(|| super::internal("value cannot be recorded"))?;
        row.blocked = if let Err(miss) = conditions_met(&item.conditions, sys) {
            Some(Blocked::Condition(miss))
        } else if ignored_here(item, sys) {
            Some(Blocked::IgnoredHere)
        } else {
            match read_scope(backend, &actions) {
                Err(e) => Some(Blocked::ReadFailed(e.code_text())),
                Ok(slots) => match value::encode(&actions, &slots) {
                    None => Some(Blocked::BeforeUnrecordable),
                    Some(j) => {
                        row.before_json = Some(j);
                        row.before = Some(slots);
                        None
                    }
                },
            }
        };
        rows.push(row);
    }
    Ok(rows)
}
