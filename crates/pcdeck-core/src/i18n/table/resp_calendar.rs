//! 코어 응답·오류의 구체 문구 — 일정(구글 캘린더 주소·상태 줄, R7 S4) (R13 T-A1a — D-2 `message` 틀의 첫 적용 경로, T-B4a 상태 줄·사유).
//!
//! 한국어는 03 `[R7 S4]` 의 문구 그대로다(`tests/calendar_doc_strings.rs` 가 03 원문과 대조, `tests/ipc_error_message.rs` 가 거부 문구 대조).
//! 영어 "secret address in iCal format" 은 구글 캘린더 설정 화면의 항목 이름을 따른다. 단추 이름은 `dash.calendar.*` 의 영어와 같다.

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t(
        "calendar.address_rejected",
        "구글 캘린더의 iCal 비공개 주소만 넣을 수 있습니다",
        "Only a Google Calendar secret address in iCal format can be entered",
    ),
    // 읽기 실패 사유(`calendar::fetch::reason_key`)
    t(
        "calendar.reason.gone",
        "주소가 더 이상 맞지 않습니다 — 구글 캘린더에서 주소를 다시 복사하세요",
        "The address no longer works — copy the address from Google Calendar again",
    ),
    t("calendar.reason.too_large", "일정 파일이 너무 큽니다", "The calendar file is too large"),
    t("calendar.reason.connect", "구글 캘린더에 연결하지 못했습니다", "Could not connect to Google Calendar"),
    t("calendar.untitled", "제목 없음", "Untitled"),
    // 상태 줄(`calendar::service::text`)
    t("calendar.status.off", "꺼짐", "Off"),
    t("calendar.status.no_address", "주소가 없습니다", "No address"),
    t(
        "calendar.status.unreadable",
        "저장된 주소를 읽을 수 없습니다 — 주소를 다시 붙여 넣으세요",
        "The saved address cannot be read — paste the address again",
    ),
    t("calendar.status.checking", "확인 중", "Checking"),
    t("calendar.status.not_calendar", "일정 파일을 읽을 수 없습니다", "The calendar file cannot be read"),
    t("calendar.status.truncated", "일정이 많아 일부만 읽었습니다", "Too many events — only some were read"),
    t("calendar.status.saved", "저장됨", "Saved"),
    t(
        "calendar.status.interrupted",
        "지난번 일정 읽기가 끝나지 않았습니다 — [지금 새로 고침]을 누르면 다시 시도합니다",
        "The last calendar read did not finish — press [Refresh now] to try again",
    ),
    t(
        "calendar.status.clear_failed",
        "주소를 지우지 못했습니다 — [지우기]를 다시 누르세요",
        "Could not clear the address — press [Clear] again",
    ),
    t(
        "calendar.status.connected",
        "연결됨 · 마지막 확인 {minutes_ago}분 전 · 오늘 일정 {today}개",
        "Connected · last checked {minutes_ago} min ago · {today} events today",
    ),
    t(
        "calendar.status.failed",
        "확인하지 못했습니다 — {reason} · 다음 시도 {next_min}분 뒤",
        "Could not check — {reason} · next try in {next_min} min",
    ),
    t("calendar.status.unsupported", "해석하지 못한 반복 일정 {n}개", "{n} repeating events could not be read"),
    t("calendar.status.unparsed", "해석하지 못한 일정 {n}개", "{n} events could not be read"),
];
