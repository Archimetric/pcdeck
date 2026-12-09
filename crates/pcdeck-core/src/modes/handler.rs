//! IF-09 `modes.*` 명령 처리 — 화면 다리가 [`crate::ipc::decode_any`] 로 받은 모드 명령을 엔진에 넘긴다.
//!
//! 화면에서 오는 요청의 행위자는 언제나 사용자(자동 적용 카운트다운이 끝난 경우만 `auto`). 원격 요청은 R5 의
//! 기기 메시지 처리기가 따로 [`Requester`] 를 만든다(이 경로로 들어오지 않는다).
//! `modes.apply`·`modes.revert` 는 몇 초 걸릴 수 있다(닫기 대기) — 다리는 화면 스레드 밖에서 부른다.

use super::engine::{Engine, Requester};
use crate::error::CoreError;
use crate::ipc::modes::{ModeCommand, ModePayload, ScreenTrigger};
use crate::ipc::{Payload, Response};
use super::types::TriggerSource;

pub fn handle(engine: &Engine, command: ModeCommand) -> Result<ModePayload, CoreError> {
    handle_with_auto_source(engine, command, TriggerSource::Auto)
}

/// [`handle`] 과 같되, 자동 적용(`trigger:"auto"`)과 카운트다운 [취소] 기록의 출처를 정한다(R7 S4 — S3 넘김 "결정이 필요한 것 1").
/// 막대가 카운트다운을 띄운 사건의 [`crate::modes::trigger::auto_source`] 를 그대로 넘긴다: 예약이면 `Schedule`, 그 밖은 `Auto`.
/// 이 두 값만 받는다 — 다른 값(수동·알림·원격)은 토큰 없이 적용하는 길이 되므로 `Auto` 로 바꾼다. 기존 [`handle`] 은 `Auto` 그대로.
pub fn handle_with_auto_source(engine: &Engine, command: ModeCommand, auto_source: TriggerSource) -> Result<ModePayload, CoreError> {
    let auto_source = match auto_source {
        TriggerSource::Schedule => TriggerSource::Schedule,
        _ => TriggerSource::Auto,
    };
    let user = Requester::user();
    let r = match command {
        ModeCommand::List => engine.presets().map(ModePayload::Presets),
        ModeCommand::Candidates { limit } => engine.candidates(usize::from(limit)).map(ModePayload::Candidates),
        ModeCommand::Save(input) => engine.save_preset(&input).map(|id| ModePayload::Saved { id }),
        ModeCommand::Delete { id } => engine.delete_preset(id).map(|existed| ModePayload::Deleted { id, existed }),
        ModeCommand::Preview { preset_id } => engine.preview(preset_id).map(|p| ModePayload::Preview(Box::new(p))),
        ModeCommand::Apply { preset_id, preview_token, trigger } => {
            let req = match trigger {
                ScreenTrigger::Manual => Requester::user(),
                ScreenTrigger::AlertClick => Requester::alert_click(),
                ScreenTrigger::Auto => Requester { trigger: auto_source, ..Requester::auto() },
            };
            engine.apply(preset_id, &req, preview_token.as_deref()).map(ModePayload::Applied)
        }
        ModeCommand::Revert { run_id } => engine.revert(run_id, &user).map(ModePayload::Reverted),
        ModeCommand::Runs { limit } => engine.runs(limit).and_then(|runs| {
            Ok(ModePayload::Runs { runs, recovery: engine.pending_recovery()?, busy_run: engine.busy_run() })
        }),
        ModeCommand::Recovery => engine.pending_recovery().map(ModePayload::Recovery),
        ModeCommand::Keep { run_id } => engine.keep(run_id, &user).map(ModePayload::Kept),
        ModeCommand::MarkDone { run_id } => engine.mark_resolved(run_id, &user).map(ModePayload::Reverted),
        ModeCommand::Relaunch { action_id } => {
            engine.relaunch_asked(action_id).map(|launched| ModePayload::Relaunched { launched })
        }
        ModeCommand::CountdownCancel { preset_id } => {
            engine.countdown_cancelled(preset_id, auto_source).map(|()| ModePayload::CountdownCancelled)
        }
        ModeCommand::PowerPlans => Ok(ModePayload::PowerPlans(engine.power_plans())),
    };
    r.map_err(|e| e.to_core_error())
}

/// 요청 문자열 한 건 → 응답 문자열 한 건 (모드 명령만). 다리가 `decode_any` 로 갈라 쓰지 않을 때의 편의 함수.
pub fn handle_text(engine: &Engine, text: &str) -> String {
    match crate::ipc::ModeRequest::decode(text) {
        Err(e) => Response::error(e.id, e.error).to_json(),
        Ok(req) => match handle(engine, req.command) {
            Ok(p) => Response::ok(req.id, Payload::Mode(p)).to_json(),
            Err(e) => Response::error(Some(req.id), e).to_json(),
        },
    }
}
