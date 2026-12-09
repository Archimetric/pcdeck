//! R5-T6 시험 공통 도우미 — `peers_proto_*.rs` 가 `#[path]` 로 끌어 쓴다(이 파일 자체도 시험 묶음으로 빌드되지만 시험은 0개).
//!
//! - 인스턴스([`Node`]) = 시험 홈 하나(`%TEMP%\pcdeck-core-tests\` — 끝나면 정리, RG5) + `PeerService::start_with`(`test-loopback`
//!   기능 전용 진입점) + 루프백 주소 하나(T5 하네스 `loopback_ip`) + 가짜 단조 시계·벽시계 + 루프백만 내는 주변([`TestEnv`] —
//!   실제 어댑터·실제 ARP·실제 방송·실제 매직 패킷 0: 방송은 시험이 정한 루프백 주소로의 유니캐스트, 매직 패킷·켜짐 판정은 기록만).
//! - 화면과 같은 진입점: [`Node::ipc`] = IF-09 문자열 → `PeersRequest::decode` → `ipc::peers::handle`.
//! - 루프백 밖 송신 0: [`assert_loopback_only`](T5 관문 거부 수 0 + 이 프로세스 소켓 표에 루프백 밖 주소 0).
//! - 사용자의 실제 데이터 폴더·키 파일·시스템 시계는 건드리지 않는다.
//! - **흔들림 방지(R5-T6b)**: 배경 스레드(연결·상태 요청·페어링 실행)가 쓰는 값은 즉시 단언하지 않고 [`wait_for`] 로 기다린다 —
//!   [`Node::wait_event`](알림은 꺼내면 비워지므로 누적해서 본다)·[`wait_trusted`](행 `trusted` + 그 노드의 수신 소켓 —
//!   `refresh` 가 DB 갱신 **뒤에** 소켓을 연다)·[`join_until_connected`](조이너 `need_code` 와 호스트 세션 등록은 다른 스레드).
//! - 시험 홈은 노드가 `TestDir` 가드로 쥔다 — 시험 하나가 끝날 때(패닉으로 풀릴 때 포함) 정리된다. 전에는 프로세스 끝 청소
//!   (`atexit`)에만 기댔는데, 실패한 시험 묶음은 `process::exit` 로 끝나 그 청소가 돌지 않는 것으로 **추정**한다(2026-11-18
//!   `%TEMP%\pcdeck-core-tests\r5t6-*` 잔여 84개 — 실패가 있던 두 실행의 홈 전부. 실패 경로의 가드 동작은 아직 실행으로 확인하지
//!   않았다).

#![allow(dead_code, unused_imports)]

#[path = "common/mod.rs"]
pub mod common;

use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pcdeck_core::db::Database;
use pcdeck_core::error::{CoreError, ErrorCode};
use pcdeck_core::home::DataHome;
use pcdeck_core::ipc::peers::{self as ipc_peers, PeersRequest};
use pcdeck_core::json::{self, Value};
use pcdeck_core::peers::addr::{Header, LoopbackPolicy};
use pcdeck_core::peers::crypto::cng::X25519KeyPair;
use pcdeck_core::peers::crypto::noise::{HandshakeState, PROLOGUE_LINK, Pattern, Role, Transport};
use pcdeck_core::peers::keys::{self, KeyState};
use pcdeck_core::peers::net::harness::{self, FakeClock};
use pcdeck_core::peers::net::{SocketPlan, frame, tcp};
use pcdeck_core::peers::store::{self, DeviceRow};
use pcdeck_core::peers::wire::{self, Request, Response};
use pcdeck_core::peers::types::TrustState;
use pcdeck_core::peers::{
    CategorySum, Deps, LanAddr, LocalInfo, LocalSnapshot, NetEnv, PeerConfig, PeerCore, PeerService, Powered, WallMs,
};

pub const POLICY: LoopbackPolicy = LoopbackPolicy::TEST_LOOPBACK;
/// 시험 벽시계 시작값(유닉스 ms).
pub const WALL0: i64 = 1_800_000_000_000;

/// 가짜 벽시계(유닉스 ms).
#[derive(Debug)]
pub struct FakeWallMs(AtomicI64);

impl FakeWallMs {
    pub fn new(ms: i64) -> Arc<FakeWallMs> {
        Arc::new(FakeWallMs(AtomicI64::new(ms)))
    }

    pub fn set(&self, ms: i64) {
        self.0.store(ms, Ordering::SeqCst);
    }

    pub fn add(&self, ms: i64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl WallMs for FakeWallMs {
    fn unix_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// 루프백만 내는 주변. 방송 = `broadcast_to` 의 루프백 주소로 유니캐스트, 매직 패킷 = 기록, 켜짐 판정 = `powered` 값.
/// `plan_off` = 수신 주소 없음(Tailscale 없음 + LAN 받기 끔), `lan_off` = 이 PC 에 LAN 주소 없음(같은 서브넷 판정 거짓).
pub struct TestEnv {
    pub ip: Ipv4Addr,
    pub broadcast_to: Mutex<Vec<Ipv4Addr>>,
    /// (출발 주소, 목적지들, 패킷).
    pub magic: Mutex<Vec<(Ipv4Addr, Vec<SocketAddr>, Vec<u8>)>>,
    pub powered: Mutex<Powered>,
    pub probes: Mutex<Vec<Ipv4Addr>>,
    pub macs: Vec<[u8; 6]>,
    pub plan_off: AtomicBool,
    pub lan_off: AtomicBool,
    /// `socket_plan(lan)` 이 받은 `lan` 값들(호출 순서) — "같은 공유기에서도 연결 받기" 가 수신 계획에 닿았는지 본다.
    pub plan_calls: Mutex<Vec<bool>>,
}

impl TestEnv {
    pub fn new(ip: Ipv4Addr, mac_tail: u8) -> TestEnv {
        TestEnv {
            ip,
            broadcast_to: Mutex::new(Vec::new()),
            magic: Mutex::new(Vec::new()),
            powered: Mutex::new(Powered::Unknown),
            probes: Mutex::new(Vec::new()),
            macs: vec![[0x02, 0, 0, 0, 0x77, mac_tail]],
            plan_off: AtomicBool::new(false),
            lan_off: AtomicBool::new(false),
            plan_calls: Mutex::new(Vec::new()),
        }
    }
}

impl NetEnv for TestEnv {
    fn socket_plan(&self, lan: bool) -> SocketPlan {
        self.plan_calls.lock().unwrap().push(lan);
        if self.plan_off.load(Ordering::SeqCst) {
            return SocketPlan::default();
        }
        SocketPlan { tcp: vec![IpAddr::V4(self.ip)], udp: vec![self.ip] }
    }

    fn broadcast_targets(&self, port: u16) -> Vec<(Ipv4Addr, Vec<SocketAddr>)> {
        let to: Vec<SocketAddr> = self.broadcast_to.lock().unwrap().iter().map(|ip| SocketAddr::new(IpAddr::V4(*ip), port)).collect();
        vec![(self.ip, to)]
    }

    fn lan_addrs(&self) -> Vec<LanAddr> {
        if self.lan_off.load(Ordering::SeqCst) {
            return Vec::new();
        }
        // 127.77.0.0/16 — 하네스 주소 전부가 같은 "서브넷".
        vec![LanAddr { ip: self.ip, prefix: 16, if_index: 1 }]
    }

    fn physical_macs(&self) -> Vec<[u8; 6]> {
        self.macs.clone()
    }

    fn dial_source(&self, _remote: IpAddr) -> Option<IpAddr> {
        Some(IpAddr::V4(self.ip))
    }

    fn send_magic(&self, src: Ipv4Addr, targets: &[SocketAddr], packet: &[u8]) -> std::io::Result<usize> {
        self.magic.lock().unwrap().push((src, targets.to_vec(), packet.to_vec()));
        Ok(targets.len())
    }

    fn probe_power(&self, _via: &LanAddr, target: Ipv4Addr, _macs: &[[u8; 6]]) -> Powered {
        self.probes.lock().unwrap().push(target);
        *self.powered.lock().unwrap()
    }

    fn resolve(&self, host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
        host.parse::<IpAddr>()
            .map(|ip| vec![SocketAddr::new(ip, port)])
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::NotFound, "시험은 이름을 해석하지 않는다"))
    }
}

/// 고정 로컬 상태.
pub struct TestInfo;

impl LocalInfo for TestInfo {
    fn snapshot(&self) -> LocalSnapshot {
        LocalSnapshot {
            commit_ratio_milli: Some(612),
            avail_phys_bytes: Some(4 << 30),
            disk_free_bytes: Some(100 << 30),
            disk_total_bytes: Some(500 << 30),
            cpu_percent: Some(7),
            active_mode_name: Some("수업".into()),
            os_build: Some("10.0.0".into()),
            open_window_count: Some(3),
            protected_running: false,
        }
    }

    fn cleanup_summary(&self) -> Result<Vec<CategorySum>, ErrorCode> {
        Ok(vec![CategorySum { category: "regenerable".into(), bytes: 1000, count: 3, remote_executable_bytes: 0 }])
    }
}

/// 시험 인스턴스 하나. 버려지면(시험이 실패해 풀릴 때 포함) 서비스를 멈추고 코어(DB 연결)가 실제로 풀릴 때까지 잠깐 기다린다 —
/// 남은 연결·상태 요청 스레드가 DB 를 쥔 채 프로세스가 끝나 시험 홈 정리(`test_dir`)가 실패하지 않게(R-018 "성공·실패와 관계없이").
pub struct Node {
    pub name: String,
    pub home: DataHome,
    pub svc: PeerService,
    pub env: Arc<TestEnv>,
    pub clock: Arc<FakeClock>,
    pub wall: Arc<FakeWallMs>,
    /// 꺼낸 알림 전부(누적 — `peers.events` 는 꺼내면 비워진다).
    seen: Mutex<Vec<Value>>,
    /// 시험 홈 가드 — [`restart`] 가 새 노드로 넘긴다. 마지막 필드라 서비스(DB 연결)가 풀린 **뒤에** 버려진다.
    dir: Option<common::TestDir>,
}

impl Drop for Node {
    fn drop(&mut self) {
        let weak = Arc::downgrade(self.svc.core());
        self.svc.shutdown();
        let end = Instant::now() + Duration::from_secs(10);
        // 서비스 자신이 하나를 쥐고 있다 — 그 밖의 쥔 쪽(스레드)이 놓을 때까지.
        while weak.strong_count() > 1 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// 시험 인스턴스 만들기 옵션.
#[derive(Default)]
pub struct NodeOpts {
    pub peer_map: Option<tcp::PeerMap>,
    /// 이미 있는 시험 홈으로 다시 시작(새 루프백 주소). 그 홈의 가드는 `dir` 로 함께 넘긴다.
    pub home: Option<DataHome>,
    pub dir: Option<common::TestDir>,
    /// 배경 주기 스레드를 돌린다(유휴 비용 시험 — 기본은 시험이 `tick` 을 직접 부름).
    pub background: bool,
    /// 로컬 상태 공급원(없으면 [`TestInfo`] — 고정 값).
    pub info: Option<Arc<dyn LocalInfo>>,
    /// 수신 한도(없으면 운영 값 — R5-T8b 실패 계수 시험이 짧은 시한·작은 계수로 줄인다).
    pub limits: Option<pcdeck_core::peers::net::Limits>,
}

pub fn node(name: &str) -> Node {
    node_with(name, NodeOpts::default())
}

pub fn node_with(name: &str, o: NodeOpts) -> Node {
    let (home, dir) = match o.home {
        Some(h) => (h, o.dir),
        None => {
            let home = common::test_home(&format!("r5t6-{name}"));
            let dir = common::TestDir::adopt(home.root().to_path_buf());
            (home, Some(dir))
        }
    };
    let ip = harness::loopback_ip();
    let n = name.as_bytes().first().copied().unwrap_or(1);
    let env = Arc::new(TestEnv::new(ip, n));
    let clock = FakeClock::new(1_000_000);
    let wall = FakeWallMs::new(WALL0);
    let mut cfg = PeerConfig::production(name);
    cfg.background = o.background;
    cfg.dial_lan = Duration::from_secs(2);
    cfg.dial_manual = Duration::from_secs(2);
    cfg.magic_gap = Duration::from_millis(5);
    cfg.query_timing = pcdeck_core::peers::discover::QueryTiming { rounds: 1, interval: Duration::from_millis(400) };
    cfg.peer_map = o.peer_map;
    if let Some(l) = o.limits {
        cfg.limits = l;
    }
    let info = o.info.unwrap_or_else(|| Arc::new(TestInfo));
    let deps = Deps { mono: clock.clone(), wall: wall.clone(), env: env.clone(), info, cfg };
    let svc = PeerService::start_with(&home, deps).expect("서비스 시작");
    Node { name: name.to_owned(), home, svc, env, clock, wall, seen: Mutex::new(Vec::new()), dir }
}

/// 같은 시험 홈으로 서비스를 다시 시작(키·DB 그대로, 루프백 주소는 새로).
pub fn restart(n: Node) -> Node {
    restart_with(n, NodeOpts::default())
}

/// [`restart`] + 옵션(`home`·`dir` 은 이 함수가 채운다 — 가드는 새 노드로 옮긴다).
pub fn restart_with(mut n: Node, o: NodeOpts) -> Node {
    let home = n.home.clone();
    let name = n.name.clone();
    let dir = n.dir.take();
    drop(n);
    node_with(&name, NodeOpts { home: Some(home), dir, ..o })
}

impl Node {
    pub fn core(&self) -> &Arc<PeerCore> {
        self.svc.core()
    }

    pub fn ip(&self) -> Ipv4Addr {
        self.env.ip
    }

    /// 수신 주소(열려 있을 때).
    pub fn addr(&self) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(self.ip()), self.core().listen_port())
    }

    /// IF-09 — 화면과 같은 진입점.
    pub fn ipc(&self, cmd: &str, args: &str) -> Result<Value, CoreError> {
        let text = format!(r#"{{"v":1,"id":7,"cmd":"{cmd}","args":{args}}}"#);
        let req = PeersRequest::decode(&text).map_err(|e| e.error)?.expect("peers 묶음");
        ipc_peers::handle(&self.svc, req.command)
    }

    pub fn ok(&self, cmd: &str, args: &str) -> Value {
        self.ipc(cmd, args).unwrap_or_else(|e| panic!("{} {cmd}: {e:?}", self.name))
    }

    /// 별도 DB 연결(시험이 행을 읽고 고칠 때).
    pub fn db(&self) -> Database {
        Database::open(&self.home, "0.1.0-r5t6", 1_000).unwrap()
    }

    pub fn self_id(&self) -> String {
        store::load_self(self.db().conn()).unwrap().expect("자기 행").device_id
    }

    pub fn row(&self, id: &str) -> DeviceRow {
        store::load_device(self.db().conn(), id).unwrap().expect("기기 행")
    }

    pub fn host_status(&self) -> Value {
        self.ok("pairing.status", "{}").get("host").unwrap().clone()
    }

    pub fn joiner_status(&self) -> Value {
        self.ok("pairing.status", "{}").get("joiner").unwrap().clone()
    }

    /// 이 인스턴스의 기기 키(시험이 같은 키로 손수 연결할 때).
    pub fn key(&self) -> keys::DeviceKey {
        match keys::load(&self.home, self.db().conn()).unwrap() {
            KeyState::Ready(k) => k,
            other => panic!("키 상태 {other:?}"),
        }
    }

    /// 새 알림만(꺼낸 것은 [`Self::all_events`] 에도 남긴다).
    pub fn events(&self) -> Vec<Value> {
        let new = self.ok("peers.events", "{}").get("events").unwrap().as_array().unwrap().clone();
        self.seen.lock().unwrap().extend(new.iter().cloned());
        new
    }

    /// 지금까지 꺼낸 알림 전부 + 새 알림.
    pub fn all_events(&self) -> Vec<Value> {
        self.events();
        self.seen.lock().unwrap().clone()
    }

    /// `kind` 알림이 (누적해서) 보일 때까지 — 알림은 배경 스레드가 상태를 바꾼 **뒤에** 넣는 경우가 많다(호스트 `settle`·
    /// 조이너 `finish`·`apply_pending`·해제당함 처리).
    pub fn wait_event(&self, kind: &str) -> Value {
        let find = || self.all_events().into_iter().find(|e| e.get("kind").and_then(Value::as_str) == Some(kind));
        wait_for(&format!("{} 알림 {kind}", self.name), Duration::from_secs(15), || find().is_some());
        find().unwrap()
    }
}

pub fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_else(|| panic!("{k} 없음: {}", json::to_string(v))).to_owned()
}

pub fn wait_for(what: &str, within: Duration, cond: impl Fn() -> bool) {
    let end = Instant::now() + within;
    while Instant::now() < end {
        if cond() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(cond(), "기다렸지만 일어나지 않음: {what}");
}

pub fn joiner_phase(n: &Node) -> String {
    s(&n.joiner_status(), "phase")
}

pub fn host_phase(n: &Node) -> String {
    s(&n.host_status(), "phase")
}

/// `n` 이 본 `peer` 행이 `trusted` 이고 `n` 의 수신 소켓이 열렸다 — 상태 갱신(`refresh`)이 DB 를 바꾼 **뒤에** 소켓을 열므로 행만
/// 보고 바로 `n` 에게 요청하면 흔들린다.
pub fn wait_trusted(n: &Node, peer: &str) {
    wait_for(&format!("{} 이 본 기기 trusted + 수신", n.name), Duration::from_secs(15), || {
        n.row(peer).trust_state == TrustState::Trusted && n.core().listen_info().open
    });
}

/// 호스트 `h` 에서 대기를 시작해 코드를 받는다.
pub fn start_host(h: &Node, tailscale: bool) -> String {
    let v = h.ok("pairing.start_host", &format!(r#"{{"tailscale":{tailscale}}}"#));
    s(&v, "code")
}

/// 조이너 `j` 가 `to` 로 걸어 코드 입력 단계까지.
pub fn join_until_code(j: &Node, to: SocketAddr) {
    j.ok("pairing.join", &format!(r#"{{"address":"{to}"}}"#));
    wait_for("조이너 need_code", Duration::from_secs(10), || joiner_phase(j) == "need_code");
}

/// [`join_until_code`] + 호스트 세션 등록(`connected`)까지 — 조이너가 XX 3 을 보낸 뒤 호스트는 다른 스레드에서 세션을 연다.
pub fn join_until_connected(j: &Node, h: &Node) {
    join_until_code(j, h.addr());
    wait_for("호스트 connected", Duration::from_secs(10), || host_phase(h) == "connected");
}

/// 끝까지 페어링: `h` 호스트, `j` 조이너, 각자 상대에게 주는 권한. 반환 = (호스트가 본 조이너 id, 조이너가 본 호스트 id).
pub fn pair(h: &Node, j: &Node, h_gives: &str, j_gives: &str) -> (String, String) {
    let code = start_host(h, false);
    join_until_code(j, h.addr());
    j.ok("pairing.enter_code", &format!(r#"{{"code":"{code}"}}"#));
    wait_for("양쪽 승인 창", Duration::from_secs(15), || host_phase(h) == "approval" && joiner_phase(j) == "approval");
    j.ok("pairing.approve", &format!(r#"{{"perm":"{j_gives}"}}"#));
    h.ok("pairing.approve", &format!(r#"{{"perm":"{h_gives}"}}"#));
    wait_for("조이너 done", Duration::from_secs(15), || joiner_phase(j) == "done");
    wait_for("호스트 끝", Duration::from_secs(15), || host_phase(h) == "idle");
    let jid = j.self_id();
    let hid = h.self_id();
    (jid, hid)
}

/// 루프백 밖 송신 0(T5 와 같은 단언).
pub fn assert_loopback_only() {
    assert_eq!(harness::blocked_non_loopback(), 0, "시험 빌드 관문이 루프백 밖 주소를 거부한 적이 있음");
    let ext = harness::external_sockets().expect("소켓 표 조회");
    assert!(ext.is_empty(), "루프백 밖 소켓: {ext:?}");
}

/// 손수 IK 연결(같은 키로 — 재전송·변조 시험). 반환 = (스트림, 전송 상태, 보낸 IK 1 바이트).
pub fn raw_ik(to: SocketAddr, from: Ipv4Addr, key: &X25519KeyPair, peer_pk: [u8; 32]) -> Option<(TcpStream, Transport, Vec<u8>)> {
    let mut st = tcp::dial(to, Some(IpAddr::V4(from)), Header::Link, Duration::from_secs(2), POLICY).ok()?;
    let d = Instant::now() + Duration::from_secs(3);
    let mut hs = HandshakeState::new(Pattern::Ik, Role::Initiator, PROLOGUE_LINK, key, Some(peer_pk)).ok()?;
    let m1 = hs.write_message(wire::PROTO_PAYLOAD).ok()?;
    frame::write_message(&mut st, &m1, d).ok()?;
    let m2 = frame::read_message(&mut st, d).ok()?;
    hs.read_message(&m2).ok()?;
    Some((st, hs.into_transport().ok()?, m1))
}

/// 손수 요청 하나 — 응답(없으면 `None` = 조용히 닫힘).
pub fn raw_request(st: &mut TcpStream, tr: &mut Transport, req: &Request) -> Option<Response> {
    let d = Instant::now() + Duration::from_secs(5);
    let ct = tr.encrypt(&wire::encode_request(req)).ok()?;
    frame::write_message(st, &ct, d).ok()?;
    let r = frame::read_message(st, d).ok()?;
    wire::decode_response(&tr.decrypt(&r).ok()?)
}

/// 상대가 아무 바이트도 보내지 않고 닫았는가.
pub fn closed_silently(st: &mut TcpStream, within: Duration) -> bool {
    st.set_read_timeout(Some(within)).unwrap();
    let mut b = [0u8; 1];
    match st.read(&mut b) {
        Ok(0) => true,
        Ok(_) => false,
        Err(e) => matches!(
            e.kind(),
            std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted | std::io::ErrorKind::BrokenPipe
        ),
    }
}

/// 요청 봉투(시험 클라이언트).
pub fn envelope(from: &str, to: &str, counter: i64, ts_ms: i64, ty: &str, payload: &str) -> Request {
    let p = match json::parse(payload).unwrap() {
        Value::Object(o) => o,
        _ => panic!("payload 는 객체"),
    };
    let mut b = [0u8; 16];
    pcdeck_core::peers::crypto::cng::random(&mut b).unwrap();
    Request {
        msg_id: wire::hex_lower(&b),
        from: from.into(),
        to: to.into(),
        counter,
        ts_ms,
        type_name: ty.into(),
        payload: p,
    }
}
