//! R7 S7 — CSV 내보내기(F-11.2, 03 `[R7 S7]`): BOM·머리 줄·CRLF·시각 순 병합·행 수, 개인정보 카나리(메모·모드 이름·`subject`·
//! `actor_device_id`·규칙 밖 `detail_json`·어휘 밖 kind), 데이터 폴더 안 거부, 임시 파일 → 이름 바꾸기, 상한·잘림.
//! 시험 DB·저장 폴더는 `%TEMP%\pcdeck-core-tests\…`(끝나면 정리 — R-018).

mod common;

use pcdeck_core::event_log::{self, Actor, EventKind, EventRecord, Level};
use pcdeck_core::history::csv::COLUMNS;
use pcdeck_core::history::export::{self, ExportError, MAX_EVENT_ROWS, MAX_SAMPLE_ROWS};
use pcdeck_core::history::file::temp_path;
use pcdeck_core::history::{Range, Window};
use pcdeck_core::ipc::history::{export_error, export_value};
use pcdeck_core::error::ErrorCode;
use pcdeck_core::json::Value;
use rusqlite::{Connection, params};
use std::path::PathBuf;

const MIN: i64 = 60_000;
const NOW: i64 = 1_763_510_400_000 + 7 * MIN;
const CANARIES: [&str; 6] = ["CANARY-MEMO-7Q", "CANARY-MODE-7Q", "CANARY-SUBJECT", "CANARYDEV", "CANARY-PATH", "카나리"];

fn kst(_ms: i64) -> Option<i32> {
    Some(540)
}

fn out_dir(name: &str) -> PathBuf {
    let d = common::fresh_dir(name);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn sample(conn: &Connection, ts: i64, cpu: Option<f64>) {
    conn.execute(
        "INSERT INTO resource_samples (ts_ms, commit_used_bytes, commit_limit_bytes, avail_phys_bytes, total_phys_bytes, cpu_percent, \
         disk_free_bytes, disk_total_bytes) VALUES (?1, 750, 1000, 4000, 16000, ?2, 9000, 10000)",
        params![ts, cpu],
    )
    .unwrap();
}

fn seed_privacy(conn: &Connection) {
    conn.execute("INSERT INTO widget_notes (body, created_at_ms, updated_at_ms) VALUES ('CANARY-MEMO-7Q 비밀', ?1, ?1)", params![NOW - MIN])
        .unwrap();
    conn.execute(
        "INSERT INTO mode_runs (preset_name, trigger_source, state, started_at_ms) VALUES ('CANARY-MODE-7Q 카나리', 'manual', 'active', ?1)",
        params![NOW - 30 * MIN],
    )
    .unwrap();
    // 규칙대로 쓴 끊김 표시
    let rec = EventRecord::new(EventKind::GlitchMarker, Level::Info, Actor::User, NOW - 10 * MIN)
        .detail("symptom", Value::from("audio"))
        .detail("source", Value::from("hotkey"))
        .subject("device:CANARY-SUBJECT");
    event_log::write(conn, &rec).unwrap();
    // 규칙 밖으로 손으로 넣은 행: 경로·한글 값·표에 없는 키, subject·기기 id 카나리, 어휘 밖 kind
    // (시험 연결에서만 외래 키를 꺼 기기 표 없이 기기 id 카나리를 넣는다)
    conn.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    conn.execute(
        "INSERT INTO event_log (ts_ms, level, kind, actor, actor_device_id, subject, detail_json) \
         VALUES (?1, 'warn', 'glitch_marker', 'user', 'CANARYDEV', 'CANARY-SUBJECT', ?2)",
        params![NOW - 9 * MIN, r#"{"symptom":"C:\\Users\\CANARY-PATH\\a.txt","memo":"카나리","source":"button"}"#],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO event_log (ts_ms, level, kind, actor, detail_json) VALUES (?1, 'info', 'not_a_kind', 'system', '{\"x\":\"CANARY-PATH\"}')",
        params![NOW - 8 * MIN],
    )
    .unwrap();
}

#[test]
fn csv_has_bom_header_crlf_and_merges_rows_by_time_without_private_values() {
    let db = common::open_test_db("history-export-main");
    let c = db.conn();
    let w = Window::ending_at(Range::Day, NOW);
    for i in 0..30 {
        sample(c, NOW - (30 - i) * MIN, if i == 3 { None } else { Some(12.5) });
    }
    sample(c, w.from_ms - MIN, Some(1.0)); // 창 밖
    seed_privacy(c);
    let dir = out_dir("history-export-out");
    let target = dir.join("pcdeck-기록-20261119-24h.csv");
    let got = export::export(c, db.home(), Range::Day, NOW, &target, &kst).unwrap();
    assert_eq!((got.sample_rows, got.event_rows, got.truncated), (30, 2, false), "어휘 밖 kind 행은 뺀다");
    assert_eq!(got.file_name, "pcdeck-기록-20261119-24h.csv", "경로가 아니라 이름만");
    let bytes = std::fs::read(&target).unwrap();
    assert_eq!(&bytes[..3], b"\xEF\xBB\xBF", "UTF-8 BOM");
    let text = String::from_utf8(bytes[3..].to_vec()).unwrap();
    assert!(text.split("\r\n").filter(|l| !l.is_empty()).all(|l| !l.contains('\n')), "모든 줄 끝이 CRLF");
    let lines: Vec<&str> = text.split("\r\n").filter(|l| !l.is_empty()).collect();
    assert_eq!(lines[0], COLUMNS.join(","));
    assert_eq!(lines.len(), 1 + 30 + 2);
    let ts: Vec<i64> = lines[1..].iter().map(|l| l.split(',').nth(1).unwrap().parse().unwrap()).collect();
    assert!(ts.windows(2).all(|p| p[0] <= p[1]), "시각 순");
    let ev: Vec<&&str> = lines.iter().filter(|l| l.starts_with("event,")).collect();
    assert_eq!(ev.len(), 2);
    assert!(ev[0].contains(",glitch_marker,info,user,") && ev[0].contains("\"\"symptom\"\":\"\"audio\"\""), "{}", ev[0]);
    assert!(ev[1].contains(",glitch_marker,warn,user,\"{\"\"source\"\":\"\"button\"\"}\""), "규칙 밖 값·키는 빠지고 허용된 것만: {}", ev[1]);
    let first = lines[1];
    assert!(first.starts_with(&format!("sample,{},", NOW - 30 * MIN)), "{first}");
    assert!(first.contains(",0.75,"), "커밋 비율 = 사용/상한");
    assert!(lines[4].split(',').nth(10).unwrap().is_empty(), "CPU NULL → 빈 칸(0 아님): {}", lines[4]);
    for canary in CANARIES {
        assert!(!text.contains(canary), "카나리 {canary} 가 CSV 에 있다");
    }
    // 현지 시각 = UTC + 9시간(주입)
    assert!(first.contains("T") && first.split(',').nth(3).unwrap().len() == 19, "{first}");
    assert!(temp_path(&target).map(|t| !t.exists()).unwrap(), "임시 파일은 이름이 바뀌어 남지 않는다");
    // 다시 저장(덮어쓰기 — 사용자가 대화상자에서 확인한 경우)
    let again = export::export(c, db.home(), Range::Week, NOW, &target, &kst).unwrap();
    assert_eq!(again.sample_rows, 31);
    // 응답 값에는 경로가 없다
    let v = pcdeck_core::json::to_string(&export_value(Some(&again)));
    assert!(!v.contains('\\') && !v.contains(dir.to_string_lossy().as_ref()), "{v}");
}

#[test]
fn inside_data_folder_and_bad_targets_are_refused_without_files() {
    let db = common::open_test_db("history-export-refuse");
    sample(db.conn(), NOW - MIN, Some(1.0));
    let inside = db.home().root().join("기록.csv");
    let e = export::export(db.conn(), db.home(), Range::Day, NOW, &inside, &kst).unwrap_err();
    assert!(matches!(e, ExportError::InsideDataFolder), "{e:?}");
    assert_eq!(export_error(&e).code, ErrorCode::InvalidRequest);
    assert_eq!(export_error(&e).message_ko, "pcdeck 데이터 폴더 안에는 저장할 수 없습니다");
    assert!(!inside.exists() && !temp_path(&inside).unwrap().exists());
    // 아래 폴더·대소문자만 다른 경로도 안쪽
    std::fs::create_dir_all(db.home().root().join("sub")).unwrap();
    let upper = PathBuf::from(db.home().root().join("sub").join("x.csv").to_string_lossy().to_uppercase());
    assert!(matches!(export::check_target(db.home(), &upper), Err(ExportError::InsideDataFolder)));
    // 상대 경로·없는 폴더
    assert!(matches!(export::check_target(db.home(), std::path::Path::new("x.csv")), Err(ExportError::BadTarget)));
    let missing = out_dir("history-export-missing").join("없는폴더").join("x.csv");
    let e = export::export(db.conn(), db.home(), Range::Day, NOW, &missing, &kst).unwrap_err();
    assert!(matches!(e, ExportError::BadTarget));
    assert_eq!(export_error(&e).message_ko, "파일을 저장하지 못했습니다");
}

/// 쓰다 실패하면 대상은 그대로(쓰다 만 내용이 대상 이름에 나타나지 않는다). 임시 파일 한 개는 남는다(삭제 호출 없음 — 개발 규칙 §12, 보고 대상)
/// — 같은 대상으로 다시 저장하면 그 파일을 비우고 다시 쓴다.
#[test]
fn failed_write_leaves_the_existing_target_untouched() {
    use std::io::Write;
    let dir = out_dir("history-export-fail");
    let target = dir.join("기존.csv");
    std::fs::write(&target, b"old-content").unwrap();
    let r = pcdeck_core::history::file::write_replacing(&target, |out| {
        out.write_all(b"half-written")?;
        Err(std::io::Error::other("디스크 가득 흉내"))
    });
    assert!(r.is_err());
    assert_eq!(std::fs::read(&target).unwrap(), b"old-content", "대상 무변경");
    let temp = temp_path(&target).unwrap();
    assert!(temp.exists(), "실패한 임시 파일은 남는다(고정 이름 하나)");
    // 다시 저장: 같은 임시 파일을 비우고 다시 써서 이름을 바꾼다 — 쌓이지 않는다
    pcdeck_core::history::file::write_replacing(&target, |out| out.write_all(b"new")).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"new");
    assert!(!temp.exists());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "폴더에는 대상 하나뿐");
}

#[test]
fn rows_over_the_caps_keep_the_newest_and_say_truncated() {
    let db = common::open_test_db("history-export-caps");
    let c = db.conn();
    let tx = c.unchecked_transaction().unwrap();
    {
        let mut s = c
            .prepare(
                "INSERT INTO resource_samples (ts_ms, commit_used_bytes, commit_limit_bytes, avail_phys_bytes, total_phys_bytes) \
                 VALUES (?1, 1, 2, 3, 4)",
            )
            .unwrap();
        // 30일 창 안에 상한 + 3 행 (같은 시각 두 행 포함)
        let start = NOW - 29 * 24 * 60 * MIN;
        for i in 0..(MAX_SAMPLE_ROWS + 3) {
            s.execute(params![start + i * 8_000]).unwrap();
        }
        let mut e = c
            .prepare("INSERT INTO event_log (ts_ms, level, kind, actor, detail_json) VALUES (?1, 'info', 'retention_prune', 'system', '{\"deleted_rows\":1}')")
            .unwrap();
        for i in 0..(MAX_EVENT_ROWS + 2) {
            e.execute(params![start + i * 1_000]).unwrap();
        }
    }
    tx.commit().unwrap();
    let w = Window::ending_at(Range::Month, NOW);
    let mut buf: Vec<u8> = Vec::new();
    let (samples, events, truncated) = export::write_csv(c, &w, &|_| None, &mut buf).unwrap();
    assert_eq!((samples, events, truncated), (MAX_SAMPLE_ROWS, MAX_EVENT_ROWS, true));
    let text = String::from_utf8(buf).unwrap();
    let start = NOW - 29 * 24 * 60 * MIN;
    assert!(!text.contains(&format!("\r\nsample,{},", start)), "가장 오래된 표본은 잘린다");
    assert!(text.contains(&format!("\r\nsample,{},", start + (MAX_SAMPLE_ROWS + 2) * 8_000)), "가장 최근 표본은 남는다");
    assert!(!text.contains(&format!("\r\nevent,{},", start)), "가장 오래된 이벤트는 잘린다");
}
