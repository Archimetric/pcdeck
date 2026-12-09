//! 자원 수집기(R1-T2) 실제 PC 통합 시험 — AC-02(5분 최소)·AC-30·AC-49·F-01.2 신호·IF-08 ack.
//!
//! 모든 DB 는 `%TEMP%\pcdeck-core-tests\` 아래 시험 홈에서만 열린다(RG5). 이 파일은 실제 PC 의 성능
//! 카운터·프로세스 목록을 읽는다 — 값 범위는 합리성만 검사하고 구체 값은 `--nocapture` 로 보고한다.

mod common;

use pcdeck_core::collector::pdh::{CAPABILITIES, CAP_GPU_UTIL, CAP_PAGE_INPUT, PdhPaths};
use pcdeck_core::collector::{CollectorOptions, Sampler, spawn};
use pcdeck_core::db::{Database, samples};
use pcdeck_core::model::{ResourceSample, UNREADABLE_EXE};
use pcdeck_core::settings::defs::CONSUMER_COLLECTOR;
use pcdeck_core::settings::store::{self, ApplyState};
use rusqlite::Connection;
use std::sync::Arc;

use std::time::{Duration, Instant};

fn wait_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    cond()
}

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn fast_opts() -> CollectorOptions {
    CollectorOptions {
        bar_interval: Duration::from_millis(100),
        self_interval: Duration::from_secs(3600),
        sample_interval_override: Some(Duration::from_millis(300)),
        ..CollectorOptions::default()
    }
}

#[test]
fn one_collection_fills_every_field_with_reasonable_values() {
    let mut sampler = Sampler::new(&PdhPaths::default());
    std::thread::sleep(Duration::from_millis(1200));
    let tick = sampler.tick();
    let full = sampler.full_sample(&tick).expect("표본");
    let s = &full.sample;
    let gib = |b: i64| b as f64 / (1u64 << 30) as f64;

    // 메모리
    assert!(s.commit_used_bytes > 0 && s.commit_limit_bytes >= s.commit_used_bytes / 2);
    let ratio = s.commit_ratio().expect("커밋 비율");
    assert!((0.0..=1.5).contains(&ratio), "{ratio}");
    assert!(s.avail_phys_bytes > 0 && s.avail_phys_bytes <= s.total_phys_bytes);
    // 디스크
    let (free, total) = (s.disk_free_bytes.expect("디스크 여유"), s.disk_total_bytes.expect("디스크 전체"));
    assert!(total > 0 && free >= 0 && free <= total);
    // CPU (틱 구간)
    let cpu = s.cpu_percent.expect("CPU");
    assert!((0.0..=100.0).contains(&cpu), "{cpu}");
    assert!(s.on_battery.is_some() || full.process_error.is_none());
    assert_eq!(s.active_run_id, None);
    assert_eq!(s.pagefile_used_bytes, None);

    // 프로세스
    let procs = full.processes.as_ref().expect("프로세스 묶음");
    assert!(procs.groups.len() > 10);
    assert!(procs.unreadable_count > 0, "시스템 프로세스는 읽을 수 없다");
    let top = procs.top_by_commit(5);
    assert_eq!(top.len(), 5);
    let all: i64 = procs.groups.iter().map(|g| g.process_count).sum::<i64>() + procs.unreadable_count;
    let pct_unreadable = procs.unreadable_count as f64 * 100.0 / all as f64;

    // 5종: 값이 있으면 합리적 범위, 없으면 능력 상태가 실패를 말한다
    let caps = &full.capabilities;
    assert_eq!(caps.len(), CAPABILITIES.len());
    let mut empty_reasons = Vec::new();
    for (cap, present) in [
        (CAPABILITIES[0], s.page_input_per_sec.is_some()),
        (CAPABILITIES[1], s.disk_queue_length.is_some()),
        (CAPABILITIES[2], s.gpu_util_percent.is_some()),
        (CAPABILITIES[3], s.net_recv_bytes_per_sec.is_some()),
        (CAPABILITIES[4], s.net_sent_bytes_per_sec.is_some()),
    ] {
        let status = caps.iter().find(|c| c.capability == cap).expect("능력 상태");
        assert_eq!(present, status.result.as_str() == "ok", "{cap}: 값과 상태가 어긋남");
        if !present {
            empty_reasons.push(format!("{cap}={} code={:?}", status.result.as_str(), status.code));
        }
    }
    assert!(s.page_input_per_sec.is_some(), "메모리 카운터는 읽혀야 한다: {empty_reasons:?}");
    assert!(s.page_input_per_sec.unwrap_or(0.0) >= 0.0);
    if let Some(g) = s.gpu_util_percent {
        assert!((0.0..=100.0).contains(&g), "{g}");
    }
    if let Some(q) = s.disk_queue_length {
        assert!((0.0..1000.0).contains(&q), "{q}");
    }
    for n in [s.net_recv_bytes_per_sec, s.net_sent_bytes_per_sec].into_iter().flatten() {
        assert!(n >= 0);
    }

    eprintln!(
        "[보고] 커밋 {:.1}% (사용 {:.2} GiB / 한도 {:.2} GiB), 가용 {:.2} GiB / 전체 {:.2} GiB",
        ratio * 100.0,
        gib(s.commit_used_bytes),
        gib(s.commit_limit_bytes),
        gib(s.avail_phys_bytes),
        gib(s.total_phys_bytes)
    );
    eprintln!("[보고] 디스크 여유 {:.1} GiB / {:.1} GiB, CPU {:.1}%, 배터리 {:?}", gib(free), gib(total), cpu, s.on_battery);
    eprintln!(
        "[보고] E1 5종: page_in={:?} disk_q={:?} gpu={:?} net_rx={:?} net_tx={:?}; 비어 있는 것: {:?}",
        s.page_input_per_sec, s.disk_queue_length, s.gpu_util_percent, s.net_recv_bytes_per_sec, s.net_sent_bytes_per_sec, empty_reasons
    );
    eprintln!(
        "[보고] 프로세스 묶음 {}개 (읽을 수 있는 {}개), 읽을 수 없음 {}개 ({:.0}%), 틱 {} µs, 표본 {} µs",
        procs.groups.len(),
        all - procs.unreadable_count,
        procs.unreadable_count,
        pct_unreadable,
        tick.micros,
        full.micros
    );
    for g in top {
        eprintln!("[보고]   상위: {} x{} 커밋 {:.0} MiB", g.exe_name, g.process_count, g.commit_bytes.unwrap_or(0) as f64 / 1_048_576.0);
    }
}

#[test]
fn collected_rows_land_in_db_and_unreadable_row_is_written() {
    let mut db = common::open_test_db("collector-db");
    let mut sampler = Sampler::new(&PdhPaths::default());
    std::thread::sleep(Duration::from_millis(600));
    let tick = sampler.tick();
    let full = sampler.full_sample(&tick).expect("표본");
    let tx = db.conn_mut().transaction().unwrap();
    let id = samples::insert_resource_sample(&tx, &full.sample).unwrap();
    let rows = samples::insert_process_snapshot(&tx, full.processes.as_ref().unwrap(), Some(id)).unwrap();
    tx.commit().unwrap();
    assert!(rows > 10);
    let conn = db.conn();
    assert_eq!(count(conn, "SELECT COUNT(*) FROM resource_samples"), 1);
    assert_eq!(count(conn, &format!("SELECT COUNT(*) FROM process_snapshots WHERE sample_id = {id}")), rows as i64);
    let unreadable: (i64, Option<i64>) = conn
        .query_row("SELECT process_count, commit_bytes FROM process_snapshots WHERE exe_name = ?1", [UNREADABLE_EXE], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert!(unreadable.0 > 0);
    assert_eq!(unreadable.1, None, "읽을 수 없는 행의 커밋은 NULL");
}

/// AC-49: 성능 카운터를 읽을 수 없게 만든 환경(잘못된 카운터 경로 주입) -> 해당 컬럼 NULL(0 아님) +
/// capability_probe. 정상 환경에서는 5종 컬럼에 값이 있다. 표본 10건.
#[test]
fn ac49_broken_counters_are_null_with_capability_probe_and_healthy_ones_still_fill() {
    let home = common::test_home("ac49-broken");
    let db_run = Database::open(&home, "t", 1_000).unwrap();
    let db_read = Database::open(&home, "t", 1_000).unwrap();
    let mut paths = PdhPaths::default();
    paths.page_input = r"\NoSuchObject\No Such Counter".to_owned();
    paths.gpu_util = r"\NoSuchGpuObject(*)\Nope".to_owned();
    let opts = CollectorOptions { pdh_paths: paths, ..fast_opts() };
    let handle = spawn(db_run, opts, None).expect("spawn");
    assert!(wait_until(Duration::from_secs(60), || handle.stats().samples_written >= 10), "표본 10건: {:?}", handle.stats());
    handle.stop();

    let conn = db_read.conn();
    let n = count(conn, "SELECT COUNT(*) FROM resource_samples");
    assert!(n >= 10);
    // 깨뜨린 두 컬럼: 전부 NULL, 0 이 하나도 없다
    assert_eq!(count(conn, "SELECT COUNT(*) FROM resource_samples WHERE page_input_per_sec IS NOT NULL"), 0);
    assert_eq!(count(conn, "SELECT COUNT(*) FROM resource_samples WHERE gpu_util_percent IS NOT NULL"), 0);
    // capability_probe: 깨뜨린 능력마다 warn 이벤트가 (바뀐 때 한 번) 남는다
    for cap in [CAP_PAGE_INPUT, CAP_GPU_UTIL] {
        let k = count(
            conn,
            &format!("SELECT COUNT(*) FROM event_log WHERE kind = 'capability_probe' AND level = 'warn' AND detail_json LIKE '%\"{cap}\"%' AND detail_json LIKE '%unavailable%'"),
        );
        assert_eq!(k, 1, "{cap}: 이벤트가 정확히 1건(표본마다 쌓이지 않음)");
    }
    // 멀쩡한 컬럼은 계속 채워진다 (디스크 큐·네트워크는 이 PC 에서 읽힌다는 S-10 결과)
    assert!(count(conn, "SELECT COUNT(*) FROM resource_samples WHERE net_recv_bytes_per_sec IS NOT NULL") > 0);
    // 표본 행에 커밋·가용 메모리는 NOT NULL 로 항상 있다
    assert_eq!(count(conn, "SELECT COUNT(*) FROM resource_samples WHERE commit_used_bytes IS NULL OR avail_phys_bytes IS NULL"), 0);
}

#[test]
fn ac49_healthy_environment_fills_the_five_columns() {
    let home = common::test_home("ac49-healthy");
    let db_run = Database::open(&home, "t", 1_000).unwrap();
    let db_read = Database::open(&home, "t", 1_000).unwrap();
    let handle = spawn(db_run, fast_opts(), None).expect("spawn");
    assert!(wait_until(Duration::from_secs(60), || handle.stats().samples_written >= 10), "표본 10건: {:?}", handle.stats());
    let caps = handle.capabilities();
    let stats = handle.stats();
    handle.stop();

    let conn = db_read.conn();
    // 첫 표본 이후부터는 5종이 채워진다 (이 PC 에서 못 읽는 것이 있으면 그 이유가 능력 상태에 남아야 한다)
    for (col, cap) in [
        ("page_input_per_sec", CAPABILITIES[0]),
        ("disk_queue_length", CAPABILITIES[1]),
        ("gpu_util_percent", CAPABILITIES[2]),
        ("net_recv_bytes_per_sec", CAPABILITIES[3]),
        ("net_sent_bytes_per_sec", CAPABILITIES[4]),
    ] {
        let filled = count(conn, &format!("SELECT COUNT(*) FROM resource_samples WHERE {col} IS NOT NULL"));
        let status = caps.iter().find(|c| c.capability == cap).expect("능력");
        eprintln!("[보고] {col}: {filled}/10+ 채워짐, 능력 {} code {:?}", status.result.as_str(), status.code);
        if status.result.as_str() == "ok" {
            assert!(filled >= 8, "{col}: {filled}"); // 첫 표본 정도는 비어도 된다
        } else {
            assert_eq!(filled, 0, "{col}: 능력이 실패인데 값이 있다");
        }
    }
    // 정상 환경은 능력 이벤트가 "ok" info 로 처음 한 번씩만
    let ok_events = count(conn, "SELECT COUNT(*) FROM event_log WHERE kind = 'capability_probe' AND level = 'info'");
    let warn_events = count(conn, "SELECT COUNT(*) FROM event_log WHERE kind = 'capability_probe' AND level = 'warn'");
    assert!(ok_events + warn_events >= 5 && ok_events + warn_events <= 12, "{ok_events}+{warn_events}");
    assert_eq!(stats.write_failures, 0);
    assert_eq!(stats.read_failures, 0);
    // 막대용 개요는 5초 틱 구조상 표본 전에 이미 있다
    assert!(count(conn, "SELECT COUNT(*) FROM process_snapshots") > 100);
}

/// AC-30: 상주 중 짧은 간격 주입 -> `app_self_samples` 에 주기마다 행이 쌓이고 자식 합산 값이 있다.
#[test]
fn ac30_self_samples_accumulate_with_child_sum() {
    let home = common::test_home("ac30");
    let db_run = Database::open(&home, "t", 1_000).unwrap();
    let db_read = Database::open(&home, "t", 1_000).unwrap();
    let opts = CollectorOptions {
        self_interval: Duration::from_millis(400),
        sample_interval_override: Some(Duration::from_secs(3600)),
        bar_interval: Duration::from_millis(100),
        app_version: "0.0.0-ac30".to_owned(),
        ..CollectorOptions::default()
    };
    // 이 시험 프로세스의 자식: 스스로 끝나는 ping (강제 종료 호출 없이 wait)
    let mut child = std::process::Command::new("ping")
        .args(["-n", "9", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("자식 프로세스");
    let handle = spawn(db_run, opts, None).expect("spawn");
    handle.set_dashboard_open(true);
    assert!(wait_until(Duration::from_secs(30), || handle.stats().self_samples_written >= 5), "{:?}", handle.stats());
    let latest = handle.latest_self_sample().expect("최근 자기 표본");
    handle.stop();
    let _ = child.wait();

    let conn = db_read.conn();
    let n = count(conn, "SELECT COUNT(*) FROM app_self_samples");
    assert!(n >= 5, "{n}");
    assert_eq!(count(conn, "SELECT COUNT(*) FROM app_self_samples WHERE total_private_bytes != core_private_bytes + child_private_bytes"), 0);
    assert!(count(conn, "SELECT COUNT(*) FROM app_self_samples WHERE child_private_bytes > 0") >= 3, "자식(ping) 합산 값이 들어 있어야 한다");
    assert!(count(conn, "SELECT COUNT(*) FROM app_self_samples WHERE private_working_set_bytes IS NOT NULL AND private_working_set_bytes > 0") >= 3);
    assert_eq!(count(conn, "SELECT COUNT(*) FROM app_self_samples WHERE app_version != '0.0.0-ac30'"), 0);
    // dashboard_open 신호가 반영된다 (첫 틱 직후 설정)
    assert!(count(conn, "SELECT COUNT(*) FROM app_self_samples WHERE dashboard_open = 1") >= 1);
    // 간격: 행 사이 시간이 주입 간격(400ms) 근처 — 너무 촘촘하거나(<250ms) 한참 비지 않았다
    let mut stmt = conn.prepare("SELECT ts_ms FROM app_self_samples ORDER BY ts_ms").unwrap();
    let ts: Vec<i64> = stmt.query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
    let gaps: Vec<i64> = ts.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(gaps.iter().all(|g| (250..2000).contains(g)), "{gaps:?}");
    eprintln!(
        "[보고] AC-30: 행 {n}개, 마지막 코어 {:.1} MiB + 자식 {:.1} MiB, Private WS {:?} MiB, CPU {:?}, 핸들 {:?}, 간격 {:?} ms",
        latest.core_private_bytes as f64 / 1_048_576.0,
        latest.child_private_bytes as f64 / 1_048_576.0,
        latest.private_working_set_bytes.map(|b| b as f64 / 1_048_576.0),
        latest.cpu_percent,
        latest.handle_count,
        gaps
    );
}

/// 최근 5분 가용 메모리 최소 (F-01.4, AC-02 의 패널 값) — 기록된 표본의 최소와 지금 값 중 작은 쪽, 5분 밖은 무시.
#[test]
fn overview_avail_min_uses_only_last_five_minutes_of_recorded_samples() {
    let home = common::test_home("avail-min");
    let db_run = Database::open(&home, "t", 1_000).unwrap();
    let now = pcdeck_core::now_ms();
    let mk = |ts_ms: i64, avail: i64| ResourceSample {
        ts_ms,
        commit_used_bytes: 1,
        commit_limit_bytes: 2,
        avail_phys_bytes: avail,
        total_phys_bytes: 1 << 40,
        pagefile_used_bytes: None,
        cpu_percent: None,
        disk_free_bytes: None,
        disk_total_bytes: None,
        on_battery: None,
        active_run_id: None,
        page_input_per_sec: None,
        disk_queue_length: None,
        gpu_util_percent: None,
        net_recv_bytes_per_sec: None,
        net_sent_bytes_per_sec: None,
    };
    samples::insert_resource_sample(db_run.conn(), &mk(now - 10 * 60_000, 7)).unwrap(); // 5분 밖 — 무시
    samples::insert_resource_sample(db_run.conn(), &mk(now - 60_000, 700_000_000)).unwrap(); // 5분 안
    samples::insert_resource_sample(db_run.conn(), &mk(now - 30_000, 900_000_000)).unwrap();
    let handle = spawn(db_run, fast_opts(), None).expect("spawn");
    assert!(wait_until(Duration::from_secs(10), || handle.latest_overview().is_some()));
    let o = handle.latest_overview().unwrap();
    handle.stop();
    // 실제 가용 메모리가 0.7GB 보다 크면 기록값(0.7GB)이, 작으면 지금 값이 최소다. 5분 밖의 7 바이트는 쓰이지 않는다.
    let min = o.avail_phys_min_5min_bytes.expect("최소 값");
    assert!(min > 7 && min <= 700_000_000, "{min}");
}

/// F-01.2 (R1-T4 정리): 수집기는 틱마다 `Overview` 만 싱크에 넘기고, 다시 그릴지는 화면 쪽이
/// `BarView` + `RedrawGate` 로 정한다. 같은 표시 값이면 화면 게이트가 막는다 — 싱크 호출(틱마다)보다
/// 다시 그리기가 훨씬 적다. `latest_overview` 는 마지막으로 넘긴 값과 같다.
#[test]
fn sink_gets_every_tick_overview_and_ui_gate_redraws_only_on_change() {
    use pcdeck_core::model::{BarView, Overview, RedrawGate};
    let home = common::test_home("redraw");
    let db_run = Database::open(&home, "t", 1_000).unwrap();
    let got: Arc<std::sync::Mutex<Vec<Overview>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
    let g = Arc::clone(&got);
    let sink: pcdeck_core::collector::Sink = Box::new(move |o: Overview| {
        assert!(o.commit_limit_bytes > 0);
        g.lock().unwrap().push(o);
    });
    let opts = CollectorOptions { sample_interval_override: Some(Duration::from_secs(3600)), ..fast_opts() };
    let handle = spawn(db_run, opts, Some(sink)).expect("spawn");
    assert!(wait_until(Duration::from_secs(10), || handle.stats().ticks >= 25), "{:?}", handle.stats());
    handle.set_open_alert_count(2);
    assert!(wait_until(Duration::from_secs(5), || got.lock().unwrap().last().is_some_and(|o| o.open_alert_count == 2)));
    let latest = handle.latest_overview().expect("개요");
    handle.stop();
    let list = got.lock().unwrap().clone();
    assert_eq!(list.last(), Some(&latest), "latest_overview = 마지막으로 넘긴 값");
    let stats_signals = list.len() as u64;
    assert!(stats_signals >= 25, "틱마다 신호: {stats_signals}");

    let mut gate = RedrawGate::new();
    let redraws = list.iter().filter(|o| gate.offer(BarView::from_overview(o, false, false))).count() as u64;
    assert!(redraws >= 1, "처음 값은 반드시 그린다");
    assert!(redraws * 3 <= stats_signals, "다시 그리기 {redraws}회 vs 신호 {stats_signals} — 값이 같으면 그리지 않아야 한다");
}

/// R1-T2 CTO 결정 ①: 실제 PC 의 표본 1회 = `process_snapshots` 행 ≤ 22 (상위 20 + 나머지 1 + 읽을 수 없음 1),
/// 줄이기 전과 프로세스 수·커밋 합계가 같다.
#[test]
fn real_snapshot_rows_capped_and_totals_preserved() {
    use pcdeck_core::model::{OTHERS_EXE, SNAPSHOT_DB_TOP};
    let mut db = common::open_test_db("snap-cap");
    let mut sampler = Sampler::new(&PdhPaths::default());
    std::thread::sleep(Duration::from_millis(300));
    let tick = sampler.tick();
    let full = sampler.full_sample(&tick).expect("표본");
    let snap = full.processes.as_ref().expect("프로세스 묶음");
    let all_count: i64 = snap.groups.iter().map(|g| g.process_count).sum::<i64>() + snap.unreadable_count;
    let all_commit: i64 = snap.groups.iter().filter_map(|g| g.commit_bytes).sum();
    let tx = db.conn_mut().transaction().unwrap();
    let id = samples::insert_resource_sample(&tx, &full.sample).unwrap();
    let rows = samples::insert_process_snapshot(&tx, snap, Some(id)).unwrap();
    tx.commit().unwrap();
    let conn = db.conn();
    let n = count(conn, &format!("SELECT COUNT(*) FROM process_snapshots WHERE sample_id = {id}"));
    assert_eq!(n, rows as i64);
    assert!(n <= (SNAPSHOT_DB_TOP + 2) as i64, "행 {n}");
    assert_eq!(count(conn, &format!("SELECT SUM(process_count) FROM process_snapshots WHERE sample_id = {id}")), all_count);
    assert_eq!(count(conn, &format!("SELECT COALESCE(SUM(commit_bytes), 0) FROM process_snapshots WHERE sample_id = {id}")), all_commit);
    if snap.groups.len() > SNAPSHOT_DB_TOP {
        assert_eq!(count(conn, &format!("SELECT COUNT(*) FROM process_snapshots WHERE sample_id = {id} AND exe_name = '{OTHERS_EXE}'")), 1);
    }
    println!("묶음 {} -> 행 {n}, 프로세스 {all_count}, 커밋 합 {all_commit}", snap.groups.len());
}

/// IF-08: 설정 저장 -> 적용 대기 -> 수집기가 다시 읽고 ack -> 적용됨. 표본 간격이 새 값으로 바뀐다.
#[test]
fn setting_change_is_acked_by_collector() {
    let home = common::test_home("ack");
    let db_run = Database::open(&home, "t", 1_000).unwrap();
    let db_ui = Database::open(&home, "t", 1_000).unwrap();
    let opts = CollectorOptions { sample_interval_override: None, bar_interval: Duration::from_millis(100), ..CollectorOptions::default() };
    let handle = spawn(db_run, opts, None).expect("spawn");

    let entry = store::set(db_ui.conn(), "sample_interval_sec", "10", pcdeck_core::now_ms()).expect("저장");
    assert_eq!(entry.state, Some(ApplyState::Pending));
    handle.settings_changed();
    assert!(
        wait_until(Duration::from_secs(5), || {
            matches!(store::entry(db_ui.conn(), "sample_interval_sec").map(|e| e.state), Ok(Some(ApplyState::Applied { ref by, .. })) if by == CONSUMER_COLLECTOR)
        }),
        "5초 안에 적용됨"
    );
    // 잘못 저장된 값(검사 우회로 직접 기록)은 기본값으로 동작하고 ack 는 Mismatch 라 대기가 남는다
    db_ui
        .conn()
        .execute("UPDATE settings SET value = '5', applied_at_ms = NULL, applied_by = NULL WHERE setting_key = 'sample_interval_sec'", [])
        .unwrap();
    handle.settings_changed();
    std::thread::sleep(Duration::from_millis(600));
    let e = store::entry(db_ui.conn(), "sample_interval_sec").unwrap();
    assert_eq!(e.state, Some(ApplyState::Pending), "잘못된 저장 값은 적용으로 치지 않는다");
    handle.stop();
}

#[test]
fn stop_returns_promptly_and_drop_also_stops() {
    let home = common::test_home("stop");
    let db_run = Database::open(&home, "t", 1_000).unwrap();
    let handle = spawn(db_run, CollectorOptions::default(), None).expect("spawn"); // 5초 틱 기본값
    std::thread::sleep(Duration::from_millis(300));
    let t = Instant::now();
    handle.stop();
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());

    let db2 = Database::open(&common::test_home("stop2"), "t", 1_000).unwrap();
    let t = Instant::now();
    drop(spawn(db2, CollectorOptions::default(), None).expect("spawn"));
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
}

/// 회귀(R1-T4 실행 중 발견): 화면이 시작할 때 `settings_changed()` 를 불러도(값 그대로) 첫 표본이 한 틱 뒤에
/// 써진다 — 표본 간격(60초)만큼 밀리지 않는다.
#[test]
fn settings_notice_at_startup_does_not_delay_first_sample() {
    let home = common::test_home("first-sample");
    let db_run = Database::open(&home, "t", 1_000).unwrap();
    let opts = CollectorOptions { sample_interval_override: None, bar_interval: Duration::from_millis(100), ..CollectorOptions::default() };
    let handle = spawn(db_run, opts, None).expect("spawn");
    handle.settings_changed();
    assert!(wait_until(Duration::from_secs(5), || handle.stats().samples_written >= 1), "{:?}", handle.stats());
    handle.stop();
}

// ---------------------------------------------------------------- R2-T4b D1: resource_samples.active_run_id

fn insert_run(conn: &Connection, state: &str) -> i64 {
    conn.execute(
        "INSERT INTO mode_runs (preset_name, trigger_source, state, started_at_ms) VALUES ('d1-시험', 'manual', ?1, ?2)",
        rusqlite::params![state, pcdeck_core::now_ms()],
    )
    .unwrap();
    conn.last_insert_rowid()
}

/// 표본이 `n` 개 더 써질 때까지 기다린 뒤, 그 **마지막 두 개**(= 활성 상태를 바꾼 뒤에 조회한 표본)의 `active_run_id`.
/// 바꾸는 순간 이미 조회를 마친 표본이 한두 개 끼일 수 있어 앞쪽은 보지 않는다.
fn tail_active_ids(handle: &pcdeck_core::collector::CollectorHandle, conn: &Connection, n: u64) -> Vec<Option<i64>> {
    let base = handle.stats().samples_written;
    assert!(wait_until(Duration::from_secs(30), || handle.stats().samples_written >= base + n), "{:?}", handle.stats());
    let mut stmt = conn.prepare("SELECT active_run_id FROM resource_samples ORDER BY id DESC LIMIT 2").unwrap();
    stmt.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
}

/// D1: 모드가 켜져 있는 동안 기록된 표본에 그 실행 번호가 들어가고, 끝나면 다시 NULL 이다.
/// 수집기와 엔진은 다른 연결이라 이 시험은 두 번째 연결로 `mode_runs` 를 바꾼다(엔진이 하는 일과 같은 DB 경로).
#[test]
fn d1_samples_carry_the_active_mode_run_id_while_it_is_on() {
    let home = common::test_home("d1-active");
    let db_run = Database::open(&home, "t", 1_000).unwrap();
    let db_other = Database::open(&home, "t", 1_000).unwrap();
    let handle = spawn(db_run, fast_opts(), None).expect("spawn");

    // 모드가 없을 때는 NULL
    assert_eq!(tail_active_ids(&handle, db_other.conn(), 3), vec![None, None]);

    // 켜짐: applying -> active -> reverting 모두 그 번호
    let run = insert_run(db_other.conn(), "applying");
    assert_eq!(tail_active_ids(&handle, db_other.conn(), 4), vec![Some(run), Some(run)], "applying 중");
    db_other.conn().execute("UPDATE mode_runs SET state = 'active' WHERE id = ?1", [run]).unwrap();
    assert_eq!(tail_active_ids(&handle, db_other.conn(), 4), vec![Some(run), Some(run)], "active");
    db_other.conn().execute("UPDATE mode_runs SET state = 'reverting' WHERE id = ?1", [run]).unwrap();
    assert_eq!(tail_active_ids(&handle, db_other.conn(), 4), vec![Some(run), Some(run)], "reverting 중");

    // 끝남: 다시 NULL
    db_other.conn().execute("UPDATE mode_runs SET state = 'reverted' WHERE id = ?1", [run]).unwrap();
    assert_eq!(tail_active_ids(&handle, db_other.conn(), 4), vec![None, None], "reverted 뒤");
    let stats = handle.stats();
    handle.stop();
    assert_eq!((stats.write_failures, stats.read_failures), (0, 0), "{stats:?}");
}

/// D1: 앱을 다시 시작해도(수집기를 새로 띄워도) DB 에 남은 활성 실행이 표본에 붙는다.
#[test]
fn d1_active_run_survives_a_collector_restart() {
    let home = common::test_home("d1-restart");
    let db_seed = Database::open(&home, "t", 1_000).unwrap();
    let run = insert_run(db_seed.conn(), "active");
    let first = spawn(Database::open(&home, "t", 1_000).unwrap(), fast_opts(), None).expect("spawn");
    assert_eq!(tail_active_ids(&first, db_seed.conn(), 3), vec![Some(run), Some(run)]);
    first.stop();

    // 새 수집기 = 앱 재시작. 엔진이 복구 안내를 아직 처리하지 않았으니 실행은 여전히 active.
    let second = spawn(Database::open(&home, "t", 1_000).unwrap(), fast_opts(), None).expect("spawn");
    assert!(wait_until(Duration::from_secs(30), || second.stats().samples_written >= 3), "{:?}", second.stats());
    second.stop();
    let conn = db_seed.conn();
    let (n, with_run): (i64, i64) = conn
        .query_row("SELECT COUNT(*), COUNT(active_run_id) FROM resource_samples", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!(n, with_run, "재시작 전후 모든 표본이 그 실행 번호를 가진다");
    assert_eq!(count(conn, &format!("SELECT COUNT(*) FROM resource_samples WHERE active_run_id <> {run}")), 0);
}

/// D1: 어느 상태가 "켜짐" 인지 — 적용 중·활성·되돌리는 중만. 여럿이면 가장 최근 실행.
#[test]
fn d1_only_unfinished_states_count_and_latest_run_wins() {
    use pcdeck_core::modes::store::active_run_for_sample;
    let db = common::open_test_db("d1-states");
    let conn = db.conn();
    assert_eq!(active_run_for_sample(conn).unwrap(), None, "실행이 없다");
    for ended in ["reverted", "revert_failed", "completed"] {
        insert_run(conn, ended);
    }
    assert_eq!(active_run_for_sample(conn).unwrap(), None, "끝난 상태는 켜짐이 아니다");
    let a = insert_run(conn, "active");
    assert_eq!(active_run_for_sample(conn).unwrap(), Some(a));
    let b = insert_run(conn, "applying");
    assert_eq!(active_run_for_sample(conn).unwrap(), Some(b), "가장 최근 실행");
    insert_run(conn, "reverted");
    assert_eq!(active_run_for_sample(conn).unwrap(), Some(b), "끝난 실행이 더 새로워도 켜진 것만 본다");
}
