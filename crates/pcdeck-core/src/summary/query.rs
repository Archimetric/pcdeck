//! 요약 파일의 값 계산 — 04 §8.2 의 필드마다 04 의 질의(Q-nn)를 **읽기 전용**으로 돌린다(최근 7일 창 `[from, to)`, 일부는 14일·누적).
//!
//! 규칙:
//! - 모든 질의는 `SELECT` 뿐이다. 호출자(`summary::build`)가 읽기 트랜잭션 하나로 묶는다.
//! - 값은 개수·합계·비율·버전·날짜뿐이다. 글자 칸(`exe_name`·`path`·`body`·`display_name`·`subject`·`detail_json` 의 글자 …)은 **값으로
//!   읽지 않는다** — `detail_json` 은 `json_extract` 로 그 자리의 글자를 꺼내 고정 어휘와 맞춰 보고 칸만 센다(어휘 밖은 `other`/무시).
//! - 근거 데이터가 없으면 `null`(0 으로 꾸미지 않는다): 건수 0 은 "0건" 이고 `null` 은 "측정할 근거가 없다" 이다.
//! - 날짜 글자는 이 PC 현지 날짜(04 의 질의와 같은 `strftime(…, 'localtime')`).

use super::vocab::{self, GLITCH_SYMPTOMS, REMOTE_TYPES, SENSORS};
use crate::json::{Object, Value};
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, Result, params};

/// 계산에 쓰는 것 — 연결·시각·창.
pub struct Ctx<'a> {
    pub conn: &'a Connection,
    pub now_ms: i64,
    /// 창 시작(`now - 7일`)
    pub from_ms: i64,
    pub alias: &'a str,
}

const DAY_MS: i64 = 86_400_000;

impl Ctx<'_> {
    /// 최근 14일 창의 시작(`use_days_14`).
    fn from14_ms(&self) -> i64 {
        self.now_ms - 14 * DAY_MS
    }

    fn one_i64(&self, sql: &str) -> Result<Option<i64>> {
        self.conn.query_row(sql, params![self.from_ms, self.now_ms], |r| r.get::<_, Option<i64>>(0))
    }

    fn count(&self, sql: &str) -> Result<i64> {
        Ok(self.one_i64(sql)?.unwrap_or(0))
    }

    fn all_time(&self, sql: &str) -> Result<Option<i64>> {
        self.conn.query_row(sql, [], |r| r.get::<_, Option<i64>>(0))
    }
}

fn int(v: i64) -> Value {
    Value::from(v)
}

fn opt(v: Option<i64>) -> Value {
    v.map_or(Value::Null, Value::from)
}

/// `report_version`·`exported_at_ms`·`window_from_ms`·`window_to_ms`.
pub fn meta(c: &Ctx) -> Result<Vec<Value>> {
    Ok(vec![int(super::REPORT_VERSION), int(c.now_ms), int(c.from_ms), int(c.now_ms)])
}

/// `alias` — 사용자가 이번에 입력한 별칭(데이터에서 온 글자가 아니다).
pub fn alias(c: &Ctx) -> Result<Vec<Value>> {
    Ok(vec![Value::from(c.alias)])
}

/// `app_version`·`schema_version` — `schema_meta`(1행). 모양 검사에 걸리면 `null`.
pub fn versions(c: &Ctx) -> Result<Vec<Value>> {
    let row: Option<(i64, String)> = c
        .conn
        .query_row("SELECT schema_version, app_version FROM schema_meta WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .map(Some)
        .or_else(|e| if matches!(e, rusqlite::Error::QueryReturnedNoRows) { Ok(None) } else { Err(e) })?;
    Ok(match row {
        Some((schema, app)) => vec![
            if vocab::is_app_version(&app) { Value::from(app) } else { Value::Null },
            if (1..=9999).contains(&schema) { int(schema) } else { Value::Null },
        ],
        None => vec![Value::Null, Value::Null],
    })
}

/// `os_build` — **이 PC 의 행**(`devices WHERE is_self = 1`)만 읽는다. 상대 기기 행의 값은 읽지 않는다(상대가 보낸 글자).
pub fn os_build(c: &Ctx) -> Result<Vec<Value>> {
    let v: Option<String> = c
        .conn
        .query_row("SELECT os_build FROM devices WHERE is_self = 1 LIMIT 1", [], |r| r.get::<_, Option<String>>(0))
        .or_else(|e| if matches!(e, rusqlite::Error::QueryReturnedNoRows) { Ok(None) } else { Err(e) })?;
    Ok(vec![v.filter(|s| vocab::is_os_build(s)).map_or(Value::Null, Value::from)])
}

/// `first_run_ms`(`first_run` 행 — 없으면 null)·`first_sample_ms`·`observed_days_7`(Q-17 변형: 10분 구간 36개 이상인 날의 수).
pub fn install(c: &Ctx) -> Result<Vec<Value>> {
    let first_run = c.all_time("SELECT MIN(ts_ms) FROM event_log WHERE kind = 'first_run'")?;
    let first_sample = c.all_time("SELECT MIN(ts_ms) FROM resource_samples")?;
    let observed = c.count(
        "SELECT COUNT(*) FROM (SELECT strftime('%Y-%m-%d', ts_ms / 1000, 'unixepoch', 'localtime') AS d, COUNT(DISTINCT ts_ms / 600000) AS blocks \
         FROM resource_samples WHERE ts_ms >= ?1 AND ts_ms < ?2 GROUP BY d HAVING blocks >= 36)",
    )?;
    Ok(vec![opt(first_run), opt(first_sample), int(observed)])
}

/// `vsr_mode`·`vsr_cleanup`·`vsr_cloud` — Q-01 을 창 `[from, to)` 로.
pub fn vsr(c: &Ctx) -> Result<Vec<Value>> {
    let sql = "WITH mode_events AS ( \
           SELECT mode_runs.id FROM mode_runs \
           WHERE mode_runs.state IN ('active', 'reverted') AND mode_runs.failed_count = 0 AND mode_runs.recovered_at_ms IS NULL \
             AND mode_runs.commit_before_bytes - mode_runs.commit_after_bytes >= 268435456 \
             AND mode_runs.applied_at_ms >= ?1 AND mode_runs.applied_at_ms < ?2 \
         ), cleanup_events AS ( \
           SELECT cleanup_items.scan_id FROM cleanup_items \
           LEFT JOIN quarantine_ledger ON quarantine_ledger.id = cleanup_items.ledger_id \
           WHERE cleanup_items.result = 'ok' AND cleanup_items.executed_at_ms >= ?1 AND cleanup_items.executed_at_ms < ?2 \
           GROUP BY cleanup_items.scan_id \
           HAVING SUM(CASE \
                        WHEN cleanup_items.executed_action = 'deleted' THEN cleanup_items.size_bytes \
                        WHEN cleanup_items.executed_action = 'quarantined' AND quarantine_ledger.same_volume = 0 THEN cleanup_items.size_bytes \
                        ELSE 0 END) >= 1073741824 \
         ), cloud_events AS ( \
           SELECT cloud_actions.id FROM cloud_actions \
           WHERE cloud_actions.action_type = 'set_online_only' AND cloud_actions.result IN ('verified', 'partial') \
             AND cloud_actions.verified_freed_bytes >= 1073741824 \
             AND cloud_actions.verified_at_ms >= ?1 AND cloud_actions.verified_at_ms < ?2 \
         ) \
         SELECT (SELECT COUNT(*) FROM mode_events), (SELECT COUNT(*) FROM cleanup_events), (SELECT COUNT(*) FROM cloud_events)";
    let (a, b, d): (i64, i64, i64) =
        c.conn.query_row(sql, params![c.from_ms, c.now_ms], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(vec![int(a), int(b), int(d)])
}

/// 03 §4.3 `alerts.acted_run_id`(알림을 눌러 모드를 실행했을 때 그 실행을 잇는 칸)를 **쓰는 기능이 아직 없다** — 그래서 `im1_acted` 는 0 이 아니라
/// `null`(측정할 근거가 없음)이다. 쓰는 기능이 생기면 이 값을 `true` 로 바꾼다(`tests/summary_null_fields.rs` 가 소스에서 쓰는 곳이 생겼는지 본다).
pub const ACTED_RUN_ID_RECORDED: bool = false;
/// 같은 뜻 — `alerts.muted_until_ms`(알림 음소거)는 R1 에 만들지 않았다(`alerts/mod.rs` 머리말) — `alerts_by_day[…].muted` 는 `null`.
pub const MUTE_RECORDED: bool = false;

/// `im1_alerts`·`im1_acted` — 압박 알림(`pressure_commit`) 수와 그중 모드 실행으로 이어진 수([`ACTED_RUN_ID_RECORDED`] 가 거짓이면 `null`).
pub fn im1(c: &Ctx) -> Result<Vec<Value>> {
    let all = c.count("SELECT COUNT(*) FROM alerts WHERE rule_key = 'pressure_commit' AND created_at_ms >= ?1 AND created_at_ms < ?2")?;
    let acted = if ACTED_RUN_ID_RECORDED {
        int(c.count(
            "SELECT COUNT(*) FROM alerts WHERE rule_key = 'pressure_commit' AND acted_run_id IS NOT NULL AND created_at_ms >= ?1 AND created_at_ms < ?2",
        )?)
    } else {
        Value::Null
    };
    Ok(vec![int(all), acted])
}

/// `im2_runs`·`im2_clean`·`im2_median_freed_bytes` — 창 안에 시작한 모드 실행 수·깨끗한 완결 수·회수량 중앙값(Q-02).
pub fn im2(c: &Ctx) -> Result<Vec<Value>> {
    let runs = c.count("SELECT COUNT(*) FROM mode_runs WHERE started_at_ms >= ?1 AND started_at_ms < ?2")?;
    let clean = c.count(
        "SELECT COUNT(*) FROM mode_runs WHERE failed_count = 0 AND state IN ('active', 'reverted') AND started_at_ms >= ?1 AND started_at_ms < ?2",
    )?;
    let median: Option<f64> = c.conn.query_row(
        "WITH freed AS ( \
           SELECT commit_before_bytes - commit_after_bytes AS freed_bytes FROM mode_runs \
           WHERE commit_before_bytes IS NOT NULL AND commit_after_bytes IS NOT NULL AND state IN ('active', 'reverted') \
             AND started_at_ms >= ?1 AND started_at_ms < ?2 \
         ), ranked AS ( \
           SELECT freed_bytes, ROW_NUMBER() OVER (ORDER BY freed_bytes) AS rank_no, COUNT(*) OVER () AS total_rows FROM freed \
         ) \
         SELECT AVG(freed_bytes) FROM ranked WHERE rank_no IN ((total_rows + 1) / 2, (total_rows + 2) / 2)",
        params![c.from_ms, c.now_ms],
        |r| r.get(0),
    )?;
    Ok(vec![int(runs), int(clean), median.map_or(Value::Null, |m| int(m.round() as i64))])
}

/// `im3_scans_done`·`im3_scans_executed` — 끝난 정리 훑기 수와 실행으로 이어진 수(Q-03, 창 안에 시작한 훑기).
pub fn im3(c: &Ctx) -> Result<Vec<Value>> {
    let done = c.count("SELECT COUNT(*) FROM cleanup_scans WHERE status = 'done' AND started_at_ms >= ?1 AND started_at_ms < ?2")?;
    let executed = c.count(
        "SELECT COUNT(*) FROM cleanup_scans WHERE status = 'done' AND started_at_ms >= ?1 AND started_at_ms < ?2 \
         AND EXISTS (SELECT 1 FROM cleanup_items WHERE cleanup_items.scan_id = cleanup_scans.id AND cleanup_items.result = 'ok')",
    )?;
    Ok(vec![int(done), int(executed)])
}

/// `im4_trusted_devices` — 연결된 기기 **수**(Q-04). 이름·주소·MAC 은 읽지 않는다.
pub fn im4(c: &Ctx) -> Result<Vec<Value>> {
    Ok(vec![int(c.all_time("SELECT COUNT(*) FROM devices WHERE trust_state = 'trusted'")?.unwrap_or(0))])
}

/// `alerts_by_day` — 날짜별 압박 알림 수·억제 수·해제 수·음소거 수(Q-12, 창 안). 음소거는 [`MUTE_RECORDED`] 가 거짓이면 `null`.
pub fn alerts_by_day(c: &Ctx) -> Result<Vec<Value>> {
    let mut stmt = c.conn.prepare(
        "SELECT strftime('%Y-%m-%d', created_at_ms / 1000, 'unixepoch', 'localtime') AS d, COUNT(*), COALESCE(SUM(suppressed_count), 0), \
                SUM(CASE WHEN state = 'dismissed' THEN 1 ELSE 0 END), SUM(CASE WHEN muted_until_ms IS NOT NULL THEN 1 ELSE 0 END) \
         FROM alerts WHERE rule_key = 'pressure_commit' AND created_at_ms >= ?1 AND created_at_ms < ?2 GROUP BY d ORDER BY d",
    )?;
    let mut out = Object::new();
    let mut rows = stmt.query(params![c.from_ms, c.now_ms])?;
    while let Some(r) = rows.next()? {
        let day: Option<String> = r.get(0)?;
        let Some(day) = day.filter(|d| vocab::is_day_label(d)) else { continue };
        out.insert(
            day,
            Value::object([
                ("alerts", int(r.get(1)?)),
                ("suppressed", int(r.get(2)?)),
                ("dismissed", int(r.get(3)?)),
                ("muted", if MUTE_RECORDED { int(r.get(4)?) } else { Value::Null }),
            ]),
        );
    }
    Ok(vec![Value::Object(out)])
}

/// 끊김 표시의 증상 글자 → 고정 어휘 5종 중 하나(글자가 아니거나 어휘 밖이면 `other`, 없으면 `unspecified`).
fn symptom_bucket(v: &SqlValue) -> &'static str {
    match v {
        SqlValue::Null => "unspecified",
        SqlValue::Text(s) => GLITCH_SYMPTOMS.iter().find(|k| **k == s.as_str()).copied().unwrap_or("other"),
        _ => "other",
    }
}

/// `glitch_count`·`glitch_by_symptom` — 창 안의 끊김 표시 수와 증상별 건수(Q-20). 5개 키는 늘 모두 있다.
pub fn glitches(c: &Ctx) -> Result<Vec<Value>> {
    let mut stmt = c.conn.prepare(
        "SELECT CASE WHEN json_valid(detail_json) THEN json_extract(detail_json, '$.symptom') END AS symptom, COUNT(*) \
         FROM event_log WHERE kind = 'glitch_marker' AND ts_ms >= ?1 AND ts_ms < ?2 GROUP BY symptom",
    )?;
    let mut counts = [0i64; 5];
    let mut total = 0i64;
    let mut rows = stmt.query(params![c.from_ms, c.now_ms])?;
    while let Some(r) = rows.next()? {
        let symptom: SqlValue = r.get(0)?;
        let n: i64 = r.get(1)?;
        let bucket = symptom_bucket(&symptom);
        if let Some(i) = GLITCH_SYMPTOMS.iter().position(|k| *k == bucket) {
            counts[i] += n;
        }
        total += n;
    }
    let map = GLITCH_SYMPTOMS.iter().zip(counts).map(|(k, n)| (*k, int(n)));
    Ok(vec![int(total), Value::object(map)])
}

/// `use_days_14` — 최근 14일 중 사용한 날 수(Q-07 의 구간 변형. 원격이 일으킨 실행·정리와 `summary_exported` 는 세지 않는다).
pub fn use_days(c: &Ctx) -> Result<Vec<Value>> {
    let n: i64 = c.conn.query_row(
        "SELECT COUNT(DISTINCT day_label) FROM ( \
           SELECT strftime('%Y-%m-%d', started_at_ms / 1000, 'unixepoch', 'localtime') AS day_label FROM mode_runs \
             WHERE trigger_source <> 'remote' AND started_at_ms >= ?1 AND started_at_ms < ?2 \
           UNION ALL \
           SELECT strftime('%Y-%m-%d', cleanup_items.executed_at_ms / 1000, 'unixepoch', 'localtime') FROM cleanup_items \
             JOIN cleanup_scans ON cleanup_scans.id = cleanup_items.scan_id \
             WHERE cleanup_items.executed_at_ms >= ?1 AND cleanup_items.executed_at_ms < ?2 AND cleanup_scans.requested_by_device_id IS NULL \
           UNION ALL \
           SELECT strftime('%Y-%m-%d', ts_ms / 1000, 'unixepoch', 'localtime') FROM event_log \
             WHERE actor = 'user' AND kind <> 'summary_exported' AND ts_ms >= ?1 AND ts_ms < ?2 \
           UNION ALL \
           SELECT strftime('%Y-%m-%d', ts_ms / 1000, 'unixepoch', 'localtime') FROM app_self_samples \
             WHERE dashboard_open = 1 AND ts_ms >= ?1 AND ts_ms < ?2)",
        params![c.from14_ms(), c.now_ms],
        |r| r.get(0),
    )?;
    Ok(vec![int(n)])
}

/// `self_cost_by_day` — 대시보드를 닫은 표본(가동 10분 이후)의 날짜별 평균·최대 Private WS 와 평균 CPU(Q-08, 창 안).
pub fn self_cost(c: &Ctx) -> Result<Vec<Value>> {
    let mut stmt = c.conn.prepare(
        "SELECT strftime('%Y-%m-%d', ts_ms / 1000, 'unixepoch', 'localtime') AS d, AVG(private_working_set_bytes), \
                MAX(private_working_set_bytes), AVG(cpu_percent) \
         FROM app_self_samples WHERE dashboard_open = 0 AND uptime_ms >= 600000 AND ts_ms >= ?1 AND ts_ms < ?2 GROUP BY d ORDER BY d",
    )?;
    let mut out = Object::new();
    let mut rows = stmt.query(params![c.from_ms, c.now_ms])?;
    while let Some(r) = rows.next()? {
        let day: Option<String> = r.get(0)?;
        let Some(day) = day.filter(|d| vocab::is_day_label(d)) else { continue };
        let avg: Option<f64> = r.get(1)?;
        let max: Option<i64> = r.get(2)?;
        let cpu: Option<f64> = r.get(3)?;
        out.insert(
            day,
            Value::object([
                ("avg_pws_bytes", avg.map_or(Value::Null, |v| int(v.round() as i64))),
                ("max_pws_bytes", opt(max)),
                ("avg_cpu_percent", cpu.map_or(Value::Null, |v| vocab::float(v, 2))),
            ]),
        );
    }
    Ok(vec![Value::Object(out)])
}

/// `commit_ratio_p90_calm`(Q-10 — 모드가 꺼져 있고 끊김 표시 앞 10분~뒤 5분이 아닌 표본의 90백분위)·`commit_limit_distinct`(Q-09), 창 안.
pub fn commit(c: &Ctx) -> Result<Vec<Value>> {
    let p90: Option<f64> = c.conn.query_row(
        "WITH calm AS ( \
           SELECT commit_used_bytes * 1.0 / commit_limit_bytes AS commit_ratio FROM resource_samples \
           WHERE ts_ms >= ?1 AND ts_ms < ?2 AND commit_limit_bytes > 0 AND active_run_id IS NULL \
             AND NOT EXISTS (SELECT 1 FROM event_log WHERE event_log.kind = 'glitch_marker' \
                             AND resource_samples.ts_ms BETWEEN event_log.ts_ms - 600000 AND event_log.ts_ms + 300000) \
         ), ranked AS ( \
           SELECT commit_ratio, ROW_NUMBER() OVER (ORDER BY commit_ratio) AS rank_no, COUNT(*) OVER () AS total_rows FROM calm \
         ) \
         SELECT MIN(commit_ratio) FROM ranked WHERE rank_no >= total_rows * 0.9",
        params![c.from_ms, c.now_ms],
        |r| r.get(0),
    )?;
    let distinct = c.count("SELECT COUNT(DISTINCT commit_limit_bytes) FROM resource_samples WHERE ts_ms >= ?1 AND ts_ms < ?2")?;
    Ok(vec![p90.map_or(Value::Null, |v| vocab::float(v, 4)), int(distinct)])
}

/// `disk_free_first_bytes`·`disk_free_last_bytes` — 창 안 첫·끝 표본의 디스크 여유(Q-14).
pub fn disk_free(c: &Ctx) -> Result<Vec<Value>> {
    let first = c.one_i64(
        "SELECT disk_free_bytes FROM resource_samples WHERE ts_ms >= ?1 AND ts_ms < ?2 AND disk_free_bytes IS NOT NULL \
         ORDER BY ts_ms ASC, id ASC LIMIT 1",
    );
    let last = c.one_i64(
        "SELECT disk_free_bytes FROM resource_samples WHERE ts_ms >= ?1 AND ts_ms < ?2 AND disk_free_bytes IS NOT NULL \
         ORDER BY ts_ms DESC, id DESC LIMIT 1",
    );
    // 행이 없으면 `query_row` 가 `QueryReturnedNoRows` — 근거 없음 = null
    let none = |r: Result<Option<i64>>| match r {
        Ok(v) => Ok(opt(v)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(Value::Null),
        Err(e) => Err(e),
    };
    Ok(vec![none(first)?, none(last)?])
}

/// `guardrails` — 가드레일 질의 13행(Q-18)의 0/1(전체 기간 — 한 건이라도 있었으면 1).
pub fn guardrails(c: &Ctx) -> Result<Vec<Value>> {
    let mut out = Object::new();
    for (key, sql) in vocab::GUARDRAILS {
        let n: i64 = c.conn.query_row(sql, [], |r| r.get(0))?;
        out.insert(key.to_owned(), int(i64::from(n > 0)));
    }
    Ok(vec![Value::Object(out)])
}

/// `optimize_trim_runs`·`optimize_close_runs` — 창 안의 일괄 최적화 ①(작업 집합 줄이기 — 상태 `completed`)·②(앱 닫기 — 그 밖의 상태) 실행 수.
/// 프로그램 이름은 읽지 않는다.
pub fn optimize(c: &Ctx) -> Result<Vec<Value>> {
    let base = "SELECT COUNT(*) FROM mode_runs JOIN mode_presets ON mode_presets.id = mode_runs.preset_id \
                WHERE mode_presets.kind = 'optimize' AND mode_runs.started_at_ms >= ?1 AND mode_runs.started_at_ms < ?2";
    let trim = c.count(&format!("{base} AND mode_runs.state = 'completed'"))?;
    let close = c.count(&format!("{base} AND mode_runs.state <> 'completed'"))?;
    Ok(vec![int(trim), int(close)])
}

/// `remote_actions_received` — 창 안에 이 PC 가 받은 원격 정리 실행·재시작/절전 요청 수(메시지 종류 2개 고정, 요청 기기는 읽지 않는다).
pub fn remote_actions(c: &Ctx) -> Result<Vec<Value>> {
    let mut stmt = c.conn.prepare(
        "SELECT CASE WHEN json_valid(detail_json) THEN json_extract(detail_json, '$.type') END AS t, COUNT(*) \
         FROM event_log WHERE kind = 'remote_request' AND ts_ms >= ?1 AND ts_ms < ?2 GROUP BY t",
    )?;
    let mut counts = [0i64; 2];
    let mut rows = stmt.query(params![c.from_ms, c.now_ms])?;
    while let Some(r) = rows.next()? {
        let t: SqlValue = r.get(0)?;
        let n: i64 = r.get(1)?;
        if let SqlValue::Text(s) = t
            && let Some(i) = REMOTE_TYPES.iter().position(|k| *k == s.as_str())
        {
            counts[i] += n;
        }
    }
    Ok(vec![Value::object(REMOTE_TYPES.iter().zip(counts).map(|(k, n)| (*k, int(n))))])
}

/// `startup_median_ms` — 막대 첫 표시까지 시작 시간 중앙값(Q-19, 전체 기간 — `startup_timing` 은 180일 보존). 기록이 없으면 null.
pub fn startup(c: &Ctx) -> Result<Vec<Value>> {
    let median: Option<f64> = c.conn.query_row(
        "WITH starts AS ( \
           SELECT CAST(json_extract(detail_json, '$.startup_ms') AS INTEGER) AS startup_ms FROM event_log \
           WHERE kind = 'startup_timing' AND json_valid(detail_json) AND json_extract(detail_json, '$.stage') = 'bar_first_paint' \
         ), ranked AS ( \
           SELECT startup_ms, ROW_NUMBER() OVER (ORDER BY startup_ms) AS rank_no, COUNT(*) OVER () AS total_rows FROM starts \
           WHERE startup_ms IS NOT NULL \
         ) \
         SELECT AVG(startup_ms) FROM ranked WHERE rank_no IN ((total_rows + 1) / 2, (total_rows + 2) / 2)",
        [],
        |r| r.get(0),
    )?;
    Ok(vec![median.map_or(Value::Null, |m| int(m.round() as i64))])
}

/// `im5_wake_*` 4개 — 창 안의 깨우기 결과 건수(Q-24). 어휘 밖 결과는 `unknown` 으로 센다. 대상 기기(`subject`)는 읽지 않는다.
pub fn wake(c: &Ctx) -> Result<Vec<Value>> {
    const OUTCOMES: [&str; 4] = ["connected", "powered_no_session", "no_signal", "unknown"];
    let mut stmt = c.conn.prepare(
        "SELECT CASE WHEN json_valid(detail_json) THEN json_extract(detail_json, '$.outcome') END AS outcome, COUNT(*) \
         FROM event_log WHERE kind = 'wake_result' AND ts_ms >= ?1 AND ts_ms < ?2 GROUP BY outcome",
    )?;
    let mut counts = [0i64; 4];
    let mut rows = stmt.query(params![c.from_ms, c.now_ms])?;
    while let Some(r) = rows.next()? {
        let o: SqlValue = r.get(0)?;
        let n: i64 = r.get(1)?;
        let i = match &o {
            SqlValue::Text(s) => OUTCOMES.iter().position(|k| *k == s.as_str()).unwrap_or(3),
            _ => 3,
        };
        counts[i] += n;
    }
    Ok(counts.into_iter().map(int).collect())
}

/// `countdown_cancelled_count`·`auto_applied_runs` — 창 안의 자동 실행 카운트다운 취소 수와 자동 실행 수(Q-23).
pub fn countdown(c: &Ctx) -> Result<Vec<Value>> {
    let cancelled = c.count("SELECT COUNT(*) FROM event_log WHERE kind = 'countdown_cancelled' AND ts_ms >= ?1 AND ts_ms < ?2")?;
    let auto = c.count("SELECT COUNT(*) FROM mode_runs WHERE auto_applied = 1 AND started_at_ms >= ?1 AND started_at_ms < ?2")?;
    Ok(vec![int(cancelled), int(auto)])
}

/// `quarantine_detached_alerts` — 창 안의 "보관함 드라이브 분리" 알림 수.
pub fn detached(c: &Ctx) -> Result<Vec<Value>> {
    Ok(vec![int(c.count(
        "SELECT COUNT(*) FROM alerts WHERE rule_key = 'quarantine_volume_detached' AND created_at_ms >= ?1 AND created_at_ms < ?2",
    )?)])
}

/// `sensor_nonnull_ratio` — E1 계측 5종 각각의 비-NULL 비율(Q-21, 창 안). 표본이 없으면 5개 모두 null. 원시 값은 올리지 않는다.
pub fn sensors(c: &Ctx) -> Result<Vec<Value>> {
    let (total, counts): (i64, [i64; 5]) = c.conn.query_row(
        "SELECT COUNT(*), COUNT(page_input_per_sec), COUNT(disk_queue_length), COUNT(gpu_util_percent), COUNT(net_recv_bytes_per_sec), \
                COUNT(net_sent_bytes_per_sec) FROM resource_samples WHERE ts_ms >= ?1 AND ts_ms < ?2",
        params![c.from_ms, c.now_ms],
        |r| Ok((r.get(0)?, [r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?])),
    )?;
    let map = SENSORS.iter().zip(counts).map(|(k, n)| (*k, if total > 0 { vocab::float(n as f64 / total as f64, 4) } else { Value::Null }));
    Ok(vec![Value::object(map)])
}
