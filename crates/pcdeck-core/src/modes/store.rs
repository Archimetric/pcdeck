//! 작업 모드 테이블 읽기·쓰기 (03 §4.3 `mode_presets`·`mode_preset_items`·`mode_runs`·`mode_run_actions`).
//! SQL 은 이 파일과 하위 [`optimize`](일괄 최적화, R2c-T2)에만 있다. 상태 값은 `types` 의 열거형으로만 쓴다(CHECK 밖
//! 값이 들어갈 길 없음).

pub mod optimize;

use super::types::*;
use crate::json::{self, Value};
use rusqlite::{Connection, OptionalExtension, Row, params};

/// 저장할 모드 내용(화면 입력을 검사한 뒤의 값).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetInput {
    pub id: Option<i64>,
    pub name: String,
    pub kind: PresetKind,
    pub enabled: bool,
    pub triggers: Vec<Trigger>,
    pub auto_apply: bool,
    pub countdown_sec: u32,
    pub power_plan_guid: Option<String>,
    pub keep_awake: bool,
    pub pause_cloud: bool,
    pub items: Vec<ItemInput>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemInput {
    pub item_type: ItemType,
    pub exe_name: String,
    pub display_name: Option<String>,
    pub exe_path: Option<String>,
    pub custom_args: Option<String>,
    pub restore_policy: RestorePolicy,
    pub close_timeout_ms: u32,
    pub enabled: bool,
}

/// `triggers_json` 쓰기. 예약(`schedule`)의 `param` 은 여기서 정규형으로 바꾼다(요일 오름차순·`before` 명시 — SPEC-R7 §3.2).
/// 모든 저장 경로(삽입·갱신)가 이 함수를 지나므로 정규화는 이 한 곳이다. 받을 수 없는 값은 검사(`validate`)가 먼저 거부한다 —
/// 그래도 들어오면 원문 그대로 둔다(읽기 쪽이 건너뛴다).
pub fn triggers_to_json(triggers: &[Trigger]) -> String {
    let items = triggers
        .iter()
        .map(|t| {
            let mut pairs = vec![("type", Value::from(t.kind.as_str()))];
            if let Some(p) = &t.param {
                let canon = match t.kind {
                    TriggerKind::Schedule => super::schedule::normalize(p),
                    _ => None,
                };
                pairs.push(("param", Value::from(canon.as_deref().unwrap_or(p.as_str()))));
            }
            Value::object(pairs)
        })
        .collect();
    json::to_string(&Value::Array(items))
}

/// DB 의 `triggers_json` 해석. 알 수 없는 항목은 버린다(읽기는 관대하게, 쓰기는 `validate` 가 엄격하게).
pub fn triggers_from_json(text: &str) -> Vec<Trigger> {
    let Ok(Value::Array(items)) = json::parse(text) else { return Vec::new() };
    items
        .iter()
        .filter_map(|v| {
            let kind = TriggerKind::parse(v.get("type")?.as_str()?)?;
            let param = v.get("param").and_then(Value::as_str).map(str::to_owned);
            Some(Trigger { kind, param })
        })
        .collect()
}

fn bad_value(col: usize, text: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        col,
        rusqlite::types::Type::Text,
        format!("unknown value {text}").into(),
    )
}

fn parse_col<T>(row: &Row<'_>, col: usize, parse: fn(&str) -> Option<T>) -> rusqlite::Result<T> {
    let text: String = row.get(col)?;
    parse(&text).ok_or_else(|| bad_value(col, &text))
}

// ---------- 모드 ----------

pub fn insert_preset(conn: &Connection, p: &PresetInput, now_ms: i64) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO mode_presets (name, kind, enabled, triggers_json, auto_apply, countdown_sec, power_plan_guid, \
         keep_awake, pause_cloud, created_at_ms, updated_at_ms) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?10)",
        params![
            p.name,
            p.kind.as_str(),
            p.enabled,
            triggers_to_json(&p.triggers),
            p.auto_apply,
            p.countdown_sec,
            p.power_plan_guid,
            p.keep_awake,
            p.pause_cloud,
            now_ms
        ],
    )?;
    let id = conn.last_insert_rowid();
    insert_items(conn, id, &p.items)?;
    Ok(id)
}

/// 반환: 그 모드가 있었는가.
pub fn update_preset(conn: &Connection, id: i64, p: &PresetInput, now_ms: i64) -> rusqlite::Result<bool> {
    let n = conn.execute(
        "UPDATE mode_presets SET name=?2, kind=?3, enabled=?4, triggers_json=?5, auto_apply=?6, countdown_sec=?7, \
         power_plan_guid=?8, keep_awake=?9, pause_cloud=?10, updated_at_ms=MAX(?11, updated_at_ms + 1) WHERE id=?1",
        params![
            id,
            p.name,
            p.kind.as_str(),
            p.enabled,
            triggers_to_json(&p.triggers),
            p.auto_apply,
            p.countdown_sec,
            p.power_plan_guid,
            p.keep_awake,
            p.pause_cloud,
            now_ms
        ],
    )?;
    if n == 0 {
        return Ok(false);
    }
    // 항목은 통째로 바꾼다(실행 기록은 mode_run_actions 에 따로 남으므로 항목 행을 지워도 기록은 잃지 않는다)
    conn.execute("DELETE FROM mode_preset_items WHERE preset_id = ?1", params![id])?;
    insert_items(conn, id, &p.items)?;
    Ok(true)
}

fn insert_items(conn: &Connection, preset_id: i64, items: &[ItemInput]) -> rusqlite::Result<()> {
    for (i, it) in items.iter().enumerate() {
        conn.execute(
            "INSERT INTO mode_preset_items (preset_id, seq, item_type, exe_name, display_name, exe_path, custom_args, \
             restore_policy, close_timeout_ms, enabled) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                preset_id,
                i as i64 + 1,
                it.item_type.as_str(),
                it.exe_name,
                it.display_name,
                it.exe_path,
                it.custom_args,
                it.restore_policy.as_str(),
                it.close_timeout_ms,
                it.enabled
            ],
        )?;
    }
    Ok(())
}

/// 모드 삭제. 실행 기록은 남긴다 — `mode_runs.preset_id`·`alerts.preset_id` 를 NULL 로 바꾸고
/// (`mode_runs.preset_name` 이 이름을 보존, 03 DDL 주석) 항목과 모드 행만 지운다. 반환: 있었는가.
pub fn delete_preset(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    conn.execute("UPDATE mode_runs SET preset_id = NULL WHERE preset_id = ?1", params![id])?;
    conn.execute("UPDATE alerts SET preset_id = NULL WHERE preset_id = ?1", params![id])?;
    conn.execute("DELETE FROM mode_preset_items WHERE preset_id = ?1", params![id])?;
    Ok(conn.execute("DELETE FROM mode_presets WHERE id = ?1", params![id])? > 0)
}

const PRESET_COLS: &str = "id, name, kind, enabled, triggers_json, auto_apply, countdown_sec, power_plan_guid, \
                           keep_awake, pause_cloud, created_at_ms, updated_at_ms";

fn preset_row(row: &Row<'_>) -> rusqlite::Result<Preset> {
    let triggers_json: String = row.get(4)?;
    Ok(Preset {
        id: row.get(0)?,
        name: row.get(1)?,
        kind: parse_col(row, 2, PresetKind::parse)?,
        enabled: row.get(3)?,
        triggers: triggers_from_json(&triggers_json),
        auto_apply: row.get(5)?,
        countdown_sec: row.get(6)?,
        power_plan_guid: row.get(7)?,
        keep_awake: row.get(8)?,
        pause_cloud: row.get(9)?,
        created_at_ms: row.get(10)?,
        updated_at_ms: row.get(11)?,
        items: Vec::new(),
    })
}

fn items_of(conn: &Connection, preset_id: i64) -> rusqlite::Result<Vec<PresetItem>> {
    let mut stmt = conn.prepare(
        "SELECT id, seq, item_type, exe_name, display_name, exe_path, custom_args, restore_policy, close_timeout_ms, \
         enabled FROM mode_preset_items WHERE preset_id = ?1 ORDER BY seq, id",
    )?;
    let rows = stmt.query_map(params![preset_id], |row| {
        Ok(PresetItem {
            id: row.get(0)?,
            seq: row.get(1)?,
            item_type: parse_col(row, 2, ItemType::parse)?,
            exe_name: row.get(3)?,
            display_name: row.get(4)?,
            exe_path: row.get(5)?,
            custom_args: row.get(6)?,
            restore_policy: parse_col(row, 7, RestorePolicy::parse)?,
            close_timeout_ms: row.get(8)?,
            enabled: row.get(9)?,
        })
    })?;
    rows.collect()
}

pub fn get_preset(conn: &Connection, id: i64) -> rusqlite::Result<Option<Preset>> {
    let sql = format!("SELECT {PRESET_COLS} FROM mode_presets WHERE id = ?1");
    let Some(mut p) = conn.query_row(&sql, params![id], preset_row).optional()? else {
        return Ok(None);
    };
    p.items = items_of(conn, id)?;
    Ok(Some(p))
}

/// 모든 모드(일괄 최적화 내장 모드 `optimize` 는 뺀다 — R2c 의 별도 명령).
pub fn list_presets(conn: &Connection) -> rusqlite::Result<Vec<Preset>> {
    let sql = format!("SELECT {PRESET_COLS} FROM mode_presets WHERE kind <> 'optimize' ORDER BY id");
    let mut stmt = conn.prepare(&sql)?;
    let mut presets: Vec<Preset> = stmt.query_map([], preset_row)?.collect::<rusqlite::Result<_>>()?;
    for p in &mut presets {
        p.items = items_of(conn, p.id)?;
    }
    Ok(presets)
}

pub fn preset_name_taken(conn: &Connection, name: &str, except_id: Option<i64>) -> rusqlite::Result<bool> {
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM mode_presets WHERE name = ?1 AND id <> ?2",
        params![name, except_id.unwrap_or(-1)],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

pub fn count_presets(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("SELECT count(*) FROM mode_presets WHERE kind <> 'optimize'", [], |r| r.get(0))
}

// ---------- 실행 ----------

pub struct NewRun<'a> {
    pub preset_id: i64,
    pub preset_name: &'a str,
    pub trigger_source: TriggerSource,
    pub requested_by_device_id: Option<&'a str>,
    pub auto_applied: bool,
    pub started_at_ms: i64,
    pub commit_before: Option<i64>,
    pub avail_before: Option<i64>,
}

pub fn insert_run(conn: &Connection, r: &NewRun<'_>) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO mode_runs (preset_id, preset_name, trigger_source, requested_by_device_id, auto_applied, state, \
         started_at_ms, commit_before_bytes, avail_phys_before_bytes) VALUES (?1,?2,?3,?4,?5,'applying',?6,?7,?8)",
        params![
            r.preset_id,
            r.preset_name,
            r.trigger_source.as_str(),
            r.requested_by_device_id,
            r.auto_applied,
            r.started_at_ms,
            r.commit_before,
            r.avail_before
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub struct NewAction<'a> {
    pub seq: i64,
    pub action_type: ActionType,
    pub target: &'a str,
    pub before_state_json: &'a str,
    pub status: ActionStatus,
    pub reason: Option<&'a str>,
}

pub fn insert_action(conn: &Connection, run_id: i64, a: &NewAction<'_>) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO mode_run_actions (run_id, seq, action_type, target, before_state_json, status, reason) \
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![run_id, a.seq, a.action_type.as_str(), a.target, a.before_state_json, a.status.as_str(), a.reason],
    )?;
    Ok(conn.last_insert_rowid())
}

const RUN_COLS: &str = "id, preset_id, preset_name, trigger_source, requested_by_device_id, auto_applied, state, \
                        started_at_ms, applied_at_ms, reverted_at_ms, recovered_at_ms, commit_before_bytes, \
                        commit_after_bytes, avail_phys_before_bytes, avail_phys_after_bytes, refused_count, failed_count, note";

fn run_row(row: &Row<'_>) -> rusqlite::Result<Run> {
    Ok(Run {
        id: row.get(0)?,
        preset_id: row.get(1)?,
        preset_name: row.get(2)?,
        trigger_source: parse_col(row, 3, TriggerSource::parse)?,
        requested_by_device_id: row.get(4)?,
        auto_applied: row.get(5)?,
        state: parse_col(row, 6, RunState::parse)?,
        started_at_ms: row.get(7)?,
        applied_at_ms: row.get(8)?,
        reverted_at_ms: row.get(9)?,
        recovered_at_ms: row.get(10)?,
        commit_before_bytes: row.get(11)?,
        commit_after_bytes: row.get(12)?,
        avail_phys_before_bytes: row.get(13)?,
        avail_phys_after_bytes: row.get(14)?,
        refused_count: row.get(15)?,
        failed_count: row.get(16)?,
        note: row.get(17)?,
    })
}

pub fn get_run(conn: &Connection, id: i64) -> rusqlite::Result<Option<Run>> {
    conn.query_row(&format!("SELECT {RUN_COLS} FROM mode_runs WHERE id = ?1"), params![id], run_row).optional()
}

pub fn runs_in_states(conn: &Connection, states: &[RunState]) -> rusqlite::Result<Vec<Run>> {
    let list = states.iter().map(|s| format!("'{}'", s.as_str())).collect::<Vec<_>>().join(",");
    let sql = format!("SELECT {RUN_COLS} FROM mode_runs WHERE state IN ({list}) ORDER BY id");
    let mut stmt = conn.prepare(&sql)?;
    stmt.query_map([], run_row)?.collect()
}

/// 같은 모드의 applying·active 실행 (F-02.15). 여럿이면(있어서는 안 됨 — I6) 가장 오래된 것.
pub fn open_run_for_preset(conn: &Connection, preset_id: i64) -> rusqlite::Result<Option<Run>> {
    conn.query_row(
        &format!(
            "SELECT {RUN_COLS} FROM mode_runs WHERE preset_id = ?1 AND state IN ('applying','active') ORDER BY id LIMIT 1"
        ),
        params![preset_id],
        run_row,
    )
    .optional()
}

/// 지금 "켜져 있는" 모드 실행 번호 — `resource_samples.active_run_id` 에 넣는 값(03 §4.3 "샘플 시점에 활성이던 모드
/// 실행", E2 비교·04 평시 분포 제외의 근거). 아직 끝나지 않은 세 상태(적용 중·활성·되돌리는 중)를 켜져 있는 것으로 본다:
/// 적용·되돌리기 도중에도 프로그램이 닫히거나 다시 뜨는 중이라 메모리 압박이 평시가 아니다. 끝난 상태
/// (`reverted`·`revert_failed`·`completed`)는 뺀다 — 03 의 정의에 이 세 상태의 포함 여부가 적혀 있지 않아 이렇게 정했다.
/// 여럿이면(I6 상 적용·되돌리기는 하나지만 활성은 여러 모드가 겹칠 수 있다) 가장 최근 실행. 수집기는 자기 연결로
/// 표본을 쓸 때마다 이 함수로 DB 에서 읽는다 — 앱을 다시 시작해도 DB 가 기억한다.
pub fn active_run_for_sample(conn: &Connection) -> rusqlite::Result<Option<i64>> {
    let open = [RunState::Applying, RunState::Active, RunState::Reverting]
        .iter()
        .map(|s| format!("'{}'", s.as_str()))
        .collect::<Vec<_>>()
        .join(",");
    conn.query_row(&format!("SELECT id FROM mode_runs WHERE state IN ({open}) ORDER BY id DESC LIMIT 1"), [], |r| r.get(0))
        .optional()
}

pub fn recent_runs(conn: &Connection, limit: u32) -> rusqlite::Result<Vec<Run>> {
    let mut stmt = conn.prepare(&format!("SELECT {RUN_COLS} FROM mode_runs ORDER BY id DESC LIMIT ?1"))?;
    stmt.query_map(params![limit], run_row)?.collect()
}

pub fn actions_of(conn: &Connection, run_id: i64) -> rusqlite::Result<Vec<RunAction>> {
    let mut stmt = conn.prepare(
        "SELECT id, run_id, seq, action_type, target, before_state_json, after_state_json, status, reason, \
         commit_freed_bytes, executed_at_ms, reverted_at_ms FROM mode_run_actions WHERE run_id = ?1 ORDER BY seq, id",
    )?;
    let rows = stmt.query_map(params![run_id], |row| {
        Ok(RunAction {
            id: row.get(0)?,
            run_id: row.get(1)?,
            seq: row.get(2)?,
            action_type: parse_col(row, 3, ActionType::parse)?,
            target: row.get(4)?,
            before_state_json: row.get(5)?,
            after_state_json: row.get(6)?,
            status: parse_col(row, 7, ActionStatus::parse)?,
            reason: row.get(8)?,
            commit_freed_bytes: row.get(9)?,
            executed_at_ms: row.get(10)?,
            reverted_at_ms: row.get(11)?,
        })
    })?;
    rows.collect()
}

/// 실행 시작 표시 — 상태는 `pending` 그대로, `executed_at_ms` 만 채운다. 이 표시 뒤에 중단되면
/// 복구가 "실행됐는지 모름"(`failed`+`interrupted_midway`, 되돌리기 대상)으로 마감한다.
pub fn mark_action_started(conn: &Connection, action_id: i64, now_ms: i64) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE mode_run_actions SET executed_at_ms = ?2 WHERE id = ?1 AND status = 'pending'",
        params![action_id, now_ms],
    )?;
    Ok(())
}

/// 동작 결과 기록 (I2 — 실행 직후 상태와 시각).
pub fn finish_action(
    conn: &Connection,
    action_id: i64,
    status: ActionStatus,
    reason: Option<&str>,
    after_state_json: Option<&str>,
    commit_freed: Option<i64>,
    now_ms: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE mode_run_actions SET status = ?2, reason = ?3, after_state_json = ?4, commit_freed_bytes = ?5, \
         executed_at_ms = ?6 WHERE id = ?1",
        params![action_id, status.as_str(), reason, after_state_json, commit_freed, now_ms],
    )?;
    Ok(())
}

/// 되돌리기 결과 기록(`reverted`·`revert_failed`). 원래 실행 이유(`reason`)는 되돌리기 이유로 바꾼다 —
/// 실행 때 이유가 필요한 행(거부·건너뜀)은 되돌리기 대상이 아니라 이 함수가 닿지 않는다.
pub fn finish_revert(
    conn: &Connection,
    action_id: i64,
    status: ActionStatus,
    reason: Option<&str>,
    now_ms: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE mode_run_actions SET status = ?2, reason = ?3, reverted_at_ms = ?4 WHERE id = ?1",
        params![action_id, status.as_str(), reason, now_ms],
    )?;
    Ok(())
}

/// 복원 정책 `ask` 로 남긴 행을 사용자의 [다시 실행] 결과로 마감한다(R2-T3c): 다시 실행함 = 이유 없음(되돌리기
/// 요약의 성공), 이미 실행 중 = `already_running`(건너뜀). 아직 `ask_user` 인 행만 바꾼다 — 반환: 바꿨는가.
pub fn resolve_ask(conn: &Connection, action_id: i64, reason: Option<&str>, now_ms: i64) -> rusqlite::Result<bool> {
    let n = conn.execute(
        "UPDATE mode_run_actions SET reason = ?2, reverted_at_ms = ?3 \
         WHERE id = ?1 AND status = 'reverted' AND reason = 'ask_user'",
        params![action_id, reason, now_ms],
    )?;
    Ok(n == 1)
}

/// 복구: applying 실행의 대기 행을 마감한다. 반환: (건너뜀으로 마감한 수, 실행 여부 모름으로 마감한 수).
pub fn close_pending_after_interrupt(conn: &Connection, run_id: i64) -> rusqlite::Result<(usize, usize)> {
    let skipped = conn.execute(
        "UPDATE mode_run_actions SET status = 'skipped', reason = 'interrupted' \
         WHERE run_id = ?1 AND status = 'pending' AND executed_at_ms IS NULL",
        params![run_id],
    )?;
    let midway = conn.execute(
        "UPDATE mode_run_actions SET status = 'failed', reason = 'interrupted_midway' \
         WHERE run_id = ?1 AND status = 'pending' AND executed_at_ms IS NOT NULL",
        params![run_id],
    )?;
    Ok((skipped, midway))
}

pub struct RunUpdate {
    pub state: RunState,
    pub applied_at_ms: Option<i64>,
    pub reverted_at_ms: Option<i64>,
    pub recovered_at_ms: Option<i64>,
    pub commit_after: Option<i64>,
    pub avail_after: Option<i64>,
    pub counts: Option<(i64, i64)>,
}

impl RunUpdate {
    pub fn state(state: RunState) -> RunUpdate {
        RunUpdate {
            state,
            applied_at_ms: None,
            reverted_at_ms: None,
            recovered_at_ms: None,
            commit_after: None,
            avail_after: None,
            counts: None,
        }
    }
}

/// 실행 행 갱신. `None` 인 칸은 그대로 둔다. `expect` = 지금 상태가 이것일 때만 바꾼다(경쟁 방지).
/// 반환: 바뀌었는가.
pub fn update_run(conn: &Connection, run_id: i64, expect: RunState, u: &RunUpdate) -> rusqlite::Result<bool> {
    let (refused, failed) = u.counts.map_or((None, None), |(r, f)| (Some(r), Some(f)));
    let n = conn.execute(
        "UPDATE mode_runs SET state = ?3, \
         applied_at_ms = COALESCE(?4, applied_at_ms), reverted_at_ms = COALESCE(?5, reverted_at_ms), \
         recovered_at_ms = COALESCE(?6, recovered_at_ms), commit_after_bytes = COALESCE(?7, commit_after_bytes), \
         avail_phys_after_bytes = COALESCE(?8, avail_phys_after_bytes), refused_count = COALESCE(?9, refused_count), \
         failed_count = COALESCE(?10, failed_count) WHERE id = ?1 AND state = ?2",
        params![
            run_id,
            expect.as_str(),
            u.state.as_str(),
            u.applied_at_ms,
            u.reverted_at_ms,
            u.recovered_at_ms,
            u.commit_after,
            u.avail_after,
            refused,
            failed
        ],
    )?;
    Ok(n == 1)
}

/// 설정 `protected_extra_json` 원문(03 §4.6 — 사용자가 더한 보호 이름). 키가 없으면 `None`(= `[]`).
/// 해석은 `protect::user_list` 가 한다(깨져 있으면 판정이 모두 보호 — fail-closed).
pub fn protected_extra_raw(conn: &Connection) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT value FROM settings WHERE setting_key = 'protected_extra_json'", [], |r| r.get(0))
        .optional()
}
