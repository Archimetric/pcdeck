//! 일괄 최적화가 쓰는 SQL (R2c-T2) — 03 §4.3 DDL 원문의 테이블·컬럼만 쓴다(새 테이블·컬럼 없음).
//!
//! - 내장 모드 = `mode_presets.kind='optimize'` 한 행(유일 색인 `idx_mode_presets_single_optimize`). 처음 읽을 때 빈
//!   상태로 만든다(D-4 — 미리 체크 없음).
//! - ① 의 실행 = 그 내장 모드의 `mode_runs` 행 + `trim_working_set` 동작 행만. ② 의 실행 = 같은 모드의 `close_app` 행.
//! - ① 의 5분 뒤 가용 메모리 = `mode_runs.avail_phys_recheck_bytes`(03 K-55). 다른 실행은 NULL 그대로.

use super::super::types::*;
use super::{PresetInput, get_preset, insert_preset};
use crate::modes::validate::OPTIMIZE_PRESET_NAME;
use crate::settings::defs::{CONSUMER_MODE_ENGINE, OPTIMIZE_BASELINE_KEY};
use rusqlite::{Connection, OptionalExtension, params};

/// 내장 일괄 최적화 모드 번호(없으면 `None`).
pub fn preset_id(conn: &Connection) -> rusqlite::Result<Option<i64>> {
    conn.query_row("SELECT id FROM mode_presets WHERE kind = 'optimize'", [], |r| r.get(0)).optional()
}

/// 내장 모드가 없으면 빈 상태로 만든다(항목 0, 수동 전용, 켜짐). 반환: 그 모드 번호.
/// 이름 [`OPTIMIZE_PRESET_NAME`] 이 이미 다른 모드에 쓰였으면(R2c 전에 사용자가 만든 경우) 뒤에 번호를 붙인다.
pub fn ensure_preset(conn: &Connection, now_ms: i64) -> rusqlite::Result<i64> {
    if let Some(id) = preset_id(conn)? {
        return Ok(id);
    }
    let mut name = OPTIMIZE_PRESET_NAME.to_owned();
    for n in 2..=99 {
        if !super::preset_name_taken(conn, &name, None)? {
            break;
        }
        name = format!("{OPTIMIZE_PRESET_NAME} {n}");
    }
    insert_preset(
        conn,
        &PresetInput {
            id: None,
            name,
            kind: PresetKind::Optimize,
            enabled: true,
            triggers: Vec::new(),
            auto_apply: false,
            countdown_sec: 10,
            power_plan_guid: None,
            keep_awake: false,
            pause_cloud: false,
            items: Vec::new(),
        },
        now_ms,
    )
}

/// 내장 모드(항목 포함). 없으면 만든 뒤 읽는다.
pub fn ensure_and_get(conn: &Connection, now_ms: i64) -> rusqlite::Result<Preset> {
    let id = ensure_preset(conn, now_ms)?;
    get_preset(conn, id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
}

/// 그 실행이 일괄 최적화 ① 인가 — 동작 행이 있고 모두 `trim_working_set`.
pub fn is_trim_run(conn: &Connection, run_id: i64) -> rusqlite::Result<bool> {
    let (all, trim): (i64, i64) = conn.query_row(
        "SELECT count(*), coalesce(sum(action_type = 'trim_working_set'), 0) FROM mode_run_actions WHERE run_id = ?1",
        params![run_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(all > 0 && all == trim)
}

/// 지금 `active` 인 [수업]·[녹화](`kind` class·record) 실행의 모드 이름 — 있으면 ① 은 비활성(F-18.10).
pub fn class_or_record_active(conn: &Connection) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT r.preset_name FROM mode_runs r JOIN mode_presets p ON p.id = r.preset_id \
         WHERE r.state = 'active' AND p.kind IN ('class', 'record') ORDER BY r.id LIMIT 1",
        [],
        |r| r.get(0),
    )
    .optional()
}

/// ① 의 5분 뒤 가용 메모리(없으면 `None`).
pub fn trim_recheck(conn: &Connection, run_id: i64) -> rusqlite::Result<Option<i64>> {
    conn.query_row("SELECT avail_phys_recheck_bytes FROM mode_runs WHERE id = ?1", params![run_id], |r| r.get(0))
        .optional()
        .map(Option::flatten)
}

/// ① 의 5분 뒤 가용 메모리를 한 번만 쓴다(`completed` 이고 아직 비어 있을 때만). 반환: 썼는가.
pub fn set_trim_recheck(conn: &Connection, run_id: i64, avail_bytes: i64) -> rusqlite::Result<bool> {
    let n = conn.execute(
        "UPDATE mode_runs SET avail_phys_recheck_bytes = ?2 \
         WHERE id = ?1 AND state = 'completed' AND avail_phys_recheck_bytes IS NULL",
        params![run_id, avail_bytes],
    )?;
    Ok(n == 1)
}

/// 저장된 기준 상태 원문(내부 키 `optimize_baseline_json`). 행이 없으면 `None`.
pub fn baseline_raw(conn: &Connection) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT value FROM settings WHERE setting_key = ?1", params![OPTIMIZE_BASELINE_KEY], |r| r.get(0)).optional()
}

/// 기준 상태를 쓴다(내부 키 — `config.set` 으로는 못 바꾼다). 쓰는 쪽이 곧 소비 모듈이라 적용 확인도 같이 남긴다.
pub fn set_baseline(conn: &Connection, json: &str, now_ms: i64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO settings (setting_key, value, updated_at_ms, consumer, applied_at_ms, applied_by) VALUES (?1, ?2, ?3, ?4, ?3, ?4) \
         ON CONFLICT(setting_key) DO UPDATE SET value = excluded.value, updated_at_ms = excluded.updated_at_ms, \
         consumer = excluded.consumer, applied_at_ms = excluded.applied_at_ms, applied_by = excluded.applied_by",
        params![OPTIMIZE_BASELINE_KEY, json, now_ms, CONSUMER_MODE_ENGINE],
    )?;
    Ok(())
}

/// 내장 모드의 최근 실행 번호(①·② 모두, 새것부터).
pub fn recent_run_ids(conn: &Connection, preset_id: i64, limit: u32) -> rusqlite::Result<Vec<i64>> {
    let mut stmt = conn.prepare("SELECT id FROM mode_runs WHERE preset_id = ?1 ORDER BY id DESC LIMIT ?2")?;
    stmt.query_map(params![preset_id, limit], |r| r.get(0))?.collect()
}
