//! R5-T6 두 인스턴스 시험 — 실제 소켓(루프백만, T5 하네스 주소)·실제 핸드셰이크·IF-09 진입점(PAIRING-SPEC v0.2.3 §5.1·§6·§7·§12,
//! MASTERPLAN-R5 AC-23·24·25·31(둘째 경우)·33·34·69·70·71·72·73 의 코어 쪽, 반증 R-1·R-3·R-6·R-7·R-8·R-10·R-11·R-12·R-18·R-20·R-21·
//! R-22, §6.8 C-1·C-2, CTO 결정 N-05·N-06·N-07·①).
//!
//! 중간자·가짜 호스트·가짜 조이너는 시험이 같은 라이브러리(Noise·T3 코드 확인)로 손수 만든다 — 패킷은 루프백 밖으로 나가지 않는다.
//! 모든 시험 끝에 [`assert_loopback_only`].

#[path = "peers_proto_support.rs"]
mod support;

use std::io::Write;
use std::sync::atomic::Ordering;
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};

use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use pcdeck_core::error::ErrorCode;
use pcdeck_core::json::{self, Value};
use pcdeck_core::peers::addr::Header;
use pcdeck_core::peers::crypto::cng::X25519KeyPair;
use pcdeck_core::peers::crypto::noise::{HandshakeState, PROLOGUE_PAIR, Pattern, Role, Transport};
use pcdeck_core::peers::net::harness;
use pcdeck_core::peers::net::{frame, tcp};
use pcdeck_core::peers::pairing::joiner::JOINER_FAIL_TEXT;
use pcdeck_core::peers::pairing::passkey::{FailedCodes, HostRun, JoinerRun, RunStatus};
use pcdeck_core::peers::types::{MsgType, PermLevel, Transport as PeerTransport, TrustState};
use pcdeck_core::peers::wire::{self, PairMsg};
use pcdeck_core::peers::{Permission, PeerError, Powered, fingerprint, poll, store};
use support::*;

const T: Duration = Duration::from_secs(15);

fn other_code(c: &str, k: u32) -> String {
    let v: u32 = c.parse().unwrap();
    format!("{:06}", (v + k) % 1_000_000)
}

fn approval(v: &Value) -> Value {
    v.get("approval").cloned().filter(|a| !a.is_null()).unwrap_or_else(|| panic!("승인 창 없음: {}", json::to_string(v)))
}

fn wrong_count(h: &Node) -> i64 {
    h.host_status().get("wrong_count").and_then(Value::as_i64).unwrap()
}

fn current_code(h: &Node) -> String {
    s(&h.ok("pairing.current_code", "{}"), "code")
}

fn kinds(evs: &[Value]) -> Vec<String> {
    evs.iter().map(|e| s(e, "kind")).collect()
}

/// DB 의 모든 표 글자 칸에 `needle` 이 있는가(I-P1 — 코드는 DB 에 없다).
fn db_contains(n: &Node, needle: &str) -> bool {
    let db = n.db();
    let c = db.conn();
    let tables: Vec<String> = {
        let mut st = c.prepare("SELECT name FROM sqlite_master WHERE type = 'table'").unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    for t in tables {
        let mut st = c.prepare(&format!("SELECT * FROM \"{t}\"")).unwrap();
        let cols = st.column_count();
        let mut rows = st.query([]).unwrap();
        while let Some(r) = rows.next().unwrap() {
            for i in 0..cols {
                if let Ok(rusqlite::types::ValueRef::Text(b)) = r.get_ref(i)
                    && String::from_utf8_lossy(b).contains(needle)
                {
                    return true;
                }
            }
        }
    }
    false
}

/// 조이너 시도 하나를 실패로 끝낸다(틀린 코드). 반환 = 넣은 코드.
fn failed_run(h: &Node, j: &Node, k: u32) -> String {
    let wrong = other_code(&current_code(h), k);
    join_until_code(j, h.addr());
    j.ok("pairing.enter_code", &format!(r#"{{"code":"{wrong}"}}"#));
    wait_for("조이너 실패", T, || joiner_phase(j) == "failed");
    wait_for("호스트 세션 끝", T, || host_phase(h) == "waiting" || host_phase(h) == "locked");
    wrong
}

// ---------------------------------------------------------------- 정상 흐름

#[test]
fn pairing_happy_path_confirm_value_and_pending_confirmation() {
    let h = node("hp-h");
    let j = node("hp-j");
    let code = start_host(&h, false);
    let tag = s(&h.host_status(), "tag");
    // T6b: 조이너 need_code(XX 3 을 보냄)와 호스트 세션 등록(XX 3 을 읽음)은 다른 스레드 — 기다린다(부하 중 99행 흔들림).
    join_until_connected(&j, &h);
    let inc = h.wait_event("pair_incoming");
    assert_eq!(s(&inc, "source"), j.ip().to_string(), "N-06: 다른 PC(<출발 주소>) — 인증 전 이름 없음");
    j.ok("pairing.enter_code", &format!(r#"{{"code":"{code}"}}"#));
    wait_for("양쪽 승인 창", T, || host_phase(&h) == "approval" && joiner_phase(&j) == "approval");
    let ha = approval(&h.host_status());
    let ja = approval(&j.joiner_status());
    // AC-69·N-05: 세션 확인 값이 두 화면에서 같고, 지문이 서로 맞물린다.
    assert_eq!(s(&ha, "confirm"), s(&ja, "confirm"));
    assert_eq!(s(&ha, "peer_fingerprint"), fingerprint(&j.self_id()));
    assert_eq!(s(&ja, "peer_fingerprint"), fingerprint(&h.self_id()));
    assert_eq!(s(&ha, "my_fingerprint"), s(&ja, "peer_fingerprint"));
    assert_eq!(s(&ha, "peer_name"), "hp-j", "코드 확인 뒤 hello 이름");
    assert_eq!(s(&ja, "peer_name"), "hp-h");
    assert_eq!(s(&ha, "default_perm"), "view");
    // I-P1: 상태·알림·DB 에 코드 없음.
    for v in [h.ok("pairing.status", "{}"), j.ok("pairing.status", "{}"), h.ok("peers.list", "{}")] {
        assert!(!json::to_string(&v).contains(&code), "IF-09 응답에 코드");
    }
    assert!(!db_contains(&h, &code) && !db_contains(&j, &code), "DB 에 코드");
    // 한쪽 승인만으로는 저장 0(AC-24 앞부분).
    j.ok("pairing.approve", r#"{"perm":"view"}"#);
    std::thread::sleep(Duration::from_millis(200));
    assert!(store::load_all(h.db().conn()).unwrap().iter().all(|r| r.is_self), "호스트 저장 0");
    h.ok("pairing.approve", r#"{"perm":"relay"}"#);
    wait_for("조이너 done", T, || joiner_phase(&j) == "done");
    wait_for("호스트 idle", T, || host_phase(&h) == "idle");
    let (jid, hid) = (j.self_id(), h.self_id());
    let hr = h.row(&jid);
    assert_eq!(hr.trust_state, TrustState::Trusted);
    assert_eq!((hr.perm_peer_to_me, hr.perm_me_to_peer), (PermLevel::Relay, PermLevel::View));
    // I-P6: 저장 때 0 — 조이너의 확인 요청(첫 IK 요청)이 이미 왔을 수 있어 in 은 0 또는 1, out 은 0.
    assert!(hr.last_msg_counter_in <= 1 && hr.last_msg_counter_out == 0, "I-P6 {} {}", hr.last_msg_counter_in, hr.last_msg_counter_out);
    assert_eq!(hr.transport, PeerTransport::Lan);
    // 조이너: pending → 첫 IK 요청 성공으로 trusted(§4.6) → refresh 가 그 뒤에 수신 소켓을 연다(trusted 1개 이상).
    wait_trusted(&j, &hid);
    let jr = j.row(&hid);
    assert_eq!((jr.perm_peer_to_me, jr.perm_me_to_peer), (PermLevel::View, PermLevel::Relay));
    // N-06: peer_label 은 hello 뒤 이름(호스트 쪽 시도 행).
    let label: String = h.db().conn().query_row("SELECT peer_label FROM pairing_attempts WHERE role = 'host' AND result = 'approved'", [], |r| r.get(0)).unwrap();
    assert_eq!(label, "hp-j");
    // 대기 꼬리표는 시도가 끝나면 화면에서 사라진다.
    assert!(h.host_status().get("tag").unwrap().is_null(), "{tag}");
    // 양쪽 상태 교환 — perm_granted 는 받는 쪽이 준 단계.
    let st = poll::poll_now(j.core(), &hid).unwrap();
    assert_eq!(st.perm_granted, Permission::Relay);
    assert!(j.core().listen_info().open, "trusted 1개 이상 → 조이너도 수신 소켓(wait_trusted 가 확인)");
    let st = poll::poll_now(h.core(), &jid).unwrap();
    assert_eq!(st.perm_granted, Permission::View);
    assert_eq!(h.row(&jid).last_msg_counter_out, 1);
    // 호스트 `settle` 은 대기를 닫은(idle) **뒤에** paired 알림을 넣는다.
    h.wait_event("paired");
    j.wait_event("paired");
    assert_loopback_only();
}

/// 발견(§5.1): 대기 중일 때만 응답, 꼬리표가 화면 값과 같다. 꼬리표 하나·주소 하나 = 고를 수 있음.
#[test]
fn discovery_answers_only_while_waiting() {
    let h = node("dc-h");
    let j = node("dc-j");
    j.env.broadcast_to.lock().unwrap().push(h.ip());
    let v = j.ok("pairing.discover", "{}");
    assert!(v.get("candidates").unwrap().as_array().unwrap().is_empty(), "대기 아님 → 응답 0(G-2)");
    start_host(&h, false);
    let tag = s(&h.host_status(), "tag");
    let v = j.ok("pairing.discover", "{}");
    let c = v.get("candidates").unwrap().as_array().unwrap();
    assert_eq!(c.len(), 1);
    assert_eq!(s(&c[0], "tag"), tag);
    assert_eq!(c[0].get("selectable").and_then(Value::as_bool), Some(true));
    assert_eq!(s(&c[0], "address"), h.addr().to_string());
    h.ok("pairing.cancel", "{}");
    assert_loopback_only();
}

// ---------------------------------------------------------------- 코드 단계 실패 (§6.2 P3·§6.8 C-1)

#[test]
fn wrong_code_consumes_on_both_sides() {
    let h = node("wc-h");
    let j = node("wc-j");
    let original = start_host(&h, false);
    let c1 = failed_run(&h, &j, 1);
    let js = j.joiner_status();
    assert_eq!(s(&js, "fail"), "code");
    assert_eq!(s(&js, "fail_text"), JOINER_FAIL_TEXT, "어느 쪽이 틀렸는지 구분 없는 문구(§6.2 P3)");
    wait_for("경고", T, || wrong_count(&h) == 1);
    // F-05.14 경고 — `settle` 은 계수(DB)·코드 교체 뒤에 알림을 넣는다.
    let w = h.wait_event("pair_wrong_code");
    assert_eq!(s(&w, "source"), j.ip().to_string());
    assert_ne!(current_code(&h), original, "호스트: 코드 폐기·새 코드(I-P3)");
    // 조이너: 같은 값으로는 실행을 시작하지 않는다(C-1).
    join_until_code(&j, h.addr());
    let e = j.ipc("pairing.enter_code", &format!(r#"{{"code":"{c1}"}}"#)).unwrap_err();
    assert_eq!(e.code, ErrorCode::LocalRefused);
    assert_eq!(e.message_ko, JOINER_FAIL_TEXT);
    // 옛 코드(호스트가 이미 버림)로는 성공하지 않는다 — 두 번째 실패(D).
    j.ok("pairing.enter_code", &format!(r#"{{"code":"{original}"}}"#));
    wait_for("둘째 실패", T, || joiner_phase(&j) == "failed");
    wait_for("둘째 계수", T, || wrong_count(&h) == 2);
    // 계수(DB) 뒤에 세션을 닫는다 — 닫히기 전에 걸면 "진행 중 1건" 에 막힌다.
    wait_for("호스트 대기로", T, || host_phase(&h) == "waiting");
    // C 실패 → D 실패 → C 재입력 = 거부(집합).
    join_until_code(&j, h.addr());
    assert_eq!(j.ipc("pairing.enter_code", &format!(r#"{{"code":"{c1}"}}"#)).unwrap_err().code, ErrorCode::LocalRefused);
    assert_eq!(j.ipc("pairing.enter_code", &format!(r#"{{"code":"{original}"}}"#)).unwrap_err().code, ErrorCode::LocalRefused);
    // 표식은 120초(단조) 뒤 만료.
    j.clock.advance(120_000);
    j.ok("pairing.enter_code", &format!(r#"{{"code":"{c1}"}}"#));
    wait_for("셋째 실패", T, || joiner_phase(&j) == "failed");
    assert!(store::load_all(h.db().conn()).unwrap().iter().all(|r| r.is_self), "저장 0");
    h.ok("pairing.cancel", "{}");
    assert_loopback_only();
}

/// 첫 `n` 공개 전에 끝남 → 계수 0·코드 유지(§6.2 P3 통일 규칙, R-2·R-3 앞부분).
#[test]
fn cancel_before_reveal_keeps_code_and_count() {
    let h = node("cb-h");
    let j = node("cb-j");
    let code = start_host(&h, false);
    // 호스트 세션이 열린 뒤에 취소해야 "대기로 돌아옴" 이 의미 있다(세션 등록 전이면 waiting 이 바로 참이고, 다음 걸기가 아직 남은
    // 세션에 막힌다).
    join_until_connected(&j, &h);
    j.ok("pairing.cancel", r#"{"role":"joiner"}"#);
    wait_for("호스트 대기로", T, || host_phase(&h) == "waiting");
    assert_eq!(current_code(&h), code, "코드 유지");
    assert_eq!(wrong_count(&h), 0, "계수 0");
    assert!(!kinds(&h.events()).iter().any(|k| k.starts_with("pair_wrong") || k.starts_with("pair_code_ok")));
    // 그 코드로 이어서 성공한다.
    join_until_code(&j, h.addr());
    j.ok("pairing.enter_code", &format!(r#"{{"code":"{code}"}}"#));
    wait_for("승인 창", T, || host_phase(&h) == "approval");
    h.ok("pairing.cancel", "{}");
    assert_loopback_only();
}

/// AC-23·R-7: 5회 → 잠금, 나가는 길 2개([새 코드 만들기]·10분 — 단조 시계, 벽시계를 뒤로 돌려도 늘지 않음).
#[test]
fn lock_after_five_with_two_exits() {
    let h = node("lk-h");
    let j = node("lk-j");
    start_host(&h, false);
    for k in 1..=5 {
        failed_run(&h, &j, k);
    }
    wait_for("잠금", T, || host_phase(&h) == "locked");
    assert_eq!(h.ipc("pairing.start_host", "{}").unwrap_err().code, ErrorCode::LocalRefused, "잠금 중 새 대기 불가");
    assert!(h.ipc("pairing.current_code", "{}").is_err(), "코드 표시 중단");
    let (res, until): (String, Option<i64>) = h
        .db()
        .conn()
        .query_row("SELECT result, locked_until_ms FROM pairing_attempts WHERE role = 'host' ORDER BY id DESC LIMIT 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((res.as_str(), until.is_some()), ("locked", true));
    // 잠금 중에는 페어링 머리말을 받지 않는다(대기 멈춤).
    j.ok("pairing.join", &format!(r#"{{"address":"{}"}}"#, h.addr()));
    wait_for("조이너 실패", T, || joiner_phase(&j) == "failed");
    // 출구 ①: [새 코드 만들기] — 즉시 해제.
    let v = h.ok("pairing.new_code", "{}");
    assert_eq!(s(&v, "code").len(), 6);
    assert_eq!(host_phase(&h), "waiting");
    // 다시 잠근 뒤 출구 ②: 10분(단조). 벽시계를 1시간 뒤로 돌려도 늘지 않는다.
    for k in 1..=5 {
        failed_run(&h, &j, k + 10);
    }
    wait_for("다시 잠금", T, || host_phase(&h) == "locked");
    h.wall.add(-3_600_000);
    h.clock.advance(599_999);
    h.svc.tick();
    assert_eq!(host_phase(&h), "locked");
    h.clock.advance(1);
    h.svc.tick();
    assert_eq!(host_phase(&h), "idle", "10분 뒤 시간 만료로 풀림(래치 아님)");
    start_host(&h, false);
    h.ok("pairing.cancel", "{}");
    assert_loopback_only();
}

/// C-2: 코드는 맞았지만 승인 단계에서 거절 → 호스트 +1·별도 경고·새 코드, 조이너는 같은 코드 거부, 양쪽 저장 0(AC-24).
#[test]
fn approval_reject_counts_and_consumes() {
    let h = node("ar-h");
    let j = node("ar-j");
    let code = start_host(&h, false);
    join_until_code(&j, h.addr());
    j.ok("pairing.enter_code", &format!(r#"{{"code":"{code}"}}"#));
    wait_for("승인 창", T, || host_phase(&h) == "approval" && joiner_phase(&j) == "approval");
    h.ok("pairing.reject", r#"{"role":"host"}"#);
    wait_for("조이너 실패", T, || joiner_phase(&j) == "failed");
    assert_eq!(s(&j.joiner_status(), "fail"), "not_approved");
    wait_for("호스트 계수", T, || wrong_count(&h) == 1);
    h.wait_event("pair_code_ok_not_approved");
    // 계수(DB)를 쓴 뒤 같은 `settle` 안에서 코드를 바꾼다 — 계수만 보고 바로 단언하면 흔들린다.
    wait_for("코드 소모", T, || current_code(&h) != code);
    join_until_code(&j, h.addr());
    assert_eq!(j.ipc("pairing.enter_code", &format!(r#"{{"code":"{code}"}}"#)).unwrap_err().code, ErrorCode::LocalRefused);
    for n in [&h, &j] {
        assert!(store::load_all(n.db().conn()).unwrap().iter().all(|r| r.is_self), "저장 0");
    }
    h.ok("pairing.cancel", "{}");
    assert_loopback_only();
}

// ---------------------------------------------------------------- 가짜 호스트·가짜 조이너·중간자

/// 가짜 호스트의 동작.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FakeHost {
    /// 이 코드로 코드 확인(틀리면 실패).
    Check(u32),
    /// 코드 확인 성공 → hello → approve 받음 → commit → ack 받음 → 사라짐(저장 안 함).
    CommitThenVanish(u32),
}

/// 루프백 가짜 호스트. 연결마다 받은 전송 메시지 수를 돌려준다.
fn spawn_fake_host(mode: FakeHost, conns: usize) -> (SocketAddr, JoinHandle<Vec<usize>>) {
    let ip = harness::loopback_ip();
    let l = TcpListener::bind(SocketAddr::new(IpAddr::V4(ip), 0)).unwrap();
    let addr = l.local_addr().unwrap();
    let h = std::thread::spawn(move || {
        let mut counts = Vec::new();
        for _ in 0..conns {
            let Ok((mut st, _)) = l.accept() else { break };
            counts.push(fake_host_conn(&mut st, mode).unwrap_or(0));
        }
        counts
    });
    (addr, h)
}

fn fake_host_conn(st: &mut TcpStream, mode: FakeHost) -> Option<usize> {
    let d = Instant::now() + Duration::from_secs(20);
    if frame::read_header(st, d).ok()? != Header::Pairing {
        return None;
    }
    let key = X25519KeyPair::generate().unwrap();
    let mut hs = HandshakeState::new(Pattern::Xx, Role::Responder, PROLOGUE_PAIR, &key, None).unwrap();
    hs.read_message(&frame::read_message(st, d).ok()?).ok()?;
    frame::write_message(st, &hs.write_message(wire::PROTO_PAYLOAD).unwrap(), d).ok()?;
    hs.read_message(&frame::read_message(st, d).ok()?).ok()?;
    let mut tr = hs.into_transport().unwrap();
    let h = *tr.handshake_hash();
    let code = match mode {
        FakeHost::Check(c) | FakeHost::CommitThenVanish(c) => c,
    };
    let mut run = HostRun::new(code, &h).unwrap();
    let mut n = 0;
    loop {
        let Ok(ct) = frame::read_message(st, d) else { return Some(n) };
        n += 1;
        let pt = tr.decrypt(&ct).ok()?;
        let out = run.on_message(&pt);
        if let Some(m) = out.send {
            frame::write_message(st, &tr.encrypt(&m).unwrap(), d).ok()?;
        }
        match out.status {
            RunStatus::Continue => {}
            RunStatus::Failed(_) => return Some(n),
            RunStatus::Verified => break,
        }
    }
    // CommitThenVanish: hello ↔ hello, approve → commit, ack → 닫음(저장·done 없음).
    let rd = |st: &mut TcpStream, tr: &mut Transport| -> Option<PairMsg> {
        PairMsg::decode(&tr.decrypt(&frame::read_message(st, d).ok()?).ok()?)
    };
    let wr = |st: &mut TcpStream, tr: &mut Transport, m: PairMsg| frame::write_message(st, &tr.encrypt(&m.encode()).unwrap(), d).ok();
    rd(st, &mut tr)?;
    wr(st, &mut tr, PairMsg::Hello { name: "fake-host".into(), app_version: "0".into() })?;
    let Some(PairMsg::Approve { .. }) = rd(st, &mut tr) else { return Some(n) };
    wr(st, &mut tr, PairMsg::Commit { perm: Permission::View })?;
    let _ = rd(st, &mut tr);
    Some(n)
}

/// 진짜 호스트에 거는 가짜 조이너(자기 키) — 코드 확인을 끝까지(코드를 알면 성공) 하고 hello 를 바꾼 이름으로 보낸 뒤 스트림을 쥔다.
fn fake_joiner_to_approval(host: SocketAddr, code: u32, name: &str) -> (TcpStream, Transport, String) {
    let ip = harness::loopback_ip();
    let mut st = tcp::dial(host, Some(IpAddr::V4(ip)), Header::Pairing, Duration::from_secs(2), POLICY).unwrap();
    let d = Instant::now() + Duration::from_secs(10);
    let key = X25519KeyPair::generate().unwrap();
    let id = store::device_id_of(key.public_key()).unwrap();
    let mut hs = HandshakeState::new(Pattern::Xx, Role::Initiator, PROLOGUE_PAIR, &key, None).unwrap();
    frame::write_message(&mut st, &hs.write_message(&[]).unwrap(), d).unwrap();
    hs.read_message(&frame::read_message(&mut st, d).unwrap()).unwrap();
    frame::write_message(&mut st, &hs.write_message(wire::PROTO_PAYLOAD).unwrap(), d).unwrap();
    let mut tr = hs.into_transport().unwrap();
    let h = *tr.handshake_hash();
    let mut failed = FailedCodes::new().unwrap();
    let (mut run, first) = JoinerRun::start(code, &h, &mut failed, Instant::now()).unwrap();
    frame::write_message(&mut st, &tr.encrypt(&first).unwrap(), d).unwrap();
    loop {
        let pt = tr.decrypt(&frame::read_message(&mut st, d).unwrap()).unwrap();
        let out = run.on_message(&pt, &mut failed, Instant::now());
        if let Some(m) = out.send {
            frame::write_message(&mut st, &tr.encrypt(&m).unwrap(), d).unwrap();
        }
        match out.status {
            RunStatus::Continue => {}
            RunStatus::Verified => break,
            RunStatus::Failed(r) => panic!("가짜 조이너 코드 확인 실패 {r:?}"),
        }
    }
    let hello = PairMsg::Hello { name: name.into(), app_version: "0".into() };
    frame::write_message(&mut st, &tr.encrypt(&hello.encode()).unwrap(), d).unwrap();
    let _host_hello = tr.decrypt(&frame::read_message(&mut st, d).unwrap()).unwrap();
    (st, tr, id)
}

/// R-21·I-P7(순차 중간자): 진짜 조이너는 가짜 호스트와 실패하고, 공격자는 진짜 호스트와 코드 확인까지 통과(시험이 코드를 알려 줌) →
/// 호스트 승인 창의 "상대 지문" ≠ 진짜 조이너의 "이 PC 지문", 이름은 흉내 낸 값.
#[test]
fn sequential_mitm_is_visible_on_the_approval_window() {
    let h = node("mi-h");
    let j = node("mi-j");
    let code = start_host(&h, false);
    let code_n: u32 = code.parse().unwrap();
    let (fake, fh) = spawn_fake_host(FakeHost::Check((code_n + 1) % 1_000_000), 1);
    join_until_code(&j, fake);
    j.ok("pairing.enter_code", &format!(r#"{{"code":"{code}"}}"#));
    wait_for("진짜 조이너 실패 화면", T, || joiner_phase(&j) == "failed");
    assert!(fh.join().unwrap()[0] > 0);
    let (_st, _tr, attacker_id) = fake_joiner_to_approval(h.addr(), code_n, "mi-j");
    wait_for("호스트 승인 창", T, || host_phase(&h) == "approval");
    let ha = approval(&h.host_status());
    assert_eq!(s(&ha, "peer_name"), "mi-j", "이름은 흉내 낼 수 있다(표시용)");
    assert_ne!(s(&ha, "peer_fingerprint"), fingerprint(&j.self_id()), "호스트의 상대 지문 ≠ 진짜 조이너의 이 PC 지문");
    assert_eq!(s(&ha, "peer_fingerprint"), fingerprint(&attacker_id));
    assert!(j.joiner_status().get("approval").unwrap().is_null(), "진짜 조이너에는 승인 창이 없다");
    h.ok("pairing.reject", r#"{"role":"host"}"#);
    wait_for("호스트 대기로", T, || host_phase(&h) == "waiting");
    h.ok("pairing.cancel", "{}");
    assert_loopback_only();
}

/// R-22: 가짜 호스트와 실패한 뒤 같은 코드 재입력 → 조이너가 실행 시작 거부, 가짜 호스트에 `pk_commit` 0.
#[test]
fn fake_host_failure_then_same_code_sends_nothing() {
    let j = node("fh-j");
    let (fake, fh) = spawn_fake_host(FakeHost::Check(123_456), 2);
    join_until_code(&j, fake);
    j.ok("pairing.enter_code", r#"{"code":"654321"}"#);
    wait_for("실패", T, || joiner_phase(&j) == "failed");
    join_until_code(&j, fake);
    assert_eq!(j.ipc("pairing.enter_code", r#"{"code":"654321"}"#).unwrap_err().code, ErrorCode::LocalRefused);
    j.ok("pairing.cancel", r#"{"role":"joiner"}"#);
    let counts = fh.join().unwrap();
    assert!(counts[0] > 0);
    assert_eq!(counts[1], 0, "두 번째 연결에서 받은 코드 확인 메시지 0");
    assert_loopback_only();
}

/// C-2 반증 2·R-8 셋째: `commit` 뒤 `ack` 전에 끊긴 조이너 → 호스트 저장 0·계수 0·경고 0, 코드는 소모.
#[test]
fn disconnect_after_commit_counts_nothing() {
    let h = node("ac-h");
    let code = start_host(&h, false);
    let (mut st, mut tr, _id) = fake_joiner_to_approval(h.addr(), code.parse().unwrap(), "x");
    wait_for("승인 창", T, || host_phase(&h) == "approval");
    let d = Instant::now() + Duration::from_secs(10);
    frame::write_message(&mut st, &tr.encrypt(&PairMsg::Approve { perm: Permission::View }.encode()).unwrap(), d).unwrap();
    h.ok("pairing.approve", r#"{"perm":"view","role":"host"}"#);
    let commit = PairMsg::decode(&tr.decrypt(&frame::read_message(&mut st, d).unwrap()).unwrap());
    assert_eq!(commit, Some(PairMsg::Commit { perm: Permission::View }));
    drop(st); // ack 없이 끊김
    wait_for("호스트 대기로", T, || host_phase(&h) == "waiting");
    assert_eq!(wrong_count(&h), 0, "commit 뒤 끊김 = 계수 0");
    assert!(!kinds(&h.events()).iter().any(|k| k.starts_with("pair_wrong") || k.starts_with("pair_code_ok")));
    assert_ne!(current_code(&h), code, "코드는 소모(20라운드가 끝났다)");
    assert!(store::load_all(h.db().conn()).unwrap().iter().all(|r| r.is_self), "호스트 저장 0");
    h.ok("pairing.cancel", "{}");
    assert_loopback_only();
}

/// §6.2 P5·§4.6: 조이너는 `commit` 을 받으면 `pending` 으로 저장하고, 첫 요청이 1분 안에 성공하지 않으면 `revoked` + 안내.
#[test]
fn joiner_pending_expires_when_host_never_saved() {
    let j = node("pd-j");
    let (fake, fh) = spawn_fake_host(FakeHost::CommitThenVanish(111_111), 1);
    join_until_code(&j, fake);
    j.ok("pairing.enter_code", r#"{"code":"111111"}"#);
    wait_for("승인 창", T, || joiner_phase(&j) == "approval");
    j.ok("pairing.approve", r#"{"perm":"view"}"#);
    wait_for("조이너 done(확인 중)", T, || joiner_phase(&j) == "done");
    fh.join().unwrap();
    let id = s(&j.joiner_status(), "device_id");
    assert_eq!(j.row(&id).trust_state, TrustState::Pending);
    // 저장 때 0(I-P6) — 확인 요청이 이미 한 번 나갔을 수 있다(보내기 전에 +1).
    assert!(j.row(&id).last_msg_counter_in == 0 && j.row(&id).last_msg_counter_out <= 1);
    assert!(!j.core().listen_info().open, "pending 은 소켓 조건에서 빠진다");
    let list = j.ok("peers.list", "{}");
    let dev = &list.get("devices").unwrap().as_array().unwrap()[0];
    assert_eq!(s(dev, "status"), "confirming");
    // 가짜 호스트는 사라졌다 — 1분(단조) 동안 확인 실패 → revoked.
    wait_for("첫 확인 시도 실패(창 시작)", T, || poll::status_of(j.core(), &id).pending_since_ms.is_some() && !poll::status_of(j.core(), &id).in_flight);
    assert_eq!(j.row(&id).trust_state, TrustState::Pending, "창 안의 실패는 그대로 확인 중");
    j.clock.advance(60_000);
    wait_for("pending 판정", T, || {
        j.svc.tick();
        j.row(&id).trust_state == TrustState::Revoked
    });
    // `apply_pending` 은 DB 판정 뒤에 알림 — 확인 요청 스레드가 판정했을 수도 있다.
    j.wait_event("pending_failed");
    assert_loopback_only();
}

// ---------------------------------------------------------------- 해제·재전송·카운터

/// AC-25: [연결 끊기] → 상대는 `unpair_notice` 로 해제당함, 같은 키의 접속은 `REVOKED`, 신뢰 기기 0 이면 연결 0(소켓 닫힘).
#[test]
fn revoke_then_revoked_reply_then_no_listener() {
    let h = node("rv-h");
    let j1 = node("rv-j1");
    let j2 = node("rv-j2");
    let (id1, hid) = pair(&h, &j1, "view", "view");
    wait_trusted(&j1, &hid); // unpair_notice 를 받으려면 j1 이 듣고 있어야 한다
    let (id2, _) = pair(&h, &j2, "view", "view");
    wait_trusted(&j2, &hid);
    let v = h.ok("peers.revoke", &format!(r#"{{"device_id":"{id1}"}}"#));
    assert_eq!(v.get("changed").and_then(Value::as_bool), Some(true));
    wait_for("j1 해제당함", T, || j1.row(&hid).trust_state == TrustState::Revoked);
    j1.wait_event("revoked_by_peer"); // DB 해제 뒤에 알림
    let r = h.row(&id1);
    assert_eq!((r.trust_state, r.perm_peer_to_me), (TrustState::Revoked, PermLevel::None));
    assert!(r.last_address.is_none());
    // j1 의 키로 손수 요청 → 인증된 REVOKED(호스트는 j2 때문에 아직 듣는다).
    let key = j1.key();
    let (mut st, mut tr, _) = raw_ik(h.addr(), j1.ip(), key.pair(), *h.key().public_key()).expect("IK");
    let resp = raw_request(&mut st, &mut tr, &envelope(&id1, &hid, 999, WALL0, "ping", "{}")).expect("응답");
    assert_eq!(resp.result, Err(ErrorCode::Revoked));
    // j2 도 끊으면 신뢰 기기 0 → 수신 소켓 0 → 연결 자체가 안 된다(R-18).
    let addr = h.addr();
    h.ok("peers.revoke", &format!(r#"{{"device_id":"{id2}"}}"#));
    assert!(!h.core().listen_info().open);
    assert!(TcpStream::connect_timeout(&addr, Duration::from_secs(1)).is_err(), "해제 뒤 연결 0");
    assert_loopback_only();
}

/// AC-71·R-20: 옛 카운터(in=500)가 남은 `revoked` 행 + 같은 키로 다시 페어링 → 양쪽 0, 첫 요청 성공. 음성 대조(초기화가 없던 상태
/// 를 시험 DB 에 직접 넣음) → `REPLAY`.
#[test]
fn repairing_resets_counters_with_negative_control() {
    let h = node("rc-h");
    let j = node("rc-j");
    let (jid, hid) = pair(&h, &j, "view", "view");
    wait_trusted(&j, &hid);
    for _ in 0..3 {
        h.clock.advance(1_000);
        poll::poll_now(j.core(), &hid).unwrap();
    }
    h.db().conn().execute("UPDATE devices SET last_msg_counter_in = 500 WHERE device_id = ?1", [&jid]).unwrap();
    h.ok("peers.revoke", &format!(r#"{{"device_id":"{jid}"}}"#));
    wait_for("j 해제당함", T, || j.row(&hid).trust_state == TrustState::Revoked);
    assert_eq!(h.row(&jid).last_msg_counter_in, 500, "해제 행에 옛 카운터");
    pair(&h, &j, "view", "view");
    let (hr, jr) = (h.row(&jid), j.row(&hid));
    assert_eq!((hr.last_msg_counter_in, hr.last_msg_counter_out), (0, 0), "되살린 행도 0(I-P6)");
    assert_eq!(hr.trust_state, TrustState::Trusted);
    wait_trusted(&j, &hid);
    let _ = jr;
    h.clock.advance(1_000);
    let first = poll::poll_now(j.core(), &hid);
    assert!(first.is_ok(), "첫 요청 성공(REPLAY 아님): {:?}", first.err());
    // 음성 대조: 초기화가 없었다면(in=500 그대로) → REPLAY.
    h.db().conn().execute("UPDATE devices SET last_msg_counter_in = 500 WHERE device_id = ?1", [&jid]).unwrap();
    h.clock.advance(1_000);
    let e = poll::request(j.core(), &hid, MsgType::Ping, pcdeck_core::json::Object::new()).unwrap_err();
    assert_eq!(e, PeerError::Remote { code: ErrorCode::Replay, skew_ms: None });
    assert_loopback_only();
}

/// AC-31 둘째 경우·R-10·R-11·R-12·AC-34·S-22: 녹음 암호문 재생 = 조용히 닫힘, 1비트 변조 = 닫힘, 모르는 키 = 0바이트, IK 1 만으로
/// 상태 변화 0.
#[test]
fn replay_bitflip_unknown_key_are_silent() {
    let h = node("rp-h");
    let j = node("rp-j");
    let (jid, hid) = pair(&h, &j, "view", "view");
    wait_trusted(&j, &hid);
    let key = j.key();
    let hpk = *h.key().public_key();
    // 정당한 연결 하나를 녹음(IK 1 + 요청 암호문).
    let (mut st, mut tr, m1) = raw_ik(h.addr(), j.ip(), key.pair(), hpk).unwrap();
    let req = envelope(&jid, &hid, 100, WALL0, "ping", "{}");
    let ct = tr.encrypt(&wire::encode_request(&req)).unwrap();
    let d = Instant::now() + Duration::from_secs(5);
    frame::write_message(&mut st, &ct, d).unwrap();
    let resp = wire::decode_response(&tr.decrypt(&frame::read_message(&mut st, d).unwrap()).unwrap()).unwrap();
    assert!(resp.result.is_ok());
    assert_eq!(h.row(&jid).last_msg_counter_in, 100);
    // 재생: 같은 IK 1 → 받는 쪽은 새 임시 키로 IK 2 → 같은 암호문은 복호 실패 → 조용히 닫힘(REPLAY 응답 아님).
    let mut st2 = tcp::dial(h.addr(), Some(IpAddr::V4(j.ip())), Header::Link, Duration::from_secs(2), POLICY).unwrap();
    frame::write_message(&mut st2, &m1, d).unwrap();
    let _ik2 = frame::read_message(&mut st2, d).unwrap();
    frame::write_message(&mut st2, &ct, d).unwrap();
    assert!(closed_silently(&mut st2, Duration::from_secs(3)), "녹음 암호문 = 무응답");
    // 1비트 변조한 IK 1 → IK 2 없이 닫힘.
    let mut st3 = tcp::dial(h.addr(), Some(IpAddr::V4(j.ip())), Header::Link, Duration::from_secs(2), POLICY).unwrap();
    let mut bad = m1.clone();
    let last = bad.len() - 1;
    bad[last] ^= 0x01;
    frame::write_message(&mut st3, &bad, d).unwrap();
    assert!(closed_silently(&mut st3, Duration::from_secs(3)), "변조 = 무응답");
    // 모르는 키 → 0바이트(AC-34).
    let stranger = X25519KeyPair::generate().unwrap();
    let mut st4 = tcp::dial(h.addr(), Some(IpAddr::V4(j.ip())), Header::Link, Duration::from_secs(2), POLICY).unwrap();
    let mut hs = HandshakeState::new(Pattern::Ik, Role::Initiator, pcdeck_core::peers::crypto::noise::PROLOGUE_LINK, &stranger, Some(hpk)).unwrap();
    frame::write_message(&mut st4, &hs.write_message(wire::PROTO_PAYLOAD).unwrap(), d).unwrap();
    assert!(closed_silently(&mut st4, Duration::from_secs(3)), "모르는 키 = 응답 바이트 0");
    // IK 1 만 보내고 끊음 → 상태 변화 0(S-22).
    let before = h.row(&jid);
    let mut st5 = tcp::dial(h.addr(), Some(IpAddr::V4(j.ip())), Header::Link, Duration::from_secs(2), POLICY).unwrap();
    let mut hs5 = HandshakeState::new(Pattern::Ik, Role::Initiator, pcdeck_core::peers::crypto::noise::PROLOGUE_LINK, key.pair(), Some(hpk)).unwrap();
    frame::write_message(&mut st5, &hs5.write_message(wire::PROTO_PAYLOAD).unwrap(), d).unwrap();
    let _ = frame::read_message(&mut st5, d);
    drop(st5);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(h.row(&jid), before, "IK 1 만으로 상태 변화 0");
    assert_eq!(h.row(&jid).last_msg_counter_in, 100, "재생·변조로 카운터 불변");
    let _ = st.flush();
    assert_loopback_only();
}

// ---------------------------------------------------------------- Tailscale 첫 페어링 창 + 확인 (CTO 결정 ①·TD-2)

/// 출발 주소를 100.64.x 로 보이게 한 호스트: "Tailscale 주소로 받기" 를 끈 대기는 페어링 머리말을 닫고, 켠 대기는 받는다. 저장은
/// `manual_address`(P-6). 조이너의 첫 확인 요청(CGNAT 출발)이 문의 신뢰 주소 갱신 덕분에 통과해 `trusted` 가 된다.
#[test]
fn tailscale_first_pairing_window_and_confirmation() {
    let fake_src: IpAddr = "100.64.7.7".parse().unwrap();
    let map: tcp::PeerMap = std::sync::Arc::new(move |_ip| fake_src);
    let h = node_with("ts-h", NodeOpts { peer_map: Some(map), ..NodeOpts::default() });
    let j = node("ts-j");
    // 받기 꺼짐 → 머리말 닫힘(조이너는 XX 2 를 못 받음).
    start_host(&h, false);
    j.ok("pairing.join", &format!(r#"{{"address":"{}"}}"#, h.addr()));
    wait_for("조이너 실패", T, || joiner_phase(&j) == "failed");
    assert_eq!(s(&j.joiner_status(), "fail"), "unreachable");
    h.ok("pairing.cancel", "{}");
    // 받기 켬 → 미등록 100.64/10 의 페어링 머리말을 받는다.
    let code = start_host(&h, true);
    join_until_code(&j, h.addr());
    j.ok("pairing.enter_code", &format!(r#"{{"code":"{code}"}}"#));
    wait_for("승인 창", T, || host_phase(&h) == "approval" && joiner_phase(&j) == "approval");
    assert_eq!(approval(&h.host_status()).get("shared_address_warning").and_then(Value::as_bool), Some(true), "F-05.6 경고");
    j.ok("pairing.approve", r#"{"perm":"view"}"#);
    h.ok("pairing.approve", r#"{"perm":"view"}"#);
    wait_for("done", T, || joiner_phase(&j) == "done" && host_phase(&h) == "idle");
    let (jid, hid) = (j.self_id(), h.self_id());
    let hr = h.row(&jid);
    assert_eq!(hr.transport, PeerTransport::ManualAddress);
    assert_eq!(hr.manual_address.as_deref(), Some("100.64.7.7"));
    // 대기가 끝났어도 신뢰 기기의 마지막 주소라 연결 머리말·인증 뒤 판정을 통과 → 조이너 trusted.
    wait_for("조이너 trusted(CGNAT 출발 확인 요청)", T, || j.row(&hid).trust_state == TrustState::Trusted);
    assert_loopback_only();
}

// ---------------------------------------------------------------- 깨우기 (직접 경로)

/// §10.1·§10.4: MAC 을 받아 둔 기기를 직접 경로로 깨우고 90초 확인 — 상대가 바로 응답 → `connected`, `wake_result` 1행. 켜짐
/// 판정은 시험 주변 값(실제 ARP 0).
#[test]
fn wake_direct_then_connected() {
    let a = node("wk-a");
    let t = node("wk-t");
    let (tid, aid) = pair(&a, &t, "view", "view");
    wait_trusted(&t, &aid); // 다음 줄의 상태 요청은 t 의 수신 소켓으로 간다
    assert!(a.ipc("peers.wake", &format!(r#"{{"device_id":"{tid}"}}"#)).is_err(), "MAC 을 모르면 못 깨운다");
    poll::poll_now(a.core(), &tid).unwrap(); // 상태 교환 = MAC 받아 둠
    *a.env.powered.lock().unwrap() = Powered::Yes;
    let p = a.ok("peers.probe_power", &format!(r#"{{"device_id":"{tid}"}}"#));
    assert_eq!((s(&p, "powered").as_str(), s(&p, "route").as_str()), ("yes", "direct"));
    let v = a.ok("peers.wake", &format!(r#"{{"device_id":"{tid}"}}"#));
    assert_eq!(s(&v, "route"), "direct");
    let sent = a.env.magic.lock().unwrap().clone();
    assert_eq!(sent.len(), 3, "MAC 1개 × 3회");
    assert_eq!(sent[0].2, pcdeck_core::peers::wake::magic_packet(&t.env.macs[0]).to_vec());
    a.wait_event("wake_result");
    let n: i64 = a
        .db()
        .conn()
        .query_row("SELECT COUNT(*) FROM event_log WHERE kind = 'wake_result' AND detail_json LIKE '%connected%'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
    assert_loopback_only();
}

// ---------------------------------------------------------------- 기록·글자

/// §13·T5 `take_rejections`: 거부 집계는 1분마다 `peer_rejected{reason, count, window_sec}` 1행 — 주소·키·본문 없음.
#[test]
fn rejections_are_logged_per_minute() {
    let h = node("rj-h");
    start_host(&h, false);
    for _ in 0..2 {
        let mut st = TcpStream::connect(h.addr()).unwrap();
        st.write_all(b"XXXX\x01L").unwrap();
        assert!(closed_silently(&mut st, Duration::from_secs(3)), "머리말 위반 = 무응답");
    }
    std::thread::sleep(Duration::from_millis(100));
    h.svc.tick();
    let count = |h: &Node| -> i64 {
        h.db().conn().query_row("SELECT COUNT(*) FROM event_log WHERE kind = 'peer_rejected'", [], |r| r.get(0)).unwrap()
    };
    assert_eq!(count(&h), 0, "1분이 지나기 전에는 쓰지 않는다");
    h.clock.advance(60_000);
    h.svc.tick();
    assert_eq!(count(&h), 1);
    let d: String = h.db().conn().query_row("SELECT detail_json FROM event_log WHERE kind = 'peer_rejected'", [], |r| r.get(0)).unwrap();
    let v = json::parse(&d).unwrap();
    assert_eq!((s(&v, "reason").as_str(), v.get("count").and_then(Value::as_i64), v.get("window_sec").and_then(Value::as_i64)), ("frame", Some(2), Some(60)));
    assert!(!d.contains("127."), "주소 없음");
    h.ok("pairing.cancel", "{}");
    assert_loopback_only();
}

/// AC-73·R-23(코어 쪽): `hello` 이름의 방향 제어·제로폭·태그 문자·C0·64바이트 초과는 정규화된 뒤에만 승인 창·DB 에 들어간다.
#[test]
fn peer_text_is_normalized_before_screen_and_db() {
    let h = node("tx-h");
    let code = start_host(&h, false);
    let nasty = format!("\u{202E}evil\u{200B}\u{E0041}\u{0007}<img src=x onerror=alert(1)>{}", "가".repeat(30));
    let (mut st, mut tr, jid) = fake_joiner_to_approval(h.addr(), code.parse().unwrap(), &nasty);
    wait_for("승인 창", T, || host_phase(&h) == "approval");
    let name = s(&approval(&h.host_status()), "peer_name");
    assert!(!name.chars().any(|c| matches!(c, '\u{202E}' | '\u{200B}' | '\u{E0041}' | '\u{0007}')), "{name:?}");
    assert!(name.len() <= 64, "64바이트 상한");
    assert!(name.starts_with("evil<img"), "글자는 글자로(요소 생성은 화면 규칙 — textContent)");
    let d = Instant::now() + Duration::from_secs(10);
    frame::write_message(&mut st, &tr.encrypt(&PairMsg::Approve { perm: Permission::View }.encode()).unwrap(), d).unwrap();
    h.ok("pairing.approve", r#"{"perm":"view","role":"host"}"#);
    let _commit = tr.decrypt(&frame::read_message(&mut st, d).unwrap()).unwrap();
    frame::write_message(&mut st, &tr.encrypt(&PairMsg::Ack.encode()).unwrap(), d).unwrap();
    wait_for("저장", T, || store::load_device(h.db().conn(), &jid).unwrap().is_some());
    let row = h.row(&jid);
    assert_eq!(row.display_name, name, "DB 에 정규화 값만");
    let label: String = h.db().conn().query_row("SELECT peer_label FROM pairing_attempts WHERE device_id = ?1", [&jid], |r| r.get(0)).unwrap();
    assert_eq!(label, name);
    assert_loopback_only();
}

// ---------------------------------------------------------------- 받을 주소 없음 · 승인 60초 · 오프라인·다시 찾기 · 깨우기 대행·확인

/// 수신 주소가 없으면(Tailscale 없음 + LAN 받기 끔 — 기본값) 닿을 수 없는 코드를 띄우지 않는다.
#[test]
fn start_host_without_listen_address_refuses() {
    let h = node("na-h");
    h.env.plan_off.store(true, Ordering::SeqCst);
    let e = h.ipc("pairing.start_host", "{}").unwrap_err();
    assert_eq!(e.code, ErrorCode::LocalRefused);
    assert!(e.message_ko.contains("같은 공유기에서도 연결 받기"), "{}", e.message_ko);
    assert_eq!(host_phase(&h), "idle");
    assert!(!h.core().listen_info().open, "소켓 0");
    h.env.plan_off.store(false, Ordering::SeqCst);
    start_host(&h, false);
    assert!(h.core().listen_info().open);
    h.ok("pairing.cancel", "{}");
    assert_loopback_only();
}

/// R-8 둘째·C-2: 승인 창 60초(단조) 무응답 → 양쪽 끝·저장 0·호스트 +1(별도 경고)·코드 소모.
#[test]
fn approval_timeout_rejects_and_counts() {
    let h = node("at-h");
    let j = node("at-j");
    let code = start_host(&h, false);
    join_until_code(&j, h.addr());
    j.ok("pairing.enter_code", &format!(r#"{{"code":"{code}"}}"#));
    wait_for("승인 창", T, || host_phase(&h) == "approval" && joiner_phase(&j) == "approval");
    j.ok("pairing.approve", r#"{"perm":"view"}"#);
    h.clock.advance(60_000);
    wait_for("조이너 끝", T, || joiner_phase(&j) == "failed");
    assert_eq!(s(&j.joiner_status(), "fail"), "not_approved");
    wait_for("호스트 계수", T, || wrong_count(&h) == 1);
    h.wait_event("pair_code_ok_not_approved");
    wait_for("코드 소모", T, || current_code(&h) != code);
    for n in [&h, &j] {
        assert!(store::load_all(n.db().conn()).unwrap().iter().all(|r| r.is_self), "저장 0");
    }
    h.ok("pairing.cancel", "{}");
    assert_loopback_only();
}

/// §11·§5.2·S-17: 연속 실패 3번 → "응답 없음"(다시 찾기 1회), 상대가 새 주소로 옮긴 뒤 다시 찾기가 `K_loc` 태그로 찾아 IK 가 성공한
/// 주소만 `last_address` 로, 상태는 성공 1번으로 즉시 "연결됨"(래치 아님).
#[test]
fn offline_then_locate_finds_new_address() {
    let h = node("lo-h");
    let j = node("lo-j");
    let (jid, hid) = pair(&h, &j, "view", "view");
    wait_trusted(&j, &hid);
    h.clock.advance(1_000);
    poll::poll_now(h.core(), &jid).unwrap();
    let old = h.row(&jid).last_address.clone().unwrap();
    let j2 = restart(j);
    assert!(j2.core().listen_info().open, "재시작한 조이너 — trusted 1개 → 새 주소에서 수신");
    let status = |h: &Node| -> String {
        let list = h.ok("peers.list", "{}");
        let d = list.get("devices").unwrap().as_array().unwrap().iter().find(|d| s(d, "device_id") == jid).cloned().unwrap();
        s(&d, "status")
    };
    for _ in 0..3 {
        h.clock.advance(1_000);
        assert!(poll::poll_now(h.core(), &jid).is_err());
    }
    assert_eq!(status(&h), "no_response", "3번 연속 실패");
    assert_eq!(h.row(&jid).last_address.as_deref(), Some(old.as_str()), "찾지 못하면 주소 그대로");
    // 같은 LAN 의 새 주소로 다시 찾기(5분 간격).
    h.env.broadcast_to.lock().unwrap().push(j2.ip());
    h.clock.advance(300_000);
    let _ = poll::poll_now(h.core(), &jid);
    assert_eq!(h.row(&jid).last_address, Some(j2.addr().to_string()), "IK 가 성공한 새 주소만 기록");
    assert_eq!(status(&h), "connected", "성공 1번으로 복귀");
    h.clock.advance(1_000);
    assert!(poll::poll_now(h.core(), &jid).is_ok(), "이후 새 주소로 바로");
    assert_loopback_only();
}

/// §10.1 대행 경로(요청자 → 대행 PC → 매직 패킷) + 90초 확인 `connected`, AC-26(경로 없음 = 성공 표시 없음).
#[test]
fn wake_via_relay_end_to_end_and_no_route() {
    let a = node("wr-a");
    let r = node("wr-r");
    let t = node("wr-t");
    let (_aid_at_r, rid) = pair(&r, &a, "relay", "view");
    wait_trusted(&a, &rid);
    let (tid_at_r, _) = pair(&r, &t, "view", "view");
    wait_trusted(&t, &rid);
    let (tid, aid) = pair(&a, &t, "view", "view");
    wait_trusted(&t, &aid);
    assert_eq!(tid, tid_at_r);
    for (who, peer, rx) in [(&r, &tid, &t), (&a, &tid, &t), (&a, &rid, &r)] {
        rx.clock.advance(1_000);
        poll::poll_now(who.core(), peer).unwrap();
    }
    assert_eq!(a.row(&rid).perm_me_to_peer, PermLevel::Relay, "대행 PC 가 준 단계(perm_granted)");
    a.env.lan_off.store(true, Ordering::SeqCst); // 직접 경로 없음
    *r.env.powered.lock().unwrap() = Powered::Yes;
    t.clock.advance(1_000);
    let v = a.ok("peers.wake", &format!(r#"{{"device_id":"{tid}"}}"#));
    assert_eq!(s(&v, "route"), "relay");
    let sent = r.env.magic.lock().unwrap().clone();
    assert_eq!(sent.len(), 3, "대행 PC 가 자기 기록 MAC 으로 3회");
    assert_eq!(sent[0].2, pcdeck_core::peers::wake::magic_packet(&t.env.macs[0]).to_vec());
    assert!(a.env.magic.lock().unwrap().is_empty(), "요청자는 보내지 않음");
    wait_for("확인 결과", T, || {
        a.events().iter().any(|e| s(e, "kind") == "wake_result" && s(e, "outcome") == "connected" && s(e, "route") == "relay")
    });
    r.wait_event("remote_request"); // 대행 PC 화면 알림(F-05.12)
    // AC-26: 대행 후보가 없으면(대행 PC 해제) 경로 없음 — 보낸 것 없음.
    a.ok("peers.revoke", &format!(r#"{{"device_id":"{rid}"}}"#));
    let before = r.env.magic.lock().unwrap().len();
    let e = a.ipc("peers.wake", &format!(r#"{{"device_id":"{tid}"}}"#)).unwrap_err();
    assert!(e.message_ko.contains("깨울 수 있는 PC 가 같은 네트워크에 없습니다"), "{}", e.message_ko);
    assert_eq!(r.env.magic.lock().unwrap().len(), before);
    assert_loopback_only();
}

/// §10.4·TD-5: 켜짐 확인 90초 — 상대 pcdeck 이 응답하지 않을 때 켜짐 판정이 `yes` 면 `powered_no_session`("켜짐 · 로그인 대기"),
/// `no` 면 `no_signal`. 단조 시계를 민다(90초를 기다리지 않음).
#[test]
fn wake_confirm_outcomes_without_session() {
    for (p, want) in [(Powered::Yes, "powered_no_session"), (Powered::No, "no_signal")] {
        let a = node("wn-a");
        let t = node("wn-t");
        let (tid, aid) = pair(&a, &t, "view", "view");
        wait_trusted(&t, &aid);
        poll::poll_now(a.core(), &tid).unwrap();
        drop(t); // 꺼짐(로그인 전) 흉내 — 수신 0
        *a.env.powered.lock().unwrap() = p;
        let v = a.ok("peers.wake", &format!(r#"{{"device_id":"{tid}"}}"#));
        assert_eq!(s(&v, "route"), "direct");
        a.clock.advance(90_000);
        wait_for("확인 결과", T, || a.events().iter().any(|e| s(e, "kind") == "wake_result" && s(e, "outcome") == want));
        let n: i64 = a
            .db()
            .conn()
            .query_row("SELECT COUNT(*) FROM event_log WHERE kind = 'wake_result' AND detail_json LIKE ?1", [format!("%{want}%")], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1, "{want}");
    }
    assert_loopback_only();
}
