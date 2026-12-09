//! 한 PC 두 인스턴스 화면 시험용 내 기기 시작(R5-T7c, PAIRING-SPEC §19) — **`test-loopback` 기능 빌드에만 있다**
//! (`startup.rs` 의 `mod` 줄이 기능 문지기. release 결과물에 없음 — `tools/check_forbidden_calls.py` 가 표시 문자열
//! [`APP_TEST_LOOPBACK_BUILD_MARKER`] 와 코어 표시를 찾는다).
//!
//! 부르는 조건 = 기능 빌드 **그리고** 시험 모드(`--test-mode` + `PCDECK_HOME`). 기능 빌드를 운영 모드로 띄우면 내 기기를 아예
//! 시작하지 않는다(`startup.rs` — 이 빌드는 루프백을 허용하므로 실제 데이터 폴더에서 돌리지 않는다).
//!
//! - 주소: 이 인스턴스의 데이터 폴더에서 정한 127.78.x.y 하나(`harness::instance_ip` — 같은 폴더면 같은 주소, 두 인스턴스는 서로
//!   다른 주소에 같은 포트로 독점 bind). 시작 기록 줄에 주소를 남긴다 — 시험이 그 줄을 읽어 [주소 직접 입력]에 쓴다.
//! - 주변: `harness::LoopbackEnv` — 수신 계획은 자기 주소만, 발견은 `PCDECK_TEST_LOOPBACK_PEERS`(쉼표로 나눈 루프백 IPv4)로 받은
//!   주소들에만 유니캐스트(실제 방송 없음), 매직 패킷 보내지 않음. 이 빌드의 소켓 관문이 루프백 밖 bind·연결·송신을 소켓을
//!   만들기 전에 거부한다(`sock::check_target`).
//! - 시계: 실제(화면 시험은 실시간). 배경 주기 스레드: 돈다(운영과 같음). 로컬 상태 공급원: 앱 것(`AppPeerInfo`).

use pcdeck_core::home::DataHome;
use pcdeck_core::peers::net::TickClock;
use pcdeck_core::peers::net::harness::{self, LoopbackEnv};
use pcdeck_core::peers::{Deps, LocalInfo, PeerConfig, PeerService, StartError, SystemWallMs};
use std::sync::Arc;

/// 기능 빌드 표시(앱 쪽) — 시작 기록 줄에 실려 결과물에 남는다. release 결과물에 있으면 검사기가 실패시킨다.
pub(super) const APP_TEST_LOOPBACK_BUILD_MARKER: &str = "PCDECK_APP_TEST_LOOPBACK_BUILD";

/// 발견 질의를 보낼 다른 인스턴스 주소(시험이 넣는다).
pub(super) const PEERS_ENV: &str = "PCDECK_TEST_LOOPBACK_PEERS";

/// 시작. 성공이면 (서비스, 기록 줄 꼬리 — 앞에 빈칸).
pub(super) fn start(home: &DataHome, info: Arc<dyn LocalInfo>) -> Result<(PeerService, String), StartError> {
    let ip = harness::instance_ip(home.root());
    let peers = std::env::var(PEERS_ENV).map(|t| LoopbackEnv::parse_peers(&t)).unwrap_or_default();
    let env = Arc::new(LoopbackEnv::new(ip, peers));
    let o = ip.octets();
    // 두 인스턴스가 같은 PC 라 COMPUTERNAME 이 같다 — 화면에서 구별되게 주소 끝 두 칸으로 이름을 짓는다(기기 이름을 싣지 않음).
    let name = format!("시험 PC {}.{}", o[2], o[3]); // text-exempt: 시험 모드 가짜 기기 이름(시험 하네스가 이 글자로 대조)
    let peer_count = env.peers().len();
    let deps = Deps {
        mono: Arc::new(TickClock),
        wall: Arc::new(SystemWallMs),
        env,
        info,
        cfg: PeerConfig::production(&name),
    };
    let svc = PeerService::start_with(home, deps)?;
    Ok((svc, format!(" mode=loopback build={APP_TEST_LOOPBACK_BUILD_MARKER} ip={ip} discover_peers={peer_count}")))
}

/// 멈추기 직전 기록용 — 소켓 관문이 거부한 루프백 밖 시도 수 · 이 프로세스가 가진 루프백 밖 소켓 수(읽기 전용 조회).
pub(super) fn send_report() -> String {
    let external = match harness::external_sockets() {
        Ok(v) => v.len().to_string(),
        Err(e) => format!("unknown({})", e.raw_os_error().unwrap_or(-1)),
    };
    format!("blocked_non_loopback={} external_sockets={external}", harness::blocked_non_loopback())
}
