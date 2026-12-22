//! IF-09 `optimize.*` 명령 처리 — 화면 다리가 [`crate::ipc::OptimizeRequest::decode`] 로 받은 명령을 엔진에 넘긴다.
//!
//! 요청자는 언제나 [`Requester::user`](화면에서 직접 누른 사용자)다 — 이 길 말고 일괄 최적화를 실행하는 길은 없다(F-18.9).
//! `optimize.apply`·`optimize.baseline_apply` 는 몇 초~수십 초 걸린다(① 은 "10초 뒤" 값을 기다리고, ② 는 닫기 대기) — 다리는 화면 스레드 밖에서
//! 부른다. 5분 뒤 값은 이 명령이 아니라 화면 쪽 워커가 `Engine::optimize_trim_recheck` 를 직접 부른다.

use super::super::engine::{Engine, Requester};
use super::{OptimizePreview, Step};
use crate::error::CoreError;
use crate::ipc::optimize::{OptimizeCommand, OptimizePayload, OptimizeRequest};
use crate::ipc::{Payload, Response};

pub fn handle(engine: &Engine, command: OptimizeCommand) -> Result<OptimizePayload, CoreError> {
    let user = Requester::user();
    let r = match command {
        OptimizeCommand::Preview { step: Step::Trim } => {
            engine.optimize_preview_trim().map(|p| OptimizePayload::Preview(Box::new(OptimizePreview::Trim(p))))
        }
        OptimizeCommand::Preview { step: Step::Close } => {
            engine.optimize_preview_close().map(|p| OptimizePayload::Preview(Box::new(OptimizePreview::Close(p))))
        }
        OptimizeCommand::Apply { step: Step::Trim, preview_token, confirm_meeting } => engine
            .optimize_apply_trim(&user, preview_token.as_deref(), confirm_meeting)
            .map(OptimizePayload::Applied),
        OptimizeCommand::Apply { step: Step::Close, preview_token, .. } => {
            engine.optimize_apply_close(&user, preview_token.as_deref()).map(OptimizePayload::Applied)
        }
        OptimizeCommand::BaselineInfo => engine.optimize_baseline_info().map(OptimizePayload::BaselineInfo),
        OptimizeCommand::BaselineSave { replace } => {
            engine.optimize_baseline_save(&user, replace).map(OptimizePayload::BaselineSaved)
        }
        OptimizeCommand::BaselinePreview => {
            engine.optimize_preview_baseline().map(|p| OptimizePayload::BaselinePreview(Box::new(p)))
        }
        OptimizeCommand::BaselineApply { preview_token, names } => engine
            .optimize_apply_baseline(&user, preview_token.as_deref(), &names)
            .map(|a| OptimizePayload::BaselineApplied(Box::new(a))),
        OptimizeCommand::HeavyList => engine.optimize_heavy_list().map(OptimizePayload::HeavyList),
        OptimizeCommand::HeavySave { items } => {
            engine.optimize_heavy_save(items).map(|preset_id| OptimizePayload::HeavySaved { preset_id })
        }
        OptimizeCommand::ProtectedList => engine.optimize_protected_list().map(OptimizePayload::ProtectedList),
        OptimizeCommand::Runs { limit } => engine
            .optimize_runs(limit)
            .map(|runs| OptimizePayload::Runs { runs, total_phys_bytes: engine.optimize_total_phys_bytes() }),
    };
    r.map_err(|e| e.to_core_error())
}

/// 요청 문자열 한 건 → 응답 문자열 한 건(일괄 최적화 명령만).
pub fn handle_text(engine: &Engine, text: &str) -> String {
    match OptimizeRequest::decode(text) {
        Err(e) => Response::error(e.id, e.error).to_json(),
        Ok(req) => match handle(engine, req.command) {
            Ok(p) => Response::ok(req.id, Payload::Optimize(p)).to_json(),
            Err(e) => Response::error(Some(req.id), e).to_json(),
        },
    }
}
