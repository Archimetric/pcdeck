//! 코어 응답·오류의 구체 문구 — 기록 카드(CSV 내보내기, R7 S7)·요약 내보내기(R6 S2) (R13 T-B4a, `history`·`summary`·`ipc::history`·`ipc::summary`).
//!
//! 한국어는 03 `[R7 S7]`·`[R6 S2 화면]` 원문 그대로다(`tests/summary_export.rs`·`tests/history_*.rs` 가 03 과 대조). 코어 모듈의 옛 상수
//! (`ipc::history::text::UNAVAILABLE` 등)는 이 줄의 `.ko` 를 가리킨다 — 앱 크레이트가 아직 한국어 상수로 쓰기 때문이다(T-B4b 에서 키로).
//! 이름 붙은 상수는 아래 `ENTRIES` 에 모두 들어 있어야 한다(`tests/i18n_groups.rs` 가 `t(` 호출 수로 확인).

use crate::i18n::text::{Text, t};

// 기록 CSV 내보내기(03 [R7 S7])
pub const INSIDE_DATA_FOLDER: Text = t("history.export.inside_data_folder", "pcdeck 데이터 폴더 안에는 저장할 수 없습니다", "Cannot save inside the pcdeck data folder");
pub const WRITE_FAILED: Text = t("history.export.write_failed", "파일을 저장하지 못했습니다", "Could not save the file");
pub const READ_FAILED: Text = t("history.read_failed", "기록을 읽지 못했습니다", "Could not read the history");
pub const UNAVAILABLE: Text = t("history.unavailable", "이 실행에서는 기록을 읽을 수 없습니다", "History cannot be read in this run");
pub const DIALOG_BUSY: Text = t("history.dialog_busy", "이미 저장 위치를 고르는 중입니다", "A save location is already being chosen");
pub const FILE_NAME: Text = t("history.export.file_name", "pcdeck-기록-{date}-{range}.csv", "pcdeck-history-{date}-{range}.csv");
pub const MASKED_MODE_NAME: Text = t("history.masked_mode_name", "모드", "Mode");
// 요약 내보내기(03 [R6 S2 화면])
pub const ALIAS_RULE: Text = t(
    "summary.alias_rule",
    "별칭은 글자·숫자·-·_·공백만 쓸 수 있고 1~24자여야 합니다",
    "An alias can use only letters, numbers, -, _ and spaces, and must be 1 to 24 characters",
);
pub const SUMMARY_UNAVAILABLE: Text = t("summary.unavailable", "이 실행에서는 요약을 만들 수 없습니다", "A summary cannot be made in this run");
pub const SUMMARY_READ_FAILED: Text = t("summary.read_failed", "요약을 만들지 못했습니다", "Could not make the summary");
pub const TOKEN_GONE: Text = t(
    "summary.token_gone",
    "미리보기가 만료되었거나 이미 사용했습니다. 내용을 다시 확인해 주세요",
    "The preview has expired or was already used. Please check the contents again",
);
pub const DIALOG_TITLE: Text = t("summary.dialog_title", "요약 파일 저장", "Save summary file");
pub const FILTER_NAME: Text = t("summary.filter_name", "JSON 파일 (*.json)", "JSON file (*.json)");

pub const ENTRIES: &[Text] = &[
    INSIDE_DATA_FOLDER,
    WRITE_FAILED,
    READ_FAILED,
    UNAVAILABLE,
    DIALOG_BUSY,
    FILE_NAME,
    MASKED_MODE_NAME,
    ALIAS_RULE,
    SUMMARY_UNAVAILABLE,
    SUMMARY_READ_FAILED,
    TOKEN_GONE,
    DIALOG_TITLE,
    FILTER_NAME,
];
