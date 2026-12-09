//! 꾸미기 — 창·탐색기(F-30) R9 사용자 몫 항목: C-21(창 배치), C-23(파일 확장자 보이기), C-24(숨김 파일 보이기).
//! 동작 판정은 SPEC-R9 §5 — C-21 = `spi`(`SPI_SETWINARRANGING`, R9-ITEMS C-21 [SPI]), C-23·C-24 = `shell_state`
//! (`SHGetSetSettings` — 레지스트리 `HideFileExt`·`Hidden` 의 방향 모호함을 피함). 보호된 OS 파일 표시(`ShowSuperHidden`)는 넣지 않는다.
//! C-23·C-24 의 반영은 "탐색기 새 창"(SPEC) — `apply_effect` 닫힌 집합에 그 칸이 없어 `immediate` + 설명 문구로 적는다(보고).

use super::common::{ANY_PC, EV_SHELLSTATE, EV_SPI, NO_POLICY, SAFE_SWITCH};
use crate::winset::catalog::{
    Action, ApplyEffect, Category, Item, ItemScope, Op, ReadRule, Recommended, RegData, Target, TextKeys, UserOp, ValueSpec,
};
use crate::winset::types::Scope;

const BOOL_OPS: &[(&str, Op)] = &[("on", Op::Set(RegData::Dword(1))), ("off", Op::Set(RegData::Dword(0)))];

/// C-21 창 배치(`SPI_SETWINARRANGING`) — 끄면 끌어서 붙이기(dock)·세로 최대화(snap)도 동작하지 않는다(문서: 둘째·셋째는 창 배치가 켜져야 동작).
pub const WINDOW_ARRANGING: Item = Item {
    key: "custom_shell.window_arranging",
    compare_id: "C-21",
    category: Category::CustomShell,
    tags: &[],
    scope: ItemScope::User,
    conditions: ANY_PC,
    directions: SAFE_SWITCH,
    value: ValueSpec::Switch,
    actions: &[Action { scope: Scope::User, target: Target::UserApi(UserOp::WinArranging), ops: BOOL_OPS }],
    read: ReadRule { applied_direction: "off" },
    ignored_when: &[],
    apply_effect: ApplyEffect::Immediate,
    policy_managed_notice: NO_POLICY,
    recommended: Recommended::NONE,
    text: TextKeys {
        name_key: "item.custom_shell.window_arranging.name",
        desc_key: "item.custom_shell.window_arranging.desc",
        loss_key: Some("item.custom_shell.window_arranging.loss"),
        revert_key: "item.custom_shell.window_arranging.revert",
    },
    evidence_ref: EV_SPI,
};

/// C-23 파일 확장자 보이기 — `SHELLSTATE.fShowExtensions`(TRUE = 보임). on = 보임.
pub const FILE_EXTENSIONS: Item = Item {
    key: "custom_shell.file_extensions",
    compare_id: "C-23",
    category: Category::CustomShell,
    tags: &[],
    scope: ItemScope::User,
    conditions: ANY_PC,
    directions: SAFE_SWITCH,
    value: ValueSpec::Switch,
    actions: &[Action { scope: Scope::User, target: Target::UserApi(UserOp::ShowExtensions), ops: BOOL_OPS }],
    read: ReadRule { applied_direction: "on" },
    ignored_when: &[],
    apply_effect: ApplyEffect::Immediate,
    policy_managed_notice: NO_POLICY,
    recommended: Recommended::NONE,
    text: TextKeys {
        name_key: "item.custom_shell.file_extensions.name",
        desc_key: "item.custom_shell.file_extensions.desc",
        loss_key: None,
        revert_key: "item.custom_shell.file_extensions.revert",
    },
    evidence_ref: EV_SHELLSTATE,
};

/// C-24 숨김 파일·폴더 보이기 — `SHELLSTATE.fShowAllObjects`(TRUE = 보임). on = 보임.
pub const HIDDEN_FILES: Item = Item {
    key: "custom_shell.hidden_files",
    compare_id: "C-24",
    actions: &[Action { scope: Scope::User, target: Target::UserApi(UserOp::ShowAllObjects), ops: BOOL_OPS }],
    text: TextKeys {
        name_key: "item.custom_shell.hidden_files.name",
        desc_key: "item.custom_shell.hidden_files.desc",
        loss_key: None,
        revert_key: "item.custom_shell.hidden_files.revert",
    },
    ..FILE_EXTENSIONS
};
