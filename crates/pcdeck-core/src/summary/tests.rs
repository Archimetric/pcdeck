//! 요약 내보내기 코어 단위 시험 — **음성 대조군**(AC-40: 허용 목록에 카나리 필드를 넣은 표는 걸린다)·표와 값 개수가 어긋난 표·빈 DB·소스 스캔.
//! 표를 주입하는 입구(`build_with`)는 이 크레이트 안(시험)에서만 보인다 — 제품 경로는 `build` 하나다. 카나리 0건 시험(AC-40 본체)·값 계산·문서 대조는
//! 통합 시험(`tests/summary_ac40.rs`·`tests/summary_export.rs`) — 거기서는 `event_log` 에 규칙 밖 행을 직접 넣어야 하는데 이 `src/` 아래에서는
//! AC-48(`tests/event_log_vocab.rs`)이 `event_log` 직접 쓰기를 못 하게 막는다.
//! 시험 DB 는 `%TEMP%\pcdeck-core-unit\…`(끝나면 정리 — R-018).

use super::fields::{self, FIELDS, Group};
use super::query::Ctx;
use super::{Alias, SummaryError, build, build_with, vocab};
use crate::db::Database;
use crate::home::{DataHome, MapEnv, ProtectedRoots, RunMode};
use crate::json::{self, Value};

const NOW: i64 = 1_795_134_600_000; // 2026-11-20 00:30 UTC

fn open(name: &str) -> Database {
    let dir = crate::test_dir::fresh_path("pcdeck-core-unit", name);
    crate::test_dir::own(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let home = DataHome::resolve(
        RunMode::Test,
        &MapEnv::default().with("PCDECK_HOME", dir.as_os_str()),
        ProtectedRoots { production: std::env::temp_dir().join("pcdeck-core-unit-fake-prod"), others: Vec::new(), broad: Vec::new() },
    )
    .unwrap();
    Database::open(&home, "0.1.0-test", 1_000).unwrap()
}

fn alias(s: &str) -> Alias {
    Alias::parse(s).unwrap()
}

/// 프로세스 이름 카나리 한 행(프로세스 스냅숏은 요약이 읽지 않는 표다).
fn seed_process_canary(db: &Database) {
    db.conn()
        .execute("INSERT INTO process_snapshots (ts_ms, exe_name, process_count) VALUES (?1, 'CANARY-PROC.exe', 3)", [NOW - 60_000])
        .unwrap();
}

#[test]
fn negative_control_a_canary_field_in_the_allow_list_is_caught() {
    // 시험용 표: 실제 표 + 프로세스 이름(카나리)을 그대로 읽어 싣는 필드 하나
    fn leak(c: &Ctx) -> rusqlite::Result<Vec<Value>> {
        let name: String = c.conn.query_row("SELECT exe_name FROM process_snapshots LIMIT 1", [], |r| r.get(0))?;
        Ok(vec![Value::from(name)])
    }
    let db = open("summary-negative");
    seed_process_canary(&db);
    let mut bad: Vec<Group> = FIELDS.iter().map(|g| Group { names: g.names, compute: g.compute }).collect();
    bad.push(Group { names: &["process_names"], compute: leak });
    // 걸림 ① 이름 대조: 표의 이름이 어휘 표(04 §8.2 와 같은 목록 — `tests/summary_export.rs` 가 문서와 대조)에 없다
    let not_in_vocab: Vec<&str> = fields::names(&bad).into_iter().filter(|n| !vocab::SHAPES.iter().any(|(s, _)| s == n)).collect();
    assert_eq!(not_in_vocab, vec!["process_names"]);
    // 걸림 ② 어휘 검사: 제품 경로(audit 켬)는 파일을 만들지 않는다
    match build_with(db.conn(), &alias("pc1"), NOW, &bad, true) {
        Err(SummaryError::Vocab(e)) => assert_eq!(e.field, "process_names"),
        other => panic!("어휘 검사가 못 잡았다: {other:?}"),
    }
    // 걸림 ③ 카나리 스캔: 어휘 검사를 끄고 만든 파일에는 카나리가 실제로 들어 있어, AC-40 의 스캔이 잡는다(스캔이 항상 통과하는 검사가 아니다)
    let leaked = build_with(db.conn(), &alias("pc1"), NOW, &bad, false).unwrap();
    assert!(leaked.text().contains("CANARY-PROC.exe"));
    assert!(leaked.text().to_lowercase().contains("canary"), "AC-40 의 스캔 조건이 이 파일에서 참이 된다");
    // 진짜 표로는 같은 DB 에서 카나리가 없다
    assert!(!build(db.conn(), &alias("pc1"), NOW).unwrap().text().to_lowercase().contains("canary"));
}

#[test]
fn a_canary_in_an_allowed_number_field_is_caught_too() {
    // 허용 목록에 있는 이름(`im4_trusted_devices`)이 수가 아니라 데이터 글자를 내면 모양 검사가 거절한다
    fn text_in_number_slot(_: &Ctx) -> rusqlite::Result<Vec<Value>> {
        Ok(vec![Value::from("CANARY-TEXT")])
    }
    let db = open("summary-negative-number");
    let bad = [Group { names: &["im4_trusted_devices"], compute: text_in_number_slot }];
    assert!(matches!(build_with(db.conn(), &alias("pc1"), NOW, &bad, true), Err(SummaryError::Vocab(e)) if e.field == "im4_trusted_devices"));
}

#[test]
fn a_table_whose_values_do_not_match_its_names_builds_nothing() {
    fn two(_: &Ctx) -> rusqlite::Result<Vec<Value>> {
        Ok(vec![Value::from(1i64), Value::from(2i64)])
    }
    let db = open("summary-arity");
    let bad = [Group { names: &["report_version"], compute: two }];
    assert!(matches!(build_with(db.conn(), &alias("pc1"), NOW, &bad, true), Err(SummaryError::Arity { first_name: "report_version" })));
}

#[test]
fn an_empty_database_gives_zero_counts_and_null_for_missing_evidence() {
    let db = open("summary-empty");
    seed_process_canary(&db);
    let report = build(db.conn(), &alias(""), NOW).unwrap();
    assert!(!report.text().to_lowercase().contains("canary"));
    let v = json::parse(report.text()).unwrap();
    let get = |k: &str| v.get(k).unwrap_or_else(|| panic!("필드 {k} 없음"));
    assert_eq!(get("alias").as_str(), Some("pc1"));
    for k in [
        "first_run_ms", "first_sample_ms", "os_build", "im2_median_freed_bytes", "commit_ratio_p90_calm", "disk_free_first_bytes",
        "disk_free_last_bytes", "startup_median_ms",
    ] {
        assert!(get(k).is_null(), "{k} 는 근거가 없으면 null");
    }
    for k in ["vsr_mode", "im1_alerts", "im2_runs", "im4_trusted_devices", "glitch_count", "use_days_14", "optimize_trim_runs", "observed_days_7"] {
        assert_eq!(get(k).as_i64(), Some(0), "{k}");
    }
    assert!(get("sensor_nonnull_ratio").get("gpu_util_percent").is_some_and(Value::is_null), "표본이 없으면 비율은 null");
    assert!(get("alerts_by_day").as_object().is_some_and(|o| o.is_empty()));
    assert!(get("app_version").as_str().is_some(), "시험 DB 의 앱 버전은 모양이 맞다");
    assert_eq!(v.as_object().map(|o| o.len()), Some(fields::names(FIELDS).len()), "근거가 없어도 허용 목록의 모든 필드가 있다");
}

#[test]
fn every_query_is_a_select_and_the_module_has_no_network_calls() {
    // 읽기 전용: 질의 원문 어디에도 쓰기 문이 없다(소스 스캔 — 주석 줄은 건너뛴다)
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/summary");
    for f in ["query.rs", "vocab.rs", "mod.rs", "fields.rs", "store.rs", "alias.rs"] {
        let src = std::fs::read_to_string(dir.join(f)).unwrap();
        let code: String = src.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        let production = code.split("#[cfg(test)]").next().unwrap_or(&code);
        for bad in ["INSERT", "UPDATE ", "DELETE", "DROP ", "ALTER ", "CREATE ", "PRAGMA", "REPLACE INTO"] {
            assert!(!production.contains(bad), "{f} 에 쓰기 문 {bad}");
        }
        for bad in ["TcpStream", "UdpSocket", "std::net", "WinHttp", "reqwest", "Command::new"] {
            assert!(!code.contains(bad), "{f} 에 네트워크·프로세스 코드 {bad}");
        }
    }
    // 쓰기는 저장이 끝난 뒤의 summary_exported 한 행(`save.rs`)뿐이고 그것도 타입 있는 `event_log::write` 로만 한다
    let save = std::fs::read_to_string(dir.join("save.rs")).unwrap();
    let production = save.split("#[cfg(test)]").next().unwrap();
    assert!(production.contains("event_log::write(conn, &rec)") && !production.contains("INSERT"));
}
