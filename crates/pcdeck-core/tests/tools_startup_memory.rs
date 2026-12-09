//! R13 T-C 시작 프로그램 메모리 칸(SPEC-R13 D-12 · 03 F-37.1 · AC-101) — 가짜 뒷단만(RG5). 값의 원본은 넘겨받은 수집기 표본
//! (메모리 표시와 같은 이름 묶음)이고, 그 묶음이 이 항목인지는 실행 파일 경로(대소문자·8.3 짧은 이름·환경 변수 펼침)로 가른다.

mod common;

use pcdeck_core::i18n::Lang;
use pcdeck_core::ipc::tools::startup::{StartupCommand, handle, handle_with_memory};
use pcdeck_core::json::Value;
use pcdeck_core::model::{ProcessGroup, ProcessSnapshot};
use pcdeck_core::tools::startup::StartupService;
use pcdeck_core::tools::startup::backend_fake::{FakeStartupBackend, expand_sz, sz};
use pcdeck_core::tools::startup::model::Location;

const NOW: i64 = 1_700_000_000_000;
const MIB: i64 = 1 << 20;

fn group(exe: &str, commit: Option<i64>) -> ProcessGroup {
    ProcessGroup { exe_name: exe.to_owned(), process_count: 2, commit_bytes: commit, working_set_bytes: None, cpu_percent_avg: None }
}

fn snapshot() -> ProcessSnapshot {
    ProcessSnapshot {
        ts_ms: NOW,
        groups: vec![
            group("Tray.exe", Some(50 * MIB)),
            group("short.exe", Some(7 * MIB)),
            group("env.exe", Some(3 * MIB)),
            group("dup.exe", Some(9 * MIB)),
            group("unread.exe", None),
        ],
        unreadable_count: 0,
    }
}

fn memory_of(list: &Value, name: &str) -> Value {
    let entries = list.get("entries").and_then(Value::as_array).unwrap();
    let e = entries.iter().find(|e| e.get("name").and_then(Value::as_str) == Some(name)).unwrap_or_else(|| panic!("{name} 없음"));
    e.get("memory_bytes").cloned().unwrap_or_else(|| panic!("{name}: memory_bytes 칸 없음"))
}

#[test]
fn memory_comes_from_the_sample_group_only_when_the_running_path_matches() {
    let db = common::open_test_db("startup-memory");
    let fake = FakeStartupBackend::new();
    fake.set_env("LOCALAPPDATA", r"C:\Users\tester\AppData\Local");
    // ① 경로 같음(대소문자만 다름) ② 8.3 짧은 이름 ③ 환경 변수 ④ 다른 폴더의 같은 이름 ⑤ 돌고 있지 않음 ⑥ 표본이 커밋을 못 읽음
    let files = [
        r"C:\Program Files\Vendor\tray.exe",
        r"C:\PROGRA~1\Vendor\short.exe",
        r"C:\Users\tester\AppData\Local\App\env.exe",
        r"C:\A\dup.exe",
        r"C:\Tools\stopped.exe",
        r"C:\Tools\unread.exe",
    ];
    for f in files {
        fake.put_file(f, Some("Vendor"));
    }
    fake.put_long_path(r"C:\PROGRA~1\Vendor\short.exe", r"C:\Program Files\Vendor\short.exe");
    fake.add_run(Location::HkcuRun, "Tray", sz(r#""C:\Program Files\Vendor\tray.exe" --min"#));
    fake.add_run(Location::HkcuRun, "Short", sz(r"C:\PROGRA~1\Vendor\short.exe"));
    fake.add_run(Location::HkcuRun, "Env", expand_sz(r"%LOCALAPPDATA%\App\env.exe"));
    fake.add_run(Location::HkcuRun, "Dup", sz(r"C:\A\dup.exe"));
    fake.add_run(Location::HkcuRun, "Stopped", sz(r"C:\Tools\stopped.exe"));
    fake.add_run(Location::HkcuRun, "Unread", sz(r"C:\Tools\unread.exe"));
    fake.set_running(&[
        r"C:\PROGRAM FILES\VENDOR\TRAY.EXE",
        r"C:\Program Files\Vendor\short.exe",
        r"C:\Users\tester\AppData\Local\App\env.exe",
        r"C:\B\dup.exe",
        r"C:\Tools\unread.exe",
    ]);
    let svc = StartupService::new(fake.clone());
    let snap = snapshot();
    let list = handle_with_memory(&svc, db.conn(), StartupCommand::List, NOW, Lang::Ko, Some(&snap)).unwrap();
    assert_eq!(memory_of(&list, "Tray"), Value::from(50 * MIB), "같은 경로(대소문자 무시) → 그 이름 묶음 값 그대로");
    assert_eq!(memory_of(&list, "Short"), Value::from(7 * MIB), "8.3 짧은 이름을 긴 이름으로 펼쳐 비교");
    assert_eq!(memory_of(&list, "Env"), Value::from(3 * MIB), "환경 변수를 펼친 경로로 비교");
    assert_eq!(memory_of(&list, "Dup"), Value::Null, "다른 폴더의 같은 이름 — 이 항목이 아니다");
    assert_eq!(memory_of(&list, "Stopped"), Value::Null, "돌고 있지 않음 = null(0 이 아니다)");
    assert_eq!(memory_of(&list, "Unread"), Value::Null, "표본이 커밋을 못 읽음 — 값을 지어내지 않는다");
    // 표본이 없으면(수집기 아직·시험 공급원) 칸은 모두 null
    let bare = handle(&svc, db.conn(), StartupCommand::List, NOW, Lang::Ko).unwrap();
    for name in ["Tray", "Short", "Env"] {
        assert_eq!(memory_of(&bare, name), Value::Null, "{name}");
    }
    assert!(fake.writes().is_empty(), "메모리 칸은 읽기만");
}
