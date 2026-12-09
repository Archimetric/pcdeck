//! R3-D10 유형 재발 방지(개발 규칙 §21 유형 스윕) — 화면 자기 시험의 가짜 브리지 응답이 본체 응답과 키 이름이 어긋나면(`id` vs
//! `ledger_id`) 화면 결함을 놓친다. 그래서 **본체 응답의 모양(키·값 종류)을 고정 JSON 으로 남기고**, 화면 자기 시험
//! (`tests/r3/dash_storage_unit.js`·`tests/r4/dash_claude_unit.js`·`tests/r5/dash_peers_unit.js`)의 가짜 응답이 그 모양을 따르는지 매 호출 확인한다.
//!
//! 이 시험은 실제 처리기(`ipc::storage::handler`·`ipc::claude::handle`)와 응답 함수(`ipc::storage::payload`)로 응답을 만들어
//! 모양을 뽑고 `tests/r3/payload_shapes.json` 과 같은지 본다. 본체 응답을 바꿨으면 `PCDECK_UPDATE_SHAPES=1` 로 이 시험을 돌려
//! 파일을 다시 쓰고(사람이 차이를 확인), 화면 자기 시험이 가짜 응답의 어긋남을 알려 준다.
//!
//! 모양 = 객체 → 키별 모양, 배열 → 첫 원소의 모양(빈 배열은 `[]` = 원소 모양 모름), 수 → "number", 글자 → "string",
//! 참거짓 → "bool", null → null(= 이 칸은 값이 없을 수 있어 종류를 따지지 않음). 응답 종류가 여러 가지인 명령(`storage.items`
//! 의 7일 변화만 · `cloud.verify` 의 아직/미룸/끝)은 모양 목록으로 둔다.
//!
//! 파일 작업은 시험 트리(`%TEMP%\pcdeck-r3\<실행ID>\` · `%TEMP%\pcdeck-r4-t3\…\claude-home`) 안에서만 — 가드가 끝에 정리한다.
//! 사용자의 실제 경로·보관함·`~/.claude` 무접촉.

#[path = "storage_scan_support.rs"]
mod support;

#[path = "claude_hookcfg_support.rs"]
mod hook;

// R5-T7a: 내 기기 응답 모양 — T6 시험 도우미(시험 홈 + `test-loopback` 두세 인스턴스)를 읽기만 해서 쓴다
#[path = "peers_proto_support.rs"]
mod peers;

use pcdeck_core::claude::hookcfg::service::HookAction;
use pcdeck_core::claude::signals::{SignalReport, SignalVerdict};
use pcdeck_core::cloud::online_only::{ApplyOutcome, Preview as CloudPreview, VerifyOutcome};
use pcdeck_core::cloud::registry::{EnumError, SyncRootRead, SyncRootSource};
use pcdeck_core::cloud::roots::RootRow;
use pcdeck_core::ipc::claude::{self as ipc_claude, ClaudeCommand};
use pcdeck_core::ipc::storage::payload::{self, DiskTrend};
use pcdeck_core::ipc::storage::{StorageRequest, handler};
use pcdeck_core::json::{self, Object, Value};
use pcdeck_core::storage::job::{StorageConfig, StorageService};
use pcdeck_core::storage::types::{CloudActionResult, CloudTrust};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use support::*;

struct NoRoots;

impl SyncRootSource for NoRoots {
    fn read(&self) -> Result<SyncRootRead, EnumError> {
        Ok(SyncRootRead::default())
    }
}

fn fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tests").join("r3").join("payload_shapes.json")
}

/// 값 → 모양.
fn shape(v: &Value) -> Value {
    match v {
        Value::Null => Value::Null,
        Value::Bool(_) => Value::from("bool"),
        Value::Number(_) => Value::from("number"),
        Value::String(_) => Value::from("string"),
        Value::Array(a) => Value::Array(a.first().map(shape).into_iter().collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), shape(x))).collect()),
    }
}

/// 같은 응답 종류의 두 모양을 합친다: null 칸·빈 배열은 다른 쪽의 값으로 채운다. 객체 키 집합이 다르면 실패(응답 종류가 다르다
/// 는 뜻 — 모양 목록으로 따로 둬야 한다).
fn merge(a: Value, b: Value, at: &str) -> Value {
    match (a, b) {
        (Value::Null, x) | (x, Value::Null) => x,
        (Value::Array(x), Value::Array(y)) => match (x.into_iter().next(), y.into_iter().next()) {
            (Some(p), Some(q)) => Value::Array(vec![merge(p, q, at)]),
            (Some(p), None) | (None, Some(p)) => Value::Array(vec![p]),
            (None, None) => Value::Array(Vec::new()),
        },
        (Value::Object(x), Value::Object(y)) => {
            let kx: Vec<&String> = x.keys().collect();
            let ky: Vec<&String> = y.keys().collect();
            assert_eq!(kx, ky, "{at}: 같은 응답 종류인데 키가 다르다");
            let mut y = y;
            Value::Object(x.into_iter().map(|(k, v)| {
                let w = y.remove(&k).unwrap();
                let sub = format!("{at}.{k}");
                (k, merge(v, w, &sub))
            }).collect())
        }
        (x, y) => {
            assert_eq!(x, y, "{at}: 값 종류가 다르다");
            x
        }
    }
}

/// 명령 이름 → 응답 종류별 모양.
#[derive(Default)]
struct Shapes(BTreeMap<String, Vec<Value>>);

impl Shapes {
    /// 응답 종류 `variant`(0 부터)에 한 응답을 더한다.
    fn add(&mut self, cmd: &str, variant: usize, v: &Value) {
        let list = self.0.entry(cmd.to_owned()).or_default();
        let s = shape(v);
        if list.len() <= variant {
            assert_eq!(list.len(), variant, "{cmd}: 응답 종류는 차례로");
            list.push(s);
        } else {
            let old = std::mem::replace(&mut list[variant], Value::Null);
            list[variant] = merge(old, s, cmd);
        }
    }

    fn to_value(&self) -> Value {
        let mut o = Object::new();
        o.insert(
            "_about".into(),
            Value::from(
                "본체 응답 모양(R3-D10 유형 스윕) — crates/pcdeck-core/tests/storage_payload_shapes.rs 가 실제 처리기·응답 함수로 \
                 만든다. 손으로 고치지 말고 PCDECK_UPDATE_SHAPES=1 로 그 시험을 돌린다. 화면 자기 시험의 가짜 응답은 이 모양을 따라야 한다.",
            ),
        );
        for (k, v) in &self.0 {
            o.insert(k.clone(), Value::Array(v.clone()));
        }
        Value::Object(o)
    }
}

fn call(svc: &StorageService, text: &str) -> Value {
    let req = StorageRequest::decode(text).unwrap().unwrap();
    handler::handle(svc, req.command, now()).unwrap_or_else(|e| panic!("{text} -> {e}"))
}

fn wait_idle(svc: &StorageService) {
    let t = Instant::now();
    while svc.running_job().is_some() {
        assert!(t.elapsed() < Duration::from_secs(60), "작업이 끝나지 않음");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn i(v: &Value, k: &str) -> i64 {
    v.get(k).and_then(Value::as_i64).unwrap_or_else(|| panic!("{k} 없음: {v:?}"))
}

fn find<'a>(list: &'a [Value], key: &str, p: &Path) -> &'a Value {
    let want = p.to_str().unwrap().to_lowercase();
    list.iter()
        .find(|x| x.get(key).and_then(Value::as_str).is_some_and(|s| s.to_lowercase() == want))
        .unwrap_or_else(|| panic!("없음 {want}: {list:#?}"))
}

/// 저장공간·격리 명령: 실제 처리기 한 바퀴(규칙 스캔 → 직접 삭제 → 큰 폴더 스캔 → 격리 → 목록 → 복원 → 비우기 → 점검).
fn storage_shapes(sh: &mut Shapes) {
    let env = Env::new("payload-shapes");
    let t = env.temp().to_path_buf();
    write(&t.join("old.tmp"), &[1u8; 700]);
    let p = env.profile().to_path_buf();
    for name in ["proj", "proj2"] {
        write(&p.join(name).join("package.json"), b"{}");
        write(&p.join(name).join("node_modules").join("m.js"), &[3u8; 300]);
    }
    write(&p.join("rule-only").join("a.txt"), b"x");
    age_tree(&p, days_ago(40));
    let svc = StorageService::new(StorageConfig::new(env.home.clone(), env.roots(), Arc::new(NoRoots)));
    let q = |cmd: &str, args: &str| format!(r#"{{"v":1,"id":1,"cmd":"{cmd}","args":{args}}}"#);

    sh.add("storage.status", 0, &call(&svc, &q("storage.status", "{}")));
    let rules = call(&svc, &q("storage.scan", r#"{"scope":"rules"}"#));
    sh.add("storage.scan", 0, &rules);
    let rid = i(&rules, "scan_id");
    wait_idle(&svc);
    sh.add("storage.status", 0, &call(&svc, &q("storage.status", "{}")));
    let items = call(&svc, &q("storage.items", &format!(r#"{{"scan_id":{rid},"limit":500}}"#)));
    let list = items.get("items").and_then(Value::as_array).cloned().unwrap();
    let tmp_id = i(find(&list, "display_path", &t.join("old.tmp")), "id");
    let pv = call(&svc, &q("storage.preview", &format!(r#"{{"scan_id":{rid},"item_ids":[{tmp_id}]}}"#)));
    sh.add("storage.preview", 0, &pv);
    let tok = pv.get("token").and_then(Value::as_str).unwrap().to_owned();
    sh.add("storage.execute", 0, &call(&svc, &q("storage.execute", &format!(r#"{{"token":"{tok}"}}"#))));
    wait_idle(&svc);
    let st = call(&svc, &q("storage.status", "{}"));
    assert!(st.get("last").and_then(|l| l.get("exec")).is_some_and(|e| !e.is_null()), "실행 뒤 last.exec 가 채워짐: {st:?}");
    sh.add("storage.status", 0, &st);
    sh.add("storage.cancel", 0, &call(&svc, &q("storage.cancel", "{}")));
    let rule_path = json::to_string(&Value::from(p.join("rule-only").to_str().unwrap()));
    sh.add("storage.rule_add", 0, &call(&svc, &q("storage.rule_add", &format!(r#"{{"path":{rule_path},"category":"work_folder"}}"#))));

    let large = call(&svc, &q("storage.scan", r#"{"scope":"profile_large"}"#));
    let lid = i(&large, "scan_id");
    wait_idle(&svc);
    let litems = call(&svc, &q("storage.items", &format!(r#"{{"scan_id":{lid},"limit":500}}"#)));
    let llist = litems.get("items").and_then(Value::as_array).cloned().unwrap();
    let ids: Vec<i64> = ["proj", "proj2"].iter().map(|n| i(find(&llist, "display_path", &p.join(n).join("node_modules")), "id")).collect();
    // 7일 변화가 있는 모양(시험 DB 에는 표본이 없어 null) — 응답 함수로 채운다
    let trend = payload::trend_value(Some(DiskTrend { now_free_bytes: 10, now_ts_ms: 2, then_free_bytes: 20, then_ts_ms: 1 }));
    for v in [&items, &litems] {
        let mut o = v.as_object().cloned().unwrap();
        o.insert("disk_trend".into(), trend.clone());
        sh.add("storage.items", 0, &Value::Object(o));
    }
    let only = call(&svc, &q("storage.items", r#"{"scan_id":0}"#));
    let mut o = only.as_object().cloned().unwrap();
    o.insert("disk_trend".into(), trend.clone());
    sh.add("storage.items", 1, &Value::Object(o));

    let vault = env.tree.join("vault");
    svc.set_quarantine_root(vault.to_str().unwrap(), true, now()).unwrap();
    sh.add("quarantine.roots", 0, &call(&svc, &q("quarantine.roots", "{}")));
    let pv = call(&svc, &q("storage.preview", &format!(r#"{{"scan_id":{lid},"item_ids":[{},{}]}}"#, ids[0], ids[1])));
    sh.add("storage.preview", 0, &pv);
    let tok = pv.get("token").and_then(Value::as_str).unwrap().to_owned();
    call(&svc, &q("storage.execute", &format!(r#"{{"token":"{tok}"}}"#)));
    wait_idle(&svc);
    let ql = call(&svc, &q("quarantine.list", "{}"));
    sh.add("quarantine.list", 0, &ql);
    let rows = ql.get("rows").and_then(Value::as_array).cloned().unwrap();
    let restore_id = i(find(&rows, "original_path", &p.join("proj").join("node_modules")), "ledger_id");
    let purge_id = i(find(&rows, "original_path", &p.join("proj2").join("node_modules")), "ledger_id");
    sh.add("quarantine.restore", 0, &call(&svc, &q("quarantine.restore", &format!(r#"{{"ledger_id":{restore_id}}}"#))));
    sh.add("quarantine.list", 0, &call(&svc, &q("quarantine.list", "{}")));
    let pp = call(&svc, &q("quarantine.purge_preview", &format!(r#"{{"ledger_ids":[{purge_id}]}}"#)));
    sh.add("quarantine.purge_preview", 0, &pp);
    let ptok = pp.get("token").and_then(Value::as_str).unwrap().to_owned();
    let confirm = json::to_string(&Value::from(pp.get("confirm_text_ko").and_then(Value::as_str).unwrap()));
    sh.add("quarantine.purge", 0, &call(&svc, &q("quarantine.purge", &format!(r#"{{"token":"{ptok}","confirm_text":{confirm}}}"#))));
    sh.add("quarantine.check", 0, &call(&svc, &q("quarantine.check", "{}")));
    sh.add("cloud.roots", 0, &call(&svc, &q("cloud.roots", "{}")));
}

/// 클라우드 명령: 실제 OneDrive 없이 응답 함수에 값을 넣어 모양만(처리기가 부르는 함수와 같다).
fn cloud_shapes(sh: &mut Shapes) {
    let row = RootRow {
        id: 1,
        provider_key: "onedrive".into(),
        display_name: "OneDrive".into(),
        root_path: PathBuf::from(r"C:\fake\OneDrive"),
        sync_root_id: "x".into(),
        client_exe_name: Some("OneDrive.exe".into()),
        trust_level: CloudTrust::Verified,
        visible: true,
        detected_at_ms: 1,
        last_seen_at_ms: 1,
    };
    sh.add("cloud.roots", 0, &payload::cloud_roots(&[(row, Some(true))]));
    let pv = CloudPreview {
        root_id: 1,
        target_path: PathBuf::from(r"C:\fake\OneDrive"),
        files_matched: 1,
        bytes_local: 1,
        skipped_pinned: 0,
        already_unpinned: 0,
        not_local: 0,
        unreadable: 0,
        client_running: Some(false),
        trust: CloudTrust::Experimental,
        experimental: true,
    };
    sh.add("cloud.preview", 0, &payload::cloud_preview(&pv, "ct1"));
    let ap = ApplyOutcome {
        action_id: 7,
        files_matched: 1,
        files_requested: 1,
        files_failed: 0,
        skipped_pinned: 0,
        already_unpinned: 0,
        not_local: 0,
        unreadable: 0,
        bytes_before: 1,
        bytes_estimated_freed: 1,
        result: CloudActionResult::Requested,
        cancelled: false,
    };
    sh.add("cloud.apply", 0, &payload::cloud_applied(&ap, Some(9)));
    sh.add("cloud.verify", 0, &payload::cloud_verified(&VerifyOutcome::Pending { due_at_ms: 1 }));
    sh.add("cloud.verify", 1, &payload::cloud_verified(&VerifyOutcome::Postponed { due_at_ms: 1 }));
    sh.add("cloud.verify", 2, &payload::cloud_verified(&VerifyOutcome::Done { verified_freed_bytes: 1, result: CloudActionResult::NoEffect }));
    sh.add("cloud.verify", 2, &payload::cloud_verified(&VerifyOutcome::Done { verified_freed_bytes: 1, result: CloudActionResult::Verified }));
}

/// Claude 연결 명령: 가짜 Claude 홈(시험 트리)에서 실제 처리기로 상태 → 연결 미리보기 → 연결 → 해제 미리보기 → 해제.
fn claude_shapes(sh: &mut Shapes) {
    let env = hook::Env::with_settings("payload-shapes", &hook::fixture("v01_canonical_lf_2sp"));
    let svc = env.svc();
    let t0 = hook::T0;
    let h = |c: ClaudeCommand, now: i64| ipc_claude::handle(&svc, None, c, now).unwrap_or_else(|e| panic!("{e}"));
    let st = h(ClaudeCommand::HookStatus, t0);
    sh.add("claude.hook_status", 0, &st);
    // 앱은 신호 판정을 넣는다(dashboard::claude_job) — 같은 응답 함수로
    let report = SignalReport { verdict: SignalVerdict::Receiving, last_hook_ms: Some(1), silent_since_ms: None, now_ms: 2 };
    sh.add("claude.hook_status", 0, &ipc_claude::status_value(&svc.status(), Some(&report)));
    let pv = h(ClaudeCommand::HookPreview { action: HookAction::Install, remove_legacy: false }, t0);
    sh.add("claude.hook_preview", 0, &pv);
    let tok = pv.get("token").and_then(Value::as_str).unwrap().to_owned();
    sh.add("claude.hook_install", 0, &h(ClaudeCommand::HookInstall { token: tok }, t0 + 1));
    sh.add("claude.hook_status", 0, &h(ClaudeCommand::HookStatus, t0 + 2));
    let pv = h(ClaudeCommand::HookPreview { action: HookAction::Remove, remove_legacy: false }, t0 + 3);
    sh.add("claude.hook_preview", 0, &pv);
    let tok = pv.get("token").and_then(Value::as_str).unwrap().to_owned();
    sh.add("claude.hook_remove", 0, &h(ClaudeCommand::HookRemove { token: tok }, t0 + 4));
}

/// 내 기기 명령(R5-T7a — IF-09 `peers.*`·`pairing.*`, 계약 = `ipc/peers.rs` 머리말 표): 시험 홈 두세 개 + `test-loopback`(루프백만 —
/// 실제 LAN·Tailscale 송신 0, 끝에 `assert_loopback_only`)로 실제 처리기를 화면과 같은 진입점(`Node::ok` = IF-09 문자열)으로 돌려
/// null 로만 남는 칸이 없게 모양을 모은다: 대기 → 발견(같은 꼬리표 두 주소 = 고를 수 없음, N-07) → 걸기 → 코드 → 양쪽 승인 창 →
/// 연결 → 목록·상태 확인·켜짐 확인·깨우기 → 권한·메인 → 틀린 코드 5번(조이너 실패 문구·호스트 잠금) → [새 코드 만들기] → 거절 →
/// 취소 → 해제 → 열쇠를 읽을 수 없음 → [새 열쇠 만들기]. `peers.events`·`peers.set_fast_poll` 은 대시보드가 보내지 않는다(본체 거부).
fn peers_shapes(sh: &mut Shapes) {
    use pcdeck_core::peers::Powered;
    use pcdeck_core::peers::discover::{Datagram, WaitTag};
    use pcdeck_core::peers::net::harness;
    use pcdeck_core::peers::types::TrustState;
    use std::net::UdpSocket;

    const W: Duration = Duration::from_secs(20);
    let add = |sh: &mut Shapes, cmd: &str, v: &Value| sh.add(cmd, 0, v);
    let st = |n: &peers::Node, sh: &mut Shapes| {
        let v = n.ok("pairing.status", "{}");
        sh.add("pairing.status", 0, &v);
        v
    };
    let h = peers::node("shp-h");
    let j = peers::node("shp-j");
    // 새 홈: 열쇠·소켓 없음
    add(sh, "peers.list", &j.ok("peers.list", "{}"));
    st(&j, sh);

    // 대기(P0) — 코드가 든 응답 세 가지
    add(sh, "pairing.start_host", &h.ok("pairing.start_host", r#"{"tailscale":false}"#));
    add(sh, "pairing.new_code", &h.ok("pairing.new_code", "{}"));
    add(sh, "pairing.current_code", &h.ok("pairing.current_code", "{}"));
    st(&h, sh);
    add(sh, "peers.list", &h.ok("peers.list", "{}"));

    // 발견: 같은 꼬리표를 다른 루프백 주소에서도 답하게 한다(N-07 — 둘 다 고를 수 없음 + 경고)
    let tag = peers::s(&h.host_status(), "tag");
    let fake_ip = harness::loopback_ip();
    let port = h.addr().port();
    let fake = UdpSocket::bind((fake_ip, port)).expect("가짜 응답 소켓(루프백)");
    fake.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let tag_bytes: [u8; 4] = tag.as_bytes().try_into().expect("꼬리표 4글자");
    let responder = std::thread::spawn(move || {
        let mut buf = [0u8; 64];
        let mut answered = 0;
        while let Ok((n, from)) = fake.recv_from(&mut buf) {
            if let Some(Datagram::PairQuery { nonce }) = Datagram::parse(&buf[..n]) {
                let ans = Datagram::PairAnswer { nonce, port, tag: WaitTag::from_bytes(tag_bytes).unwrap() };
                let _ = fake.send_to(&ans.encode(), from);
                answered += 1;
            }
        }
        answered
    });
    j.env.broadcast_to.lock().unwrap().extend([h.ip(), fake_ip]);
    let d = j.ok("pairing.discover", "{}");
    let cands = d.get("candidates").and_then(Value::as_array).cloned().unwrap_or_default();
    assert!(cands.len() == 2 && cands.iter().all(|c| c.get("selectable").and_then(Value::as_bool) == Some(false)), "N-07: {cands:?}");
    assert!(cands.iter().all(|c| c.get("warning").and_then(Value::as_str).is_some()), "N-07 경고 문구");
    add(sh, "pairing.discover", &d);
    assert!(responder.join().unwrap() >= 1, "가짜 응답이 질의를 받았다");
    j.env.broadcast_to.lock().unwrap().retain(|ip| *ip == h.ip());
    h.clock.advance(2_000); // 같은 발신자에 초당 1회(§5.1)
    let d = j.ok("pairing.discover", "{}");
    assert_eq!(d.get("candidates").and_then(Value::as_array).map(Vec::len), Some(1));
    add(sh, "pairing.discover", &d);

    // 걸기 → 코드 → 양쪽 승인 창
    let jv = j.ok("pairing.join", &format!(r#"{{"address":"{}"}}"#, h.addr()));
    add(sh, "pairing.join", &jv);
    peers::wait_for("조이너 need_code·호스트 세션", W, || peers::joiner_phase(&j) == "need_code" && peers::host_phase(&h) == "connected");
    st(&j, sh);
    st(&h, sh);
    let code = peers::s(&h.ok("pairing.current_code", "{}"), "code");
    add(sh, "pairing.enter_code", &j.ok("pairing.enter_code", &format!(r#"{{"code":"{code}"}}"#)));
    peers::wait_for("양쪽 승인 창", W, || peers::host_phase(&h) == "approval" && peers::joiner_phase(&j) == "approval");
    let hs = st(&h, sh);
    let js = st(&j, sh);
    let confirm = |v: &Value, side: &str| peers::s(v.get(side).unwrap().get("approval").unwrap(), "confirm");
    assert_eq!(confirm(&hs, "host"), confirm(&js, "joiner"), "N-05 세션 확인 값이 양쪽 같다");
    add(sh, "pairing.approve", &j.ok("pairing.approve", r#"{"perm":"relay","role":"joiner"}"#));
    st(&j, sh);
    add(sh, "pairing.approve", &h.ok("pairing.approve", r#"{"perm":"relay","role":"host"}"#));
    peers::wait_for("조이너 done·호스트 끝", W, || peers::joiner_phase(&j) == "done" && peers::host_phase(&h) == "idle");
    st(&h, sh);
    st(&j, sh);
    let jid = j.self_id();
    let hid = h.self_id();
    peers::wait_for("양쪽 trusted", W, || {
        h.row(&jid).trust_state == TrustState::Trusted && j.row(&hid).trust_state == TrustState::Trusted
    });

    // 목록 · 상태 확인 · 켜짐 확인 · 깨우기
    let dev = |id: &str| format!(r#"{{"device_id":"{id}"}}"#);
    add(sh, "peers.list", &j.ok("peers.list", "{}"));
    h.clock.advance(1_000);
    j.clock.advance(1_000);
    add(sh, "peers.refresh", &h.ok("peers.refresh", &dev(&jid)));
    *h.env.powered.lock().unwrap() = Powered::Yes;
    add(sh, "peers.probe_power", &h.ok("peers.probe_power", &dev(&jid)));
    add(sh, "peers.wake", &h.ok("peers.wake", &dev(&jid)));
    add(sh, "peers.list", &h.ok("peers.list", "{}")); // wake 진행 중(outcome null)
    let outcome_of = |n: &peers::Node, id: &str| -> Option<String> {
        let list = n.ok("peers.list", "{}");
        let d = list.get("devices")?.as_array()?.iter().find(|d| d.get("device_id").and_then(Value::as_str) == Some(id))?.clone();
        d.get("wake")?.get("outcome")?.as_str().map(str::to_owned)
    };
    peers::wait_for("깨우기 확인 결과", W, || outcome_of(&h, &jid).is_some());
    add(sh, "peers.list", &h.ok("peers.list", "{}"));

    // 권한 낮추기 · 메인 · 연결 받기
    add(sh, "peers.set_permission", &h.ok("peers.set_permission", &format!(r#"{{"device_id":"{jid}","perm":"view"}}"#)));
    add(sh, "peers.set_hq", &h.ok("peers.set_hq", &dev(&jid)));
    add(sh, "peers.list", &h.ok("peers.list", "{}"));
    add(sh, "peers.set_hq", &h.ok("peers.set_hq", r#"{"device_id":null}"#));
    add(sh, "peers.set_lan_listen", &h.ok("peers.set_lan_listen", r#"{"enabled":false}"#));
    add(sh, "peers.retry_listen", &h.ok("peers.retry_listen", "{}"));

    // 틀린 코드 5번(세 번째 노드 k): 조이너 실패 문구 · 호스트 틀린 횟수 · 잠금
    let k = peers::node("shp-k");
    h.ok("pairing.start_host", r#"{"tailscale":false}"#);
    for i in 0..5 {
        let right = peers::s(&h.ok("pairing.current_code", "{}"), "code");
        let wrong = format!("{:06}", (right.parse::<u32>().unwrap() + 1 + i) % 1_000_000);
        k.ok("pairing.join", &format!(r#"{{"address":"{}"}}"#, h.addr()));
        peers::wait_for("k need_code·호스트 세션", W, || peers::joiner_phase(&k) == "need_code" && peers::host_phase(&h) == "connected");
        k.ok("pairing.enter_code", &format!(r#"{{"code":"{wrong}"}}"#));
        peers::wait_for("k 실패", W, || peers::joiner_phase(&k) == "failed");
        let want = if i < 4 { "waiting" } else { "locked" };
        peers::wait_for("호스트 다음 상태", W, || peers::host_phase(&h) == want);
        st(&k, sh);
        st(&h, sh);
    }
    add(sh, "pairing.new_code", &h.ok("pairing.new_code", "{}")); // 잠금 탈출(P0a)
    st(&h, sh);
    // 맞는 코드 → 승인 창 → 조이너 [거절]
    let right = peers::s(&h.ok("pairing.current_code", "{}"), "code");
    k.ok("pairing.join", &format!(r#"{{"manual":"{}"}}"#, h.addr()));
    peers::wait_for("k need_code(직접 입력)", W, || peers::joiner_phase(&k) == "need_code" && peers::host_phase(&h) == "connected");
    k.ok("pairing.enter_code", &format!(r#"{{"code":"{right}"}}"#));
    peers::wait_for("k 승인 창", W, || peers::joiner_phase(&k) == "approval" && peers::host_phase(&h) == "approval");
    add(sh, "pairing.reject", &k.ok("pairing.reject", r#"{"role":"joiner"}"#));
    peers::wait_for("거절 뒤", W, || peers::joiner_phase(&k) == "failed");
    st(&k, sh);
    add(sh, "pairing.cancel", &h.ok("pairing.cancel", r#"{"role":"host"}"#));
    st(&h, sh);

    // 해제 → 목록(연결 해제됨)
    add(sh, "peers.revoke", &h.ok("peers.revoke", &dev(&jid)));
    add(sh, "peers.list", &h.ok("peers.list", "{}"));

    // 열쇠를 읽을 수 없음(다른 시험 홈의 키 파일 — 같은 사용자 DPAPI 라 풀리지만 공개 키가 다르다) → [새 열쇠 만들기]
    let k_path = pcdeck_core::peers::keys::key_path(&k.home).unwrap();
    let j_path = pcdeck_core::peers::keys::key_path(&j.home).unwrap();
    std::fs::write(&j_path, std::fs::read(&k_path).unwrap()).unwrap();
    let j2 = peers::restart(j);
    let list = j2.ok("peers.list", "{}");
    assert_eq!(peers::s(list.get("self").unwrap(), "key_state"), "unreadable");
    add(sh, "peers.list", &list);
    add(sh, "peers.replace_key", &j2.ok("peers.replace_key", r#"{"confirm":true}"#));
    drop((h, j2, k));
    peers::assert_loopback_only();
}

#[test]
fn payload_shapes_match_fixture() {
    let mut sh = Shapes::default();
    storage_shapes(&mut sh);
    cloud_shapes(&mut sh);
    claude_shapes(&mut sh);
    peers_shapes(&mut sh);
    let got = sh.to_value();
    let path = fixture_path();
    if std::env::var("PCDECK_UPDATE_SHAPES").ok().as_deref() == Some("1") {
        std::fs::write(&path, json::to_string_pretty(&got) + "\n").unwrap();
        eprintln!("다시 씀: {}", path.display());
        return;
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{} 를 읽지 못함({e}) — PCDECK_UPDATE_SHAPES=1 로 만든다", path.display()));
    let want = json::parse(&text).unwrap();
    assert!(
        want == got,
        "본체 응답 모양이 고정 JSON 과 다르다 — 본체를 바꿨으면 PCDECK_UPDATE_SHAPES=1 로 다시 쓰고 화면 자기 시험을 돌린다.\n지금 모양:\n{}",
        json::to_string_pretty(&got)
    );
}
