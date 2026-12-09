//! 결과 요약 (F-02.17) — "성공 N · 거부 M · 실패 K · 건너뜀 L" + 항목별 이유.
//! 적용 요약과 되돌리기 요약은 같은 구조이고, 세는 기준만 다르다(아래 함수 설명).
//!
//! # 되돌리기의 "물어봄" (R2-T3c)
//! 복원 정책 `ask` 인 닫기 항목은 되돌리기가 다시 실행하지 않고 사용자에게 묻는다(F-02.12 — 행은 `reverted` +
//! `ask_user`). 예전에는 이 행을 "성공"으로 세어, 실제로 1개만 다시 실행했는데 "성공 2" 로 보였다. 이제 되돌리기의
//! 성공은 **실제로 되돌린(다시 실행·원래 값으로 씀) 행만**이고, 물어보기로 남긴 행은 따로 센다([`ResultSummary::asked`]).
//! 문구는 F-02.17 의 네 칸을 그대로 두고, 물어본 것이 있을 때만 뒤에 " · 물어봄 A" 를 붙인다 — 네 칸 중 어디에 넣어도
//! 뜻이 틀린다(성공 = 아직 다시 실행 안 함, 건너뜀 = 사용자가 고를 일이 남았음을 숨김, 거부·실패 = 아님). 사용자가
//! [다시 실행] 하면 그 행은 성공(이유 없음)으로, 이미 실행 중이면 건너뜀(`already_running`)으로 바뀐다
//! (`Engine::relaunch_asked`).
//!
//! 되돌리기에서 `reverted` 이지만 **할 일이 없었던** 행(이미 실행 중 `already_running` · 다시 실행 안 함 설정
//! `restore_none` · 대상이 이미 끝남 `target_gone`)도 이제 성공이 아니라 건너뜀이다(같은 유형 — 실제로 한 일이 없다).

use super::plan::NOTE_RESTORE;
use super::types::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryItem {
    pub action_id: i64,
    pub seq: i64,
    pub action_type: ActionType,
    pub target: String,
    pub status: ActionStatus,
    pub reason: Option<String>,
    /// 이유의 쉬운 말(없으면 `None`)
    pub reason_ko: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultSummary {
    pub success: u32,
    pub refused: u32,
    pub failed: u32,
    pub skipped: u32,
    /// 되돌리기에서 다시 실행할지 사용자에게 묻기로 남긴 수(복원 정책 `ask`). 적용 요약에서는 언제나 0.
    pub asked: u32,
    pub items: Vec<SummaryItem>,
    /// "직접 확인" 이 필요한 대상(확인 창 추정·제한 시간 초과 — 막대 표시용, AC-06)
    pub needs_attention: Vec<String>,
    /// 되돌리기에서 프로그램을 다시 실행했으면 F-02.17 문구
    pub restore_note: Option<&'static str>,
    /// 복원 정책 `ask` 라 화면이 사용자에게 물어야 하는 항목의 action_id (개수 = `asked`)
    pub ask_user: Vec<i64>,
}

impl ResultSummary {
    /// "성공 N · 거부 M · 실패 K · 건너뜀 L" (+ 물어본 것이 있으면 " · 물어봄 A" — 모듈 설명)
    pub fn text_ko(&self) -> String {
        self.text(crate::i18n::Lang::Ko)
    }

    /// 결과 줄 — 그 언어로(문구 표 `native.modes.summary*`).
    pub fn text(&self, lang: crate::i18n::Lang) -> String {
        use crate::i18n::table::native_modes as n;
        let (ok, refused, failed, skipped) =
            (self.success.to_string(), self.refused.to_string(), self.failed.to_string(), self.skipped.to_string());
        let mut s = crate::i18n::render(
            n::SUMMARY.get(lang),
            &[("ok", ok.as_str()), ("refused", refused.as_str()), ("failed", failed.as_str()), ("skipped", skipped.as_str())],
        );
        if self.asked > 0 {
            s.push_str(&crate::i18n::render(n::SUMMARY_ASKED.get(lang), &[("n", &self.asked.to_string())]));
        }
        s
    }
}

fn item(a: &RunAction) -> SummaryItem {
    SummaryItem {
        action_id: a.id,
        seq: a.seq,
        action_type: a.action_type,
        target: a.target.clone(),
        status: a.status,
        reason: a.reason.clone(),
        reason_ko: a.reason.as_deref().map(reason_ko),
    }
}

/// 적용 결과: 성공 = `done`, 거부 = `refused`, 실패 = `failed`, 건너뜀 = `skipped`(+ 아직 `pending`).
/// 되돌리기가 끝난 실행도 적용 당시 결과를 알 수 있게 `reverted`·`revert_failed` 는 성공으로 센다.
pub fn apply_summary(actions: &[RunAction]) -> ResultSummary {
    let mut s = empty();
    for a in actions {
        match a.status {
            ActionStatus::Done | ActionStatus::Reverted | ActionStatus::RevertFailed => s.success += 1,
            ActionStatus::Refused => s.refused += 1,
            ActionStatus::Failed => s.failed += 1,
            ActionStatus::Skipped | ActionStatus::Pending => s.skipped += 1,
        }
        if matches!(a.status, ActionStatus::Refused | ActionStatus::Failed)
            && matches!(a.reason.as_deref(), Some(reason::DIALOG_SUSPECTED | reason::TIMEOUT))
        {
            s.needs_attention.push(a.target.clone());
        }
        s.items.push(item(a));
    }
    s
}

/// 되돌리기 결과 (모듈 설명): 성공 = 실제로 되돌린 `reverted`(이유 없음), 물어봄 = `reverted`+`ask_user`,
/// 실패 = `revert_failed`, 건너뜀 = 할 일이 없던 `reverted`(이유 있음) + 되돌릴 것이 없던 행(거부·건너뜀·실패 —
/// 실행되지 않았으므로), 거부 = 0(되돌리기는 거부하지 않는다). 다시 실행한 항목이 있으면 F-02.17 문구를 붙인다.
pub fn revert_summary(actions: &[RunAction]) -> ResultSummary {
    let mut s = empty();
    for a in actions {
        match (a.status, a.reason.as_deref()) {
            (ActionStatus::Reverted, None) => s.success += 1,
            (ActionStatus::Reverted, Some(reason::ASK_USER)) => {
                s.asked += 1;
                s.ask_user.push(a.id);
            }
            (ActionStatus::RevertFailed, _) => s.failed += 1,
            _ => s.skipped += 1,
        }
        if a.status == ActionStatus::Reverted && a.action_type == ActionType::CloseApp && a.reason.is_none() {
            s.restore_note = Some(NOTE_RESTORE);
        }
        s.items.push(item(a));
    }
    s
}

fn empty() -> ResultSummary {
    ResultSummary {
        success: 0,
        refused: 0,
        failed: 0,
        skipped: 0,
        asked: 0,
        items: Vec::new(),
        needs_attention: Vec::new(),
        restore_note: None,
        ask_user: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: i64, t: ActionType, status: ActionStatus, why: Option<&str>) -> RunAction {
        RunAction {
            id,
            run_id: 1,
            seq: id,
            action_type: t,
            target: format!("t{id}.exe"),
            before_state_json: "{}".into(),
            after_state_json: None,
            status,
            reason: why.map(str::to_owned),
            commit_freed_bytes: None,
            executed_at_ms: None,
            reverted_at_ms: None,
        }
    }

    /// T2b 결함: 다시 실행 1개 + 물어보기 1개 → 예전 "성공 2". 이제 성공 1 · 물어봄 1, 문구는 네 칸 + 물어봄.
    #[test]
    fn revert_counts_only_real_restores_as_success_and_asks_separately() {
        use ActionStatus::*;
        use ActionType::*;
        let rows = vec![
            row(1, CloseApp, Reverted, None),
            row(2, CloseApp, Reverted, Some(reason::ASK_USER)),
            row(3, CloseApp, Refused, Some(reason::DIALOG_SUSPECTED)),
            row(4, CloseApp, Reverted, Some(reason::ALREADY_RUNNING)),
            row(5, CloseApp, Reverted, Some(reason::RESTORE_NONE)),
            row(6, ThrottleApp, Reverted, Some(reason::TARGET_GONE)),
            row(7, ThrottleApp, RevertFailed, Some(reason::ACCESS_DENIED)),
        ];
        let s = revert_summary(&rows);
        assert_eq!((s.success, s.refused, s.failed, s.skipped, s.asked), (1, 0, 1, 4, 1));
        assert_eq!(s.ask_user, vec![2]);
        assert_eq!(s.text_ko(), "성공 1 · 거부 0 · 실패 1 · 건너뜀 4 · 물어봄 1");
        assert!(s.restore_note.is_some(), "1 은 실제로 다시 실행했다");
        assert_eq!(s.items.len(), rows.len(), "항목별 이유는 그대로 전부");
    }

    #[test]
    fn text_keeps_the_four_slots_when_nothing_was_asked() {
        let s = revert_summary(&[row(1, ActionType::KeepAwake, ActionStatus::Reverted, None)]);
        assert_eq!(s.text_ko(), "성공 1 · 거부 0 · 실패 0 · 건너뜀 0");
        assert_eq!(s.restore_note, None, "닫기를 다시 실행한 것이 아니면 문구 없음");
        let only_asked = revert_summary(&[row(1, ActionType::CloseApp, ActionStatus::Reverted, Some(reason::ASK_USER))]);
        assert_eq!(only_asked.text_ko(), "성공 0 · 거부 0 · 실패 0 · 건너뜀 0 · 물어봄 1");
        assert_eq!(only_asked.restore_note, None, "물어보기만 했으면 '다시 실행했습니다' 문구를 붙이지 않는다");
        let applied = apply_summary(&[row(1, ActionType::CloseApp, ActionStatus::Reverted, Some(reason::ASK_USER))]);
        assert_eq!((applied.success, applied.asked), (1, 0), "적용 요약은 적용 당시 결과 — 물어봄은 되돌리기에만");
    }
}
