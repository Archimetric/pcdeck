//! R5-T8 시험 — 기존 `peers_*.rs` 가 비워 둔 곳만 채운다(MASTERPLAN-R5 R5-T8 행, 대응표 = `docs/r5/measurements/T8-RESULT.md`).
//!
//! - AC-37 둘째 절: 같은 PC 에서 데이터 폴더를 지우고 다시 설치(= 새 시험 홈)하면 `device_id` 가 달라진다(하드웨어 기반 아님).
//!   같은 설치(같은 홈 재시작)는 같은 id — 대조군. 하드웨어 조회 호출 0 은 정적 검사(`tests/r5/t8_static.py`).
//! - AC-39 ①: 실제 연결(루프백 IK)로 보낸 `cleanup_summary_request` 의 응답 **복호 평문 바이트**에 카나리 경로·파일 이름 0, 분류별 합계는
//!   있음(양성 대조). 받는 쪽 공급원은 앱과 같은 `peers::local::last_rules_summary`(경로를 심은 `cleanup_items` 위).
//! - AC-68: `pairing_attempts.wrong_code_count=1`·`peer_event{event:'pair_wrong_code'}` 1행(DB), 음성 대조군 = 올바른 코드면 0행·알림 0.
//! - R-4: 120초(단조) 만료 코드 → `expired` 행, 수신 소켓 닫힘, 같은 코드로는 연결조차 안 됨.
//! - R-25 중 기존 시험이 안 본 칸: 벽시계를 **앞으로** 1시간(잠금 중), 코드 대기 중 ±1시간, 속도 제한 중 ±1시간 → 타이머는 단조 시계
//!   그대로(늘지도 줄지도 않음). 시스템 시계는 건드리지 않는다(가짜 벽시계).
//! - 카나리(PAIRING-SPEC §16 "없음" 칸 · §6.6 I-P1 S-20): 정상 흐름 하나(페어링·상태 교환·메인 PC 지정·깨우기·해제)를 돈 뒤 **코드·기기 개인 키·
//!   MAC·주소** 를 DB 파일 바이트(본체·WAL·SHM, UTF-8·UTF-16LE)·`event_log` 전 칸·IF-09 응답(코드는 `pairing.start_host`·`new_code`·
//!   `current_code` 제외)에서 찾는다. §16 이 허용한 칸(`devices.mac_addresses_json`·`last_address`·`manual_address`,
//!   `pairing_attempts.peer_address`)은 "그 칸에만" 으로 따로 본다. `events.log`·브리지 로그·접근성·메모리 덤프는 앱 하네스
//!   (`tests/r5/t8_app.py`) 몫.
//!
//! 루프백만(T5 하네스 주소), 시험 홈만(`%TEMP%\pcdeck-core-tests\` — 노드 가드가 성공·실패와 관계없이 정리). 모든 소켓 시험 끝에
//! [`assert_loopback_only`].

#[path = "peers_proto_support.rs"]
mod support;

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pcdeck_core::db::Database;
use pcdeck_core::error::ErrorCode;
use pcdeck_core::home::DataHome;
use pcdeck_core::json::{self, Value};
use pcdeck_core::peers::crypto::cng::X25519KeyPair;
use pcdeck_core::peers::handler;
use pcdeck_core::peers::net::frame;
use pcdeck_core::peers::store::{self, DeviceRow, PairedPeer};
use pcdeck_core::peers::text::normalize_str;
use pcdeck_core::peers::types::{PairingRole, Transport};
use pcdeck_core::peers::wire;
use pcdeck_core::peers::{CategorySum, LocalInfo, LocalSnapshot, Permission, Powered, local, poll};
use support::*;

const T: Duration = Duration::from_secs(15);

// ---------------------------------------------------------------- 도우미

/// 키를 만든 인스턴스(첫 [새 기기 추가] → 취소).
fn ready(n: &Node) {
    start_host(n, false);
    n.ok("pairing.cancel", r#"{"role":"host"}"#);
}

/// `hay` 에 `needle` 이 숫자 경계로(앞뒤가 숫자가 아닌 곳에) 있는가 — 6자리 코드가 더 긴 숫자의 일부로 우연히 맞는 것을 빼려고.
fn has_digits(hay: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || hay.len() < needle.len() {
        return false;
    }
    (0..=hay.len() - needle.len()).any(|i| {
        hay[i..i + needle.len()] == *needle
            && (i == 0 || !hay[i - 1].is_ascii_digit())
            && (i + needle.len() == hay.len() || !hay[i + needle.len()].is_ascii_digit())
    })
}

fn has(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// 이 홈의 DB 파일들(본체·`-wal`·`-shm`) 바이트.
fn db_files(n: &Node) -> Vec<(String, Vec<u8>)> {
    let main = n.home.db_path();
    let mut out = Vec::new();
    for suffix in ["", "-wal", "-shm"] {
        let p = std::path::PathBuf::from(format!("{}{suffix}", main.display()));
        if let Ok(b) = std::fs::read(&p) {
            out.push((format!("db{suffix}"), b));
        }
    }
    out
}

/// 모든 표·모든 글자 칸 → (표, 열, 값). BLOB 은 16진 소문자로.
fn all_cells(n: &Node) -> Vec<(String, String, String)> {
    let db = n.db();
    let c = db.conn();
    let tables: Vec<String> = c
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut out = Vec::new();
    for t in tables {
        let mut st = c.prepare(&format!("SELECT * FROM \"{t}\"")).unwrap();
        let cols: Vec<String> = st.column_names().into_iter().map(str::to_owned).collect();
        let mut rows = st.query([]).unwrap();
        while let Some(r) = rows.next().unwrap() {
            for (i, col) in cols.iter().enumerate() {
                let v = match r.get_ref(i).unwrap() {
                    rusqlite::types::ValueRef::Text(b) => String::from_utf8_lossy(b).into_owned(),
                    rusqlite::types::ValueRef::Blob(b) => hex(b),
                    rusqlite::types::ValueRef::Integer(x) => x.to_string(),
                    _ => continue,
                };
                out.push((t.clone(), col.clone(), v));
            }
        }
    }
    out
}

/// 받는 쪽 로컬 상태 공급원 — 요약은 앱과 같은 함수(`local::last_rules_summary`)로 그 홈 DB 에서.
struct DbInfo(DataHome);

impl LocalInfo for DbInfo {
    fn snapshot(&self) -> LocalSnapshot {
        TestInfo.snapshot()
    }

    fn cleanup_summary(&self) -> Result<Vec<CategorySum>, ErrorCode> {
        let db = Database::open(&self.0, "0.1.0-r5t8", 1_000).map_err(|_| ErrorCode::Internal)?;
        local::last_rules_summary(&db)
    }
}

// ---------------------------------------------------------------- AC-37

/// AC-37 둘째 절: 다시 설치(데이터 폴더를 지운 상태 = 빈 새 홈) → 새 `device_id`·새 공개 키. 같은 설치를 다시 시작하면 같은 id(대조군).
#[test]
fn ac37_reinstall_gives_new_device_id_same_install_keeps_it() {
    let a = node("ac37-a");
    ready(&a);
    let id1 = a.self_id();
    let pk1 = *a.key().public_key();
    let a = restart(a);
    assert_eq!(a.self_id(), id1, "같은 설치(같은 홈) 재시작 = 같은 id — 대조군");
    // 같은 PC·같은 사용자, 데이터 폴더만 새로(지우고 다시 설치한 것과 같은 상태).
    let b = node("ac37-a");
    assert!(store::load_all(b.db().conn()).unwrap().is_empty(), "새 홈 = 행 0");
    ready(&b);
    let id2 = b.self_id();
    assert_ne!(id2, id1, "재설치 → 새 device_id(하드웨어 기반 아님)");
    assert_ne!(*b.key().public_key(), pk1, "새 키");
    // id = 공개 키 SHA-256 앞 16바이트(하드웨어 값이 섞이지 않음 — 키만으로 다시 계산된다).
    let want = hex(&pcdeck_core::peers::crypto::cng::sha256(&[b.key().public_key()]).unwrap()[..16]);
    assert_eq!(id2, want);
    assert_loopback_only();
}

// ---------------------------------------------------------------- AC-39 ①

/// AC-39 ①: 실제 IK 연결로 `cleanup_summary_request` → 응답 복호 평문에 카나리 경로 0, 분류 합계 있음.
#[test]
fn ac39_summary_over_the_wire_has_totals_only() {
    let home = support::common::test_home("r5t8-ac39-h");
    let dir = support::common::TestDir::adopt(home.root().to_path_buf());
    let info: Arc<dyn LocalInfo> = Arc::new(DbInfo(home.clone()));
    let h = node_with("ac39-h", NodeOpts { home: Some(home), dir: Some(dir), info: Some(info), ..NodeOpts::default() });
    let j = node("ac39-j");
    // 카나리: 실행마다 다른 조각을 이어 붙인다(소스에 완성형 없음).
    let mut r = [0u8; 8];
    pcdeck_core::peers::crypto::cng::random(&mut r).unwrap();
    let canary_dir = format!("Cnry{}Dir", hex(&r[..4]));
    let canary_file = format!("cnry{}file", hex(&r[4..]));
    {
        let db = h.db();
        let c = db.conn();
        c.execute("INSERT INTO cleanup_scans (started_at_ms, scope, status) VALUES (?1, 'rules', 'done')", [WALL0]).unwrap();
        let scan = c.last_insert_rowid();
        for (cat, size) in [("regenerable", 700_i64), ("regenerable", 300), ("large_file", 5_000)] {
            c.execute(
                "INSERT INTO cleanup_items (scan_id, path, category, size_bytes, proposed_action) VALUES (?1, ?2, ?3, ?4, 'delete_regenerable')",
                rusqlite::params![scan, format!("C:\\Users\\x\\{canary_dir}\\{canary_file}.tmp"), cat, size],
            )
            .unwrap();
        }
    }
    let (jid, hid) = pair(&h, &j, "control", "view");
    wait_trusted(&j, &hid);
    let key = j.key();
    let hpk = *h.key().public_key();
    let (mut st, mut tr, _) = raw_ik(h.addr(), j.ip(), key.pair(), hpk).expect("IK");
    let req = envelope(&jid, &hid, 50, WALL0, "cleanup_summary_request", r#"{"scope":"rules"}"#);
    let d = Instant::now() + Duration::from_secs(5);
    frame::write_message(&mut st, &tr.encrypt(&wire::encode_request(&req)).unwrap(), d).unwrap();
    let plain = tr.decrypt(&frame::read_message(&mut st, d).unwrap()).unwrap();
    let text = String::from_utf8_lossy(&plain).into_owned();
    for needle in [canary_dir.as_str(), canary_file.as_str(), "C:\\\\", "\\\\Users", ".tmp"] {
        assert!(!text.contains(needle), "응답에 경로 조각 {needle:?}");
        assert!(!has(&plain, &utf16(needle)), "응답에 경로 조각(UTF-16) {needle:?}");
    }
    let resp = wire::decode_response(&plain).expect("응답 해석");
    let ok = resp.result.expect("성공 응답");
    let body = json::to_string(&Value::Object(ok));
    assert!(body.contains("regenerable") && body.contains("1000") && body.contains("large_file") && body.contains("5000"), "합계(양성 대조): {body}");
    assert_loopback_only();
}

// ---------------------------------------------------------------- AC-34

/// AC-34 뒷절: 모르는 키의 IK → 응답 바이트 0(기존 시험) **그리고** 받는 쪽 `event_log` 에 `peer_rejected{reason:'unknown_device'}`
/// 집계 1행·`devices` 행 0 증가. 1분 집계(단조)라 1분 전에는 0행.
#[test]
fn ac34_unknown_key_is_counted_and_adds_no_row() {
    let h = node("ac34-h");
    let j = node("ac34-j");
    let (_jid, hid) = pair(&h, &j, "view", "view");
    wait_trusted(&j, &hid);
    let rows_before = store::load_all(h.db().conn()).unwrap().len();
    let hpk = *h.key().public_key();
    for _ in 0..3 {
        let stranger = X25519KeyPair::generate().unwrap();
        let got = raw_ik(h.addr(), j.ip(), &stranger, hpk);
        assert!(got.is_none(), "모르는 키 → IK 2 없음(응답 바이트 0)");
    }
    std::thread::sleep(Duration::from_millis(200));
    let count = |reason: &str| -> i64 {
        h.db()
            .conn()
            .query_row(
                "SELECT COALESCE(SUM(json_extract(detail_json, '$.count')), 0) FROM event_log WHERE kind = 'peer_rejected' AND json_extract(detail_json, '$.reason') = ?1",
                [reason],
                |r| r.get(0),
            )
            .unwrap()
    };
    h.svc.tick();
    assert_eq!(count("unknown_device"), 0, "1분 전에는 쓰지 않는다");
    h.clock.advance(60_000);
    h.svc.tick();
    assert_eq!(count("unknown_device"), 3, "거부 횟수 3");
    assert_eq!(store::load_all(h.db().conn()).unwrap().len(), rows_before, "devices 행 증가 0");
    assert_loopback_only();
}

// ---------------------------------------------------------------- R-10 셋째 · R-11

/// R-10 셋째(세션 안 메시지 순서 바꿈)·R-11(전송 메시지 본문·태그 1비트, 길이 머리 1비트): 모두 응답 0바이트로 닫히고 카운터·행 불변.
/// 본문·태그·순서 = 복호 실패 → `peer_rejected{reason:'frame'}` 집계. 길이 머리 최상위 비트 = 더 긴 길이를 기다리다 시한(5초)으로 닫힘 —
/// 시간 초과는 집계하지 않는다(T5 부록 "시간 초과는 기록 안 함").
#[test]
fn r10_r11_reorder_and_bitflips_close_silently() {
    let h = node("r11-h");
    let j = node("r11-j");
    let (jid, hid) = pair(&h, &j, "view", "view");
    wait_trusted(&j, &hid);
    let key = j.key();
    let hpk = *h.key().public_key();
    let before = h.row(&jid);
    let frame_count = |h: &Node| -> i64 {
        h.db()
            .conn()
            .query_row(
                "SELECT COALESCE(SUM(json_extract(detail_json, '$.count')), 0) FROM event_log WHERE kind = 'peer_rejected' AND json_extract(detail_json, '$.reason') = 'frame'",
                [],
                |r| r.get(0),
            )
            .unwrap()
    };
    let d = || Instant::now() + Duration::from_secs(8);
    // ① 순서 바꿈: 같은 세션에서 요청 A(논스 0)·B(논스 1)를 만들고 B 를 먼저 보낸다.
    let (mut st, mut tr, _) = raw_ik(h.addr(), j.ip(), key.pair(), hpk).expect("IK");
    let a = tr.encrypt(&wire::encode_request(&envelope(&jid, &hid, 10, WALL0, "ping", "{}"))).unwrap();
    let b = tr.encrypt(&wire::encode_request(&envelope(&jid, &hid, 11, WALL0, "ping", "{}"))).unwrap();
    frame::write_message(&mut st, &b, d()).unwrap();
    assert!(closed_silently(&mut st, Duration::from_secs(3)), "순서 바꿈 = 무응답");
    drop(a);
    // ② 본문 1비트 · ③ 태그(끝 16바이트) 1비트.
    for (label, pos) in [("본문", 0usize), ("태그", usize::MAX)] {
        let (mut st, mut tr, _) = raw_ik(h.addr(), j.ip(), key.pair(), hpk).expect("IK");
        let mut ct = tr.encrypt(&wire::encode_request(&envelope(&jid, &hid, 20, WALL0, "ping", "{}"))).unwrap();
        let i = if pos == usize::MAX { ct.len() - 1 } else { pos };
        ct[i] ^= 0x01;
        frame::write_message(&mut st, &ct, d()).unwrap();
        assert!(closed_silently(&mut st, Duration::from_secs(3)), "{label} 1비트 = 무응답");
    }
    // ④ 길이 머리 최상위 비트: 손수 프레임(2바이트 빅 엔디언 길이 ‖ 메시지)을 쓴다.
    {
        use std::io::Write;
        let (mut st, mut tr, _) = raw_ik(h.addr(), j.ip(), key.pair(), hpk).expect("IK");
        let ct = tr.encrypt(&wire::encode_request(&envelope(&jid, &hid, 30, WALL0, "ping", "{}"))).unwrap();
        let len = u16::try_from(ct.len()).unwrap() ^ 0x8000;
        let mut raw = len.to_be_bytes().to_vec();
        raw.extend_from_slice(&ct);
        st.write_all(&raw).unwrap();
        assert!(closed_silently(&mut st, Duration::from_secs(10)), "길이 머리 1비트 = 시한 뒤 무응답");
    }
    std::thread::sleep(Duration::from_millis(200));
    let after = h.row(&jid);
    assert_eq!(after.last_msg_counter_in, before.last_msg_counter_in, "카운터 불변");
    assert_eq!(after, before, "행 불변");
    h.clock.advance(60_000);
    h.svc.tick();
    assert_eq!(frame_count(&h), 3, "순서 바꿈·본문·태그 = frame 3건(길이 머리 시간 초과는 집계 안 함)");
    assert_loopback_only();
}

// ---------------------------------------------------------------- R-5 둘째(반사)

/// R-5 둘째: 조이너가 보낸 커밋을 그대로 "호스트 커밋" 으로 되돌려 보내고, 조이너의 공개도 그대로 "호스트 공개" 로 되돌려 보내면
/// 커밋의 역할 바이트('J' ≠ 'H') 때문에 조이너가 중단한다(사양 §6.3 `commit(n, role, i, bit)`). 기존 시험은 `h` 바꿈·커밋 재사용만 본다.
#[test]
fn r5_reflected_commit_and_open_are_rejected_by_role_byte() {
    use pcdeck_core::peers::pairing::passkey::{FailedCodes, JoinerRun, RunStatus};
    let now = Instant::now();
    let h = [0x5Au8; 32];
    let mut failed = FailedCodes::new().unwrap();
    let (mut j, first) = JoinerRun::start(424_242, &h, &mut failed, now).unwrap();
    let out = j.on_message(&first, &mut failed, now);
    let status = match out.send {
        // 조이너가 자기 커밋을 호스트 커밋으로 받고 공개를 냈다 → 그 공개를 되돌려 보낸다.
        Some(open) if !matches!(out.status, RunStatus::Failed(_)) => j.on_message(&open, &mut failed, now).status,
        _ => out.status,
    };
    assert!(matches!(status, RunStatus::Failed(_)), "반사 = 중단: {status:?}");
}

// ---------------------------------------------------------------- AC-68

/// AC-68: 틀린 코드로 끝까지 → `pairing_attempts.wrong_code_count=1`·`peer_event{pair_wrong_code}` 1행·알림 1·새 코드. 음성 대조군:
/// 올바른 코드로 끝까지 → 0행·알림 0.
#[test]
fn ac68_wrong_code_rows_and_negative_control() {
    let h = node("ac68-h");
    let j = node("ac68-j");
    let original = start_host(&h, false);
    let wrong = format!("{:06}", (original.parse::<u32>().unwrap() + 1) % 1_000_000);
    join_until_code(&j, h.addr());
    j.ok("pairing.enter_code", &format!(r#"{{"code":"{wrong}"}}"#));
    wait_for("조이너 실패", T, || joiner_phase(&j) == "failed");
    let attempts = |n: &Node| -> Vec<(String, i64)> {
        let db = n.db();
        let mut st = db.conn().prepare("SELECT role, wrong_code_count FROM pairing_attempts ORDER BY id").unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
    };
    let wrong_rows = |n: &Node| -> i64 {
        n.db()
            .conn()
            .query_row("SELECT COUNT(*) FROM event_log WHERE kind = 'peer_event' AND detail_json LIKE '%pair_wrong_code%'", [], |r| r.get(0))
            .unwrap()
    };
    wait_for("호스트 계수", T, || attempts(&h).iter().any(|(role, c)| role == "host" && *c == 1));
    assert_eq!(wrong_rows(&h), 1, "peer_event pair_wrong_code 1행");
    let w = h.wait_event("pair_wrong_code");
    assert_eq!(s(&w, "source"), j.ip().to_string(), "N-06: 인증 전 = 출발 주소(이름 아님)");
    let fresh = s(&h.ok("pairing.current_code", "{}"), "code");
    assert_ne!(fresh, original, "새 코드");
    h.ok("pairing.cancel", "{}");
    // 음성 대조군: 새 두 인스턴스, 올바른 코드.
    let h2 = node("ac68-h2");
    let j2 = node("ac68-j2");
    pair(&h2, &j2, "view", "view");
    assert_eq!(wrong_rows(&h2), 0, "올바른 코드 = pair_wrong_code 0행");
    assert!(attempts(&h2).iter().all(|(_, c)| *c == 0));
    assert!(!h2.all_events().iter().any(|e| s(e, "kind") == "pair_wrong_code"), "올바른 코드 = 알림 0");
    assert_loopback_only();
}

// ---------------------------------------------------------------- R-4 · R-25

/// R-4 + R-25(코드 대기): 벽시계를 ±1시간 움직여도 코드는 단조 120초에 정확히 만료 → `expired` 행·소켓 닫힘·같은 코드로 연결 0.
#[test]
fn r4_r25_code_expires_on_monotonic_120s_regardless_of_wall_clock() {
    for (i, jump) in [3_600_000_i64, -3_600_000].into_iter().enumerate() {
        let h = node(&format!("r4-{i}"));
        let j = node(&format!("r4j-{i}"));
        let code = start_host(&h, false);
        let addr = h.addr();
        h.wall.add(jump);
        h.clock.advance(119_999);
        h.svc.tick();
        assert_eq!(host_phase(&h), "waiting", "119.999초 = 아직 대기(벽시계 {jump:+} ms 에도)");
        assert!(h.core().listen_info().open);
        h.clock.advance(1);
        h.svc.tick();
        assert_eq!(host_phase(&h), "idle", "120초 = 만료");
        assert!(!h.core().listen_info().open, "만료 → 수신 소켓 0");
        let res: String = h
            .db()
            .conn()
            .query_row("SELECT result FROM pairing_attempts WHERE role = 'host' ORDER BY id DESC LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(res, "expired");
        // 만료된 코드: 대기 중인 호스트가 없으니 걸기 자체가 실패한다(코드를 넣을 단계에 못 감).
        let r = j.ipc("pairing.join", &format!(r#"{{"address":"{addr}"}}"#));
        if r.is_ok() {
            wait_for("조이너 실패", T, || joiner_phase(&j) == "failed");
        }
        assert_ne!(joiner_phase(&j), "need_code", "{code}: 만료 코드는 입력 단계에 도달하지 못한다");
        assert!(store::load_all(h.db().conn()).unwrap().iter().all(|r| r.is_self), "저장 0");
    }
    assert_loopback_only();
}

/// R-25(잠금 — 벽시계 앞으로): 잠금 중 벽시계 +1시간 → 잠금 그대로, 단조 10분에 풀림.
#[test]
fn r25_lock_ignores_wall_clock_forward() {
    let h = node("r25l-h");
    let j = node("r25l-j");
    start_host(&h, false);
    for k in 1..=5u32 {
        // 호스트가 매번 새 코드를 낸다 — 그 값에서 비켜 간 틀린 코드(조이너 실패 표식과도 겹치지 않게 k 만큼).
        let c = s(&h.ok("pairing.current_code", "{}"), "code");
        let wrong = format!("{:06}", (c.parse::<u32>().unwrap() + k) % 1_000_000);
        join_until_code(&j, h.addr());
        j.ok("pairing.enter_code", &format!(r#"{{"code":"{wrong}"}}"#));
        wait_for("조이너 실패", T, || joiner_phase(&j) == "failed");
        wait_for("호스트 세션 끝", T, || matches!(host_phase(&h).as_str(), "waiting" | "locked"));
    }
    wait_for("잠금", T, || host_phase(&h) == "locked");
    h.wall.add(3_600_000);
    h.clock.advance(599_999);
    h.svc.tick();
    assert_eq!(host_phase(&h), "locked", "벽시계 +1시간이어도 단조 10분 전에는 잠금");
    h.clock.advance(1);
    h.svc.tick();
    assert_eq!(host_phase(&h), "idle", "단조 10분 = 해제(래치 아님)");
    start_host(&h, false);
    h.ok("pairing.cancel", "{}");
    assert_loopback_only();
}

/// 상대 기기 행을 만든다(이 PC 가 그 기기에 준 권한 = `perm`).
fn fabricate(n: &Node, name: &str, perm: Permission) -> DeviceRow {
    let kp = X25519KeyPair::generate().unwrap();
    let mut db = n.db();
    let t = normalize_str(name);
    let saved = store::record_pairing_success(
        db.conn_mut(),
        PairingRole::Host,
        None,
        &PairedPeer {
            public_key: *kp.public_key(),
            display_name: &t,
            app_version: None,
            transport: Transport::Lan,
            manual_address: None,
            last_address: None,
            perm_peer_to_me: perm,
            perm_me_to_peer: Permission::View,
        },
        WALL0,
    )
    .unwrap();
    n.row(&saved.device_id)
}

/// R-25(속도 제한): 기기당 초당 5건 제한 중 벽시계 ±1시간 → 제한 그대로, 단조 1초 뒤 풀림.
#[test]
fn r25_rate_limit_ignores_wall_clock() {
    let n = node("r25r");
    ready(&n);
    let p = fabricate(&n, "peer", Permission::View);
    let me = n.self_id();
    let peer_ip = IpAddr::V4(Ipv4Addr::new(127, 77, 200, 9));
    let mut k = 0_i64;
    let mut send = |n: &Node| {
        k += 1;
        let req = envelope(&p.device_id, &me, k, n.wall_now(), "ping", "{}");
        let row = n.row(&p.device_id);
        handler::process(n.core(), &row, &me, peer_ip, &wire::encode_request(&req), &|| {})
    };
    n.clock.advance(5_000);
    for i in 0..5 {
        assert!(send(&n).result.is_ok(), "{i}");
    }
    assert_eq!(send(&n).result.err(), Some(ErrorCode::RateLimited));
    n.wall.add(3_600_000);
    assert_eq!(send(&n).result.err(), Some(ErrorCode::RateLimited), "벽시계 +1시간 = 제한 그대로");
    n.wall.add(-7_200_000);
    assert_eq!(send(&n).result.err(), Some(ErrorCode::RateLimited), "벽시계 −1시간 = 제한 그대로");
    n.clock.advance(1_000);
    assert!(send(&n).result.is_ok(), "단조 1초 = 풀림(래치 아님)");
}

trait WallNow {
    fn wall_now(&self) -> i64;
}

impl WallNow for Node {
    fn wall_now(&self) -> i64 {
        use pcdeck_core::peers::WallMs;
        self.wall.unix_ms()
    }
}

// ---------------------------------------------------------------- 카나리 (§16 · I-P1)

/// 정상 흐름 하나 뒤 코드·개인 키·MAC·주소를 §16 표대로 찾는다. 허용 칸은 "그 칸에만", 없음 칸은 0.
#[test]
fn canary_sweep_code_key_mac_address() {
    let h = node("cn-h");
    let j = node("cn-j");
    // IF-09 응답 기록 — 코드가 실려도 되는 3개를 뺀 전부.
    let mut if09: Vec<(String, String)> = Vec::new();
    let mut call = |n: &Node, cmd: &str, args: &str| -> Value {
        let v = n.ok(cmd, args);
        if !matches!(cmd, "pairing.start_host" | "pairing.new_code" | "pairing.current_code") {
            if09.push((cmd.to_owned(), json::to_string(&v)));
        }
        v
    };
    let code1 = s(&call(&h, "pairing.start_host", r#"{"tailscale":false}"#), "code");
    call(&h, "pairing.status", "{}");
    call(&h, "peers.list", "{}");
    j.env.broadcast_to.lock().unwrap().push(h.ip());
    call(&j, "pairing.discover", "{}");
    // 틀린 코드 한 번(실패 경로의 응답·기록도 본다).
    let wrong = format!("{:06}", (code1.parse::<u32>().unwrap() + 7) % 1_000_000);
    call(&j, "pairing.join", &format!(r#"{{"address":"{}"}}"#, h.addr()));
    wait_for("need_code", T, || joiner_phase(&j) == "need_code");
    call(&j, "pairing.enter_code", &format!(r#"{{"code":"{wrong}"}}"#));
    wait_for("실패", T, || joiner_phase(&j) == "failed");
    call(&j, "pairing.status", "{}");
    wait_for("호스트 대기로", T, || host_phase(&h) == "waiting");
    let code2 = s(&call(&h, "pairing.current_code", "{}"), "code");
    call(&j, "pairing.join", &format!(r#"{{"address":"{}"}}"#, h.addr()));
    wait_for("need_code", T, || joiner_phase(&j) == "need_code");
    wait_for("호스트 connected", T, || host_phase(&h) == "connected");
    call(&j, "pairing.enter_code", &format!(r#"{{"code":"{code2}"}}"#));
    wait_for("양쪽 승인 창", T, || host_phase(&h) == "approval" && joiner_phase(&j) == "approval");
    call(&h, "pairing.status", "{}");
    call(&j, "pairing.status", "{}");
    call(&j, "pairing.approve", r#"{"perm":"relay"}"#);
    call(&h, "pairing.approve", r#"{"perm":"relay"}"#);
    wait_for("조이너 done", T, || joiner_phase(&j) == "done");
    wait_for("호스트 idle", T, || host_phase(&h) == "idle");
    let (jid, hid) = (j.self_id(), h.self_id());
    wait_trusted(&j, &hid);
    // 상태 교환(MAC 이 오간다) · 메인 PC 지정 · 켜짐 확인 · 깨우기 · 알림.
    poll::poll_now(h.core(), &jid).unwrap();
    poll::poll_now(j.core(), &hid).unwrap();
    call(&h, "peers.refresh", &format!(r#"{{"device_id":"{jid}"}}"#));
    call(&h, "peers.set_hq", &format!(r#"{{"device_id":"{jid}"}}"#));
    *h.env.powered.lock().unwrap() = Powered::Yes;
    call(&h, "peers.probe_power", &format!(r#"{{"device_id":"{jid}"}}"#));
    call(&h, "peers.wake", &format!(r#"{{"device_id":"{jid}"}}"#));
    h.clock.advance(90_000);
    h.wait_event("wake_result");
    call(&h, "peers.list", "{}");
    call(&j, "peers.list", "{}");
    call(&h, "peers.events", "{}");
    call(&j, "peers.events", "{}");
    // 해제(§16: MAC 칸은 해제 때 NULL).
    call(&j, "peers.revoke", &format!(r#"{{"device_id":"{hid}"}}"#));
    wait_for("호스트가 해제당함", T, || h.row(&jid).trust_state == pcdeck_core::peers::types::TrustState::Revoked);
    call(&h, "peers.list", "{}");
    call(&j, "peers.list", "{}");
    h.svc.tick();
    j.svc.tick();

    let codes = [code1.clone(), code2.clone(), wrong.clone()];
    let mac_j = j.env.macs[0];
    let mac_h = h.env.macs[0];
    let mac_text = |m: [u8; 6]| -> Vec<String> {
        let up: Vec<String> = m.iter().map(|b| format!("{b:02X}")).collect();
        let lo: Vec<String> = m.iter().map(|b| format!("{b:02x}")).collect();
        vec![up.join(":"), up.join("-"), lo.join(":"), lo.join("-"), lo.concat()]
    };
    let addrs = [h.ip().to_string(), j.ip().to_string()];
    let mut report = Vec::new();
    for n in [&h, &j] {
        let blob = n.key().pair().export_private_blob().unwrap();
        let d = blob.expose()[blob.expose().len() - 32..].to_vec();
        // ① DB 파일 바이트(본체·WAL·SHM): 코드·개인 키는 어디에도 0.
        for (name, bytes) in db_files(n) {
            for c in &codes {
                assert!(!has_digits(&bytes, c.as_bytes()), "{} {name}: 코드(UTF-8)", n.name);
                assert!(!has(&bytes, &utf16(c)), "{} {name}: 코드(UTF-16)", n.name);
            }
            assert!(!has(&bytes, &d), "{} {name}: 개인 키 원시 바이트", n.name);
            assert!(!has(&bytes, hex(&d).as_bytes()), "{} {name}: 개인 키 16진", n.name);
            // MAC 원시 6바이트·글자 — 정보용(해제 뒤 칸은 NULL 이어도 해제 전 페이지가 WAL·빈 페이지에 남을 수 있다).
            let mac_hits: usize = [mac_h, mac_j]
                .iter()
                .map(|m| usize::from(has(&bytes, m)) + mac_text(*m).iter().filter(|t| has(&bytes, t.as_bytes())).count())
                .sum();
            report.push(format!("{} {name}: MAC 바이트 흔적 {mac_hits}", n.name));
        }
        // ② 표 칸: 코드·키 0. MAC·주소는 §16 허용 칸에만.
        for (t, col, v) in all_cells(n) {
            for c in &codes {
                assert!(!has_digits(v.as_bytes(), c.as_bytes()) || (t == "devices" && col == "public_key"), "{} {t}.{col}: 코드", n.name);
            }
            assert!(!v.contains(&hex(&d)), "{} {t}.{col}: 개인 키", n.name);
            let mac_here = [mac_h, mac_j].iter().any(|m| mac_text(*m).iter().any(|x| v.contains(x.as_str())));
            let mac_ok = t == "devices" && col == "mac_addresses_json";
            assert!(!mac_here || mac_ok, "{} {t}.{col}: MAC 은 devices.mac_addresses_json 에만", n.name);
            let addr_here = addrs.iter().any(|a| v.contains(a.as_str()));
            let addr_ok = (t == "devices" && matches!(col.as_str(), "last_address" | "manual_address"))
                || (t == "pairing_attempts" && col == "peer_address");
            assert!(!addr_here || addr_ok, "{} {t}.{col}: 주소는 §16 허용 칸에만", n.name);
        }
        // ③ 해제 뒤 MAC 칸 NULL(§16).
        let macs_after: Vec<Option<String>> = {
            let db = n.db();
            let mut st = db.conn().prepare("SELECT mac_addresses_json FROM devices WHERE is_self = 0").unwrap();
            st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
        };
        assert!(macs_after.iter().all(Option::is_none), "{}: 해제 뒤 mac_addresses_json = NULL ({macs_after:?})", n.name);
    }
    // ④ IF-09 응답(코드 3개 명령 제외): 코드·개인 키·MAC 0. 주소는 peers.list(기기 칸)·discover 후보·pairing.status(인증 전 출발
    //    주소 — N-06)에만.
    let keys_hex: Vec<String> = [&h, &j]
        .iter()
        .map(|n| {
            let b = n.key().pair().export_private_blob().unwrap();
            hex(&b.expose()[b.expose().len() - 32..])
        })
        .collect();
    assert!(if09.len() >= 20, "IF-09 응답 {}개", if09.len());
    for (cmd, text) in &if09 {
        for c in &codes {
            assert!(!has_digits(text.as_bytes(), c.as_bytes()), "IF-09 {cmd} 응답에 코드");
        }
        for k in &keys_hex {
            assert!(!text.contains(k.as_str()), "IF-09 {cmd} 응답에 개인 키");
        }
        assert!(![mac_h, mac_j].iter().any(|m| mac_text(*m).iter().any(|x| text.contains(x.as_str()))), "IF-09 {cmd} 응답에 MAC");
        if addrs.iter().any(|a| text.contains(a.as_str())) {
            assert!(matches!(cmd.as_str(), "peers.list" | "pairing.discover" | "pairing.status" | "peers.events" | "pairing.join"), "IF-09 {cmd} 응답에 주소");
        }
    }
    // ⑤ event_log: 위 ② 에 포함(표 칸 전부) — 여기서는 행이 실제로 찍혔는지(RG2) 확인.
    let kinds: Vec<String> = {
        let db = h.db();
        let mut st = db.conn().prepare("SELECT DISTINCT kind FROM event_log").unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    for k in ["peer_event", "wake_result"] {
        assert!(kinds.iter().any(|x| x == k), "RG2: event_log 에 {k} 가 찍혀야 함 {kinds:?}");
    }
    eprintln!("[T8 canary] IF-09 응답 {}개 검사 · {}", if09.len(), report.join(" · "));
    assert_loopback_only();
}
