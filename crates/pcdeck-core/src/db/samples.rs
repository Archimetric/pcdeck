//! 측정 표본 쓰기·읽기 — `resource_samples`, `process_snapshots`, `app_self_samples`.
//! 수집기(R1-T2)가 쓰고 IF-09 응답이 읽는다.

use crate::model::{AppSelfSample, ProcessSnapshot, ResourceSample};
use rusqlite::{Connection, OptionalExtension, params};

/// 반환: 새 `resource_samples.id` (프로세스 묶음의 `sample_id` 로 쓴다).
pub fn insert_resource_sample(conn: &Connection, s: &ResourceSample) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO resource_samples (ts_ms, commit_used_bytes, commit_limit_bytes, avail_phys_bytes, \
         total_phys_bytes, pagefile_used_bytes, cpu_percent, disk_free_bytes, disk_total_bytes, on_battery, \
         active_run_id, page_input_per_sec, disk_queue_length, gpu_util_percent, net_recv_bytes_per_sec, \
         net_sent_bytes_per_sec) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            s.ts_ms,
            s.commit_used_bytes,
            s.commit_limit_bytes,
            s.avail_phys_bytes,
            s.total_phys_bytes,
            s.pagefile_used_bytes,
            s.cpu_percent,
            s.disk_free_bytes,
            s.disk_total_bytes,
            s.on_battery.map(i64::from),
            s.active_run_id,
            s.page_input_per_sec,
            s.disk_queue_length,
            s.gpu_util_percent,
            s.net_recv_bytes_per_sec,
            s.net_sent_bytes_per_sec
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// 묶음 행들을 쓴다(읽을 수 없음 행 포함). 반환: 쓴 행 수.
pub fn insert_process_snapshot(
    conn: &Connection,
    snap: &ProcessSnapshot,
    sample_id: Option<i64>,
) -> rusqlite::Result<usize> {
    let mut stmt = conn.prepare(
        "INSERT INTO process_snapshots (ts_ms, sample_id, exe_name, process_count, commit_bytes, \
         working_set_bytes, cpu_percent_avg) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    let rows = snap.db_rows();
    for g in &rows {
        stmt.execute(params![
            snap.ts_ms,
            sample_id,
            g.exe_name,
            g.process_count,
            g.commit_bytes,
            g.working_set_bytes,
            g.cpu_percent_avg
        ])?;
    }
    Ok(rows.len())
}

pub fn insert_app_self_sample(conn: &Connection, s: &AppSelfSample) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO app_self_samples (ts_ms, core_private_bytes, child_private_bytes, total_private_bytes, \
         private_working_set_bytes, cpu_percent, handle_count, uptime_ms, dashboard_open, app_version) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            s.ts_ms,
            s.core_private_bytes,
            s.child_private_bytes,
            s.total_private_bytes,
            s.private_working_set_bytes,
            s.cpu_percent,
            s.handle_count,
            s.uptime_ms,
            i64::from(s.dashboard_open),
            s.app_version
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// 가장 최근 `app_self_samples` 행 (진단 화면 — R1-T5).
pub fn latest_app_self_sample(conn: &Connection) -> rusqlite::Result<Option<AppSelfSample>> {
    conn.query_row(
        "SELECT ts_ms, core_private_bytes, child_private_bytes, total_private_bytes, private_working_set_bytes, \
         cpu_percent, handle_count, uptime_ms, dashboard_open, app_version FROM app_self_samples \
         ORDER BY ts_ms DESC, id DESC LIMIT 1",
        [],
        |r| {
            Ok(AppSelfSample {
                ts_ms: r.get(0)?,
                core_private_bytes: r.get(1)?,
                child_private_bytes: r.get(2)?,
                total_private_bytes: r.get(3)?,
                private_working_set_bytes: r.get(4)?,
                cpu_percent: r.get(5)?,
                handle_count: r.get(6)?,
                uptime_ms: r.get(7)?,
                dashboard_open: r.get::<_, i64>(8)? != 0,
                app_version: r.get(9)?,
            })
        },
    )
    .optional()
}

/// `since_ms` 이후 가용 물리 메모리 최소값 (패널 "최근 5분 최소" — F-01.4).
pub fn min_avail_phys_since(conn: &Connection, since_ms: i64) -> rusqlite::Result<Option<i64>> {
    conn.query_row(
        "SELECT min(avail_phys_bytes) FROM resource_samples WHERE ts_ms >= ?1",
        params![since_ms],
        |r| r.get(0),
    )
}
