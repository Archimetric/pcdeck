//! 코어 응답·오류의 구체 문구 — 설정 값 검사(IF-08 `config.set` 거부 이유) (R13 T-B4a, `settings::defs`·`settings::store`).
//!
//! 한국어는 옮기기 전 코어 글자 그대로다. 예외: 금지 문자 목록의 큰따옴표는 문구 표가 큰따옴표를 받지 않아(check_text_keys 4b) 낱말
//! "큰따옴표"로, 역슬래시가 든 예(경로·장치 이름)는 말로 바꿨다 — 문구 표 응답(`i18n.table`)이 역슬래시를 싣지 않게(`tests/winset_ipc.rs` 위치 문자열 검사).

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t("settings.unknown_key", "알 수 없는 설정 키입니다", "Unknown setting key"),
    t("settings.read_only", "이 설정은 바꿀 수 없습니다", "This setting cannot be changed"),
    t("settings.not_consumer", "이 설정의 소비 모듈이 아닙니다", "Not the consumer module of this setting"),
    t("settings.err.choice", "고를 수 있는 값이 아닙니다", "Not one of the values that can be chosen"),
    t("settings.err.peer_port", "빈 값(기본) 또는 1024 ~ 49151 이어야 합니다", "Must be empty (default) or 1024 to 49151"),
    t("settings.err.sec_1_300", "1 ~ 300 초여야 합니다", "Must be 1 to 300 seconds"),
    t("settings.err.sec_2_60", "2 ~ 60 초여야 합니다", "Must be 2 to 60 seconds"),
    t("settings.err.min_5_240", "5 ~ 240 분이어야 합니다", "Must be 5 to 240 minutes"),
    t("settings.err.path_too_long", "경로가 너무 깁니다", "The path is too long"),
    t("settings.err.path_control", "경로에 제어 문자를 넣을 수 없습니다", "The path cannot contain control characters"),
    t("settings.err.volume_guid", "볼륨 GUID 경로 모양이 아닙니다", "Not a volume GUID path"),
    t("settings.err.drive_path", "드라이브 문자로 시작하는 절대 경로(예: D 드라이브의 pcdeck-quarantine 폴더)여야 합니다", "Must be an absolute path starting with a drive letter (for example the pcdeck-quarantine folder on drive D)"),
    t("settings.err.empty_segment", "경로에 빈 조각(구분자가 두 번 이어짐)이 있습니다", "The path has an empty part (two separators in a row)"),
    t("settings.err.dot_segment", "경로에 . 이나 .. 를 넣을 수 없습니다", "The path cannot contain . or .."),
    t("settings.err.bad_char", "경로에 쓸 수 없는 문자(/ : < > 큰따옴표 | ? *)가 있습니다", "The path has characters that cannot be used (/ : < > double quote | ? *)"),
    t("settings.err.trailing_dot", "폴더 이름은 공백이나 마침표로 끝날 수 없습니다", "A folder name cannot end with a space or a period"),
    t("settings.err.check_state", "내부 점검 상태 값 모양이 아닙니다", "Not a valid internal check state value"),
    t("settings.err.system_sizes", "내부 시스템 폴더 크기 값 모양이 아닙니다", "Not a valid internal system folder size value"),
    t("settings.err.optimize_baseline", "내부 기준 상태 값 모양이 아닙니다", "Not a valid internal baseline value"),
    t("settings.err.update_version", "내부 업데이트 버전 값 모양이 아닙니다", "Not a valid internal update version value"),
    t("settings.err.only_zero", "이 값은 0 만 허용됩니다", "Only 0 is allowed for this value"),
    t("settings.err.only_hundred", "상주 메모리 상한은 100 MiB 로 고정입니다(F-D2)", "The resident memory limit is fixed at 100 MiB (F-D2)"),
    t("settings.err.bool01", "0 또는 1 이어야 합니다", "Must be 0 or 1"),
    t("settings.err.bar_shape", "pill 또는 strip 이어야 합니다", "Must be pill or strip"),
    t("settings.err.bar_monitor", "primary 또는 DISPLAY 장치 번호여야 합니다", "Must be primary or a DISPLAY device number"),
    t("settings.err.bar_width", "막대 폭은 80 ~ 900 이어야 합니다", "The bar width must be 80 to 900"),
    t("settings.err.bar_height", "막대 높이는 18 ~ 40 이어야 합니다", "The bar height must be 18 to 40"),
    t("settings.err.bar_center", "막대 가로 위치는 0 ~ 1000 이어야 합니다", "The bar position must be 0 to 1000"),
    t("settings.err.presentation_mode", "off, on, auto_apps 중 하나여야 합니다", "Must be one of off, on, auto_apps"),
    t("settings.err.json_string_array", "JSON 문자열 배열이어야 합니다", "Must be a JSON array of strings"),
    t("settings.err.apps_max", "프로그램은 64개까지 넣을 수 있습니다", "Up to 64 apps can be added"),
    t("settings.err.item_string", "목록의 항목은 문자열이어야 합니다", "Each item in the list must be a string"),
    t("settings.err.app_name_len", "프로그램 이름은 1~260 글자여야 합니다", "An app name must be 1 to 260 characters"),
    t("settings.err.app_name_chars", "프로그램 이름에는 경로·제어 문자를 넣을 수 없습니다", "An app name cannot contain path or control characters"),
    t("settings.err.protected_extra", "실행 파일 이름(경로 없이, 1~260 글자) 200개까지의 JSON 문자열 배열이어야 합니다", "Must be a JSON array of up to 200 executable names (no path, 1 to 260 characters)"),
    t("settings.err.int_seconds", "초 단위 정수여야 합니다", "Must be a whole number of seconds"),
    t("settings.err.sec_60_3600", "60 ~ 3600 초여야 합니다", "Must be 60 to 3600 seconds"),
    t("settings.err.sec_10_3600", "10 ~ 3600 초여야 합니다", "Must be 10 to 3600 seconds"),
];
