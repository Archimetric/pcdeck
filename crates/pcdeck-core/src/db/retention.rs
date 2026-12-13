//! 보존 정리 (03 §4.2 표 + §4.5 kind 별 보존 열) — pcdeck 자신의 측정·기록 행을 기간이 지나면 지운다.
//! 사용자 파일이 아니라 DB 행이다(03 §4.2 끝 — F-00.5 대상 아님). `VACUUM` 은 하지 않는다(파일 전체를 다시 쓰는 큰 쓰기).
//!
//! 다루는 표와 기준 시각:
//! - `process_snapshots`·`app_self_samples` 14일(`ts_ms`), `resource_samples` 30일(`ts_ms`).
//!   `resource_samples` 는 남은 `process_snapshots` 가 가리키는 행을 남긴다(외래 키).
//! - `alerts` 90일(`created_at_ms`). 아직 열려 있거나 미뤄 둔(`open`·`snoozed`) 알림은 남긴다.
//! - `cleanup_scans`+`cleanup_items` 90일(검사 `started_at_ms`). 진행 중 검사, 범위마다 가장 최근 검사, 격리 원장과 이어진
//!   항목(`ledger_id` 가 있거나 원장의 `item_id` 가 가리킴), 실행 기록이 끝나지 않은 항목(재시작 복구 대상)은 남긴다.
//! - `event_log` kind 별(§4.5 보존 열 — [`event_retention`]). `first_run`·`restore_failed`·`safe_mode_entered` 는 정리 제외,
//!   `setting_change`(묶음 보존 규칙)·`quarantine_event`(원장이 남아 있는 동안)는 이 정리가 묶음·원장을 지우지 않으므로 남긴다.
//!   모드 실행을 가리키는 행(`run_id`)은 그 실행이 지워질 수 있을 때만 지운다(03 §4.2 "`mode_runs` 가 남아 있는 동안 유지").
//! - `mode_runs`+`mode_run_actions` 90일(끝난 시각). 끝난 실행(`reverted`·`completed`)만, 그리고 남은 표본·알림·클라우드 동작·
//!   `event_log` 행이 가리키지 않을 때만 지운다 — 그래서 기록이 남아 있는 실행은 그 기록이 정리될 때까지 함께 남는다.
//!
//! 다루지 않는 표: `claude_events`(R4 `claude::ingest::prune`), `pairing_attempts`(`peers::store::prune_pairing_attempts`),
//! `quarantine_ledger`·`change_batches`+`setting_changes`(상태에 따른 규칙 — 남겨 두는 쪽이 안전하다), 03 §4.2 표에 없는 표.
//!
//! 잠금: 한 번에 [`BATCH_ROWS`] 행씩 짧은 트랜잭션으로 지운다(다른 연결의 쓰기가 오래 기다리지 않게). 한 번의 정리는
//! `budget` 묶음까지만 하고, 남은 것이 있으면 [`PruneReport::more`] 로 알린다(호출자가 곧 다시 부른다). 지운 행이 있는 표마다
//! `retention_prune{table, deleted_rows}` 1행을 남긴다(`claude::ingest::prune` 과 같은 꼴). 실패해도 래치는 없다 — 다음 주기에 다시.

use crate::event_log::{self, Actor, EventKind, EventLogError, EventRecord, Level};
use rusqlite::{Connection, params};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// `resource_samples` (03 §4.2)
pub const RESOURCE_SAMPLES_DAYS: i64 = 30;
/// `process_snapshots`·`app_self_samples` (03 §4.2)
pub const SNAPSHOT_DAYS: i64 = 14;
/// `alerts`·`cleanup_scans`+`cleanup_items`·`mode_runs`+`mode_run_actions` (03 §4.2)
pub const RECORD_DAYS: i64 = 90;
/// 한 트랜잭션이 지우는 행 수 상한(쓰기 잠금을 짧게).
pub const BATCH_ROWS: i64 = 2_000;
/// 한 번의 정리가 돌리는 묶음 수 기본 상한(약 10만 행).
pub const DEFAULT_BUDGET: usize = 50;

/// `event_log` 한 kind 의 보존 (03 §4.5 보존 열).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventRetention {
    /// 이 날수보다 오래되면 지운다.
    Days(i64),
    /// 이 정리에서는 지우지 않는다.
    Keep,
}

/// kind → 보존. 새 kind 를 더하면 여기서 컴파일이 멈춘다(03 §4.5 보존 열을 보고 고를 것 — `tests/retention.rs` 가 대조).
pub fn event_retention(kind: EventKind) -> EventRetention {
    use EventKind as K;
    use EventRetention::{Days, Keep};
    match kind {
        // 영구·정리 제외 (03 §4.2 보존 예외)
        K::FirstRun | K::RestoreFailed | K::SafeModeEntered => Keep,
        // 묶음 보존 규칙 — 묶음(`change_batches`)은 이 정리가 지우지 않는다
        K::SettingChange => Keep,
        // 원장이 남아 있는 동안 — 원장(`quarantine_ledger`)은 이 정리가 지우지 않는다
        K::QuarantineEvent => Keep,
        // 잡음이 많은 kind
        K::CloudEvent | K::PeerRejected | K::HookRejected | K::ClaudeSignalUnknown | K::InternalError => Days(90),
        // 기존 규칙(모드 실행·정리·원격 명령 기록) — 180일 + `run_id` 가 가리키는 실행이 남아 있는 동안 유지
        K::GlitchMarker | K::ModeEvent | K::CleanupEvent | K::RemoteRequest => Days(180),
        K::StartupTiming
        | K::CountdownCancelled
        | K::SummaryExported
        | K::HitTestFailed
        | K::CapabilityProbe
        | K::SettingEffective
        | K::RetentionPrune
        | K::UpdateRejected
        | K::LedgerMismatch
        | K::QuarantineVolumeDetached
        | K::PeerEvent
        | K::WakeResult
        | K::PowerEvent
        | K::ClaudeHookConfig
        | K::DiagExport
        | K::ElevationEvent
        | K::CatalogMismatch
        | K::RestorePointEvent
        | K::SettingDrift
        | K::UiLanguageChanged
        | K::UiThemeChanged => Days(180),
    }
}

/// 표에 없는 kind(옛 버전이 쓴 행 등)의 보존 — 03 §4.2 기본.
const EVENT_DEFAULT_DAYS: i64 = 180;

/// 한 번의 정리 결과.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PruneReport {
    /// (표 이름, 지운 행 수) — 지운 것이 있는 표만, 정리 순서대로.
    pub deleted: Vec<(&'static str, usize)>,
    /// 묶음 상한에 걸려 지울 것이 남았을 수 있다.
    pub more: bool,
}

impl PruneReport {
    pub fn total(&self) -> usize {
        self.deleted.iter().map(|(_, n)| n).sum()
    }

    fn add(&mut self, table: &'static str, n: usize) {
        if n == 0 {
            return;
        }
        match self.deleted.iter_mut().find(|(t, _)| *t == table) {
            Some((_, m)) => *m += n,
            None => self.deleted.push((table, n)),
        }
    }
}

/// 지워도 되는 모드 실행(끝났고 기간이 지났고, 표본·알림·클라우드 동작이 가리키지 않음). `event_log` 참조는 따로 본다.
/// 매개변수 `?1` = 실행 기준 시각.
const RUNS_FREE_EXCEPT_EVENTS: &str = "SELECT id FROM mode_runs WHERE state IN ('reverted', 'completed') \
     AND COALESCE(reverted_at_ms, recovered_at_ms, applied_at_ms, started_at_ms) < ?1 \
     AND id NOT IN (SELECT active_run_id FROM resource_samples WHERE active_run_id IS NOT NULL) \
     AND id NOT IN (SELECT acted_run_id FROM alerts WHERE acted_run_id IS NOT NULL) \
     AND id NOT IN (SELECT run_id FROM cloud_actions WHERE run_id IS NOT NULL)";

/// 지워도 되는 정리 검사(기간이 지났고 진행 중이 아니며 범위마다 가장 최근 검사가 아님). `?1` = 기준 시각.
const SCANS_OLD: &str = "SELECT id FROM cleanup_scans WHERE started_at_ms < ?1 AND status <> 'running' \
     AND id NOT IN (SELECT MAX(id) FROM cleanup_scans GROUP BY scope)";

fn quoted(kinds: &[&str]) -> String {
    kinds.iter().map(|k| format!("'{k}'")).collect::<Vec<_>>().join(", ")
}

/// `event_log` 지울 행 고르기. `?1` = 실행 기준 시각, `?2` = 90일 기준, `?3` = 180일 기준, `?4` = 묶음 크기.
fn event_select_sql() -> String {
    let keep: Vec<&str> =
        EventKind::ALL.iter().filter(|k| event_retention(**k) == EventRetention::Keep).map(|k| k.as_str()).collect();
    let short: Vec<&str> = EventKind::ALL
        .iter()
        .filter(|k| matches!(event_retention(**k), EventRetention::Days(d) if d < EVENT_DEFAULT_DAYS))
        .map(|k| k.as_str())
        .collect();
    debug_assert!(EventKind::ALL.iter().all(|k| matches!(
        event_retention(*k),
        EventRetention::Keep | EventRetention::Days(90) | EventRetention::Days(EVENT_DEFAULT_DAYS)
    )));
    format!(
        "SELECT id FROM event_log WHERE kind NOT IN ({keep}) \
         AND ts_ms < CASE WHEN kind IN ({short}) THEN ?2 ELSE ?3 END \
         AND (run_id IS NULL OR run_id IN ({RUNS_FREE_EXCEPT_EVENTS})) LIMIT ?4",
        keep = quoted(&keep),
        short = quoted(&short),
    )
}

/// 한 표에서 고른 id 를 묶음마다 지운다. `select` 의 마지막 매개변수가 묶음 크기다.
/// 반환: (지운 행 수, 상한 때문에 멈췄는가).
fn drain(
    conn: &mut Connection,
    table: &'static str,
    select: &str,
    args: &[i64],
    budget: &mut usize,
    report: &mut PruneReport,
) -> rusqlite::Result<bool> {
    let delete = format!("DELETE FROM {table} WHERE id IN ({select})");
    loop {
        if *budget == 0 {
            return Ok(true);
        }
        *budget -= 1;
        let mut all: Vec<i64> = args.to_vec();
        all.push(BATCH_ROWS);
        let tx = conn.transaction()?;
        let n = tx.execute(&delete, rusqlite::params_from_iter(all.iter()))?;
        tx.commit()?;
        report.add(table, n);
        if i64::try_from(n).unwrap_or(i64::MAX) < BATCH_ROWS {
            return Ok(false);
        }
    }
}

/// 모드 실행과 그 동작을 같은 트랜잭션에서 지운다(동작만 지워지고 실행이 남는 일이 없게).
fn drain_runs(conn: &mut Connection, cutoff: i64, budget: &mut usize, report: &mut PruneReport) -> rusqlite::Result<bool> {
    let select = format!(
        "{RUNS_FREE_EXCEPT_EVENTS} AND id NOT IN (SELECT run_id FROM event_log WHERE run_id IS NOT NULL) LIMIT ?2"
    );
    loop {
        if *budget == 0 {
            return Ok(true);
        }
        *budget -= 1;
        let tx = conn.transaction()?;
        let ids: Vec<i64> = {
            let mut st = tx.prepare(&select)?;
            st.query_map(params![cutoff, BATCH_ROWS], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let mut actions = 0usize;
        {
            let mut del_actions = tx.prepare("DELETE FROM mode_run_actions WHERE run_id = ?1")?;
            let mut del_run = tx.prepare("DELETE FROM mode_runs WHERE id = ?1")?;
            for id in &ids {
                actions += del_actions.execute(params![id])?;
                del_run.execute(params![id])?;
            }
        }
        tx.commit()?;
        report.add("mode_run_actions", actions);
        report.add("mode_runs", ids.len());
        if i64::try_from(ids.len()).unwrap_or(i64::MAX) < BATCH_ROWS {
            return Ok(false);
        }
    }
}

/// 03 §4.2 보존 정리 한 번. `now_ms` = 벽시계(ms). `budget` = 이번에 돌릴 묶음 수 상한(0 이면 아무것도 하지 않고 `more`).
pub fn prune(conn: &mut Connection, now_ms: i64, budget: usize) -> Result<PruneReport, EventLogError> {
    let mut report = PruneReport::default();
    let mut budget = budget;
    let snap_cut = now_ms.saturating_sub(SNAPSHOT_DAYS * DAY_MS);
    let sample_cut = now_ms.saturating_sub(RESOURCE_SAMPLES_DAYS * DAY_MS);
    let record_cut = now_ms.saturating_sub(RECORD_DAYS * DAY_MS);
    let event_cut = now_ms.saturating_sub(EVENT_DEFAULT_DAYS * DAY_MS);
    let event_short_cut = now_ms.saturating_sub(90 * DAY_MS);

    // 자식 표가 먼저다(외래 키): 프로세스 묶음 → 표본, 정리 항목 → 검사, event_log → 모드 실행.
    let steps: [(&'static str, String, Vec<i64>); 7] = [
        ("process_snapshots", "SELECT id FROM process_snapshots WHERE ts_ms < ?1 LIMIT ?2".to_owned(), vec![snap_cut]),
        ("app_self_samples", "SELECT id FROM app_self_samples WHERE ts_ms < ?1 LIMIT ?2".to_owned(), vec![snap_cut]),
        (
            "resource_samples",
            "SELECT id FROM resource_samples WHERE ts_ms < ?1 \
             AND id NOT IN (SELECT sample_id FROM process_snapshots WHERE sample_id IS NOT NULL) LIMIT ?2"
                .to_owned(),
            vec![sample_cut],
        ),
        (
            "alerts",
            "SELECT id FROM alerts WHERE created_at_ms < ?1 AND state NOT IN ('open', 'snoozed') LIMIT ?2".to_owned(),
            vec![record_cut],
        ),
        (
            "cleanup_items",
            format!(
                "SELECT id FROM cleanup_items WHERE scan_id IN ({SCANS_OLD}) AND ledger_id IS NULL \
                 AND id NOT IN (SELECT item_id FROM quarantine_ledger WHERE item_id IS NOT NULL) \
                 AND NOT (executed_action IS NOT NULL AND result IS NULL) LIMIT ?2"
            ),
            vec![record_cut],
        ),
        (
            "cleanup_scans",
            format!("{SCANS_OLD} AND id NOT IN (SELECT scan_id FROM cleanup_items) LIMIT ?2"),
            vec![record_cut],
        ),
        ("event_log", event_select_sql(), vec![record_cut, event_short_cut, event_cut]),
    ];
    for (table, select, args) in &steps {
        if drain(conn, table, select, args, &mut budget, &mut report)? {
            report.more = true;
            break;
        }
    }
    if !report.more && drain_runs(conn, record_cut, &mut budget, &mut report)? {
        report.more = true;
    }

    if !report.deleted.is_empty() {
        let tx = conn.transaction()?;
        for (table, n) in &report.deleted {
            let rec = EventRecord::new(EventKind::RetentionPrune, Level::Info, Actor::System, now_ms)
                .detail("table", *table)
                .detail("deleted_rows", i64::try_from(*n).unwrap_or(i64::MAX));
            event_log::write(&tx, &rec)?;
        }
        tx.commit()?;
    }
    Ok(report)
}
