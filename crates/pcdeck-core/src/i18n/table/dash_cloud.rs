//! 대시보드 저장공간 탭의 클라우드(온라인 전용) 카드의 **그려지는 글자** (R13 T-B3 — `ui/dashboard/cloud.js`. 설정 탭의 한 줄 `dash.storage.cloud_none`·`cloud_unknown` 은 `dash_storage.rs`).
//!
//! 키 접두어 `dash.cloud.*`. 영어: '온라인 전용'은 Online-only(파일은 클라우드에 남고 이 PC 의 사본만 비운다는 뜻이 분명하게). 작은따옴표 사용.

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t("dash.cloud.title", "클라우드 (온라인 전용)", "Cloud (online-only)"),
    t(
        "dash.cloud.hint",
        "클라우드에 올라 있는 파일을 이 PC 에서 내려 공간을 비웁니다. 파일은 클라우드에 그대로 남고, '항상 유지'로 정한 파일은 건너뜁니다. 지우거나 옮기지 않습니다.",
        "This frees space by removing the local copy on this PC of files that are stored in the cloud. The files stay in the cloud, and files you set to 'Always keep' are skipped. Nothing is deleted or moved.",
    ),
    t("dash.cloud.actions_title", "이번에 요청한 것", "Requested this time"),
    t("dash.cloud.folder_label", "바꿀 폴더", "Folder to change"),
    t("dash.cloud.folder_hint", "{name} 폴더 안의 경로를 적습니다(기본은 동기화 폴더 전체).", "Enter a path inside the {name} folder (the whole sync folder by default)."),
    t("dash.cloud.preview_btn", "미리보기", "Preview"),
    t("dash.cloud.apply_btn", "온라인 전용으로 바꾸기", "Make online-only"),
    t("dash.cloud.go_btn", "계속", "Continue"),
    t("dash.cloud.confirm_btn", "진행", "Proceed"),
    t("dash.cloud.files_line", "파일 {n}개 · 이 PC 차지 {gb}", "Files: {n} · using {gb} on this PC"),
    t("dash.cloud.pinned_line", "'항상 유지' 파일 {n}개는 건너뜁니다", "Files set to 'Always keep' will be skipped: {n}"),
    t(
        "dash.cloud.measure_hint",
        "실제로 늘어난 공간은 적용 5분 뒤 다시 재어 알려 드립니다. 늘어난 공간이 없으면 '{no_effect}'으로 표시합니다.",
        "The space actually freed is measured again 5 minutes after applying. If no space was freed, it is shown as '{no_effect}'.",
    ),
    t(
        "dash.cloud.experimental_note",
        "실험적으로 지원합니다 — 실행 전에 한 번 더 확인합니다.",
        "Support is experimental — you will be asked to confirm once more before it runs.",
    ),
    t(
        "dash.cloud.unsupported_note",
        "이 클라우드 앱은 지원하지 않아 온라인 전용으로 바꿀 수 없습니다.",
        "This cloud app is not supported, so it cannot be made online-only.",
    ),
    t("dash.cloud.not_under_root", "이 경로는 {name} 폴더 안이 아닙니다 — 동기화 폴더 안의 경로를 적어 주세요.", "This path is not inside the {name} folder — enter a path inside the sync folder."),
    t("dash.cloud.preview_failed", "미리보기를 만들지 못했습니다 — {why}", "Could not create the preview — {why}"),
    t("dash.cloud.apply_failed", "적용하지 못했습니다 — {why}", "Could not apply it — {why}"),
    t("dash.cloud.apply_retry", " 다시 [미리보기] 를 눌러 주세요.", " Click [Preview] again."),
    t(
        "dash.cloud.requested",
        "온라인 전용으로 바꾸기를 요청했습니다. 실제로 늘어난 공간은 5분 뒤 다시 재어 아래에 알려 드립니다.",
        "The online-only change was requested. The space actually freed is measured again after 5 minutes and shown below.",
    ),
    t("dash.cloud.confirm_title", "온라인 전용으로 바꿀까요?", "Make these files online-only?"),
    t(
        "dash.cloud.confirm_body",
        "파일은 클라우드에 그대로 남고, 이 PC 에서는 필요할 때 다시 내려받습니다. 실제로 늘어난 공간은 5분 뒤 다시 재어 알려 드립니다.",
        "The files stay in the cloud, and this PC downloads them again when needed. The space actually freed is measured again after 5 minutes.",
    ),
    t(
        "dash.cloud.confirm_experimental",
        "이 클라우드 앱은 실험적으로 지원합니다 — 다음 단계에서 한 번 더 확인합니다.",
        "Support for this cloud app is experimental — you will be asked to confirm once more in the next step.",
    ),
    t("dash.cloud.experimental_title", "실험적 클라우드 — 한 번 더 확인", "Experimental cloud app — confirm once more"),
    t(
        "dash.cloud.experimental_body",
        "{name} 은(는) 아직 실험적으로 지원합니다. 효과는 보장되지 않으며 {changing}. 그래도 진행하시겠습니까?",
        "{name} is still supported experimentally. The result is not guaranteed, and {changing}. Do you want to proceed anyway?",
    ),
    // ---- 이번에 요청한 것 한 줄 ----
    t("dash.cloud.act_verified", "{name} {when} 요청 — 실제로 늘어난 공간 {gb} (재어서 확인)", "{name} · requested {when} — space actually freed: {gb} (measured)"),
    t("dash.cloud.act_no_effect", "{name} {when} 요청 — {effect}", "{name} · requested {when} — {effect}"),
    t("dash.cloud.act_partial", "{name} {when} 요청 — 일부만 적용됨, 늘어난 공간 {gb}", "{name} · requested {when} — only partly applied, space freed: {gb}"),
    t("dash.cloud.act_failed", "{name} {when} 요청 — 효과를 재지 못했습니다", "{name} · requested {when} — the effect could not be measured"),
    t(
        "dash.cloud.act_waiting",
        "{name} {when} 요청 — 5분 뒤 실제로 늘어난 공간을 재어 알려 드립니다",
        "{name} · requested {when} — the space actually freed will be measured after 5 minutes",
    ),
];
