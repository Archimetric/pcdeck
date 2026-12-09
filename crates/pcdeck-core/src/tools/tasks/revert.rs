//! 예약 작업 되돌리기 (F-32.2 끝 · F-32.4 · SPEC-R12 불변식 4 · §10 M-1 · M-3 · L-7) — [`super::service::TasksService`] 의 나머지 메서드.
//!
//! ## 켜기·끄기 행 (`tools.tasks.enabled`)
//! 반대 동작. 지금 켜짐이 **우리가 쓴 값과 같을 때만** 그 전 값으로 되쓴다(다르면 `not_applied` + 이유 `changed_elsewhere`). 대상 작업은 가린
//! `target_ref` 가 유일하게 같은 작업(없으면 `target_not_found`, 열거 실패 `read_failed`). 보호·버튼 없음이면 동작과 같은 오류(기록 0). 미리보기 없음.
//!
//! ## 삭제 행 (`tools.tasks.delete`) — 두 단계
//! ① `tools.tasks.revert_preview(change_id)`: 보관 파일을 **한 번 열어** 읽은 바이트의 해시가 파일 이름·변경 기록 `artifact_ref` 둘 다와 같은지
//!    (`vault_mismatch`), 같은 바이트로 `NewTask` + `put_XmlText` → **Windows 가 해석한 정의**(제품은 XML 을 해석하지 않는다)로 D-4 ①②③·보호·
//!    M-3 ⓐⓑⓒ 재검사(`vault_principal`), 가린 이름이 기록과 같은지(`vault_mismatch`), 같은 자리에 작업이 이미 있는지(`target_exists`). 통과하면
//!    작업 이름과 **모든 Exec 동작의 실행 파일·인자**를 미리보기로 돌려주고 1회용·5분 토큰을 발급한다(기록 0). 거부면 새 되돌리기 묶음에
//!    `not_applied`(이유) + 원래 행 `revert_failed`.
//! ② `tools.tasks.revert(change_id, preview_token)`: ① 의 검사를 처음부터 다시 하고(파일을 다시 한 번 연다) 미리보기 때와 같은 바이트·같은 정의인지
//!    (다르면 `PREVIEW_EXPIRED`) 본 뒤 `pending` 선기록 → 같은 바이트를 Windows 가 다시 해석한 정의가 검사한 정의와 같을 때만
//!    `RegisterTaskDefinition(URI, 정의, TASK_CREATE, 빈 사용자, 빈 암호, 원래 LogonType — 비어 있으면 InteractiveToken)` → 다시 읽어 Windows 가
//!    해석한 정의끼리 비교(L-7 — `RegistrationInfo/Date`·`URI`·`SecurityDescriptor` 를 보지 않는다). 다르면 `failed`·`readback_mismatch`
//!    (등록된 작업은 그대로 둔다 — 자동으로 지우지 않는다).
//!
//! **삭제와 같은 판정**(R12-T8 · 구현 검토 R12I-M2): ① 의 "해석한 정의로 다시 등록할 수 있는가" 는 [`TasksService::restorable`] 하나이고,
//! 삭제 직전(`service::do_delete`)에도 **보관할 바로 그 글자**로 같은 함수를 먼저 돌린다 — 지운 뒤에야 되돌리기가 막히는 일이 없게.
//!
//! **이 해시는 우발 손상·다른 계정 변조를 막는 장치이고 같은 계정 악성 코드는 막지 못한다(T5)** — 받아들인 위험(SECURITY-REVIEW M-1). 미리보기가
//! 사용자에게 "무엇을 다시 등록하는지" 보여 주는 것이 남은 방어다.

use super::model::{
    self, Action, CATALOG_KEY_DELETE, CATALOG_KEY_ENABLED, DIRECTION_DELETE, DIRECTION_OFF, DIRECTION_ON, DIRECTION_RESTORE, TaskDef,
};
use super::record::{self, NewRow};
use super::service::{ActionOutcome, PREVIEW_TTL_MS, TasksService, expired, internal, view_only_error};
use super::vault::{self, VaultError};
use super::backend::{BackendError, RegisterOutcome, TasksBackend};
use crate::error::{CoreError, ErrorCode};
use crate::tools::startup::service::protected_error;
use crate::winset::store::{self, ChangeRow};
use crate::winset::types::{ChangeResult, ChangeState, Origin};
use rusqlite::Connection;
use std::sync::PoisonError;

/// 되돌리기 거부 이유(응답 `reason` · 기록 `error_code`).
pub const REASON_VAULT_MISMATCH: &str = "vault_mismatch";
pub const REASON_VAULT_PRINCIPAL: &str = "vault_principal";
pub const REASON_READBACK_MISMATCH: &str = "readback_mismatch";
pub const REASON_TARGET_EXISTS: &str = "target_exists";
pub const REASON_CHANGED_ELSEWHERE: &str = "changed_elsewhere";
pub const REASON_TARGET_NOT_FOUND: &str = "target_not_found";
pub const REASON_READ_FAILED: &str = "read_failed";
pub const REASON_REGISTER_FAILED: &str = "register_failed";

/// 미리보기 자리(하나 — 새 미리보기가 나오면 이전 토큰은 사라진다).
pub struct RevertSlot {
    token: String,
    change_id: i64,
    /// 보관 해시 + 해석된 정의 — 확정 때 같아야 한다
    digest: String,
    created_ms: i64,
}

/// 되돌리기 미리보기(M-1 — 작업 이름과 모든 동작).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevertPreview {
    pub change_id: i64,
    pub preview_token: String,
    pub expires_at_ms: i64,
    /// 다시 등록할 자리의 작업 이름(Windows 가 해석한 URI 의 마지막 조각 — 표시 전에 H-1 정규화)
    pub name: String,
    pub actions: Vec<Action>,
}

/// `revert_preview` 결과: 미리보기 또는 (검사에서 거부돼 기록한) 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewResult {
    Ready(RevertPreview),
    Refused(ActionOutcome),
}

/// 검사를 통과한 되돌리기 재료.
struct Checked {
    sha: String,
    xml: String,
    def: TaskDef,
    tref: String,
}

impl Checked {
    fn digest(&self) -> String {
        format!("{}\u{1}{:?}", self.sha, self.def)
    }
}

fn uri_name(uri: &str) -> &str {
    uri.rsplit('\\').next().unwrap_or(uri)
}

impl<B: TasksBackend> TasksService<B> {
    /// 되돌릴 수 있는 행인가(이 도구의 적용 묶음 행, `applied`·`revert_failed`). 그 밖은 `INVALID_REQUEST`.
    fn revertible_row(&self, conn: &Connection, change_id: i64) -> Result<ChangeRow, CoreError> {
        let row = store::load_change(conn, change_id).map_err(internal)?.ok_or_else(|| CoreError::invalid_text("tools.err.no_change_row"))?;
        let ok_key = (row.catalog_key == CATALOG_KEY_ENABLED && (row.direction == DIRECTION_ON || row.direction == DIRECTION_OFF))
            || (row.catalog_key == CATALOG_KEY_DELETE && row.direction == DIRECTION_DELETE);
        if !ok_key {
            return Err(CoreError::invalid_text("tools.err.not_task_row"));
        }
        if !matches!(row.state, ChangeState::Applied | ChangeState::RevertFailed) || row.result != ChangeResult::Ok {
            return Err(CoreError::invalid_text("tools.err.not_revertible_state"));
        }
        if !matches!(store::batch_origin(conn, row.batch_id).map_err(internal)?, Some(Origin::Apply | Origin::Reapply)) {
            return Err(CoreError::invalid_text("tools.err.not_apply_batch_row"));
        }
        Ok(row)
    }

    /// 실행하지 않은 되돌리기를 기록하고 결과를 돌려준다(새 묶음 `not_applied`, 원래 행 `revert_failed`).
    #[allow(clippy::too_many_arguments)]
    fn refuse(
        &self,
        conn: &Connection,
        key: &'static str,
        direction: &'static str,
        tref: &str,
        before: Option<String>,
        after: String,
        artifact: Option<&str>,
        original: i64,
        reason: &'static str,
        now_ms: i64,
    ) -> Result<ActionOutcome, CoreError> {
        let row = NewRow { origin: Origin::Revert, catalog_key: key, direction, target_ref: tref, before_json: before, after_json: after, artifact_ref: artifact, revert_of: Some(original) };
        let p = record::insert_refused(conn, &row, original, reason, now_ms).map_err(internal)?;
        store::finish_batch(conn, p.batch_id, now_ms).map_err(internal)?;
        let mut out = Self::outcome(p, ChangeResult::NotApplied, ChangeState::NotApplied, Some(ErrorCode::NotApplied.as_str().to_owned()), Some(reason), None);
        out.original_state = Some(ChangeState::RevertFailed);
        Ok(out)
    }

    fn refuse_restore(&self, conn: &Connection, row: &ChangeRow, tref: &str, sha: Option<&str>, reason: &'static str, now_ms: i64) -> Result<ActionOutcome, CoreError> {
        self.refuse(conn, CATALOG_KEY_DELETE, DIRECTION_RESTORE, tref, Some(model::encode_absent()), model::encode_present(), sha, row.id, reason, now_ms)
    }

    /// 이 정의(Windows 가 해석한 것)를 가린 이름 `tref` 자리에 다시 등록할 수 있는가 — **삭제 직전 사전 검사와 되돌리기가 함께 쓰는 하나의
    /// 판정**(R12-T8 · 구현 검토 R12I-M2): ① URI 가 있고 그 가린 이름이 `tref` 와 같다(`vault_mismatch`) ② 그 정의 그대로 D-4 ①②③(주체 =
    /// 내 계정 — 사용자 표기가 내 이름 형식이 아니면 여기서 걸린다)·보호·M-3 ⓐⓑⓒ 를 통과한다(`vault_principal`).
    pub(super) fn restorable(&self, def: &TaskDef, tref: &str) -> Result<(), &'static str> {
        if def.uri.trim().is_empty() || self.tref(&def.uri) != tref {
            return Err(REASON_VAULT_MISMATCH);
        }
        let probe = model::RawTask {
            path: def.uri.clone(),
            name: uri_name(&def.uri).to_owned(),
            state: model::TaskState::Unknown,
            enabled: true,
            last_run_ms: None,
            next_run_ms: None,
            last_result: None,
            def: Some(def.clone()),
        };
        if !self.verdict(&probe).delete_allowed() {
            return Err(REASON_VAULT_PRINCIPAL);
        }
        Ok(())
    }

    /// 삭제 행의 되돌리기 검사(머리말 ①). `Err(reason)` = 기록할 거부 이유.
    fn check_restore(&self, conn: &Connection, row: &ChangeRow) -> Result<Result<Checked, (&'static str, Option<String>)>, CoreError> {
        let tref = record::target_ref_of(conn, row.id).map_err(internal)?.ok_or_else(|| CoreError::invalid_text("tools.err.no_target_name"))?;
        let Some(sha) = record::artifact_ref_of(conn, row.id).map_err(internal)? else {
            return Ok(Err((REASON_VAULT_MISMATCH, None)));
        };
        // M-1: 파일을 한 번 열어 그 핸들로 읽은 바이트의 해시 = 파일 이름 = 기록
        let bytes = match self.vault.read_verified(&sha, &sha) {
            Ok(b) => b,
            Err(VaultError::Io | VaultError::Hash) => return Err(CoreError::new(ErrorCode::Internal)),
            Err(_) => return Ok(Err((REASON_VAULT_MISMATCH, Some(sha)))),
        };
        let Some(xml) = vault::decode(&bytes) else { return Ok(Err((REASON_VAULT_MISMATCH, Some(sha)))) };
        // Windows 가 해석한 정의(L-7) — 해석하지 못하면 다시 등록할 수 없다
        let Ok(def) = self.backend.parse_definition(&xml) else { return Ok(Err((REASON_VAULT_MISMATCH, Some(sha)))) };
        // 삭제 직전 사전 검사(`service::do_delete`)와 **같은 함수**(R12-T8 · R12I-M2)
        if let Err(reason) = self.restorable(&def, &tref) {
            return Ok(Err((reason, Some(sha))));
        }
        match self.backend.task(&def.uri) {
            Ok(None) => {}
            Ok(Some(_)) => return Ok(Err((REASON_TARGET_EXISTS, Some(sha)))),
            Err(_) => return Ok(Err((REASON_READ_FAILED, Some(sha)))),
        }
        Ok(Ok(Checked { sha, xml, def, tref }))
    }

    /// 삭제 행의 되돌리기 미리보기(머리말 ①). 켜기·끄기 행은 미리보기가 없다(`INVALID_REQUEST`).
    pub fn revert_preview(&self, conn: &Connection, change_id: i64, now_ms: i64) -> Result<PreviewResult, CoreError> {
        let row = self.revertible_row(conn, change_id)?;
        if row.catalog_key != CATALOG_KEY_DELETE {
            return Err(CoreError::invalid_text("tools.err.revert_without_preview"));
        }
        let _guard = self.lock()?;
        let checked = match self.check_restore(conn, &row)? {
            Ok(c) => c,
            Err((reason, sha)) => {
                let tref = record::target_ref_of(conn, row.id).map_err(internal)?.unwrap_or_default();
                return Ok(PreviewResult::Refused(self.refuse_restore(conn, &row, &tref, sha.as_deref(), reason, now_ms)?));
            }
        };
        let token = crate::winset::confirm::random_token().ok_or_else(|| CoreError::new(ErrorCode::Internal))?;
        *self.revert_slot.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(RevertSlot { token: token.clone(), change_id, digest: checked.digest(), created_ms: now_ms });
        Ok(PreviewResult::Ready(RevertPreview {
            change_id,
            preview_token: token,
            expires_at_ms: now_ms.saturating_add(PREVIEW_TTL_MS),
            name: uri_name(&checked.def.uri).to_owned(),
            actions: checked.def.actions.clone(),
        }))
    }

    /// 되돌리기. 삭제 행은 `preview_token` 이 꼭 있어야 하고(머리말 ②), 켜기·끄기 행은 없어야 한다.
    pub fn revert(&self, conn: &Connection, change_id: i64, preview_token: Option<&str>, now_ms: i64) -> Result<ActionOutcome, CoreError> {
        let row = self.revertible_row(conn, change_id)?;
        match (row.catalog_key.as_str(), preview_token) {
            (CATALOG_KEY_ENABLED, None) => self.revert_enabled(conn, &row, now_ms),
            (CATALOG_KEY_DELETE, Some(t)) => self.revert_delete(conn, &row, t, now_ms),
            (CATALOG_KEY_DELETE, None) => Err(CoreError::invalid_text("tools.err.delete_revert_needs_token")),
            _ => Err(CoreError::invalid_text("tools.err.toggle_revert_no_token")),
        }
    }

    fn take_slot(&self, change_id: i64, token: &str, now_ms: i64) -> Result<String, CoreError> {
        let mut slot = self.revert_slot.lock().unwrap_or_else(PoisonError::into_inner);
        let ok = slot.as_ref().is_some_and(|s| {
            crate::peers::crypto::constant_time_eq(s.token.as_bytes(), token.as_bytes())
                && s.change_id == change_id
                && (0..=PREVIEW_TTL_MS).contains(&(now_ms - s.created_ms))
        });
        if !ok {
            return Err(expired());
        }
        // 1회용 — 맞든 틀리든 이 확정 뒤에는 쓸 수 없다
        Ok(slot.take().map(|s| s.digest).unwrap_or_default())
    }

    fn revert_delete(&self, conn: &Connection, row: &ChangeRow, token: &str, now_ms: i64) -> Result<ActionOutcome, CoreError> {
        let _guard = self.lock()?;
        let digest = self.take_slot(row.id, token, now_ms)?;
        let c = match self.check_restore(conn, row)? {
            Ok(c) => c,
            Err((reason, sha)) => {
                let tref = record::target_ref_of(conn, row.id).map_err(internal)?.unwrap_or_default();
                return self.refuse_restore(conn, row, &tref, sha.as_deref(), reason, now_ms);
            }
        };
        if c.digest() != digest {
            // 미리보기 뒤 보관 파일·해석이 바뀜 — 사용자가 본 것과 다르다
            return Err(expired());
        }
        let logon = model::register_logon(&c.def);
        let rec = NewRow {
            origin: Origin::Revert,
            catalog_key: CATALOG_KEY_DELETE,
            direction: DIRECTION_RESTORE,
            target_ref: &c.tref,
            before_json: Some(model::encode_absent()),
            after_json: model::encode_present(),
            artifact_ref: Some(&c.sha),
            revert_of: Some(row.id),
        };
        let p = record::insert_pending(conn, &rec, now_ms).map_err(internal)?;
        let _inflight = self.track(p.change_id);
        let fail = |result: ChangeResult, code: String, reason: &'static str| -> Result<ActionOutcome, CoreError> {
            let original_state = self.settle(conn, p, result, ChangeState::NotApplied, None, Some(&code), Some(row.id), now_ms)?;
            let mut out = Self::outcome(p, result, ChangeState::NotApplied, Some(code), Some(reason), None);
            out.original_state = original_state;
            Ok(out)
        };
        match self.backend.register_checked(&c.def.uri, &c.xml, logon, &c.def) {
            Ok(RegisterOutcome::Registered) => {}
            Ok(RegisterOutcome::DefinitionChanged) => return fail(ChangeResult::NotApplied, REASON_VAULT_MISMATCH.to_owned(), REASON_VAULT_MISMATCH),
            Err(BackendError::Os(model::E_ACCESSDENIED)) => {
                return fail(ChangeResult::Failed, ErrorCode::ElevationRequired.as_str().to_owned(), REASON_REGISTER_FAILED);
            }
            Err(BackendError::Os(hr)) => return fail(ChangeResult::Failed, model::hresult_text(hr), REASON_REGISTER_FAILED),
            Err(BackendError::BadArgument) => return fail(ChangeResult::Failed, ErrorCode::InvalidRequest.as_str().to_owned(), REASON_REGISTER_FAILED),
            // R12-T8 (R12I-M1): 뒷단 기다림 상한을 넘김 — 등록은 아직 돌 수 있다. 결과 모름(pending)으로 두고 원래 행도 그대로(revert_failed 로
            // 단정하지 않음) — 다음 목록·시작 때 재확정이 실제 상태로 두 행을 함께 확정한다
            Err(BackendError::Timeout) => return Ok(Self::outcome(p, ChangeResult::Pending, ChangeState::Pending, None, None, None)),
        }
        // 다시 읽어 Windows 가 해석한 정의끼리 비교(L-7)
        let back = match self.backend.task(&c.def.uri) {
            Ok(b) => b,
            Err(_) => return Ok(Self::outcome(p, ChangeResult::Pending, ChangeState::Pending, None, None, None)),
        };
        let same = back.as_ref().and_then(|t| t.def.as_ref()).is_some_and(|got| model::same_definition(&c.def, got, self.mine(&c.def), self.mine(got)));
        if !same {
            let original_state = self.settle(conn, p, ChangeResult::Failed, ChangeState::NotApplied, Some(&model::encode_present()), Some(REASON_READBACK_MISMATCH), Some(row.id), now_ms)?;
            let mut out = Self::outcome(p, ChangeResult::Failed, ChangeState::NotApplied, Some(REASON_READBACK_MISMATCH.to_owned()), Some(REASON_READBACK_MISMATCH), back.as_ref());
            out.original_state = original_state;
            return Ok(out);
        }
        let original_state = self.settle(conn, p, ChangeResult::Ok, ChangeState::Reverted, Some(&model::encode_present()), None, Some(row.id), now_ms)?;
        let mut out = Self::outcome(p, ChangeResult::Ok, ChangeState::Reverted, None, None, back.as_ref());
        out.original_state = original_state;
        Ok(out)
    }

    fn revert_enabled(&self, conn: &Connection, row: &ChangeRow, now_ms: i64) -> Result<ActionOutcome, CoreError> {
        let written = model::decode_enabled(&row.after_json).ok_or_else(|| CoreError::invalid_text("tools.err.bad_after_value"))?;
        let tref = record::target_ref_of(conn, row.id).map_err(internal)?.ok_or_else(|| CoreError::invalid_text("tools.err.no_target_name"))?;
        let want = !written;
        let direction = if want { DIRECTION_ON } else { DIRECTION_OFF };
        let _guard = self.lock()?;
        let refuse = |reason: &'static str, before: Option<String>| {
            self.refuse(conn, CATALOG_KEY_ENABLED, direction, &tref, before, model::encode_enabled(want), None, row.id, reason, now_ms)
        };
        let listing = match self.backend.enumerate() {
            Ok(l) => l,
            Err(_) => return refuse(REASON_READ_FAILED, None),
        };
        let mut hits: Vec<_> = listing.tasks.into_iter().filter(|t| self.tref(&t.path) == tref).collect();
        let Some(t) = (if hits.len() == 1 { hits.pop() } else { None }) else { return refuse(REASON_TARGET_NOT_FOUND, None) };
        let v = self.verdict(&t);
        if let Some(r) = v.locked() {
            return Err(protected_error(r));
        }
        if let Some(why) = v.view_only {
            return Err(view_only_error(why));
        }
        if t.enabled != written {
            return refuse(REASON_CHANGED_ELSEWHERE, Some(model::encode_enabled(t.enabled)));
        }
        self.do_enabled_inner(conn, &t, want, Origin::Revert, Some(row.id), now_ms)
    }
}
