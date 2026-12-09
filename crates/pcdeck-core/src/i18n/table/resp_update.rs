//! 코어 응답·오류의 구체 문구 — 업데이트(R6 S4·S6) (R13 T-B4a, `ipc::update::text`·`update::state::text`).
//!
//! 한국어는 03 `[R6 S6]` "화면·명령 문구" 행과 IF-07 "사용자 문구" 행 원문 그대로다(`tests/update_doc_strings.rs` 가 03 과 대조).
//! `update.text.*` 중 화면 고정 글자(제목·단추·상태 글)는 대시보드가 `dash.update.*` 로 따로 그린다 — 여기 줄은 03 대조와 본체 응답
//! (`message`·`reason`·`notice`)에 쓴다. `x.y.z` 는 03 원문의 버전 자리 표시(글자 그대로 — 화면 쪽은 `{version}`).
//! 코어 모듈의 옛 상수(`ipc::update::text::*`·`update::state::text::*`)는 이 줄의 `.ko` 를 가리킨다(앱 크레이트 호환).

use crate::i18n::text::{Text, t};

// ---- 화면·명령 문구(03 [R6 S6])
pub const TELEMETRY: Text =
    t("update.text.telemetry", "텔레메트리: 꺼짐 — pcdeck 은 사용 정보를 보내지 않습니다", "Telemetry: off — pcdeck does not send usage information");
pub const CARD_TITLE: Text = t("update.text.card_title", "업데이트", "Updates");
pub const SWITCH_LABEL: Text = t("update.text.switch_label", "업데이트 확인", "Check for updates");
pub const SWITCH_HINT: Text = t(
    "update.text.switch_hint",
    "켜면 하루 한 번 GitHub 에 연결해 새 버전이 있는지 봅니다. GitHub 는 이 PC 의 IP 주소를, 배포자는 목록을 내려받은 전체 횟수를 볼 수 있습니다. pcdeck 의 정보는 보내지 않습니다.",
    "When on, pcdeck connects to GitHub once a day to see if there is a new version. GitHub can see this PC's IP address, and the publisher can see the total number of times the list was downloaded. No information from pcdeck is sent.",
);
pub const STATUS_NO_SOURCE: Text = t(
    "update.text.status_no_source",
    "배포처가 정해지지 않은 빌드 — 업데이트를 확인하지 않습니다",
    "This build has no update source — pcdeck does not check for updates",
);
pub const STATUS_OFF: Text = t("update.text.status_off", "업데이트 확인이 꺼져 있습니다", "Update checks are turned off");
pub const STATUS_NEVER: Text = t("update.text.status_never", "아직 확인하지 않았습니다", "Not checked yet");
pub const STATUS_CHECKING: Text = t("update.text.status_checking", "확인 중…", "Checking…");
pub const STATUS_UP_TO_DATE: Text = t("update.text.status_up_to_date", "최신 버전입니다", "You are up to date");
pub const LAST_CHECK: Text = t("update.text.last_check", "마지막 확인", "last checked");
pub const STATUS_AVAILABLE: Text = t("update.text.status_available", "새 버전 x.y.z 있음", "New version x.y.z available");
pub const NOTES_LABEL: Text = t("update.text.notes_label", "변경 내용", "What's new");
pub const STATUS_DOWNLOADING: Text = t("update.text.status_downloading", "새 버전 x.y.z 내려받는 중…", "Downloading version x.y.z…");
pub const STATUS_READY: Text = t("update.text.status_ready", "설치 파일이 준비되었습니다", "The installer is ready");
pub const STATUS_LATER: Text = t("update.text.status_later", "나중에 설치하기로 했습니다 — 새 버전 x.y.z", "Postponed — new version x.y.z");
pub const LAUNCH_FAILED: Text = t("update.text.launch_failed", "설치기를 시작하지 못했습니다", "Could not start the installer");
pub const BTN_CHECK: Text = t("update.text.btn_check", "지금 확인", "Check now");
pub const BTN_INSTALL: Text = t("update.text.btn_install", "지금 설치", "Install now");
pub const BTN_LATER: Text = t("update.text.btn_later", "나중에", "Later");
pub const BTN_RESTART: Text = t("update.text.btn_restart", "다시 시작", "Restart");
pub const RUNNING_VERSION: Text = t("update.text.running_version", "실행 중인 버전: x.y.z", "Running version: x.y.z");
pub const INSTALLED_VERSION: Text = t("update.text.installed_version", "설치된 버전: x.y.z", "Installed version: x.y.z");
pub const NOT_INSTALLED: Text =
    t("update.text.not_installed", "설치된 버전: 설치 정보 없음 — 직접 실행", "Installed version: no install information — run directly");
pub const ELSEWHERE: Text = t("update.text.elsewhere", "설치되지 않은 위치에서 실행 중", "Running from a location that is not installed");
pub const BANNER: Text = t("update.text.banner", "다시 시작해야 새 버전이 적용됩니다", "Restart to apply the new version");
pub const CHECK_TOO_SOON: Text =
    t("update.text.check_too_soon", "방금 확인했습니다 — 잠시 뒤에 다시 눌러 주세요", "Just checked — please press it again in a moment");
pub const CHECK_BUSY: Text = t("update.text.check_busy", "지금 확인하거나 내려받는 중입니다", "Checking or downloading right now");
pub const INSTALL_OFF: Text = t(
    "update.text.install_off",
    "업데이트 확인이 꺼져 있거나 배포처가 없어 설치할 수 없습니다",
    "Update checks are off or there is no update source, so it cannot be installed",
);
pub const INSTALL_NOT_OFFERED: Text = t(
    "update.text.install_not_offered",
    "지금 제안 중인 버전이 아닙니다 — [지금 확인] 으로 다시 확인해 주세요",
    "This is not the version currently offered — check again with [Check now]",
);
pub const INSTALL_BUSY: Text = t("update.text.install_busy", "지금 다른 업데이트 작업을 하는 중입니다", "Another update task is running right now");
pub const RESTART_NOT_POSSIBLE: Text = t(
    "update.text.restart_not_possible",
    "다시 시작할 수 없습니다 — 설치된 위치에서 실행 중이 아니거나 설치 폴더에서 pcdeck.exe 를 찾지 못했습니다",
    "Cannot restart — pcdeck is not running from the installed location, or pcdeck.exe was not found in the install folder",
);
pub const UNAVAILABLE: Text = t("update.text.unavailable", "이 실행에서는 업데이트를 쓸 수 없습니다", "Updates are not available in this run");

// ---- 사용자 문구(03 IF-07 [R6 S4] — 상태 응답 `reason`·`notice`)
pub const HOST_MISMATCH: Text = t(
    "update.reason.host_mismatch",
    "허용된 배포처가 아닌 주소로 넘어가려 해 멈췄습니다",
    "Stopped because it tried to go to an address that is not an allowed update source",
);
pub const SIGNATURE_INVALID: Text = t(
    "update.reason.signature_invalid",
    "업데이트 목록의 서명을 확인하지 못해 무시했습니다",
    "The update list signature could not be verified, so it was ignored",
);
pub const DOWNGRADE: Text =
    t("update.reason.downgrade", "지금보다 낮은 버전의 업데이트 목록이라 무시했습니다", "The update list is for a lower version than now, so it was ignored");
pub const HASH_MISMATCH: Text = t(
    "update.reason.hash_mismatch",
    "내려받은 설치 파일이 목록과 달라 지웠습니다",
    "The downloaded installer did not match the list, so it was deleted",
);
pub const OS_TOO_OLD: Text =
    t("update.reason.os_too_old", "새 버전은 이 Windows 버전에서 실행되지 않습니다", "The new version does not run on this version of Windows");
pub const NETWORK: Text = t("update.reason.network", "업데이트 확인 서버에 연결하지 못했습니다", "Could not connect to the update server");
pub const STREAK: Text = t(
    "update.reason.streak",
    "업데이트 확인이 계속 실패합니다 — 배포 페이지에서 새 설치 파일을 직접 받으세요",
    "Update checks keep failing — download the new installer yourself from the release page",
);
pub const DISK: Text = t("update.reason.disk", "설치 파일을 저장하지 못했습니다", "Could not save the installer");
pub const RECORD: Text = t(
    "update.reason.record",
    "업데이트 기록을 읽지 못해 이번 확인은 건너뛰었습니다",
    "The update record could not be read, so this check was skipped",
);

pub const ENTRIES: &[Text] = &[
    TELEMETRY,
    CARD_TITLE,
    SWITCH_LABEL,
    SWITCH_HINT,
    STATUS_NO_SOURCE,
    STATUS_OFF,
    STATUS_NEVER,
    STATUS_CHECKING,
    STATUS_UP_TO_DATE,
    LAST_CHECK,
    STATUS_AVAILABLE,
    NOTES_LABEL,
    STATUS_DOWNLOADING,
    STATUS_READY,
    STATUS_LATER,
    LAUNCH_FAILED,
    BTN_CHECK,
    BTN_INSTALL,
    BTN_LATER,
    BTN_RESTART,
    RUNNING_VERSION,
    INSTALLED_VERSION,
    NOT_INSTALLED,
    ELSEWHERE,
    BANNER,
    CHECK_TOO_SOON,
    CHECK_BUSY,
    INSTALL_OFF,
    INSTALL_NOT_OFFERED,
    INSTALL_BUSY,
    RESTART_NOT_POSSIBLE,
    UNAVAILABLE,
    HOST_MISMATCH,
    SIGNATURE_INVALID,
    DOWNGRADE,
    HASH_MISMATCH,
    OS_TOO_OLD,
    NETWORK,
    STREAK,
    DISK,
    RECORD,
];
