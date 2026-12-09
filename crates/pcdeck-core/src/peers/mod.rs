//! 내 기기 — 페어링·연결 (원장 R-007, MASTERPLAN-R5, 사양 SSOT = `docs/r5/PAIRING-SPEC.md` v0.2.3).
//!
//! T3 = 암호 기반과 코드 확인 상태 기계, T4 = 데이터·키·주소·글자, T5 = 전송·발견, T6 = 절차·메시지·처리기·주기·깨우기·해제·
//! IF-09·서비스 시작/종료. UI 는 T7.
//!
//! | 모듈 | 내용 | 회차 |
//! |---|---|---|
//! | [`crypto`] | CNG 래퍼(X25519·AES-256-GCM·SHA-256·HMAC·난수) · Noise XX/IK 상태 기계 · `K_loc` | T3 |
//! | [`pairing`] | 코드 확인 20라운드 순수 상태 기계 · 호스트(`host`)·조이너(`joiner`) 흐름 | T3 · T6 |
//! | [`types`] | 03 CHECK 1:1 열거형 · 메시지 종류·요구 권한·제어성 표 · `state_request` 응답(`perm_granted`) · `peer_port` | T4 |
//! | [`store`] | `devices`·`pairing_attempts` 읽기·쓰기(권한·스위치 쓰기 한 곳, 페어링 성공 카운터 0, `pending` 전이) | T4 |
//! | [`keys`] | 기기 키 파일(DPAPI, 104바이트 개인 블롭) · "읽을 수 없음" 판정(조용한 재생성 금지) | T4 |
//! | [`addr`] | 허용 주소 판정(`::ffff:` 정규화 · 범위 · 머리말 · 인증 뒤 · Tailscale 첫 페어링 창) | T4 · T6 |
//! | [`text`] | 상대가 준 글자 정규화(§21) | T4 |
//! | [`net`] | 어댑터 주소 열거·bind 계획 · 수신 소켓 직접 생성 · 프레이밍 · TCP 수신(한도·머리말 판정)·연결 · UDP 수신 | T5 |
//! | [`discover`] | `PAIR_QUERY`·`PAIR_ANSWER`·`LOCATE_*` · 대기 꼬리표 · 응답기 · 질의자 | T5 |
//! | [`wire`] | 봉투·페어링 메시지 엄격 해석(중복 키·정수 범위) | T6 |
//! | [`handler`] | 받는 쪽 처리 순서 ①~⑪ · R5 메시지 실행 · R5b 는 ⑧ 까지 · 상대발 알림 1분 합치기 | T6 |
//! | [`poll`] | 요청자(IK·카운터·직렬화) · 상태 교환 주기 · 오프라인 · 다시 찾기 · `pending` 확인 | T6 |
//! | [`wake`] | 매직 패킷 · 직접/대행 · 켜짐 확인 90초(`ResolveIpNetEntry2` 1순위) | T6 |
//! | [`revoke`] | [연결 끊기] · 해제당함 · [새 열쇠 만들기] · 갱신(문·`K_loc`·소켓 조건·주기 처리용 기기 수) | T6 · T6b |
//! | [`local`] | 로컬 상태 읽기(수집기 CPU 표본·켜진 모드 이름·마지막 `rules` 스캔 요약 — 앱 공급원이 쓴다, 쓰기 0) | T6b |
//!
//! **서비스**([`PeerService`]) — 이 파일. 시작·종료, 소켓 조건 재평가(§4.1 D-7: 대기 중 또는 `trusted` 1개 이상, 그리고 열쇠를 읽을
//! 수 있음), 1분마다 `peer_rejected` 기록(T5 `take_rejections`), 포트를 모두 못 잡았을 때 30초 뒤 재시도(래치 아님), 주기 처리.
//! 새 데이터 폴더(키 없음·연결 기기 없음)에서는 시작해도 **키 생성·소켓·DB 쓰기 0**(§3.1 P-1·AC-70) — 키는 첫 [새 기기 추가]·
//! 첫 [연결할 기기 찾기]에서 만든다. 어댑터 변화에 따른 bind 재계획은 최소(시작 때 + 소켓 조건이 바뀔 때 + "같은 공유기에서도
//! 연결 받기" 를 바꿀 때 + 수동 재시도).
//!
//! **유휴 비용 0(R5-T6b)**: 주기 처리가 할 일이 없으면(`trusted`·`pending` 기기 0, 호스트 대기·잠금 없음, 포트 재시도 없음,
//! 알림 합치기 창 없음 — [`PeerCore::is_idle`]) 배경 스레드는 250 ms 마다 깨지 않고 잠든다 — 상태 교환 판정의 1초 DB 읽기도 0.
//! 깨우는 곳: 소켓 조건 재평가(페어링 대기 시작·취소·[새 코드 만들기]·기기 추가·해제·`pending` 판정이 모두 지난다)·알림·화면의
//! 빠른 주기·종료. 잠금 10분·대기 120초 만료는 그 상태가 유휴를 막으므로 주기 처리가 계속 돈다(래치 없음).
//!
//! **"같은 공유기에서도 연결 받기"(R5-T6b)** = 설정 `peer_lan_listen`(기본 `0`). 시작 때 읽기만 하고(DB 쓰기 0), 바꾸면 저장 →
//! 소켓 재계획 → IF-08 ack([`PeerCore::set_lan_enabled`]). 일반 설정 경로(`config.set`)로 바뀐 값은 [`PeerCore::settings_changed`].
//!
//! 시계·주변 환경(어댑터·매직 패킷·켜짐 판정·로컬 상태)은 주입할 수 있다 — 운영 진입점 [`PeerService::start`] 는 실제 것만 쓰고,
//! 주입 진입점 [`PeerService::start_with`] 는 시험 기능 `test-loopback` 빌드에만 있다(D-18 "주입 시계는 시험 전용 경로").

pub mod addr;
pub mod crypto;
pub mod discover;
pub mod handler;
pub mod keys;
pub mod local;
pub mod net;
pub mod pairing;
pub mod poll;
pub mod revoke;
pub mod store;
pub mod text;
pub mod types;
pub mod wake;
pub mod wire;

use std::collections::HashMap;
use std::fmt;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::db::Database;
use crate::error::{CoreError, ErrorCode};
use crate::home::DataHome;
use discover::{QueryTiming, Responder, ResponderLimits};
use keys::{DeviceKey, KeyState, Unreadable};
use net::tcp::{ConnHandler, Gate, IncomingConn, ListenerConfig, PeerListener};
use net::udp::UdpReceiver;
use net::{BindError, Limits, MonoClock, SocketPlan, WallClock};
use pairing::passkey::FailedCodes;
use types::{PEER_PORT_KEY, TrustState};

/// 시험 전용 기능 `test-vectors` 빌드 표시 — release 결과물 검사(`tools/check_forbidden_calls.py`)가 이 문자열로 그런 빌드를
/// 찾는다. 결과물에 남기는 자리는 늘 링크되는 `settings::defs` 의 `peer_port` 검사 함수다.
#[cfg(feature = "test-vectors")]
pub const TEST_VECTORS_BUILD_MARKER: &str = "PCDECK_TEST_VECTORS_BUILD";

/// 시험 전용 기능 `test-loopback` 빌드 표시(위와 같은 방식).
#[cfg(feature = "test-loopback")]
pub const TEST_LOOPBACK_BUILD_MARKER: &str = "PCDECK_TEST_LOOPBACK_BUILD";

/// 권한 단계(S-05 결재 — 3단계, 사양 §8.5). **비교는 순위 정수로만 한다**(N-12, 사양 §6.8): 문자열 사전순이면
/// `control` < `relay` < `view` 라 "보기만" 이 모두 통과한다. `PartialOrd`/`Ord` 는 [`Permission::rank`] 순서와 같다
/// (선언 순서 = 순위 순서). 저장 문자열(`'none'` 포함)과의 변환·권한 검사는 [`types::PermLevel`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Permission {
    /// `'view'` — 상태 보기만(새 기기 기본값, TD-4).
    View,
    /// `'relay'` — 깨우기 대행까지.
    Relay,
    /// `'control'` — 제어까지.
    Control,
}

impl Permission {
    /// 순위 정수: view 0 < relay 1 < control 2.
    pub const fn rank(self) -> u8 {
        match self {
            Permission::View => 0,
            Permission::Relay => 1,
            Permission::Control => 2,
        }
    }

    /// `self` 가 `required` 이상인가 — 순위로만 비교한다.
    pub const fn at_least(self, required: Permission) -> bool {
        self.rank() >= required.rank()
    }
}

// ---------------------------------------------------------------- 시간 값 (사양 §4.4·§6·§7.3·§10·§11)

/// 승인 창(§6.2 P4 — 60초).
pub const APPROVAL_MS: u64 = 60_000;
/// 잠금(§6.2 P3a — 10분, 단조 시계).
pub const LOCK_MS: u64 = 600_000;
/// 잠금까지 틀린 횟수(§6.2 P3a — 5).
pub const LOCK_AFTER: i64 = 5;
/// 조이너가 XX 2 를 기다리는 시한(CTO 결정 N-05 — 5초).
pub const JOINER_XX2_MS: u64 = 5_000;
/// 제어성 요청의 시각 허용 폭(§7.3 ⑤ — ±10분).
pub const CLOCK_SKEW_MS: i64 = 600_000;
/// 상태 교환 주기(§11 — 대시보드·패널이 열려 있으면 30초, 아니면 5분).
pub const POLL_FAST_MS: u64 = 30_000;
pub const POLL_SLOW_MS: u64 = 300_000;
/// 연속 실패 이 횟수에 "응답 없음"(§11 — 3).
pub const OFFLINE_AFTER: u32 = 3;
/// 오프라인 뒤 다시 찾기 간격(§5.2 — 5분).
pub const LOCATE_EVERY_MS: u64 = 300_000;
/// 연결 시도 시한(§11 — LAN 3초, 직접 등록 주소 5초).
pub const DIAL_LAN: Duration = Duration::from_secs(3);
pub const DIAL_MANUAL: Duration = Duration::from_secs(5);
/// 포트를 모두 못 잡았을 때 다시 시도(§4.1 — 30초, 래치 아님).
pub const LISTEN_RETRY_MS: u64 = 30_000;
/// `peer_rejected` 집계 창(§13 — 1분).
pub const REJECT_WINDOW_MS: u64 = 60_000;
/// `pending` 확인 재시도 간격(1분 창 안에서).
pub const PENDING_RETRY_MS: u64 = 10_000;
/// 주기 처리 간격(배경 스레드, 실제 시간).
pub const TICK_EVERY: Duration = Duration::from_millis(250);
/// `pairing_attempts` 90일 정리 주기(R5-T8b, T10 F-2 — R4 `claude` 7일 정리와 같은 1시간).
pub const PRUNE_EVERY_MS: u64 = 60 * 60 * 1000;

// ---------------------------------------------------------------- 오류

/// 서비스 오류 — IF-09 응답 코드로 바뀐다([`PeerError::to_core`]). 값(코드·키·주소)을 담지 않는다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeerError {
    /// 기기 열쇠를 읽을 수 없음(§3.1) — [새 열쇠 만들기] 만 가능.
    KeyUnreadable,
    /// 그 기기·세션이 없음.
    NotFound,
    /// 지금 상태에서 할 수 없는 동작(사람이 읽는 이유).
    WrongState(&'static str),
    /// 페어링 잠금 중(§6.2 P3a) — 남은 밀리초.
    Locked { remaining_ms: u64 },
    /// 조이너: 최근 120초 안에 소모된 코드 값(§6.8 C-1).
    CodeRecentlyFailed,
    /// 허용 범위 밖 주소(§4.2 — `ADDRESS_NOT_ALLOWED`).
    AddressNotAllowed,
    /// 연결·핸드셰이크·응답 실패(무응답 포함).
    Unreachable,
    /// 상대가 오류 봉투로 답했다(`CLOCK_SKEW` 면 상대 시각 차이 ms).
    Remote { code: ErrorCode, skew_ms: Option<i64> },
    /// 입력 형식.
    Invalid(&'static str),
    /// 내부 오류(DB·CNG 등 — 사유 이름만).
    Internal(&'static str),
}

impl PeerError {
    /// 사람용 문구(문구 표 `resp_peers.rs` — `WrongState`·`Invalid` 는 그 키를 들고 다닌다).
    pub fn msg(&self) -> crate::i18n::Msg {
        use crate::i18n::Msg;
        match self {
            PeerError::KeyUnreadable => Msg::new("peers.err.key_unreadable"),
            PeerError::NotFound => Msg::new("peers.err.not_found"),
            PeerError::WrongState(key) | PeerError::Invalid(key) => Msg::new(key),
            PeerError::Locked { remaining_ms } => Msg::new("peers.err.locked").with("s", remaining_ms.div_ceil(1000).to_string()),
            PeerError::CodeRecentlyFailed => Msg::new(crate::i18n::table::resp_peers::JOINER_FAIL.key),
            PeerError::AddressNotAllowed => Msg::new("error.address_not_allowed"),
            PeerError::Unreachable => Msg::new("peers.err.unreachable"),
            PeerError::Remote { code, .. } => Msg::new("peers.err.remote").with("code", code.as_str()),
            PeerError::Internal(m) => Msg::new("peers.err.internal").with("m", *m),
        }
    }
}

impl fmt::Display for PeerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.msg().render(crate::i18n::Lang::Ko))
    }
}

impl std::error::Error for PeerError {}

impl PeerError {
    /// IF-09 오류(03 §5.1 코드).
    pub fn to_core(&self) -> CoreError {
        let code = match self {
            PeerError::KeyUnreadable | PeerError::WrongState(_) | PeerError::Locked { .. } | PeerError::CodeRecentlyFailed => {
                ErrorCode::LocalRefused
            }
            PeerError::NotFound | PeerError::Invalid(_) => ErrorCode::InvalidRequest,
            PeerError::AddressNotAllowed => ErrorCode::AddressNotAllowed,
            PeerError::Unreachable => ErrorCode::Timeout,
            PeerError::Remote { code, .. } => *code,
            PeerError::Internal(_) => ErrorCode::Internal,
        };
        CoreError::localized(code, self.msg())
    }
}

// ---------------------------------------------------------------- 주입 가능한 주변 환경

/// 벽시계(유닉스 밀리초) — 봉투 `ts_ms`·기록 시각·다시 찾기 분 구간. 시험은 가짜 값을 넣는다(시스템 시계는 건드리지 않음 — RG5).
pub trait WallMs: Send + Sync {
    fn unix_ms(&self) -> i64;
}

/// 운영 벽시계.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemWallMs;

impl WallMs for SystemWallMs {
    fn unix_ms(&self) -> i64 {
        crate::now_ms()
    }
}

/// T5 응답기가 쓰는 초 단위 벽시계 — 같은 원천에서.
struct WallSecs(Arc<dyn WallMs>);

impl WallClock for WallSecs {
    fn unix_secs(&self) -> u64 {
        u64::try_from(self.0.unix_ms().max(0) / 1000).unwrap_or(0)
    }
}

/// 이 PC 의 LAN IPv4 주소 하나(같은 서브넷 판정·켜짐 확인 어댑터).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LanAddr {
    pub ip: Ipv4Addr,
    pub prefix: u8,
    pub if_index: u32,
}

impl LanAddr {
    /// `target` 이 이 주소의 서브넷 안인가.
    pub fn contains(&self, target: Ipv4Addr) -> bool {
        if self.prefix == 0 || self.prefix > 32 {
            return false;
        }
        let mask = u32::MAX << (32 - u32::from(self.prefix));
        (u32::from(self.ip) & mask) == (u32::from(target) & mask)
    }

    /// 서브넷 브로드캐스트(접두 31·32 는 없음).
    pub fn broadcast(&self) -> Option<Ipv4Addr> {
        net::adapters::subnet_broadcast(self.ip, self.prefix)
    }
}

/// 켜짐 판정 결과(§10.4 ① — `neighbor_probe_request` 응답 값과 같다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Powered {
    Yes,
    No,
    Unknown,
}

impl Powered {
    pub const fn as_str(self) -> &'static str {
        match self {
            Powered::Yes => "yes",
            Powered::No => "no",
            Powered::Unknown => "unknown",
        }
    }

    pub fn parse(s: &str) -> Option<Powered> {
        [Powered::Yes, Powered::No, Powered::Unknown].into_iter().find(|p| p.as_str() == s)
    }
}

/// 네트워크 주변(어댑터·방송·매직 패킷·켜짐 판정·이름 해석). 운영 = [`SystemEnv`]. 시험은 루프백 값만 내는 구현을 넣는다 —
/// 실제 어댑터·실제 ARP·실제 방송에 닿지 않게(루프백 밖 송신 0).
pub trait NetEnv: Send + Sync {
    /// 수신 소켓 계획(§4.5·§4.6 — 기본 Tailscale IPv4, `lan` 이면 LAN 주소도).
    fn socket_plan(&self, lan: bool) -> SocketPlan;
    /// 발견·다시 찾기 방송: (출발 주소, 목적지들) — `port` = 상대 수신 포트.
    fn broadcast_targets(&self, port: u16) -> Vec<(Ipv4Addr, Vec<SocketAddr>)>;
    /// 이 PC 의 물리 LAN IPv4 주소들.
    fn lan_addrs(&self) -> Vec<LanAddr>;
    /// 이 PC 의 물리 어댑터 MAC(§10.3 O-#21 — `state_request` 의 `mac_addresses`).
    fn physical_macs(&self) -> Vec<[u8; 6]>;
    /// 거는 연결의 출발 주소(`None` = 표준 라이브러리 기본).
    fn dial_source(&self, remote: IpAddr) -> Option<IpAddr>;
    /// 매직 패킷 한 번 보내기(`src` 에 bind, 목적지마다) — 보낸 데이터그램 수.
    fn send_magic(&self, src: Ipv4Addr, targets: &[SocketAddr], packet: &[u8]) -> io::Result<usize>;
    /// 켜짐 판정(§10.4 ①).
    fn probe_power(&self, via: &LanAddr, target: Ipv4Addr, macs: &[[u8; 6]]) -> Powered;
    /// 이름 해석([주소 직접 입력] — 해석한 주소 **모두**가 허용 범위여야 한다, §4.2).
    fn resolve(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>>;
}

/// 운영 주변 — 실제 어댑터(`GetAdaptersAddresses`)·실제 방송·실제 켜짐 판정.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemEnv;

impl SystemEnv {
    fn adapters() -> Vec<net::adapters::AdapterInfo> {
        net::adapters::enumerate().unwrap_or_default()
    }
}

impl NetEnv for SystemEnv {
    fn socket_plan(&self, lan: bool) -> SocketPlan {
        net::adapters::plan(&Self::adapters(), lan)
    }

    fn broadcast_targets(&self, port: u16) -> Vec<(Ipv4Addr, Vec<SocketAddr>)> {
        net::adapters::broadcast_targets(&Self::adapters(), port)
    }

    fn lan_addrs(&self) -> Vec<LanAddr> {
        let all = Self::adapters();
        let mut out = Vec::new();
        for a in all.iter().filter(|a| a.up && a.is_physical()) {
            for (ip, prefix) in &a.ipv4 {
                if net::adapters::lan_ipv4(std::slice::from_ref(a)).iter().any(|(x, _)| x == ip) {
                    out.push(LanAddr { ip: *ip, prefix: *prefix, if_index: a.if_index });
                }
            }
        }
        out
    }

    fn physical_macs(&self) -> Vec<[u8; 6]> {
        net::adapters::physical_macs(&Self::adapters())
    }

    fn dial_source(&self, _remote: IpAddr) -> Option<IpAddr> {
        None
    }

    fn send_magic(&self, src: Ipv4Addr, targets: &[SocketAddr], packet: &[u8]) -> io::Result<usize> {
        wake::send_datagrams(src, targets, packet)
    }

    fn probe_power(&self, via: &LanAddr, target: Ipv4Addr, macs: &[[u8; 6]]) -> Powered {
        wake::system_probe(via, target, macs)
    }

    fn resolve(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        Ok((host, port).to_socket_addrs()?.collect())
    }
}

/// `state_request` 응답에 싣는 이 PC 의 상태(사양 §8.1 — 경로·파일 이름·프로그램 이름 없음).
///
/// **모르는 값은 `None` → JSON `null`**(R5-T6b — 0 으로 꾸미지 않는다. 상대 화면은 "알 수 없음" 으로 보인다). `active_mode_name`
/// 의 `None` 은 "켜진 모드 없음". `protected_running` 은 판정을 못 하면 **참**(03 F-19.2 — 안전한 쪽, null 아님).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalSnapshot {
    pub commit_ratio_milli: Option<u32>,
    pub avail_phys_bytes: Option<u64>,
    pub disk_free_bytes: Option<u64>,
    pub disk_total_bytes: Option<u64>,
    pub cpu_percent: Option<u32>,
    pub active_mode_name: Option<String>,
    pub os_build: Option<String>,
    pub open_window_count: Option<u32>,
    pub protected_running: bool,
}

impl Default for LocalSnapshot {
    /// 아무것도 모름 — 측정 값 전부 null, 보호 대상은 "판정 못 함 = 참".
    fn default() -> LocalSnapshot {
        LocalSnapshot {
            commit_ratio_milli: None,
            avail_phys_bytes: None,
            disk_free_bytes: None,
            disk_total_bytes: None,
            cpu_percent: None,
            active_mode_name: None,
            os_build: None,
            open_window_count: None,
            protected_running: true,
        }
    }
}

/// `cleanup_summary_request` 응답 한 줄(§8.1 — 분류별 합계만, 경로·파일 이름 없음).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategorySum {
    pub category: String,
    pub bytes: u64,
    pub count: u64,
    pub remote_executable_bytes: u64,
}

/// 이 PC 의 로컬 상태 공급원. 운영 기본 = [`SystemInfo`](메모리·디스크만). 앱은 수집기·모드 엔진·저장공간 엔진 값을 더 채운
/// 공급원을 [`PeerService::start_with_info`] 로 넣는다(`pcdeck::app::startup::peer_info`). **연결 스레드에서 불린다** — 화면
/// 스레드 상태에 기대지 않는다.
pub trait LocalInfo: Send + Sync {
    fn snapshot(&self) -> LocalSnapshot;
    /// 저장공간 요약(규칙 분류별 — 마지막 스캔 결과만, 원격 요청이 스캔을 시작하지 않는다). 엔진이 바쁘면 `Err(BUSY)`.
    fn cleanup_summary(&self) -> Result<Vec<CategorySum>, ErrorCode>;
}

/// 운영 기본 공급원 — 커밋 비율·가용 메모리(`GetPerformanceInfo`)·시스템 드라이브 여유. CPU·모드·창 수·OS 빌드는 null,
/// 보호 대상은 판정 못 함 = 참, 저장공간 요약은 빈 목록(앱 쪽 공급원이 채운다).
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemInfo;

impl SystemInfo {
    /// 메모리·디스크만 채운 상태(앱 공급원도 이 값에서 시작한다). 읽기 실패한 칸은 null.
    pub fn memory_and_disk() -> LocalSnapshot {
        let mut s = LocalSnapshot::default();
        if let Ok(m) = crate::collector::memory::read_memory() {
            if m.commit_limit_bytes > 0 {
                let milli = (i128::from(m.commit_used_bytes) * 1000 / i128::from(m.commit_limit_bytes)).clamp(0, 1_000_000);
                s.commit_ratio_milli = u32::try_from(milli).ok();
            }
            s.avail_phys_bytes = u64::try_from(m.avail_phys_bytes).ok();
        }
        if let Ok(d) = crate::collector::disk::read_disk() {
            s.disk_free_bytes = u64::try_from(d.free_bytes).ok();
            s.disk_total_bytes = u64::try_from(d.total_bytes).ok();
        }
        s
    }
}

impl LocalInfo for SystemInfo {
    fn snapshot(&self) -> LocalSnapshot {
        SystemInfo::memory_and_disk()
    }

    fn cleanup_summary(&self) -> Result<Vec<CategorySum>, ErrorCode> {
        Ok(Vec::new())
    }
}

// ---------------------------------------------------------------- 설정·의존

/// 서비스 설정.
#[derive(Clone)]
pub struct PeerConfig {
    pub limits: Limits,
    pub responder_limits: ResponderLimits,
    pub query_timing: QueryTiming,
    /// 배경 주기 스레드를 돌리는가(운영 = 참, 시험은 [`PeerService::tick`] 을 직접 부른다).
    pub background: bool,
    /// 이 PC 의 이름(첫 키 생성 때 자기 행 `display_name`, `hello` 의 이름).
    pub display_name: String,
    /// 거는 연결 시한(LAN·직접 등록 주소).
    pub dial_lan: Duration,
    pub dial_manual: Duration,
    /// 매직 패킷 반복 간격(§10.3 — 1초).
    pub magic_gap: Duration,
    #[cfg(feature = "test-loopback")]
    pub peer_map: Option<net::tcp::PeerMap>,
}

impl PeerConfig {
    pub fn production(display_name: &str) -> PeerConfig {
        PeerConfig {
            limits: Limits::PRODUCTION,
            responder_limits: ResponderLimits::PRODUCTION,
            query_timing: QueryTiming::PRODUCTION,
            background: true,
            display_name: display_name.to_owned(),
            dial_lan: DIAL_LAN,
            dial_manual: DIAL_MANUAL,
            magic_gap: wake::MAGIC_GAP,
            #[cfg(feature = "test-loopback")]
            peer_map: None,
        }
    }
}

/// 주입 의존(시험 진입점 [`PeerService::start_with`] 전용).
#[cfg(feature = "test-loopback")]
pub struct Deps {
    pub mono: Arc<dyn MonoClock>,
    pub wall: Arc<dyn WallMs>,
    pub env: Arc<dyn NetEnv>,
    pub info: Arc<dyn LocalInfo>,
    pub cfg: PeerConfig,
}

// ---------------------------------------------------------------- 코어 상태

/// 기기 열쇠 상태 요약(화면·소켓 조건용). 키 자체는 서비스가 시작 때(또는 처음 만들 때) 한 번 푼 메모리 사본
/// ([`keys::CachedKey`] — 버릴 때 지움)에서 쓸 때마다 가져온다: CNG 핸들은 스레드 사이로 옮길 수 없다(R5-T8b, T10 F-4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyStatus {
    NotCreated,
    Ready { device_id: String },
    Unreadable(Unreadable),
}

/// 수신 소켓 상태.
#[derive(Default)]
struct ListenState {
    listener: Option<PeerListener>,
    udp: Option<UdpReceiver>,
    port: u16,
    lan: bool,
    /// 마지막 실패(화면 "연결 받기 포트를 열지 못했습니다").
    error: Option<&'static str>,
    retry_at_ms: Option<u64>,
}

impl ListenState {
    fn close(&mut self) {
        if let Some(l) = self.listener.take() {
            l.stop();
        }
        if let Some(u) = self.udp.take() {
            u.stop();
        }
        self.port = 0;
    }

    fn is_open(&self) -> bool {
        self.listener.is_some()
    }
}

/// 수신 상태(화면용).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenInfo {
    pub open: bool,
    pub port: u16,
    pub lan_enabled: bool,
    pub addresses: Vec<SocketAddr>,
    pub error: Option<&'static str>,
}

/// 진행 중인 연결(해제 때 닫는다 — §12.1 의 2).
struct LiveConn {
    device_id: String,
    id: u64,
    stream: TcpStream,
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// 배경 주기 스레드를 깨우는 신호(R5-T6b). 코어와 **따로** `Arc` 로 둔다 — 잠든 스레드가 코어(DB 연결)를 쥐지 않게.
#[derive(Default)]
struct Ticker {
    /// 깨움 요청이 있었다(스레드가 보고 지운다 — 잠들기 직전에 온 요청도 잃지 않는다).
    woken: Mutex<bool>,
    cv: Condvar,
}

impl Ticker {
    fn wake(&self) {
        *lock(&self.woken) = true;
        self.cv.notify_all();
    }

    /// 깨움 요청이 오거나 `at_most` 가 지날 때까지 잠든다(이미 와 있으면 바로). 상한은 유휴 중에도 1시간마다 보존 정리를 돌리려고
    /// 둔다(R5-T8b, T10 F-2 — 하루 24번 깨어나는 비용).
    fn sleep_until_woken(&self, at_most: Duration) {
        let end = Instant::now() + at_most;
        let mut g = lock(&self.woken);
        while !*g {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            g = self.cv.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        *g = false;
    }
}

/// 유휴 비용 계수(R5-T6b 시험·진단용 — 값·주소 없음).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IdleStats {
    /// 주기 처리([`PeerCore::tick`])가 돈 횟수.
    pub tick_runs: u64,
    /// 상태 교환 판정이 기기 목록을 DB 에서 읽은 횟수(1초에 최대 1번).
    pub poll_db_reads: u64,
    /// 배경 스레드가 할 일이 없어 잠든 횟수.
    pub idle_sleeps: u64,
}

/// 서비스 코어 — 모든 하위 모듈이 이 값 하나를 함께 본다.
pub struct PeerCore {
    pub(crate) home: DataHome,
    db: Mutex<Database>,
    pub(crate) mono: Arc<dyn MonoClock>,
    pub(crate) wall: Arc<dyn WallMs>,
    pub(crate) env: Arc<dyn NetEnv>,
    pub(crate) info: Arc<dyn LocalInfo>,
    pub(crate) cfg: PeerConfig,
    pub(crate) gate: Arc<Gate>,
    pub(crate) responder: Arc<Responder>,
    listen: Mutex<ListenState>,
    lan_enabled: AtomicBool,
    key_status: Mutex<KeyStatus>,
    /// 한 번 푼 기기 키 사본(F-4 — 버릴 때 지움). 서비스가 버려지면 함께 지워진다.
    key_cache: Mutex<Option<keys::CachedKey>>,
    /// 키 파일 판정(DPAPI 복호) 횟수.
    key_decrypts: AtomicU64,
    pub(crate) host: Mutex<pairing::host::HostState>,
    /// `host` 의 승인 결정·멈춤을 기다리는 쪽을 깨운다(F-6 — 승인 대기 루프가 돌지 않고 잔다).
    pub(crate) host_cv: Condvar,
    /// 호스트 승인 대기 루프가 돈 횟수(F-6 시험·진단).
    pub(crate) approval_turns: AtomicU64,
    /// 마지막 `pairing_attempts` 90일 정리 시각(단조 ms, `u64::MAX` = 아직 — F-2).
    last_prune_ms: AtomicU64,
    /// 정리를 실제로 돌린 횟수(F-2 시험·진단).
    prune_runs: AtomicU64,
    pub(crate) joiner: pairing::joiner::JoinerCell,
    pub(crate) failed_codes: Mutex<FailedCodes>,
    pub(crate) status: Mutex<HashMap<String, poll::DeviceStatus>>,
    pub(crate) notifier: Mutex<handler::Notifier>,
    pub(crate) limiter: Mutex<handler::Limiter>,
    pub(crate) requester: poll::Requester,
    pub(crate) wakes: Mutex<HashMap<String, wake::WakeState>>,
    live: Mutex<Vec<LiveConn>>,
    live_seq: AtomicU64,
    anchor: (Instant, u64),
    last_reject_log_ms: AtomicU64,
    last_poll_tick_ms: AtomicU64,
    stopping: AtomicBool,
    self_ref: Mutex<Weak<PeerCore>>,
    ticker: Arc<Ticker>,
    /// `trusted`·`pending` 기기 수(`refresh` 가 채움). 시작 전 = `usize::MAX`(모름 = 유휴 아님).
    active_devices: AtomicUsize,
    tick_runs: AtomicU64,
    poll_db_reads: AtomicU64,
    idle_sleeps: AtomicU64,
}

impl fmt::Debug for PeerCore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PeerCore({:?})", self.key_status())
    }
}

impl PeerCore {
    // ---- 시계 ----

    /// 단조 시각(ms).
    pub fn mono_ms(&self) -> u64 {
        self.mono.now_ms()
    }

    /// 벽시계(유닉스 ms).
    pub fn wall_ms(&self) -> i64 {
        self.wall.unix_ms()
    }

    /// 단조 시각을 `Instant` 로(T3 `FailedCodes` 가 `Instant` 를 받는다 — 주입 시계가 앞으로 가면 이 값도 간다).
    pub fn instant(&self) -> Instant {
        let (base, at) = self.anchor;
        base + Duration::from_millis(self.mono_ms().saturating_sub(at))
    }

    // ---- DB ----

    /// DB 를 잠깐 빌린다. 네트워크 입출력·사용자 대기 중에는 쥐지 않는다.
    pub(crate) fn with_db<R>(&self, f: impl FnOnce(&mut Database) -> R) -> R {
        let mut g = lock(&self.db);
        f(&mut g)
    }

    /// 해제·열쇠 교체 뒤 WAL 파일의 옛 프레임(지운 MAC·주소가 남아 있을 수 있다 — T8 발견 4)을 본체로 옮기고 WAL 을 0바이트로 자른다.
    /// sqlite.org/pragma.html#pragma_wal_checkpoint: TRUNCATE = RESTART 처럼 하고 "also truncates the log file to zero bytes just prior
    /// to a successful return". 결과 행 첫 칸 busy 가 1 이면(다른 연결이 읽는 중) 끝까지 못 한 것 — 거짓을 돌려주고, 남은 프레임은 다음
    /// 체크포인트가 덮는다(제품 결정 2026-11-19).
    pub(crate) fn scrub_wal(&self) -> bool {
        self.with_db(|db| db.conn().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get::<_, i64>(0)))
            .map(|busy| busy == 0)
            .unwrap_or(false)
    }

    // ---- 열쇠 ----

    pub fn key_status(&self) -> KeyStatus {
        lock(&self.key_status).clone()
    }

    /// 키 파일을 다시 판정한다(서비스 시작 때 한 번 — DPAPI 1회). 정상이면 메모리 사본을 채우고, 아니면 비운다. 자기 행 읽기만
    /// DB 잠금 안, 파일·DPAPI 는 잠금 밖(R5-T8b, T10 F-4).
    fn reload_key_status(&self) -> KeyStatus {
        let st = self.judge_key();
        let s = match st {
            Ok(KeyState::NotCreated) => {
                self.forget_key();
                KeyStatus::NotCreated
            }
            Ok(KeyState::Ready(k)) => {
                self.remember_key(&k);
                KeyStatus::Ready { device_id: k.device_id().to_owned() }
            }
            // 정상 파일 + 자기 행 없음: 상태는 "있음" 이지만 자기 행을 다시 만드는 [`Self::load_key`] 를 거쳐야 쓸 수 있다.
            Ok(KeyState::OrphanFile(k)) => KeyStatus::Ready { device_id: k.device_id().to_owned() },
            Ok(KeyState::Unreadable(u)) => {
                self.forget_key();
                KeyStatus::Unreadable(u)
            }
            // 파일 입출력 일시 오류 — 상태를 바꾸지 않는다(래치 아님, 다음에 다시).
            Err(_) => return self.key_status(),
        };
        *lock(&self.key_status) = s.clone();
        s
    }

    /// 자기 행은 DB 잠금 안에서 읽고, 키 파일 판정(파일 읽기·DPAPI·CNG)은 잠금 밖에서 한다. 판정 1회 = DPAPI 복호 1회(계수).
    fn judge_key(&self) -> Result<KeyState, keys::KeyError> {
        let row = self.with_db(|db| store::load_self(db.conn()))?;
        self.key_decrypts.fetch_add(1, Ordering::SeqCst);
        keys::judge(&self.home, row.as_ref())
    }

    /// 메모리 사본을 둔다(내보내기에 실패하면 두지 않는다 — 다음 사용 때 파일에서 다시 판정).
    fn remember_key(&self, k: &DeviceKey) {
        *lock(&self.key_cache) = k.to_cached().ok();
    }

    /// 메모리 사본을 버린다(버릴 때 지워진다).
    fn forget_key(&self) {
        lock(&self.key_cache).take();
    }

    /// 메모리 사본에서 키를 가져온다(CNG 가져오기만). 사본이 없거나 가져오기에 실패하면 `None`.
    fn cached_key(&self) -> Option<DeviceKey> {
        lock(&self.key_cache).as_ref().and_then(|c| c.open().ok())
    }

    /// 쓸 수 있는 키(없으면 `NoKey` 대신 `WrongState`). 정상 파일 + 자기 행 없음은 자기 행을 다시 만든다(T4 `adopt_orphan`).
    /// **키 파일은 처음 한 번만 푼다**(R5-T8b, T10 F-4): 이후에는 메모리 사본([`keys::CachedKey`])에서 가져오며 파일 읽기·DPAPI·
    /// DB 잠금이 없다. 실행 중 키 파일이 손상돼도 이미 푼 같은 키를 계속 쓴다(조용한 재생성 아님 — 새 키를 만들지 않는다). 손상은
    /// 다음 시작의 판정이 "읽을 수 없음" 으로 알린다.
    pub(crate) fn load_key(&self) -> Result<DeviceKey, PeerError> {
        if let Some(k) = self.cached_key() {
            return Ok(k);
        }
        let k = match self.judge_key() {
            Ok(KeyState::Ready(k)) => k,
            Ok(KeyState::OrphanFile(_)) => self
                .with_db(|db| keys::adopt_orphan(&self.home, db.conn(), &self.cfg.display_name))
                .map_err(|_| PeerError::Internal("key_adopt"))?,
            Ok(KeyState::NotCreated) => return Err(PeerError::WrongState("peers.err.no_key_yet")),
            Ok(KeyState::Unreadable(_)) => return Err(PeerError::KeyUnreadable),
            Err(_) => return Err(PeerError::Internal("key_load")),
        };
        self.remember_key(&k);
        *lock(&self.key_status) = KeyStatus::Ready { device_id: k.device_id().to_owned() };
        Ok(k)
    }

    /// 첫 사용 때 키를 만든다(§3.1 P-1 — [새 기기 추가]·[연결할 기기 찾기]). 이미 있으면 그대로.
    pub(crate) fn ensure_key(&self) -> Result<DeviceKey, PeerError> {
        if let Some(k) = self.cached_key() {
            return Ok(k);
        }
        match self.judge_key() {
            Ok(KeyState::NotCreated) => {}
            Ok(KeyState::Ready(k)) => {
                self.key_installed(&k);
                return Ok(k);
            }
            Ok(KeyState::OrphanFile(_)) => return self.load_key(),
            Ok(KeyState::Unreadable(_)) => return Err(PeerError::KeyUnreadable),
            Err(_) => return Err(PeerError::Internal("key_load")),
        }
        // 첫 생성 — `create_first` 가 DB 잠금 안에서 다시 판정한다(파일이 없으므로 DPAPI 없음). 그사이 다른 명령이 먼저 만들었으면
        // `WrongState` → 그 키를 읽는다.
        match self.with_db(|db| keys::create_first(&self.home, db.conn(), &self.cfg.display_name)) {
            Ok(k) => {
                self.key_installed(&k);
                Ok(k)
            }
            Err(keys::KeyError::WrongState) => self.load_key(),
            Err(_) => Err(PeerError::Internal("key_create")),
        }
    }

    /// 새로 만든 키(첫 생성·[새 열쇠 만들기])를 메모리 사본과 상태에 바로 넣는다 — 방금 쓴 파일을 다시 풀지 않는다.
    pub(crate) fn key_installed(&self, k: &DeviceKey) {
        self.remember_key(k);
        *lock(&self.key_status) = KeyStatus::Ready { device_id: k.device_id().to_owned() };
    }

    /// 키 파일을 DPAPI 로 푼 횟수(R5-T8b 시험·진단 — 값 없음).
    pub fn key_decrypt_count(&self) -> u64 {
        self.key_decrypts.load(Ordering::SeqCst)
    }

    /// 자기 `device_id`·이름.
    pub(crate) fn self_identity(&self) -> Option<(String, String)> {
        self.with_db(|db| store::load_self(db.conn()).ok().flatten()).map(|r| (r.device_id, r.display_name))
    }

    // ---- 수신 소켓 ----

    /// 소켓 조건 재평가(§4.1 D-7). 조건이 그대로면 소켓은 그대로 둔다. 끝에 배경 주기 스레드를 깨운다(R5-T6b — 페어링 대기
    /// 시작·취소·새 코드·기기 추가·해제·`pending` 판정·포트 재시도 예약이 모두 이 함수를 지난다. 스레드는 유휴 판정을 다시 해서
    /// 할 일이 없으면 다시 잠든다).
    pub fn reconcile_sockets(&self) {
        self.reconcile_inner();
        self.ack_lan_if_applied();
        self.wake_ticker();
    }

    fn reconcile_inner(&self) {
        if self.stopping.load(Ordering::SeqCst) {
            return;
        }
        let readable = !matches!(self.key_status(), KeyStatus::Unreadable(_));
        let trusted = self.with_db(|db| {
            store::load_all(db.conn())
                .map(|rows| rows.iter().filter(|r| r.trust_state == TrustState::Trusted).count())
                .unwrap_or(0)
        });
        let waiting = self.gate.active_wait().is_some() || pairing::host::session_active(self);
        let wanted = net::sockets_wanted(waiting, trusted, readable);
        let lan = self.lan_enabled.load(Ordering::SeqCst);
        let mut ls = lock(&self.listen);
        // 멈춤은 이 잠금을 잡고 소켓을 닫는다(`halt`). 위의 첫 확인과 이 잠금 사이에 멈춤이 끝났으면 다시 열지 않는다 — 명령이
        // 앱의 서비스 잠금 밖에서 돌아(R5-T7c) 멈춤과 겹칠 수 있다.
        if self.stopping.load(Ordering::SeqCst) {
            return;
        }
        if !wanted {
            ls.close();
            ls.error = None;
            ls.retry_at_ms = None;
            return;
        }
        if ls.is_open() && ls.lan == lan {
            return;
        }
        if ls.retry_at_ms.is_some_and(|t| self.mono_ms() < t) && !ls.is_open() && ls.lan == lan {
            return; // 30초 재시도 대기 중
        }
        ls.close();
        ls.lan = lan;
        let plan = self.env.socket_plan(lan);
        let setting = self.with_db(|db| {
            crate::settings::store::entry(db.conn(), PEER_PORT_KEY).map(|e| e.value).unwrap_or_default()
        });
        let base = net::base_port(&setting);
        match net::bind_plan(&plan, base, self.cfg.limits.backlog) {
            Ok(bound) => {
                let port = bound.port;
                let handler = self.conn_handler();
                #[allow(unused_mut)]
                let mut lcfg = ListenerConfig::new(self.cfg.limits);
                #[cfg(feature = "test-loopback")]
                if let Some(m) = &self.cfg.peer_map {
                    lcfg = lcfg.with_peer_map(Arc::clone(m));
                }
                let listener = match PeerListener::start(bound.tcp, Arc::clone(&self.gate), handler, lcfg) {
                    Ok(l) => l,
                    Err(_) => {
                        ls.error = Some("listen_start");
                        ls.retry_at_ms = Some(self.mono_ms() + LISTEN_RETRY_MS);
                        return;
                    }
                };
                self.responder.set_port(port);
                let wall: Arc<dyn WallClock> = Arc::new(WallSecs(Arc::clone(&self.wall)));
                let udp = if bound.udp.is_empty() {
                    None
                } else {
                    UdpReceiver::start(bound.udp, self.responder.handler(wall), self.cfg.limits.poll_ms).ok()
                };
                ls.listener = Some(listener);
                ls.udp = udp;
                ls.port = port;
                ls.error = None;
                ls.retry_at_ms = None;
                let effective = setting.clone();
                let now = self.wall_ms();
                self.with_db(|db| {
                    let _ = store::ack_peer_port(db.conn_mut(), &effective, now);
                });
            }
            Err(e) => {
                ls.error = Some(match e {
                    BindError::NothingToBind => "no_address",
                    BindError::AllPortsTaken { .. } => "ports_taken",
                    BindError::Wildcard => "wildcard",
                    BindError::Io(_) => "io",
                });
                // 포트를 모두 못 잡음 → 30초 뒤 자동 재시도(래치 아님 — §4.1). 주소가 없으면 사용자가 켤 때까지 기다린다.
                if matches!(e, BindError::AllPortsTaken { .. } | BindError::Io(_)) {
                    ls.retry_at_ms = Some(self.mono_ms() + LISTEN_RETRY_MS);
                    drop(ls);
                    let now = self.mono_ms();
                    lock(&self.notifier).push(handler::Notice::ListenFailed, None, now);
                }
            }
        }
    }

    /// "같은 공유기에서도 연결 받기" 설정이 적용 대기이고 수신기의 실행 상태가 그 값을 반영했으면 ack(IF-08 #3 — R5-T6b).
    /// 반영 = 소켓 조건이 거짓(소켓 0 — 다음에 열 때 이 값으로 연다)이거나, 소켓이 열려 있고 그 계획의 LAN 여부가 이 값과 같음.
    /// 소켓을 열어야 하는데 열지 못했으면(포트 재시도 대기) ack 하지 않는다 — 재시도가 성공하면 그때. 적용 대기가 아니면 DB 를
    /// 쓰지 않는다(새 데이터 폴더 DB 쓰기 0).
    fn ack_lan_if_applied(&self) {
        if self.stopping.load(Ordering::SeqCst) {
            return;
        }
        let lan = self.lan_enabled.load(Ordering::SeqCst);
        let applied = {
            let ls = lock(&self.listen);
            if ls.is_open() { ls.lan == lan } else { ls.retry_at_ms.is_none() && ls.error.is_none() }
        };
        if !applied {
            return;
        }
        let now = self.wall_ms();
        self.with_db(|db| {
            let _ = store::ack_lan_listen(db.conn_mut(), lan, now);
        });
    }

    /// 수동 재시도(화면 [다시 시도]) — 30초를 기다리지 않는다.
    pub fn retry_listen(&self) {
        {
            let mut ls = lock(&self.listen);
            ls.retry_at_ms = None;
            ls.close();
        }
        self.reconcile_sockets();
    }

    pub fn listen_info(&self) -> ListenInfo {
        let ls = lock(&self.listen);
        ListenInfo {
            open: ls.is_open(),
            port: ls.port,
            lan_enabled: self.lan_enabled.load(Ordering::SeqCst),
            addresses: ls.listener.as_ref().map(|l| l.local_addrs().to_vec()).unwrap_or_default(),
            error: ls.error,
        }
    }

    /// 실제로 연 수신 포트(없으면 0).
    pub fn listen_port(&self) -> u16 {
        lock(&self.listen).port
    }

    /// "같은 공유기에서도 연결 받기"(§4.6 — 기본 끔, IF-09 `peers.set_lan_listen`). 설정 `peer_lan_listen` 에 **저장**하고(다시
    /// 시작해도 유지 — R5-T6b) 소켓을 다시 계획한 뒤 ack 한다([`Self::reconcile_sockets`] 끝). 저장에 실패해도 이번 실행에는
    /// 적용한다(화면 스위치와 실제 소켓이 어긋나지 않게 — 적용 대기 표시가 남지 않을 뿐, 다시 시작하면 저장 값으로).
    pub fn set_lan_enabled(&self, on: bool) {
        let now = self.wall_ms();
        self.with_db(|db| {
            let _ = store::write_lan_listen(db.conn(), on, now);
        });
        self.lan_enabled.store(on, Ordering::SeqCst);
        self.reconcile_sockets();
    }

    /// 설정이 일반 경로(`config.set`)로 바뀌었다 — 수신기 소비 설정(`peer_lan_listen`)을 DB 에서 다시 읽어 반영하고 ack 한다
    /// (IF-08). 앱은 화면 스레드가 아닌 곳에서 부른다(DB·bind). 값이 그대로면 소켓은 건드리지 않고 적용 대기만 정리한다. DB 를
    /// 읽지 못하면 지금 값을 유지한다(래치 아님 — 다음 알림 때 다시 읽는다).
    pub fn settings_changed(&self) {
        if let Some(on) = self.with_db(|db| store::read_lan_listen(db.conn())) {
            self.lan_enabled.store(on, Ordering::SeqCst);
        }
        self.reconcile_sockets();
    }

    fn conn_handler(&self) -> ConnHandler {
        let weak = lock(&self.self_ref).clone();
        Arc::new(move |conn: IncomingConn| {
            let Some(core) = weak.upgrade() else { return };
            match conn.header() {
                addr::Header::Pairing => pairing::host::serve(&core, conn),
                addr::Header::Link => handler::serve_link(&core, conn),
            }
        })
    }

    // ---- 진행 중인 연결 ----

    pub(crate) fn register_live(&self, device_id: &str, stream: &TcpStream) -> Option<u64> {
        let s = stream.try_clone().ok()?;
        let id = self.live_seq.fetch_add(1, Ordering::SeqCst);
        lock(&self.live).push(LiveConn { device_id: device_id.to_owned(), id, stream: s });
        Some(id)
    }

    pub(crate) fn unregister_live(&self, id: Option<u64>) {
        if let Some(id) = id {
            lock(&self.live).retain(|c| c.id != id);
        }
    }

    /// 그 기기의 열린 연결을 모두 닫는다(§12.1 의 2).
    pub(crate) fn close_live(&self, device_id: &str) -> usize {
        let mut v = lock(&self.live);
        let mut n = 0;
        v.retain(|c| {
            if c.device_id == device_id {
                let _ = c.stream.shutdown(std::net::Shutdown::Both);
                n += 1;
                false
            } else {
                true
            }
        });
        n
    }

    // ---- 갱신(문·K_loc·소켓 조건) — 기기 상태가 바뀔 때마다 한 곳에서 ----

    /// `trusted` 기기 목록이 바뀐 뒤 부른다(페어링 성공·해제·`pending` 전이·새 열쇠): 문의 신뢰 주소 + 응답기의 `K_loc`
    /// (`trusted` 만 — `pending`·`revoked` 제외, §4.6·S-17) + 소켓 조건.
    pub fn refresh(&self) {
        revoke::refresh(self);
    }

    pub(crate) fn set_gate_trusted(&self, ips: Vec<IpAddr>) {
        self.gate.set_trusted_last_addresses(ips);
    }

    pub(crate) fn set_responder_k_locs(&self, k: Vec<crypto::Secret32>) {
        self.responder.set_trusted_k_locs(k);
    }

    // ---- 주기 처리 ----

    // ---- 유휴(R5-T6b) ----

    /// 배경 주기 스레드를 깨운다(잠들어 있지 않으면 다음 유휴 판정 한 번을 다시 할 뿐).
    pub fn wake_ticker(&self) {
        self.ticker.wake();
    }

    pub(crate) fn set_active_devices(&self, n: usize) {
        self.active_devices.store(n, Ordering::SeqCst);
    }

    /// 주기 처리가 할 일이 없는가: `trusted`·`pending` 기기 0(§4.1 D-7 의 "소켓 0" 과 같은 조건 + `pending` 1분 창), 호스트
    /// 대기·잠금 없음(만료를 주기 처리가 푼다), 포트 재시도 예약 없음, 알림 합치기 창 없음. 하나라도 있으면 거짓 — 만료가 오지 않는
    /// 래치가 생기지 않게 모두 본다. DB 를 읽지 않는다(기기 수는 `refresh` 가 남긴 값).
    pub fn is_idle(&self) -> bool {
        if self.active_devices.load(Ordering::SeqCst) != 0 {
            return false;
        }
        if pairing::host::needs_tick(self) {
            return false;
        }
        if lock(&self.listen).retry_at_ms.is_some() {
            return false;
        }
        !lock(&self.notifier).has_open_windows()
    }

    /// 유휴 비용 계수.
    pub fn idle_stats(&self) -> IdleStats {
        IdleStats {
            tick_runs: self.tick_runs.load(Ordering::SeqCst),
            poll_db_reads: self.poll_db_reads.load(Ordering::SeqCst),
            idle_sleeps: self.idle_sleeps.load(Ordering::SeqCst),
        }
    }

    /// 주기 처리 한 번(배경 스레드가 250 ms 마다 — 할 일이 없으면 잠든다, 시험은 직접): 페어링 대기 만료·잠금 만료, 1분 거부
    /// 기록, 포트 재시도, 알림 합치기 창, `pending` 확인, 상태 교환.
    pub fn tick(&self) {
        if self.stopping.load(Ordering::SeqCst) {
            return;
        }
        self.tick_runs.fetch_add(1, Ordering::SeqCst);
        pairing::host::tick(self);
        self.log_rejections(false);
        let retry_due = {
            let ls = lock(&self.listen);
            !ls.is_open() && ls.retry_at_ms.is_some_and(|t| self.mono_ms() >= t)
        };
        if retry_due {
            lock(&self.listen).retry_at_ms = None;
            self.reconcile_sockets();
        }
        let now = self.mono_ms();
        lock(&self.notifier).tick(now);
        self.prune_if_due();
        // 상태 교환 판정은 1초에 한 번이면 충분하다(DB 를 읽는다).
        if now.saturating_sub(self.last_poll_tick_ms.load(Ordering::SeqCst)) >= 1_000 {
            self.last_poll_tick_ms.store(now, Ordering::SeqCst);
            self.poll_db_reads.fetch_add(1, Ordering::SeqCst);
            poll::tick(self);
        }
    }

    /// `pairing_attempts` 90일 정리(03 §4.2·사양 §16 — 출발 주소·상대 이름이 함께 사라진다, R5-T8b T10 F-2). 서비스 시작 때 한 번,
    /// 그 뒤 [`PRUNE_EVERY_MS`] 마다(주기 처리 [`Self::tick`] + 유휴 중에는 배경 스레드가 1시간마다 깨어). R4 `claude` 7일 정리와 같은
    /// 간격·같은 꼴(`retention_prune` 기록). 앱의 R4 정리 일정(`claude_ui/poller.rs`)은 Claude 폴더가 있을 때만 돌아서 여기에 둔다.
    /// 실패하면 다음 주기에 다시(래치 없음).
    pub fn prune_if_due(&self) {
        let now = self.mono_ms();
        let last = self.last_prune_ms.load(Ordering::SeqCst);
        if last != u64::MAX && now.saturating_sub(last) < PRUNE_EVERY_MS {
            return;
        }
        self.last_prune_ms.store(now, Ordering::SeqCst);
        let wall = self.wall_ms();
        if self.with_db(|db| store::prune_pairing_attempts(db.conn_mut(), wall)).is_ok() {
            self.prune_runs.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// 90일 정리를 돌린 횟수(시험·진단).
    pub fn prune_runs(&self) -> u64 {
        self.prune_runs.load(Ordering::SeqCst)
    }

    /// 호스트 승인 대기 루프가 돈 횟수(F-6 시험·진단).
    pub fn approval_turns(&self) -> u64 {
        self.approval_turns.load(Ordering::SeqCst)
    }

    /// `peer_rejected` 1분 집계 기록(§13 — T5 `take_rejections`). `force` 면 창과 관계없이(종료 때).
    pub fn log_rejections(&self, force: bool) {
        let now = self.mono_ms();
        let last = self.last_reject_log_ms.load(Ordering::SeqCst);
        if !force && now.saturating_sub(last) < REJECT_WINDOW_MS {
            return;
        }
        self.last_reject_log_ms.store(now, Ordering::SeqCst);
        let counts = {
            let ls = lock(&self.listen);
            match &ls.listener {
                Some(l) => l.take_rejections(),
                None => return,
            }
        };
        let wall = self.wall_ms();
        let window = i64::try_from(REJECT_WINDOW_MS / 1000).unwrap_or(60);
        self.with_db(|db| {
            for (reason, n) in counts.peer_rejected() {
                if n > 0 {
                    let _ = store::record_rejections(db.conn(), reason, i64::try_from(n).unwrap_or(i64::MAX), window, wall);
                }
            }
        });
    }

    /// 화면 알림(T7b 계약)을 꺼낸다.
    pub fn take_notices(&self) -> Vec<handler::NoticeOut> {
        lock(&self.notifier).drain()
    }

    pub(crate) fn notify(&self, notice: handler::Notice, device_id: Option<&str>) {
        let now = self.mono_ms();
        lock(&self.notifier).push(notice, device_id, now);
        self.wake_ticker(); // 합치기 창이 열렸으면 주기 처리가 닫아야 한다
    }

    pub fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    /// 자기 자신의 `Arc`(배경 스레드에 넘길 때). 서비스가 끝나는 중이면 `None`.
    pub(crate) fn arc(&self) -> Option<Arc<PeerCore>> {
        if self.is_stopping() {
            return None;
        }
        lock(&self.self_ref).upgrade()
    }

    /// 대시보드·패널이 열려 있는가(§11 — 상태 교환 30초/5분).
    pub fn set_fast_poll(&self, on: bool) {
        poll::set_fast(self, on);
        self.wake_ticker();
    }
}

// ---------------------------------------------------------------- 서비스

/// 시작 실패.
#[derive(Debug)]
pub enum StartError {
    Db(String),
    Crypto,
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartError::Db(e) => write!(f, "DB open failed: {e}"),
            StartError::Crypto => f.write_str("random source failed"),
        }
    }
}

impl std::error::Error for StartError {}

/// 돌고 있는 "내 기기" 서비스. 버려지면 멈춘다(수신 소켓 닫기·진행 중 페어링 중단·남은 거부 집계 기록).
///
/// **여러 스레드가 함께 쥘 수 있다**(R5-T7c): 앱은 `Arc<PeerService>` 를 짧은 잠금 안에서 복제해 꺼낸 뒤 잠금 밖에서 명령을
/// 처리한다 — 발견(약 6초)·걸기(최대 5초)·켜짐 확인 동안 다른 명령(`peers.list`·`pairing.status`)이 줄을 서지 않게. 그래서 멈춤도
/// `&self` 다([`Self::shutdown`]): 다른 스레드가 아직 명령을 처리하는 중이어도 멈춤 표시 → 페어링 중단 → 소켓 닫기 → 주기 스레드
/// 끝 대기가 바로 일어나고, 처리 중이던 명령은 멈춤 표시를 보고 끝난다(마지막 쥔 쪽이 놓을 때 `Drop` 이 한 번 더 부르지만
/// 두 번째부터는 아무것도 하지 않는다).
pub struct PeerService {
    core: Arc<PeerCore>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl fmt::Debug for PeerService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PeerService({:?})", self.core)
    }
}

impl PeerService {
    /// 운영 시작 — 실제 시계·어댑터·로컬 상태(기본 [`SystemInfo`] — 메모리·디스크만). 새 데이터 폴더면 키·소켓·DB 쓰기 0.
    pub fn start(home: &DataHome, display_name: &str) -> Result<PeerService, StartError> {
        Self::start_with_info(home, display_name, Arc::new(SystemInfo))
    }

    /// 운영 시작 + 앱이 채운 로컬 상태 공급원(`state_request`·`cleanup_summary_request` 응답 — R5-T6b). 시계·어댑터는 실제 것.
    pub fn start_with_info(home: &DataHome, display_name: &str, info: Arc<dyn LocalInfo>) -> Result<PeerService, StartError> {
        let mono: Arc<dyn MonoClock> = Arc::new(net::TickClock);
        let wall: Arc<dyn WallMs> = Arc::new(SystemWallMs);
        Self::build(home, mono, wall, Arc::new(SystemEnv), info, PeerConfig::production(display_name))
    }

    /// 시험 시작 — 시계·주변·로컬 상태·설정을 주입한다(`test-loopback` 빌드 전용).
    #[cfg(feature = "test-loopback")]
    pub fn start_with(home: &DataHome, deps: Deps) -> Result<PeerService, StartError> {
        Self::build(home, deps.mono, deps.wall, deps.env, deps.info, deps.cfg)
    }

    fn build(
        home: &DataHome,
        mono: Arc<dyn MonoClock>,
        wall: Arc<dyn WallMs>,
        env: Arc<dyn NetEnv>,
        info: Arc<dyn LocalInfo>,
        cfg: PeerConfig,
    ) -> Result<PeerService, StartError> {
        let db = Database::open(home, crate::APP_VERSION, wall.unix_ms()).map_err(|e| StartError::Db(e.to_string()))?;
        // 이 서비스 연결이 지우거나 바꾸는 칸의 옛 내용을 0 으로 덮는다(R5-T8b — sqlite.org/pragma.html secure_delete: "Applications
        // that wish to avoid leaving forensic traces after content is deleted or updated should enable the secure_delete pragma prior
        // to performing the delete or update"). 실측으로 효과가 보인 곳은 90일 정리(`pairing_attempts` DELETE — 지운 행의 출발 주소가
        // 본체 파일의 빈 칸에 남던 것, 시험 `f2_pruned_address_is_scrubbed_from_the_main_db_file`)다. 해제 때 MAC 칸 NULL 은 이 설정
        // 없이도 본체에 남지 않았다 — T8 발견 4 의 흔적은 체크포인트 전 WAL 프레임이다(이 설정으로는 없어지지 않는다). 연결마다의
        // 설정이라 앱의 다른 연결에는 번지지 않는다(공유 캐시 없음).
        let _ = db.conn().query_row("PRAGMA secure_delete = ON", [], |r| r.get::<_, i64>(0));
        let gate = Gate::new(Arc::clone(&mono), &cfg.limits);
        let responder = Responder::new(Arc::clone(&gate), 0, cfg.responder_limits);
        let failed = FailedCodes::new().map_err(|_| StartError::Crypto)?;
        let anchor = (Instant::now(), mono.now_ms());
        let background = cfg.background;
        // "같은 공유기에서도 연결 받기" 저장 값 — 읽기만(행이 없으면 기본 끔, DB 쓰기 0).
        let lan = store::read_lan_listen(db.conn()).unwrap_or(false);
        let core = Arc::new(PeerCore {
            home: home.clone(),
            db: Mutex::new(db),
            mono,
            wall,
            env,
            info,
            cfg,
            gate,
            responder,
            listen: Mutex::new(ListenState::default()),
            lan_enabled: AtomicBool::new(lan),
            key_status: Mutex::new(KeyStatus::NotCreated),
            key_cache: Mutex::new(None),
            key_decrypts: AtomicU64::new(0),
            host: Mutex::new(pairing::host::HostState::default()),
            host_cv: Condvar::new(),
            approval_turns: AtomicU64::new(0),
            last_prune_ms: AtomicU64::new(u64::MAX),
            prune_runs: AtomicU64::new(0),
            joiner: pairing::joiner::JoinerCell::default(),
            failed_codes: Mutex::new(failed),
            status: Mutex::new(HashMap::new()),
            notifier: Mutex::new(handler::Notifier::default()),
            limiter: Mutex::new(handler::Limiter::default()),
            requester: poll::Requester::default(),
            wakes: Mutex::new(HashMap::new()),
            live: Mutex::new(Vec::new()),
            live_seq: AtomicU64::new(1),
            anchor,
            last_reject_log_ms: AtomicU64::new(0),
            last_poll_tick_ms: AtomicU64::new(0),
            stopping: AtomicBool::new(false),
            self_ref: Mutex::new(Weak::new()),
            ticker: Arc::new(Ticker::default()),
            active_devices: AtomicUsize::new(usize::MAX),
            tick_runs: AtomicU64::new(0),
            poll_db_reads: AtomicU64::new(0),
            idle_sleeps: AtomicU64::new(0),
        });
        *lock(&core.self_ref) = Arc::downgrade(&core);
        core.last_reject_log_ms.store(core.mono_ms(), Ordering::SeqCst);
        core.reload_key_status();
        // 시작 때 한 번: 문·K_loc·소켓 조건(연결 기기 0 + 대기 아님 = 소켓 0)·기기 수.
        core.refresh();
        // 시작 때 한 번 90일 정리(F-2).
        core.prune_if_due();
        let thread = if background {
            let weak = Arc::downgrade(&core);
            let ticker = Arc::clone(&core.ticker);
            std::thread::Builder::new().name("pcdeck-peer-tick".into()).spawn(move || tick_loop(&weak, &ticker)).ok()
        } else {
            None
        };
        Ok(PeerService { core, thread: Mutex::new(thread) })
    }

    pub fn core(&self) -> &Arc<PeerCore> {
        &self.core
    }

    /// 주기 처리 한 번(시험).
    pub fn tick(&self) {
        self.core.tick();
    }

    /// 멈춘다: 진행 중 페어링 중단 → 수신 소켓 닫기 → 남은 거부 집계 기록 → 배경 스레드 끝 대기.
    pub fn stop(self) {
        self.halt();
    }

    /// [`Self::stop`] 과 같지만 값을 소비하지 않는다(두 번 불러도 된다 — 공유 중인 서비스도 `&self` 로 멈춘다, R5-T7c).
    /// 연결·상태 요청·깨우기 확인 스레드와 다른 스레드가 처리 중인 명령은 기다리지 않는다 — 멈춤 표시를 보고 곧 끝나며, 끝날 때
    /// 코어(DB 연결)를 놓는다.
    pub fn shutdown(&self) {
        self.halt();
    }

    fn halt(&self) {
        if self.core.stopping.swap(true, Ordering::SeqCst) {
            return;
        }
        // 잠든 주기 스레드를 깨운다 — 멈춤 표시를 보고 끝난다(깨우지 않으면 아래 join 이 영원히 기다린다).
        self.core.ticker.wake();
        // 승인을 기다리며 자는 호스트 세션을 깨운다 — 멈춤 표시를 보고 끝난다(F-6).
        self.core.host_cv.notify_all();
        pairing::host::shutdown(&self.core);
        pairing::joiner::shutdown(&self.core);
        self.core.log_rejections(true);
        lock(&self.core.listen).close();
        for c in lock(&self.core.live).drain(..) {
            let _ = c.stream.shutdown(std::net::Shutdown::Both);
        }
        let t = lock(&self.thread).take();
        if let Some(t) = t {
            let _ = t.join();
        }
    }
}

/// 배경 주기 스레드 본체(R5-T6b): 할 일이 있으면 250 ms 마다 [`PeerCore::tick`], 없으면([`PeerCore::is_idle`]) 깨움 신호까지
/// 잠든다. 판정할 때만 코어를 잠깐 쥐고, **잠든 동안은 코어를 쥐지 않는다**(서비스가 버려지면 코어·DB 연결이 바로 풀린다).
/// 유휴 판정과 잠들기 사이에 온 깨움은 신호의 깃발로 남아 잃지 않는다.
fn tick_loop(weak: &Weak<PeerCore>, ticker: &Ticker) {
    loop {
        let idle = {
            let Some(c) = weak.upgrade() else { return };
            if c.is_stopping() {
                return;
            }
            let idle = c.is_idle();
            if idle {
                c.idle_sleeps.fetch_add(1, Ordering::SeqCst);
            }
            idle
        };
        if idle {
            ticker.sleep_until_woken(Duration::from_millis(PRUNE_EVERY_MS));
            // 유휴로 오래 떠 있어도 90일 정리는 돈다(F-2 — 주기 처리가 잠들어 있으면 `tick` 이 부르지 못한다).
            let Some(c) = weak.upgrade() else { return };
            if !c.is_stopping() {
                c.prune_if_due();
            }
            continue;
        }
        std::thread::sleep(TICK_EVERY);
        let Some(c) = weak.upgrade() else { return };
        if c.is_stopping() {
            return;
        }
        c.tick();
    }
}

impl Drop for PeerService {
    fn drop(&mut self) {
        self.halt();
    }
}

/// 지문(§3.1 — `device_id` 앞 8글자를 4글자씩 끊음: `ab12 cd34`).
pub fn fingerprint(device_id: &str) -> String {
    let head: String = device_id.chars().take(8).collect();
    if head.len() < 8 {
        return head;
    }
    format!("{} {}", &head[..4], &head[4..])
}

/// 세션 확인 값(CTO 결정 N-05): `HMAC-SHA-256(key = h, msg = "pcdeck/1/confirm")` 앞 40비트를 base32 8글자로. 글자표 =
/// 대기 꼬리표와 같은 32글자(`ABCDEFGHJKLMNPQRSTUVWXYZ23456789` — 헷갈리는 0·O·1·I 제외, 사양에 글자표가 없어 이 회차가 정함 —
/// T7a 계약). 5비트씩 최상위부터. 중간자가 있으면 양쪽 `h` 가 달라 미리 맞출 수 없다.
pub fn confirm_value(h: &[u8; 32]) -> Result<String, crypto::CryptoError> {
    let mac = crypto::cng::hmac_sha256(h, &[b"pcdeck/1/confirm"])?;
    let b = mac.expose();
    let mut bits: u64 = 0;
    for x in &b[..5] {
        bits = (bits << 8) | u64::from(*x);
    }
    let mut out = String::with_capacity(8);
    for i in 0..8 {
        let idx = ((bits >> (35 - 5 * i)) & 31) as usize;
        out.push(discover::WAIT_TAG_ALPHABET[idx] as char);
    }
    Ok(out)
}

/// `"ip"`·`"ip:port"`·`"[v6]:port"` → (IP, 포트). 포트가 없으면 `None`.
pub fn parse_addr(s: &str) -> Option<(IpAddr, Option<u16>)> {
    if let Ok(sa) = s.parse::<SocketAddr>() {
        return Some((sa.ip(), Some(sa.port())));
    }
    s.parse::<IpAddr>().ok().map(|ip| (ip, None))
}
