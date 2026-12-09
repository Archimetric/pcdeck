//! 설정 카탈로그 항목 스키마 (03 §5.13 IF-12) — 카탈로그 = 코드 상수 배열.
//!
//! 필드는 IF-12 표와 1:1 이다. 화면 문자열은 담지 않고 문구 키(IF-13)만 담는다. 레지스트리 위치(`actions[].target`)는
//! 코드 안 상수이고 화면·DB·요청 어디에도 나가지 않는다. 정적 검사는 [`check`] 하위 모듈.
//!
//! IF-12 와 다르게 정한 것(03 이 정하지 않은 자리 — 회차 보고에 적음):
//! - 동작(`actions[]`)마다 방향별 연산표(`ops`)를 둔다 — 방향 이름 → 그 위치에 쓸 값/지우기. 동작 종류(`reg_set`/`reg_delete`)는
//!   연산에서 정해진다([`Action::kind_for`]).
//! - 방향마다 되돌리기 방향 이름(`revert`)을 둔다 — K-87 "새 행의 direction 은 반대 방향" 과 F-24.11 "되돌리는 방향의 등급은 카탈로그가
//!   방향별로 정함" 의 자리. 되돌릴 수 없는 방향은 `None`.
//! - `read` = 적용됨 판정 기준 방향 하나(`applied_direction`) — 모든 읽을 수 있는 동작의 값이 그 방향의 값이면 적용됨.
//! - `user_api`(R9-T5): 대상 = [`UserOp`](닫힌 목록), 방송이 붙는 레지스트리 동작 = [`Target::RegistryNotify`].

mod action;
pub mod check;
mod names;
pub mod user_api;

pub use action::{Action, ActionKind, Op, RegData, Target};
pub use user_api::UserOp;

use super::backend::{Arch, Edition, GpuVendor};
use super::types::{Grade, RiskReasons, Scope};

/// IF-12 `category` (화면 범주).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Perf,
    Gpu,
    Power,
    Ux,
    Service,
    Privacy,
    Ai,
    CustomDesktop,
    CustomShell,
    CustomGame,
    CustomSystem,
    ToolStartup,
    ToolTask,
    ToolApp,
    ToolCleanup,
}

/// IF-12 `scope` — `Mixed` 는 동작마다 user/machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemScope {
    User,
    Machine,
    Mixed,
}

/// IF-12 `conditions` (나타나는 조건, F-24.12). 빈 목록·`None` = 제한 없음.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conditions {
    /// 허용 Windows 주 버전(10·11). 빈 목록 = 둘 다.
    pub os: &'static [u8],
    pub min_build: Option<u32>,
    pub editions: &'static [Edition],
    pub gpu_vendor: Option<GpuVendor>,
    pub laptop: Option<bool>,
    pub min_memory_bytes: Option<u64>,
    pub arch: &'static [Arch],
}

impl Conditions {
    pub const NONE: Conditions =
        Conditions { os: &[], min_build: None, editions: &[], gpu_vendor: None, laptop: None, min_memory_bytes: None, arch: &[] };
}

/// IF-12 `ignored_when` 의 조건 하나(그 조건이면 Windows 가 이 항목을 무시함 → `unsupported_here`, F-24.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IgnoredWhen {
    Edition(Edition),
    BuildBelow(u32),
}

/// IF-12 `directions[]` 한 칸 — 방향별 등급(F-24.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Direction {
    /// 방향 이름 `[a-z0-9_]` (예: `on`·`off`·`set`)
    pub name: &'static str,
    pub grade: Grade,
    pub risk_reasons: RiskReasons,
    pub irreversible: bool,
    /// 위험 경고 창의 그 항목 문구 키(`warn.<키>` 또는 `warn.<키>.<방향>`). `grade=Risk` 면 필수(AC-74 정적 검사)
    pub warn_key: Option<&'static str>,
    /// 되돌리기 방향 이름(그 방향의 등급으로 되돌리기를 기록·경고). 되돌릴 수 없으면 `None`
    pub revert: Option<&'static str>,
}

/// IF-12 `value` — 사용자가 고르는 값.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueSpec {
    Switch,
    Enum { values: &'static [&'static str] },
    Number { min: i64, max: i64, step: i64, unit: &'static str },
}

/// IF-12 `read` — 적용됨/안 됨/일부 판정 기준(F-24.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadRule {
    pub applied_direction: &'static str,
}

/// IF-12 `apply_effect` — 반영 시점(F-24.15).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ApplyEffect {
    Immediate,
    ExplorerRestart,
    Relogin,
    Reboot,
}

impl ApplyEffect {
    pub fn as_str(self) -> &'static str {
        match self {
            ApplyEffect::Immediate => "immediate",
            ApplyEffect::ExplorerRestart => "explorer_restart",
            ApplyEffect::Relogin => "relogin",
            ApplyEffect::Reboot => "reboot",
        }
    }
}

/// IF-12 `policy_managed_notice` (F-24.14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolicyNotice {
    pub flag: bool,
    pub apps: &'static [&'static str],
}

/// IF-12 `recommended` (F-24.2 — 표시일 뿐 미리 체크하지 않는다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recommended {
    pub flag: bool,
    pub reason_key: &'static str,
}

impl Recommended {
    /// 권장하지 않음(이유 키 없음). 항목 파일은 빈 `reason_key: ""` 리터럴 대신 이것을 쓴다 — `tools/check_text_keys.py` 는 항목 파일의
    /// 문구 키 리터럴을 모두 표에서 찾으므로 빈 글자를 지적한다.
    pub const NONE: Recommended = Recommended { flag: false, reason_key: "" };
}

/// IF-12 `text` — 문구 표 키(IF-13). 위험 방향의 경고 문구 키는 [`Direction::warn_key`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextKeys {
    pub name_key: &'static str,
    pub desc_key: &'static str,
    pub loss_key: Option<&'static str>,
    pub revert_key: &'static str,
}

/// IF-12 `evidence_ref` — Microsoft 문서 제목·URL·확인일(AC-84). 비어 있으면 정적 검사 실패.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Evidence {
    pub title: &'static str,
    pub url: &'static str,
    /// `YYYY-MM-DD`
    pub checked: &'static str,
}

/// 카탈로그 항목 하나 (IF-12). `protected_exclusions`·`verified_reinstall` 은 도구·앱 항목(R11·R12)의 필드라 R9 타입에 없다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub key: &'static str,
    /// 대조표 ID(예 `S-04`), 대조표 밖 항목이면 빈 값
    pub compare_id: &'static str,
    pub category: Category,
    pub tags: &'static [&'static str],
    pub scope: ItemScope,
    pub conditions: Conditions,
    pub directions: &'static [Direction],
    pub value: ValueSpec,
    pub actions: &'static [Action],
    pub read: ReadRule,
    pub ignored_when: &'static [IgnoredWhen],
    pub apply_effect: ApplyEffect,
    pub policy_managed_notice: PolicyNotice,
    pub recommended: Recommended,
    pub text: TextKeys,
    pub evidence_ref: Evidence,
}

impl Item {
    pub fn direction(&self, name: &str) -> Option<&'static Direction> {
        self.directions.iter().find(|d| d.name == name)
    }

    /// 이 항목에 그 몫의 동작이 있는가.
    pub fn has_scope(&self, scope: Scope) -> bool {
        self.actions.iter().any(|a| a.scope == scope)
    }

    /// 그 몫의 동작들(카탈로그 순서).
    pub fn actions_of(&self, scope: Scope) -> Vec<&'static Action> {
        let all: &'static [Action] = self.actions;
        all.iter().filter(|a| a.scope == scope).collect()
    }
}

/// 카탈로그에서 키로 찾기.
pub fn find<'a>(catalog: &'a [Item], key: &str) -> Option<&'a Item> {
    catalog.iter().find(|i| i.key == key)
}
