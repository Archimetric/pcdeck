//! 모드 목록·저장·삭제와 편집 화면 후보 (F-02.1·F-02.2·F-02.18·AC-09).

use super::super::judge::JudgeInput;
use super::super::os::ProcInfo;
use super::super::plan;
use super::super::store::{self, PresetInput};
use super::super::types::*;
use super::super::validate;
use super::{Candidate, Engine, ModeError, PowerPlans, ack_user_list};

impl Engine {
    pub fn presets(&self) -> Result<Vec<Preset>, ModeError> {
        Ok(store::list_presets(self.db().conn())?)
    }

    /// 모드 저장 (F-02.1·F-02.2·AC-09). 검사에 걸리면 DB 에 아무것도 쓰지 않는다. 반환: 모드 id.
    ///
    /// 순서: ① 싼 검사(이름·모양·이름 보호) ② **지금 실행 중인 인스턴스의 행동·관계 보호 판정**(R2-T4b D2) ③ 기록.
    /// ②는 프로세스 표본·카메라 대기를 하므로 어떤 잠금도 쥐지 않고 한다(엔진 머리말 "잠금" 규칙) — 그래서 ①을 한 번 하고,
    /// ② 뒤 잠금을 잡고 ①을 다시 한다(그 사이 같은 이름의 모드가 생겼거나 이 모드의 계획이 시작됐을 수 있다).
    /// ②는 조언이다 — 실행 직전 재판정(I7)이 최종이라 그대로 있다(`plan::live_protection`).
    pub fn save_preset(&self, input: &PresetInput) -> Result<i64, ModeError> {
        self.save_preset_with(input, false)
    }

    /// 저장 본체. `optimize` = 일괄 최적화 ② 목록 저장(`optimize.heavy_save`)만 `true` — 그때만 내장 `optimize` 모드를
    /// 고칠 수 있고, 그 밖의 길(`modes.save`)은 그 모드를 고치거나 다른 종류로 바꿀 수 없다(R2c-T2).
    pub(super) fn save_preset_with(&self, input: &PresetInput, optimize: bool) -> Result<i64, ModeError> {
        let jinput = self.judge_input(&input.triggers)?;
        {
            let planning_this = input.id.is_some() && self.gate().planning == input.id;
            if planning_this {
                return Err(ModeError::InvalidState("modes.err.edit_while_applied"));
            }
            let mut db = self.db();
            validate::check_with(db.conn_mut(), input, self.judge.as_ref(), &jinput, optimize).map_err(ModeError::Invalid)?;
        }
        self.check_live_protection(input, &jinput)?;

        let gate = self.gate();
        if input.id.is_some() && gate.planning == input.id {
            // 적용이 잠금 밖에서 이 모드의 계획을 세우는 중 — 계획과 기록이 다른 내용이 되지 않게
            return Err(ModeError::InvalidState("modes.err.edit_while_applied"));
        }
        let mut db = self.db();
        let conn = db.conn_mut();
        validate::check_with(conn, input, self.judge.as_ref(), &jinput, optimize).map_err(ModeError::Invalid)?;
        let now = crate::now_ms();
        let tx = conn.transaction()?;
        let id = match input.id {
            None => store::insert_preset(&tx, input, now)?,
            Some(id) => {
                let stored_optimize = store::get_preset(&tx, id)?.is_some_and(|p| p.kind == PresetKind::Optimize);
                if stored_optimize != optimize {
                    return Err(ModeError::Invalid(crate::i18n::Msg::new(if optimize {
                        "modes.err.not_optimize_list"
                    } else {
                        "modes.err.optimize_edit_elsewhere"
                    })));
                }
                if store::open_run_for_preset(&tx, id)?.is_some() {
                    return Err(ModeError::InvalidState("modes.err.edit_while_applied"));
                }
                if !store::update_preset(&tx, id, input, now)? {
                    return Err(ModeError::PresetNotFound);
                }
                id
            }
        };
        tx.commit()?;
        // IF-08: 저장 검사가 판정 재료로 읽은 사용자 보호 목록의 적용 확인(저장이 끝난 뒤에만 — 거부된 저장은 DB 에
        // 아무것도 쓰지 않는다). 실패해도 저장 결과는 바꾸지 않는다.
        let _ = ack_user_list(conn, jinput.user_list_json.as_deref());
        drop(gate);
        Ok(id)
    }

    /// 저장 때의 "지금 실행 중인 인스턴스" 보호 판정 (D2). 잠금을 쥐고 부르지 않는다.
    fn check_live_protection(&self, input: &PresetInput, jinput: &JudgeInput) -> Result<(), ModeError> {
        let items: Vec<(&str, ActionType)> =
            input.items.iter().map(|i| (i.exe_name.as_str(), i.item_type.action_type())).collect();
        let hits = plan::live_protection(&items, self.os.as_ref(), self.judge.session().as_mut(), jinput);
        let Some(first) = hits.first() else { return Ok(()) };
        let list = hits.iter().map(|h| h.exe_name.as_str()).collect::<Vec<_>>().join(", ");
        Err(ModeError::Invalid(crate::i18n::Msg::new("modes.err.live_protected").with("list", list).with("label", first.label.to_string())))
    }

    /// 모드 삭제. 실행 기록은 남는다(이름 보존). 적용 중이면 거부. 반환: 있었는가.
    pub fn delete_preset(&self, id: i64) -> Result<bool, ModeError> {
        let gate = self.gate();
        let mut db = self.db();
        let conn = db.conn_mut();
        let busy = gate.planning == Some(id)
            || store::runs_in_states(conn, &[RunState::Applying, RunState::Active, RunState::Reverting])?
            .iter()
            .any(|r| r.preset_id == Some(id));
        if busy {
            return Err(ModeError::InvalidState("modes.err.delete_while_applied"));
        }
        if store::get_preset(conn, id)?.is_some_and(|p| p.kind == PresetKind::Optimize) {
            return Err(ModeError::InvalidState("modes.err.optimize_no_delete"));
        }
        let tx = conn.transaction()?;
        let existed = store::delete_preset(&tx, id)?;
        tx.commit()?;
        Ok(existed)
    }

    /// 전원 계획 목록 (`modes.power_plans`, R2-T3c) — 읽기만 한다. 편집 화면은 [`PowerPlans::selectable`] 일 때만 선택칸을
    /// 보인다(F-02.8). 읽지 못하면 빈 목록(= 고를 수 없음 안내) — 편집 화면 전체를 막지 않는다.
    pub fn power_plans(&self) -> PowerPlans {
        PowerPlans { plans: self.os.power_plans().unwrap_or_default() }
    }

    /// 편집 화면 후보 (F-02.1·F-02.18): 실행 중인 프로그램을 이름별로 묶어 커밋 순. 보호 항목은 근거를 붙인다
    /// (제안 목록에서는 화면이 뺀다). 미리 체크하는 값은 없다.
    pub fn candidates(&self, limit: usize) -> Result<Vec<Candidate>, ModeError> {
        let snap = self.judge.snapshot(&self.judge_input(&[])?);
        let procs = self.os.processes()?;
        let self_pid = self.os.self_pid();
        let mut groups: Vec<Candidate> = Vec::new();
        let mut keys: Vec<String> = Vec::new();
        for p in &procs {
            let key = p.exe_name.to_ascii_lowercase();
            match keys.iter().position(|k| *k == key) {
                Some(i) => {
                    if let Some(g) = groups.get_mut(i) {
                        g.process_count += 1;
                        g.commit_bytes += p.commit_bytes.unwrap_or(0);
                    }
                }
                None => {
                    keys.push(key);
                    groups.push(Candidate {
                        exe_name: p.exe_name.clone(),
                        process_count: 1,
                        commit_bytes: p.commit_bytes.unwrap_or(0),
                        protected: None,
                    });
                }
            }
        }
        for g in &mut groups {
            let members: Vec<&ProcInfo> =
                procs.iter().filter(|p| p.exe_name.eq_ignore_ascii_case(&g.exe_name)).collect();
            g.protected = plan::judge_all(&members, crate::protect::ProtectAction::Close, self_pid, snap.as_ref());
        }
        groups.sort_by(|a, b| b.commit_bytes.cmp(&a.commit_bytes).then_with(|| a.exe_name.cmp(&b.exe_name)));
        groups.truncate(limit);
        Ok(groups)
    }
}
