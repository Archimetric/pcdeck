//! R1·R2 가 쓰는 설정 키 정의 (03 §4.6 에서 골라 옮김).
//!
//! 각 키는 기본값·소비 모듈(IF-08 #5 — 소비 모듈 없는 키는 `config.set` 이 받지 않는다)·
//! 값 검사·사용자가 바꿀 수 있는지를 갖는다. 값은 DB 에 `TEXT` 로 저장된 모양 그대로 검사한다.
//!
//! 아직 넣지 않은 키: `remote_apply_confirm`(R5), `feature_flags_json`(A6). 이 키들이 DB 에 있으면 "모르는 키" 로
//! 보고만 하고 건드리지 않는다. (`update_check_enabled` 는 R6 S4 에서 등록 — 소비 모듈 `update`, 기본 1(F-D7). 내부 키
//! `update_highest_verified` 도 같은 회차 — 03 §4.6 행.)
//! (`optimize_trim_recheck_sec` 는 R2c-T2 에서 정식 등록 — 작업 모드 엔진이 읽고 ack 한다.)
//! (R4-T1 이 Claude 칩 키 6개를 등록 — 소비 모듈 `claude_monitor`, 이름·기본값 = MASTERPLAN-R4 D-9. 03 §4.6 행은
//! CTO 가 정정 목록으로 반영한다.)
//! (R5-T4 가 `peer_port` 를 등록 — 소비 모듈 `peers_listener`, 이름·범위 = MASTERPLAN-R5 D-1.2, 기본 번호는 T5. 03 §4.6 행은
//! CTO 가 정정 목록으로 반영한다.)
//! (R5-T6b 가 `peer_lan_listen` 을 등록 — "같은 공유기에서도 연결 받기", 기본 `0`(사양 §4.6 제품 결정), 소비 모듈 `peers_listener`.
//! 03 §4.6 행도 같은 회차에 넣었다.)
//! (`quarantine_root` 는 R3-T0 에서 등록 — 소비 모듈 = 저장공간 엔진. 여기 검사는 **글자 모양만** 본다. 금지 위치
//! (클라우드 루트·`%TEMP%`·규칙 경로·네트워크·시스템 폴더·드라이브 루트 — MASTERPLAN-R3 D-8)와 이동식 확인
//! (`confirm_removable`, D-10)은 저장공간 엔진이 ack 직전에 판정한다 — ack 연결은 R3-T3.)

use crate::json;

/// 소비 모듈 이름 (`settings.consumer` 에 저장되는 값). 03 §4.6 의 한국어 이름과 대응:
/// 막대 창 = `bar_window`, 자원 수집기 = `resource_collector`, 외부 통신 게이트 = `network_gate`,
/// 작업 모드 엔진 = `mode_engine`, 저장공간 엔진 = `storage_engine`.
pub const CONSUMER_BAR: &str = "bar_window";
pub const CONSUMER_COLLECTOR: &str = "resource_collector";
pub const CONSUMER_NETWORK_GATE: &str = "network_gate";
pub const CONSUMER_MODE_ENGINE: &str = "mode_engine";
pub const CONSUMER_STORAGE: &str = "storage_engine";
/// Claude 상태 칩(R4 — `claude` 모듈의 수신·세션 폴링·막대 칩). 03 §4.6 에 아직 행이 없다 — 키 이름·기본값의 근거는
/// MASTERPLAN-R4 D-9(03 정정 목록 대상, CTO 반영).
pub const CONSUMER_CLAUDE: &str = "claude_monitor";
/// 내 기기 수신기(R5 — `peers` 의 수신 소켓). 03 §4.6 에 아직 행이 없다 — 키 이름·범위의 근거는 MASTERPLAN-R5 D-1.2
/// (03 정정 목록 대상, CTO 반영).
pub const CONSUMER_PEERS: &str = "peers_listener";
/// 구글 캘린더 읽기(R7 S4 — `calendar` 작업 스레드). 03 §4.6 의 "구글 캘린더 읽기".
pub const CONSUMER_CALENDAR: &str = "calendar_reader";
/// 업데이트 확인(R6 S4 — `update` 작업 스레드). 03 §4.6 의 "업데이트 확인".
pub const CONSUMER_UPDATE: &str = "update";
/// 문구 표(R9-T2 — `i18n` 의 언어 결정). 03 §4.6 의 "문구 표".
pub const CONSUMER_I18N: &str = "text_table";
/// 테마 표(R13-T-A2a — 앱의 `theme` 가 지금 테마를 정하고 다시 그림). 03 §4.6 의 "테마 표(막대·덱·대시보드)".
pub const CONSUMER_THEME: &str = "theme_table";
/// Windows 설정 엔진의 되돌려짐 점검(R13 T-C — 앱의 점검 예약이 켬·끔을 반영하고 ack). 03 §4.6 의 "Windows 설정 엔진(되돌려짐 점검)".
pub const CONSUMER_WINSET: &str = "winset_engine";
pub const CONSUMERS: &[&str] = &[
    CONSUMER_BAR,
    CONSUMER_COLLECTOR,
    CONSUMER_NETWORK_GATE,
    CONSUMER_MODE_ENGINE,
    CONSUMER_STORAGE,
    CONSUMER_CLAUDE,
    CONSUMER_PEERS,
    CONSUMER_CALENDAR,
    CONSUMER_UPDATE,
    CONSUMER_I18N,
    CONSUMER_THEME,
    CONSUMER_WINSET,
];

/// 되돌려짐 점검 설정 키 (F-37.2, 03 §4.6 `[v1.2]`).
pub const SETTINGS_DRIFT_WATCH_KEY: &str = "settings_drift_watch";

/// 화면 언어 설정 키 (F-36.1, 03 §4.6 `[v1.2]`).
pub const UI_LANGUAGE_KEY: &str = "ui_language";

/// 화면 테마 설정 키 (F-39.2, 03 §4.6 `[v1.2]`, SPEC-R13 D-8).
pub const UI_THEME_KEY: &str = "ui_theme";

/// IF-08 ack 대조: 소비 모듈이 보고한 값이 저장 값과 같은가. 같은 글자면 맞고, 단 `ui_language` 는 저장 값이 `auto` 일 때 소비 모듈이
/// `auto` 를 푼 실제 언어(`ko`/`en`)로 ack 한다 — 03 §4.6 "`auto` 와 실제 언어가 다른 것은 불일치가 아니다".
/// `ui_theme` 는 실제 테마(`dark`/`light`/`high_contrast`)로 ack 한다 — 저장 값이 `auto` 면 셋 중 무엇이든, 직접 고른 값(`dark`·`light`)은
/// 그 값 또는 Windows 고대비가 이긴 `high_contrast`(CQ-12)가 맞다.
pub fn ack_matches(key: &str, stored: &str, effective: &str) -> bool {
    stored == effective
        || (key == UI_LANGUAGE_KEY && stored == "auto" && matches!(effective, "ko" | "en"))
        || (key == UI_THEME_KEY
            && matches!(effective, "dark" | "light" | "high_contrast")
            && (stored == "auto" || (matches!(stored, "dark" | "light") && effective == "high_contrast")))
}

/// 격리 보관함 위치 설정 키 (F-03.12, F-D5). 저장공간 엔진이 읽고 ack 한다(R3-T3).
pub const QUARANTINE_ROOT_KEY: &str = "quarantine_root";
/// `quarantine_root` 의 기본값 = 빈 문자열 = **아직 고르지 않음**. 03 §4.6 기본값 칸은 "결재 F-D5" 라고만 적는다 —
/// F-D5 는 "다른 고정 드라이브를 사용자가 확인" 이므로 사용자가 고르기 전에는 값이 없다(미리보기가
/// `needs_quarantine_root:true` 로 고르기 화면을 띄움 — MASTERPLAN-R3 D-10). 03 정정 목록 대상.
pub const QUARANTINE_ROOT_UNSET: &str = "";
/// Windows 확장 길이 경로의 최대 길이(UTF-16 단위, `\\?\` 포함) — 공식 문서 "Maximum Path Length Limitation".
pub const QUARANTINE_ROOT_MAX_UTF16: usize = 32_767;

/// 값 검사 실패 사유 (한국어, 값 자체는 넣지 않는다).
pub type ValidateResult = Result<(), &'static str>;

pub struct SettingDef {
    pub key: &'static str,
    pub default: &'static str,
    pub consumer: &'static str,
    /// false = 고정 값 (`config.set` 이 거부한다).
    pub user_settable: bool,
    pub validate: fn(&str) -> ValidateResult,
}

pub const PRESENTATION_APPS_MAX: usize = 64;
pub const PRESENTATION_APP_NAME_MAX: usize = 260;
pub const SAMPLE_INTERVAL_MIN: u32 = 10;
pub const SAMPLE_INTERVAL_MAX: u32 = 3600;
/// F-D2 결재 (2026-11-06) — 바꾸지 않는다.
pub const SELF_MEMORY_LIMIT_MIB: u32 = 100;

pub const DEFS: &[SettingDef] = &[
    SettingDef {
        key: "telemetry_enabled",
        default: "0",
        consumer: CONSUMER_NETWORK_GATE,
        user_settable: false, // 1 로 만드는 기능은 v1 에 없다 (F-00.6). 표시용
        validate: only_zero,
    },
    SettingDef {
        key: "bar_shape",
        default: "pill",
        consumer: CONSUMER_BAR,
        user_settable: true,
        validate: bar_shape,
    },
    // ---- R7 S6 막대를 표시할 모니터 (F-13.1 — 03 §4.6 행 `[R7 S6]`) ----
    SettingDef {
        key: BAR_MONITOR_KEY,
        default: BAR_MONITOR_PRIMARY,
        consumer: CONSUMER_BAR, // 막대가 그 모니터에 배치한 뒤 실제로 쓴 모니터로 ack(없으면 주 모니터 → 불일치 = 적용 대기)
        user_settable: true,
        validate: bar_monitor,
    },
    // ---- R-047 알약 크기·가로 위치 (2026-12-14 — 크롬 탭을 가리지 않게 줄이고 옆으로 옮긴다). 막대 가장자리·가운데를 끌면
    // 놓을 때 한 번 저장하고, 대시보드 [기본 크기·위치로] 가 기본값으로 되돌린다. 띠는 높이만 쓴다. 막대가 다시 배치한 뒤 저장 값 그대로 ack
    // (화면에 맞춘 실제 폭은 모니터·글꼴에 따라 달라 ack 대조에 쓰지 않는다 — 값은 배치 입력이다).
    SettingDef {
        key: BAR_WIDTH_KEY,
        default: "360",
        consumer: CONSUMER_BAR,
        user_settable: true,
        validate: bar_width,
    },
    SettingDef {
        key: BAR_HEIGHT_KEY,
        default: "28",
        consumer: CONSUMER_BAR,
        user_settable: true,
        validate: bar_height,
    },
    SettingDef {
        key: BAR_CENTER_KEY,
        default: "500",
        consumer: CONSUMER_BAR,
        user_settable: true,
        validate: bar_center,
    },
    SettingDef {
        key: "bar_show_disk",
        default: "0",
        consumer: CONSUMER_BAR,
        user_settable: true,
        validate: bool01,
    },
    SettingDef {
        key: "capture_exclude",
        default: "1", // F-D13 결재: 기본 켜짐
        consumer: CONSUMER_BAR,
        user_settable: true,
        validate: bool01,
    },
    SettingDef {
        key: "presentation_mode",
        default: "off",
        consumer: CONSUMER_BAR,
        user_settable: true,
        validate: presentation_mode,
    },
    SettingDef {
        key: "presentation_apps",
        default: "[]",
        consumer: CONSUMER_BAR,
        user_settable: true,
        validate: presentation_apps,
    },
    SettingDef {
        key: "self_memory_limit_mib",
        default: "100",
        consumer: CONSUMER_COLLECTOR,
        user_settable: false, // F-D2 확정 — 바꾸지 않는다
        validate: only_hundred,
    },
    SettingDef {
        key: "sample_interval_sec",
        default: "60", // E1 기간 10
        consumer: CONSUMER_COLLECTOR,
        user_settable: true,
        validate: sample_interval,
    },
    SettingDef {
        key: "protected_extra_json",
        default: "[]",
        consumer: CONSUMER_MODE_ENGINE, // F-18.2 — 사용자가 더한 보호 이름. 내장 목록은 이 키로 뺄 수 없다(코드 상수)
        user_settable: true,
        validate: protected_extra,
    },
    SettingDef {
        key: "optimize_trim_recheck_sec",
        default: "300",
        consumer: CONSUMER_MODE_ENGINE, // F-18.7 — 일괄 최적화 ① 뒤 사용 중 메모리를 다시 재는 시각(초). R2c-T2
        user_settable: true,
        validate: trim_recheck_sec,
    },
    SettingDef {
        key: QUARANTINE_ROOT_KEY,
        default: QUARANTINE_ROOT_UNSET,
        consumer: CONSUMER_STORAGE, // F-03.12 — 격리 보관함 위치. 금지 위치 판정은 저장공간 엔진의 ack 단계(R3-T3)
        user_settable: true,
        validate: quarantine_root,
    },
    // ---- R4 Claude 상태 칩 (MASTERPLAN-R4 D-9 — 이름·기본값 그대로) ----
    SettingDef {
        key: "claude_chip_enabled",
        default: "1",
        consumer: CONSUMER_CLAUDE, // 칩 표시 여부(F-04.1 의 "감지될 때만" 은 별개 — 폴더가 없으면 이 값과 무관하게 부재)
        user_settable: true,
        validate: bool01,
    },
    SettingDef {
        key: "claude_chip_estimate",
        default: "1",
        consumer: CONSUMER_CLAUDE, // F-04.5 "추정" 표시 (E4 판정 전 기본 켬)
        user_settable: true,
        validate: bool01,
    },
    SettingDef {
        key: "claude_done_to_idle_sec",
        default: "10",
        consumer: CONSUMER_CLAUDE, // D-4 `done` → `idle` 까지 초
        user_settable: true,
        validate: claude_done_to_idle_sec,
    },
    SettingDef {
        key: "claude_session_poll_sec",
        default: "5",
        consumer: CONSUMER_CLAUDE, // D-6 세션 폴더 폴링 주기(초), 범위 2~60
        user_settable: true,
        validate: claude_session_poll_sec,
    },
    SettingDef {
        key: "claude_working_stale_min",
        default: "30",
        consumer: CONSUMER_CLAUDE, // D-4 Esc ③ `working` 무신호 → `unknown` 까지 분, 범위 5~240
        user_settable: true,
        validate: claude_working_stale_min,
    },
    SettingDef {
        key: "claude_chip_sound",
        default: "0",
        consumer: CONSUMER_CLAUDE, // F-04.8 소리 — 기본 꺼짐
        user_settable: true,
        validate: bool01,
    },
    // ---- R5 내 기기 (MASTERPLAN-R5 D-1.2 — 03 §4.6 행은 CTO 가 정정 목록으로 반영) ----
    SettingDef {
        key: crate::peers::types::PEER_PORT_KEY,
        // R5-T5 가 정한 기본 번호(근거 = `peers::net::DEFAULT_PEER_PORT` 주석 — IANA 미할당 46337~46997, 49151 이하). 빈 값(미정)도
        // 여전히 받으며 그때 수신기는 같은 번호를 쓴다(`peers::net::base_port`). 시험이 두 값이 같음을 확인한다.
        default: "46410",
        consumer: CONSUMER_PEERS, // 수신 소켓을 연 뒤 ack(`peers::store::ack_peer_port`)
        user_settable: true,
        validate: peer_port,
    },
    SettingDef {
        key: crate::peers::types::PEER_LAN_LISTEN_KEY,
        // 사양 §4.6 제품 결정 "LAN 받기 = 기본 끔"(Tailscale 주소에만 수신 — 방화벽 창 없음·카페 노출 없음). R5-T6b 등록.
        default: crate::peers::types::PEER_LAN_LISTEN_DEFAULT,
        consumer: CONSUMER_PEERS, // 수신기가 실행 상태에 반영한 뒤 ack(`peers::store::ack_lan_listen`)
        user_settable: true,
        validate: bool01,
    },
    // ---- R7 S4 구글 캘린더 읽기 (SPEC-R7 §4.4 — 기본 꺼짐. 주소는 설정 표에 넣지 않는다: keys\calendar.url) ----
    SettingDef {
        key: "calendar_google_enabled",
        default: "0",
        consumer: CONSUMER_CALENDAR, // 작업 스레드에 반영한 뒤 ack(`calendar::ack_enabled`)
        user_settable: true,
        validate: calendar_enabled,
    },
    // ---- R6 S4 업데이트 확인 (SPEC-R6 §4.4 — 기본 1 = F-D7 결재. 0 이면 요청 0. 배포처가 빈 빌드도 요청 0) ----
    SettingDef {
        key: UPDATE_CHECK_ENABLED_KEY,
        default: "1",
        consumer: CONSUMER_UPDATE, // 작업 스레드에 반영한 뒤 ack(`update::ack_enabled`)
        user_settable: true,
        validate: update_enabled,
    },
    // ---- R9-T2 화면 언어 (F-36.1 — 03 §4.6 `[v1.2]` 행 그대로. 막대·패널·대시보드가 새 언어로 다시 그린 뒤 실제 언어로 ack) ----
    SettingDef {
        key: UI_LANGUAGE_KEY,
        default: "auto",
        consumer: CONSUMER_I18N, // `i18n::setting::refresh_current` 가 지금 언어를 바꾼 뒤 `ko`/`en` 으로 ack
        user_settable: true,
        validate: ui_language,
    },
    // ---- R13-T-A2a 화면 테마 (F-39.2 — 03 §4.6 `[v1.2]` 행. 값은 SPEC-R13 D-8 의 셋 — 고대비는 고르는 값이 아니다) ----
    SettingDef {
        key: UI_THEME_KEY,
        default: "dark", // 제품 결정 2026-12-07 "어두운 색 고정 (권장)" — 03 F-39.1 "어두운(기본)". auto 는 사용자가 고를 때만
        consumer: CONSUMER_THEME, // 앱 `app::theme_switch` 가 지금 테마를 정하고 다시 그린 뒤 `dark`/`light`/`high_contrast` 로 ack
        user_settable: true,
        validate: ui_theme,
    },
    // ---- R13 T-C 되돌려짐 점검 (F-37.2 — 03 §4.6 `[v1.2]` 행. 0 이면 점검·알림 0. 앱의 점검 예약에 반영한 뒤 ack) ----
    SettingDef {
        key: SETTINGS_DRIFT_WATCH_KEY,
        default: "1",
        consumer: CONSUMER_WINSET, // 앱 `app::drift` 가 예약에 반영한 뒤 `winset::drift::ack_watch`
        user_settable: true,
        validate: bool01,
    },
];

/// 화면 선택 설정(`ui_language`·`ui_theme`)의 어휘 밖 값 — 화면은 정해진 선택지만 보내므로 이 문구는 잘못 만든 요청에만 보인다.
/// 두 키가 한 문구를 나눠 쓴다(R13 하드코딩 기준선을 늘리지 않음 — 문구 표 이전은 T-B4).
const SCREEN_CHOICE_INVALID: &str = "settings.err.choice";

/// `ui_language` — `auto`/`ko`/`en`.
fn ui_language(v: &str) -> ValidateResult {
    if matches!(v, "auto" | "ko" | "en") { Ok(()) } else { Err(SCREEN_CHOICE_INVALID) }
}

/// `ui_theme` — `auto`/`dark`/`light`(SPEC-R13 D-8 — 03 §4.6 행의 `high_contrast` 는 §9 개정 제안 3 대상).
fn ui_theme(v: &str) -> ValidateResult {
    if crate::ui_theme::UiTheme::parse(v).is_some() { Ok(()) } else { Err(SCREEN_CHOICE_INVALID) }
}

/// 업데이트 확인 설정 키(03 §4.6).
pub const UPDATE_CHECK_ENABLED_KEY: &str = "update_check_enabled";

/// `update_check_enabled` — `0`/`1`.
///
/// 시험 전용 기능 빌드 표시(R6 S4): `test-keys` 가 켜진 빌드는 여기서 표시 문자열을 결과물에 남긴다 — 이 함수는 [`DEFS`] 표에 걸려
/// 늘 링크된다(`calendar_enabled` 와 같은 방식, `tools/check_forbidden_calls.py` 가 release 결과물에서 찾는다).
fn update_enabled(v: &str) -> ValidateResult {
    #[cfg(feature = "test-keys")]
    std::hint::black_box(crate::update::TEST_KEYS_BUILD_MARKER);
    // R9-T1b: `test-winset`(Windows 설정 엔진 가짜 뒷단)도 같은 자리 — `tools/build_release.py` 의 `TEST_MARKERS` 가 찾는다
    #[cfg(feature = "test-winset")]
    std::hint::black_box(crate::winset::TEST_WINSET_BUILD_MARKER);
    // R9-T5: `test-real-hkcu`(실측 실행 파일 전용 기능)도 같은 자리 — `TEST_MARKERS` 가 찾는다
    #[cfg(feature = "test-real-hkcu")]
    std::hint::black_box(crate::winset::TEST_REAL_HKCU_BUILD_MARKER);
    bool01(v)
}

/// `calendar_google_enabled` — `0`/`1`.
///
/// 시험 전용 기능 빌드 표시(R7 S4): `test-calendar` 가 켜진 빌드는 여기서 표시 문자열을 결과물에 남긴다 — 이 함수는 [`DEFS`] 표에
/// 걸려 늘 링크된다(`peer_port` 와 같은 방식, `tools/check_forbidden_calls.py` 가 release 결과물에서 찾는다).
fn calendar_enabled(v: &str) -> ValidateResult {
    #[cfg(feature = "test-calendar")]
    std::hint::black_box(crate::calendar::TEST_CALENDAR_BUILD_MARKER);
    bool01(v)
}

/// `peer_port` — 빈 값(미정) 또는 1024~49151(MASTERPLAN-R5 D-1.2).
///
/// 시험 전용 기능 빌드 표시(R5-T4): `test-vectors`·`test-loopback` 이 켜진 빌드는 여기서 표시 문자열을 결과물에 남긴다. 이 검사
/// 함수는 [`DEFS`] 표에 걸려 있어 운영 결과물에 늘 링크된다(`peers` 모듈은 아직 앱이 부르지 않아 거기 두면 LTO 가 지운다) —
/// `tools/check_forbidden_calls.py` 가 release 결과물에서 이 문자열을 찾는다(R2c `fake-judge` 와 같은 방식).
fn peer_port(v: &str) -> ValidateResult {
    #[cfg(feature = "test-vectors")]
    std::hint::black_box(crate::peers::TEST_VECTORS_BUILD_MARKER);
    #[cfg(feature = "test-loopback")]
    std::hint::black_box(crate::peers::TEST_LOOPBACK_BUILD_MARKER);
    match crate::peers::types::parse_peer_port(v) {
        Ok(_) => Ok(()),
        Err(()) => Err("settings.err.peer_port"),
    }
}

/// `claude_done_to_idle_sec` 범위 — D-9 는 기본값(10)만 정한다. 1초 미만은 완료 표시가 보이지 않고, 5분을 넘기면
/// 다음 입력 전까지 완료가 남아 "끝난 지 오래" 와 구분이 안 된다(R4-T1 에서 정함, CTO 확인 대상).
pub const CLAUDE_DONE_TO_IDLE_MIN_SEC: u32 = 1;
pub const CLAUDE_DONE_TO_IDLE_MAX_SEC: u32 = 300;
/// `claude_session_poll_sec` 범위 (D-9).
pub const CLAUDE_POLL_MIN_SEC: u32 = 2;
pub const CLAUDE_POLL_MAX_SEC: u32 = 60;
/// `claude_working_stale_min` 범위 (D-9).
pub const CLAUDE_STALE_MIN_MIN: u32 = 5;
pub const CLAUDE_STALE_MAX_MIN: u32 = 240;

/// 앞자리 0·부호 없는 10진수가 범위 안인가.
fn uint_in(v: &str, min: u32, max: u32) -> bool {
    let digits_only = !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit());
    digits_only && !(v.len() > 1 && v.starts_with('0')) && v.parse::<u32>().is_ok_and(|n| (min..=max).contains(&n))
}

fn claude_done_to_idle_sec(v: &str) -> ValidateResult {
    if uint_in(v, CLAUDE_DONE_TO_IDLE_MIN_SEC, CLAUDE_DONE_TO_IDLE_MAX_SEC) { Ok(()) } else { Err("settings.err.sec_1_300") }
}

fn claude_session_poll_sec(v: &str) -> ValidateResult {
    if uint_in(v, CLAUDE_POLL_MIN_SEC, CLAUDE_POLL_MAX_SEC) { Ok(()) } else { Err("settings.err.sec_2_60") }
}

fn claude_working_stale_min(v: &str) -> ValidateResult {
    if uint_in(v, CLAUDE_STALE_MIN_MIN, CLAUDE_STALE_MAX_MIN) { Ok(()) } else { Err("settings.err.min_5_240") }
}

/// `quarantine_root` 글자 모양 검사 — 빈 값(미설정) 또는 드라이브 문자 절대 경로(`X:\…`) 또는 볼륨 GUID 경로
/// (`\\?\Volume{8-4-4-4-12}\…`). 거부: 상대 경로·UNC(`\\서버\…`)·장치 경로(`\\.\`)·`/`·`.`·`..` 조각·빈 조각(`\\`)·
/// 드라이브 콜론 밖의 `:`(대체 데이터 스트림)·제어 문자·Win32 이름 금지 문자(`<>"|?*`)·조각 끝 공백·마침표·
/// 32,767 UTF-16 초과. 위치의 옳고 그름(드라이브 루트·`%TEMP%`·클라우드·네트워크·이동식)은 여기서 보지 않는다.
fn quarantine_root(v: &str) -> ValidateResult {
    if v.is_empty() {
        return Ok(());
    }
    if v.encode_utf16().count() > QUARANTINE_ROOT_MAX_UTF16 {
        return Err("settings.err.path_too_long");
    }
    if v.chars().any(|c| c.is_control()) {
        return Err("settings.err.path_control");
    }
    let rest = if let Some(after) = v.strip_prefix("\\\\?\\Volume{") {
        // \\?\Volume{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}\…
        let Some(close) = after.find("}\\") else {
            return Err("settings.err.volume_guid");
        };
        if !is_guid_text(&after[..close]) {
            return Err("settings.err.volume_guid");
        }
        &after[close + 2..]
    } else {
        let b = v.as_bytes();
        if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
            return Err("settings.err.drive_path");
        }
        &v[3..]
    };
    if rest.is_empty() {
        return Ok(()); // 드라이브 루트 자체 — 금지 위치 판정(D-8 "드라이브 루트 직접 금지")은 저장공간 엔진 몫
    }
    let rest = rest.strip_suffix('\\').unwrap_or(rest);
    for seg in rest.split('\\') {
        if seg.is_empty() {
            return Err("settings.err.empty_segment");
        }
        if seg == "." || seg == ".." {
            return Err("settings.err.dot_segment");
        }
        if seg.chars().any(|c| matches!(c, '/' | ':' | '<' | '>' | '"' | '|' | '?' | '*')) {
            return Err("settings.err.bad_char");
        }
        if seg.ends_with(' ') || seg.ends_with('.') {
            return Err("settings.err.trailing_dot");
        }
    }
    Ok(())
}

/// `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` (16진수, 대소문자 무관).
fn is_guid_text(s: &str) -> bool {
    let groups: Vec<&str> = s.split('-').collect();
    groups.len() == 5
        && groups.iter().zip([8usize, 4, 4, 4, 12]).all(|(g, n)| g.len() == n && g.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// `optimize_trim_recheck_sec` 범위 — 03 은 기본값(300)만 정한다. 1분 미만은 "효과가 일시적인지" 를 보기에 너무
/// 짧고, 1시간을 넘기면 그 사이 다른 일이 섞여 의미가 없다(R2c-T2 에서 정함).
pub const TRIM_RECHECK_MIN_SEC: u32 = 60;
pub const TRIM_RECHECK_MAX_SEC: u32 = 3600;

/// 원장 점검의 돌아가며 해시 커서·마지막 순환 시각(R3-D7 O-1, CTO 결정 2026-11-12) — **내부 키**. 사용자 설정이 아니다:
/// [`DEFS`] 에 넣지 않아 설정 목록(`config.list`)·03 §4.6 대조 시험에 나오지 않고, `config.set` 은 고정 키로 거부한다
/// (`user_settable = false`). 쓰는 곳은 저장공간 엔진(`storage::job`) 하나 — 행을 직접 쓴다(ack 이벤트 없음).
/// 값 = `<커서 원장 id>:<마지막 순환 시각 ms>` (둘 다 0 이상 정수). 스키마 변경 없이 기존 `settings` 테이블을 쓴다.
pub const QUARANTINE_CHECK_STATE_KEY: &str = "quarantine_check_state";

/// 시스템 폴더(`%WINDIR%`·Program Files·Program Files (x86)) 합계의 마지막 측정값(R3-D8 · R3-D2, CTO 결정 2026-11-15) —
/// **내부 키**. `rules` 스캔은 이 값이 있으면 그 폴더들을 걷지 않고 이 값을 싣고, 24시간 느린 큐가 따로 다시 잰다. 쓰는 곳은
/// 저장공간 스캔(`storage::scan::system`) 하나. 값 = `v1;<측정 시각 ms>;<경로 열쇠 해시 16진>,<바이트>,<최근 수정 ms>;…`
/// (경로 글자는 넣지 않는다 — 해시만). [`QUARANTINE_CHECK_STATE_KEY`] 와 같은 꼴(스키마 변경 없음, 설정 목록 밖).
pub const STORAGE_SYSTEM_SIZES_KEY: &str = "storage_system_sizes";

/// 업데이트 목록 중 **검증을 통과한 가장 높은 버전**(SPEC-R6 §4.3 `[R-1]` — 옛 목록 되돌리기 방어) — **내부 키**(03 §4.6 행).
/// 사용자 설정이 아니다: [`DEFS`] 에 넣지 않고 `config.set` 은 고정 키로 거부한다. 쓰는 곳은 `update::record` 하나(올리기만).
/// 값 = 빈 값 또는 `x.y.z`(업데이트 버전 모양).
pub const UPDATE_HIGHEST_KEY: &str = "update_highest_verified";

/// 일괄 최적화의 기준 상태(F-18.11, R-048 — 03 §4.6 행) — **내부 키**. 카드의 [지금을 기준으로 저장] 만 쓴다
/// (`modes::engine` 의 `optimize_baseline_save`). 값 = 빈 값(없음) 또는 `modes::optimize::Baseline` 의 JSON.
pub const OPTIMIZE_BASELINE_KEY: &str = "optimize_baseline_json";

/// 내부 키 정의([`def`] 는 찾지만 [`DEFS`] 목록에는 없다 — 시작 때 "모르는 키" 로 보고되지 않게).
pub const INTERNAL_DEFS: &[SettingDef] = &[
    SettingDef {
        key: QUARANTINE_CHECK_STATE_KEY,
        default: "",
        consumer: CONSUMER_STORAGE,
        user_settable: false,
        validate: check_state,
    },
    SettingDef {
        key: STORAGE_SYSTEM_SIZES_KEY,
        default: "",
        consumer: CONSUMER_STORAGE,
        user_settable: false,
        validate: system_sizes,
    },
    SettingDef {
        key: UPDATE_HIGHEST_KEY,
        default: "",
        consumer: CONSUMER_UPDATE,
        user_settable: false,
        validate: highest_version,
    },
    SettingDef {
        key: OPTIMIZE_BASELINE_KEY,
        default: "",
        consumer: CONSUMER_MODE_ENGINE,
        user_settable: false,
        validate: optimize_baseline,
    },
];

pub fn def(key: &str) -> Option<&'static SettingDef> {
    DEFS.iter().chain(INTERNAL_DEFS).find(|d| d.key == key)
}

/// `<u64>:<u64>` 또는 빈 값.
fn check_state(v: &str) -> ValidateResult {
    let ok = v.is_empty()
        || v.split_once(':').is_some_and(|(a, b)| {
            [a, b].iter().all(|s| !s.is_empty() && s.len() <= 20 && s.bytes().all(|c| c.is_ascii_digit()) && s.parse::<u64>().is_ok())
        });
    if ok { Ok(()) } else { Err("settings.err.check_state") }
}

/// 빈 값 또는 `v1;` 로 시작하는 1,024자 이하의 `[0-9a-f;,]` 글자(뜻 해석은 `storage::scan::system::parse` — 여기는 모양만).
fn system_sizes(v: &str) -> ValidateResult {
    let ok = v.is_empty()
        || (v.len() <= 1024
            && v.starts_with("v1;")
            && v[3..].bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c) || c == b';' || c == b','));
    if ok { Ok(()) } else { Err("settings.err.system_sizes") }
}

/// 빈 값 또는 업데이트 버전 모양(`update::Version`).
fn highest_version(v: &str) -> ValidateResult {
    if v.is_empty() || crate::update::Version::parse(v).is_some() { Ok(()) } else { Err("settings.err.update_version") }
}

/// 빈 값(기준 없음) 또는 기준 상태 JSON(엄격한 해석 — 일부만 맞는 값은 없다).
fn optimize_baseline(v: &str) -> ValidateResult {
    if v.is_empty() || crate::modes::optimize::Baseline::parse(v).is_ok() { Ok(()) } else { Err("settings.err.optimize_baseline") }
}

fn only_zero(v: &str) -> ValidateResult {
    if v == "0" { Ok(()) } else { Err("settings.err.only_zero") }
}

fn only_hundred(v: &str) -> ValidateResult {
    if v == "100" { Ok(()) } else { Err("settings.err.only_hundred") }
}

fn bool01(v: &str) -> ValidateResult {
    match v {
        "0" | "1" => Ok(()),
        _ => Err("settings.err.bool01"),
    }
}

/// `bar_shape` — `pill`(알약, 기본) / `strip`(띠 — 화면 위 한 줄을 예약하는 AppBar, F-14.1 `[R7 S6]`).
fn bar_shape(v: &str) -> ValidateResult {
    match v {
        "pill" | "strip" => Ok(()),
        _ => Err("settings.err.bar_shape"),
    }
}

/// 막대를 표시할 모니터 설정 키 (F-13.1 `[R7 S6]`).
pub const BAR_MONITOR_KEY: &str = "bar_monitor";
/// `bar_monitor` 기본값 = 주 모니터.
pub const BAR_MONITOR_PRIMARY: &str = "primary";
/// `\\.\DISPLAY` 뒤 숫자 자릿수 상한 (Windows 의 GDI 장치 이름 — 실제로는 1~2자리).
const BAR_MONITOR_DIGITS_MAX: usize = 3;

/// `bar_monitor` — `primary` 또는 GDI 장치 이름 `\\.\DISPLAY<n>`(n = 1~999, 앞자리 0 없음). 장치 이름은 Windows 가 모니터 연결
/// 순서로 붙이는 번호라 사용자 고유 값(기기 이름·일련번호·경로)이 없다. 그 모니터가 지금 있는지는 막대가 배치할 때 본다(없으면 주 모니터).
fn bar_monitor(v: &str) -> ValidateResult {
    if v == BAR_MONITOR_PRIMARY {
        return Ok(());
    }
    let ok = v.strip_prefix("\\\\.\\DISPLAY").is_some_and(|n| {
        (1..=BAR_MONITOR_DIGITS_MAX).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()) && !n.starts_with('0')
    });
    if ok { Ok(()) } else { Err("settings.err.bar_monitor") }
}

/// 알약 폭 설정 키 (R-047) — DIP(배율 100% 픽셀).
pub const BAR_WIDTH_KEY: &str = "bar_width_dip";
/// 알약·띠 높이 설정 키 (R-047) — DIP. 막대 안 글꼴·점·여백·간격·둥근 모서리가 모두 높이/28 배로 함께 커지고 작아진다.
pub const BAR_HEIGHT_KEY: &str = "bar_height_dip";
/// 알약 가로 위치 설정 키 (R-047) — 막대 가운데가 모니터 폭의 몇 천분율에 있는가.
pub const BAR_CENTER_KEY: &str = "bar_center_permille";
/// 기본값 = R-047 이전 막대(360×28 DIP, 가운데). `DEFS` 의 기본 글자와 같다(시험이 대조).
pub const BAR_WIDTH_DEFAULT_DIP: u32 = 360;
pub const BAR_HEIGHT_DEFAULT_DIP: u32 = 28;
pub const BAR_CENTER_DEFAULT_PERMILLE: u32 = 500;
/// 폭 범위. 아래 80 은 저장 값의 바닥일 뿐이다 — 실제 최소 폭은 막대가 배치할 때 그 높이에서 핵심 내용(메모리·상태·모드)이 잘리지
/// 않는 폭으로 다시 올린다(`bar::layout::min_width_px`). 위 900 은 요청의 "e.g. 900" — 모니터보다 넓어지지는 않는다(배치 때 깎음).
pub const BAR_WIDTH_MIN_DIP: u32 = 80;
pub const BAR_WIDTH_MAX_DIP: u32 = 900;
/// 높이 범위 (R-047 명세 18~40). 18 DIP 에서 본문 글꼴 ≈ 7.7 DIP — 그보다 작으면 읽을 수 없다.
pub const BAR_HEIGHT_MIN_DIP: u32 = 18;
pub const BAR_HEIGHT_MAX_DIP: u32 = 40;
pub const BAR_CENTER_MAX_PERMILLE: u32 = 1000;

/// `bar_width_dip` — 앞자리 0 없는 10진수 80~900.
fn bar_width(v: &str) -> ValidateResult {
    if uint_in(v, BAR_WIDTH_MIN_DIP, BAR_WIDTH_MAX_DIP) { Ok(()) } else { Err("settings.err.bar_width") }
}

/// `bar_height_dip` — 앞자리 0 없는 10진수 18~40.
fn bar_height(v: &str) -> ValidateResult {
    if uint_in(v, BAR_HEIGHT_MIN_DIP, BAR_HEIGHT_MAX_DIP) { Ok(()) } else { Err("settings.err.bar_height") }
}

/// `bar_center_permille` — 앞자리 0 없는 10진수 0~1000.
fn bar_center(v: &str) -> ValidateResult {
    if uint_in(v, 0, BAR_CENTER_MAX_PERMILLE) { Ok(()) } else { Err("settings.err.bar_center") }
}

fn presentation_mode(v: &str) -> ValidateResult {
    match v {
        "off" | "on" | "auto_apps" => Ok(()),
        _ => Err("settings.err.presentation_mode"),
    }
}

/// 프로그램 이름 목록 = JSON 문자열 배열. 이름에는 경로 구분자·제어 문자를 넣을 수 없다.
fn presentation_apps(v: &str) -> ValidateResult {
    let opts = json::ParseOptions { max_depth: 2, max_bytes: 64 * 1024, allow_bom: false };
    let Ok(parsed) = json::parse_with(v, &opts) else {
        return Err("settings.err.json_string_array");
    };
    let Some(items) = parsed.as_array() else {
        return Err("settings.err.json_string_array");
    };
    if items.len() > PRESENTATION_APPS_MAX {
        return Err("settings.err.apps_max");
    }
    for item in items {
        let Some(name) = item.as_str() else {
            return Err("settings.err.item_string");
        };
        if name.is_empty() || name.chars().count() > PRESENTATION_APP_NAME_MAX {
            return Err("settings.err.app_name_len");
        }
        if name.chars().any(|c| c.is_control() || c == '\\' || c == '/') {
            return Err("settings.err.app_name_chars");
        }
    }
    Ok(())
}

/// 사용자 보호 목록 — 판정이 읽는 것과 **같은 함수**([`crate::protect::user_list::parse`])로 검사한다. 검사를
/// 통과하지 못한 값이 DB 에 있으면(손으로 고친 경우) 판정은 모든 대상을 보호한다(fail-closed).
fn protected_extra(v: &str) -> ValidateResult {
    match crate::protect::user_list::parse(v) {
        Ok(_) => Ok(()),
        Err(_) => Err("settings.err.protected_extra"),
    }
}

/// 앞자리 0·부호 없는 10진수, 60~3600.
fn trim_recheck_sec(v: &str) -> ValidateResult {
    let digits_only = !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit());
    if !digits_only || (v.len() > 1 && v.starts_with('0')) {
        return Err("settings.err.int_seconds");
    }
    match v.parse::<u32>() {
        Ok(n) if (TRIM_RECHECK_MIN_SEC..=TRIM_RECHECK_MAX_SEC).contains(&n) => Ok(()),
        _ => Err("settings.err.sec_60_3600"),
    }
}

/// 앞자리 0·부호 없는 10진수, 10~3600.
fn sample_interval(v: &str) -> ValidateResult {
    let digits_only = !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit());
    if !digits_only || (v.len() > 1 && v.starts_with('0')) {
        return Err("settings.err.int_seconds");
    }
    match v.parse::<u32>() {
        Ok(n) if (SAMPLE_INTERVAL_MIN..=SAMPLE_INTERVAL_MAX).contains(&n) => Ok(()),
        _ => Err("settings.err.sec_10_3600"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R7 S6: 띠 모양을 받고, 모니터 값은 `primary` 또는 `\\.\DISPLAY<n>` 만.
    #[test]
    fn bar_shape_and_monitor_values() {
        assert!(bar_shape("pill").is_ok() && bar_shape("strip").is_ok());
        assert!(bar_shape("square").is_err() && bar_shape("Strip").is_err() && bar_shape("").is_err());
        for ok in ["primary", r"\\.\DISPLAY1", r"\\.\DISPLAY2", r"\\.\DISPLAY12", r"\\.\DISPLAY999"] {
            assert!(bar_monitor(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "Primary",
            r"\\.\DISPLAY",
            r"\\.\DISPLAY0",
            r"\\.\DISPLAY01",
            r"\\.\DISPLAY1000",
            r"\\.\DISPLAY1x",
            r"\\?\DISPLAY1",
            r"\.\DISPLAY1",
            "DISPLAY1",
            "1",
        ] {
            assert!(bar_monitor(bad).is_err(), "{bad}");
        }
        let d = def(BAR_MONITOR_KEY).expect("bar_monitor 정의");
        assert_eq!((d.default, d.consumer, d.user_settable), (BAR_MONITOR_PRIMARY, CONSUMER_BAR, true));
    }

    /// R-047: 폭 80~900 · 높이 18~40 · 가로 위치 0~1000, 앞자리 0·부호·소수·공백·빈 값은 거부. 기본 글자 = 기본 상수 = R-047 이전 막대.
    #[test]
    fn bar_size_values() {
        for ok in ["80", "81", "360", "899", "900"] {
            assert!(bar_width(ok).is_ok(), "width {ok}");
        }
        for bad in ["", "79", "0", "901", "1000", "0360", "+360", "-1", "360.0", " 360", "360 ", "36O", "99999999999"] {
            assert!(bar_width(bad).is_err(), "width {bad:?}");
        }
        for ok in ["18", "19", "28", "39", "40"] {
            assert!(bar_height(ok).is_ok(), "height {ok}");
        }
        for bad in ["", "17", "41", "0", "028", "+28", "28.5", "-28", "1e1"] {
            assert!(bar_height(bad).is_err(), "height {bad:?}");
        }
        for ok in ["0", "1", "500", "999", "1000"] {
            assert!(bar_center(ok).is_ok(), "center {ok}");
        }
        for bad in ["", "-1", "1001", "00", "0500", "+500", "50.0", "5e2", "half"] {
            assert!(bar_center(bad).is_err(), "center {bad:?}");
        }
        for (key, want) in [(BAR_WIDTH_KEY, BAR_WIDTH_DEFAULT_DIP), (BAR_HEIGHT_KEY, BAR_HEIGHT_DEFAULT_DIP), (BAR_CENTER_KEY, BAR_CENTER_DEFAULT_PERMILLE)] {
            let d = def(key).expect("정의");
            assert_eq!((d.default, d.consumer, d.user_settable), (want.to_string().as_str(), CONSUMER_BAR, true), "{key}");
            assert!((d.validate)(d.default).is_ok(), "{key} 기본값은 검사를 통과");
        }
        assert_eq!(
            (BAR_WIDTH_DEFAULT_DIP, BAR_HEIGHT_DEFAULT_DIP, BAR_CENTER_DEFAULT_PERMILLE),
            (360, 28, 500),
            "기본 = R-047 이전 막대(360×28 DIP, 가운데)"
        );
        let s = crate::settings::Settings::default();
        assert_eq!(s.bar_size, crate::settings::BarSize { width_dip: 360, height_dip: 28, center_permille: 500 });
        let wild = crate::settings::BarSize { width_dip: 5, height_dip: 99, center_permille: 4000 }.clamped();
        assert_eq!(wild, crate::settings::BarSize { width_dip: 80, height_dip: 40, center_permille: 1000 });
    }
}
