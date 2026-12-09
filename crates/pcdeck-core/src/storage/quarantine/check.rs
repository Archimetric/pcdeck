//! 원장 점검(F-03.11)·보관함 분리(F-03.20)·목록(`quarantine.list`) — 03 §4.5 `ledger_mismatch`·`quarantine_volume_detached`,
//! 알림 규칙 키 같은 이름(쿨다운 24시간, `alerts::rule`). MASTERPLAN-R3 D-8.
//!
//! - 점검은 **읽기만** 한다. 고치거나 지우지 않는다(AC-16).
//! - 장부에 있는데 파일 없음(`missing_file`) · 파일은 있는데 장부 없음(`missing_ledger` — 항목 폴더 `<YYYYMMDD>\<id>` 의
//!   `payload` 안에 무언가 있는데 그 id 의 원장 행이 없음. 사이드카만 남은 폴더는 세지 않는다) · 해시 불일치(`hash_mismatch` —
//!   존재·크기를 전부 보고 크기가 다른 항목만 해시로 확정, 그 밖에 하루 [`DAILY_HASH_BUDGET`] 몫씩 돌아가며 전체 해시).
//!   시작 점검은 [`CheckOptions::size_only`] — 존재·크기 대조만, 해시 0(R3-D7 O-1). 돌아가며 하는 해시는 24시간 예약
//!   점검과 화면의 [점검]에서만, 커서는 호출자(`storage::job`)가 DB 에 영속한다.
//! - 보관함 볼륨이 지금 연결되어 있지 않으면 그 볼륨 소속 행은 불일치 계산에서 빼고 "분리됨" 으로 따로 센다. 매 점검·매
//!   목록 요청마다 새로 판정한다(고정 래치 없음).
//! - 결과는 건수만 `event_log`·알림에 싣는다(경로 없음). 상세 목록(원장 id·종류)은 화면용 반환값.

use super::ledger::{self, LedgerRow, note};
use super::purge::purgeable;
use super::vault::Vault;
use crate::alerts::rule::{Decision, LEDGER_MISMATCH, QUARANTINE_VOLUME_DETACHED, RuleSpec, event_decision};
use crate::alerts::store as alert_store;
use crate::event_log::{self, Actor, EventKind, EventRecord, Level};
use crate::storage::fsops::read::{self, Visit, WalkEvent};
use crate::storage::fsops::{remove, volume};
use crate::storage::types::LedgerState;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 하루 전체 해시 몫(D-8 — 1 GiB).
pub const DAILY_HASH_BUDGET: u64 = 1 << 30;

/// 불일치 종류.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MismatchKind {
    MissingFile,
    MissingLedger,
    HashMismatch,
    /// 원장 메모가 불일치 표시(`partial_copy`·`unresolved` 등 — `ledger::note::MISMATCH_NOTES`)
    Noted(&'static str),
}

/// 상세 한 줄(화면용 — 경로는 원장 행에서 화면이 꺼낸다).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mismatch {
    /// 장부 없는 폴더면 폴더 이름의 id(원장에 없음)
    pub ledger_id: i64,
    pub kind: MismatchKind,
}

/// 점검 선택.
#[derive(Clone, Copy, Debug)]
pub struct CheckOptions {
    /// 이번 점검에서 돌아가며 해시할 바이트 상한
    pub hash_budget_bytes: u64,
    /// 돌아가며 해시를 이어 갈 원장 id(이 id 보다 큰 것부터). 0 = 처음부터
    pub cursor: i64,
    /// 알림·`event_log` 를 쓴다(시작·하루 점검 = 참, 화면의 목록 새로 고침 = 거짓)
    pub raise_alerts: bool,
    /// 존재·크기 대조만 — 해시를 하나도 하지 않는다(R3-D7 O-1: 시작 점검). 크기가 장부와 다르면 해시 없이
    /// `hash_mismatch` 로 센다(장부의 `size_bytes` 는 격리본을 해시하며 읽은 바이트 수라 크기가 다르면 내용이 다른 것이
    /// 확정). 돌아가며 하는 전체 해시는 하지 않고 `next_cursor` = 받은 `cursor` 그대로.
    pub size_only: bool,
}

impl Default for CheckOptions {
    fn default() -> Self {
        CheckOptions { hash_budget_bytes: DAILY_HASH_BUDGET, cursor: 0, raise_alerts: true, size_only: false }
    }
}

/// 점검 결과.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckReport {
    pub missing_file: u64,
    pub missing_ledger: u64,
    pub hash_mismatch: u64,
    /// 불일치 메모가 붙은 행
    pub noted: u64,
    /// 분리된 볼륨 소속이라 계산에서 뺀 행
    pub detached_rows: u64,
    pub detached_volumes: u64,
    /// 보존 기간이 지나 "영구 삭제 후보" 배지가 붙는 행(지우지 않음)
    pub purge_candidates: u64,
    pub details: Vec<Mismatch>,
    pub hashed_bytes: u64,
    /// 다음 점검이 이어 갈 원장 id(한 바퀴 돌면 0)
    pub next_cursor: i64,
}

impl CheckReport {
    /// "원장 불일치" 건수(분리 제외).
    pub fn mismatch_total(&self) -> u64 {
        self.missing_file + self.missing_ledger + self.hash_mismatch + self.noted
    }
}

struct Attach(BTreeMap<String, bool>);

impl Attach {
    fn of(&mut self, row: &LedgerRow) -> bool {
        let Some(v) = row.volume_id() else { return false };
        *self.0.entry(v.as_str().to_owned()).or_insert_with(|| volume::is_attached(&v))
    }
}

/// 폴더면 안 파일 크기 합, 파일이면 크기(따라가지 않음). 없으면 `None`.
fn payload_size(p: &Path, is_dir: bool) -> Option<u64> {
    let info = read::stat_no_follow(p).ok()?;
    if !is_dir {
        return Some(info.end_of_file);
    }
    let mut total = 0u64;
    read::walk(p, &mut |ev| {
        if let WalkEvent::Entry { entry, .. } = ev
            && !entry.is_dir()
        {
            total += entry.size;
        }
        Visit::Descend
    })
    .ok()?;
    Some(total)
}

fn hash_matches(row: &LedgerRow) -> bool {
    remove::hash_path(&row.payload_path(), row.is_directory, &mut |_| true).is_ok_and(|h| Some(h.hex) == row.content_hash)
}

/// 원장 점검. `vault` = 지금 설정된 보관함(장부 없는 폴더 찾기 — 없거나 분리면 그 부분만 건너뜀).
pub fn check(conn: &Connection, vault: Option<&Vault>, opts: CheckOptions, now: i64) -> rusqlite::Result<CheckReport> {
    let mut rep = CheckReport::default();
    let mut att = Attach(BTreeMap::new());
    let rows = ledger::in_states(
        conn,
        &[LedgerState::Moving, LedgerState::Verified, LedgerState::SourceRemoved, LedgerState::Failed, LedgerState::Restored, LedgerState::Purged],
    )?;
    let mut detached_vols = std::collections::BTreeSet::new();
    // 돌아가며 하는 전체 해시(R3-D4). 원장 id 순서로 `cursor` 다음부터 **순서를 지켜** 몫이 닿는 데까지 해시하고, 몫이
    // 모자라는 첫 행에서 멈춘다(다음 점검이 그 행부터 — 몫 안에 드는 행은 늦어도 한 바퀴 안에 반드시 해시된다).
    // 몫(하루 1 GiB)보다 큰 행(`large_file` 분류는 정의상 1 GiB 이상)은 몫 안에 영영 들 수 없으므로, 순번이 오면 그 행
    // 하나는 끝까지 해시하고 이번 점검의 몫을 다 쓴 것으로 친다 — 점검 한 번에 그런 큰 행은 최대 1개.
    // 여러 날에 나눠 이어 해시하는 방식은 택하지 않았다: 해시 중간 상태를 저장·복원해야 하고 그 사이 파일이 바뀌면 이어
    // 붙인 값이 어느 시점의 내용인지 말할 수 없다. 대가 = 그 큰 행 하나를 해시하는 동안 점검 작업이 잠금을 쥔다(크기에
    // 비례, 디스크 읽기 속도).
    let mut budget = opts.hash_budget_bytes;
    let mut oversized_taken = false;
    let mut rotation_open = true;
    let mut last_hashed = 0i64;
    let mut wrapped = true;
    for row in &rows {
        if let Some(code) = row.note.as_deref().and_then(|n| note::MISMATCH_NOTES.iter().find(|c| **c == n)) {
            rep.noted += 1;
            rep.details.push(Mismatch { ledger_id: row.id, kind: MismatchKind::Noted(code) });
        }
        let holds_payload = matches!(row.state, Some(LedgerState::SourceRemoved | LedgerState::Verified)) && !row.note_is(note::PURGING);
        if !holds_payload {
            continue;
        }
        if !att.of(row) {
            rep.detached_rows += 1;
            if let Some(v) = &row.quarantine_volume_id {
                detached_vols.insert(v.clone());
            }
            continue;
        }
        if row.state == Some(LedgerState::SourceRemoved) && row.retention_until_ms.is_some_and(|t| now >= t) {
            rep.purge_candidates += 1;
        }
        let payload = row.payload_path();
        let Some(size) = payload_size(&payload, row.is_directory) else {
            rep.missing_file += 1;
            rep.details.push(Mismatch { ledger_id: row.id, kind: MismatchKind::MissingFile });
            continue;
        };
        let size_differs = i64::try_from(size).ok() != Some(row.size_bytes);
        if opts.size_only {
            if size_differs {
                rep.hash_mismatch += 1;
                rep.details.push(Mismatch { ledger_id: row.id, kind: MismatchKind::HashMismatch });
            }
            continue;
        }
        let due = row.id > opts.cursor;
        let oversized = size > opts.hash_budget_bytes;
        let in_rotation = due && rotation_open && !size_differs && (size <= budget || (oversized && !oversized_taken));
        if due && rotation_open && !size_differs && !in_rotation {
            rotation_open = false; // 몫이 모자라 남은 행이 있다 — 다음 점검이 이 행부터
            wrapped = false;
        }
        if size_differs || in_rotation {
            if in_rotation {
                if oversized {
                    oversized_taken = true;
                    budget = 0;
                } else {
                    budget -= size;
                }
                rep.hashed_bytes += size;
                last_hashed = row.id;
            }
            if !hash_matches(row) {
                rep.hash_mismatch += 1;
                rep.details.push(Mismatch { ledger_id: row.id, kind: MismatchKind::HashMismatch });
            }
        }
    }
    rep.next_cursor = if opts.size_only {
        opts.cursor
    } else if wrapped {
        0
    } else {
        last_hashed
    };
    rep.detached_volumes = detached_vols.len() as u64;
    // 장부 없는 항목 폴더
    if let Some(v) = vault
        && volume::is_attached(v.volume_id())
    {
        let ids = ledger::all_ids(conn)?;
        for orphan in orphan_item_dirs(v.volume_root(), &ids) {
            rep.missing_ledger += 1;
            rep.details.push(Mismatch { ledger_id: orphan, kind: MismatchKind::MissingLedger });
        }
    }
    if opts.raise_alerts {
        raise(conn, &rep, now);
    }
    Ok(rep)
}

/// `<보관함>\<YYYYMMDD>\<id>\payload` 안에 무언가 있는데 `ids` 에 없는 id.
fn orphan_item_dirs(root: &Path, ids: &std::collections::BTreeSet<i64>) -> Vec<i64> {
    let mut out = Vec::new();
    let mut dates = Vec::new();
    let _ = read::list_dir(root, &mut |e| {
        if e.is_dir() && !e.is_name_surrogate() && e.name.to_str().is_some_and(|n| n.len() == 8 && n.bytes().all(|b| b.is_ascii_digit())) {
            dates.push(e.name.clone());
        }
        std::ops::ControlFlow::Continue(())
    });
    for d in dates {
        let ddir = root.join(&d);
        let mut items: Vec<(i64, PathBuf)> = Vec::new();
        let _ = read::list_dir(&ddir, &mut |e| {
            if e.is_dir()
                && !e.is_name_surrogate()
                && let Some(id) = e.name.to_str().and_then(|n| n.parse::<i64>().ok())
            {
                items.push((id, ddir.join(&e.name)));
            }
            std::ops::ControlFlow::Continue(())
        });
        for (id, dir) in items {
            if ids.contains(&id) {
                continue;
            }
            let mut any = false;
            let _ = read::list_dir(&dir.join("payload"), &mut |_| {
                any = true;
                std::ops::ControlFlow::Break(())
            });
            if any {
                out.push(id);
            }
        }
    }
    out
}

fn raise_alert(conn: &Connection, spec: &RuleSpec, now: i64) {
    let last = alert_store::last_created(conn, spec.key).ok().flatten();
    match event_decision(spec, last, now) {
        Decision::Create => {
            let _ = alert_store::insert_open(conn, spec, now);
        }
        Decision::Suppress { last_id: Some(id) } => {
            let _ = alert_store::bump_suppressed(conn, id);
        }
        _ => {}
    }
}

fn raise(conn: &Connection, rep: &CheckReport, now: i64) {
    if rep.mismatch_total() > 0 {
        raise_alert(conn, &LEDGER_MISMATCH, now);
        let ev = EventRecord::new(EventKind::LedgerMismatch, Level::Warn, Actor::System, now)
            .detail("missing_file", i64::try_from(rep.missing_file).unwrap_or(i64::MAX))
            .detail("missing_ledger", i64::try_from(rep.missing_ledger).unwrap_or(i64::MAX))
            .detail("hash_mismatch", i64::try_from(rep.hash_mismatch).unwrap_or(i64::MAX));
        let _ = event_log::write(conn, &ev);
    }
    if rep.detached_rows > 0 {
        raise_alert(conn, &QUARANTINE_VOLUME_DETACHED, now);
        let ev = EventRecord::new(EventKind::QuarantineVolumeDetached, Level::Info, Actor::System, now)
            .detail("volume_id_known", 1i64)
            .detail("ledger_count", i64::try_from(rep.detached_rows).unwrap_or(i64::MAX));
        let _ = event_log::write(conn, &ev);
    }
}

/// `quarantine.list` 한 줄.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListRow {
    pub row: LedgerRow,
    /// 보관함 볼륨이 지금 연결되어 있다(분리면 [복원]·[비우기] 비활성 — F-03.20)
    pub volume_attached: bool,
    /// 보존 기간이 지났다 — "영구 삭제 후보" 배지(지우지 않음)
    pub purge_candidate: bool,
    pub restorable: bool,
    pub purgeable: bool,
    /// 격리본의 지금 마운트 경로(분리면 `None`)
    pub display_quarantine_path: Option<String>,
}

/// 목록(최근 것부터). 연결 여부는 요청마다 새로 판정.
pub fn list(conn: &Connection, offset: i64, limit: i64, now: i64) -> rusqlite::Result<Vec<ListRow>> {
    let mut att = Attach(BTreeMap::new());
    let rows = ledger::page(conn, offset, limit)?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let attached = att.of(&row);
            let held = row.state == Some(LedgerState::SourceRemoved);
            let busy = row.note_is(note::RESTORING) || row.note_is(note::PURGING);
            ListRow {
                volume_attached: attached,
                purge_candidate: held && row.retention_until_ms.is_some_and(|t| now >= t),
                restorable: held && attached && !busy,
                purgeable: attached && purgeable(&row) && !row.note_is(note::PURGING),
                display_quarantine_path: if attached {
                    volume::from_volume_path(&row.payload_path()).map(|p| p.to_string_lossy().into_owned())
                } else {
                    None
                },
                row,
            }
        })
        .collect())
}
