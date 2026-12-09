//! 로컬 상태 읽기 도우미 (R5-T6b — `state_request`·`cleanup_summary_request` 응답, 사양 §8.1).
//!
//! 앱 공급원(`pcdeck::app::startup::peer_info`)이 [`super::LocalInfo`] 를 채울 때 쓰는 **읽기 전용** 함수들. 다른 모듈이 이미 DB 에
//! 써 둔 값만 읽는다(쓰기 0) — 수집기의 `resource_samples`, 모드 엔진의 `mode_runs`, 저장공간 엔진의 `cleanup_scans`·
//! `cleanup_items`. 값이 없거나 낡았으면 `None`/빈 목록(0 으로 꾸미지 않음). 경로·파일 이름·프로그램 이름은 돌려주지 않는다.

use rusqlite::OptionalExtension;

use super::CategorySum;
use crate::db::Database;
use crate::error::ErrorCode;

/// CPU 표본이 "지금 값" 으로 통하는 여유(표본 간격 × 2 에 더함).
pub const CPU_FRESH_SLACK_MS: i64 = 30_000;

/// 수집기가 쓴 마지막 시스템 CPU 사용률(0~100 정수, 반올림). 표본이 없거나, `sample_interval_sec` × 2 + 30초보다 오래됐거나(수집기가
/// 멈춤), 그 표본의 CPU 가 NULL(첫 표본 — 앞 표본이 없어 계산 불가)이면 `None`.
pub fn latest_system_cpu(db: &Database, now_ms: i64) -> Option<u32> {
    let conn = db.conn();
    let interval_sec: i64 =
        crate::settings::store::entry(conn, "sample_interval_sec").ok().and_then(|e| e.value.parse().ok()).unwrap_or(60);
    let (ts, cpu): (i64, Option<f64>) = conn
        .query_row("SELECT ts_ms, cpu_percent FROM resource_samples ORDER BY id DESC LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .ok()
        .flatten()?;
    let age = now_ms.saturating_sub(ts);
    if !(0..=interval_sec.saturating_mul(2_000).saturating_add(CPU_FRESH_SLACK_MS)).contains(&age) {
        return None;
    }
    let c = cpu?;
    // 0~100 으로 자른 뒤라 u32 변환은 손실 없음.
    c.is_finite().then(|| c.round().clamp(0.0, 100.0) as u32)
}

/// 지금 켜져 있는 모드 실행의 이름(모드 엔진 기준 — `modes::store::active_run_for_sample`). 없으면 `None` = "켜진 모드 없음".
pub fn active_mode_name(db: &Database) -> Option<String> {
    let conn = db.conn();
    let id = crate::modes::store::active_run_for_sample(conn).ok().flatten()?;
    let run = crate::modes::store::get_run(conn, id).ok().flatten()?;
    (!run.preset_name.trim().is_empty()).then_some(run.preset_name)
}

/// 저장공간 요약 = 마지막으로 **끝난** `rules` 스캔의 분류별 합(이미 실행된 항목 제외). 스캔이 없으면 빈 목록. 원격 요청이 스캔을
/// 시작하지 않는다(§8.1 — 합계만). `remote_executable_bytes` 는 0: R5 에는 원격 정리 스위치(`allow_remote_cleanup`)를 켜는 화면이
/// 없다(R5b 에서 정의).
pub fn last_rules_summary(db: &Database) -> Result<Vec<CategorySum>, ErrorCode> {
    let conn = db.conn();
    let scan: Option<i64> = conn
        .query_row("SELECT id FROM cleanup_scans WHERE scope = 'rules' AND status = 'done' ORDER BY id DESC LIMIT 1", [], |r| r.get(0))
        .optional()
        .map_err(|_| ErrorCode::Internal)?;
    let Some(scan) = scan else { return Ok(Vec::new()) };
    let mut st = conn
        .prepare(
            "SELECT category, COALESCE(SUM(size_bytes), 0), COUNT(*) FROM cleanup_items \
             WHERE scan_id = ?1 AND executed_action IS NULL GROUP BY category ORDER BY category",
        )
        .map_err(|_| ErrorCode::Internal)?;
    let rows = st
        .query_map([scan], |r| {
            Ok(CategorySum {
                category: r.get(0)?,
                bytes: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                count: u64::try_from(r.get::<_, i64>(2)?).unwrap_or(0),
                remote_executable_bytes: 0,
            })
        })
        .map_err(|_| ErrorCode::Internal)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|_| ErrorCode::Internal)
}
