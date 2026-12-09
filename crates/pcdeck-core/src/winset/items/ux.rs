//! 시작·UI 범주(F-28) — R9 사용자 몫 항목: U-02(메뉴 표시 지연), U-03(시작 메뉴 최근 파일 — 사용자 몫 값만), U-05(UI 효과).
//! 근거·값은 `docs/r9/R9-ITEMS.md` 의 U-02·U-03·U-05 행, 동작 판정은 `docs/r9/SPEC-R9.md` §5.

use super::common::{ANY_PC, EV_SC, EV_SPI, NO_POLICY, SAFE_SET, SAFE_SWITCH, hkcu};
use crate::winset::catalog::{
    Action, ApplyEffect, Category, Item, ItemScope, Op, ReadRule, Recommended, RegData, Target, TextKeys, UserOp, ValueSpec,
};
use crate::winset::types::Scope;

/// U-02 메뉴 표시 지연 — `SPI_SETMENUSHOWDELAY`(밀리초). 문서에 범위가 없어 고를 수 있는 범위는 SPEC-R9 §5 의 0~4000.
pub const MENU_SHOW_DELAY: Item = Item {
    key: "ux.menu_show_delay",
    compare_id: "U-02",
    category: Category::Ux,
    tags: &[],
    scope: ItemScope::User,
    conditions: ANY_PC,
    directions: SAFE_SET,
    value: ValueSpec::Number { min: 0, max: 4000, step: 1, unit: "ms" },
    actions: &[Action { scope: Scope::User, target: Target::UserApi(UserOp::MenuShowDelay), ops: &[("set", Op::SetNumber)] }],
    read: ReadRule { applied_direction: "set" },
    ignored_when: &[],
    apply_effect: ApplyEffect::Immediate,
    policy_managed_notice: NO_POLICY,
    recommended: Recommended::NONE,
    text: TextKeys {
        name_key: "item.ux.menu_show_delay.name",
        desc_key: "item.ux.menu_show_delay.desc",
        loss_key: None,
        revert_key: "item.ux.menu_show_delay.revert",
    },
    evidence_ref: EV_SPI,
};

/// U-03(사용자 몫) `HKCU\…\Explorer\Advanced\Start_TrackDocs` — 문서 표기 REG_BOOL 0/1(시작의 추천 파일·탐색기 최근 파일·점프 목록).
/// 실제 레지스트리 형식은 DWORD 로 쓴다 — 지금 값이 DWORD·없음이 아니면 엔진이 바꾸지 않는다(전 값 기록 규칙). 형식은 원격 시험 PC 실측 대상.
/// 반영은 "시작 메뉴를 다시 열 때"(SPEC-R9 §5) — `apply_effect` 닫힌 집합에 그 칸이 없어 `immediate` + 설명 문구로 적는다. 방송 없음.
pub const START_RECENT_FILES: Item = Item {
    key: "ux.start_recent_files",
    compare_id: "U-03",
    category: Category::Ux,
    tags: &[],
    scope: ItemScope::User,
    conditions: ANY_PC,
    directions: SAFE_SWITCH,
    value: ValueSpec::Switch,
    actions: &[Action {
        scope: Scope::User,
        target: Target::Registry(hkcu("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced", "Start_TrackDocs")),
        ops: &[("on", Op::Set(RegData::Dword(1))), ("off", Op::Set(RegData::Dword(0)))],
    }],
    read: ReadRule { applied_direction: "off" },
    ignored_when: &[],
    apply_effect: ApplyEffect::Immediate,
    policy_managed_notice: NO_POLICY,
    recommended: Recommended::NONE,
    text: TextKeys {
        name_key: "item.ux.start_recent_files.name",
        desc_key: "item.ux.start_recent_files.desc",
        loss_key: Some("item.ux.start_recent_files.loss"),
        revert_key: "item.ux.start_recent_files.revert",
    },
    evidence_ref: EV_SC,
};

const BOOL_OPS: &[(&str, Op)] = &[("on", Op::Set(RegData::Dword(1))), ("off", Op::Set(RegData::Dword(0)))];

/// U-05 UI 효과 전체(`SPI_SETUIEFFECTS`) + 클라이언트 영역 애니메이션(`SPI_SETCLIENTAREAANIMATION`). 창 그림자 전체·"시각 효과 사용자
/// 지정"(`VisualFXSetting`)은 문서가 없어 넣지 않았다(R9-ITEMS U-05 비고).
pub const UI_EFFECTS: Item = Item {
    key: "ux.ui_effects",
    compare_id: "U-05",
    category: Category::Ux,
    tags: &[],
    scope: ItemScope::User,
    conditions: ANY_PC,
    directions: SAFE_SWITCH,
    value: ValueSpec::Switch,
    actions: &[
        Action { scope: Scope::User, target: Target::UserApi(UserOp::UiEffects), ops: BOOL_OPS },
        Action { scope: Scope::User, target: Target::UserApi(UserOp::ClientAreaAnimation), ops: BOOL_OPS },
    ],
    read: ReadRule { applied_direction: "off" },
    ignored_when: &[],
    apply_effect: ApplyEffect::Immediate,
    policy_managed_notice: NO_POLICY,
    recommended: Recommended::NONE,
    text: TextKeys {
        name_key: "item.ux.ui_effects.name",
        desc_key: "item.ux.ui_effects.desc",
        loss_key: Some("item.ux.ui_effects.loss"),
        revert_key: "item.ux.ui_effects.revert",
    },
    evidence_ref: EV_SPI,
};
