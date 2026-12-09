//! 성능 범주(F-26) — R9 사용자 몫 항목: P-05(키 반복 지연·속도 — 숫자 2개라 두 항목), P-06(접근성 단축키).
//! 근거·값은 `docs/r9/R9-ITEMS.md` 의 P-05·P-06 행, 동작 판정은 `docs/r9/SPEC-R9.md` §5.

use super::common::{ANY_PC, EV_SPI, NO_POLICY, SAFE_SET, SAFE_SWITCH};
use crate::winset::catalog::{
    Action, ApplyEffect, Category, Item, ItemScope, Op, ReadRule, Recommended, RegData, Target, TextKeys, UserOp, ValueSpec,
};
use crate::winset::types::Scope;

/// P-05 ① 키 반복 지연 — `SPI_SETKEYBOARDDELAY` 0(약 250 ms)~3(약 1 s). "줄임" 의 구체 값은 사용자가 고른다(문서 범위 안).
pub const KEYBOARD_REPEAT_DELAY: Item = Item {
    key: "perf.keyboard_repeat_delay",
    compare_id: "P-05",
    category: Category::Perf,
    tags: &[],
    scope: ItemScope::User,
    conditions: ANY_PC,
    directions: SAFE_SET,
    value: ValueSpec::Number { min: 0, max: 3, step: 1, unit: "" },
    actions: &[Action { scope: Scope::User, target: Target::UserApi(UserOp::KeyboardDelay), ops: &[("set", Op::SetNumber)] }],
    read: ReadRule { applied_direction: "set" },
    ignored_when: &[],
    apply_effect: ApplyEffect::Immediate,
    policy_managed_notice: NO_POLICY,
    recommended: Recommended::NONE,
    text: TextKeys {
        name_key: "item.perf.keyboard_repeat_delay.name",
        desc_key: "item.perf.keyboard_repeat_delay.desc",
        loss_key: None,
        revert_key: "item.perf.keyboard_repeat_delay.revert",
    },
    evidence_ref: EV_SPI,
};

/// P-05 ② 키 반복 속도 — `SPI_SETKEYBOARDSPEED` 0(초당 약 2.5회)~31(약 30회).
pub const KEYBOARD_REPEAT_SPEED: Item = Item {
    key: "perf.keyboard_repeat_speed",
    compare_id: "P-05",
    value: ValueSpec::Number { min: 0, max: 31, step: 1, unit: "" },
    actions: &[Action { scope: Scope::User, target: Target::UserApi(UserOp::KeyboardSpeed), ops: &[("set", Op::SetNumber)] }],
    text: TextKeys {
        name_key: "item.perf.keyboard_repeat_speed.name",
        desc_key: "item.perf.keyboard_repeat_speed.desc",
        loss_key: None,
        revert_key: "item.perf.keyboard_repeat_speed.revert",
    },
    ..KEYBOARD_REPEAT_DELAY
};

/// on = 단축키가 켜짐(`*_HOTKEYACTIVE` 비트 있음), off = 끔. 세 구조체 모두 그 비트만 바꾼다.
const HOTKEY_OPS: &[(&str, Op)] = &[("on", Op::Set(RegData::Dword(crate::winset::catalog::user_api::HOTKEYACTIVE))), ("off", Op::Set(RegData::Dword(0)))];

/// P-06 고정 키·필터 키·토글 키의 단축키(Shift 5번 / 오른쪽 Shift 8초 / Num Lock 8초). 토글 키도 같은 방식이라 함께 넣었다
/// (R9-ITEMS P-06 비고 "토글 키는 CTO 결정" — SPEC-R9 §5 가 셋 다 적음). 접근성 기능을 쓰는 사람은 끄지 말라는 안내를 문구에 둔다.
pub const ACCESSIBILITY_HOTKEYS: Item = Item {
    key: "perf.accessibility_hotkeys",
    compare_id: "P-06",
    category: Category::Perf,
    tags: &[],
    scope: ItemScope::User,
    conditions: ANY_PC,
    directions: SAFE_SWITCH,
    value: ValueSpec::Switch,
    actions: &[
        Action { scope: Scope::User, target: Target::UserApi(UserOp::StickyKeysHotkey), ops: HOTKEY_OPS },
        Action { scope: Scope::User, target: Target::UserApi(UserOp::FilterKeysHotkey), ops: HOTKEY_OPS },
        Action { scope: Scope::User, target: Target::UserApi(UserOp::ToggleKeysHotkey), ops: HOTKEY_OPS },
    ],
    read: ReadRule { applied_direction: "off" },
    ignored_when: &[],
    apply_effect: ApplyEffect::Immediate,
    policy_managed_notice: NO_POLICY,
    recommended: Recommended::NONE,
    text: TextKeys {
        name_key: "item.perf.accessibility_hotkeys.name",
        desc_key: "item.perf.accessibility_hotkeys.desc",
        loss_key: Some("item.perf.accessibility_hotkeys.loss"),
        revert_key: "item.perf.accessibility_hotkeys.revert",
    },
    evidence_ref: EV_SPI,
};
