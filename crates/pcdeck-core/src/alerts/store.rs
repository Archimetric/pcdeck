//! `alerts` 행 읽기·쓰기 (03 §4.3 DDL 컬럼 그대로). 상태 전이는 03 §4.4 그림의 화살표만 쓴다:
//! `open → expired | dismissed | snoozed`, 그리고 `snoozed → dismissed`([닫기] — 미룬 행을 사용자가 닫음).
//! 전이 조건은 `WHERE state = …` 로 걸어 이미 다른 상태인 행을 덮어쓰지 않는다(반환 = 바뀐 행이 있었나).

use super::rule::{OpenAlert, RuleSpec};
use crate::i18n::{self, Lang};
use crate::json::{self, Value};
use rusqlite::{Connection, OptionalExtension, params};

/// 새 `open` 행. 반환 = id. `message` 칸에는 글자가 아니라 문구 키 + 인자(JSON)를 넣는다(SPEC-R13 D-3 — [`encode_message`]).
pub fn insert_open(conn: &Connection, spec: &RuleSpec, now: i64) -> rusqlite::Result<i64> {
    insert_open_with(conn, spec, now, &[])
}

/// [`insert_open`] 에 본문 인자를 붙인 것(예: 설정 되돌려짐 `{n}`). 인자 값은 숫자·짧은 열거 글자만 — 경로·이름을 넣지 않는다(F-00.8).
pub fn insert_open_with(conn: &Connection, spec: &RuleSpec, now: i64, args: &[(&str, &str)]) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO alerts (rule_key, severity, message, state, created_at_ms) VALUES (?1, ?2, ?3, 'open', ?4)",
        params![spec.key, spec.severity.as_str(), encode_message(spec.message_key, args), now],
    )?;
    Ok(conn.last_insert_rowid())
}

/// 그 행의 (규칙 키, 생성 시각) — 말풍선 동작이 행에서 규칙을 확인할 때.
pub fn rule_and_created(conn: &Connection, id: i64) -> rusqlite::Result<Option<(String, i64)>> {
    conn.query_row("SELECT rule_key, created_at_ms FROM alerts WHERE id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?))).optional()
}

/// `alerts.message` 에 저장하는 값 — `{"args":{…},"key":"문구 키"}` (SPEC-R13 D-3). 열을 더하지 않고 기존 `message` 칸을 쓴다:
/// 03 §4.3 DDL 이 그대로라 판 번호·옛 DB 이행이 없고, 옛 행(한국어 글자)과는 첫 글자 `{` 로 가른다(옛 문구는 `{` 로 시작하지 않는다).
/// 인자 값에 경로·시크릿을 넣지 않는다(F-00.8).
pub fn encode_message(key: &str, args: &[(&str, &str)]) -> String {
    let args = Value::object(args.iter().map(|(k, v)| (*k, Value::from(*v))));
    json::to_string(&Value::object([("key", Value::from(key)), ("args", args)]))
}

/// 저장된 `message` 를 그 언어로 푼다. 키 저장 행은 문구 표에서 찾아 인자를 채우고(표에 없으면 키 글자 그대로 — 누락이 보인다),
/// **옛 행(키 없음 — 한국어 글자 그대로 저장된 것)은 언어와 무관하게 저장된 글자 그대로** 돌려준다(이력이라 고치지 않는다 — D-3).
pub fn resolve_message(stored: &str, lang: Lang) -> String {
    match decode_message(stored) {
        Some((key, args)) => {
            let params: Vec<(&str, &str)> = args.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            i18n::format(&key, lang, &params)
        }
        None => stored.to_owned(),
    }
}

/// 키 저장 행이면 (키, 인자), 옛 행·모양이 다른 값이면 `None`.
fn decode_message(stored: &str) -> Option<(String, Vec<(String, String)>)> {
    if !stored.starts_with('{') {
        return None;
    }
    let v = json::parse(stored).ok()?;
    let key = v.get("key")?.as_str()?.to_owned();
    let args = v
        .get("args")?
        .as_object()?
        .iter()
        .filter_map(|(k, val)| val.as_str().map(|s| (k.clone(), s.to_owned())))
        .collect();
    Some((key, args))
}

/// 그 행의 알림 문구를 `lang` 으로 푼 것(없는 행 = `None`). 알림 말풍선·막대·목록이 행에서 문구를 읽을 때 쓴다.
pub fn message_of(conn: &Connection, id: i64, lang: Lang) -> rusqlite::Result<Option<String>> {
    let stored: Option<String> =
        conn.query_row("SELECT message FROM alerts WHERE id = ?1", params![id], |r| r.get(0)).optional()?;
    Ok(stored.map(|s| resolve_message(&s, lang)))
}

pub fn bump_suppressed(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    Ok(conn.execute("UPDATE alerts SET suppressed_count = suppressed_count + 1 WHERE id = ?1", params![id])? == 1)
}

/// `open` → `expired` (`expires_at_ms` = 만료한 시각).
pub fn expire(conn: &Connection, id: i64, now: i64) -> rusqlite::Result<bool> {
    Ok(conn.execute("UPDATE alerts SET state = 'expired', expires_at_ms = ?2 WHERE id = ?1 AND state = 'open'", params![id, now])? == 1)
}

/// `open`·`snoozed` → `dismissed`.
pub fn dismiss(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    Ok(conn.execute("UPDATE alerts SET state = 'dismissed' WHERE id = ?1 AND state IN ('open', 'snoozed')", params![id])? == 1)
}

/// `open` → `snoozed` (`snoozed_until_ms`). 이미 `snoozed` 면 끝 시각만 바꾼다(미룬 시각을 당기는 해제).
pub fn snooze(conn: &Connection, id: i64, until: i64) -> rusqlite::Result<bool> {
    Ok(conn.execute(
        "UPDATE alerts SET state = 'snoozed', snoozed_until_ms = ?2 WHERE id = ?1 AND state IN ('open', 'snoozed')",
        params![id, until],
    )? == 1)
}

/// 미룬 행의 추적 끝(꺼짐 구간 — R-045 #8). 03 §4.4 그림에 `snoozed → expired` 화살표가 없어 상태 글자는 `snoozed` 그대로 두고,
/// `expires_at_ms` = 끝난 시각, `snoozed_until_ms` = 비움으로 "더 기다리지 않음" 을 남긴다 — 다시 시작할 때 [`latest_active`] 가 거른다.
pub fn end_snoozed(conn: &Connection, id: i64, now: i64) -> rusqlite::Result<bool> {
    Ok(conn.execute(
        "UPDATE alerts SET expires_at_ms = ?2, snoozed_until_ms = NULL WHERE id = ?1 AND state = 'snoozed'",
        params![id, now],
    )? == 1)
}

/// 그 규칙의 마지막 행 (id, 생성 시각) — 쿨다운 기준 (`idx_alerts_rule`).
pub fn last_created(conn: &Connection, rule_key: &str) -> rusqlite::Result<Option<(i64, i64)>> {
    conn.query_row(
        "SELECT id, created_at_ms FROM alerts WHERE rule_key = ?1 ORDER BY created_at_ms DESC, id DESC LIMIT 1",
        params![rule_key],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
}

/// 다시 시작했을 때 이어받을 행: 그 규칙의 **가장 최근 행 하나만** 보고, 그 행이 `open` 이거나 추적이 끝나지 않은 `snoozed`
/// ([`end_snoozed`] 표시 없음)일 때만 돌려준다. 가장 최근 행이 끝났으면 더 오래된 행으로 거슬러 올라가지 않는다 — 옛 판이 끝 표시 없이
/// 남긴 미룬 행이 여러 개여도 끝난 알림을 하나씩 되살리지 않게(R-045 #8).
pub fn latest_active(conn: &Connection, rule_key: &str) -> rusqlite::Result<Option<OpenAlert>> {
    let newest = conn
        .query_row(
            "SELECT id, created_at_ms, state, snoozed_until_ms, expires_at_ms FROM alerts WHERE rule_key = ?1 \
             ORDER BY created_at_ms DESC, id DESC LIMIT 1",
            params![rule_key],
            |r| {
                let id: i64 = r.get(0)?;
                let created_at_ms: i64 = r.get(1)?;
                let state: String = r.get(2)?;
                let snoozed_until_ms: Option<i64> = r.get(3)?;
                let expires_at_ms: Option<i64> = r.get(4)?;
                Ok((id, created_at_ms, state, snoozed_until_ms, expires_at_ms))
            },
        )
        .optional()?;
    Ok(newest.and_then(|(id, created_at_ms, state, snoozed_until_ms, expires_at_ms)| match state.as_str() {
        "open" => Some(OpenAlert { id, created_at_ms, snoozed: false, snoozed_until_ms: None }),
        "snoozed" if expires_at_ms.is_none() => Some(OpenAlert { id, created_at_ms, snoozed: true, snoozed_until_ms }),
        _ => None,
    }))
}

/// 시험·진단용: (state, suppressed_count, expires_at_ms, snoozed_until_ms).
pub fn row_state(conn: &Connection, id: i64) -> rusqlite::Result<Option<(String, i64, Option<i64>, Option<i64>)>> {
    conn.query_row(
        "SELECT state, suppressed_count, expires_at_ms, snoozed_until_ms FROM alerts WHERE id = ?1",
        params![id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .optional()
}
