//! 꾸미기 — 화면 모양(F-30) R9 사용자 몫 항목: C-14(색 모드 밝게/어둡게 × 앱/Windows), C-15(투명 효과).
//! 근거는 `docs/r9/R9-ITEMS.md` 의 C-14·C-15 행([SC] — `HKCU\…\Themes\Personalize`, REG_DWORD 0/1), 동작 판정은 SPEC-R9 §5.
//! 둘 다 쓰기 뒤 `WM_SETTINGCHANGE` 방송(SPEC "즉시").
//!
//! **방향(0/1 중 어느 쪽이 어둡게·켬)** 은 [SC] 문서가 적지 않았다(R9-ITEMS 비고). 여기서는 값 이름(`AppsUseLightTheme` = "밝은 테마를
//! 쓴다", `EnableTransparency` = "투명 켬")대로 1 = 밝게·켬으로 두었다 — 원격 시험 PC 의 시험 계정에서 Windows 설정 화면과 대조해 확정한다(R9-G).

use super::common::{ANY_PC, EV_SC, NO_POLICY, SAFE_SWITCH, hkcu, safe};
use crate::winset::backend::RegLocation;
use crate::winset::catalog::{
    Action, ApplyEffect, Category, Direction, Item, ItemScope, Op, ReadRule, Recommended, RegData, Target, TextKeys, ValueSpec,
};
use crate::winset::types::Scope;

const PERSONALIZE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
const APPS_LIGHT: RegLocation = hkcu(PERSONALIZE, "AppsUseLightTheme");
const SYSTEM_LIGHT: RegLocation = hkcu(PERSONALIZE, "SystemUsesLightTheme");

const fn dw(n: u32) -> Op {
    Op::Set(RegData::Dword(n))
}

/// dark = 둘 다 어둡게, light = 둘 다 밝게, dark_apps_only = 앱만 어둡게(Windows 밝게), dark_windows_only = Windows 만 어둡게(앱 밝게).
const COLOR_DIRS: &[Direction] =
    &[safe("dark", "light"), safe("light", "dark"), safe("dark_apps_only", "light"), safe("dark_windows_only", "light")];

/// C-14 색 모드 — 앱(`AppsUseLightTheme`)·Windows(`SystemUsesLightTheme`) 두 값.
pub const COLOR_MODE: Item = Item {
    key: "custom_desktop.color_mode",
    compare_id: "C-14",
    category: Category::CustomDesktop,
    tags: &[],
    scope: ItemScope::User,
    conditions: ANY_PC,
    directions: COLOR_DIRS,
    value: ValueSpec::Enum { values: &["dark", "light", "dark_apps_only", "dark_windows_only"] },
    actions: &[
        Action {
            scope: Scope::User,
            target: Target::RegistryNotify(APPS_LIGHT),
            ops: &[("dark", dw(0)), ("light", dw(1)), ("dark_apps_only", dw(0)), ("dark_windows_only", dw(1))],
        },
        Action {
            scope: Scope::User,
            target: Target::RegistryNotify(SYSTEM_LIGHT),
            ops: &[("dark", dw(0)), ("light", dw(1)), ("dark_apps_only", dw(1)), ("dark_windows_only", dw(0))],
        },
    ],
    read: ReadRule { applied_direction: "dark" },
    ignored_when: &[],
    apply_effect: ApplyEffect::Immediate,
    policy_managed_notice: NO_POLICY,
    recommended: Recommended::NONE,
    text: TextKeys {
        name_key: "item.custom_desktop.color_mode.name",
        desc_key: "item.custom_desktop.color_mode.desc",
        loss_key: None,
        revert_key: "item.custom_desktop.color_mode.revert",
    },
    evidence_ref: EV_SC,
};

/// C-15 투명 효과 — `EnableTransparency`.
pub const TRANSPARENCY: Item = Item {
    key: "custom_desktop.transparency",
    compare_id: "C-15",
    category: Category::CustomDesktop,
    tags: &[],
    scope: ItemScope::User,
    conditions: ANY_PC,
    directions: SAFE_SWITCH,
    value: ValueSpec::Switch,
    actions: &[Action {
        scope: Scope::User,
        target: Target::RegistryNotify(hkcu(PERSONALIZE, "EnableTransparency")),
        ops: &[("on", dw(1)), ("off", dw(0))],
    }],
    read: ReadRule { applied_direction: "off" },
    ignored_when: &[],
    apply_effect: ApplyEffect::Immediate,
    policy_managed_notice: NO_POLICY,
    recommended: Recommended::NONE,
    text: TextKeys {
        name_key: "item.custom_desktop.transparency.name",
        desc_key: "item.custom_desktop.transparency.desc",
        loss_key: None,
        revert_key: "item.custom_desktop.transparency.revert",
    },
    evidence_ref: EV_SC,
};
