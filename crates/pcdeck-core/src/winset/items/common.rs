//! 항목 파일들이 함께 쓰는 조각 — 방향 묶음·근거(R9-ITEMS.md "열어 본 URL" 표의 URL 그대로, 확인일 2026-11-29)·위치 도우미.
//! 문구 키는 여기 두지 않는다 — `tools/check_text_keys.py` 가 항목 파일의 `name_key: "…"` 같은 리터럴 필드를 읽기 때문이다.

use crate::winset::backend::{RegLocation, RegRoot};
use crate::winset::catalog::{Conditions, Direction, Evidence, PolicyNotice};
use crate::winset::types::{Grade, RiskReasons};

/// 확인일(R9-ITEMS.md 조사일 = 모든 근거의 확인일).
pub const CHECKED: &str = "2026-11-29";

/// [SPI] SystemParametersInfoW.
pub const EV_SPI: Evidence = Evidence {
    title: "SystemParametersInfoW function (winuser.h)",
    url: "https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-systemparametersinfow",
    checked: CHECKED,
};

/// [SC] Reference for Windows 11 and Windows 10 settings.
pub const EV_SC: Evidence = Evidence {
    title: "Reference for Windows 11 and Windows 10 settings",
    url: "https://learn.microsoft.com/en-us/windows/apps/develop/settings/settings-common",
    checked: CHECKED,
};

/// [MC] Manage connections from Windows operating system components to Microsoft services.
pub const EV_MC: Evidence = Evidence {
    title: "Manage connections from Windows operating system components to Microsoft services",
    url: "https://learn.microsoft.com/en-us/windows/privacy/manage-connections-from-windows-operating-system-components-to-microsoft-services",
    checked: CHECKED,
};

/// SHELLSTATE 구조체 문서(`fShowExtensions`·`fShowAllObjects` 의 TRUE/FALSE 뜻). R9-ITEMS 의 C-23·C-24 근거([GP]·[AS])는 레지스트리
/// 값(`HideFileExt`·`Hidden`)의 방향이 모호해서, SPEC-R9 §5 가 고른 API(`SHGetSetSettings`)의 문서를 근거로 단다(이 회차에서 원문 확인).
pub const EV_SHELLSTATE: Evidence = Evidence {
    title: "SHELLSTATEA structure (shlobj_core.h) - SHGetSetSettings",
    url: "https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/ns-shlobj_core-shellstatea",
    checked: CHECKED,
};

pub const NO_POLICY: PolicyNotice = PolicyNotice { flag: false, apps: &[] };
pub const ANY_PC: Conditions = Conditions::NONE;

pub const fn safe(name: &'static str, revert: &'static str) -> Direction {
    Direction { name, grade: Grade::Safe, risk_reasons: RiskReasons::NONE, irreversible: false, warn_key: None, revert: Some(revert) }
}

pub const fn caution(name: &'static str, revert: &'static str) -> Direction {
    Direction { name, grade: Grade::Caution, risk_reasons: RiskReasons::NONE, irreversible: false, warn_key: None, revert: Some(revert) }
}

/// 켬/끔 두 방향(둘 다 안전, 서로 되돌리기).
pub const SAFE_SWITCH: &[Direction] = &[safe("on", "off"), safe("off", "on")];

/// 숫자 항목의 방향 하나(되돌리기는 저장한 전 숫자를 같은 방향으로 다시 씀).
pub const SAFE_SET: &[Direction] = &[safe("set", "set")];

pub const fn hkcu(path: &'static str, name: &'static str) -> RegLocation {
    RegLocation { root: RegRoot::CurrentUser, path, name }
}
