//! 오류 코드의 사람용 문구 (03 §5.1 — 34 코드, R12-T1b `TOOLS_TIMEOUT`·R12-T3 `APP_RUNNING`·`APP_REMOVE_FAILED` 포함). 키 = `error.<코드를 소문자로>`.
//!
//! 한국어는 `ErrorCode::message_ko()` 와 글자까지 같아야 한다(시험이 대조 — 코드의 기본 문구가 한 곳에서 어긋나지 않게).
//! v1.2 코드 8종의 영어는 03 §5.1 의 쌍(RISK_NOT_CONFIRMED·ELEVATION_DECLINED)을 그대로 쓰고 나머지는 같은 뜻으로 새로 적었다
//! (F-36.5 — 위험을 약하게 표현하지 않는다). 도우미는 화면이 없어 코드만 돌려주고 이 표에서 코어가 문구를 찾는다(IF-13).

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t("error.auth_failed", "이 기기를 확인하지 못했습니다", "This device could not be verified"),
    t("error.unknown_device", "등록되지 않은 기기입니다", "This device is not registered"),
    t("error.revoked", "연결이 해제된 기기입니다. 다시 연결하려면 새로 페어링하세요", "This device was disconnected. To connect it again, pair it again"),
    t("error.replay", "이미 처리된 요청입니다", "This request was already handled"),
    t("error.clock_skew", "두 PC 의 시계를 맞춰 주세요", "Please set the clocks on both PCs to the same time"),
    t("error.permission_denied", "이 기기에는 제어 권한이 없습니다", "This device does not have permission to control this PC"),
    t("error.busy", "지금 다른 작업을 하는 중입니다", "Another task is running right now"),
    t("error.unsupported_version", "상대 pcdeck 을 업데이트해 주세요", "Please update pcdeck on the other PC"),
    t("error.unsupported_type", "상대 pcdeck 을 업데이트해 주세요", "Please update pcdeck on the other PC"),
    t("error.invalid_request", "요청 형식이 올바르지 않습니다", "The request is not in a valid format"),
    t("error.address_not_allowed", "이 주소로는 연결할 수 없습니다 — 같은 네트워크 또는 등록한 주소만 가능", "Cannot connect to this address — only the same network or a registered address is allowed"),
    t("error.rate_limited", "잠시 후 다시 시도하세요", "Please try again in a moment"),
    t("error.local_refused", "상대 PC 에서 거절했습니다", "The other PC declined the request"),
    t("error.timeout", "응답이 없습니다(꺼져 있거나 네트워크 문제)", "No response (the PC may be off, or there is a network problem)"),
    t("error.internal", "문제가 생겼습니다. 기록을 확인하세요", "Something went wrong. Check the log"),
    t("error.not_allowed_by_peer", "상대 PC 에서 이 기능을 허용하지 않았습니다 — 그 PC 의 '내 기기' 화면에서 켤 수 있습니다", "The other PC has not allowed this feature — it can be turned on in that PC's My Devices screen"),
    t("error.preview_expired", "미리보기가 오래됐습니다. 다시 미리보기를 받아 주세요", "The preview is out of date. Please preview again"),
    t("error.elevation_required", "이 PC 에서는 관리자 권한 없이 할 수 없습니다. 그 PC 앞에서 직접 하세요", "This cannot be done on this PC without administrator permission. Do it at that PC"),
    t("error.quarantine_root_required", "격리 보관함 위치를 먼저 골라 주세요", "Choose a location for the quarantine vault first"),
    t("error.volume_detached", "보관함 드라이브가 분리되어 있습니다 — 연결하면 복원할 수 있습니다", "The vault drive is disconnected — reconnect it to restore"),
    t("error.client_not_running", "OneDrive 가 꺼져 있어 지금은 공간이 줄지 않습니다 — 켠 뒤 다시 시도하세요", "OneDrive is not running, so no space is freed right now — start it and try again"),
    t("error.not_under_root", "그 경로는 이 클라우드 폴더 안이 아닙니다", "That path is not inside this cloud folder"),
    t("error.root_not_found", "클라우드 폴더를 찾지 못했습니다", "The cloud folder could not be found"),
    t("error.risk_not_confirmed", "위험 항목은 경고 창에서 확인해야 실행됩니다", "High-risk items need confirmation in the warning dialog"),
    t("error.elevation_declined", "권한 확인을 취소해 아무것도 바꾸지 않았습니다", "Permission was declined, so nothing was changed"),
    t("error.helper_rejected", "요청을 실행하지 않았습니다(내부 검사 거부) — 기록을 확인하세요", "The request was not carried out (rejected by an internal check) — check the log"),
    t("error.helper_unavailable", "관리자 도우미가 없거나 바뀌어 있어 실행하지 않았습니다 — pcdeck 을 다시 설치하세요", "The administrator helper is missing or has been changed, so nothing was done — reinstall pcdeck"),
    t("error.catalog_mismatch", "pcdeck 구성 요소 버전이 맞지 않습니다 — 다시 설치하세요", "The pcdeck components are different versions — reinstall pcdeck"),
    t("error.not_applied", "적용되지 않았습니다(Windows 가 값을 바꾸지 않음)", "Not applied (Windows did not change the value)"),
    t("error.unsupported_here", "이 PC 에서는 적용되지 않는 항목입니다", "This item does not apply on this PC"),
    t("error.protected_target", "작업 연결 보호 목록에 있어 바꿀 수 없습니다", "It is in Always-protected apps, so it cannot be changed"),
    // R12-T1b(SPEC-R12 M-10) — 03 §5.1 `[R12-T1b]` 행의 쌍과 글자까지 같다
    t("error.tools_timeout", "아직 끝나지 않았습니다 — 끝나면 변경 기록에 남습니다. 잠시 뒤 목록을 다시 보세요", "Not finished yet — it will be in the change history when it ends. Check the list again in a moment"),
    // R12-T3(SPEC-R12 D-2·D-3) — 03 §5.1 `[R12-T3]` 행의 쌍과 글자까지 같다
    t("error.app_running", "앱이 실행 중이라 제거하지 않았습니다 — 먼저 앱을 닫으세요", "The app is running, so it was not removed — close the app first"),
    t("error.app_remove_failed", "Windows 가 이 앱의 제거를 거부했습니다 — 제거할 수 없는 앱으로 표시합니다", "Windows refused to remove this app — it will be marked as not removable"),
];
