//! 원격 정리 허용 판정 (R12-T5, SPEC-R12 §10 M-6 · 03 F-00.18 · F-19.3~19.5) — 연결된 내 기기가 요청한 정리에서 **어느 규칙의
//! 항목을 실행할 수 있는가**의 유일한 판정.
//!
//! 허용 = **v1.1 규칙 ID 고정 목록([`REMOTE_CLEANUP_RULE_KEYS`] — 코드 상수)** AND `cleanup_rules` 행의
//! `builtin=1 AND grade='safe' AND kind='regenerable_delete' AND scope='user'`(이중 조건). 거부 목록(속성)만 보면 앞으로
//! `grade='safe'` 로 잘못 넣은 새 규칙이 자동으로 원격 대상이 된다 — 그래서 허용 목록 상수를 함께 본다. 새 규칙은 이 상수에 넣지
//! 않는 한 원격 불가다. R12 새 규칙 3개(`thumbcache`·`crashdumps_user`·`recycle_bin_empty`)는 넣지 않는다(F-35.3·불변식 6).
//!
//! 고정 목록 = 03 §3.4.1 A 의 직접 삭제 규칙 중 `user_temp` 를 뺀 5개(F-19.3 · K-49 ④ "원격 정리에서는 `user_temp` 를 실행하지
//! 않는다"). 클라우드 온라인 전용 항목(규칙 없음 — `verified` 루트의 `recommended=1`)은 규칙 판정이 아니라 F-19.3 그대로다(이 모듈
//! 밖, R5b).
//!
//! 이 모듈은 **읽기만** 한다(DB 조회). 실행 경로(`storage::exec`)와 위험 확인(`storage::risk`)을 부르지 않는다 — 원격 처리기 자리에서
//! 정리 실행을 부르면 정리 경로 검사기 ⓖ 가 막는다. R5b(원격 정리 실행)는 아직 없다: 이 판정이 그 회차가 쓸 자리다.

use rusqlite::{Connection, params};

/// v1.1 원격 정리 허용 규칙 고정 목록(코드 상수). 바꾸려면 원장 줄 + security-head 검토.
pub const REMOTE_CLEANUP_RULE_KEYS: [&str; 5] = ["npm_cache", "pip_cache", "yarn_cache", "nuget_http_cache", "chromium_cache"];

/// 규칙 한 행이 원격 정리 대상인가(고정 목록 AND 속성). 인자는 DB 행 글자 그대로.
pub fn remote_rule_allowed(rule_key: &str, builtin: bool, kind: &str, grade: &str, scope: &str) -> bool {
    REMOTE_CLEANUP_RULE_KEYS.contains(&rule_key) && builtin && kind == "regenerable_delete" && grade == "safe" && scope == "user"
}

/// 원격 실행 가능한 규칙 항목 하나(경로 없음 — 원격 메시지에 경로를 싣지 않는다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemoteItem {
    pub item_id: i64,
    pub size_bytes: u64,
}

/// 스캔 하나에서 원격 정리가 실행할 수 있는 **규칙** 항목: 아직 실행 안 됨 · `recommended=1` · `proposed_action='delete_regenerable'` ·
/// 그 항목의 규칙 행이 [`remote_rule_allowed`]. 규칙 속성은 DB 행을 읽는다(손으로 바꾼 등급도 그대로 — 고정 목록이 마지막으로 막는다).
pub fn remote_rule_items(conn: &Connection, scan_id: i64) -> rusqlite::Result<Vec<RemoteItem>> {
    let mut st = conn.prepare(
        "SELECT i.id, i.size_bytes, r.rule_key, r.builtin, r.kind, r.grade, r.scope \
         FROM cleanup_items i JOIN cleanup_rules r ON r.id = i.rule_id \
         WHERE i.scan_id = ?1 AND i.executed_action IS NULL AND i.recommended = 1 AND i.proposed_action = 'delete_regenerable' \
         ORDER BY i.id",
    )?;
    let rows = st.query_map(params![scan_id], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, size, key, builtin, kind, grade, scope) = row?;
        if remote_rule_allowed(&key, builtin == 1, &kind, &grade, &scope) {
            out.push(RemoteItem { item_id: id, size_bytes: u64::try_from(size).unwrap_or(0) });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_list_and_attributes_both_required() {
        assert!(remote_rule_allowed("npm_cache", true, "regenerable_delete", "safe", "user"));
        assert!(!remote_rule_allowed("user_temp", true, "regenerable_delete", "safe", "user"), "K-49 ④");
        for key in ["thumbcache", "crashdumps_user", "recycle_bin_empty"] {
            assert!(!remote_rule_allowed(key, true, "regenerable_delete", "safe", "user"), "새 규칙은 속성이 맞아도 불가: {key}");
        }
        assert!(!remote_rule_allowed("npm_cache", true, "regenerable_delete", "caution", "user"));
        assert!(!remote_rule_allowed("npm_cache", true, "regenerable_delete", "safe", "machine"));
        assert!(!remote_rule_allowed("npm_cache", true, "quarantine_move", "safe", "user"));
        assert!(!remote_rule_allowed("npm_cache", false, "regenerable_delete", "safe", "user"));
    }
}
