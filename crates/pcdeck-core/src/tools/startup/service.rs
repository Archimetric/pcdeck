//! 시작 프로그램 서비스 — 목록 한 자리(불투명 `entry_id` + 미리보기 토큰), 스위치(선기록 → 쓰기 → 다시 읽기 → 확정), 되돌리기(새 묶음),
//! [파일 위치 열기], 시작 때 `pending` 재확정. 앱은 하나만 둔다(`BUSY` 잠금·목록 자리가 안에 있다).
//!
//! - **식별자**(불변식 3): `set`·`open_location` 은 직전 `list` 가 발급한 `entry_id` 만 받는다(경로·레지스트리 위치를 밖에서 받지 않음).
//!   새 `list` 가 나오면 이전 목록의 식별자는 모두 `PREVIEW_EXPIRED`. `set` 은 그 항목을 **다시 읽어** 지문(자리·이름·명령줄·
//!   `StartupApproved` 바이트·보호 판정)이 목록 때와 다르면 `PREVIEW_EXPIRED`(그 사이 바뀜 — 다시 목록을 받게 한다).
//! - **미리보기 토큰**: `list` 응답의 `preview_token`(5분). `set` 의 `preview_token` 이 지금 목록의 것이 아니거나 5분이 지났으면
//!   `PREVIEW_EXPIRED`. 스위치가 성공하면 그 항목의 지문만 새 값으로 바꿔 같은 목록에서 다시 켜고 끌 수 있다.
//! - **거부 순서**: 식별자·토큰(`PREVIEW_EXPIRED`) → 잠금(`BUSY`) → 다시 읽기 지문 → 보호(`PROTECTED_TARGET`) → 내 몫 아님
//!   (`ELEVATION_REQUIRED`) → 형식 모름(`INVALID_REQUEST`). 어느 거부든 쓰기·기록 0.
//! - 행위자는 사용자뿐(묶음 `actor='user'` — DB CHECK). 이 서비스는 대시보드 다리만 부른다(F-00.18, `ipc::tools::gate`).
//! - **잠금과 시간 제한**(M-10, R12-T1b — [`super::limits`]): 변경(스위치·되돌리기·재확정)은 잠금 하나를 쥐고 돈다. R12-T2 부터 이 잠금은
//!   **도구 공용**([`crate::tools::lock::ToolsLock`] — 기본 앱·예약 작업이 바꾸는 동안 여기 변경도 `BUSY`, 그 반대도). 잠금은 버려질 때(패닉 포함)
//!   풀리고, 쥔 지 [`Limits::give_up`](5분)이 지나면 낡은 잠금으로 보고 다음 요청이 넘겨받는다(영구 `BUSY` 없음). 넘겨받은 뒤 늦게 끝난 일은
//!   잠금을 풀지 않고(자기 몫이 아니다), 이미 확정된 행을 바꾸지 않는다.

use super::backend::{BackendError, StartupBackend};
use super::enumerate::{Entry, SourceStatus, enumerate_all, enumerate_location};
use super::model::{
    Approved, BYTE_ON, DIRECTION_OFF, DIRECTION_ON, Locality, Location, RawValue, State, UserSlot, bytes_for, decode_value, encode_value,
    locality, target_ref,
};
use super::limits::Limits;
use super::record::{self, Pending};
use crate::error::{CoreError, ErrorCode};
use crate::protect::static_judge::StaticReason;
use crate::tools::lock::{ToolsGuard, ToolsLock};
use crate::winset::store;
use crate::winset::types::{ChangeResult, ChangeState, Origin};
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

/// 미리보기 토큰 만료(5분 — 03 §5.10 의 미리보기 토큰과 같은 길이).
pub const PREVIEW_TTL_MS: i64 = 5 * 60 * 1000;

/// 거부 문구(경로·값 없음).
pub const ELEVATION_MESSAGE: &str = crate::i18n::table::resp_tools::STARTUP_ELEVATION.ko;
pub const FORMAT_UNKNOWN_MESSAGE: &str = crate::i18n::table::resp_tools::STARTUP_FORMAT_UNKNOWN.ko;
pub const NO_LOCATION_MESSAGE: &str = crate::i18n::table::resp_tools::STARTUP_NO_LOCATION.ko;

struct Listed {
    id: String,
    entry: Entry,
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
    /// (entry_id, 항목)
    pub items: Vec<(String, Entry)>,
    pub sources: Vec<SourceStatus>,
    /// 항목마다 메모리(커밋 바이트, `items` 와 같은 순서 — R13 T-C D-12). 비었으면(표본 없음) 모두 `null`. [`StartupService::attach_memory`]
    pub memory: Vec<Option<i64>>,
}

/// 스위치·되돌리기 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetOutcome {
    /// 쓰지 않았다(이미 그 상태) — 기록도 없다
    pub unchanged: bool,
    pub batch_id: Option<i64>,
    pub change_id: Option<i64>,
    pub result: Option<ChangeResult>,
    pub state: Option<ChangeState>,
    pub error_code: Option<String>,
    /// 실행하지 않은 되돌리기의 이유 코드(`changed_elsewhere`·`target_not_found`·`read_failed`)
    pub reason: Option<&'static str>,
    /// 되돌리기만: 원래 행이 된 상태(`reverted`·`revert_failed`). 스위치는 `None`
    pub original_state: Option<ChangeState>,
    /// 끝난 뒤 다시 읽은 상태
    pub now_state: State,
}

impl SetOutcome {
    fn unchanged(state: State) -> SetOutcome {
        SetOutcome {
            unchanged: true,
            batch_id: None,
            change_id: None,
            result: None,
            state: None,
            error_code: None,
            reason: None,
            original_state: None,
            now_state: state,
        }
    }
}

/// 시작 때 재확정 결과.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecoverReport {
    pub ok: usize,
    pub not_applied: usize,
    pub batches_closed: usize,
}

fn expired() -> CoreError {
    CoreError::new(ErrorCode::PreviewExpired)
}

fn internal<E>(_e: E) -> CoreError {
    CoreError::new(ErrorCode::Internal)
}

/// 보호 거부(이유별 문구 — 경로·이름 없음).
pub fn protected_error(r: StaticReason) -> CoreError {
    use crate::i18n::Msg;
    use crate::i18n::table::resp_tools as rt;
    let msg = match r {
        StaticReason::BuiltinName(c) if c == crate::protect::NameCategory::TerminalShell => Msg::new(rt::STARTUP_PROTECTED_SHELL.key),
        // 범주 이름은 응답 언어로(`Msg` 는 한 언어로 풀리므로 지금 언어의 범주 이름을 넣는다 — 한국어 칸은 한국어 범주)
        StaticReason::BuiltinName(c) => {
            return CoreError {
                code: ErrorCode::ProtectedTarget,
                message_ko: rt::STARTUP_PROTECTED_NAME.ko_with(&[("label", c.label())]),
                text: Some(Msg::new(rt::STARTUP_PROTECTED_NAME.key).with("label", c.label_in(crate::i18n::current()))),
            };
        }
        StaticReason::SelfProgram => Msg::new(rt::STARTUP_PROTECTED_SELF.key),
        StaticReason::JudgementFailed => Msg::new(rt::STARTUP_PROTECTED_UNKNOWN.key),
    };
    CoreError::localized(ErrorCode::ProtectedTarget, msg)
}

/// 시작 프로그램 서비스.
pub struct StartupService<B: StartupBackend> {
    backend: B,
    snapshot: Mutex<Option<Snapshot>>,
    busy: ToolsLock,
    limits: Limits,
}

impl<B: StartupBackend> StartupService<B> {
    /// 기본 시간 제한(열거 10초·동작 30초·결과 모름 5분)으로 만든다(잠금은 이 서비스만의 것 — 앱은 [`Self::with_lock`]).
    pub fn new(backend: B) -> StartupService<B> {
        Self::with_limits(backend, Limits::default())
    }

    /// 시간 제한을 정해 만든다(시험이 짧게 준다).
    pub fn with_limits(backend: B, limits: Limits) -> StartupService<B> {
        Self::with_lock(backend, limits, ToolsLock::new())
    }

    /// 도구 공용 잠금을 받아 만든다(R12-T2 — 앱은 세 도구 서비스에 같은 잠금을 넘긴다).
    pub fn with_lock(backend: B, limits: Limits, lock: ToolsLock) -> StartupService<B> {
        StartupService { backend, snapshot: Mutex::new(None), busy: lock, limits }
    }

    /// 이 서비스가 쓰는 잠금(앱 연결 시험이 세 서비스가 같은 잠금인지 본다).
    pub fn tools_lock(&self) -> &ToolsLock {
        &self.busy
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// 변경이 지금 돌고 있는가(낡은 잠금 — [`Limits::give_up`] 지남 — 은 돌고 있지 않은 것으로 본다).
    pub fn is_busy(&self) -> bool {
        self.busy.is_busy()
    }

    fn lock(&self) -> Result<ToolsGuard, CoreError> {
        self.busy.acquire(self.limits.give_up)
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Option<Snapshot>> {
        self.snapshot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 목록 — 모든 자리를 열거하고 새 식별자·토큰을 발급한다(이전 목록의 식별자는 무효).
    pub fn list(&self, now_ms: i64) -> Result<ListView, CoreError> {
        let listing = enumerate_all(&self.backend);
        let token = crate::winset::confirm::random_token().ok_or_else(|| CoreError::new(ErrorCode::Internal))?;
        let mut items = Vec::with_capacity(listing.entries.len());
        let mut view = Vec::with_capacity(listing.entries.len());
        for entry in listing.entries {
            let id = crate::winset::confirm::random_token().ok_or_else(|| CoreError::new(ErrorCode::Internal))?;
            view.push((id.clone(), entry.clone()));
            items.push(Listed { id, fingerprint: entry.fingerprint(), entry });
        }
        *self.slot() = Some(Snapshot { token: token.clone(), created_ms: now_ms, items });
        Ok(ListView {
            preview_token: token,
            expires_at_ms: now_ms.saturating_add(PREVIEW_TTL_MS),
            items: view,
            sources: listing.sources,
            memory: Vec::new(),
        })
    }

    /// 목록에 메모리 칸을 붙인다 — `procs` = 메모리 표시와 같은 수집기 표본(앱이 넘긴다, [`super::memory`]). 읽기만.
    pub fn attach_memory(&self, view: &mut ListView, procs: &crate::model::ProcessSnapshot) {
        view.memory = view.items.iter().map(|(_, e)| super::memory::entry_memory(&self.backend, e.program.as_deref(), procs)).collect();
    }

    /// 지금 목록에서 식별자를 찾는다. `token` 이 있으면 토큰·5분도 본다.
    fn lookup(&self, entry_id: &str, token: Option<&str>, now_ms: i64) -> Result<(Entry, String), CoreError> {
        let slot = self.slot();
        let snap = slot.as_ref().ok_or_else(expired)?;
        if let Some(t) = token {
            let same = crate::peers::crypto::constant_time_eq(snap.token.as_bytes(), t.as_bytes());
            let fresh = (0..=PREVIEW_TTL_MS).contains(&(now_ms - snap.created_ms));
            if !same || !fresh {
                return Err(expired());
            }
        }
        let item = snap.items.iter().find(|i| crate::peers::crypto::constant_time_eq(i.id.as_bytes(), entry_id.as_bytes())).ok_or_else(expired)?;
        Ok((item.entry.clone(), item.fingerprint.clone()))
    }

    fn update_listed(&self, entry_id: &str, entry: Entry) {
        if let Some(snap) = self.slot().as_mut()
            && let Some(item) = snap.items.iter_mut().find(|i| i.id == entry_id)
        {
            item.fingerprint = entry.fingerprint();
            item.entry = entry;
        }
    }

    /// 그 자리에서 그 이름의 항목을 다시 읽는다.
    fn reread(&self, location: Location, value_name: &str) -> Option<Entry> {
        enumerate_location(&self.backend, location).ok()?.into_iter().find(|e| e.value_name == value_name)
    }

    /// 스위치(F-31.2). `enable` = 켬.
    pub fn set(&self, conn: &Connection, entry_id: &str, enable: bool, preview_token: &str, now_ms: i64) -> Result<SetOutcome, CoreError> {
        let (listed, fingerprint) = self.lookup(entry_id, Some(preview_token), now_ms)?;
        let _guard = self.lock()?;
        let fresh = self.reread(listed.location, &listed.value_name).ok_or_else(expired)?;
        if fresh.fingerprint() != fingerprint {
            return Err(expired());
        }
        if let Some(r) = fresh.verdict.reason() {
            return Err(protected_error(r));
        }
        let Some(slot) = fresh.location.user_slot() else {
            return Err(CoreError::text(ErrorCode::ElevationRequired, crate::i18n::table::resp_tools::STARTUP_ELEVATION.key));
        };
        if !fresh.switchable() {
            return Err(CoreError::invalid_text(crate::i18n::table::resp_tools::STARTUP_FORMAT_UNKNOWN.key));
        }
        let Some(new_bytes) = bytes_for(&fresh.approved, enable) else {
            return Ok(SetOutcome::unchanged(fresh.state));
        };
        let before_json = encode_value(&fresh.approved).ok_or_else(|| CoreError::invalid_text(crate::i18n::table::resp_tools::STARTUP_FORMAT_UNKNOWN.key))?;
        let after_json = encode_value(&Approved::Value(RawValue::binary(&new_bytes))).ok_or_else(|| CoreError::new(ErrorCode::Internal))?;
        let tref = target_ref(&fresh.value_name, &self.backend.user_terms());
        let direction = if enable { DIRECTION_ON } else { DIRECTION_OFF };
        let p = record::insert_pending(conn, Origin::Apply, slot, direction, &tref, Some(&before_json), &after_json, None, now_ms)
            .map_err(internal)?;
        let outcome = self.write_and_settle(conn, p, slot, &fresh.value_name, &new_bytes, None, now_ms)?;
        if let Some(after) = self.reread(fresh.location, &fresh.value_name) {
            self.update_listed(entry_id, after);
        }
        Ok(outcome)
    }

    /// 그 자리의 그 이름 값을 읽는다(이름은 대소문자 무시 — 레지스트리 값 이름 규칙).
    fn read_one(&self, slot: UserSlot, name: &str) -> Result<Approved, BackendError> {
        let values = self.backend.approved_values(slot.approved())?;
        Ok(values.into_iter().find(|(n, _)| n.eq_ignore_ascii_case(name) || n.to_lowercase() == name.to_lowercase()).map_or(Approved::Absent, |(_, v)| Approved::Value(v)))
    }

    /// 쓰기 → 다시 읽기 → 행 확정(+ 되돌리기면 원래 행 상태) → 묶음 마감.
    #[allow(clippy::too_many_arguments)]
    fn write_and_settle(
        &self,
        conn: &Connection,
        p: Pending,
        slot: UserSlot,
        name: &str,
        bytes: &[u8],
        original: Option<i64>,
        now_ms: i64,
    ) -> Result<SetOutcome, CoreError> {
        let wrote = self.backend.write_approved(slot, name, bytes);
        let back = self.read_one(slot, name);
        let target = Approved::Value(RawValue::binary(bytes));
        let verified = back.as_ref().ok().and_then(encode_value);
        let (result, error_code) = match (&wrote, &back) {
            (Err(e), _) => (ChangeResult::Failed, Some(e.code_text())),
            (Ok(()), Ok(a)) if *a == target => (ChangeResult::Ok, None),
            (Ok(()), Ok(_)) => (ChangeResult::NotApplied, Some("NOT_APPLIED".to_owned())),
            (Ok(()), Err(e)) => (ChangeResult::Failed, Some(e.code_text())),
        };
        let ok = result == ChangeResult::Ok;
        let state = match (ok, original.is_some()) {
            (true, true) => ChangeState::Reverted,
            (true, false) => ChangeState::Applied,
            (false, _) => ChangeState::NotApplied,
        };
        let tx = conn.unchecked_transaction().map_err(internal)?;
        // 5분을 넘겨 재확정이 이 행을 먼저 확정했으면(M-10) 바뀐 행이 0 — 그때는 원래 행도 건드리지 않는다(재확정이 이미 정했다)
        let settled = store::settle_change(&tx, p.change_id, result, state, verified.as_deref(), error_code.as_deref(), ok.then_some(now_ms))
            .map_err(internal)?;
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
        let now_state = back.map(|a| super::model::judge_approved(&a).0).unwrap_or(State::Unknown);
        Ok(SetOutcome {
            unchanged: false,
            batch_id: Some(p.batch_id),
            change_id: Some(p.change_id),
            result: Some(result),
            state: Some(state),
            error_code,
            reason: None,
            original_state,
            now_state,
        })
    }

    /// 지금 값 이름 중 `target_ref` 가 유일하게 같은 것.
    fn find_target(&self, slot: UserSlot, tref: &str) -> Result<Option<(String, RawValue)>, BackendError> {
        let terms = self.backend.user_terms();
        let mut hits: Vec<(String, RawValue)> =
            self.backend.approved_values(slot.approved())?.into_iter().filter(|(n, _)| target_ref(n, &terms) == tref).collect();
        Ok(if hits.len() == 1 { hits.pop() } else { None })
    }

    /// 되돌리기(M-4): 지금 값이 **우리가 쓴 바이트와 같을 때만** 쓰기 전 값으로(값이 없던 항목은 지우지 않고 첫 바이트 `02` 로).
    /// 다르면 쓰지 않고 `not_applied`(이유 `changed_elsewhere` — '다른 프로그램이 이미 바꿨습니다'). 새 묶음(`origin='revert'`)·새 행으로
    /// 기록하고 원래 행은 `reverted`/`revert_failed`(K-87). 요청 검사(없는 행·다른 도구 행·되돌릴 수 없는 상태·변조된 값)는 `INVALID_REQUEST`.
    pub fn revert(&self, conn: &Connection, change_id: i64, now_ms: i64) -> Result<SetOutcome, CoreError> {
        let row = store::load_change(conn, change_id).map_err(internal)?.ok_or_else(|| CoreError::invalid_text("tools.err.no_change_row"))?;
        let slot = UserSlot::from_catalog_key(&row.catalog_key).ok_or_else(|| CoreError::invalid_text("tools.err.not_startup_row"))?;
        if !matches!(row.state, ChangeState::Applied | ChangeState::RevertFailed) {
            return Err(CoreError::invalid_text("tools.err.not_revertible_state"));
        }
        if !matches!(store::batch_origin(conn, row.batch_id).map_err(internal)?, Some(Origin::Apply | Origin::Reapply)) {
            return Err(CoreError::invalid_text("tools.err.not_apply_batch_row"));
        }
        let before = row.before_json.as_deref().and_then(decode_value).ok_or_else(|| CoreError::invalid_text("tools.err.bad_before_value"))?;
        let Some(Approved::Value(written)) = decode_value(&row.after_json) else { return Err(CoreError::invalid_text("tools.err.bad_after_value")) };
        let tref = record::target_ref_of(conn, change_id).map_err(internal)?.ok_or_else(|| CoreError::invalid_text("tools.err.no_target_name"))?;
        let restore: Vec<u8> = match before {
            Approved::Value(v) => v.data,
            _ => {
                let mut b = written.data.clone();
                b[0] = BYTE_ON;
                b
            }
        };
        let restore_json = encode_value(&Approved::Value(RawValue::binary(&restore))).ok_or_else(|| CoreError::invalid_text("tools.err.bad_before_value"))?;
        let direction = if row.direction == DIRECTION_OFF { DIRECTION_ON } else { DIRECTION_OFF };
        let _guard = self.lock()?;
        let found = self.find_target(slot, &tref);
        let (name, current) = match found {
            Ok(Some(hit)) => hit,
            other => {
                let reason = if other.is_err() { "read_failed" } else { "target_not_found" };
                return self.refuse_revert(conn, slot, direction, &tref, None, &restore_json, change_id, reason, now_ms);
            }
        };
        let current_a = Approved::Value(current);
        let current_json = encode_value(&current_a);
        if current_a != Approved::Value(written) {
            return self.refuse_revert(conn, slot, direction, &tref, current_json.as_deref(), &restore_json, change_id, "changed_elsewhere", now_ms);
        }
        let p = record::insert_pending(conn, Origin::Revert, slot, direction, &tref, current_json.as_deref(), &restore_json, Some(change_id), now_ms)
            .map_err(internal)?;
        self.write_and_settle(conn, p, slot, &name, &restore, Some(change_id), now_ms)
    }

    /// 실행하지 않는 되돌리기의 기록: 새 묶음·새 행 `not_applied`(쓰기 0), 원래 행 `revert_failed`.
    #[allow(clippy::too_many_arguments)]
    fn refuse_revert(
        &self,
        conn: &Connection,
        slot: UserSlot,
        direction: &str,
        tref: &str,
        current_json: Option<&str>,
        restore_json: &str,
        original: i64,
        reason: &'static str,
        now_ms: i64,
    ) -> Result<SetOutcome, CoreError> {
        let p = record::insert_pending(conn, Origin::Revert, slot, direction, tref, current_json, restore_json, Some(original), now_ms)
            .map_err(internal)?;
        let tx = conn.unchecked_transaction().map_err(internal)?;
        store::settle_change(&tx, p.change_id, ChangeResult::NotApplied, ChangeState::NotApplied, current_json, Some("NOT_APPLIED"), None)
            .map_err(internal)?;
        store::set_original_state(&tx, original, ChangeState::RevertFailed, None).map_err(internal)?;
        tx.commit().map_err(internal)?;
        store::finish_batch(conn, p.batch_id, now_ms).map_err(internal)?;
        let now_state = current_json.and_then(decode_value).map_or(State::Unknown, |a| super::model::judge_approved(&a).0);
        Ok(SetOutcome {
            unchanged: false,
            batch_id: Some(p.batch_id),
            change_id: Some(p.change_id),
            result: Some(ChangeResult::NotApplied),
            state: Some(ChangeState::NotApplied),
            error_code: Some("NOT_APPLIED".to_owned()),
            reason: Some(reason),
            original_state: Some(ChangeState::RevertFailed),
            now_state,
        })
    }

    /// [파일 위치 열기](L-4): 대상 파일을 **실행하지 않고** 폴더를 열어 선택한다. 대상이 없거나 고정 드라이브가 아니면 `INVALID_REQUEST`
    /// (화면은 버튼을 비활성으로 둔다 — 열기 호출 0).
    pub fn open_location(&self, entry_id: &str, now_ms: i64) -> Result<(), CoreError> {
        let (entry, _) = self.lookup(entry_id, None, now_ms)?;
        let path = entry.program.as_deref().ok_or_else(|| CoreError::invalid_text(crate::i18n::table::resp_tools::STARTUP_NO_LOCATION.key))?;
        let Locality::Fixed(fixed) = locality(path, |r| self.backend.drive_kind(r)) else {
            return Err(CoreError::invalid_text(crate::i18n::table::resp_tools::STARTUP_NO_LOCATION.key));
        };
        self.backend.open_folder_select(&fixed).map_err(|_| CoreError::text(ErrorCode::Internal, "tools.err.open_location_failed"))
    }

    /// 시작 때 한 번(F-24.8 끝)·목록 때([`Self::settle_unknown`]): 이 도구의 `pending` 행을 실제 값으로 확정한다(같으면 `ok`, 아니면
    /// `not_applied` — 대상을 찾지 못하면 `unknown_after_crash`). 다른 도구·설정 행은 건드리지 않는다. 확정한 행의 묶음 중 `pending` 이 없는
    /// 것을 닫는다. 변경이 돌고 있으면(잠금) `BUSY` — 돌고 있는 일의 행을 건드리지 않는다.
    pub fn recover_pending(&self, conn: &Connection, now_ms: i64) -> Result<RecoverReport, CoreError> {
        let _guard = self.lock()?;
        let mut rep = RecoverReport::default();
        let mut batches = BTreeSet::new();
        for row in store::pending_tool_changes(conn).map_err(internal)? {
            let Some(slot) = UserSlot::from_catalog_key(&row.catalog_key) else { continue };
            let is_revert = matches!(store::batch_origin(conn, row.batch_id).map_err(internal)?, Some(Origin::Revert | Origin::RevertAll));
            let tref = record::target_ref_of(conn, row.id).map_err(internal)?;
            let after = decode_value(&row.after_json);
            let hit = match tref.as_deref() {
                Some(t) => self.find_target(slot, t).ok().flatten(),
                None => None,
            };
            let (result, verified, code) = match (hit, after) {
                (Some((_, cur)), Some(want)) => {
                    let cur = Approved::Value(cur);
                    if cur == want {
                        (ChangeResult::Ok, encode_value(&cur), None)
                    } else {
                        (ChangeResult::NotApplied, encode_value(&cur), Some("NOT_APPLIED"))
                    }
                }
                _ => (ChangeResult::NotApplied, None, Some("unknown_after_crash")),
            };
            let ok = result == ChangeResult::Ok;
            let state = match (ok, is_revert) {
                (true, true) => ChangeState::Reverted,
                (true, false) => ChangeState::Applied,
                (false, _) => ChangeState::NotApplied,
            };
            let tx = conn.unchecked_transaction().map_err(internal)?;
            store::settle_change(&tx, row.id, result, state, verified.as_deref(), code, ok.then_some(now_ms)).map_err(internal)?;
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
            if store::finish_batch(conn, b, now_ms).map_err(internal)?.is_some() {
                rep.batches_closed += 1;
            }
        }
        Ok(rep)
    }

    /// 목록 때(M-10 "다음 열거에서 확정"): 돌고 있는 변경이 없으면 남은 `pending` 행(5분을 넘긴 '결과 모름' 포함)을 실제 값으로 확정한다.
    /// 돌고 있으면(`BUSY`) 아무것도 하지 않는다. 확정 실패는 목록을 막지 않는다(반환 = 확정했나).
    pub fn settle_unknown(&self, conn: &Connection, now_ms: i64) -> Option<RecoverReport> {
        self.recover_pending(conn, now_ms).ok()
    }
}
