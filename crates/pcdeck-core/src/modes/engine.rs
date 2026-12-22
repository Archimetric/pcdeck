//! 작업 모드 엔진 (IF-06) — 미리보기·적용·되돌리기·시작 시 복구.
//!
//! # 파일 (R2-T2b 응집도 분할 — 동작은 분할 전과 같다)
//!
//! | 파일 | 책임 |
//! |---|---|
//! | `engine.rs` (이 파일) | [`Engine`] 구조·잠금·공용 도우미, 기록 조회 |
//! | [`outcome`] | 오류 [`ModeError`]·요청자 [`Requester`]·결과 타입 |
//! | `edit` | 모드 목록·저장·삭제, 편집 화면 후보 |
//! | `preview` | 미리보기와 확인 토큰 |
//! | `apply` | 적용 — 기록 후 실행, 마무리 |
//! | `act` | 동작 한 개 실행(실행 직전 재판정 + OS 호출 + 결과 분류) |
//! | `revert` | 되돌리기·[다시 실행] |
//! | `recovery` | 시작 시 복구·[그대로 두기]·[완료로 표시] |
//! | `optimize_common` | 일괄 최적화 공용: 수동 전용 문지기·내장 모드·[수업]/[녹화] 확인·지금 메모리 (R2c-T2) |
//! | `optimize_trim` | 일괄 최적화 ① 미리보기·적용(기록까지) (R2c-T2) |
//! | `optimize_recheck` | ① 의 5분 뒤 값·그 시각 설정 (R2c-T2) |
//! | `optimize_trim_run` | ① 의 기록 후 실행·마감(10초 뒤 값) (R2c-T2) |
//! | `optimize_baseline` | 기준 상태로 되돌리기: 기준 저장·미리보기·실행(`apply` + ① 재사용) (R-048) |
//! | `optimize_close` | 일괄 최적화 ② 미리보기·적용(`apply` 재사용)·목록 읽기/저장·보호 목록 (R2c-T2) |
//!
//! # 잠금
//! - `gate`: 진행 중인 실행 번호(I6 — 한 시점에 하나), **계획 중인 모드**(`planning`), 복구 대기 목록, 확인 토큰.
//!   짧게만 쥔다.
//! - `db`: DB 연결. 기록 한 번마다 짧게 쥔다 — 닫기를 기다리는 몇 초 동안 화면의 목록 조회를 막지 않는다.
//! - 순서는 언제나 `gate` → `db` (반대로 잡지 않는다).
//! - **어떤 잠금도 쥔 채로 판정(프로세스 표본·카메라 대기)이나 OS 동작을 하지 않는다**(R2-T3c). 적용의 계획 판정은
//!   잠금 밖에서 하고, 그동안 `gate.planning` 이 자리를 잡아 둔다 — 다른 적용은 그 계획이 끝날 때까지 `planned`
//!   조건 변수로 기다렸다가(같은 모드면 방금 기록된 실행을 돌려받는다, F-02.15) 다시 확인하고, 되돌리기는 `ENGINE_BUSY`,
//!   그 모드의 저장·삭제는 거부된다.
//!
//! # 기록 후 실행 (I1·I2)
//! 적용: `mode_runs`(applying) + 모든 `mode_run_actions` 를 **한 트랜잭션**으로 쓴 뒤 첫 동작. 동작마다
//! ① 실행 시작 표시(`executed_at_ms`, 상태는 pending) ② OS 호출 ③ 결과 기록. ①과 ③ 사이에 중단되면 복구가
//! "실행됐는지 모름"으로 마감하고 되돌리기 대상에 넣는다 — 되돌리기는 모두 두 번 해도 같은 결과(멱등)라 안전하다.
//!
//! # 강제 종료 없음 (I5·I8)
//! 이 파일과 하위 파일, `win/` 어디에도 프로세스를 강제로 끝내는 호출이 없다. 닫기가 거부되면 `refused` 로 남고 끝이다.

mod act;
mod apply;
mod edit;
mod optimize_baseline;
mod optimize_close;
mod optimize_common;
mod optimize_recheck;
mod optimize_trim;
mod optimize_trim_run;
mod outcome;
mod preview;
mod recovery;
mod revert;

pub use optimize_recheck::TrimRecheck;

pub use outcome::{
    ApplyOutcome, Candidate, ModeError, PowerPlans, Preview, RecoveryItem, Requester, RevertOutcome, RunView,
};

use super::fault::{FaultHook, FaultPoint};
use super::judge::{JudgeInput, ProtectJudge, TargetJudge};
use super::os::ModeOs;
use super::store;
use super::summary;
use super::types::*;
use crate::db::Database;
use crate::event_log::{self, Actor, EventKind, EventRecord, Level};
use crate::settings;
use std::collections::BTreeSet;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// 미리보기 확인 토큰의 유효 시간.
pub const PREVIEW_TTL_MS: i64 = 5 * 60 * 1000;
/// 기본 닫기 대기 (03 DDL `close_timeout_ms` 기본값).
pub const DEFAULT_CLOSE_TIMEOUT_MS: u32 = 8000;
/// 다른 적용의 계획(잠금 밖 판정)이 끝나기를 기다리는 최대 시간. 계획은 보호 판정의 시간 상한(갈래마다 수 초)
/// 안에 끝나므로 보통 1초 안팎이다. 넘으면 `ENGINE_BUSY`.
const PLANNING_WAIT_MAX: Duration = Duration::from_secs(30);
/// 일괄 최적화 ①·② 의 실행 뒤 값(커밋 차지·가용 메모리)을 재기까지 기다리는 시간 (F-18.7 "10초 뒤", D-3).
pub const OPTIMIZE_SETTLE: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Gate {
    busy_run: Option<i64>,
    /// 잠금 밖에서 계획을 세우는 중인 모드(적용 한 건만) — 아직 실행 행이 없다
    planning: Option<i64>,
    recovery: BTreeSet<i64>,
    tokens: Vec<IssuedToken>,
    token_seq: u64,
}

struct IssuedToken {
    token: String,
    scope: TokenScope,
    preset_id: i64,
    preset_updated_at_ms: i64,
    issued_at_ms: i64,
    /// `TokenScope::Baseline` 만
    offer: Option<BaselineOffer>,
}

/// 기준 상태 미리보기가 사용자에게 **보여 준** 것 — 실행은 이 안의 이름만 받는다(F-18.13).
#[derive(Clone, Debug)]
struct BaselineOffer {
    /// 닫을 수 있다고 보인 실행 파일 이름
    names: Vec<String>,
    /// 그때의 `optimize_baseline_json` 원문 — 기준이 바뀌면 토큰은 만료
    baseline_raw: String,
}

/// 확인 토큰이 허락하는 것. 모드 토큰(`modes.preview`·일괄 최적화 ② 미리보기 — 모드 번호·내용에 묶임)과 일괄 최적화
/// ① 토큰은 서로 바꿔 쓸 수 없다(R2c-T2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokenScope {
    Preset,
    Trim,
    /// 기준 상태로 되돌리기(R-048) — [`BaselineOffer`] 에 묶인다
    Baseline,
}

pub struct Engine {
    db: Mutex<Database>,
    os: Arc<dyn ModeOs>,
    judge: Arc<dyn TargetJudge>,
    gate: Mutex<Gate>,
    /// `gate.planning` 이 비워질 때 알린다
    planned: Condvar,
    fault: Option<FaultHook>,
    /// 일괄 최적화 실행 뒤 값을 재기 전 대기 — 운영 [`OPTIMIZE_SETTLE`], 시험은 줄인다
    optimize_settle: Duration,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Engine {
    pub fn new(db: Database, os: Arc<dyn ModeOs>, judge: Arc<dyn TargetJudge>) -> Engine {
        Engine {
            db: Mutex::new(db),
            os,
            judge,
            gate: Mutex::new(Gate::default()),
            planned: Condvar::new(),
            fault: None,
            optimize_settle: OPTIMIZE_SETTLE,
        }
    }

    /// 운영 엔진: Windows + `protect::judge`.
    pub fn production(db: Database) -> Engine {
        Engine::new(db, Arc::new(super::win::WinOs::new()), Arc::new(ProtectJudge))
    }

    /// **시험 전용** 중단 주입(`fault` 모듈 설명).
    pub fn with_fault_hook(mut self, hook: FaultHook) -> Engine {
        self.fault = Some(hook);
        self
    }

    /// **시험 전용** 일괄 최적화 "10초 뒤" 대기를 줄인다(운영 기본 [`OPTIMIZE_SETTLE`]).
    pub fn with_optimize_settle(mut self, settle: Duration) -> Engine {
        self.optimize_settle = settle;
        self
    }

    fn fault(&self, p: FaultPoint) -> Result<(), ModeError> {
        match &self.fault {
            Some(h) if h(p) => Err(ModeError::Interrupted),
            _ => Ok(()),
        }
    }

    fn db(&self) -> MutexGuard<'_, Database> {
        lock(&self.db)
    }

    fn gate(&self) -> MutexGuard<'_, Gate> {
        lock(&self.gate)
    }

    /// `gate` 를 쥐되, 다른 적용이 잠금 밖에서 계획 중이면 끝날 때까지(최대 [`PLANNING_WAIT_MAX`]) 기다린다.
    fn gate_when_not_planning(&self) -> Result<MutexGuard<'_, Gate>, ModeError> {
        let deadline = Instant::now() + PLANNING_WAIT_MAX;
        let mut gate = self.gate();
        while gate.planning.is_some() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ModeError::EngineBusy);
            }
            gate = match self.planned.wait_timeout(gate, left) {
                Ok((g, _)) => g,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
        Ok(gate)
    }

    /// 계획 자리를 비우고 기다리는 쪽을 깨운다(`gate` 를 쥔 쪽이 부른다).
    fn end_planning(&self, gate: &mut Gate) {
        gate.planning = None;
        self.planned.notify_all();
    }

    /// 판정 재료 입력: 설정 `protected_extra_json` 원문 + 이 모드의 트리거 프로그램(F-02.2).
    fn judge_input(&self, triggers: &[Trigger]) -> Result<JudgeInput, ModeError> {
        Ok(JudgeInput {
            user_list_json: store::protected_extra_raw(self.db().conn())?,
            trigger_names: trigger_names(triggers),
        })
    }

    /// IF-08 #2·#3 — 설정 `protected_extra_json` 이 바뀐 뒤 화면(설정 저장 쪽)이 부른다: 엔진의 판정 경로가 지금
    /// 저장 값을 읽어 쓸 수 있으면 적용 확인(ack)을 남긴다. 엔진은 판정할 때마다 원문을 새로 읽으므로 따로 반영할
    /// 실행 상태가 없다. 적용(`apply`)·모드 저장도 같은 확인을 한다. 반환: 이번에 ack 했는가.
    pub fn ack_settings(&self) -> Result<bool, ModeError> {
        let mut db = self.db();
        let conn = db.conn_mut();
        let raw = store::protected_extra_raw(conn)?;
        ack_user_list(conn, raw.as_deref())
    }

    // ---------------- 기록 조회 ----------------

    /// 최근 실행 (`modes.runs`). 막대의 "수업 모드 12분" 은 `state = active` 행의 `applied_at_ms` 로 계산한다.
    pub fn runs(&self, limit: u32) -> Result<Vec<RunView>, ModeError> {
        let db = self.db();
        let conn = db.conn();
        let mut out = Vec::new();
        for run in store::recent_runs(conn, limit)? {
            let actions = store::actions_of(conn, run.id)?;
            let revert = matches!(run.state, RunState::Reverting | RunState::Reverted | RunState::RevertFailed)
                .then(|| summary::revert_summary(&actions));
            out.push(RunView { apply: summary::apply_summary(&actions), revert, run });
        }
        Ok(out)
    }

    /// 지금 진행 중인 실행 번호(적용·되돌리기 중).
    pub fn busy_run(&self) -> Option<i64> {
        self.gate().busy_run
    }

    /// `auto_apply` 카운트다운 중 [취소] (F-02.14) — `countdown_cancelled` 기록.
    pub fn countdown_cancelled(&self, preset_id: i64, trigger_source: TriggerSource) -> Result<(), ModeError> {
        let db = self.db();
        let conn = db.conn();
        let preset = store::get_preset(conn, preset_id)?.ok_or(ModeError::PresetNotFound)?;
        let rec = EventRecord::new(EventKind::CountdownCancelled, Level::Info, Actor::User, crate::now_ms())
            .detail("preset_kind", preset.kind.as_str())
            .detail("trigger_source", trigger_source.as_str());
        event_log::write(conn, &rec)?;
        Ok(())
    }
}

/// `mode_event` 한 행 (F-00.13). 행위자는 요청자 그대로, 원격이면 기기 번호를 남긴다.
fn log_mode(
    conn: &rusqlite::Connection,
    req: &Requester,
    run_id: i64,
    event: &str,
    refused: i64,
    failed: i64,
    now: i64,
) -> Result<(), ModeError> {
    let level = if refused > 0 || failed > 0 || event == "revert_failed" { Level::Warn } else { Level::Info };
    let mut rec = EventRecord::new(EventKind::ModeEvent, level, req.actor, now)
        .detail("event", event)
        .detail("refused_count", refused)
        .detail("failed_count", failed)
        .run(run_id);
    if let Some(d) = &req.device_id {
        rec = rec.device(d.as_str());
    }
    event_log::write(conn, &rec)?;
    Ok(())
}

/// IF-08 #3 — 판정 재료로 **방금 읽은** `protected_extra_json` 원문(`used`)에 대한 적용 확인. 저장 행이 "적용 대기"
/// 이고 판정이 그 값을 정상으로 읽을 수 있을 때만 ack 한다(깨진 값은 판정이 모두 보호로 다루므로 "적용됨" 으로
/// 보이지 않게 둔다). 행이 없으면(기본값 `[]`) 할 일이 없다. 반환: 이번에 ack 했는가.
fn ack_user_list(conn: &mut rusqlite::Connection, used: Option<&str>) -> Result<bool, ModeError> {
    const KEY: &str = "protected_extra_json";
    let Some(used) = used else { return Ok(false) };
    let entry = settings::store::entry(conn, KEY).map_err(|e| ModeError::Db(e.to_string()))?;
    if entry.state != Some(settings::ApplyState::Pending) || crate::protect::user_list::parse(used).is_err() {
        return Ok(false);
    }
    match settings::store::ack(conn, KEY, used, settings::defs::CONSUMER_MODE_ENGINE, crate::now_ms()) {
        Ok(settings::AckOutcome::Applied) => Ok(true),
        Ok(settings::AckOutcome::Mismatch) => Ok(false),
        Err(e) => Err(ModeError::Db(e.to_string())),
    }
}

/// 모드의 `process_started` 트리거 프로그램 이름 (F-02.2 — 그 모드의 대상이 될 수 없다).
fn trigger_names(triggers: &[Trigger]) -> Vec<String> {
    triggers.iter().filter(|t| t.kind == TriggerKind::ProcessStarted).filter_map(|t| t.param.clone()).collect()
}
