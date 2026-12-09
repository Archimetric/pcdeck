//! 일괄 최적화 ② 와 목록·보호·기록 조회 (F-18.1 ②·F-18.2·F-18.5·F-18.6·F-18.8, D-4, R2c-T2).
//!
//! ② 는 새 실행 경로가 아니다 — 내장 `optimize` 모드를 작업 모드 `apply` 에 [`Via::Optimize`] 로 넘긴다(닫기 항목만,
//! `WM_CLOSE` + `close_timeout_ms` → `refused`, 강제 종료 없음, 끝나면 `active`). 되돌리기는 작업 모드 `revert` 그대로다.
//! 목록 저장도 작업 모드 저장(이름 보호·지금 실행 중인 인스턴스의 행동·관계 보호·V9-D1 즉시 거부)을 그대로 탄다.

use super::super::optimize::{
    ClosePreview, HeavyList, OptimizeApplied, OptimizeRun, ProtectedList, Step,
};
use super::super::plan;
use super::super::store::{self, ItemInput, PresetInput};
use super::super::summary;
use super::super::types::*;
use super::apply::{Via, heavy_only};
use super::{Engine, ModeError, Requester, RunView, TokenScope};
use crate::protect::user_list;

/// ② 목록 고르기 후보 수(커밋 순).
pub const HEAVY_CANDIDATES: usize = 50;

impl Engine {
    /// ② 미리보기 (F-18.1 ②, IF-06 `optimize_preview(close)`). **DB 에 실행 기록을 쓰지 않는다**(내장 모드가 없으면 빈
    /// 상태로 만든다 — D-4). 고른 프로그램이 없으면 `empty` + 토큰 없음(② 버튼 비활성, F-18.8).
    pub fn optimize_preview_close(&self) -> Result<ClosePreview, ModeError> {
        let preset = self.optimize_preset()?;
        let heavy = heavy_only(&preset);
        let memory = self.memory_now();
        if heavy.items.iter().all(|i| !i.enabled) {
            return Ok(ClosePreview {
                preset_id: preset.id,
                lines: Vec::new(),
                expected_freed_commit_bytes: 0,
                empty: true,
                token: None,
                memory,
            });
        }
        let jinput = self.judge_input(&[])?;
        let plan = plan::build(&heavy, self.os.as_ref(), self.judge.session().as_mut(), &jinput)?;
        let token = self.issue_token(TokenScope::Preset, preset.id, preset.updated_at_ms);
        Ok(ClosePreview::from_plan(preset.id, &plan, Some(token), memory))
    }

    /// ② 실행 (IF-06 `optimize_apply(close)`). 화면 명령에서만(F-18.9). 고른 프로그램이 없으면 `HeavyListEmpty`.
    /// 결과는 작업 모드 적용과 같고 `active` — 막대의 [되돌리기] 는 `revert(run_id)`.
    pub fn optimize_apply_close(&self, req: &Requester, token: Option<&str>) -> Result<OptimizeApplied, ModeError> {
        Self::optimize_manual_only(req)?;
        let preset = self.optimize_preset()?;
        match self.apply_via(preset.id, req, token, Via::Optimize) {
            Ok(outcome) => Ok(OptimizeApplied { step: Step::Close, outcome, recheck_due_at_ms: None }),
            Err(ModeError::PresetEmpty) => Err(ModeError::HeavyListEmpty),
            Err(e) => Err(e),
        }
    }

    /// ② 목록 고르기 화면 (F-18.8) — 저장된 목록 + 실행 중인 프로그램(커밋 순, 보호 후보는 근거와 함께). 미리 체크 없음.
    pub fn optimize_heavy_list(&self) -> Result<HeavyList, ModeError> {
        let preset = self.optimize_preset()?;
        Ok(HeavyList { preset_id: preset.id, items: preset.items, candidates: self.candidates(HEAVY_CANDIDATES)? })
    }

    /// ② 목록 저장 — 닫기 항목만 받는다(종류는 언제나 `close_app`). 작업 모드 저장 검사를 그대로 탄다: 보호 이름은 거부,
    /// 지금 실행 중인 모습이 보호(회의·녹음 중·보호 프로그램의 부모·자식)면 즉시 거부(V9-D1). 빈 목록도 저장된다.
    pub fn optimize_heavy_save(&self, items: Vec<ItemInput>) -> Result<i64, ModeError> {
        let preset = self.optimize_preset()?;
        let items = items.into_iter().map(|i| ItemInput { item_type: ItemType::CloseApp, ..i }).collect();
        let input = PresetInput {
            id: Some(preset.id),
            name: preset.name,
            kind: PresetKind::Optimize,
            enabled: true,
            triggers: Vec::new(),
            auto_apply: false,
            countdown_sec: preset.countdown_sec,
            power_plan_guid: None,
            keep_awake: false,
            pause_cloud: false,
            items,
        };
        self.save_preset_with(&input, true)
    }

    /// 보호 목록 화면 (F-18.2) — 사용자 추가분(설정 `protected_extra_json`). 내장 표는 응답을 만들 때 코드 상수에서 넣는다.
    pub fn optimize_protected_list(&self) -> Result<ProtectedList, ModeError> {
        let raw = store::protected_extra_raw(self.db().conn())?;
        Ok(match raw.as_deref().map(user_list::parse) {
            None => ProtectedList { user_names: Vec::new(), user_list_error: false },
            Some(Ok(names)) => ProtectedList { user_names: names, user_list_error: false },
            Some(Err(_)) => ProtectedList { user_names: Vec::new(), user_list_error: true },
        })
    }

    /// 지금의 전체 물리 메모리(`optimize.runs` 응답 공통 값 — 기록 시점 값은 DB 에 없어 응답 시점 값을 쓴다).
    pub fn optimize_total_phys_bytes(&self) -> Option<i64> {
        self.os.phys_total()
    }

    /// 일괄 최적화 실행 기록(①·②, 새것부터) — ① 은 5분 뒤 값이 붙는다(F-18.7).
    pub fn optimize_runs(&self, limit: u32) -> Result<Vec<OptimizeRun>, ModeError> {
        let db = self.db();
        let conn = db.conn();
        let Some(preset_id) = store::optimize::preset_id(conn)? else { return Ok(Vec::new()) };
        let mut out = Vec::new();
        for id in store::optimize::recent_run_ids(conn, preset_id, limit)? {
            let Some(run) = store::get_run(conn, id)? else { continue };
            let actions = store::actions_of(conn, id)?;
            let trim = store::optimize::is_trim_run(conn, id)?;
            let revert = matches!(run.state, RunState::Reverting | RunState::Reverted | RunState::RevertFailed)
                .then(|| summary::revert_summary(&actions));
            out.push(OptimizeRun {
                step: if trim { Step::Trim } else { Step::Close },
                avail_phys_recheck_bytes: if trim { store::optimize::trim_recheck(conn, id)? } else { None },
                view: RunView { apply: summary::apply_summary(&actions), revert, run },
            });
        }
        Ok(out)
    }
}
