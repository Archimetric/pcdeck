//! 개인 정보·진단 범주(F-29) — R9 사용자 몫 항목: S-05(입력·필기 개인화), S-01 의 사용자 몫(피드백 빈도).
//! 근거·값은 `docs/r9/R9-ITEMS.md` 의 S-01·S-05 행([MC] 문서), 동작 판정은 `docs/r9/SPEC-R9.md` §5. 둘 다 쓰기 뒤 방송(SPEC "즉시").

use super::common::{ANY_PC, EV_MC, NO_POLICY, SAFE_SWITCH, caution, hkcu};
use crate::winset::backend::RegLocation;
use crate::winset::catalog::{
    Action, ApplyEffect, Category, Direction, Item, ItemScope, Op, ReadRule, Recommended, RegData, Target, TextKeys, ValueSpec,
};
use crate::winset::types::Scope;

const INPUT_PERSONALIZATION: &str = "Software\\Microsoft\\InputPersonalization";

/// [MC]: off = 두 값 모두 REG_DWORD 1(수집 제한). on = 0(제한 안 함 — 문서가 적은 1 의 반대 값. 되돌리기는 저장한 전 값을 그대로 쓴다).
const RESTRICT_OPS: &[(&str, Op)] = &[("on", Op::Set(RegData::Dword(0))), ("off", Op::Set(RegData::Dword(1)))];

/// S-05 입력·필기 개인화(설정 > 개인 정보 > 진단 및 의견 > 잉크 및 입력 개선). on/off 는 "개인화" 기능 기준.
pub const INKING_TYPING_PERSONALIZATION: Item = Item {
    key: "privacy.inking_typing_personalization",
    compare_id: "S-05",
    category: Category::Privacy,
    tags: &[],
    scope: ItemScope::User,
    conditions: ANY_PC,
    directions: SAFE_SWITCH,
    value: ValueSpec::Switch,
    actions: &[
        Action { scope: Scope::User, target: Target::RegistryNotify(hkcu(INPUT_PERSONALIZATION, "RestrictImplicitTextCollection")), ops: RESTRICT_OPS },
        Action { scope: Scope::User, target: Target::RegistryNotify(hkcu(INPUT_PERSONALIZATION, "RestrictImplicitInkCollection")), ops: RESTRICT_OPS },
    ],
    read: ReadRule { applied_direction: "off" },
    ignored_when: &[],
    apply_effect: ApplyEffect::Immediate,
    policy_managed_notice: NO_POLICY,
    recommended: Recommended { flag: true, reason_key: "item.privacy.inking_typing_personalization.why" },
    text: TextKeys {
        name_key: "item.privacy.inking_typing_personalization.name",
        desc_key: "item.privacy.inking_typing_personalization.desc",
        loss_key: Some("item.privacy.inking_typing_personalization.loss"),
        revert_key: "item.privacy.inking_typing_personalization.revert",
    },
    evidence_ref: EV_MC,
};

const SIUF_RULES: &str = "Software\\Microsoft\\Siuf\\Rules";
const PERIOD: RegLocation = hkcu(SIUF_RULES, "PeriodInNanoSeconds");
const NUMBER: RegLocation = hkcu(SIUF_RULES, "NumberOfSIUFInPeriod");

/// S-01 의 등급은 03 §3.9.2 의 '주의' 를 따른다(SPEC-R9 §5 표는 '안전' 이지만 F-24.5 — 표보다 낮추려면 CTO 확인 기록 필요 → 보고).
const FEEDBACK_DIRS: &[Direction] = &[caution("auto", "never"), caution("never", "auto"), caution("always", "auto")];

/// S-01(사용자 몫) 피드백 빈도 — [MC] 표: 자동 = 두 값 삭제, 안 물음 = 둘 다 0, 항상 = Period 100000000 · Number 삭제.
/// "하루 1번"(864000000000)·"주 1번"(6048000000000)은 문서가 REG_DWORD 라 적은 값이 DWORD 범위를 넘어(문서 안 모순) 넣지 않았다(보고).
/// 지금 값이 그 둘(QWORD 등)이어도 전 값으로 기록·복원된다(DWORD·QWORD 는 기록 가능).
pub const FEEDBACK_FREQUENCY: Item = Item {
    key: "privacy.feedback_frequency",
    compare_id: "S-01",
    category: Category::Privacy,
    tags: &[],
    scope: ItemScope::User,
    conditions: ANY_PC,
    directions: FEEDBACK_DIRS,
    value: ValueSpec::Enum { values: &["auto", "never", "always"] },
    actions: &[
        Action {
            scope: Scope::User,
            target: Target::RegistryNotify(PERIOD),
            ops: &[("auto", Op::Delete), ("never", Op::Set(RegData::Dword(0))), ("always", Op::Set(RegData::Dword(100_000_000)))],
        },
        Action {
            scope: Scope::User,
            target: Target::RegistryNotify(NUMBER),
            ops: &[("auto", Op::Delete), ("never", Op::Set(RegData::Dword(0))), ("always", Op::Delete)],
        },
    ],
    read: ReadRule { applied_direction: "never" },
    ignored_when: &[],
    apply_effect: ApplyEffect::Immediate,
    policy_managed_notice: NO_POLICY,
    recommended: Recommended { flag: true, reason_key: "item.privacy.feedback_frequency.why" },
    text: TextKeys {
        name_key: "item.privacy.feedback_frequency.name",
        desc_key: "item.privacy.feedback_frequency.desc",
        loss_key: Some("item.privacy.feedback_frequency.loss"),
        revert_key: "item.privacy.feedback_frequency.revert",
    },
    evidence_ref: EV_MC,
};
