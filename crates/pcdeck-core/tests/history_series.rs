//! R7 S7 — 나의 기록 추이(F-11.1, 03 `[R7 S7]`): 합성 표본을 시험 DB 에 넣고 `history::series::query` 가 만든 칸·기록 없음 구간·모드 구간·
//! 끊김 표시를 본다. 질의 계획(EXPLAIN QUERY PLAN)이 있는 색인을 타는지도 본다. 시험 DB 는 `%TEMP%\pcdeck-core-tests\…`(끝나면 정리).

mod common;

use pcdeck_core::event_log::{self, Actor, EventKind, EventRecord, Level};
use pcdeck_core::history::series::{self, Gap, RUNS_SQL, GLITCH_SQL};
use pcdeck_core::history::{MASKED_MODE_NAME, MAX_RUNS, Metric, Range, Window};
use pcdeck_core::ipc::history::series_value;
use pcdeck_core::json::Value;
use rusqlite::{Connection, params};

const MIN: i64 = 60_000;
/// 시험 "지금" — 5분·1시간·6시간 칸 경계에서 7분 지난 시각(UTC).
const NOW: i64 = 1_763_510_400_000 + 7 * MIN;

/// (ts, 커밋 사용, 커밋 상한, 가용, cpu, 디스크 여유)
fn put(conn: &Connection, ts: i64, used: i64, limit: i64, avail: i64, cpu: Option<f64>, disk: Option<i64>) {
    conn.execute(
        "INSERT INTO resource_samples (ts_ms, commit_used_bytes, commit_limit_bytes, avail_phys_bytes, total_phys_bytes, cpu_percent, \
         disk_free_bytes, disk_total_bytes) VALUES (?1, ?2, ?3, ?4, 17179869184, ?5, ?6, 512000000000)",
        params![ts, used, limit, avail, cpu, disk],
    )
    .unwrap();
}

fn run(conn: &Connection, name: &str, state: &str, start: i64, applied: Option<i64>, reverted: Option<i64>) -> i64 {
    conn.execute(
        "INSERT INTO mode_runs (preset_name, trigger_source, state, started_at_ms, applied_at_ms, reverted_at_ms) VALUES (?1, 'manual', ?2, ?3, ?4, ?5)",
        params![name, state, start, applied, reverted],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn plan(conn: &Connection, sql: &str, n: usize) -> String {
    let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
    let args: Vec<i64> = vec![0; n];
    let rows = stmt.query_map(rusqlite::params_from_iter(args), |r| r.get::<_, String>(3)).unwrap();
    rows.map(Result::unwrap).collect::<Vec<_>>().join(" | ")
}

#[test]
fn buckets_carry_min_avg_max_and_holes_are_gaps_not_zero() {
    let db = common::open_test_db("history-series-buckets");
    let c = db.conn();
    let w = Window::ending_at(Range::Day, NOW);
    let tx = c.unchecked_transaction().unwrap();
    // 24시간 동안 1분마다 — 단, 칸 100~105(30분)는 비우고, 칸 50 은 CPU 를 못 읽음(NULL), 칸 60 은 커밋 상한 0(나눌 수 없음)
    let mut ts = w.from_ms;
    while ts <= NOW {
        let b = (ts - w.from_ms) / (5 * MIN);
        if !(100..106).contains(&b) {
            let cpu = if b == 50 { None } else { Some((ts / MIN % 5) as f64 * 10.0) };
            let limit = if b == 60 { 0 } else { 1000 };
            put(c, ts, 500 + (ts / MIN % 5) * 10, limit, 4_000_000_000, cpu, Some(100_000_000_000 - b));
        }
        ts += MIN;
    }
    tx.commit().unwrap();

    let s = series::query(c, Range::Day, &[], NOW, false).unwrap();
    assert_eq!(s.window, w);
    assert_eq!(s.metrics.iter().map(|m| m.metric).collect::<Vec<_>>(), Metric::ALL.to_vec(), "metric 생략 = 넷 다");
    let commit = &s.metrics[0].points;
    let cpu = &s.metrics[3].points;
    // 칸 0: 1분 간격 5표본, 커밋 = 0.50·0.51·…·0.54 순환 → 최저 0.50 최고 0.54 평균 0.52
    let p0 = commit[0];
    assert_eq!((p0.t_ms, p0.n), (w.from_ms, 5));
    assert!((p0.min - 0.50).abs() < 1e-9 && (p0.max - 0.54).abs() < 1e-9 && (p0.avg - 0.52).abs() < 1e-9, "{p0:?}");
    assert!(!cpu.iter().any(|p| p.t_ms == w.bucket_start(50)), "CPU NULL 칸은 CPU 점 없음(0 이 아님)");
    assert!(commit.iter().any(|p| p.t_ms == w.bucket_start(50)), "같은 칸 커밋은 있다");
    assert!(!commit.iter().any(|p| p.t_ms == w.bucket_start(60)), "상한 0 칸은 커밋 점 없음");
    assert!(!commit.iter().any(|p| (w.bucket_start(100)..w.bucket_start(106)).contains(&p.t_ms)), "빈 칸에 지어낸 점 없음");
    assert_eq!(s.gaps, vec![Gap { from_ms: w.bucket_start(100), to_ms: w.bucket_start(106) }]);
    assert!(s.sample_count > 1400 && s.sample_count < 1441, "{}", s.sample_count);
    assert_eq!((s.total_phys_bytes, s.disk_total_bytes), (Some(17_179_869_184), Some(512_000_000_000)));
    // 한 항목만
    let only = series::query(c, Range::Day, &[Metric::DiskFree], NOW, false).unwrap();
    assert_eq!(only.metrics.len(), 1);
    assert_eq!(only.metrics[0].points[0].min, 100_000_000_000.0);
    // 7일·30일: 같은 표본이 1시간·6시간 칸으로
    let week = series::query(c, Range::Week, &[Metric::Commit], NOW, false).unwrap();
    assert_eq!(week.window.bucket_ms, 3_600_000);
    assert!(week.metrics[0].points.len() <= 25);
    let month = series::query(c, Range::Month, &[Metric::Commit], NOW, false).unwrap();
    assert!(month.metrics[0].points.len() <= 5 && month.metrics[0].points.len() >= 4);
    // 응답 모양: 넷 다 단위와 점, 점의 비율은 반올림
    let v = series_value(&s);
    let ser = v.get("series").unwrap();
    for (k, unit) in [("commit", "ratio"), ("avail_phys", "bytes"), ("disk_free", "bytes"), ("cpu", "percent")] {
        assert_eq!(ser.get(k).unwrap().get("unit").unwrap().as_str(), Some(unit), "{k}");
    }
}

#[test]
fn empty_db_is_one_gap_and_no_points() {
    let db = common::open_test_db("history-series-empty");
    let s = series::query(db.conn(), Range::Week, &[], NOW, false).unwrap();
    assert_eq!(s.sample_count, 0);
    assert!(s.metrics.iter().all(|m| m.points.is_empty()));
    assert_eq!(s.gaps, vec![Gap { from_ms: s.window.from_ms, to_ms: NOW }]);
    assert_eq!((s.total_phys_bytes, s.disk_total_bytes), (None, None));
    assert!(s.runs.is_empty() && s.glitches.is_empty());
}

#[test]
fn mode_runs_become_spans_and_presentation_masks_names() {
    let db = common::open_test_db("history-series-runs");
    let c = db.conn();
    let w = Window::ending_at(Range::Day, NOW);
    let before = run(c, "카나리지난모드", "reverted", w.from_ms - 120 * MIN, Some(w.from_ms - 119 * MIN), Some(w.from_ms - 60 * MIN));
    let across = run(c, "수업", "reverted", w.from_ms - 30 * MIN, Some(w.from_ms - 29 * MIN), Some(w.from_ms + 30 * MIN));
    let done = run(c, "일괄 최적화", "completed", w.from_ms + 100 * MIN, Some(w.from_ms + 101 * MIN), None);
    let live = run(c, "카나리진행모드", "active", NOW - 20 * MIN, Some(NOW - 19 * MIN), None);
    let after = run(c, "미래", "active", w.to_ms + MIN, None, None);
    let s = series::query(c, Range::Day, &[Metric::Commit], NOW, false).unwrap();
    let ids: Vec<i64> = s.runs.iter().map(|r| r.run_id).collect();
    assert_eq!(ids, vec![across, done, live], "창과 겹치는 것만, 시작 순 (지난 {before}·미래 {after} 제외)");
    assert_eq!(s.runs[0].end_ms, Some(w.from_ms + 30 * MIN));
    assert_eq!(s.runs[1].end_ms, Some(w.from_ms + 101 * MIN), "completed = 적용 시각에 끝");
    assert_eq!((s.runs[2].end_ms, s.runs[2].state.as_str()), (None, "active"), "진행 중");
    assert_eq!(s.runs[2].name, "카나리진행모드");
    let masked = series::query(c, Range::Day, &[Metric::Commit], NOW, true).unwrap();
    assert!(masked.runs.iter().all(|r| r.name == MASKED_MODE_NAME), "발표 모드 = 모드 이름 가림");
    let text = pcdeck_core::json::to_string(&series_value(&masked));
    assert!(!text.contains("카나리") && text.contains("\"presentation\":true"), "{text}");
}

#[test]
fn spans_and_glitches_are_bounded() {
    let db = common::open_test_db("history-series-bounds");
    let c = db.conn();
    let tx = c.unchecked_transaction().unwrap();
    for i in 0..(MAX_RUNS as i64 + 5) {
        run(c, "반복", "reverted", NOW - 1000 * MIN + i * MIN, Some(NOW - 1000 * MIN + i * MIN), Some(NOW - 999 * MIN + i * MIN));
    }
    for i in 0..510 {
        let rec = EventRecord::new(EventKind::GlitchMarker, Level::Info, Actor::User, NOW - 600 * MIN + i * MIN)
            .detail("symptom", Value::from("audio"))
            .detail("source", Value::from("button"));
        event_log::write(c, &rec).unwrap();
    }
    tx.commit().unwrap();
    let s = series::query(c, Range::Day, &[Metric::Cpu], NOW, false).unwrap();
    assert_eq!((s.runs.len(), s.runs_truncated), (MAX_RUNS, true));
    assert!(s.runs.windows(2).all(|p| p[0].start_ms <= p[1].start_ms), "시작 순");
    assert_eq!(s.runs.last().unwrap().start_ms, NOW - 1000 * MIN + (MAX_RUNS as i64 + 4) * MIN, "잘라도 최근 것은 남는다");
    assert_eq!((s.glitches.len(), s.glitches_truncated), (500, true));
    assert_eq!(s.glitches[0].symptom, "audio");
}

/// 질의 계획: 표본 묶음·끊김 표시·내보내기 이벤트는 있는 색인을 탄다. `mode_runs` 는 시각 색인이 없어 표를 읽는다(보고 — DDL 은 그대로).
#[test]
fn query_plans_use_existing_indexes() {
    let db = common::open_test_db("history-series-plan");
    let c = db.conn();
    let buckets = plan(c, &series::bucket_sql_text(), 3);
    assert!(buckets.contains("idx_resource_samples_ts"), "{buckets}");
    let glitch = plan(c, GLITCH_SQL, 3);
    assert!(glitch.contains("idx_event_log_kind"), "{glitch}");
    let events = plan(c, &pcdeck_core::history::export::events_sql(), 3);
    assert!(events.contains("idx_event_log_kind"), "{events}");
    let samples = plan(c, &pcdeck_core::history::export::samples_sql(), 4);
    assert!(samples.contains("idx_resource_samples_ts"), "{samples}");
    let runs = plan(c, RUNS_SQL, 3);
    assert!(runs.contains("SCAN mode_runs"), "{runs}");
    println!("PLAN buckets: {buckets}\nPLAN glitch: {glitch}\nPLAN events: {events}\nPLAN samples: {samples}\nPLAN runs: {runs}");
}
