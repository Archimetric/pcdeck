//! 코어 응답·오류의 구체 문구 — 저장공간·격리 보관함·클라우드 온라인 전용 (R13 T-B4a, `storage::*`·`cloud`·`ipc::storage`).
//!
//! 한국어는 옮기기 전 코어 글자 그대로다(03 F-03.* 원문 대조 시험이 있다). 이름 붙은 상수는 코어가 `X.ko`(한국어 호환 칸·DB 규칙 행)와
//! `X.key`(오류·저장 키)로 가리킨다 — 모두 아래 `ENTRIES` 에 들어 있어야 한다(`tests/i18n_groups.rs`).
//! 경고 줄(`storage.warn.*`·`cloud.warn.*`)의 키 마지막 조각은 응답 `warn_codes` 의 코드다(화면이 문장 모양 대신 코드로 알아본다).
//! 항목 설명(`storage.explain.*`·`storage.rule.*.explanation`)은 정리 항목 행에 **키로** 저장되고 읽을 때 그 언어로 풀린다(`storage::explain`).
//! 되돌릴 수 없음·위험을 영어에서 약하게 쓰지 않는다(F-36.5).

use crate::i18n::text::{Text, t};

// ---- 미리보기·후보·클라우드 경고(응답 `warn`·`vault_warn` — 코드 = 키 마지막 조각)
pub const WARN_REMOVABLE: Text = t(
    "storage.warn.removable",
    "이 드라이브를 분리하면 복원할 수 없습니다. 연결해야 복원됩니다.",
    "If this drive is disconnected, nothing can be restored. It must be connected to restore.",
);
pub const WARN_SAME_DRIVE: Text = t("storage.warn.same_drive", "이 이동은 공간을 즉시 늘리지 않습니다.", "This move does not free up space right away.");
pub const WARN_IRREVERSIBLE: Text = t(
    "storage.warn.irreversible",
    "바로 삭제합니다 — 되돌릴 수 없습니다(프로그램이 다시 만드는 파일입니다).",
    "Deleted right away — this cannot be undone (programs make these files again).",
);
pub const WARN_CLOUD_CHANGING: Text = t(
    "storage.warn.cloud_changing",
    "변경 중인 파일은 내려가지 않을 수 있습니다. 실제로 늘어난 공간은 5분 뒤 다시 재어 알려 드립니다.",
    "Files that are being changed may not be freed up. The space actually freed is measured again after 5 minutes.",
);
pub const WARN_GIT_UNKNOWN: Text =
    t("storage.warn.git_unknown", "커밋하지 않은 변경이 있는지 pcdeck 은 확인하지 못합니다.", "pcdeck cannot tell whether there are uncommitted changes.");
pub const WARN_RISK_IRREVERSIBLE: Text = t(
    "storage.warn.risk_irreversible",
    "되돌릴 수 없습니다 — 다시 생기지 않는 파일입니다. 실행하려면 경고 창에서 [실행] 을 따로 눌러야 합니다.",
    "This cannot be undone — these files do not come back. To go ahead, you must press [Run] separately in the warning dialog.",
);
pub const WARN_RECYCLE_RECHECK: Text = t(
    "storage.warn.recycle_recheck",
    "비우기 직전에 이 드라이브 휴지통을 다시 확인해, 그 사이 늘었으면 비우지 않습니다.",
    "Right before emptying, the Recycle Bin on this drive is checked again; if it grew in the meantime, it is not emptied.",
);
pub const CLOUD_CHANGING: Text = t("cloud.warn.cloud_changing", "변경 중인 파일은 내려가지 않을 수 있습니다", "Files that are being changed may not be freed up");
pub const CLOUD_CLIENT_NOT_RUNNING: Text = t(
    "cloud.warn.client_not_running",
    "OneDrive 가 꺼져 있어 지금은 공간이 줄지 않습니다 — 켠 뒤 다시 시도하세요",
    "OneDrive is not running, so no space is freed right now — start it and try again",
);
pub const CLOUD_NO_EFFECT: Text = t("cloud.no_effect", "효과 없음", "No effect");
pub const CLOUD_PROVIDER_OTHER: Text = t("cloud.provider_other", "동기화 폴더", "Sync folder");

// ---- 정리 항목 설명(스캔이 키로 저장 — `storage::explain`)
pub const EX_UNKNOWN: Text = t("storage.explain.unknown", "어느 정리 규칙에도 맞지 않아 크기만 보여 줍니다.", "It matches no cleanup rule, so only its size is shown.");
pub const EX_USER_RULE: Text = t(
    "storage.explain.user_rule",
    "직접 규칙으로 지정한 폴더입니다. 격리 보관함으로 옮기는 것만 할 수 있습니다.",
    "A folder you set as a rule yourself. It can only be moved to the quarantine vault.",
);
pub const EX_CLOUD_VERIFIED: Text = t(
    "storage.explain.cloud_verified",
    "클라우드에 있는 파일의 이 PC 사본입니다. 온라인 전용으로 바꾸면 파일은 클라우드에 남고 이 PC 공간만 비웁니다. 지우거나 옮기지 않습니다.",
    "The copy on this PC of files stored in the cloud. Making them online-only keeps the files in the cloud and frees only the space on this PC. Nothing is deleted or moved.",
);
pub const EX_CLOUD_EXPERIMENTAL: Text = t(
    "storage.explain.cloud_experimental",
    "클라우드에 있는 파일의 이 PC 사본입니다. 이 클라우드 앱은 실험적으로 지원합니다 — 실행 전에 한 번 더 확인합니다. 지우거나 옮기지 않습니다.",
    "The copy on this PC of files stored in the cloud. This cloud app is supported experimentally — you are asked once more before it runs. Nothing is deleted or moved.",
);
pub const EX_CLOUD_UNSUPPORTED: Text = t(
    "storage.explain.cloud_unsupported",
    "클라우드에 있는 파일의 이 PC 사본입니다. 이 클라우드 앱은 지원하지 않아 크기만 보여 줍니다.",
    "The copy on this PC of files stored in the cloud. This cloud app is not supported, so only its size is shown.",
);
pub const EX_LINK: Text = t(
    "storage.explain.link",
    "안에 바로 연결된 다른 폴더(정션·심볼릭 링크)가 있어 손대지 않습니다.",
    "It contains a linked folder (junction or symbolic link), so it is left untouched.",
);
pub const EX_CLOUD_INSIDE: Text =
    t("storage.explain.cloud_inside", "안에 클라우드 파일이 있어 지우거나 옮기지 않습니다.", "It contains cloud files, so it is not deleted or moved.");
pub const EX_PROTECTED: Text = t(
    "storage.explain.protected",
    "안에 pcdeck 이 쓰는 폴더나 따로 지정된 폴더가 있어 손대지 않습니다.",
    "It contains a folder pcdeck uses or a folder set aside, so it is left untouched.",
);
pub const EX_GIT: Text = t(
    "storage.explain.git",
    "git 작업 폴더와 겹쳐 바로 지우지 않고 격리 보관함으로 옮기는 것만 제안합니다.",
    "It overlaps a git work folder, so it is not deleted right away — only a move to the quarantine vault is suggested.",
);
pub const EX_NOT_APPROVED: Text = t(
    "storage.explain.not_approved",
    "바로 삭제가 아직 승인되지 않아 격리 보관함으로 옮기는 것만 제안합니다.",
    "Direct deletion is not approved yet, so only a move to the quarantine vault is suggested.",
);
pub const EX_NOTHING_OLD: Text = t("storage.explain.nothing_old", "지울 만큼 오래된 파일이 없습니다.", "There are no files old enough to delete.");
pub const EX_LARGE_FOLDER: Text = t(
    "storage.explain.large_folder",
    "크기가 큰 폴더입니다. 크기만 보여 줍니다 — 정리하려면 규칙 스캔이나 폴더 스캔을 쓰세요.",
    "A large folder. Only its size is shown — to clean it up, use a rule scan or a folder scan.",
);
pub const EX_LARGE_FOLDER_REST: Text = t(
    "storage.explain.large_folder_rest",
    "크기가 큰 폴더에서 아래 폴더로 나눠 보여 준 몫을 뺀 나머지입니다(이 폴더 바로 아래 파일과 작은 폴더들). 크기만 보여 줍니다 — 정리하려면 규칙 스캔이나 폴더 스캔을 쓰세요.",
    "What is left of a large folder after the subfolders shown separately (files directly in this folder and small folders). Only its size is shown — to clean it up, use a rule scan or a folder scan.",
);
pub const EX_APP_DATA_FOLDER: Text = t(
    "storage.explain.app_data_folder",
    "앱 데이터 폴더입니다(프로그램이 쓰는 설정·데이터). 무엇이 큰지 보이려고 크기만 보여 줍니다 — 정리 대상이 아닙니다.",
    "An app data folder (settings and data used by programs). Only its size is shown so you can see what is large — it is not a cleanup target.",
);
pub const EX_APP_DATA_REST: Text = t(
    "storage.explain.app_data_rest",
    "앱 데이터 폴더에서 아래 폴더로 나눠 보여 준 몫을 뺀 나머지입니다(이 폴더 바로 아래 파일과 작은 폴더들). 크기만 보여 줍니다 — 정리 대상이 아닙니다.",
    "What is left of an app data folder after the subfolders shown separately (files directly in this folder and small folders). Only its size is shown — it is not a cleanup target.",
);
pub const EX_LARGE_FILE_INSIDE: Text = t(
    "storage.explain.large_file_inside",
    "크기가 큰 파일입니다. 이 파일이 속한 항목 단위로만 정리할 수 있어 여기서는 크기만 보여 줍니다.",
    "A large file. It can only be cleaned up as part of the item it belongs to, so only its size is shown here.",
);
pub const EX_TOO_NEW: Text = t(
    "storage.explain.too_new",
    "최근 {days}일 안에 바뀐 내용이 있어 이번에는 정리하지 않습니다.",
    "Something in it changed in the last {days} days, so it is not cleaned up this time.",
);
pub const EX_RECYCLE_ITEMS: Text = t("storage.explain.recycle_items", "휴지통 항목 {n}개(스캔 때 확인한 값).", "{n} items in the Recycle Bin (as found during the scan).");
pub const EX_STORED_WITHIN: Text = t(
    "storage.explain.stored_within",
    "크기는 1시간 안에 잰 값입니다(시스템 폴더는 24시간마다 따로 잽니다).",
    "The size was measured within the last hour (system folders are measured separately every 24 hours).",
);
pub const EX_STORED_AGO: Text = t(
    "storage.explain.stored_ago",
    "크기는 {age_hours}시간 전에 잰 값입니다(시스템 폴더는 24시간마다 따로 잽니다).",
    "The size was measured {age_hours} hours ago (system folders are measured separately every 24 hours).",
);

// ---- 내장 정리 규칙의 이름·설명(`storage::rules::BuiltinRule`)
pub const RULE_TEMP: Text = t("storage.rule.user_temp.label", "임시 파일", "Temporary files");
pub const RULE_NPM: Text = t("storage.rule.npm_cache.label", "npm 내려받기 캐시", "npm download cache");
pub const RULE_PIP: Text = t("storage.rule.pip_cache.label", "pip 내려받기 캐시", "pip download cache");
pub const RULE_YARN: Text = t("storage.rule.yarn_cache.label", "Yarn 내려받기 캐시", "Yarn download cache");
pub const RULE_NUGET: Text = t("storage.rule.nuget_cache.label", "NuGet 내려받기 캐시", "NuGet download cache");
pub const RULE_CHROMIUM: Text = t("storage.rule.chromium_cache.label", "브라우저 캐시(Chrome·Edge)", "Browser cache (Chrome, Edge)");
pub const RULE_BUILD: Text = t("storage.rule.dev_build_outputs.label", "프로젝트 빌드 결과물", "Project build outputs");
pub const RULE_GIT: Text = t("storage.rule.git_work_folder.label", "작업 폴더(git)", "Work folder (git)");
pub const RULE_MODELS: Text = t("storage.rule.reacquirable_models.label", "AI 모델 파일", "AI model files");
pub const RULE_LARGE: Text = t("storage.rule.large_files_profile.label", "큰 파일", "Large files");
pub const RULE_THUMB: Text = t("storage.rule.thumbcache.label", "썸네일 캐시", "Thumbnail cache");
pub const RULE_PAGEFILE: Text = t("storage.rule.pagefile_family.label", "가상 메모리·최대 절전 파일", "Page file and hibernation file");
pub const RULE_SYSTEM: Text = t("storage.rule.windows_system_dirs.label", "Windows·프로그램 폴더", "Windows and program folders");
pub const RULE_CRASHDUMPS: Text = t("storage.rule.crashdumps_user.label", "충돌 덤프(내 계정)", "Crash dumps (my account)");
pub const RULE_RECYCLE: Text = t("storage.rule.recycle_bin_empty.label", "휴지통 비우기", "Empty the Recycle Bin");
pub const RULE_USER: Text = t("storage.rule.user.label", "사용자 규칙", "User rule");
pub const RX_TEMP: Text = t(
    "storage.rule.user_temp.explanation",
    "프로그램이 잠깐 쓰고 남긴 파일입니다. 3일 넘게 바뀌지 않은 것만 지우고, 열려 있는 것은 건너뜁니다.",
    "Files left behind after programs used them briefly. Only those unchanged for over 3 days are deleted, and open files are skipped.",
);
pub const RX_DEV_CACHE: Text = t(
    "storage.rule.dev_cache.explanation",
    "개발 도구가 다시 내려받을 수 있는 캐시입니다. 7일 넘게 바뀌지 않은 파일만 지웁니다.",
    "A cache that development tools can download again. Only files unchanged for over 7 days are deleted.",
);
pub const RX_CHROMIUM: Text = t(
    "storage.rule.chromium_cache.explanation",
    "브라우저가 다시 만드는 캐시입니다. 쿠키·방문 기록·로그인 정보는 건드리지 않고, 브라우저가 쓰는 파일은 건너뜁니다.",
    "A cache that the browser makes again. Cookies, history and sign-in data are not touched, and files the browser is using are skipped.",
);
pub const RX_BUILD: Text = t(
    "storage.rule.dev_build_outputs.explanation",
    "프로젝트를 다시 빌드하면 생기는 폴더입니다. 같은 이름의 소스 폴더일 수도 있어 바로 지우지 않고 격리 보관함으로 옮깁니다.",
    "Folders that come back when a project is built again. They could be source folders with the same name, so instead of deleting them right away they go to the quarantine vault.",
);
pub const RX_GIT: Text = t(
    "storage.rule.git_work_folder.explanation",
    "작업 폴더입니다. 커밋하지 않은 변경이 있는지 pcdeck 은 확인하지 못합니다. 직접 확인하세요. 격리 보관함으로 옮기는 것만 할 수 있습니다.",
    "A work folder. pcdeck cannot tell whether there are uncommitted changes. Check it yourself. It can only be moved to the quarantine vault.",
);
pub const RX_MODELS: Text = t(
    "storage.rule.reacquirable_models.explanation",
    "다시 받을 수 있지만 용량이 크고 시간·요금이 들 수 있는 모델 파일입니다. 격리 보관함으로 옮기는 것만 할 수 있습니다.",
    "Model files that can be downloaded again, but they are large and may cost time or money. They can only be moved to the quarantine vault.",
);
pub const RX_LARGE: Text = t(
    "storage.rule.large_files_profile.explanation",
    "30일 넘게 바뀌지 않은 1 GiB 이상 파일입니다. 필요 없으면 격리 보관함으로 옮길 수 있습니다.",
    "Files of 1 GiB or more unchanged for over 30 days. If you do not need them, they can be moved to the quarantine vault.",
);
pub const RX_PAGEFILE: Text = t(
    "storage.rule.pagefile_family.explanation",
    "PC 가 알아서 관리합니다. 줄이면 메모리 부족이 날 수 있습니다. 크기가 크다면 메모리 탭에서 원인 프로그램을 보세요.",
    "Windows manages these itself. Making them smaller can cause out-of-memory problems. If they are large, look for the cause in the Memory tab.",
);
pub const RX_THUMB: Text = t(
    "storage.rule.thumbcache.explanation",
    "탐색기가 사진·동영상·문서 미리 보기를 빨리 보이려고 만든 캐시입니다. 지우면 다시 만들어지지만 폴더를 처음 열 때 잠시 느려집니다. 탐색기가 쓰는 중인 파일은 건너뜁니다.",
    "A cache File Explorer makes to show photo, video and document previews quickly. If deleted it is made again, but folders open slowly the first time. Files Explorer is using are skipped.",
);
pub const RX_SYSTEM: Text = t(
    "storage.rule.windows_system_dirs.explanation",
    "PC 가 알아서 관리합니다. 크기와 이유만 보여 줍니다.",
    "Windows manages these itself. Only the size and the reason are shown.",
);
pub const RX_CRASHDUMPS: Text = t(
    "storage.rule.crashdumps_user.explanation",
    "프로그램이 비정상 종료될 때 Windows 가 남긴 기록(충돌 덤프)입니다. 되돌릴 수 없습니다 — 지우면 문제 원인을 조사할 때 쓸 수 없습니다.",
    "Records Windows left when programs crashed (crash dumps). This cannot be undone — once deleted, they cannot be used to investigate the cause of a problem.",
);
pub const RX_RECYCLE: Text = t(
    "storage.rule.recycle_bin_empty.explanation",
    "이 드라이브의 휴지통에 든 지운 파일입니다. 비우면 되돌릴 수 없습니다. 비우기 직전에 다시 확인해 그 사이 늘었으면 비우지 않습니다.",
    "Deleted files in the Recycle Bin on this drive. Once emptied, this cannot be undone. It is checked again right before emptying, and if it grew in the meantime, it is not emptied.",
);

// ---- 사용자 규칙 추가 거부(`RuleAddRefusal`)
pub const ADD_CATEGORY: Text = t(
    "storage.rule_add.category",
    "분류는 작업 폴더·다시 받을 수 있는 파일·큰 파일 중 하나입니다.",
    "The category must be one of work folder, files that can be downloaded again, or large files.",
);
pub const ADD_NETWORK: Text =
    t("storage.rule_add.network", "네트워크 드라이브의 폴더는 규칙으로 저장하지 않습니다.", "Folders on a network drive are not saved as rules.");
pub const ADD_PATH: Text = t("storage.rule_add.path", "이 경로는 규칙으로 저장할 수 없는 모양입니다.", "This path is not in a form that can be saved as a rule.");
pub const ADD_DRIVE_ROOT: Text = t("storage.rule_add.drive_root", "드라이브 전체가 아니라 폴더를 골라 주세요.", "Pick a folder, not a whole drive.");
pub const ADD_SYSTEM_CLOUD: Text = t(
    "storage.rule_add.system_or_cloud",
    "Windows·프로그램 폴더나 클라우드 폴더 안은 규칙으로 저장하지 않습니다.",
    "Places inside Windows or program folders, or inside cloud folders, are not saved as rules.",
);
pub const ADD_EXCLUDED: Text = t("storage.rule_add.excluded", "pcdeck 이 쓰는 폴더는 규칙으로 저장하지 않습니다.", "Folders pcdeck uses are not saved as rules.");

// ---- 스캔 요청 거부(`ScanRequestError`)
pub const SR_ROOT_REQUIRED: Text = t("storage.scan_req.root_required", "스캔할 폴더를 골라 주세요.", "Pick a folder to scan.");
pub const SR_ROOT_NOT_ALLOWED: Text =
    t("storage.scan_req.root_not_allowed", "이 스캔 범위에는 폴더를 지정하지 않습니다.", "This scan scope does not take a folder.");
pub const SR_NETWORK: Text = t("storage.scan_req.network", "네트워크 드라이브는 스캔하지 않습니다.", "Network drives are not scanned.");
pub const SR_LINK: Text = t(
    "storage.scan_req.link",
    "바로 연결된 폴더(정션·심볼릭 링크)를 거치는 경로는 스캔하지 않습니다.",
    "Paths that go through a linked folder (junction or symbolic link) are not scanned.",
);
pub const SR_EXCLUDED: Text = t("storage.scan_req.excluded", "pcdeck 이 쓰는 폴더는 스캔하지 않습니다.", "Folders pcdeck uses are not scanned.");
pub const SR_DRIVE_ROOT: Text = t("storage.scan_req.drive_root", "드라이브 전체가 아니라 폴더를 골라 주세요.", "Pick a folder, not a whole drive.");
pub const SR_NOT_FOUND: Text = t("storage.scan_req.not_found", "폴더를 찾을 수 없습니다.", "The folder cannot be found.");
pub const SR_PATH: Text = t("storage.scan_req.path", "이 경로는 스캔할 수 없는 모양입니다.", "This path is not in a form that can be scanned.");
pub const SR_SYSTEM: Text = t(
    "storage.scan_req.system",
    "Windows·프로그램 폴더는 스캔하지 않습니다(PC 가 관리합니다).",
    "Windows and program folders are not scanned (Windows manages them).",
);
pub const SR_NOT_DIR: Text = t("storage.scan_req.not_dir", "파일이 아니라 폴더를 골라 주세요.", "Pick a folder, not a file.");
pub const SR_CLOUD_PLACEHOLDER: Text = t(
    "storage.scan_req.cloud_placeholder",
    "아직 이 PC 에 내려받지 않은 클라우드 폴더라 스캔하면 내려받게 됩니다. 스캔하지 않습니다.",
    "This cloud folder is not downloaded to this PC yet, and scanning it would download it. It is not scanned.",
);

// ---- 격리 보관함 위치 거부(`VaultRefusal`)
pub const V_UNSET: Text = t("storage.vault.unset", "격리 보관함 위치를 먼저 골라 주세요.", "Choose a location for the quarantine vault first.");
pub const V_PATH: Text = t("storage.vault.path", "이 경로는 보관함으로 쓸 수 없는 모양입니다.", "This path is not in a form that can be used as the vault.");
pub const V_DRIVE_ROOT: Text = t(
    "storage.vault.drive_root",
    "드라이브 맨 위가 아니라 그 안의 폴더(예: pcdeck-quarantine)를 골라 주세요.",
    "Pick a folder inside the drive (for example pcdeck-quarantine), not the top of the drive.",
);
pub const V_NETWORK: Text = t("storage.vault.network", "네트워크 드라이브는 보관함으로 쓸 수 없습니다.", "A network drive cannot be used as the vault.");
pub const V_CLOUD: Text = t("storage.vault.cloud", "클라우드 동기화 폴더 안은 보관함으로 쓸 수 없습니다.", "A place inside a cloud sync folder cannot be used as the vault.");
pub const V_TEMP: Text = t("storage.vault.temp", "임시 폴더 안은 보관함으로 쓸 수 없습니다.", "A place inside a temporary folder cannot be used as the vault.");
pub const V_RULE_PATH: Text =
    t("storage.vault.rule_path", "정리 규칙이 다루는 폴더 안은 보관함으로 쓸 수 없습니다.", "A place inside a folder covered by cleanup rules cannot be used as the vault.");
pub const V_SYSTEM: Text =
    t("storage.vault.system", "Windows·프로그램 폴더 안은 보관함으로 쓸 수 없습니다.", "A place inside Windows or program folders cannot be used as the vault.");
pub const V_EXCLUDED: Text = t("storage.vault.excluded", "pcdeck 이 쓰는 폴더 안은 보관함으로 쓸 수 없습니다.", "A place inside a folder pcdeck uses cannot be used as the vault.");
pub const V_USER_ROOTS: Text = t(
    "storage.vault.user_roots",
    "사용자 폴더 전체를 품는 위치는 보관함으로 쓸 수 없습니다.",
    "A location that contains your whole user folder cannot be used as the vault.",
);
pub const V_DETACHED: Text = t(
    "storage.vault.detached",
    "보관함 드라이브가 분리되어 있습니다 — 연결하면 복원할 수 있습니다.",
    "The vault drive is disconnected — reconnect it to restore.",
);
pub const V_UNSUPPORTED_DRIVE: Text = t("storage.vault.unsupported_drive", "이 드라이브는 보관함으로 쓸 수 없습니다.", "This drive cannot be used as the vault.");
pub const V_OS: Text = t("storage.vault.os", "드라이브 정보를 읽지 못했습니다.", "Could not read the drive information.");

// ---- 작업 이름(바쁨 문구의 `{what}`)·확인 문구·이름표
pub const JOB_SCAN: Text = t("storage.job.scan", "스캔", "A scan");
pub const JOB_EXECUTE: Text = t("storage.job.execute", "정리", "A cleanup");
pub const JOB_RESTORE: Text = t("storage.job.restore", "복원", "A restore");
pub const JOB_PURGE: Text = t("storage.job.purge", "보관함 비우기", "Emptying the vault");
pub const JOB_CLOUD_APPLY: Text = t("storage.job.cloud_apply", "온라인 전용 적용", "Applying online-only");
pub const JOB_CHECK: Text = t("storage.job.check", "보관함 점검", "A vault check");
/// 영구 비우기 확인 문구(F-03.10) — 두 언어 모두 대시보드 `dash.quarantine.purge_phrase` 와 같은 글자(`tests/storage_purge_confirm.rs`).
pub const PURGE_CONFIRM: Text = t("quarantine.purge_confirm", "영구 삭제", "Permanent deletion");
pub const RESTORE_SUFFIX: Text = t("quarantine.restore_suffix", "(복원 {n})", "(restored {n})");
pub const LABEL_PROFILE: Text = t("storage.label_profile", "프로필", "Profile");

pub const ENTRIES: &[Text] = &[
    WARN_REMOVABLE,
    WARN_SAME_DRIVE,
    WARN_IRREVERSIBLE,
    WARN_CLOUD_CHANGING,
    WARN_GIT_UNKNOWN,
    WARN_RISK_IRREVERSIBLE,
    WARN_RECYCLE_RECHECK,
    CLOUD_CHANGING,
    CLOUD_CLIENT_NOT_RUNNING,
    CLOUD_NO_EFFECT,
    CLOUD_PROVIDER_OTHER,
    EX_UNKNOWN,
    EX_USER_RULE,
    EX_CLOUD_VERIFIED,
    EX_CLOUD_EXPERIMENTAL,
    EX_CLOUD_UNSUPPORTED,
    EX_LINK,
    EX_CLOUD_INSIDE,
    EX_PROTECTED,
    EX_GIT,
    EX_NOT_APPROVED,
    EX_NOTHING_OLD,
    EX_LARGE_FOLDER,
    EX_LARGE_FOLDER_REST,
    EX_APP_DATA_FOLDER,
    EX_APP_DATA_REST,
    EX_LARGE_FILE_INSIDE,
    EX_TOO_NEW,
    EX_RECYCLE_ITEMS,
    EX_STORED_WITHIN,
    EX_STORED_AGO,
    RULE_TEMP,
    RULE_NPM,
    RULE_PIP,
    RULE_YARN,
    RULE_NUGET,
    RULE_CHROMIUM,
    RULE_BUILD,
    RULE_GIT,
    RULE_MODELS,
    RULE_LARGE,
    RULE_THUMB,
    RULE_PAGEFILE,
    RULE_SYSTEM,
    RULE_CRASHDUMPS,
    RULE_RECYCLE,
    RULE_USER,
    RX_TEMP,
    RX_DEV_CACHE,
    RX_CHROMIUM,
    RX_BUILD,
    RX_GIT,
    RX_MODELS,
    RX_LARGE,
    RX_PAGEFILE,
    RX_THUMB,
    RX_SYSTEM,
    RX_CRASHDUMPS,
    RX_RECYCLE,
    ADD_CATEGORY,
    ADD_NETWORK,
    ADD_PATH,
    ADD_DRIVE_ROOT,
    ADD_SYSTEM_CLOUD,
    ADD_EXCLUDED,
    SR_ROOT_REQUIRED,
    SR_ROOT_NOT_ALLOWED,
    SR_NETWORK,
    SR_LINK,
    SR_EXCLUDED,
    SR_DRIVE_ROOT,
    SR_NOT_FOUND,
    SR_PATH,
    SR_SYSTEM,
    SR_NOT_DIR,
    SR_CLOUD_PLACEHOLDER,
    V_UNSET,
    V_PATH,
    V_DRIVE_ROOT,
    V_NETWORK,
    V_CLOUD,
    V_TEMP,
    V_RULE_PATH,
    V_SYSTEM,
    V_EXCLUDED,
    V_USER_ROOTS,
    V_DETACHED,
    V_UNSUPPORTED_DRIVE,
    V_OS,
    JOB_SCAN,
    JOB_EXECUTE,
    JOB_RESTORE,
    JOB_PURGE,
    JOB_CLOUD_APPLY,
    JOB_CHECK,
    PURGE_CONFIRM,
    RESTORE_SUFFIX,
    LABEL_PROFILE,
    // 오류·결과 문구(키로만 쓴다)
    t("storage.busy", "지금 {what}을(를) 하는 중입니다. 끝나거나 취소한 뒤 다시 시도하세요", "{what} is in progress. Try again after it finishes or is cancelled"),
    t("storage.record_rw_failed", "저장공간 기록을 읽거나 쓰지 못했습니다 ({e})", "Could not read or write the storage records ({e})"),
    t("storage.record_open_failed", "저장공간 기록을 열지 못했습니다", "Could not open the storage records"),
    t("storage.scan_start_failed", "스캔을 시작하지 못했습니다 ({e})", "Could not start the scan ({e})"),
    t("storage.risk_token_failed", "위험 확인 토큰을 만들지 못했습니다", "Could not make the risk confirmation token"),
    t("storage.exec_start_failed", "정리를 시작하지 못했습니다 ({e})", "Could not start the cleanup ({e})"),
    t("storage.last.scan_failed", "스캔을 끝내지 못했습니다", "The scan could not finish"),
    t("storage.last.exec_interrupted", "정리가 중간에 멈췄습니다 — 다음 시작 때 마무리합니다", "The cleanup stopped partway — it will be finished at the next start"),
    t("storage.last.exec_invalid", "실행할 수 없는 항목이 있습니다({why})", "Some items cannot be run ({why})"),
    t("storage.last.exec_db", "정리 기록을 쓰지 못했습니다", "Could not write the cleanup record"),
    t("storage.preview.no_items", "고른 항목이 없습니다.", "No items are picked."),
    t("storage.preview.too_many", "한 번에 고를 수 있는 항목 수를 넘었습니다.", "More items than can be picked at once."),
    t("storage.preview.scan_not_done", "스캔이 끝난 뒤에 미리볼 수 있습니다.", "A preview is available after the scan finishes."),
    t("storage.preview.duplicate", "같은 항목이 두 번 들어 있습니다.", "The same item is included twice."),
    t("storage.preview.not_in_scan", "이 스캔에 없는 항목입니다.", "This item is not in this scan."),
    t("storage.preview.already_executed", "이미 정리한 항목입니다.", "This item was already cleaned up."),
    t("storage.preview.not_selectable", "정리할 수 없는(크기만 보여 주는) 항목입니다.", "This item cannot be cleaned up (only its size is shown)."),
    t("storage.preview.other", "미리볼 수 없습니다({why}).", "Cannot preview ({why})."),
    t("quarantine.err.confirm_text", "확인 문구가 다릅니다. '{phrase}' 를 그대로 입력하세요", "The confirmation text does not match. Type '{phrase}' exactly"),
    t("quarantine.err.file_missing", "보관함에 격리본이 없습니다 — 원장 불일치를 확인하세요", "The quarantined copy is missing from the vault — check the quarantine log mismatch"),
    t("quarantine.err.hash_mismatch", "격리본 내용이 기록과 다릅니다 — 원장 불일치를 확인하세요", "The quarantined copy differs from the record — check the quarantine log mismatch"),
    t("quarantine.err.interrupted", "중간에 멈췄습니다 — 다음 시작 때 마무리합니다", "It stopped partway — it will be finished at the next start"),
    t("quarantine.err.access_denied", "권한이 없어 하지 못했습니다(관리자 권한은 쓰지 않습니다)", "Not permitted, so it was not done (administrator permission is not used)"),
    t("quarantine.err.fs_failed", "파일을 다루지 못했습니다", "Could not handle the files"),
    t("cloud.err.cancelled", "취소했습니다", "Cancelled"),
    t("cloud.err.enum_failed", "클라우드 폴더 목록을 읽지 못했습니다", "Could not read the list of cloud folders"),
    t("cloud.err.placeholder_unavailable", "이 PC 에서는 클라우드 파일 상태를 읽을 수 없습니다", "Cloud file status cannot be read on this PC"),
    t("cloud.err.access_denied", "권한이 없어 하지 못했습니다", "Not permitted, so it was not done"),
    t("cloud.err.fs_failed", "파일 상태를 읽지 못했습니다", "Could not read the file status"),
    t("cloud.err.db_failed", "클라우드 기록을 읽거나 쓰지 못했습니다", "Could not read or write the cloud records"),
    t("storage.open.windirstat_failed", "WinDirStat 을 열지 못했습니다 (코드 {code})", "Could not open WinDirStat (code {code})"),
    t("storage.open.bad_shape", "이 경로는 열 수 없는 모양입니다", "This path is not in a form that can be opened"),
    t("storage.open.local_only", "이 PC 의 드라이브에 있는 폴더만 열 수 있습니다", "Only folders on this PC's drives can be opened"),
    t("storage.open.not_found", "폴더를 찾을 수 없습니다", "The folder cannot be found"),
    t("storage.open.windirstat_missing", "WinDirStat 이 설치되어 있지 않습니다", "WinDirStat is not installed"),
    t("storage.scan_not_found", "그 스캔을 찾지 못했습니다", "That scan was not found"),
    t("storage.no_irreversible", "이 미리보기에는 되돌릴 수 없는 항목이 없습니다", "This preview has no items that cannot be undone"),
    t("storage.quarantine.record_not_found", "보관함 기록을 찾지 못했습니다", "The quarantine record was not found"),
    t("storage.quarantine.bad_state", "지금 상태에서는 할 수 없습니다", "This cannot be done in the current state"),
    t("storage.cloud.experimental", "실험적으로 지원하는 클라우드 앱입니다 — 한 번 더 확인(confirm_experimental)이 필요합니다", "This cloud app is supported experimentally — it needs one more confirmation (confirm_experimental)"),
    t("storage.cloud.action_not_found", "그 기록을 찾지 못했습니다", "That record was not found"),
    t("storage.cloud.invalid_path", "이 경로는 온라인 전용으로 바꿀 수 없습니다", "This path cannot be made online-only"),
    t("storage.read_only_mode", "읽기 전용 측정 모드에서는 파일을 바꾸지 않습니다", "Read-only measuring mode does not change files"),
    t("storage.cloud.test_outside_tree", "시험 모드에서는 시험 트리 밖의 클라우드 파일을 바꾸지 않습니다", "Test mode does not change cloud files outside the test tree"),
    t("storage.recycle_changed", "휴지통 내용이 바뀌었습니다 — 다시 확인하세요", "The Recycle Bin contents changed — check again"),
    t("storage.record_read_failed", "저장공간 기록을 읽지 못했습니다 ({e})", "Could not read the storage records ({e})"),
];
