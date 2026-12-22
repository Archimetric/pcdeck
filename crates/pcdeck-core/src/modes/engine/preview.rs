//! 미리보기 (F-02.3, IF-06 `preview`)와 확인 토큰. **DB 에 아무것도 쓰지 않는다.**
//!
//! 토큰은 사람이 누르는 적용(수동·알림)에 필요하다 — 미리보기를 본 그 모드·그 내용(`updated_at_ms`)에만,
//! [`PREVIEW_TTL_MS`] 안에, 한 번만 쓸 수 있다. 토큰 목록은 엔진 메모리(`gate`)에만 있다.
//!
//! "한 번만" 은 **성공한 적용** 기준이다(R2-T3c): 적용은 먼저 [`Engine::check_token`] 으로 검사만 하고, 실행 기록이
//! DB 에 커밋된 뒤에 [`Engine::take_token`] 으로 지운다. 계획이 `PRESET_EMPTY`·OS 오류·`ENGINE_BUSY` 로 끝나면 토큰은
//! 남아 같은 토큰으로 다시 누를 수 있다(유효 시간은 그대로).

use super::super::plan;
use super::super::store;
use super::super::types::*;
use super::{BaselineOffer, Engine, Gate, IssuedToken, ModeError, PREVIEW_TTL_MS, Preview, TokenScope};

impl Engine {
    /// 미리보기 (F-02.3, IF-06 `preview`). **DB 에 아무것도 쓰지 않는다.**
    pub fn preview(&self, preset_id: i64) -> Result<Preview, ModeError> {
        let preset = store::get_preset(self.db().conn(), preset_id)?.ok_or(ModeError::PresetNotFound)?;
        if preset.kind == PresetKind::Optimize {
            return Err(ModeError::InvalidState("modes.err.optimize_separate"));
        }
        if !preset.enabled {
            return Err(ModeError::PresetDisabled);
        }
        let jinput = self.judge_input(&preset.triggers)?;
        let plan = plan::build(&preset, self.os.as_ref(), self.judge.session().as_mut(), &jinput)?;
        if plan.actions.is_empty() {
            return Err(ModeError::PresetEmpty);
        }
        let token = self.issue_token(TokenScope::Preset, preset.id, preset.updated_at_ms);
        let mem = self.os.memory();
        let warnings = plan.warnings();
        Ok(Preview { plan, token, commit_now: mem.map(|m| m.0), avail_now: mem.map(|m| m.1), warnings })
    }

    /// 확인 토큰을 만든다(엔진 메모리에만, 최근 32개). `scope` = 무엇을 허락하는가(모드·일괄 최적화 ①).
    pub(super) fn issue_token(&self, scope: TokenScope, preset_id: i64, preset_updated_at_ms: i64) -> String {
        self.issue_token_with(scope, preset_id, preset_updated_at_ms, None)
    }

    /// [`Engine::issue_token`] + 기준 상태 미리보기가 보여 준 것(`offer` — `TokenScope::Baseline` 만).
    pub(super) fn issue_token_with(
        &self,
        scope: TokenScope,
        preset_id: i64,
        preset_updated_at_ms: i64,
        offer: Option<BaselineOffer>,
    ) -> String {
        let now = crate::now_ms();
        let mut gate = self.gate();
        gate.token_seq += 1;
        let prefix = match scope {
            TokenScope::Preset => "mp",
            TokenScope::Trim => "ot",
            TokenScope::Baseline => "ob",
        };
        let token = format!("{prefix}{preset_id}-{preset_updated_at_ms}-{}-{now}", gate.token_seq);
        gate.tokens.retain(|t| now - t.issued_at_ms <= PREVIEW_TTL_MS);
        gate.tokens.push(IssuedToken {
            token: token.clone(),
            scope,
            preset_id,
            preset_updated_at_ms,
            issued_at_ms: now,
            offer,
        });
        if gate.tokens.len() > 32 {
            gate.tokens.remove(0);
        }
        token
    }

    /// 확인 토큰 검사(지우지 않는다). 없거나·다른 모드·모드가 그 뒤 바뀜·시간 지남·① 토큰 → `PreviewExpired`.
    pub(super) fn check_token(gate: &Gate, preset: &Preset, token: Option<&str>, now: i64) -> Result<(), ModeError> {
        let t = Self::find_token(gate, TokenScope::Preset, token, now)?;
        if t.preset_id != preset.id || t.preset_updated_at_ms != preset.updated_at_ms {
            return Err(ModeError::PreviewExpired);
        }
        Ok(())
    }

    /// 그 종류의 유효한 토큰. 없거나·종류가 다름·시간 지남 → `PreviewExpired`.
    pub(super) fn find_token<'g>(
        gate: &'g Gate,
        scope: TokenScope,
        token: Option<&str>,
        now: i64,
    ) -> Result<&'g IssuedToken, ModeError> {
        let Some(token) = token else { return Err(ModeError::PreviewExpired) };
        let t = gate.tokens.iter().find(|t| t.token == token).ok_or(ModeError::PreviewExpired)?;
        if t.scope != scope || now - t.issued_at_ms > PREVIEW_TTL_MS {
            return Err(ModeError::PreviewExpired);
        }
        Ok(t)
    }

    /// 확인 토큰을 지운다(실행 기록이 커밋된 뒤 — 한 번만). 검사는 [`Engine::check_token`] 이 먼저 했다.
    pub(super) fn take_token(gate: &mut Gate, token: Option<&str>) {
        if let Some(token) = token {
            gate.tokens.retain(|t| t.token != token);
        }
    }
}
