//! 대시보드 "저장공간" 탭(스캔·결과·미리보기·격리 보관함)의 **`index.html` 고정 글자** (R13 T-B2 — 정적 글자 노드만. 화면 파일 `storage*.js`·`quarantine*.js`·`cloud.js` 의
//! 바뀌는 글자와 `storage-text.js` 는 T-B3 가 이 파일에 이어서 채운다).
//!
//! 키 접두어: `dash.storage.*`(스캔·분류·항목·미리보기·결과) · `dash.quarantine.*`(격리 보관함 표·단추). 영어: 지우기·되돌리기 문구는 영어가 약하게 쓰지 않는다(F-36.5) —
//! "영구 삭제" 는 Permanent deletion 그대로.

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t("dash.storage.trend_title", "디스크 여유 (시스템 드라이브)", "Free disk space (system drive)"),
    t(
        "dash.storage.trend_hint",
        "최근 7일 동안 시스템 드라이브의 여유 공간이 얼마나 줄거나 늘었는지입니다.",
        "How much the free space on the system drive shrank or grew over the last 7 days.",
    ),
    t("dash.storage.scan_title", "스캔", "Scan"),
    t(
        "dash.storage.scan_hint",
        "스캔은 파일 이름 · 크기 · 수정 시각만 살펴보고 아무것도 바꾸지 않습니다. 언제든 취소할 수 있습니다. 기본 [스캔] 은 정해진 위치(임시 폴더 · 알려진 캐시 · 클라우드 폴더)만 훑습니다.",
        "A scan only looks at file names, sizes, and modified times and changes nothing. You can cancel at any time. The default [Scan] only goes through fixed locations (temporary folders, known caches, and cloud folders).",
    ),
    t("dash.storage.scan_btn", "스캔", "Scan"),
    t("dash.storage.scan_large_btn", "큰 폴더·파일 찾기", "Find large folders and files"),
    t("dash.storage.scan_folder_btn", "폴더 고르기", "Choose a folder"),
    t(
        "dash.storage.scan_large_hint",
        "[큰 폴더·파일 찾기] 는 내 사용자 폴더 아래의 큰 폴더와 파일을 찾습니다. 몇 분 걸릴 수 있습니다.",
        "[Find large folders and files] looks for large folders and files under your user folder. It can take a few minutes.",
    ),
    t("dash.storage.folder_label", "스캔할 폴더", "Folder to scan"),
    t("dash.storage.folder_placeholder", "탐색기 주소창에서 복사해 붙여넣기", "Copy it from the File Explorer address bar and paste it here"),
    t("dash.storage.folder_go", "이 폴더 스캔", "Scan this folder"),
    t(
        "dash.storage.folder_hint",
        "[폴더 고르기] 는 스캔할 폴더의 경로를 직접 적습니다. 네트워크 드라이브와 링크(정션)는 스캔할 수 없습니다.",
        "[Choose a folder] lets you type the path of the folder to scan. Network drives and links (junctions) cannot be scanned.",
    ),
    t("dash.storage.result_title", "스캔 결과", "Scan results"),
    t("dash.storage.cat_col_category", "분류", "Category"),
    t("dash.storage.cat_col_items", "항목", "Items"),
    t("dash.storage.cat_col_size", "크기", "Size"),
    t("dash.storage.cat_col_desc", "설명", "Description"),
    t(
        "dash.storage.cat_hint",
        "분류 이름을 누르면 그 분류의 항목만 봅니다. 미리 체크된 것은 프로그램이 다시 만드는 재생성물(바로 삭제)과 확인된 클라우드의 온라인 전용 후보뿐이고, 나머지는 직접 골라야 합니다.",
        "Click a category name to see only the items in that category. Only items an app recreates by itself (deleted right away) and confirmed online-only cloud candidates are pre-checked; you must choose everything else yourself.",
    ),
    t("dash.storage.rule_cat_label", "이 폴더의 종류", "Type of this folder"),
    t("dash.storage.rule_save", "이 폴더를 규칙으로 저장", "Save this folder as a rule"),
    t("dash.storage.list_title", "항목 (큰 순서)", "Items (largest first)"),
    t("dash.storage.filter_clear", "분류 필터 풀기", "Clear the category filter"),
    t("dash.storage.preview_btn", "정리 미리보기", "Preview the cleanup"),
    t("dash.storage.preview_title", "정리 미리보기", "Cleanup preview"),
    t("dash.storage.prev_root", "보관함 위치 고르기", "Choose the vault location"),
    t("dash.storage.prev_go", "실행 확인…", "Confirm and run…"),
    t("dash.storage.exec_title", "정리 결과", "Cleanup results"),
    t("dash.storage.exec_vault", "격리 보관함 보기", "View the quarantine vault"),
    // 설정 탭 클라우드 칸의 한 줄(cloud.js 가 부른다 — 저장공간 탭의 같은 문구 storage-text.js 는 T-B3 가 옮긴다)
    t("dash.storage.cloud_none", "감지된 클라우드 없음", "No cloud sync app detected"),
    t("dash.storage.cloud_unknown", "클라우드 동기화 폴더를 확인하지 못했습니다", "Could not check the cloud sync folders"),
    t("dash.quarantine.title", "격리 보관함", "Quarantine vault"),
    t(
        "dash.quarantine.hint",
        "정리할 때 옮긴 파일을 되살릴 수 있게 보관하는 곳입니다. 자동으로 지우지 않습니다 — 영구 삭제는 아래 [보관함 비우기] 에서 목록과 총량을 확인하고 확인 문구를 입력했을 때만 합니다.",
        "This is where files moved during a cleanup are kept so they can be restored. Nothing is deleted automatically — permanent deletion happens only from [Empty the vault…] below, after you check the list and the total and type the confirmation phrase.",
    ),
    t("dash.quarantine.col_select", "영구 삭제 선택", "Select for permanent deletion"),
    t("dash.quarantine.col_moved", "옮긴 날", "Date moved"),
    t("dash.quarantine.col_origin", "원래 위치", "Original location"),
    t("dash.quarantine.col_size", "크기", "Size"),
    t("dash.quarantine.col_state", "상태", "State"),
    t("dash.quarantine.pick_candidates", "영구 삭제 후보 고르기", "Pick permanent-deletion candidates"),
    t("dash.quarantine.purge_go", "보관함 비우기…", "Empty the vault…"),
    t("dash.quarantine.check", "보관함 점검", "Check the vault"),
];
