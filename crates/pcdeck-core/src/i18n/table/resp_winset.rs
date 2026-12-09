//! 코어 응답·오류의 구체 문구 — Windows 설정 변경 엔진(R9 — 미리보기·적용·되돌리기 요청 검사) (R13 T-B4a, `winset::engine`·`ipc::winset`).
//!
//! 대부분 화면 결함일 때만 보이는 요청 검사 문구다. 한국어는 옮기기 전 코어 글자 그대로다. 항목·방향·경고 문구는 `winset.rs`·`winset_items.rs`.

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t("winset.err.same_item_twice", "같은 항목을 두 번 고름", "The same item was picked twice"),
    t("winset.err.not_preview_risk", "미리보기의 위험 항목이 아님", "Not a high-risk item of the preview"),
    t("winset.err.revert_keys_mismatch", "되돌릴 때 확인해야 하는 위험 항목과 keys 가 다름", "keys differ from the high-risk items that must be confirmed to revert"),
    t("winset.err.nothing_to_revert", "되돌릴 수 있는 행이 없음", "No rows can be reverted"),
    t("winset.err.not_in_catalog", "카탈로그에 없는 항목", "Item not in the catalog"),
    t("winset.err.not_risk_direction", "위험 방향이 아닌 항목", "Item is not in a high-risk direction"),
    t("winset.err.no_risk_to_confirm", "확인할 위험 항목 없음", "No high-risk items to confirm"),
    t("winset.err.pick_count", "선택한 항목 수가 범위 밖", "The number of picked items is out of range"),
    t("winset.err.dropped_not_requested", "뺀 위험 항목이 요청의 위험 항목이 아님", "The dropped high-risk item is not one of the requested high-risk items"),
    t("winset.err.no_such_direction", "그 항목에 없는 방향", "That item has no such direction"),
    t("winset.err.value_not_allowed", "허용 밖 값", "Value not allowed"),
    t("winset.err.revert_count", "되돌릴 행 수가 범위 밖", "The number of rows to revert is out of range"),
    t("winset.err.same_row_twice", "같은 행을 두 번 고름", "The same row was picked twice"),
    t("winset.err.not_revertible", "되돌릴 수 없는 항목", "Item cannot be reverted"),
    t("winset.err.before_unread", "전 값을 읽지 못한 행", "Row whose previous value could not be read"),
    t("winset.err.not_revert_failed", "되돌리기 실패 상태가 아님", "Not in the revert-failed state"),
    t("winset.err.not_drift_row", "원래대로 돌아간 설정 목록에 없는 행", "Not in the list of settings that changed back"),
];
