//! IF-12 `actions[]` — 동작 종류(닫힌 집합)·대상·방향별 연산. 대상 서술(레지스트리 위치·API 하위 동작)은 코드 안 상수이고
//! 화면·DB·요청에 나가지 않는다.

use super::user_api::UserOp;
use crate::winset::backend::RegLocation;
use crate::winset::types::Scope;

/// 카탈로그에 적는 레지스트리 자료(정적). DWORD·QWORD·SZ 만 쓴다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegData {
    Dword(u32),
    Qword(u64),
    Sz(&'static str),
}

/// 한 방향에서 그 위치에 하는 일. `user_api` 동작은 `Set(RegData::Dword(n))`(그 API 값 `n`)과 `SetNumber` 만 쓴다(정적 검사).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// 값 쓰기 (`reg_set`)
    Set(RegData),
    /// 값 지우기 (`reg_delete`) — "기본값으로"
    Delete,
    /// 요청의 숫자를 DWORD 로 쓰기 (`value = Number` 항목만, `reg_set`)
    SetNumber,
}

/// IF-12 `actions[].kind` — 닫힌 집합(새 kind = PRD 개정, 입력서 §7.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActionKind {
    RegSet,
    RegDelete,
    ServiceStartType,
    TaskEnable,
    TaskDisable,
    TaskDeleteExport,
    TaskRun,
    TaskStop,
    PowerSetting,
    PowerPlan,
    AppxRemove,
    AppxDeprovision,
    CleanupRule,
    /// 사용자 권한 설정 API(`spi`·`shell_state` — [`UserOp`]). 03 IF-12 `[v1.2 R9 위임 2026-11-29]`, 범위는 늘 user
    UserApi,
}

impl ActionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ActionKind::RegSet => "reg_set",
            ActionKind::RegDelete => "reg_delete",
            ActionKind::ServiceStartType => "service_start_type",
            ActionKind::TaskEnable => "task_enable",
            ActionKind::TaskDisable => "task_disable",
            ActionKind::TaskDeleteExport => "task_delete_export",
            ActionKind::TaskRun => "task_run",
            ActionKind::TaskStop => "task_stop",
            ActionKind::PowerSetting => "power_setting",
            ActionKind::PowerPlan => "power_plan",
            ActionKind::AppxRemove => "appx_remove",
            ActionKind::AppxDeprovision => "appx_deprovision",
            ActionKind::CleanupRule => "cleanup_rule",
            ActionKind::UserApi => "user_api",
        }
    }
}

/// 동작의 대상. `NonRegistry` 종류는 R10+ 의 PC 전체 몫(도우미) — R9 코어는 실행하지 않는다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Registry(RegLocation),
    /// 레지스트리 값 + 그 행의 쓰기가 끝난 뒤 `WM_SETTINGCHANGE` 방송(SPEC-R9 §5 — 테마처럼 바로 반영이 필요한 항목,
    /// `apply_effect='immediate'` 의 근거). 방송이 실패해도 값 쓰기 결과는 바뀌지 않는다(결과 메모 `RowOutcome::broadcast_failed`)
    RegistryNotify(RegLocation),
    /// 사용자 권한 설정 API(`user_api`) — 범위는 늘 user
    UserApi(UserOp),
    /// 레지스트리 밖 종류(대상 서술은 R10+ 에서 정한다)
    NonRegistry(ActionKind),
}

impl Target {
    /// 레지스트리 동작이면 그 위치(방송 여부와 무관).
    pub fn registry(&self) -> Option<RegLocation> {
        match *self {
            Target::Registry(loc) | Target::RegistryNotify(loc) => Some(loc),
            Target::UserApi(_) | Target::NonRegistry(_) => None,
        }
    }

    /// 쓰기 뒤 `WM_SETTINGCHANGE` 방송을 하는 동작인가.
    pub fn broadcasts(&self) -> bool {
        matches!(self, Target::RegistryNotify(_))
    }

    /// R9 코어가 읽고 쓸 수 있는 대상인가(레지스트리·사용자 API). `NonRegistry` 는 아님.
    pub fn core_executable(&self) -> bool {
        !matches!(self, Target::NonRegistry(_))
    }
}

/// IF-12 `actions[]` 한 칸.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action {
    pub scope: Scope,
    pub target: Target,
    /// (방향 이름, 연산). 레지스트리 동작은 모든 방향을 덮어야 한다(정적 검사)
    pub ops: &'static [(&'static str, Op)],
}

impl Action {
    pub fn op_for(&self, direction: &str) -> Option<Op> {
        self.ops.iter().find(|(d, _)| *d == direction).map(|(_, op)| *op)
    }

    /// 그 방향의 동작 종류.
    pub fn kind_for(&self, direction: &str) -> Option<ActionKind> {
        match self.target {
            Target::NonRegistry(kind) => Some(kind),
            Target::UserApi(_) => self.op_for(direction).map(|_| ActionKind::UserApi),
            Target::Registry(_) | Target::RegistryNotify(_) => match self.op_for(direction)? {
                Op::Set(_) | Op::SetNumber => Some(ActionKind::RegSet),
                Op::Delete => Some(ActionKind::RegDelete),
            },
        }
    }
}
