//! 예약 작업 서비스 — 목록 한 자리(불투명 `task_id` + 미리보기 토큰), 동작(실행·중지·켜기·끄기·삭제 — 선기록 → 실행 → 다시 읽기 → 확정),
//! 시작·목록 때 `pending` 재확정. 되돌리기는 [`super::revert`](같은 서비스의 다른 파일). 앱은 하나만 둔다.
//!
//! - **식별자**(불변식 3): `action` 은 직전 `list` 가 발급한 `task_id` 만 받는다(작업 경로를 밖에서 받지 않는다). 새 `list` 가 나오면 이전 식별자는
//!   모두 `PREVIEW_EXPIRED`. 동작 직전 그 작업을 **다시 읽어** 지문(경로·정의 — 판정에 쓰는 값, M-2 끝 문장)이 목록 때와 다르거나 없어졌으면
//!   `PREVIEW_EXPIRED`.
//! - **거부 순서**(어느 거부든 Windows 변경·기록 0): 식별자·토큰(`PREVIEW_EXPIRED`) → 잠금(`BUSY` — 도구 공용) → 다시 읽기 지문 → 보호
//!   (`PROTECTED_TARGET`, 불변식 2) → 버튼 없음(D-4 — 다른 계정·그룹·가장 높은 권한·`\Microsoft\`·정의를 못 읽음 = `ELEVATION_REQUIRED`) →
//!   [삭제] 만: M-3 ⓐⓑⓒ → `get_Xml` → ⓓ `TASK_VALIDATE_ONLY` → (R12-T8) 같은 글자의 되돌리기 사전 검사 → 보관 저장·해시 확인(실패 = 지우지 않음).
//! - **결과 모름**(R12-T8 · 구현 검토 R12I-M1 · M-10): 뒷단이 기다림 상한(`CALL_WAIT` 5분)을 넘겨 [`BackendError::Timeout`] 을 주면 그 행은
//!   `failed`·`not_applied` 로 닫지 않고 `pending` 으로 둔다(응답 = 결과 모름). 실제 뒷단은 COM 작업 스레드 **하나**가 일을 차례로 처리하므로
//!   다음 목록·시작 때의 재확정 열거는 늦게 끝나는 그 일 **뒤에** 돈다 — 재확정이 보는 상태가 그 일의 실제 결과다(그 사이 행은 `inflight` 가
//!   아니어도 덮이지 않는다). 지운 작업이면 확정 뒤 [되돌리기] 가 그대로 열린다(보관 파일은 삭제 전에 이미 있다).
//! - **Windows 가 막으면**(판정을 통과했어도 — D-4 마지막 방어) `E_ACCESSDENIED` 를 `ELEVATION_REQUIRED` 로 바꿔 그 행에 기록한다(변경 0).
//! - [실행] = `IRegisteredTask::Run` 만(D-5) — 비활성이면 `SCHED_E_TASK_DISABLED` → `not_applied`(이유 `task_disabled` — '꺼진 작업은 먼저 켜세요').
//!   [중지] `S_FALSE` → `not_applied`(이유 `stop_not_permitted`, L-2). [켜기]·[끄기] 는 `put_Enabled` 뒤 `get_Enabled`·`get_State` 로 다시 읽어 확정
//!   (이미 그 상태면 쓰지도 기록하지도 않는다).
//! - **시간 제한**(M-10): 앱은 `ipc::tools::tasks::handle_limited` 로 부른다 — 화면 응답은 30초까지, 일은 끝까지 돌아 기록을 확정한다. 돌고 있는
//!   동작의 행은 재확정이 건드리지 않는다(`inflight`).
//! - 행위자는 사용자뿐(묶음 `actor='user'` — DB CHECK). 대시보드 다리만 부른다(F-00.18, `ipc::tools::gate`).

use super::backend::{BackendError, StopOutcome, TasksBackend};
use super::model::{
    self, CATALOG_KEY_DELETE, CATALOG_KEY_ENABLED, CATALOG_KEY_RUN, CATALOG_KEY_STOP, DIRECTION_DELETE, DIRECTION_OFF, DIRECTION_ON,
    DIRECTION_RESTORE, DIRECTION_RUN, DIRECTION_STOP, E_ACCESSDENIED, RawTask, SCHED_E_TASK_DISABLED, TaskState, Verdict, ViewOnly,
};
use super::record::{self, DeletedRow, NewRow, Pending};
use super::vault::{self, Vault};
use crate::error::{CoreError, ErrorCode};
use crate::tools::lock::{ToolsGuard, ToolsLock};
use crate::tools::startup::limits::Limits;
use crate::tools::startup::model::target_ref;
use crate::tools::startup::service::protected_error;
use crate::winset::store;
use crate::winset::types::{ChangeResult, ChangeState, Origin};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

/// 미리보기 토큰 만료(5분 — 03 §5.10 미리보기 토큰과 같은 길이).
pub const PREVIEW_TTL_MS: i64 = 5 * 60 * 1000;
/// 목록에 싣는 "지운 작업" 행 수 상한.
pub const DELETED_LIMIT: i64 = 200;

pub const LIST_FAILED: &str = crate::i18n::table::resp_tools::TASKS_LIST_FAILED.ko;
pub const DELETE_BLOCKED_MESSAGE: &str = crate::i18n::table::resp_tools::TASKS_DELETE_BLOCKED.ko;
pub const VAULT_FAILED_MESSAGE: &str = crate::i18n::table::resp_tools::TASKS_VAULT_FAILED.ko;
pub const READ_DENIED_MESSAGE: &str = crate::i18n::table::resp_tools::TASKS_READ_DENIED.ko;

/// 동작.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskAction {
    Run,
    Stop,
    Enable,
    Disable,
    Delete,
}

impl TaskAction {
    pub const ALL: [TaskAction; 5] = [TaskAction::Run, TaskAction::Stop, TaskAction::Enable, TaskAction::Disable, TaskAction::Delete];

    pub fn code(self) -> &'static str {
        match self {
            TaskAction::Run => "run",
            TaskAction::Stop => "stop",
            TaskAction::Enable => "enable",
            TaskAction::Disable => "disable",
            TaskAction::Delete => "delete",
        }
    }

    pub fn parse(s: &str) -> Option<TaskAction> {
        TaskAction::ALL.into_iter().find(|a| a.code() == s)
    }
}

/// 목록의 작업 하나(판정 포함 — 응답은 `payload` 가 H-1 정규화해 싣는다).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskEntry {
    pub task: RawTask,
    pub verdict: Verdict,
}

impl TaskEntry {
    /// 버튼 이름들(화면이 그린다): `run`·`stop`·(`disable` 또는 `enable`)·`delete`(M-3 ⓐⓑⓒ 통과).
    pub fn buttons(&self) -> Vec<&'static str> {
        if !self.verdict.actionable() {
            return Vec::new();
        }
        let mut b = vec!["run", "stop", if self.task.enabled { "disable" } else { "enable" }];
        if self.verdict.delete_allowed() {
            b.push("delete");
        }
        b
    }
}

struct Listed {
    id: String,
    entry: TaskEntry,
    fingerprint: String,
}

struct Snapshot {
    token: String,
    created_ms: i64,
    items: Vec<Listed>,
}

/// `list` 결과.
pub struct ListView {
    pub preview_token: String,
    pub expires_at_ms: i64,
    pub tasks: Vec<(String, TaskEntry)>,
    /// 되돌릴 수 있는 지운 작업(변경 기록의 [되돌리기])
    pub deleted: Vec<DeletedRow>,
    pub truncated: bool,
    pub folders_failed: usize,
    /// 보관 파일 수(L-8 안내)
    pub vault_files: usize,
}

/// 동작·되돌리기 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionOutcome {
    /// 쓰지 않았다(이미 그 상태) — 기록도 없다
    pub unchanged: bool,
    pub batch_id: Option<i64>,
    pub change_id: Option<i64>,
    pub result: Option<ChangeResult>,
    pub state: Option<ChangeState>,
    /// 응답 코드(`NOT_APPLIED`·`ELEVATION_REQUIRED`·HRESULT 글자)
    pub error_code: Option<String>,
    /// 이유 코드(`task_disabled`·`stop_not_permitted`·되돌리기 거부 이유)
    pub reason: Option<&'static str>,
    /// 되돌리기만: 원래 행이 된 상태(`reverted`·`revert_failed`)
    pub original_state: Option<ChangeState>,
    /// 끝난 뒤 다시 읽은 작업 상태·켜짐(못 읽음·없어짐 = `None`)
    pub now_state: Option<TaskState>,
    pub now_enabled: Option<bool>,
}

impl ActionOutcome {
    pub(super) fn unchanged(t: &RawTask) -> ActionOutcome {
        ActionOutcome {
            unchanged: true,
            batch_id: None,
            change_id: None,
            result: None,
            state: None,
            error_code: None,
            reason: None,
            original_state: None,
            now_state: Some(t.state),
            now_enabled: Some(t.enabled),
        }
    }
}

/// 시작·목록 때 재확정 결과.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecoverReport {
    pub ok: usize,
    pub not_applied: usize,
    pub batches_closed: usize,
    /// 열거를 못 해 결과 모름으로 둔 행
    pub left_pending: usize,
}

/// 돌고 있는 동작의 행 id — 버려질 때(패닉 포함) 뺀다.
pub(super) struct Inflight {
    set: Arc<Mutex<BTreeSet<i64>>>,
    id: i64,
}

impl Drop for Inflight {
    fn drop(&mut self) {
        self.set.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.id);
    }
}

pub(super) fn expired() -> CoreError {
    CoreError::new(ErrorCode::PreviewExpired)
}

pub(super) fn internal<E>(_e: E) -> CoreError {
    CoreError::new(ErrorCode::Internal)
}

/// 버튼 없는 작업의 거부(이유별 문구 — 경로·이름 없음).
pub(super) fn view_only_error(v: ViewOnly) -> CoreError {
    use crate::i18n::table::resp_tools as rt;
    let msg = match v {
        ViewOnly::Unreadable => rt::TASKS_VIEW_UNREADABLE,
        ViewOnly::NotMine => rt::TASKS_VIEW_NOT_MINE,
        ViewOnly::HighestRunLevel => rt::TASKS_VIEW_HIGHEST,
        ViewOnly::MicrosoftFolder => rt::TASKS_VIEW_MICROSOFT,
    };
    CoreError::text(ErrorCode::ElevationRequired, msg.key)
}

/// 예약 작업 서비스.
pub struct TasksService<B: TasksBackend> {
    pub(super) backend: B,
    pub(super) vault: Vault,
    snapshot: Mutex<Option<Snapshot>>,
    pub(super) revert_slot: Mutex<Option<super::revert::RevertSlot>>,
    busy: ToolsLock,
    pub(super) inflight: Arc<Mutex<BTreeSet<i64>>>,
    limits: Limits,
}

impl<B: TasksBackend> TasksService<B> {
    /// 기본 시간 제한으로 만든다(잠금은 이 서비스만의 것 — 앱은 [`Self::with_lock`]). `vault_dir` = `DataHome::tasks_vault_dir()`.
    pub fn new(backend: B, vault_dir: std::path::PathBuf) -> TasksService<B> {
        Self::with_lock(backend, vault_dir, Limits::default(), ToolsLock::new())
    }

    /// 시간 제한·도구 공용 잠금을 받아 만든다.
    pub fn with_lock(backend: B, vault_dir: std::path::PathBuf, limits: Limits, lock: ToolsLock) -> TasksService<B> {
        TasksService {
            backend,
            vault: Vault::new(vault_dir),
            snapshot: Mutex::new(None),
            revert_slot: Mutex::new(None),
            busy: lock,
            inflight: Arc::new(Mutex::new(BTreeSet::new())),
            limits,
        }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    pub fn tools_lock(&self) -> &ToolsLock {
        &self.busy
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    pub fn is_busy(&self) -> bool {
        self.busy.is_busy()
    }

    pub(super) fn lock(&self) -> Result<ToolsGuard, CoreError> {
        self.busy.acquire(self.limits.give_up)
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Option<Snapshot>> {
        self.snapshot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn tref(&self, path: &str) -> String {
        target_ref(path, &self.backend.user_terms())
    }

    /// 판정 묶음(D-4·보호·M-3 ⓐⓑⓒ).
    pub(super) fn verdict(&self, t: &RawTask) -> Verdict {
        let names = self.backend.my_names();
        let me = self.backend.self_exe();
        let sid = |s: &str| self.backend.sid_matches_me(s);
        let expand = |s: &str| self.backend.expand(s);
        let long = |s: &str| self.backend.long_path(s);
        model::judge(t, &names, &sid, &expand, &long, me.as_deref())
    }

    /// 정의가 내 것인가(되돌리기 재검사·다시 읽기 비교).
    pub(super) fn mine(&self, def: &model::TaskDef) -> bool {
        let names = self.backend.my_names();
        let sid = |s: &str| self.backend.sid_matches_me(s);
        model::judge_owner(&def.principal, &names, &sid) == model::Owner::Mine
    }

    pub(super) fn track(&self, change_id: i64) -> Inflight {
        self.inflight.lock().unwrap_or_else(PoisonError::into_inner).insert(change_id);
        Inflight { set: Arc::clone(&self.inflight), id: change_id }
    }

    /// 목록 — 루트부터 재귀 열거(숨김 포함), 판정을 붙여 새 식별자·토큰을 발급한다(이전 목록의 식별자는 무효).
    pub fn list(&self, conn: &Connection, now_ms: i64) -> Result<ListView, CoreError> {
        let listing = self.backend.enumerate().map_err(|_| CoreError::text(ErrorCode::Internal, crate::i18n::table::resp_tools::TASKS_LIST_FAILED.key))?;
        let mut tasks: Vec<TaskEntry> = listing.tasks.into_iter().map(|t| TaskEntry { verdict: self.verdict(&t), task: t }).collect();
        tasks.sort_by(|a, b| {
            a.task.folder().to_lowercase().cmp(&b.task.folder().to_lowercase()).then_with(|| a.task.name.to_lowercase().cmp(&b.task.name.to_lowercase()))
        });
        let new_id = || crate::winset::confirm::random_token().ok_or_else(|| CoreError::new(ErrorCode::Internal));
        let token = new_id()?;
        let mut items = Vec::with_capacity(tasks.len());
        let mut view = Vec::with_capacity(tasks.len());
        for e in tasks {
            let id = new_id()?;
            view.push((id.clone(), e.clone()));
            items.push(Listed { id, fingerprint: model::fingerprint(&e.task), entry: e });
        }
        *self.slot() = Some(Snapshot { token: token.clone(), created_ms: now_ms, items });
        Ok(ListView {
            preview_token: token,
            expires_at_ms: now_ms.saturating_add(PREVIEW_TTL_MS),
            tasks: view,
            deleted: record::deleted_rows(conn, DELETED_LIMIT).unwrap_or_default(),
            truncated: listing.truncated,
            folders_failed: listing.folders_failed,
            vault_files: self.vault.count(),
        })
    }

    fn lookup(&self, task_id: &str, token: &str, now_ms: i64) -> Result<(RawTask, String), CoreError> {
        let slot = self.slot();
        let snap = slot.as_ref().ok_or_else(expired)?;
        let same = crate::peers::crypto::constant_time_eq(snap.token.as_bytes(), token.as_bytes());
        let fresh = (0..=PREVIEW_TTL_MS).contains(&(now_ms - snap.created_ms));
        if !same || !fresh {
            return Err(expired());
        }
        let item = snap.items.iter().find(|i| crate::peers::crypto::constant_time_eq(i.id.as_bytes(), task_id.as_bytes())).ok_or_else(expired)?;
        Ok((item.entry.task.clone(), item.fingerprint.clone()))
    }

    fn update_listed(&self, task_id: &str, task: Option<RawTask>) {
        let mut slot = self.slot();
        let Some(snap) = slot.as_mut() else { return };
        match task {
            Some(t) => {
                let verdict = self.verdict(&t);
                if let Some(item) = snap.items.iter_mut().find(|i| i.id == task_id) {
                    item.fingerprint = model::fingerprint(&t);
                    item.entry = TaskEntry { task: t, verdict };
                }
            }
            None => snap.items.retain(|i| i.id != task_id),
        }
    }

    /// 동작(F-32.2·F-32.3) — 머리말의 거부 순서와 기록 규칙.
    pub fn action(&self, conn: &Connection, task_id: &str, action: TaskAction, preview_token: &str, now_ms: i64) -> Result<ActionOutcome, CoreError> {
        let (listed, fp) = self.lookup(task_id, preview_token, now_ms)?;
        let _guard = self.lock()?;
        let fresh = self.backend.task(&listed.path).map_err(|_| CoreError::text(ErrorCode::Internal, crate::i18n::table::resp_tools::TASKS_LIST_FAILED.key))?.ok_or_else(expired)?;
        if model::fingerprint(&fresh) != fp {
            return Err(expired());
        }
        let v = self.verdict(&fresh);
        if let Some(r) = v.locked() {
            return Err(protected_error(r));
        }
        if let Some(why) = v.view_only {
            return Err(view_only_error(why));
        }
        let out = match action {
            TaskAction::Run => self.do_run(conn, &fresh, now_ms)?,
            TaskAction::Stop => self.do_stop(conn, &fresh, now_ms)?,
            TaskAction::Enable => self.do_enabled(conn, &fresh, true, now_ms)?,
            TaskAction::Disable => self.do_enabled(conn, &fresh, false, now_ms)?,
            TaskAction::Delete => {
                if v.delete_block.is_some() {
                    return Err(CoreError::invalid_text(crate::i18n::table::resp_tools::TASKS_DELETE_BLOCKED.key));
                }
                self.do_delete(conn, &fresh, now_ms)?
            }
        };
        let after = self.backend.task(&fresh.path).ok().flatten();
        self.update_listed(task_id, after);
        Ok(out)
    }

    /// 행 확정 + 묶음 닫기. 늦게 끝나 재확정이 먼저 확정했으면(바뀐 행 0) 그대로 둔다.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn settle(
        &self,
        conn: &Connection,
        p: Pending,
        result: ChangeResult,
        state: ChangeState,
        verified: Option<&str>,
        code: Option<&str>,
        original: Option<i64>,
        now_ms: i64,
    ) -> Result<Option<ChangeState>, CoreError> {
        let ok = result == ChangeResult::Ok;
        let tx = conn.unchecked_transaction().map_err(internal)?;
        let settled = store::settle_change(&tx, p.change_id, result, state, verified, code, ok.then_some(now_ms)).map_err(internal)?;
        let mut original_state = None;
        if let Some(orig) = original
            && settled == 1
        {
            let (st, at) = if ok { (ChangeState::Reverted, Some(now_ms)) } else { (ChangeState::RevertFailed, None) };
            store::set_original_state(&tx, orig, st, at).map_err(internal)?;
            original_state = Some(st);
        }
        tx.commit().map_err(internal)?;
        store::finish_batch(conn, p.batch_id, now_ms).map_err(internal)?;
        Ok(original_state)
    }

    pub(super) fn outcome(p: Pending, result: ChangeResult, state: ChangeState, code: Option<String>, reason: Option<&'static str>, now: Option<&RawTask>) -> ActionOutcome {
        ActionOutcome {
            unchanged: false,
            batch_id: Some(p.batch_id),
            change_id: Some(p.change_id),
            result: Some(result),
            state: Some(state),
            error_code: code,
            reason,
            original_state: None,
            now_state: now.map(|t| t.state),
            now_enabled: now.map(|t| t.enabled),
        }
    }

    /// 결과 모름(다시 읽지 못함) — 행은 `pending` 으로 두고 다음 목록·시작 때 확정한다.
    fn unknown(p: Pending) -> ActionOutcome {
        Self::outcome(p, ChangeResult::Pending, ChangeState::Pending, None, None, None)
    }

    /// Windows 가 거부한 호출의 행(접근 거부 = `ELEVATION_REQUIRED`). 뒷단 기다림 상한을 넘긴 호출([`BackendError::Timeout`])은 거부가
    /// 아니다 — 행을 확정하지 않고 결과 모름으로 둔다(R12-T8 · 구현 검토 R12I-M1, M-10).
    fn refused_by_windows(&self, conn: &Connection, p: Pending, e: BackendError, now_ms: i64) -> Result<ActionOutcome, CoreError> {
        let (code, reason) = match e {
            BackendError::Timeout => return Ok(Self::unknown(p)),
            BackendError::Os(E_ACCESSDENIED) => (ErrorCode::ElevationRequired.as_str().to_owned(), Some("access_denied")),
            BackendError::Os(hr) => (model::hresult_text(hr), None),
            BackendError::BadArgument => (ErrorCode::InvalidRequest.as_str().to_owned(), None),
        };
        self.settle(conn, p, ChangeResult::Failed, ChangeState::NotApplied, None, Some(&code), None, now_ms)?;
        Ok(Self::outcome(p, ChangeResult::Failed, ChangeState::NotApplied, Some(code), reason, None))
    }

    fn pending(&self, conn: &Connection, row: &NewRow<'_>, now_ms: i64) -> Result<Pending, CoreError> {
        record::insert_pending(conn, row, now_ms).map_err(internal)
    }

    fn do_run(&self, conn: &Connection, t: &RawTask, now_ms: i64) -> Result<ActionOutcome, CoreError> {
        let tref = self.tref(&t.path);
        let row = NewRow {
            origin: Origin::Apply,
            catalog_key: CATALOG_KEY_RUN,
            direction: DIRECTION_RUN,
            target_ref: &tref,
            before_json: Some(model::encode_state(t.state)),
            after_json: model::encode_requested(DIRECTION_RUN),
            artifact_ref: None,
            revert_of: None,
        };
        let p = self.pending(conn, &row, now_ms)?;
        let _inflight = self.track(p.change_id);
        match self.backend.run(&t.path) {
            Ok(()) => {
                let Ok(Some(back)) = self.backend.task(&t.path) else { return Ok(Self::unknown(p)) };
                self.settle(conn, p, ChangeResult::Ok, ChangeState::Applied, Some(&model::encode_state(back.state)), None, None, now_ms)?;
                Ok(Self::outcome(p, ChangeResult::Ok, ChangeState::Applied, None, None, Some(&back)))
            }
            // D-5: 비활성 작업 — '꺼진 작업은 먼저 켜세요'
            Err(BackendError::Os(SCHED_E_TASK_DISABLED)) => {
                let code = model::hresult_text(SCHED_E_TASK_DISABLED);
                let back = self.backend.task(&t.path).ok().flatten();
                let verified = back.as_ref().map(|b| model::encode_state(b.state));
                self.settle(conn, p, ChangeResult::NotApplied, ChangeState::NotApplied, verified.as_deref(), Some(&code), None, now_ms)?;
                Ok(Self::outcome(p, ChangeResult::NotApplied, ChangeState::NotApplied, Some(code), Some("task_disabled"), back.as_ref()))
            }
            Err(e) => self.refused_by_windows(conn, p, e, now_ms),
        }
    }

    fn do_stop(&self, conn: &Connection, t: &RawTask, now_ms: i64) -> Result<ActionOutcome, CoreError> {
        let tref = self.tref(&t.path);
        let row = NewRow {
            origin: Origin::Apply,
            catalog_key: CATALOG_KEY_STOP,
            direction: DIRECTION_STOP,
            target_ref: &tref,
            before_json: Some(model::encode_state(t.state)),
            after_json: model::encode_requested(DIRECTION_STOP),
            artifact_ref: None,
            revert_of: None,
        };
        let p = self.pending(conn, &row, now_ms)?;
        let _inflight = self.track(p.change_id);
        match self.backend.stop(&t.path) {
            Ok(StopOutcome::Stopped) => {
                let Ok(Some(back)) = self.backend.task(&t.path) else { return Ok(Self::unknown(p)) };
                self.settle(conn, p, ChangeResult::Ok, ChangeState::Applied, Some(&model::encode_state(back.state)), None, None, now_ms)?;
                Ok(Self::outcome(p, ChangeResult::Ok, ChangeState::Applied, None, None, Some(&back)))
            }
            // L-2: S_FALSE 를 성공으로 오인하지 않는다
            Ok(StopOutcome::NotPermitted) => {
                let code = ErrorCode::NotApplied.as_str().to_owned();
                let back = self.backend.task(&t.path).ok().flatten();
                let verified = back.as_ref().map(|b| model::encode_state(b.state));
                self.settle(conn, p, ChangeResult::NotApplied, ChangeState::NotApplied, verified.as_deref(), Some(&code), None, now_ms)?;
                Ok(Self::outcome(p, ChangeResult::NotApplied, ChangeState::NotApplied, Some(code), Some("stop_not_permitted"), back.as_ref()))
            }
            Err(e) => self.refused_by_windows(conn, p, e, now_ms),
        }
    }

    /// 켜기·끄기(L-2): `put_Enabled` → `get_Enabled`·`get_State` 로 다시 읽어 확정. `original` = 되돌리기면 원래 행.
    pub(super) fn do_enabled_inner(
        &self,
        conn: &Connection,
        t: &RawTask,
        want: bool,
        origin: Origin,
        original: Option<i64>,
        now_ms: i64,
    ) -> Result<ActionOutcome, CoreError> {
        let tref = self.tref(&t.path);
        let row = NewRow {
            origin,
            catalog_key: CATALOG_KEY_ENABLED,
            direction: if want { DIRECTION_ON } else { DIRECTION_OFF },
            target_ref: &tref,
            before_json: Some(model::encode_enabled(t.enabled)),
            after_json: model::encode_enabled(want),
            artifact_ref: None,
            revert_of: original,
        };
        let p = self.pending(conn, &row, now_ms)?;
        let _inflight = self.track(p.change_id);
        if let Err(e) = self.backend.set_enabled(&t.path, want) {
            if e == BackendError::Timeout {
                // R12I-M1: 결과 모름 — 이 행도 원래 행(되돌리기)도 단정하지 않는다
                return Ok(Self::unknown(p));
            }
            let mut out = self.refused_by_windows(conn, p, e, now_ms)?;
            if let Some(orig) = original {
                store::set_original_state(conn, orig, ChangeState::RevertFailed, None).map_err(internal)?;
                out.original_state = Some(ChangeState::RevertFailed);
            }
            return Ok(out);
        }
        let Ok(Some(back)) = self.backend.task(&t.path) else { return Ok(Self::unknown(p)) };
        let verified = model::encode_task_state(back.enabled, back.state);
        let (result, state, code) = match (back.enabled == want, original.is_some()) {
            (true, true) => (ChangeResult::Ok, ChangeState::Reverted, None),
            (true, false) => (ChangeResult::Ok, ChangeState::Applied, None),
            (false, _) => (ChangeResult::NotApplied, ChangeState::NotApplied, Some(ErrorCode::NotApplied.as_str().to_owned())),
        };
        let original_state = self.settle(conn, p, result, state, Some(&verified), code.as_deref(), original, now_ms)?;
        let mut out = Self::outcome(p, result, state, code, None, Some(&back));
        out.original_state = original_state;
        Ok(out)
    }

    fn do_enabled(&self, conn: &Connection, t: &RawTask, want: bool, now_ms: i64) -> Result<ActionOutcome, CoreError> {
        if t.enabled == want {
            return Ok(ActionOutcome::unchanged(t));
        }
        self.do_enabled_inner(conn, t, want, Origin::Apply, None, now_ms)
    }

    /// 삭제(불변식 4 · M-3 ⓓ · M-1): `get_Xml` → `TASK_VALIDATE_ONLY` → (R12-T8 · R12I-M2) 되돌리기 사전 검사 → 보관 저장·해시 확인 →
    /// `pending`(artifact_ref = 해시) → `DeleteTask` → 다시 읽어 없어졌는지. 보관에 실패하면 지우지 않는다.
    ///
    /// 되돌리기 사전 검사: **보관할 바로 그 글자**를 `NewTask`+`put_XmlText` 로 Windows 가 해석한 정의를 되돌리기와 같은 판정
    /// ([`Self::restorable`] — URI·주체(사용자 표기)·보호·M-3 ⓐⓑⓒ)에 넣고, 그 URI 가 이 작업 경로이며 열거 때 정의와 같을 때만 지운다. 하나라도
    /// 어긋나면 "지우면 다시 등록할 수 없습니다 — 끄기를 쓰세요"(변경·보관·기록 0). 비용 = COM 호출 1회.
    fn do_delete(&self, conn: &Connection, t: &RawTask, now_ms: i64) -> Result<ActionOutcome, CoreError> {
        let Some(def) = t.def.as_ref() else { return Err(view_only_error(ViewOnly::Unreadable)) };
        let xml = match self.backend.xml(&t.path) {
            Ok(x) => x,
            Err(BackendError::Os(E_ACCESSDENIED)) => return Err(CoreError::text(ErrorCode::ElevationRequired, crate::i18n::table::resp_tools::TASKS_READ_DENIED.key)),
            Err(_) => return Err(CoreError::text(ErrorCode::Internal, crate::i18n::table::resp_tools::TASKS_VAULT_FAILED.key)),
        };
        let blocked = || CoreError::invalid_text(crate::i18n::table::resp_tools::TASKS_DELETE_BLOCKED.key);
        // M-3 ⓓ — 같은 바이트(보관할 글자)로 형식 검증. 실패 = 지우면 다시 등록할 수 없다
        if self.backend.validate_only(&t.path, &xml, model::register_logon(def)).is_err() {
            return Err(blocked());
        }
        // R12I-M2 — 같은 글자를 Windows 가 해석한 정의로 되돌리기 판정을 미리 돌린다
        let tref = self.tref(&t.path);
        let parsed = self.backend.parse_definition(&xml).map_err(|_| blocked())?;
        let same_place = parsed.uri.to_lowercase() == t.path.to_lowercase();
        if !same_place || self.restorable(&parsed, &tref).is_err() || !model::same_definition(def, &parsed, self.mine(def), self.mine(&parsed)) {
            return Err(blocked());
        }
        let sha = self.vault.store(&vault::encode(&xml)).map_err(|_| CoreError::text(ErrorCode::Internal, crate::i18n::table::resp_tools::TASKS_VAULT_FAILED.key))?;
        let row = NewRow {
            origin: Origin::Apply,
            catalog_key: CATALOG_KEY_DELETE,
            direction: DIRECTION_DELETE,
            target_ref: &tref,
            before_json: Some(model::encode_task_state(t.enabled, t.state)),
            after_json: model::encode_absent(),
            artifact_ref: Some(&sha),
            revert_of: None,
        };
        let p = self.pending(conn, &row, now_ms)?;
        let _inflight = self.track(p.change_id);
        if let Err(e) = self.backend.delete(&t.path) {
            return self.refused_by_windows(conn, p, e, now_ms);
        }
        match self.backend.task(&t.path) {
            Ok(None) => {
                self.settle(conn, p, ChangeResult::Ok, ChangeState::Applied, Some(&model::encode_absent()), None, None, now_ms)?;
                Ok(Self::outcome(p, ChangeResult::Ok, ChangeState::Applied, None, None, None))
            }
            Ok(Some(back)) => {
                let code = ErrorCode::NotApplied.as_str().to_owned();
                self.settle(conn, p, ChangeResult::NotApplied, ChangeState::NotApplied, Some(&model::encode_present()), Some(&code), None, now_ms)?;
                Ok(Self::outcome(p, ChangeResult::NotApplied, ChangeState::NotApplied, Some(code), None, Some(&back)))
            }
            Err(_) => Ok(Self::unknown(p)),
        }
    }

    /// 시작 때 한 번·목록 때: 이 도구의 `pending` 행(돌고 있는 동작의 행은 빼고)을 실제 상태로 확정한다. 작업을 열거하지 못하면 아무것도
    /// 바꾸지 않는다(결과 모름 그대로). 다른 도구·설정 행은 건드리지 않는다. 변경이 돌고 있으면(공용 잠금) `BUSY`.
    pub fn recover_pending(&self, conn: &Connection, now_ms: i64) -> Result<RecoverReport, CoreError> {
        let _guard = self.lock()?;
        let inflight = self.inflight.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let rows: Vec<_> =
            store::pending_tool_changes(conn).map_err(internal)?.into_iter().filter(|r| record::is_tasks_key(&r.catalog_key) && !inflight.contains(&r.id)).collect();
        let mut rep = RecoverReport::default();
        if rows.is_empty() {
            return Ok(rep);
        }
        let Ok(listing) = self.backend.enumerate() else {
            rep.left_pending = rows.len();
            return Ok(rep);
        };
        let mut by_ref: BTreeMap<String, Vec<RawTask>> = BTreeMap::new();
        for t in listing.tasks {
            by_ref.entry(self.tref(&t.path)).or_default().push(t);
        }
        let mut batches = BTreeSet::new();
        for row in rows {
            let is_revert = matches!(store::batch_origin(conn, row.batch_id).map_err(internal)?, Some(Origin::Revert | Origin::RevertAll));
            let tref = record::target_ref_of(conn, row.id).map_err(internal)?;
            let hits = tref.as_deref().and_then(|t| by_ref.get(t)).map(Vec::as_slice).unwrap_or(&[]);
            let unique = if hits.len() == 1 { hits.first() } else { None };
            let crash = || (ChangeResult::NotApplied, None, Some("unknown_after_crash".to_owned()));
            let (result, verified, code) = match (row.catalog_key.as_str(), row.direction.as_str()) {
                (CATALOG_KEY_ENABLED, _) => match (unique, model::decode_enabled(&row.after_json)) {
                    (Some(t), Some(want)) if t.enabled == want => (ChangeResult::Ok, Some(model::encode_task_state(t.enabled, t.state)), None),
                    (Some(t), Some(_)) => (ChangeResult::NotApplied, Some(model::encode_task_state(t.enabled, t.state)), Some("NOT_APPLIED".to_owned())),
                    _ => crash(),
                },
                (CATALOG_KEY_DELETE, DIRECTION_DELETE) if tref.is_some() => {
                    if hits.is_empty() {
                        (ChangeResult::Ok, Some(model::encode_absent()), None)
                    } else {
                        (ChangeResult::NotApplied, Some(model::encode_present()), Some("NOT_APPLIED".to_owned()))
                    }
                }
                (CATALOG_KEY_DELETE, DIRECTION_RESTORE) if tref.is_some() => {
                    if hits.is_empty() {
                        (ChangeResult::NotApplied, Some(model::encode_absent()), Some("NOT_APPLIED".to_owned()))
                    } else {
                        (ChangeResult::Ok, Some(model::encode_present()), None)
                    }
                }
                // 실행·중지: 끝났는지 알 길이 없다 — 결과 모름을 not_applied 로 닫되 이유를 남긴다
                _ => crash(),
            };
            let ok = result == ChangeResult::Ok;
            let state = match (ok, is_revert) {
                (true, true) => ChangeState::Reverted,
                (true, false) => ChangeState::Applied,
                (false, _) => ChangeState::NotApplied,
            };
            let tx = conn.unchecked_transaction().map_err(internal)?;
            store::settle_change(&tx, row.id, result, state, verified.as_deref(), code.as_deref(), ok.then_some(now_ms)).map_err(internal)?;
            if is_revert && let Some(orig) = store::revert_original(&tx, &row).map_err(internal)? {
                let (st, at) = if ok { (ChangeState::Reverted, Some(now_ms)) } else { (ChangeState::RevertFailed, None) };
                store::set_original_state(&tx, orig, st, at).map_err(internal)?;
            }
            tx.commit().map_err(internal)?;
            if ok {
                rep.ok += 1;
            } else {
                rep.not_applied += 1;
            }
            batches.insert(row.batch_id);
        }
        for b in batches {
            if record::pending_in_batch(conn, b).map_err(internal)? == 0 && store::finish_batch(conn, b, now_ms).map_err(internal)?.is_some() {
                rep.batches_closed += 1;
            }
        }
        Ok(rep)
    }

    /// 목록 때(M-10 "다음 열거에서 확정"): 돌고 있는 변경이 없으면 남은 `pending` 행을 확정한다. 실패는 목록을 막지 않는다.
    pub fn settle_unknown(&self, conn: &Connection, now_ms: i64) -> Option<RecoverReport> {
        self.recover_pending(conn, now_ms).ok()
    }
}
