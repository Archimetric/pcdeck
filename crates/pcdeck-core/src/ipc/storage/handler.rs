//! IF-09 저장공간·격리·클라우드 명령 처리기 (R3-T4) — 해석된 명령 하나를 [`StorageService`] 에 넘기고 응답 `ok` 값을
//! 만든다. 바꾸는 일(스캔·실행·복원·비우기·온라인 전용·점검)은 전부 서비스의 F-03.18 잠금을 거친다(`storage/job.rs`);
//! 여기서 직접 하는 일은 DB **읽기**(항목·원장 목록·7일 변화)와 사용자 규칙 한 행 추가, WinDirStat 열기뿐이다.
//!
//! 화면 스레드에서 부르지 않는다(스캔·실행 시작은 바로 돌아오지만 복원·비우기·온라인 전용·점검·클라우드 미리보기는
//! 끝까지 걸린다 — 앱의 대시보드 작업 스레드에서). 예외: [`super::StorageAny::is_instant`] 인 `storage.status`·
//! `storage.cancel` 은 메모리만 읽어 화면 스레드에서 바로 답해도 된다.

use super::payload::{self, DiskTrend, ItemLine, ScanHead};
use super::windirstat;
use super::{StorageAny, StorageCommand};
use crate::error::{CoreError, ErrorCode};
use crate::ipc::cloud::CloudCommand;
use crate::ipc::quarantine::QuarantineCommand;
use crate::json::Value;
use crate::settings::defs::QUARANTINE_ROOT_KEY;
use crate::settings::{ApplyState, store as settings_store};
use crate::storage::job::{self, StorageService};
use crate::storage::pathguard::{check_local_drive, normalize};
use crate::storage::quarantine::check;
use crate::storage::quarantine::ledger;
use crate::storage::quarantine::vault::{self, VaultRefusal};
use crate::storage::rules::{self, AddRuleError};
use crate::storage::scan::ScanRequest;
use crate::storage::types::Category;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

/// 7일(F-03.19).
pub const TREND_WINDOW_MS: i64 = 7 * 86_400_000;

fn db_err(e: rusqlite::Error) -> CoreError {
    CoreError::localized(ErrorCode::Internal, crate::i18n::Msg::new("storage.record_read_failed").with("e", e.to_string()))
}

/// 명령 하나를 처리한다. `now` = 요청 시각(Unix ms).
pub fn handle(svc: &StorageService, command: StorageAny, now: i64) -> Result<Value, CoreError> {
    match command {
        StorageAny::Storage(c) => storage(svc, c, now),
        StorageAny::Quarantine(c) => quarantine(svc, c, now),
        StorageAny::Cloud(c) => cloud(svc, c, now),
    }
}

/// `storage.status` 값(메모리 + WinDirStat 감지 결과 — 감지는 호출자가 한 번 해 둔 값을 넘긴다).
pub fn status_value(svc: &StorageService, windirstat_available: bool) -> Value {
    payload::status(&svc.status(), windirstat_available, true, None)
}

/// 저장공간 엔진이 없을 때(안전 모드·루트 해석 실패)의 `storage.status` — 화면은 탭에 이유를 보이고 버튼을 끈다.
pub fn unavailable_status_value(why_ko: &str) -> Value {
    let empty = job::JobStatus {
        job: None,
        scan_id: None,
        bytes_seen: 0,
        entries_seen: 0,
        item_count: 0,
        truncated: false,
        started_at_ms: None,
        cancel_requested: false,
        last: None,
    };
    payload::status(&empty, false, false, Some((why_ko, why_ko)))
}

/// [`unavailable_status_value`] 의 언어 판 — 이유를 지금 언어와 한국어로 따로 싣는다(SPEC-R13 D-2, 앱 다리가 T-B4b 에서 옮겨 쓴다).
pub fn unavailable_status_of(e: &CoreError) -> Value {
    let empty = job::JobStatus {
        job: None,
        scan_id: None,
        bytes_seen: 0,
        entries_seen: 0,
        item_count: 0,
        truncated: false,
        started_at_ms: None,
        cancel_requested: false,
        last: None,
    };
    let now = e.message(crate::i18n::current());
    payload::status(&empty, false, false, Some((now.as_str(), e.message_ko.as_str())))
}

fn storage(svc: &StorageService, c: StorageCommand, now: i64) -> Result<Value, CoreError> {
    match c {
        StorageCommand::Scan { scope, root_path } => {
            let scan_id = svc.scan(ScanRequest { scope, root_path }, now)?;
            Ok(Value::object([("scan_id", Value::from(scan_id))]))
        }
        StorageCommand::Status => Ok(status_value(svc, windirstat::detect().is_some())),
        StorageCommand::Cancel => Ok(Value::object([("was_running", Value::from(svc.cancel()))])),
        StorageCommand::Items { scan_id: None, .. } => {
            svc.with_conn(|db| disk_trend(db.conn(), now).map(payload::trend_only).map_err(db_err))?
        }
        StorageCommand::Items { scan_id: Some(scan_id), category, offset, limit } => items(svc, scan_id, category, offset, limit, now),
        StorageCommand::Preview { scan_id, item_ids } => {
            let (p, refusal) = svc.preview(scan_id, &item_ids, now)?;
            Ok(payload::preview(&p, refusal))
        }
        StorageCommand::Execute { token, risk_token } => {
            let scan_id = svc.execute_with_risk(&token, risk_token.as_deref(), now)?;
            Ok(Value::object([("scan_id", Value::from(scan_id))]))
        }
        StorageCommand::ConfirmRisk { token } => {
            let risk_token = svc.confirm_risk(&token, now)?;
            Ok(Value::object([("risk_token", Value::from(risk_token))]))
        }
        StorageCommand::RuleAdd { path, category } => {
            let id = svc.with_conn(|db| -> Result<i64, CoreError> {
                let ctx = svc.rule_context(db.conn(), now)?;
                rules::add_user_rule(&ctx, db.conn(), &path, category).map_err(|e| match e {
                    AddRuleError::Refused(r) => CoreError::invalid_text(r.text().key),
                    AddRuleError::Db(d) => db_err(d),
                })
            })??;
            Ok(Value::object([("rule_id", Value::from(id))]))
        }
        StorageCommand::OpenWinDirStat { path } => open_windirstat(&path),
    }
}

fn open_windirstat(path: &Path) -> Result<Value, CoreError> {
    let p = normalize(path).map_err(|_| CoreError::invalid_text("storage.open.bad_shape"))?;
    check_local_drive(&p).map_err(|_| CoreError::invalid_text("storage.open.local_only"))?;
    if !p.as_path().is_dir() {
        return Err(CoreError::invalid_text("storage.open.not_found"));
    }
    let Some(exe) = windirstat::detect() else {
        return Err(CoreError::invalid_text("storage.open.windirstat_missing"));
    };
    windirstat::launch(&exe, p.as_path())
        .map_err(|e| CoreError::localized(ErrorCode::Internal, crate::i18n::Msg::new("storage.open.windirstat_failed").with("code", e.0.to_string())))?;
    Ok(Value::object([("launched", Value::from(true))]))
}

fn scan_head(conn: &Connection, scan_id: i64) -> rusqlite::Result<Option<ScanHead>> {
    conn.query_row(
        "SELECT id, scope, status, started_at_ms, finished_at_ms, bytes_seen, item_count FROM cleanup_scans WHERE id = ?1",
        params![scan_id],
        |r| {
            Ok(ScanHead {
                id: r.get(0)?,
                scope: r.get(1)?,
                status: r.get(2)?,
                started_at_ms: r.get(3)?,
                finished_at_ms: r.get(4)?,
                bytes_seen: r.get(5)?,
                item_count: r.get(6)?,
            })
        },
    )
    .optional()
}

/// F-03.19: 지금(가장 최근 표본)과 7일 전 무렵(그 시각 이후 첫 표본)의 시스템 드라이브 여유 공간.
pub fn disk_trend(conn: &Connection, now: i64) -> rusqlite::Result<Option<DiskTrend>> {
    let latest: Option<(i64, i64)> = conn
        .query_row(
            "SELECT ts_ms, disk_free_bytes FROM resource_samples WHERE disk_free_bytes IS NOT NULL ORDER BY ts_ms DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let then: Option<(i64, i64)> = conn
        .query_row(
            "SELECT ts_ms, disk_free_bytes FROM resource_samples WHERE disk_free_bytes IS NOT NULL AND ts_ms >= ?1 \
             ORDER BY ts_ms ASC LIMIT 1",
            params![now.saturating_sub(TREND_WINDOW_MS)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(match (latest, then) {
        (Some((now_ts, now_free)), Some((then_ts, then_free))) => {
            Some(DiskTrend { now_free_bytes: now_free, now_ts_ms: now_ts, then_free_bytes: then_free, then_ts_ms: then_ts })
        }
        _ => None,
    })
}

fn items(svc: &StorageService, scan_id: i64, category: Option<Category>, offset: u32, limit: u32, now: i64) -> Result<Value, CoreError> {
    let last = svc.last_scan(scan_id);
    svc.with_conn(|db| -> Result<Value, CoreError> {
        let conn = db.conn();
        let head = scan_head(conn, scan_id).map_err(db_err)?.ok_or_else(|| CoreError::invalid_text("storage.scan_not_found"))?;
        // 분류 합계 7종: 쓴 행 합 — 이번 실행이 끝낸 스캔이면 상한을 넘어 행 없이 합계에만 든 몫까지(D-3)
        let mut totals: Vec<(Category, u64, u64)> = Category::ALL.iter().map(|c| (*c, 0u64, 0u64)).collect();
        {
            let mut st = conn
                .prepare("SELECT category, COALESCE(SUM(size_bytes), 0), COUNT(*) FROM cleanup_items WHERE scan_id = ?1 GROUP BY category")
                .map_err(db_err)?;
            let rows = st
                .query_map(params![scan_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))
                .map_err(db_err)?;
            for row in rows {
                let (c, bytes, count) = row.map_err(db_err)?;
                if let Some(t) = Category::parse(&c).and_then(|c| totals.iter_mut().find(|t| t.0 == c)) {
                    t.1 = u64::try_from(bytes).unwrap_or(0);
                    t.2 = u64::try_from(count).unwrap_or(0);
                }
            }
        }
        let truncated = last.as_ref().is_some_and(|o| o.truncated);
        if let Some(o) = last.as_ref() {
            for (i, t) in totals.iter_mut().enumerate() {
                t.1 = t.1.max(o.category_bytes.get(i).copied().unwrap_or(0));
            }
        }
        let cat = category.map(|c| c.as_str());
        let total_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM cleanup_items WHERE scan_id = ?1 AND (?2 IS NULL OR category = ?2)",
                params![scan_id, cat],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        let mut st = conn
            .prepare(
                "SELECT i.id, i.rule_id, i.category, i.path, i.size_bytes, i.last_modified_at_ms, i.proposed_action, i.recommended, \
                 i.explanation_ko, i.error_detail, i.executed_action, i.executed_at_ms, i.result, i.ledger_id, r.rule_key \
                 FROM cleanup_items i LEFT JOIN cleanup_rules r ON r.id = i.rule_id \
                 WHERE i.scan_id = ?1 AND (?2 IS NULL OR i.category = ?2) ORDER BY i.size_bytes DESC, i.id LIMIT ?3 OFFSET ?4",
            )
            .map_err(db_err)?;
        let lines = st
            .query_map(params![scan_id, cat, i64::from(limit), i64::from(offset)], |r| {
                Ok(ItemLine {
                    id: r.get(0)?,
                    rule_id: r.get(1)?,
                    category: r.get(2)?,
                    path: r.get(3)?,
                    size_bytes: r.get(4)?,
                    last_modified_at_ms: r.get(5)?,
                    proposed_action: r.get(6)?,
                    recommended: r.get::<_, i64>(7)? == 1,
                    explanation_stored: r.get(8)?,
                    error_detail: r.get(9)?,
                    executed_action: r.get(10)?,
                    executed_at_ms: r.get(11)?,
                    result: r.get(12)?,
                    ledger_id: r.get(13)?,
                    rule_key: r.get(14)?,
                })
            })
            .map_err(db_err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(db_err)?;
        let trend = disk_trend(conn, now).map_err(db_err)?;
        Ok(payload::items(&head, &totals, truncated, total_count, &lines, trend, &payload::PathLabels::from_roots(svc.roots())))
    })?
}

fn quarantine(svc: &StorageService, c: QuarantineCommand, now: i64) -> Result<Value, CoreError> {
    match c {
        QuarantineCommand::Roots => {
            let cands = vault::candidates(svc.roots()).unwrap_or_default();
            svc.with_conn(|db| -> Result<Value, CoreError> {
                let conn = db.conn();
                let e = settings_store::entry(conn, QUARANTINE_ROOT_KEY).map_err(|e| e.to_core_error())?;
                let state = match e.state {
                    None => "default",
                    Some(ApplyState::Pending) => "pending",
                    Some(ApplyState::Applied { .. }) => "applied",
                };
                let (usable, problem) = match svc.current_vault(conn) {
                    Ok(_) => (true, None),
                    Err(VaultRefusal::Unset) => (false, None),
                    Err(r) => (false, Some(r.text())),
                };
                Ok(payload::roots(&cands, &e.value, state, usable, problem))
            })?
        }
        QuarantineCommand::List { offset, limit } => svc.with_conn(|db| -> Result<Value, CoreError> {
            let conn = db.conn();
            let rows = check::list(conn, i64::from(offset), i64::from(limit), now).map_err(db_err)?;
            let total = ledger::all_ids(conn).map_err(db_err)?.len() as i64;
            Ok(payload::list(&rows, total, &payload::PathLabels::from_roots(svc.roots())))
        })?,
        QuarantineCommand::Restore { ledger_id } => {
            let o = svc.restore(ledger_id, now)?;
            let state = svc
                .with_conn(|db| ledger::get(db.conn(), ledger_id).ok().flatten().and_then(|r| r.state))?
                .map(|s| s.as_str());
            Ok(payload::restored(&o, state))
        }
        QuarantineCommand::PurgePreview { ledger_ids } => Ok(payload::purge_preview(&svc.purge_preview(&ledger_ids, now)?)),
        QuarantineCommand::Purge { token, confirm_text } => Ok(payload::purged(&svc.purge(&token, &confirm_text, now)?)),
        QuarantineCommand::Check => Ok(payload::check(&svc.check_now(now)?)),
    }
}

fn cloud(svc: &StorageService, c: CloudCommand, now: i64) -> Result<Value, CoreError> {
    match c {
        CloudCommand::Roots => Ok(payload::cloud_roots(&svc.cloud_roots(now)?)),
        CloudCommand::Preview { root_id, path } => {
            let (p, token) = svc.cloud_preview(root_id, &path, now)?;
            Ok(payload::cloud_preview(&p, &token))
        }
        CloudCommand::Apply { token, confirm_experimental } => {
            let o = svc.cloud_apply(&token, confirm_experimental, now)?;
            let due = svc
                .with_conn(|db| crate::cloud::record::get_action(db.conn(), o.action_id).ok().flatten().and_then(|a| a.verify_due_at_ms))?;
            Ok(payload::cloud_applied(&o, due))
        }
        CloudCommand::Verify { action_id } => Ok(payload::cloud_verified(&svc.cloud_verify(action_id, now)?)),
    }
}
