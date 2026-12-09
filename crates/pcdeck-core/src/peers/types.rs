//! 내 기기 데이터 어휘 (R5-T4 — 03 §4.3 `devices`·`pairing_attempts` CHECK 와 1:1, PAIRING-SPEC v0.2.3 §8).
//!
//! | 항목 | 원본 |
//! |---|---|
//! | [`TrustState`]·[`PermLevel`]·[`Transport`]·[`PairingRole`]·[`PairingResult`] | 03 §4.3 CHECK 값(순서까지 — `tests/doc_contract.rs` 가 대조) |
//! | [`PeerEventName`]·[`RejectReason`] | 03 §4.5 `peer_event.event`·`peer_rejected.reason` |
//! | [`MsgType`]·[`MsgSpec`] | 사양 §8.1·§8.2 메시지 표(닫힌 열거형 — 없는 값은 `UNSUPPORTED_TYPE`, §8.3)·§8.5 권한 3단계·§7.3 ⑤ 시각 검사 대상 |
//! | [`StateResponse`] | 사양 §8.1 `state_request` 응답 + `perm_granted`(SECURITY-REVIEW-1b N-09 수용) |
//! | [`PEER_PORT_KEY`] | 설정 키 `peer_port`(MASTERPLAN-R5 D-1.2 — 범위 1024~49151, 기본값은 T5 가 정함) |
//! | [`PEER_LAN_LISTEN_KEY`] | 설정 키 `peer_lan_listen`("같은 공유기에서도 연결 받기", 사양 §4.6 — 기본 `0`, R5-T6b) |
//!
//! **권한 비교는 순위 정수로만 한다**(N-12, 사양 §6.8): 저장 문자열을 사전순으로 비교하면 `control` < `relay` < `view` 라
//! "보기만" 이 모두를 통과한다. [`PermLevel`] 은 `PartialOrd`/`Ord` 를 일부러 두지 않는다 — 비교는 [`PermLevel::rank`]·
//! [`PermLevel::allows`] 뿐이다. DB 의 `'none'` 은 T3 [`Permission`] 에 없으므로 어떤 요구 권한도 만족하지 못한다.

use super::Permission;

macro_rules! str_enum {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $var:ident = $s:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($(#[$vm])* $var),+ }

        impl $name {
            /// 03 원문 순서 그대로.
            pub const ALL: &'static [$name] = &[$($name::$var),+];

            /// 저장·전송 문자열.
            pub const fn as_str(self) -> &'static str {
                match self { $($name::$var => $s),+ }
            }

            /// 문자열 → 값. 어휘 밖이면 `None`.
            pub fn parse(s: &str) -> Option<$name> {
                Self::ALL.iter().copied().find(|v| v.as_str() == s)
            }
        }
    };
}

str_enum! {
    /// `devices.trust_state` (03 §4.3 — P-27 로 `'pending'` 추가, 사양 §4.6 O-4).
    TrustState {
        /// 이 PC 자신의 행(`is_self=1`).
        SelfDevice = "self",
        Trusted = "trusted",
        /// 해제됨(행 유지 — 기록·다시 연결 표시용).
        Revoked = "revoked",
        /// 조이너가 `ack` 를 보낸 뒤 첫 IK 요청 성공 전. 소켓 조건·다시 찾기 태그·`K_loc` 계산에서 제외(사양 §4.6).
        Pending = "pending",
    }
}

str_enum! {
    /// `devices.perm_peer_to_me`·`perm_me_to_peer` (03 §4.3 — P-21 로 `'relay'` 추가). 비교는 [`PermLevel::rank`] 로만.
    PermLevel {
        /// 아무 요청도 받지 않음(DDL 기본값). 페어링한 기기는 최소 `view`.
        None = "none",
        View = "view",
        Relay = "relay",
        Control = "control",
    }
}

str_enum! {
    /// `devices.transport` (03 §4.3).
    Transport {
        Lan = "lan",
        /// 사용자가 주소를 직접 입력해 맺은 기기 — CGNAT·고유 로컬 출발 연결은 이 기기만 인증 뒤 판정을 통과(사양 §4.2).
        ManualAddress = "manual_address",
        Relay = "relay",
    }
}

str_enum! {
    /// `pairing_attempts.role` (03 §4.3).
    PairingRole {
        Host = "host",
        Joiner = "joiner",
    }
}

str_enum! {
    /// `pairing_attempts.result` (03 §4.3).
    PairingResult {
        Pending = "pending",
        Approved = "approved",
        Rejected = "rejected",
        Expired = "expired",
        Locked = "locked",
        Cancelled = "cancelled",
        WrongCode = "wrong_code",
    }
}

str_enum! {
    /// `event_log` `peer_event` 의 `event` 값 (03 §4.5 — P-26 으로 `key_replaced` 추가).
    PeerEventName {
        Paired = "paired",
        Revoked = "revoked",
        RevokedByPeer = "revoked_by_peer",
        HqSet = "hq_set",
        HqAnnounced = "hq_announced",
        PairWrongCode = "pair_wrong_code",
        /// "기기 열쇠를 읽을 수 없음" 상태에서 [새 열쇠 만들기](사양 §3.1·§12.3).
        KeyReplaced = "key_replaced",
    }
}

str_enum! {
    /// `event_log` `peer_rejected` 의 `reason` 값 (03 §4.5 — P-15, 사양 §13·§7.1·§7.4).
    RejectReason {
        /// 허용 안 된 주소(§4.2).
        Address = "address",
        /// 핸드셰이크 실패(복호·DH 검사).
        Handshake = "handshake",
        /// 모르는 키(`devices` 에 없음).
        UnknownDevice = "unknown_device",
        /// 세션 중 프레임 오류(복호 실패·길이).
        Frame = "frame",
    }
}

impl PermLevel {
    /// 순위 정수: none 0 < view 1 < relay 2 < control 3 (N-12).
    pub const fn rank(self) -> u8 {
        match self {
            PermLevel::None => 0,
            PermLevel::View => 1,
            PermLevel::Relay => 2,
            PermLevel::Control => 3,
        }
    }

    /// T3 [`Permission`] 으로. `'none'` 은 `None`.
    pub const fn as_permission(self) -> Option<Permission> {
        match self {
            PermLevel::None => None,
            PermLevel::View => Some(Permission::View),
            PermLevel::Relay => Some(Permission::Relay),
            PermLevel::Control => Some(Permission::Control),
        }
    }

    pub const fn from_permission(p: Permission) -> PermLevel {
        match p {
            Permission::View => PermLevel::View,
            Permission::Relay => PermLevel::Relay,
            Permission::Control => PermLevel::Control,
        }
    }

    /// 이 단계가 `required` 이상인가 — 순위로만 비교한다. `'none'` 은 언제나 거짓.
    pub const fn allows(self, required: Permission) -> bool {
        match self.as_permission() {
            Some(p) => p.at_least(required),
            None => false,
        }
    }
}

/// 받는 쪽 허용 스위치(사양 §9 — `devices.allow_remote_cleanup`·`allow_remote_power`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Switch {
    Cleanup,
    Power,
}

/// 메시지를 받는 쪽이 요구하는 것(사양 §8.1·§8.2 권한 열).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Requirement {
    /// `trusted` 이면 누구나(`unpair_notice`).
    AnyTrusted,
    /// 받는 쪽 `perm_peer_to_me` 가 이 단계 이상(순위 비교).
    AtLeast(Permission),
}

/// 어느 회차가 실행까지 만드는가(사양 §8.1 = R5, §8.2 = R5b — R5 는 처리 순서 ⑧ 까지만, 그 뒤 `UNSUPPORTED_TYPE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    R5,
    R5b,
}

/// 메시지 종류 한 줄의 규칙.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MsgSpec {
    pub required: Requirement,
    /// 권한과 별개로 켜져 있어야 하는 받는 쪽 스위치(⑧).
    pub switch: Option<Switch>,
    pub phase: Phase,
}

str_enum! {
    /// 기기 간 메시지 종류(사양 §8.1·§8.2 — 닫힌 열거형. 여기 없는 값은 `UNSUPPORTED_TYPE`, §8.3. 화면 보기·파일·프로세스
    /// 실행·설정 변경·권한/스위치 변경·대기 시작 종류는 없다).
    MsgType {
        Ping = "ping",
        StateRequest = "state_request",
        PresetListRequest = "preset_list_request",
        HqAnnounce = "hq_announce",
        UnpairNotice = "unpair_notice",
        WakeRelayRequest = "wake_relay_request",
        NeighborProbeRequest = "neighbor_probe_request",
        CleanupSummaryRequest = "cleanup_summary_request",
        ModeApplyRequest = "mode_apply_request",
        ModeRevertRequest = "mode_revert_request",
        CleanupExecuteRequest = "cleanup_execute_request",
        PowerRequest = "power_request",
    }
}

impl MsgType {
    /// 종류별 요구 권한·스위치·회차 — 사양 §8.1·§8.2 표, §8.5 ① 결재(3단계).
    pub const fn spec(self) -> MsgSpec {
        use Permission::{Control, Relay, View};
        const fn s(required: Requirement, switch: Option<Switch>, phase: Phase) -> MsgSpec {
            MsgSpec { required, switch, phase }
        }
        match self {
            MsgType::Ping => s(Requirement::AtLeast(View), None, Phase::R5),
            MsgType::StateRequest => s(Requirement::AtLeast(View), None, Phase::R5),
            MsgType::PresetListRequest => s(Requirement::AtLeast(View), None, Phase::R5),
            MsgType::HqAnnounce => s(Requirement::AtLeast(View), None, Phase::R5),
            MsgType::UnpairNotice => s(Requirement::AnyTrusted, None, Phase::R5),
            MsgType::WakeRelayRequest => s(Requirement::AtLeast(Relay), None, Phase::R5),
            MsgType::NeighborProbeRequest => s(Requirement::AtLeast(Relay), None, Phase::R5),
            MsgType::CleanupSummaryRequest => s(Requirement::AtLeast(Control), None, Phase::R5),
            MsgType::ModeApplyRequest => s(Requirement::AtLeast(Control), None, Phase::R5b),
            MsgType::ModeRevertRequest => s(Requirement::AtLeast(Control), None, Phase::R5b),
            MsgType::CleanupExecuteRequest => s(Requirement::AtLeast(Control), Some(Switch::Cleanup), Phase::R5b),
            MsgType::PowerRequest => s(Requirement::AtLeast(Control), Some(Switch::Power), Phase::R5b),
        }
    }

    /// "제어성" 종류인가 = 요구 권한이 `view` 보다 높다(`relay`·`control` 종류 전부). 이 종류만 시각 검사(±10분,
    /// `CLOCK_SKEW`)를 한다 — 사양 §7.3 ⑤·§8.4 ⑤, 03 정정 P-22. `unpair_notice`(trusted 면 누구나)는 제어성이 아니다.
    pub const fn is_control_class(self) -> bool {
        match self.spec().required {
            Requirement::AnyTrusted => false,
            Requirement::AtLeast(p) => p.rank() > Permission::View.rank(),
        }
    }

    /// 처리 순서 ⑦ 권한 판정 — 받는 쪽이 그 기기에 준 단계(`perm_peer_to_me`)로. 순위 비교뿐(N-12).
    /// `AnyTrusted` 는 신뢰 상태 판정(③)이 이미 끝났다는 전제에서 참이다.
    pub const fn permitted(self, granted: PermLevel) -> bool {
        match self.spec().required {
            Requirement::AnyTrusted => true,
            Requirement::AtLeast(p) => granted.allows(p),
        }
    }
}

/// 받는 쪽 스위치 상태(`state_request` 응답의 `allows`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Allows {
    pub cleanup: bool,
    pub power: bool,
}

impl Allows {
    pub const OFF: Allows = Allows { cleanup: false, power: false };

    pub const fn get(self, switch: Switch) -> bool {
        match switch {
            Switch::Cleanup => self.cleanup,
            Switch::Power => self.power,
        }
    }
}

/// `state_request` 응답 payload (사양 §8.1 — 03 IF-03 목록, 숫자는 정수만 — `commit_ratio_milli` 천분율 P-8).
/// `perm_granted` = **받는 쪽이 요청자에게 준 단계**(SECURITY-REVIEW-1b N-09 수용, CTO 결정 2026-11-18). 요청자는 성공 응답 때
/// 자기 `perm_me_to_peer` 를 이 값으로 갱신한다(`store::update_perm_me_to_peer`) — **표시·경로 선택용, 판정 불사용**
/// (판정은 언제나 받는 쪽 ⑦). JSON 해석·검증은 T6.
///
/// **R5-T6b — 측정 값은 null 일 수 있다**: 받는 쪽이 그 값을 지금 모르면(수집기 표본 없음·읽기 실패·공급원 없음) 0 으로 꾸미지
/// 않고 JSON `null` 을 보낸다 — `commit_ratio_milli`·`avail_phys_bytes`·`disk_free_bytes`·`disk_total_bytes`·`cpu_percent`·
/// `os_build`·`open_window_count`(`Option`). `active_mode_name` 의 null 은 원래대로 "켜진 모드 없음". `protected_running` 은 null 이
/// 아니라 판정을 못 하면 참(03 F-19.2). 키 자체는 언제나 있다(허용 키 전부 — §7.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateResponse {
    pub display_name: String,
    pub commit_ratio_milli: Option<u32>,
    pub avail_phys_bytes: Option<u64>,
    pub disk_free_bytes: Option<u64>,
    pub disk_total_bytes: Option<u64>,
    pub cpu_percent: Option<u32>,
    pub active_mode_name: Option<String>,
    pub uptime_ms: u64,
    pub app_version: String,
    pub os_build: Option<String>,
    pub mac_addresses: Vec<String>,
    pub open_window_count: Option<u32>,
    pub protected_running: bool,
    pub allows: Allows,
    pub listen_port: u16,
    pub perm_granted: Permission,
}

/// `state_request` 응답의 허용 키 전부(허용 키 밖 = `INVALID_REQUEST`, 사양 §7.2). `allows` 안은 [`STATE_RESPONSE_ALLOWS_KEYS`].
pub const STATE_RESPONSE_KEYS: &[&str] = &[
    "display_name",
    "commit_ratio_milli",
    "avail_phys_bytes",
    "disk_free_bytes",
    "disk_total_bytes",
    "cpu_percent",
    "active_mode_name",
    "uptime_ms",
    "app_version",
    "os_build",
    "mac_addresses",
    "open_window_count",
    "protected_running",
    "allows",
    "listen_port",
    "perm_granted",
];

pub const STATE_RESPONSE_ALLOWS_KEYS: &[&str] = &["cleanup", "power"];

/// `perm_granted` 로 올 수 있는 값 — 페어링한 기기에게 주는 단계는 최소 `view`(`'none'` 은 오지 않는다).
pub fn parse_perm_granted(s: &str) -> Option<Permission> {
    PermLevel::parse(s).and_then(PermLevel::as_permission)
}

/// 설정 키 `peer_port`(MASTERPLAN-R5 D-1.2). 소비 모듈 = peers 수신기([`crate::settings::defs::CONSUMER_PEERS`]).
pub const PEER_PORT_KEY: &str = "peer_port";

/// 설정 키 `peer_lan_listen` — "같은 공유기에서도 연결 받기"(사양 §4.6 제품 결정 "LAN 받기 = 기본 끔", R5-T6b). `"0"`·`"1"`, 기본
/// `"0"`. 소비 모듈 = peers 수신기 — 켜면 물리 LAN 주소에도 수신 소켓(첫 방화벽 창 1회), 끄면 그 소켓을 닫는다. 수신기가 실행
/// 상태에 반영한 뒤 ack(IF-08 — `peers::store::ack_lan_listen`).
pub const PEER_LAN_LISTEN_KEY: &str = "peer_lan_listen";
/// `peer_lan_listen` 기본값(끔).
pub const PEER_LAN_LISTEN_DEFAULT: &str = "0";
/// IANA 등록 범위 아래·위 끝(사양 §4.1 — "49151 이하", 임시 포트 49152~ 와 겹치지 않게).
pub const PEER_PORT_MIN: u16 = 1024;
pub const PEER_PORT_MAX: u16 = 49151;
/// `peer_port` 의 미정 값 = 빈 문자열 = "코드 기본 포트를 쓴다". **기본 번호는 T5 가 IANA 미할당 번호에서 근거와 함께 정한다**
/// (MASTERPLAN-R5 D-4 — 이 회차는 번호를 짓지 않는다).
pub const PEER_PORT_UNSET: &str = "";

/// `peer_port` 값 해석: `Ok(None)` = 미정(코드 기본), `Ok(Some(p))` = 1024~49151, `Err(())` = 그 밖.
#[allow(clippy::result_unit_err)]
pub fn parse_peer_port(v: &str) -> Result<Option<u16>, ()> {
    if v == PEER_PORT_UNSET {
        return Ok(None);
    }
    if v.is_empty() || v.len() > 5 || !v.bytes().all(|b| b.is_ascii_digit()) || (v.len() > 1 && v.starts_with('0')) {
        return Err(());
    }
    let n: u32 = v.parse().map_err(|_| ())?;
    if n < u32::from(PEER_PORT_MIN) || n > u32::from(PEER_PORT_MAX) {
        return Err(());
    }
    u16::try_from(n).map(Some).map_err(|_| ())
}
