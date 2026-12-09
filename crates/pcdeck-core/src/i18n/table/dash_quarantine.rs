//! 대시보드 격리 보관함 목록·[보관함 비우기]·원장 사전의 **그려지는 글자** (R13 T-B3 — `ui/dashboard/quarantine*.js` 와 옛 `storage-text.js` 의 원장 사전. 표 머리글·단추는 `dash_storage.rs`).
//!
//! 키 접두어 `dash.quarantine.*`: `state.*` = 원장 상태, `note.*` = 원장 메모, `check.*` = 점검 건수 이름. 영어: 영구 삭제·복원 문구는 약하게 쓰지 않는다(F-36.5).
//! `purge_phrase` 는 사용자가 직접 입력하는 확인 문구다 — 한국어 열은 본체 상수(`PURGE_CONFIRM_TEXT`)와 같아야 하고, 본체가 받는 값은 화면이 본체 응답의
//! `confirm_text`(없으면 `confirm_text_ko`)로 보낸다(영어 문구를 입력해도 본체 상수가 간다 — 본체가 두 언어를 받게 되면 T-B4 에서 바꾼다).

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t("dash.quarantine.detached", "보관함 드라이브가 분리되어 있습니다 — 연결하면 복원할 수 있습니다", "The vault drive is disconnected — reconnect it to restore"),
    t("dash.quarantine.purge_phrase", "영구 삭제", "Permanent deletion"),
    t("dash.quarantine.purge_warn", "영구 삭제하면 되돌릴 수 없습니다", "Permanent deletion cannot be undone"),
    // ---- 원장 상태 (quarantine_ledger.state) ----
    t("dash.quarantine.state.moving", "이동 중(또는 중단됨)", "Moving (or interrupted)"),
    t("dash.quarantine.state.verified", "사본 확인됨", "Copy verified"),
    t("dash.quarantine.state.source_removed", "보관 중", "Kept in the vault"),
    t("dash.quarantine.state.restored", "복원됨", "Restored"),
    t("dash.quarantine.state.purged", "영구 삭제됨", "Permanently deleted"),
    t("dash.quarantine.state.failed", "실패", "Failed"),
    // ---- 원장 메모 (note) ----
    t("dash.quarantine.note.interrupted_before_move", "이동하기 전에 멈췄습니다. 원본은 그대로 있습니다.", "It stopped before the move. The original is untouched."),
    t("dash.quarantine.note.move_failed", "이동하지 못했습니다. 원본은 그대로 있습니다.", "The move failed. The original is untouched."),
    t(
        "dash.quarantine.note.partial_copy",
        "불완전한 사본이 보관함에 남아 있습니다. 원본은 그대로 있습니다.",
        "An incomplete copy is left in the vault. The original is untouched.",
    ),
    t(
        "dash.quarantine.note.copy_failed",
        "복사가 중간에 멈췄습니다. 보관함에는 불완전한 사본이 남아 있고 원본은 그대로 있습니다.",
        "Copying stopped partway. An incomplete copy is left in the vault and the original is untouched.",
    ),
    t("dash.quarantine.note.hash_mismatch", "보관함 사본의 내용이 기록과 다릅니다.", "The content of the copy in the vault differs from the record."),
    t(
        "dash.quarantine.note.source_remove_partial",
        "원본 일부가 남아 있습니다 — [복원] 으로 되돌릴 수 있습니다.",
        "Part of the original is still there — you can undo it with [Restore].",
    ),
    t(
        "dash.quarantine.note.source_changed",
        "보관 뒤 원본 내용이 바뀌어 원본을 지우지 않았습니다.",
        "The original changed after it was kept, so the original was not deleted.",
    ),
    t("dash.quarantine.note.moved_object_changed", "보관함에 들어간 것이 원래 항목과 다릅니다.", "What went into the vault differs from the original item."),
    t("dash.quarantine.note.restore_partial", "복원이 끝나지 못했습니다.", "The restore did not finish."),
    t(
        "dash.quarantine.note.vault_copy_left",
        "복원은 끝났지만 보관함에 사본 일부가 남아 있습니다.",
        "The restore finished, but part of the copy is left in the vault.",
    ),
    t("dash.quarantine.note.purge_partial", "영구 삭제가 끝나지 못했습니다. 다시 비울 수 있습니다.", "The permanent deletion did not finish. You can empty it again."),
    t(
        "dash.quarantine.note.partial_copy_purged",
        "불완전한 사본을 비웠습니다. 원본은 처음부터 그대로입니다.",
        "The incomplete copy was emptied. The original has been untouched all along.",
    ),
    t(
        "dash.quarantine.note.unresolved",
        "원본과 보관본을 모두 찾지 못했습니다. 자동으로 고치거나 지우지 않았습니다.",
        "Neither the original nor the kept copy could be found. Nothing was fixed or deleted automatically.",
    ),
    // ---- 점검 결과 (quarantine.check) ----
    t("dash.quarantine.check.missing_file", "보관함 파일 없음", "Vault file missing"),
    t("dash.quarantine.check.missing_ledger", "장부 없는 항목", "Item without a ledger entry"),
    t("dash.quarantine.check.hash_mismatch", "내용이 다름", "Content differs"),
    t("dash.quarantine.check_part", "{label} {n}개", "{label}: {n}"),
    t("dash.quarantine.check_ok", "점검했습니다 — 어긋난 것이 없습니다", "Checked — nothing is out of place"),
    t(
        "dash.quarantine.check_bad",
        "원장 불일치 {n}건 — {parts}. 자동으로 고치거나 지우지 않았습니다",
        "Ledger mismatches: {n} — {parts}. Nothing was fixed or deleted automatically",
    ),
    // ---- 목록 (quarantine.js) ----
    t("dash.quarantine.sel_summary", "선택 {n}개 · {gb}", "Selected: {n} · {gb}"),
    t("dash.quarantine.badge_candidate", "영구 삭제 후보", "Permanent-deletion candidate"),
    t("dash.quarantine.badge_detached", "분리됨", "Disconnected"),
    t("dash.quarantine.badge_mismatch", "원장 불일치", "Ledger mismatch"),
    t("dash.quarantine.restored_at", "복원한 위치: ", "Restored to: "),
    t("dash.quarantine.restore", "복원", "Restore"),
    t("dash.quarantine.restore_aria", "복원: {path}", "Restore: {path}"),
    t("dash.quarantine.clean_copy", "이 사본 정리", "Clean up this copy"),
    t("dash.quarantine.clean_copy_aria", "불완전한 사본 정리: {path}", "Clean up the incomplete copy: {path}"),
    t("dash.quarantine.pick_aria", "영구 삭제 선택: {path}", "Select for permanent deletion: {path}"),
    t("dash.quarantine.empty", "격리 보관함이 비어 있습니다.", "The quarantine vault is empty."),
    t("dash.quarantine.detached_count", "{note} (항목 {n}개)", "{note} (items: {n})"),
    t(
        "dash.quarantine.mismatch_count",
        "원장 불일치 {n}건 — 자동으로 고치거나 지우지 않습니다. 아래 표에서 항목마다 상세를 확인하세요.",
        "Ledger mismatches: {n} — nothing is fixed or deleted automatically. Check the details of each item in the table below.",
    ),
    t("dash.quarantine.list_failed", "격리 보관함 목록을 읽지 못했습니다 — {why}", "Could not read the quarantine vault list — {why}"),
    t("dash.quarantine.more_failed", "목록을 더 읽지 못했습니다 — {why}", "Could not read more of the list — {why}"),
    t(
        "dash.quarantine.root_unset",
        "보관함 위치: 아직 고르지 않았습니다 (처음 격리할 때 고릅니다)",
        "Vault location: not chosen yet (you choose it the first time you quarantine something)",
    ),
    t("dash.quarantine.root_line", "보관함 위치: {path}", "Vault location: {path}"),
    t("dash.quarantine.restoring", "복원하는 중…", "Restoring…"),
    t(
        "dash.quarantine.restored_renamed",
        "원래 자리에 이미 있어 덮어쓰지 않고 다른 이름으로 복원했습니다: {path}",
        "Something already exists in the original location, so it was restored under a different name without overwriting: {path}",
    ),
    t("dash.quarantine.restored_ok", "원래 자리로 복원했습니다", "Restored to the original location"),
    t(
        "dash.quarantine.restore_slow",
        "복원이 오래 걸리고 있습니다 — 끝나면 목록에 반영됩니다",
        "The restore is taking a while — the list updates when it finishes",
    ),
    t("dash.quarantine.restore_failed", "복원하지 못했습니다 — {why}", "Could not restore — {why}"),
    t("dash.quarantine.checking", "보관함을 점검하는 중…", "Checking the vault…"),
    t("dash.quarantine.check_failed", "점검하지 못했습니다 — {why}", "Could not check — {why}"),
    // ---- 보관함 비우기 (quarantine-purge.js) ----
    t("dash.quarantine.purging", "영구 삭제하는 중…", "Permanently deleting…"),
    t("dash.quarantine.purged", "영구 삭제했습니다", "Permanently deleted"),
    t("dash.quarantine.purged_n", "영구 삭제했습니다 — {n}개", "Permanently deleted — {n}"),
    t(
        "dash.quarantine.purge_slow",
        "영구 삭제가 오래 걸리고 있습니다 — 끝나면 목록에 반영됩니다",
        "The permanent deletion is taking a while — the list updates when it finishes",
    ),
    t("dash.quarantine.purge_failed", "영구 삭제하지 못했습니다 — {why}", "Could not permanently delete — {why}"),
    t("dash.quarantine.purge_failed_retry", " 다시 [보관함 비우기] 를 눌러 주세요.", " Click [Empty the vault…] again."),
    t("dash.quarantine.purge_cant", "비울 수 없습니다 — {why}", "Cannot empty the vault — {why}"),
    t(
        "dash.quarantine.purge_warn_line",
        "{warn} — 보관함에서 지우면 복원할 방법이 없습니다.",
        "{warn} — once it is deleted from the vault there is no way to restore it.",
    ),
    t("dash.quarantine.purge_items", "항목 {n}개", "Items: {n}"),
    t("dash.quarantine.purge_bytes", "총 용량 {gb}", "Total size: {gb}"),
    t("dash.quarantine.purge_more", "… 외 {n}개", "… and {n} more"),
    t(
        "dash.quarantine.purge_help",
        "진행하려면 아래 칸에 '{phrase}' 을(를) 그대로 입력하세요.",
        "To continue, type '{phrase}' exactly as shown in the box below.",
    ),
    t("dash.quarantine.purge_input", "확인 문구", "Confirmation phrase"),
    t("dash.quarantine.purge_title", "보관함 비우기 — 영구 삭제", "Empty the vault — permanent deletion"),
];
