//! R2b 위젯 — 마이그레이션 v2 → v3(03 DDL 원문 대조), 타이머 상태 머신(AC-50 의 코어 쪽), 메모 저장·본문 비노출(AC-51 의 코어 쪽),
//! IF-09 `widgets.*` 해석·응답.

mod common;

use pcdeck_core::db::{Database, isolation, schema};
use pcdeck_core::error::ErrorCode;
use pcdeck_core::ipc::widgets::{WidgetCommand, WidgetPayload, WidgetRequest};
use pcdeck_core::ipc::{AnyRequest, Payload, Request, Response, decode_any};
use pcdeck_core::widgets::handler;
use pcdeck_core::widgets::notes::{self, NoteError};
use pcdeck_core::widgets::timer::{self, MINUTE_MS, TimerError, TimerState};
use rusqlite::Connection;

const T0: i64 = 1_762_400_000_000; // 2025-11-06 근처, 분 경계가 아닌 값이 섞이게 아래에서 더한다

#[path = "common/design_docs.rs"]
mod design_docs;

/// 공개 소스 트리(내부 설계 문서 폴더 없음)에서는 `None` — 문서 대조만 건너뛴다(`common/design_docs.rs`).
fn doc() -> Option<String> {
    design_docs::read("docs/plan/03-features.md")
}

/// 03 §4.3 의 `CREATE TABLE <table> (` … `\n);` 원문.
fn doc_create(d: &str, table: &str) -> String {
    let s = d.find("### 4.3 DDL").unwrap();
    let e = s + d[s..].find("### 4.4").unwrap();
    let sql = &d[s..e];
    let head = format!("CREATE TABLE {table} (");
    let a = sql.find(&head).unwrap_or_else(|| panic!("03 에 {table} 없음"));
    let b = a + sql[a..].find("\n);").unwrap() + 3;
    sql[a..b].to_owned()
}

fn event_log_rows(c: &Connection) -> i64 {
    c.query_row("SELECT count(*) FROM event_log", [], |r| r.get(0)).unwrap()
}

// ---------------- 마이그레이션 ----------------

/// 스키마 v2(R2·R2c 배포본) DB 를 지금 버전(R3 = v4)으로 올린다: 사본이 먼저, 기존 행 보존, v3 의 두 테이블의 저장된
/// CREATE 문 = 03 원문. (R3-T0: 도착 버전을 상수로 — v3 단계를 지나는지가 이 시험의 대상)
#[test]
fn upgrading_v2_db_copies_first_and_adds_widget_tables_verbatim() {
    let home = common::test_home("v2-to-v3");
    std::fs::create_dir_all(home.root()).unwrap();
    {
        let mut c = Connection::open(home.db_path()).unwrap();
        c.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;").unwrap();
        let tx = c.transaction().unwrap();
        for (_, stmts) in schema::R1_TABLES.iter().chain(schema::R2_TABLES.iter()) {
            for s in stmts.iter() {
                tx.execute_batch(s).unwrap();
            }
        }
        tx.execute("INSERT INTO schema_meta (id, schema_version, app_version, migrated_at_ms) VALUES (1, 2, '0.1.0-r2c', 5)", [])
            .unwrap();
        isolation::write_marker(&tx, 5).unwrap();
        tx.execute("INSERT INTO mode_presets (name, kind, created_at_ms, updated_at_ms) VALUES ('녹화', 'record', 7, 7)", [])
            .unwrap();
        tx.commit().unwrap();
    }
    let db = Database::open(&home, "0.1.0-r2b-test", 4_321).unwrap();
    let r = db.report().clone();
    let latest = pcdeck_core::db::migrate::SCHEMA_VERSION;
    assert_eq!((r.from_version, r.to_version, r.created), (2, latest, false));
    let copy_path = r.backup.expect("v2 → 최신은 사본을 먼저 만든다");
    assert!(copy_path.file_name().unwrap().to_string_lossy().starts_with(&format!("pcdeck-v2-before-v{latest}-4321")));
    let copy = Connection::open(&copy_path).unwrap();
    let v: i64 = copy.query_row("SELECT schema_version FROM schema_meta", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 2, "사본은 올리기 전 그대로");
    let in_copy: i64 = copy
        .query_row("SELECT count(*) FROM sqlite_master WHERE name IN ('widget_notes','widget_timers')", [], |r| r.get(0))
        .unwrap();
    assert_eq!(in_copy, 0);

    let d = doc(); // 공개 소스 트리에서는 None — 03 원문 대조만 건너뛰고 나머지 단언은 그대로 돈다
    for table in ["widget_notes", "widget_timers"] {
        let stored: String = db
            .conn()
            .query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name=?1", [table], |r| r.get(0))
            .unwrap();
        // SQLite 는 CREATE 문을 적힌 그대로(주석 포함, 끝 `;` 제외) 저장한다
        if let Some(d) = &d {
            let want = doc_create(d, table);
            assert_eq!(format!("{stored};"), want, "{table}: DB 에 저장된 CREATE 문이 03 원문과 다름");
        }
        let idx: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM sqlite_master WHERE type='index' AND tbl_name=?1 AND sql IS NOT NULL", [table], |r| r.get(0))
            .unwrap();
        assert_eq!(idx, 0, "{table}: 03 에 없는 색인을 만들지 않는다");
    }
    let name: String = db.conn().query_row("SELECT name FROM mode_presets", [], |r| r.get(0)).unwrap();
    assert_eq!(name, "녹화", "기존 행 보존");
    let v: i64 = db.conn().query_row("SELECT schema_version FROM schema_meta", [], |r| r.get(0)).unwrap();
    assert_eq!(v, latest);
    // CHECK 그대로: 어휘 밖 state 거부
    let bad = db.conn().execute(
        "INSERT INTO widget_timers (duration_ms, started_at_ms, ends_at_ms, state) VALUES (1, 1, 2, 'expired')",
        [],
    );
    assert!(bad.is_err(), "state CHECK");
    drop(db);
    let again = Database::open(&home, "0.1.0-r2b-test", 9_999).unwrap();
    assert_eq!((again.report().from_version, again.report().backup.is_none()), (latest, true), "다시 열면 아무것도 안 함");
}

#[test]
fn timer_state_enum_matches_ddl_check() {
    let Some(d) = doc() else { return };
    let d = doc_create(&d, "widget_timers");
    let check = d.split("CHECK (state IN (").nth(1).unwrap().split("))").next().unwrap();
    let doc_states: Vec<&str> = check.split(',').map(|s| s.trim().trim_matches('\'')).collect();
    let code: Vec<&str> = TimerState::ALL.iter().map(|s| s.as_str()).collect();
    assert_eq!(doc_states, code);
}

// ---------------- 타이머 ----------------

#[test]
fn timer_start_pause_resume_cancel() {
    let db = common::open_test_db("timer-sm");
    let c = db.conn();
    assert!(timer::active(c).unwrap().is_none());
    let t = timer::start(c, 25, T0).unwrap();
    assert_eq!((t.state, t.duration_ms, t.started_at_ms, t.ends_at_ms, t.remaining_ms), (TimerState::Running, 25 * MINUTE_MS, T0, T0 + 25 * MINUTE_MS, None));
    assert!(matches!(timer::start(c, 25, T0 + 1), Err(TimerError::AlreadyActive)), "진행 중이면 새로 시작 못 함");
    assert!(matches!(timer::resume(c, T0 + 1), Err(TimerError::NotPaused)));

    // 5분 뒤 일시정지 → 남은 20분 고정
    let p = timer::pause(c, T0 + 5 * MINUTE_MS).unwrap();
    assert_eq!((p.state, p.remaining_ms), (TimerState::Paused, Some(20 * MINUTE_MS)));
    assert_eq!(p.remaining_at(T0 + 60 * MINUTE_MS), 20 * MINUTE_MS, "일시정지 중에는 시간이 흐르지 않는다");
    assert!(matches!(timer::pause(c, T0 + 6 * MINUTE_MS), Err(TimerError::NotRunning)));
    assert!(timer::take_expired(c, T0 + 999 * MINUTE_MS).unwrap().is_empty(), "일시정지 중에는 만료되지 않는다");

    // 1시간 뒤 재개 → 종료 시각 = 재개 시각 + 20분
    let r = timer::resume(c, T0 + 60 * MINUTE_MS).unwrap();
    assert_eq!((r.state, r.ends_at_ms, r.remaining_ms), (TimerState::Running, T0 + 80 * MINUTE_MS, None));
    assert_eq!(r.started_at_ms, T0, "시작 시각은 그대로");

    let x = timer::cancel(c, T0 + 70 * MINUTE_MS).unwrap();
    assert_eq!((x.state, x.remaining_ms), (TimerState::Cancelled, Some(10 * MINUTE_MS)));
    assert!(timer::active(c).unwrap().is_none());
    assert!(timer::take_expired(c, T0 + 999 * MINUTE_MS).unwrap().is_empty(), "취소한 것은 만료 알림이 없다");
    assert!(matches!(timer::cancel(c, T0), Err(TimerError::NoTimer)));
    // 취소 뒤에는 새로 시작할 수 있다
    assert!(timer::start(c, 15, T0 + 71 * MINUTE_MS).is_ok());
    assert!(matches!(timer::start(c, 0, T0), Err(TimerError::InvalidMinutes)));
    assert!(matches!(timer::start(c, 181, T0), Err(TimerError::InvalidMinutes)));
    assert_eq!(event_log_rows(c), 0, "위젯은 event_log 에 쓰지 않는다(§4.5 어휘에 없음)");
}

/// AC-50 코어 쪽: 25분 시작 → (앱 종료) → 12분 뒤 새 연결로 다시 읽음 → 약 13분. 종료 시각이 지나면 만료 한 번, 다시 읽어도 0.
#[test]
fn ac50_restart_continues_by_wall_clock_and_expires_once() {
    let home = common::test_home("ac50-core");
    let t0 = T0 + 17_345; // 분 경계가 아닌 시작
    {
        let db = Database::open(&home, "0.1.0-test", t0).unwrap();
        timer::start(db.conn(), 25, t0).unwrap();
    } // 앱 종료 = 연결 닫힘
    let t1 = t0 + 12 * MINUTE_MS;
    {
        let db = Database::open(&home, "0.1.0-test", t1).unwrap();
        let c = db.conn();
        assert!(timer::take_expired(c, t1).unwrap().is_empty());
        let t = timer::active(c).unwrap().expect("재시작해도 running 행이 남아 있다");
        assert_eq!(t.remaining_at(t1), 13 * MINUTE_MS);
        assert_eq!(t.display_minutes(t1), 13, "막대 '남은 13분'");
        assert_eq!(t.display_minutes(t1 + 1), 13, "13분에서 1ms 지나도 올림으로 13분");
        assert_eq!(t.display_minutes(t1 + MINUTE_MS - 1), 13);
        assert_eq!(t.display_minutes(t1 + MINUTE_MS), 12);
    }
    let t2 = t0 + 25 * MINUTE_MS + 3 * MINUTE_MS; // 종료 3분 뒤 재시작
    {
        let db = Database::open(&home, "0.1.0-test", t2).unwrap();
        let c = db.conn();
        let ex = timer::take_expired(c, t2).unwrap();
        assert_eq!(ex.len(), 1, "종료 시각이 지났으면 만료 알림 한 번");
        assert_eq!((ex[0].state, ex[0].remaining_ms), (TimerState::Done, Some(0)));
        assert!(timer::take_expired(c, t2 + 1).unwrap().is_empty(), "같은 실행 안에서 두 번 오지 않는다");
        assert!(timer::active(c).unwrap().is_none());
    }
    {
        let db = Database::open(&home, "0.1.0-test", t2 + 5_000).unwrap();
        assert!(timer::take_expired(db.conn(), t2 + 5_000).unwrap().is_empty(), "두 번째 재시작에는 0회");
    }
}

#[test]
fn display_change_schedule_is_minute_boundaries_only() {
    let db = common::open_test_db("timer-sched");
    let t = timer::start(db.conn(), 25, T0).unwrap();
    assert_eq!(t.ms_until_display_change(T0), Some(MINUTE_MS), "올림 표시라 '남은 25분'은 1분 뒤에야 24분으로 바뀐다");
    assert_eq!(t.display_minutes(T0), 25);
    assert_eq!(t.display_minutes(T0 + MINUTE_MS - 1), 25);
    assert_eq!(t.display_minutes(T0 + MINUTE_MS), 24);
    assert_eq!(t.ms_until_display_change(T0 + 1_500), Some(MINUTE_MS - 1_500));
    // 마지막 1분: 종료 시각까지
    let last = T0 + 24 * MINUTE_MS + 20_000;
    assert_eq!(t.display_minutes(last), 1);
    assert_eq!(t.ms_until_display_change(last), Some(40_000));
    assert_eq!(t.ms_until_display_change(T0 + 26 * MINUTE_MS), Some(1), "지났으면 바로");
    let p = timer::pause(db.conn(), T0 + 1_000).unwrap();
    assert_eq!(p.ms_until_display_change(T0 + 2_000), None, "일시정지 중에는 다시 그릴 일이 없다");
}

#[test]
fn clock_going_backwards_never_shows_more_than_duration() {
    let db = common::open_test_db("timer-clock");
    let t = timer::start(db.conn(), 25, T0).unwrap();
    assert_eq!(t.remaining_at(T0 - 60 * MINUTE_MS), 25 * MINUTE_MS, "시계가 1시간 뒤로 가도 25분 위로 올라가지 않는다");
    assert_eq!(t.display_minutes(T0 - 60 * MINUTE_MS), 25);
    assert!(!t.is_due(T0 - 1));
}

#[test]
fn handler_closes_due_timer_before_pause_and_reports_it() {
    let db = common::open_test_db("timer-handler");
    let c = db.conn();
    let h = handler::handle(c, &WidgetCommand::TimerStart { minutes: 15 }, T0);
    assert!(h.expired.is_empty());
    let Ok(WidgetPayload::Timer { timer: Some(t), .. }) = &h.result else { panic!("{:?}", h.result) };
    assert_eq!(t.state, TimerState::Running);
    // 종료 시각이 지난 뒤 [일시정지] → 먼저 마감되어 알림 대상으로 넘어오고, 일시정지는 "진행 중 없음"
    let h = handler::handle(c, &WidgetCommand::TimerPause, T0 + 16 * MINUTE_MS);
    assert_eq!(h.expired.len(), 1);
    assert_eq!(h.result.unwrap_err().code, ErrorCode::InvalidRequest);
    let h = handler::handle(c, &WidgetCommand::TimerGet, T0 + 17 * MINUTE_MS);
    assert!(h.expired.is_empty(), "한 번만");
    assert!(matches!(h.result, Ok(WidgetPayload::Timer { timer: None, .. })));
    // 취소 응답 = 진행 중 없음
    handler::handle(c, &WidgetCommand::TimerStart { minutes: 25 }, T0 + 20 * MINUTE_MS);
    let h = handler::handle(c, &WidgetCommand::TimerCancel, T0 + 21 * MINUTE_MS);
    assert!(matches!(h.result, Ok(WidgetPayload::Timer { timer: None, .. })));
    // 응답 JSON 모양
    handler::handle(c, &WidgetCommand::TimerStart { minutes: 25 }, T0 + 30 * MINUTE_MS);
    let h = handler::handle(c, &WidgetCommand::TimerGet, T0 + 42 * MINUTE_MS);
    let json = Response::ok(3, Payload::Widget(h.result.unwrap())).to_json();
    assert!(json.contains(&format!("\"remaining_ms\":{}", 13 * MINUTE_MS)), "{json}");
    assert!(json.contains("\"state\":\"running\""), "{json}");
}

// ---------------- 메모 ----------------

#[test]
fn notes_save_list_and_reject() {
    let db = common::open_test_db("notes");
    let c = db.conn();
    let a = notes::save(c, "  장보기\t우유  ", T0).unwrap();
    assert_eq!(a.body, "장보기 우유");
    let b = notes::save(c, "둘째\r\n줄", T0 + 1).unwrap();
    assert_eq!(b.body, "둘째  줄");
    let list = notes::list(c, 10).unwrap();
    assert_eq!(list.iter().map(|n| n.body.as_str()).collect::<Vec<_>>(), ["둘째  줄", "장보기 우유"], "최근 것부터");
    assert_eq!(notes::latest(c).unwrap().unwrap().id, b.id);
    assert!(matches!(notes::save(c, "   \n ", T0), Err(NoteError::Empty)));
    assert!(matches!(notes::save(c, &"가".repeat(notes::MAX_CHARS + 1), T0), Err(NoteError::TooLong)));
    assert!(notes::save(c, &"가".repeat(notes::MAX_CHARS), T0).is_ok(), "한도까지는 된다(바이트가 아니라 글자)");
    assert_eq!(event_log_rows(c), 0, "메모는 event_log 에 쓰지 않는다");
}

/// AC-51 코어 쪽: 카나리 본문이 `widget_notes` 에만 있고, Debug 기록·저장 응답·개요·진단 응답에는 없다.
#[test]
fn ac51_note_body_stays_out_of_debug_and_non_list_responses() {
    let db = common::open_test_db("notes-canary");
    let c = db.conn();
    let canary = "CANARY-노트-7f3a9c2e";
    let h = handler::handle(c, &WidgetCommand::NotesSave { body: canary.to_owned() }, T0);
    let p = h.result.unwrap();
    let saved_json = Response::ok(1, Payload::Widget(p.clone())).to_json();
    assert!(!saved_json.contains(canary), "저장 응답은 본문을 되돌려 보내지 않는다: {saved_json}");
    assert!(saved_json.contains("\"chars\":18"), "{saved_json}");
    assert!(!format!("{p:?}").contains(canary));
    assert!(!format!("{:?}", WidgetCommand::NotesSave { body: canary.to_owned() }).contains(canary));
    let list = handler::handle(c, &WidgetCommand::NotesList { limit: 5 }, T0).result.unwrap();
    assert!(!format!("{list:?}").contains(canary), "목록의 Debug 도 본문 없음");
    assert!(format!("{list:?}").contains("body_chars: 18"));
    assert!(Response::ok(2, Payload::Widget(list)).to_json().contains(canary), "본문이 나가는 길은 notes.list 응답 하나");
    let in_db: i64 = c.query_row("SELECT count(*) FROM widget_notes WHERE body = ?1", [canary], |r| r.get(0)).unwrap();
    assert_eq!(in_db, 1);
    // 다른 테이블 어디에도 없다 (모든 TEXT 칸 훑기)
    let mut stmt = c.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND name <> 'widget_notes'").unwrap();
    let tables: Vec<String> = stmt.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    for t in tables {
        let mut cols = c.prepare(&format!("SELECT name FROM pragma_table_info('{t}')")).unwrap();
        let names: Vec<String> = cols.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        for col in names {
            let n: i64 = c
                .query_row(&format!("SELECT count(*) FROM \"{t}\" WHERE CAST(\"{col}\" AS TEXT) LIKE '%' || ?1 || '%'"), [canary], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 0, "{t}.{col} 에 카나리");
        }
    }
    // 개요 응답(막대가 구독하는 값)에는 메모 칸 자체가 없다
    let o = pcdeck_core::model::Overview {
        ts_ms: T0,
        commit_used_bytes: 1,
        commit_limit_bytes: 2,
        avail_phys_min_5min_bytes: None,
        disk_free_bytes: None,
        disk_total_bytes: None,
        open_alert_count: 0,
    };
    let ov = Response::ok(9, Payload::Overview(o)).to_json();
    assert!(!ov.contains(canary) && !ov.contains("note"), "{ov}");
}

#[test]
fn warning_text_is_03_verbatim() {
    let Some(d) = doc() else { return };
    let line = d.lines().find(|l| l.starts_with("- **F-10.2**")).expect("F-10.2 줄");
    assert!(line.contains(&format!("\"{}\"", notes::WARNING_KO)), "F-10.2 원문 문구와 다름");
}

// ---------------- IF-09 해석 ----------------

#[test]
fn widget_requests_decode_and_reject() {
    let req = |cmd: &str, args: &str| format!(r#"{{"v":1,"id":4,"cmd":"{cmd}","args":{args}}}"#);
    assert_eq!(WidgetRequest::decode(&req("widgets.timer.start", "{}")).unwrap().command, WidgetCommand::TimerStart { minutes: 25 }, "기본 25분");
    assert_eq!(WidgetRequest::decode(&req("widgets.timer.start", r#"{"minutes":50}"#)).unwrap().command, WidgetCommand::TimerStart { minutes: 50 });
    for bad in [r#"{"minutes":0}"#, r#"{"minutes":181}"#, r#"{"minutes":"25"}"#, r#"{"x":1}"#] {
        let e = WidgetRequest::decode(&req("widgets.timer.start", bad)).unwrap_err();
        assert_eq!((e.id, e.error.code), (Some(4), ErrorCode::InvalidRequest), "{bad}");
    }
    for name in WidgetCommand::NAMES {
        let args = if name == "widgets.notes.save" { r#"{"body":"x"}"# } else { "{}" };
        assert_eq!(WidgetRequest::decode(&req(name, args)).unwrap().command.name(), name);
    }
    assert_eq!(WidgetRequest::decode(&req("widgets.notes.save", "{}")).unwrap_err().error.code, ErrorCode::InvalidRequest);
    assert_eq!(WidgetRequest::decode(&req("widgets.notes.list", r#"{"limit":51}"#)).unwrap_err().error.code, ErrorCode::InvalidRequest);
    assert_eq!(WidgetRequest::decode(&req("widgets.media.list", "{}")).unwrap_err().error.code, ErrorCode::UnsupportedType, "음악은 R7");
    assert_eq!(WidgetRequest::decode(&req("overview.get", "{}")).unwrap_err().error.code, ErrorCode::UnsupportedType);
    // 대시보드 다리(R1 + modes)와 R1 해석기는 위젯 명령을 모른다 — 대시보드에서 메모를 읽을 길이 없다
    for name in WidgetCommand::NAMES {
        let text = req(name, "{}");
        assert_eq!(Request::decode(&text).unwrap_err().error.code, ErrorCode::UnsupportedType, "{name}");
        assert!(!matches!(decode_any(&text), Ok(AnyRequest::Core(_)) | Ok(AnyRequest::Mode(_))), "{name}");
    }
}

/// 위젯 조회 두 개의 질의 계획 (색인 없음 — 03 원문. 기본 키 정렬·작은 표 훑기).
#[test]
fn widget_query_plans() {
    let db = common::open_test_db("widgets-plan");
    let plan = |sql: &str| -> String {
        let mut stmt = db.conn().prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let rows: Vec<String> = stmt.query_map([], |r| r.get::<_, String>(3)).unwrap().map(Result::unwrap).collect();
        rows.join(" / ")
    };
    let p1 = plan("SELECT id FROM widget_timers WHERE state IN ('running', 'paused') ORDER BY id DESC LIMIT 1");
    let p2 = plan("SELECT id, body FROM widget_notes ORDER BY id DESC LIMIT 1");
    println!("PLAN timer::active: {p1}");
    println!("PLAN notes::latest: {p2}");
    assert!(!p1.contains("TEMP B-TREE") && !p2.contains("TEMP B-TREE"), "정렬은 기본 키 순서로 — 임시 정렬 없음: {p1} | {p2}");
}
