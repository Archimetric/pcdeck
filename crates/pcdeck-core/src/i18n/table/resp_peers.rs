//! 코어 응답·오류의 구체 문구 — 내 기기(페어링·연결·깨우기·권한) (R13 T-B4a, `peers::*`·`ipc::peers`).
//!
//! 한국어는 옮기기 전 코어 글자 그대로다(PAIRING-SPEC §6.2 P3·N-07, 03 IF-04 원문 — `tests/peers_*.rs` 가 대조). 단추 이름(`[새 코드 만들기]`·
//! `[취소]`·`[새 기기 추가]`)의 영어는 대시보드 `dash.peers.*` 와 같은 글자다. 이름 붙은 상수는 코어가 `.ko`(호환 상수)로 가리킨다.

use crate::i18n::text::{Text, t};

/// 조이너 실패 문구(§6.2 P3 — 어느 쪽이 틀렸는지 구분하지 않음)
pub const JOINER_FAIL: Text = t(
    "peers.joiner_fail",
    "연결하지 못했습니다. 호스트 PC 에서 [새 코드 만들기] 를 누른 뒤 새 코드를 입력하세요. 호스트 화면에 '누군가 잘못된 코드를 입력했습니다' 경고가 없었다면 다른 PC 가 중간에 끼어들었을 수 있습니다.",
    "Could not connect. On the host PC, press [Create a new code] and enter the new code. If the host screen did not warn that someone entered a wrong code, another PC may have stepped in between.",
);
/// 같은 꼬리표 두 주소(N-07)
pub const DUPLICATE_TAG: Text = t(
    "peers.duplicate_tag",
    "같은 표시를 가진 PC 가 둘 있습니다 — 다른 PC 가 흉내 내고 있을 수 있습니다. 호스트 PC 의 주소를 직접 입력하세요",
    "Two PCs show the same tag — another PC may be imitating it. Enter the host PC's address yourself",
);
/// 찾은 목록이 비었을 때(03 IF-04 + 방화벽·AP 격리 한 줄)
pub const EMPTY_LIST: Text = t(
    "peers.empty_list",
    "같은 네트워크에 대기 중인 PC 가 없습니다. 주소를 아는 경우 직접 입력하세요. (호스트 PC 의 방화벽이나 공유기의 기기 격리 설정 때문에 보이지 않을 수도 있습니다)",
    "No PC is waiting on the same network. If you know the address, enter it yourself. (The host PC's firewall or the router's device isolation setting may hide it)",
);
/// 정규화 결과가 빈 이름(§21 ⑥)
pub const EMPTY_NAME: Text = t("peers.empty_name", "이름 없음", "No name");
/// 인증 전 이름 꼬리표(§21)
pub const UNVERIFIED_TAG: Text = t("peers.unverified_tag", "(확인 안 된 이름)", "(unverified name)");

pub const ENTRIES: &[Text] = &[
    JOINER_FAIL,
    DUPLICATE_TAG,
    EMPTY_LIST,
    EMPTY_NAME,
    UNVERIFIED_TAG,
    t("peers.enter_six_digits", "6자리 숫자를 입력하세요", "Enter the 6-digit number"),
    // 조이너 실패 이유(`JoinFail::text`)
    t("peers.join.unreachable", "그 PC 에 연결하지 못했습니다 — 그 PC 에서 [새 기기 추가] 가 열려 있는지 확인하세요", "Could not connect to that PC — check that [Add a new device] is open on it"),
    t("peers.join.not_approved", "연결이 승인되지 않았습니다", "The connection was not approved"),
    t("peers.join.host_save_failed", "상대 PC 가 저장하지 못했습니다 — 다시 연결하세요", "The other PC could not save it — connect again"),
    t("peers.join.cancelled", "취소했습니다", "Cancelled"),
    t("peers.join.internal", "내부 오류로 연결하지 못했습니다", "Could not connect because of an internal error"),
    // `PeerError`
    t("peers.err.key_unreadable", "기기 열쇠를 읽을 수 없습니다", "The device key cannot be read"),
    t("peers.err.not_found", "그 기기 또는 진행 중인 연결이 없습니다", "That device or connection in progress does not exist"),
    t("peers.err.locked", "잠김 — {s}초 뒤 또는 [새 코드 만들기]", "Locked — wait {s} s or press [Create a new code]"),
    t("peers.err.unreachable", "응답이 없습니다", "No response"),
    t("peers.err.remote", "상대가 거절했습니다({code})", "The other PC refused ({code})"),
    t("peers.err.internal", "내부 오류({m})", "Internal error ({m})"),
    t("peers.err.no_key_yet", "아직 이 PC 의 기기 열쇠가 없습니다", "This PC does not have a device key yet"),
    t("peers.err.host_busy", "다른 기기와 연결하는 중입니다 — 먼저 [취소]", "Connecting to another device — press [Cancel] first"),
    t("peers.err.port_failed", "연결 받기 포트를 열지 못했습니다 — 잠시 뒤 다시 시도하세요(30초 뒤 자동 재시도)", "Could not open the port for incoming connections — try again in a moment (it retries automatically in 30 seconds)"),
    t("peers.err.no_address", "연결을 받을 주소가 없습니다 — '같은 공유기에서도 연결 받기' 를 켜거나 Tailscale 을 켠 뒤 다시 누르세요", "There is no address to accept connections — turn on 'Also accept connections on the same router' or start Tailscale, then press again"),
    t("peers.err.not_waiting", "대기 중이 아닙니다", "Not waiting"),
    t("peers.err.no_approval", "승인 창이 열려 있지 않습니다", "The approval window is not open"),
    t("peers.err.joiner_busy", "이미 다른 PC 와 연결하는 중입니다 — 먼저 [취소]", "Already connecting to another PC — press [Cancel] first"),
    t("peers.err.enter_address", "주소를 입력하세요", "Enter an address"),
    t("peers.err.stopping", "서비스가 멈추는 중입니다", "The service is stopping"),
    t("peers.err.not_code_step", "지금은 코드를 입력하는 단계가 아닙니다", "This is not the step for entering the code"),
    t("peers.err.revoked", "연결이 해제된 기기입니다", "This device was disconnected"),
    t("peers.err.key_readable", "열쇠를 읽을 수 있는 상태에서는 새 열쇠를 만들지 않습니다", "A new key is not made while the key can still be read"),
    t("peers.err.perm_values", "권한은 보기만·깨우기 대행까지·제어까지 중 하나입니다", "The permission must be one of view only, up to waking on its behalf, or up to control"),
    t("peers.err.not_connected", "연결된 기기가 아닙니다", "Not a connected device"),
    t("peers.err.wake_not_yet", "이 PC 가 한 번 켜져 연결된 뒤에야 깨울 수 있습니다", "This PC can be woken only after it has been on and connected once"),
    t("peers.err.wake_none", "깨울 수 있는 PC 가 같은 네트워크에 없습니다", "No PC on the same network can wake it"),
    t("peers.err.wake_connected_only", "연결된 기기만 깨울 수 있습니다", "Only connected devices can be woken"),
    t("peers.err.wake_relay_failed", "대행 PC 가 깨우지 못했습니다", "The relay PC could not wake it"),
];
