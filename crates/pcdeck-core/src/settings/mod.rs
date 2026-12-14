//! 설정 (03 §4.6 키 중 R1·R2 가 쓰는 것, 기록 위치 = `settings` 테이블, IF-08 적용 확인).
//!
//! - [`defs`]: 키 정의(기본값·소비 모듈·검사)
//! - [`store`]: DB 읽기·쓰기·ack
//! - [`Settings`]: 소비 모듈이 쓰는 형 변환된 값 묶음 (막대·수집기 키). `protected_extra_json` 은 여기에 없다 —
//!   작업 모드 엔진이 판정할 때마다 원문을 직접 읽는다(`modes::store::protected_extra_raw`, 깨진 값 = 모두 보호).
//!
//! 알 수 없는 키·잘못된 값 처리
//! - `config.set` 에 모르는 키 → `INVALID_REQUEST` (쓰지 않음)
//! - `config.set` 에 고정 키(`telemetry_enabled`, `self_memory_limit_mib`) → `INVALID_REQUEST`
//! - `config.set` 에 검사 실패 값 → `INVALID_REQUEST` (쓰지 않음, 사유 문구에 값을 넣지 않음)
//! - DB 에 모르는 키가 있음 → 그대로 두고 [`SettingIssue::UnknownKey`] 로 보고(새 버전이 쓴 키일 수 있음)
//! - DB 에 검사 실패 값이 있음 → 기본값으로 동작하고 [`SettingIssue::InvalidStoredValue`] 로 보고
//!   (행은 고치지 않는다 — 사용자가 다시 저장하면 바뀐다)

pub mod defs;
pub mod store;

use crate::json;
use std::collections::BTreeMap;

pub use defs::{DEFS, SettingDef, def};
pub use store::{AckOutcome, ApplyState, SettingEntry, SettingError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarShape {
    Pill,
    /// 띠 — 화면 위 한 줄을 예약하는 AppBar (F-14.1 `[R7 S6]`)
    Strip,
}

impl BarShape {
    /// 설정 표에 저장되는 값(`pill`/`strip`) — `hit_test_failed` 의 `bar_shape` 값과 같다(03 §4.5).
    pub fn as_str(self) -> &'static str {
        match self {
            BarShape::Pill => "pill",
            BarShape::Strip => "strip",
        }
    }
}

/// 알약 크기·가로 위치 (R-047) — 배율과 무관한 값으로 저장한다: 폭·높이 = DIP(배율 100% 픽셀), 가로 위치 = 막대 가운데가
/// 모니터 폭의 몇 천분율에 있는가(0 = 왼쪽 끝, 500 = 가운데, 1000 = 오른쪽 끝). 띠는 높이만 쓴다. 기본값 = R-047 이전 막대 그대로
/// (360×28 DIP, 가운데). 화면에 맞추는 일(모니터 폭·내용이 들어갈 최소 폭으로 깎기)은 막대가 배치할 때 한다 — 저장 값은 그대로.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarSize {
    pub width_dip: u32,
    pub height_dip: u32,
    pub center_permille: u32,
}

impl Default for BarSize {
    fn default() -> Self {
        BarSize {
            width_dip: defs::BAR_WIDTH_DEFAULT_DIP,
            height_dip: defs::BAR_HEIGHT_DEFAULT_DIP,
            center_permille: defs::BAR_CENTER_DEFAULT_PERMILLE,
        }
    }
}

impl BarSize {
    /// 검사 범위 안으로 (설정에서 읽은 값은 이미 범위 안이다 — 끌기·시험이 만든 값의 안전망).
    pub fn clamped(self) -> BarSize {
        BarSize {
            width_dip: self.width_dip.clamp(defs::BAR_WIDTH_MIN_DIP, defs::BAR_WIDTH_MAX_DIP),
            height_dip: self.height_dip.clamp(defs::BAR_HEIGHT_MIN_DIP, defs::BAR_HEIGHT_MAX_DIP),
            center_permille: self.center_permille.min(defs::BAR_CENTER_MAX_PERMILLE),
        }
    }

    /// 설정 표에 저장하는 글자 (키, 값) — 세 키 순서 고정.
    pub fn values(self) -> [(&'static str, String); 3] {
        [
            (defs::BAR_WIDTH_KEY, self.width_dip.to_string()),
            (defs::BAR_HEIGHT_KEY, self.height_dip.to_string()),
            (defs::BAR_CENTER_KEY, self.center_permille.to_string()),
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentationMode {
    Off,
    On,
    AutoApps,
}

/// 소비 모듈이 쓰는 값.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub telemetry_enabled: bool,
    pub bar_shape: BarShape,
    /// 막대를 표시할 모니터 — `primary` 또는 `\\.\DISPLAY<n>` (F-13.1 `[R7 S6]`, 검사 통과 값만)
    pub bar_monitor: String,
    /// 알약 폭·높이·가로 위치 (R-047, 검사 통과 값만 — 띠는 높이만 쓴다)
    pub bar_size: BarSize,
    pub bar_show_disk: bool,
    pub capture_exclude: bool,
    pub presentation_mode: PresentationMode,
    pub presentation_apps: Vec<String>,
    pub self_memory_limit_mib: u32,
    pub sample_interval_sec: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingIssue {
    UnknownKey(String),
    InvalidStoredValue(String),
}

impl Default for Settings {
    fn default() -> Self {
        let empty = BTreeMap::new();
        Settings::from_values(&empty).0
    }
}

impl Settings {
    /// 키→저장 문자열 지도에서 만든다. 없는 키는 기본값, 잘못된 값은 기본값 + 보고.
    pub fn from_values(values: &BTreeMap<String, String>) -> (Settings, Vec<SettingIssue>) {
        let mut issues = Vec::new();
        for key in values.keys() {
            if def(key).is_none() && key != crate::db::isolation::TEST_MARKER_KEY {
                issues.push(SettingIssue::UnknownKey(key.clone()));
            }
        }
        let mut get = |key: &'static str| pick(values, key, &mut issues);
        let telemetry_enabled = get("telemetry_enabled") == "1";
        let bar_shape = if get("bar_shape") == "strip" { BarShape::Strip } else { BarShape::Pill };
        let bar_monitor = get(defs::BAR_MONITOR_KEY).to_owned();
        let bar_size = BarSize {
            width_dip: get(defs::BAR_WIDTH_KEY).parse().unwrap_or(defs::BAR_WIDTH_DEFAULT_DIP),
            height_dip: get(defs::BAR_HEIGHT_KEY).parse().unwrap_or(defs::BAR_HEIGHT_DEFAULT_DIP),
            center_permille: get(defs::BAR_CENTER_KEY).parse().unwrap_or(defs::BAR_CENTER_DEFAULT_PERMILLE),
        };
        let bar_show_disk = get("bar_show_disk") == "1";
        let capture_exclude = get("capture_exclude") == "1";
        let presentation_mode = match get("presentation_mode") {
            "on" => PresentationMode::On,
            "auto_apps" => PresentationMode::AutoApps,
            _ => PresentationMode::Off,
        };
        let presentation_apps = parse_name_list(get("presentation_apps"));
        let self_memory_limit_mib =
            get("self_memory_limit_mib").parse().unwrap_or(defs::SELF_MEMORY_LIMIT_MIB);
        let sample_interval_sec = get("sample_interval_sec").parse().unwrap_or(60);
        (
            Settings {
                telemetry_enabled,
                bar_shape,
                bar_monitor,
                bar_size,
                bar_show_disk,
                capture_exclude,
                presentation_mode,
                presentation_apps,
                self_memory_limit_mib,
                sample_interval_sec,
            },
            issues,
        )
    }
}

/// 저장 값이 검사를 통과하면 그 값, 아니면 기본값(+문제 기록), 없으면 기본값.
fn pick<'a>(
    values: &'a BTreeMap<String, String>,
    key: &'static str,
    issues: &mut Vec<SettingIssue>,
) -> &'a str {
    let Some(d) = def(key) else { return "" };
    match values.get(key) {
        Some(v) if (d.validate)(v).is_ok() => v.as_str(),
        Some(_) => {
            issues.push(SettingIssue::InvalidStoredValue(key.to_owned()));
            d.default
        }
        None => d.default,
    }
}

/// 검사를 통과한 JSON 문자열 배열을 `Vec<String>` 으로 (검사 통과 값만 들어온다).
fn parse_name_list(text: &str) -> Vec<String> {
    json::parse(text)
        .ok()
        .and_then(|v| {
            v.as_array().map(|items| items.iter().filter_map(|i| i.as_str().map(str::to_owned)).collect())
        })
        .unwrap_or_default()
}
