//! R12-T4 — 이 PC 정보(F-34, AC-107·108) + `tools.*` 대시보드 전용 문지기(SPEC-R12 §10 M-6·M-7②③·H-1①).
//!
//! 시험 DB·폴더는 `%TEMP%\pcdeck-core-tests\…`(끝나면 정리 — R-018). 실제 이 PC 를 읽는 시험은 읽기만 하고(`SystemProbe`) 일련번호 원문은
//! 출력하지 않는다(길이만).

mod common;
mod modes_support;

use modes_support::{CloseBehavior, FakeJudge, World};
use pcdeck_core::db::Database;
use pcdeck_core::error::ErrorCode;
use pcdeck_core::event_log::EventKind;
use pcdeck_core::home::{DataHome, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::ipc::request::Request;
use pcdeck_core::ipc::storage::StorageRequest;
use pcdeck_core::ipc::tools::{self, Bridge, ToolsCommand, ToolsRequest};
use pcdeck_core::ipc::widgets::{MediaWidgetRequest, WidgetRequest, decode_widget_any};
use pcdeck_core::ipc::{ModeRequest, OptimizeRequest, Payload, Response, decode_any};
use pcdeck_core::json::{self, Value};
use pcdeck_core::modes::Engine;
use pcdeck_core::peers::types::MsgType;
use pcdeck_core::summary::{self, alias::Alias};
use pcdeck_core::tools::pcinfo::{PcInfo, Probe, RawDrive, RawGpu, RawOs, SystemProbe, collect, get_value};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use std::path::Path;
use std::sync::Arc;

// ---------------------------------------------------------------- 가짜 조회기

#[derive(Clone, Default)]
struct Fake {
    cpu: Option<String>,
    gpus: Vec<(String, u64)>,
    device: Option<String>,
    serial: Option<String>,
}

impl Probe for Fake {
    fn cpu_name(&self) -> Option<String> {
        self.cpu.clone()
    }
    fn logical_cores(&self) -> Option<u32> {
        Some(12)
    }
    fn memory_total_bytes(&self) -> Option<u64> {
        Some(32 << 30)
    }
    fn gpus(&self) -> Option<Vec<RawGpu>> {
        Some(self.gpus.iter().map(|(n, v)| RawGpu { name: n.clone(), vram_bytes: Some(*v) }).collect())
    }
    fn drives(&self) -> Option<Vec<RawDrive>> {
        Some(vec![RawDrive { letter: 'C', total_bytes: Some(1_000), free_bytes: Some(400), fs: Some("NTFS".into()) }])
    }
    fn os(&self) -> Option<RawOs> {
        Some(RawOs {
            product_name: Some("Windows 10 Pro".into()),
            display_version: Some("25H2".into()),
            build: Some(26200),
            ubr: Some(1),
        })
    }
    fn device_name(&self) -> Option<String> {
        self.device.clone()
    }
    fn serial(&self) -> Option<String> {
        self.serial.clone()
    }
}

fn plain() -> Fake {
    Fake {
        cpu: Some("Fake CPU 9000".into()),
        gpus: vec![("Fake GPU".into(), 8 << 30)],
        device: Some("FAKE-HOST".into()),
        serial: Some("ABCD1234WXYZ".into()),
    }
}

fn call(probe: &Fake, text: &str, presentation: bool) -> Value {
    let req = ToolsRequest::decode(text).unwrap().expect("tools 묶음");
    match tools::handle(probe, req.command, presentation) {
        Ok(v) => json::parse(&Response::ok(req.id, Payload::Storage(v)).to_json()).unwrap(),
        Err(e) => json::parse(&Response::error(Some(req.id), e).to_json()).unwrap(),
    }
}

fn req(id: i64, cmd: &str) -> String {
    format!(r#"{{"v":1,"id":{id},"cmd":"{cmd}"}}"#)
}

fn keys(v: &Value) -> Vec<&str> {
    v.as_object().unwrap().keys().map(String::as_str).collect()
}

fn str_of<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or_else(|| panic!("{k} 가 문자열이 아님: {v:?}"))
}

// ---------------------------------------------------------------- ① 응답 모양

#[test]
fn get_has_the_if09_field_names() {
    let reply = call(&plain(), &req(5, "tools.pcinfo.get"), false);
    assert_eq!(reply.get("id").and_then(Value::as_i64), Some(5));
    let ok = reply.get("ok").unwrap_or_else(|| panic!("{reply:?}"));
    // 03 §5.10 IF-09: {cpu, memory_bytes, gpus[], drives[], os:{edition, build}, device_name, serial_masked}
    for name in ["cpu", "memory_bytes", "gpus", "drives", "os", "device_name", "serial_masked"] {
        assert!(ok.get(name).is_some(), "03 IF-09 의 {name} 가 없다: {:?}", keys(ok));
    }
    // 03 에 없는 덧붙임은 `altered` 하나뿐(최상위)
    assert_eq!(keys(ok), ["altered", "cpu", "device_name", "drives", "gpus", "memory_bytes", "os", "serial_masked"]);
    let os = ok.get("os").unwrap();
    for name in ["edition", "build"] {
        assert!(os.get(name).is_some(), "os.{name}");
    }
    assert_eq!(str_of(os, "edition"), "Windows 11 Pro", "빌드 ≥ 22000 이면 Windows 11 로 고친다");
    assert_eq!(str_of(os, "build"), "26200.1");
    assert_eq!(ok.get("memory_bytes").and_then(Value::as_i64), Some(32 << 30));
    let cpu = ok.get("cpu").unwrap();
    assert_eq!((str_of(cpu, "name"), cpu.get("logical_cores").and_then(Value::as_i64)), ("Fake CPU 9000", Some(12)));
    let Some(Value::Array(gpus)) = ok.get("gpus") else { panic!("gpus 는 배열") };
    assert_eq!((str_of(&gpus[0], "name"), gpus[0].get("vram_bytes").and_then(Value::as_i64)), ("Fake GPU", Some(8 << 30)));
    let Some(Value::Array(drives)) = ok.get("drives") else { panic!("drives 는 배열") };
    assert_eq!(str_of(&drives[0], "letter"), "C:");
    assert_eq!(str_of(&drives[0], "fs"), "NTFS");
    assert_eq!(str_of(ok, "device_name"), "FAKE-HOST");
    // 응답 전체에 일련번호 원문이 없다
    assert!(!json::to_string(ok).contains("ABCD1234WXYZ"));

    let reveal = call(&plain(), &req(6, "tools.pcinfo.reveal_serial"), false);
    assert_eq!(keys(reveal.get("ok").unwrap()), ["altered", "serial"]);
}

#[test]
fn command_names_are_the_two_if09_names() {
    assert_eq!(ToolsCommand::NAMES, ["tools.pcinfo.get", "tools.pcinfo.reveal_serial"]);
}

// ---------------------------------------------------------------- ② 일련번호 가림

#[test]
fn serial_is_masked_in_get_and_plain_only_in_reveal() {
    let cases = [
        ("ABCD1234WXYZ", "AB••••••••YZ"),
        ("ABCDE", "AB•DE"),
        ("ABCD", "••••"),
        ("AB", "••"),
        ("가나다라마", "가나•라마"),
    ];
    for (serial, masked) in cases {
        let probe = Fake { serial: Some(serial.into()), ..plain() };
        let get = call(&probe, &req(1, "tools.pcinfo.get"), false);
        let get_ok = get.get("ok").unwrap();
        assert_eq!(str_of(get_ok, "serial_masked"), masked, "{serial}");
        if serial.chars().count() > 4 {
            assert!(!json::to_string(get_ok).contains(serial));
        }
        let reveal = call(&probe, &req(2, "tools.pcinfo.reveal_serial"), false);
        assert_eq!(str_of(reveal.get("ok").unwrap(), "serial"), serial);
    }
    // 일련번호가 없으면 null
    let none = Fake { serial: None, ..plain() };
    assert!(call(&none, &req(1, "tools.pcinfo.get"), false).get("ok").unwrap().get("serial_masked").unwrap().is_null());
    assert!(call(&none, &req(2, "tools.pcinfo.reveal_serial"), false).get("ok").unwrap().get("serial").unwrap().is_null());
}

// ---------------------------------------------------------------- ③ 발표 모드

#[test]
fn presentation_masks_device_name_and_refuses_reveal() {
    let probe = plain();
    let shown = call(&probe, &req(1, "tools.pcinfo.get"), true);
    let ok = shown.get("ok").unwrap();
    assert_eq!(str_of(ok, "device_name"), "●●●");
    assert!(!json::to_string(&shown).contains("FAKE-HOST"));
    // 이름 말고는 그대로(마스킹된 일련번호 포함)
    assert_eq!(str_of(ok, "serial_masked"), "AB••••••••YZ");

    let refused = call(&probe, &req(2, "tools.pcinfo.reveal_serial"), true);
    assert!(refused.get("ok").is_none());
    let error = refused.get("error").unwrap();
    assert_eq!(str_of(error, "code"), "LOCAL_REFUSED");
    assert_eq!(str_of(error, "message_ko"), "발표 모드에서는 보이지 않습니다");
    assert!(!json::to_string(&refused).contains("ABCD1234WXYZ"));

    // 발표 모드가 아니면 둘 다 정상
    assert_eq!(str_of(call(&probe, &req(3, "tools.pcinfo.get"), false).get("ok").unwrap(), "device_name"), "FAKE-HOST");
    assert!(call(&probe, &req(4, "tools.pcinfo.reveal_serial"), false).get("ok").is_some());
}

/// 거절은 펌웨어를 읽기 전에 한다 — 발표 모드에서 조회기의 일련번호 읽기가 호출되지 않는다.
#[test]
fn presentation_refusal_does_not_read_the_serial() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Counting(AtomicUsize);
    impl Probe for Counting {
        fn cpu_name(&self) -> Option<String> {
            None
        }
        fn logical_cores(&self) -> Option<u32> {
            None
        }
        fn memory_total_bytes(&self) -> Option<u64> {
            None
        }
        fn gpus(&self) -> Option<Vec<RawGpu>> {
            None
        }
        fn drives(&self) -> Option<Vec<RawDrive>> {
            None
        }
        fn os(&self) -> Option<RawOs> {
            None
        }
        fn device_name(&self) -> Option<String> {
            None
        }
        fn serial(&self) -> Option<String> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Some("X".into())
        }
    }
    let probe = Counting(AtomicUsize::new(0));
    assert!(tools::handle(&probe, ToolsCommand::PcinfoRevealSerial, true).is_err());
    assert_eq!(probe.0.load(Ordering::SeqCst), 0);
    assert!(tools::handle(&probe, ToolsCommand::PcinfoRevealSerial, false).is_ok());
    assert_eq!(probe.0.load(Ordering::SeqCst), 1);
}

// ---------------------------------------------------------------- ④ 막대·패널 다리 거부

const REFUSED_TEXTS: [&str; 6] = [
    r#"{"v":1,"id":41,"cmd":"tools.pcinfo.get"}"#,
    r#"{"v":1,"id":42,"cmd":"tools.pcinfo.reveal_serial","args":{}}"#,
    r#"{"v":1,"id":43,"cmd":"tools.anything"}"#,
    r#"{"v":1,"id":44,"cmd":"tools.apps.remove","args":{"package_ids":[1],"preview_token":"t","risk_token":"r"}}"#,
    r#"{"v":1,"id":45,"cmd":"storage.execute","args":{"token":"t","risk_token":"r"}}"#,
    r#"{"v":1,"id":46,"cmd":"Tools.Startup.List"}"#,
];

fn assert_refused(what: &str, id: i64, r: Result<(), pcdeck_core::ipc::request::RequestError>) {
    let e = r.unwrap_err();
    assert_eq!((e.error.code, e.id), (ErrorCode::LocalRefused, Some(id)), "{what}");
    assert_eq!(e.error.message_ko, tools::REFUSED_MESSAGE, "{what}");
}

#[test]
fn bar_and_panel_side_refuses_every_tools_command_and_risk_token_execute_before_the_engine() {
    for (text, id) in REFUSED_TEXTS.iter().zip(41..) {
        assert_refused("check_text", id, tools::check_text(Bridge::BarPanel, text));
        // 대시보드 쪽 판정은 통과(그 뒤 해석은 대시보드 해석기 몫)
        assert!(tools::check_text(Bridge::Dashboard, text).is_ok(), "{text}");
        // 막대·패널·시험 제어 쪽의 모든 텍스트 해석기
        assert_refused("ModeRequest::decode", id, ModeRequest::decode(text).map(drop));
        assert_refused("OptimizeRequest::decode", id, OptimizeRequest::decode(text).map(drop));
        assert_refused("decode_any", id, decode_any(text).map(drop));
        assert_refused("Request::decode", id, Request::decode(text).map(drop));
        assert_refused("WidgetRequest::decode", id, WidgetRequest::decode(text).map(drop));
        assert_refused("MediaWidgetRequest::decode", id, MediaWidgetRequest::decode(text).map(drop));
        assert_refused("decode_widget_any", id, decode_widget_any(text).map(drop));
    }
}

#[test]
fn engine_text_entries_refuse_before_touching_the_engine() {
    let world = Arc::new(World::new());
    world.spawn("alpha.exe", CloseBehavior::Obey);
    let db = Database::open(&common::test_home("tools-gate-engine"), "0.2.0-test", 1).unwrap();
    let engine = Engine::new(db, world.clone(), Arc::new(FakeJudge::default()));
    let before = world.fingerprint();
    for text in REFUSED_TEXTS {
        for reply in [
            pcdeck_core::modes::handler::handle_text(&engine, text),
            pcdeck_core::modes::optimize::handler::handle_text(&engine, text),
        ] {
            let v = json::parse(&reply).unwrap();
            assert_eq!(str_of(v.get("error").unwrap(), "code"), "LOCAL_REFUSED", "{text} → {reply}");
        }
    }
    assert_eq!(world.fingerprint(), before, "엔진(가짜 세계)에 아무 일도 일어나지 않았다");
    assert!(world.calls().iter().all(|c| !c.contains("tools")), "{:?}", world.calls());
}

#[test]
fn gate_does_not_block_ordinary_commands_and_dashboard_side_still_decodes() {
    // 위험 토큰 없는 storage.execute·평범한 명령은 문지기가 건드리지 않는다(원래 해석기의 오류 그대로)
    let plain_exec = r#"{"v":1,"id":1,"cmd":"storage.execute","args":{"token":"t"}}"#;
    assert!(tools::check_text(Bridge::BarPanel, plain_exec).is_ok());
    assert_eq!(ModeRequest::decode(plain_exec).unwrap_err().error.code, ErrorCode::UnsupportedType);
    assert!(decode_any(r#"{"v":1,"id":1,"cmd":"modes.list"}"#).is_ok());
    assert!(decode_any(r#"{"v":1,"id":1,"cmd":"overview.get"}"#).is_ok());
    assert!(WidgetRequest::decode(r#"{"v":1,"id":1,"cmd":"widgets.timer.get"}"#).is_ok());
    // 대시보드 해석기는 둘을 그대로 받는다
    assert!(ToolsRequest::decode(&req(1, "tools.pcinfo.get")).unwrap().is_some());
    assert!(!matches!(
        StorageRequest::decode(plain_exec),
        Err(e) if e.error.code == ErrorCode::LocalRefused
    ));
    let with_token = r#"{"v":1,"id":1,"cmd":"storage.execute","args":{"token":"t","risk_token":"r"}}"#;
    assert!(!matches!(
        StorageRequest::decode(with_token),
        Err(e) if e.error.code == ErrorCode::LocalRefused
    ), "대시보드 해석기는 문지기에 걸리지 않는다");
    // 봉투가 틀리면 봉투 오류 그대로
    assert_eq!(tools::check_text(Bridge::BarPanel, "{").unwrap_err().error.code, ErrorCode::InvalidRequest);
}

// ---------------------------------------------------------------- 기기 간 처리기에는 tools 경로가 없다

fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn peers_message_handler_has_no_tools_path() {
    // ① 닫힌 종류 열거형에 tools 이름이 없다 — 기기 간 메시지로 `tools.*` 는 `UNSUPPORTED_TYPE`
    for kind in MsgType::ALL {
        assert!(!kind.as_str().to_ascii_lowercase().contains("tools"), "{}", kind.as_str());
        assert!(!kind.as_str().to_ascii_lowercase().contains("pcinfo"), "{}", kind.as_str());
    }
    for name in ["tools.pcinfo.get", "tools.pcinfo.reveal_serial", "tools.anything"] {
        assert_eq!(MsgType::parse(name), None, "{name}");
    }
    // ② 내 기기(peers) 소스가 도구 모듈·IPC 를 가져오지 않는다
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&root.join("peers"), &mut files);
    files.push(root.join("ipc").join("peers.rs"));
    assert!(files.len() > 20, "peers 소스를 찾지 못했다: {}", files.len());
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        for needle in ["tools::", "ipc::tools", "pcinfo", "crate::tools"] {
            assert!(!text.contains(needle), "{} 가 {needle} 를 가져온다", f.display());
        }
    }
}

// ---------------------------------------------------------------- ⑤ AC-108 카나리

const CANARIES: [&str; 5] = ["CANARY-DEVNAME-108", "CANARY-SERIAL-108", "CANARY-CPU-108", "CANARY-GPU-108", "CANARY-FS-108"];

struct CanaryProbe;

impl Probe for CanaryProbe {
    fn cpu_name(&self) -> Option<String> {
        Some("CANARY-CPU-108 @ 3.0GHz".into())
    }
    fn logical_cores(&self) -> Option<u32> {
        Some(4)
    }
    fn memory_total_bytes(&self) -> Option<u64> {
        Some(8 << 30)
    }
    fn gpus(&self) -> Option<Vec<RawGpu>> {
        Some(vec![RawGpu { name: "CANARY-GPU-108".into(), vram_bytes: Some(1 << 30) }])
    }
    fn drives(&self) -> Option<Vec<RawDrive>> {
        Some(vec![RawDrive { letter: 'C', total_bytes: Some(10), free_bytes: Some(5), fs: Some("CANARY-FS-108".into()) }])
    }
    fn os(&self) -> Option<RawOs> {
        None
    }
    fn device_name(&self) -> Option<String> {
        Some("CANARY-DEVNAME-108".into())
    }
    fn serial(&self) -> Option<String> {
        Some("CANARY-SERIAL-108".into())
    }
}

/// 모든 표의 모든 칸을 글자로 풀어 한 덩어리로(DB 전체 덤프).
fn dump_all_tables(conn: &Connection) -> (String, usize) {
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut out = String::new();
    for table in &tables {
        let mut stmt = conn.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
        let cols = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for i in 0..cols {
                match row.get_ref(i).unwrap() {
                    ValueRef::Null => {}
                    ValueRef::Integer(n) => out.push_str(&n.to_string()),
                    ValueRef::Real(f) => out.push_str(&f.to_string()),
                    ValueRef::Text(t) | ValueRef::Blob(t) => out.push_str(&String::from_utf8_lossy(t)),
                }
                out.push('\u{1}');
            }
        }
    }
    (out, tables.len())
}

/// 폴더 안 모든 파일의 바이트에 `needle` 이 있는가(읽을 수 없는 파일은 건너뛰고 센다).
fn scan_files(dir: &Path, needles: &[&str]) -> (usize, usize, Vec<String>) {
    let mut files = Vec::new();
    all_files(dir, &mut files);
    let (mut read, mut skipped, mut hits) = (0, 0, Vec::new());
    for f in files {
        match std::fs::read(&f) {
            Ok(bytes) => {
                read += 1;
                let text = String::from_utf8_lossy(&bytes);
                for n in needles {
                    if text.contains(n) {
                        hits.push(format!("{} ← {n}", f.display()));
                    }
                }
            }
            Err(_) => skipped += 1,
        }
    }
    (read, skipped, hits)
}

fn all_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            all_files(&p, out);
        } else {
            out.push(p);
        }
    }
}

#[test]
fn ac108_canaries_never_reach_the_db_event_log_summary_or_data_folder() {
    let guard = common::fresh_guard("tools-ac108");
    let env = MapEnv::default().with("PCDECK_HOME", guard.path().as_os_str());
    let home = DataHome::resolve(RunMode::Test, &env, ProtectedRoots::from_os().unwrap()).unwrap();
    let db = Database::open(&home, "0.2.0-test", 1_000).unwrap();
    // 음성 대조군: 덤프·폴더 스캔이 실제로 값을 잡는지(항상 통과하는 검사가 아니다)
    db.conn()
        .execute("INSERT INTO widget_notes (body, created_at_ms, updated_at_ms) VALUES ('CANARY-CONTROL-108', 1, 1)", [])
        .unwrap();
    let (control, tables) = dump_all_tables(db.conn());
    assert!(control.contains("CANARY-CONTROL-108"), "덤프가 값을 못 잡는다");
    assert!(tables > 10, "표 {tables}개");

    // 이 PC 정보를 부른다 — get 은 사용자 몫 값을 싣고 reveal 은 일련번호 원문을 싣는다(데이터가 실제로 흘렀다는 증거)
    let get = call_probe(&CanaryProbe, &req(1, "tools.pcinfo.get"), false);
    let reveal = call_probe(&CanaryProbe, &req(2, "tools.pcinfo.reveal_serial"), false);
    for c in ["CANARY-DEVNAME-108", "CANARY-CPU-108", "CANARY-GPU-108", "CANARY-FS-108"] {
        assert!(get.contains(c), "응답에 {c} 가 실려야 시험이 의미 있다");
    }
    assert!(reveal.contains("CANARY-SERIAL-108"));
    assert!(!get.contains("CANARY-SERIAL-108"), "get 에는 일련번호 원문이 없다");

    // DB 전체 덤프(event_log 포함)·요약 내보내기 미리보기·데이터 폴더 모든 파일(DB·WAL·로그)에 카나리 0건
    let (dump, _) = dump_all_tables(db.conn());
    let report = summary::build(db.conn(), &Alias::parse("pc1").unwrap(), 2_000).unwrap();
    for c in CANARIES {
        assert!(!dump.contains(c), "DB 덤프에 {c}");
        assert!(!report.text().contains(c), "요약 미리보기에 {c}");
    }
    let (read, _skipped, hits) = scan_files(guard.path(), &[CANARIES[0], CANARIES[1], CANARIES[2], CANARIES[3], CANARIES[4]]);
    assert!(read >= 1, "데이터 폴더의 파일을 하나도 못 읽었다");
    assert!(hits.is_empty(), "데이터 폴더 파일에 카나리: {hits:?}");

    // kind 어휘: 이 화면용 event_log 종류가 없다(값을 기록할 길이 어휘에 없다)
    for kind in EventKind::ALL {
        let k = kind.as_str();
        assert!(!k.contains("pcinfo") && !k.contains("serial") && !k.contains("device_name"), "{k}");
    }
}

fn call_probe(probe: &dyn Probe, text: &str, presentation: bool) -> String {
    let req = ToolsRequest::decode(text).unwrap().unwrap();
    let v = tools::handle(probe, req.command, presentation).unwrap();
    json::to_string(&v)
}

/// pcinfo 소스는 DB·`event_log`·요약·로그 도구를 가져오지 않는다(값을 기록할 길 자체가 없다).
#[test]
fn pcinfo_sources_have_no_route_to_db_logs_or_exports() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&root.join("tools").join("pcinfo"), &mut files);
    files.push(root.join("tools").join("pcinfo.rs"));
    files.push(root.join("ipc").join("tools.rs"));
    assert!(files.len() >= 5, "{files:?}");
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        // 시험 모듈(`#[cfg(test)]` 아래)은 보지 않는다
        let prod = text.split("#[cfg(test)]").next().unwrap();
        // 한 줄씩, 주석 줄은 건너뛴다(주석이 이 이름들을 설명하는 것은 괜찮다)
        for (no, line) in prod.lines().enumerate() {
            let t = line.trim_start();
            if t.starts_with("//") {
                continue;
            }
            for needle in [
                "rusqlite",
                "event_log",
                "Connection",
                "crate::db",
                "crate::summary",
                "crate::history",
                "crate::settings",
                "println!",
                "eprintln!",
                "dbg!",
                "std::fs",
                "File::",
            ] {
                assert!(!t.contains(needle), "{}:{} 에 {needle}: {t}", f.display(), no + 1);
            }
        }
    }
}

// ---------------------------------------------------------------- ⑥ 정규화

#[test]
fn device_chosen_text_is_stripped_and_marked_altered() {
    let hostile = Fake {
        cpu: Some("Evil\u{202E}CPU\u{200B}\u{7}9000".into()),
        gpus: vec![("GP\u{2066}U\u{FEFF}X".into(), 1), ("Clean GPU".into(), 2)],
        device: Some("HOST\u{200D}NAME\u{0}".into()),
        serial: Some("S\u{202E}ER\u{200B}IAL1234".into()),
    };
    let info: PcInfo = collect(&hostile);
    let v = get_value(&info, false);
    let cpu = v.get("cpu").unwrap();
    assert_eq!(str_of(cpu, "name"), "EvilCPU9000");
    assert_eq!(cpu.get("altered").and_then(Value::as_bool), Some(true));
    let Some(Value::Array(gpus)) = v.get("gpus") else { panic!() };
    assert_eq!(str_of(&gpus[0], "name"), "GPUX");
    assert_eq!(gpus[0].get("altered").and_then(Value::as_bool), Some(true));
    assert_eq!(str_of(&gpus[1], "name"), "Clean GPU");
    assert_eq!(gpus[1].get("altered").and_then(Value::as_bool), Some(false));
    assert_eq!(str_of(&v, "device_name"), "HOSTNAME");
    assert_eq!(str_of(&v, "serial_masked"), "SE••••••34", "정규화한 글자(SERIAL1234)를 가린다");
    assert_eq!(v.get("altered").and_then(Value::as_bool), Some(true));
    // 응답 전체에 위험 글자가 없다
    let text = json::to_string(&v);
    for bad in ['\u{202E}', '\u{200B}', '\u{2066}', '\u{FEFF}', '\u{200D}', '\u{7}'] {
        assert!(!text.contains(bad), "U+{:04X}", u32::from(bad));
    }
    // 깨끗한 값이면 altered 가 거짓
    let clean = get_value(&collect(&plain()), false);
    assert_eq!(clean.get("altered").and_then(Value::as_bool), Some(false));

    let reveal = tools::handle(&hostile, ToolsCommand::PcinfoRevealSerial, false).unwrap();
    assert_eq!(str_of(&reveal, "serial"), "SERIAL1234");
    assert_eq!(reveal.get("altered").and_then(Value::as_bool), Some(true));
}

#[test]
fn names_are_capped_at_128_bytes() {
    let probe = Fake { cpu: Some("가".repeat(200)), ..plain() };
    let v = get_value(&collect(&probe), false);
    let name = str_of(v.get("cpu").unwrap(), "name");
    assert!(name.len() <= 128 && name.ends_with('…'), "{} 바이트", name.len());
}

// ---------------------------------------------------------------- ⑦ 실제 이 PC (읽기만)

#[test]
fn real_get_on_this_pc_fills_the_values() {
    let probe = SystemProbe;
    let started = std::time::Instant::now();
    let info = collect(&probe);
    let elapsed = started.elapsed();
    let v = get_value(&info, false);
    let ok = &v;
    let cpu = ok.get("cpu").unwrap();
    println!("[real] elapsed_ms={}", elapsed.as_millis());
    println!("[real] cpu.name={:?} logical_cores={:?}", cpu.get("name").and_then(Value::as_str), cpu.get("logical_cores").and_then(Value::as_i64));
    let mem = ok.get("memory_bytes").and_then(Value::as_i64).unwrap_or(0);
    println!("[real] memory_bytes={mem} ({:.2} GiB)", mem as f64 / f64::from(1u32 << 30));
    if let Some(Value::Array(gpus)) = ok.get("gpus") {
        for g in gpus {
            let vram = g.get("vram_bytes").and_then(Value::as_i64).unwrap_or(0);
            println!("[real] gpu name={:?} vram={:.2} GiB", g.get("name").and_then(Value::as_str), vram as f64 / f64::from(1u32 << 30));
        }
    }
    if let Some(Value::Array(drives)) = ok.get("drives") {
        for d in drives {
            let gib = |k: &str| d.get(k).and_then(Value::as_i64).map_or(f64::NAN, |n| n as f64 / f64::from(1u32 << 30));
            println!(
                "[real] drive {} fs={:?} total={:.1} GiB free={:.1} GiB",
                str_of(d, "letter"),
                d.get("fs").and_then(Value::as_str),
                gib("total_bytes"),
                gib("free_bytes")
            );
        }
    }
    let os = ok.get("os").unwrap();
    println!(
        "[real] os edition={:?} display_version={:?} build={:?}",
        os.get("edition").and_then(Value::as_str),
        os.get("display_version").and_then(Value::as_str),
        os.get("build").and_then(Value::as_str)
    );
    let dev = ok.get("device_name").and_then(Value::as_str);
    println!("[real] device_name: present={} len={}", dev.is_some(), dev.map_or(0, |s| s.chars().count()));
    let masked = ok.get("serial_masked").and_then(Value::as_str);
    println!("[real] serial_masked: present={} chars={}", masked.is_some(), masked.map_or(0, |s| s.chars().count()));
    let reveal = tools::handle(&probe, ToolsCommand::PcinfoRevealSerial, false).unwrap();
    let serial_len = reveal.get("serial").and_then(Value::as_str).map(|s| s.chars().count());
    println!("[real] reveal_serial len={serial_len:?} (원문은 출력하지 않는다)");
    assert_eq!(serial_len, masked.map(|s| s.chars().count()), "원문 길이 = 가린 글자 길이");
    println!("[real] altered={:?}", ok.get("altered").and_then(Value::as_bool));

    assert!(cpu.get("name").and_then(Value::as_str).is_some_and(|s| !s.is_empty()), "CPU 이름");
    assert!(cpu.get("logical_cores").and_then(Value::as_i64).is_some_and(|n| n > 0), "논리 코어");
    assert!(mem > 0, "메모리 총량");
    assert!(matches!(ok.get("drives"), Some(Value::Array(d)) if !d.is_empty()), "고정 드라이브");
    assert!(os.get("edition").and_then(Value::as_str).is_some_and(|s| s.starts_with("Windows")), "Windows 판");
    assert!(os.get("build").and_then(Value::as_str).is_some_and(|s| s.chars().next().is_some_and(|c| c.is_ascii_digit())), "빌드");
    assert!(ok.get("device_name").and_then(Value::as_str).is_some_and(|s| !s.is_empty()), "기기 이름");
}
