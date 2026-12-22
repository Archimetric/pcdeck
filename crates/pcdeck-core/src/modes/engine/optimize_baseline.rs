//! 기준 상태로 되돌리기 — 기준 저장·미리보기·실행 (03 F-18.11~F-18.14, R-048).
//!
//! 새 실행 경로가 아니다. 실행은 ① 미리보기가 **보여 준** 이름만 골라 작업 모드 `apply` 에 [`Via::Baseline`] 로 넘기고(기록 후
//! 실행·실행 직전 재판정·`WM_CLOSE`·시한·거부 기록·되돌리기가 모두 그 길의 것) ② 이어서 일괄 최적화 ① 을 한다. 저장된 ② 목록
//! (`mode_presets.kind='optimize'` 의 항목)은 읽지도 바꾸지도 않는다 — 계획 재료는 고른 이름으로 메모리에서만 만든다.
//!
//! # 넘어온 이름을 믿지 않는다 (F-18.13)
//! 토큰은 미리보기가 닫을 수 있다고 보여 준 이름 목록과 그때의 기준 원문에 묶인다([`BaselineOffer`]). 실행은 이름이 그 목록의
//! 부분집합인지, 기준이 그대로인지(= 기준에 여전히 없는지) 기록 직전까지 두 번 본다. 화면에 이름으로 보이지 않은 프로그램은
//! 목록에 없으므로 어떤 요청으로도 닫히지 않는다.
//!
//! # 앞선 실행이 아직 적용 중일 때 (F-18.14)
//! ②·기준 실행은 `active` 로 끝나고 되돌릴 때만 사라진다. 매일 쓰는 기능이 그 때문에 막히지 않게, 새 실행이 **기록되는 같은
//! 트랜잭션에서** 앞선 실행을 `completed` 로 끝낸다(`Transition::Replace` — 닫은 앱을 다시 열지 않는다). 같은 모드의 `active` 는
//! 언제나 최대 하나다(I6). 닫을 것이 없으면 기록하지 않으므로 앞선 실행의 [되돌리기] 도 남는다.
//!
//! # 막힌 상태 없음
//! 기준이 깨졌으면 "없음" 으로 다루고 새로 저장할 수 있다. 토큰이 만료되면 미리보기를 다시 받으면 된다. 중단된
//! `applying`·`reverting` 실행이 있으면 `ENGINE_BUSY` 이고 탈출구는 시작 시 복구 안내다(작업 모드와 같다).

use super::super::optimize::baseline::{BASELINE_LINES_MAX, BASELINE_NAMES_MAX, key_of};
use super::super::optimize::{
    Baseline, BaselineApplied, BaselineLine, BaselinePreview, BaselineSkipped, BaselineSummary, TrimPart, TrimSkip,
};
use super::super::plan;
use super::super::store;
use super::super::types::*;
use super::apply::{Via, heavy_only};
use super::optimize_trim::TrimAuth;
use super::{BaselineOffer, DEFAULT_CLOSE_TIMEOUT_MS, Engine, Gate, ModeError, Requester, TokenScope};
use crate::i18n::Msg;

/// 이름들을 닫는 계획 재료 — 내장 모드의 껍데기에 닫기 항목만 넣은 메모리 속 모드(DB 에 쓰지 않는다).
pub(super) fn close_only_preset(preset: &Preset, names: &[String]) -> Preset {
    let items = names
        .iter()
        .enumerate()
        .map(|(i, n)| PresetItem {
            id: 0,
            seq: i as i64 + 1,
            item_type: ItemType::CloseApp,
            exe_name: n.clone(),
            display_name: None,
            exe_path: None,
            custom_args: None,
            restore_policy: RestorePolicy::Relaunch,
            close_timeout_ms: DEFAULT_CLOSE_TIMEOUT_MS,
            enabled: true,
        })
        .collect();
    heavy_only(&Preset { items, ..preset.clone() })
}

impl Engine {
    /// 저장된 기준(없거나 깨졌으면 `None`) + 원문.
    fn stored_baseline(conn: &rusqlite::Connection) -> Result<Option<(Baseline, String)>, ModeError> {
        let raw = store::optimize::baseline_raw(conn)?.unwrap_or_default();
        Ok(Baseline::parse(&raw).ok().map(|b| (b, raw)))
    }

    /// 카드의 "저장한 기준" 한 줄. 없으면 `None`.
    pub fn optimize_baseline_info(&self) -> Result<Option<BaselineSummary>, ModeError> {
        Ok(Self::stored_baseline(self.db().conn())?.map(|(b, _)| BaselineSummary::from(&b)))
    }

    /// [지금을 기준으로 저장] (F-18.11). 이미 기준이 있으면 `replace`(한 번 확인함)가 있어야 바꾼다. 프로그램에는 아무 일도
    /// 하지 않는다. 화면에서 직접 누른 사용자만.
    pub fn optimize_baseline_save(&self, req: &Requester, replace: bool) -> Result<BaselineSummary, ModeError> {
        Self::optimize_manual_only(req)?;
        let now = crate::now_ms();
        // 프로세스 목록·메모리는 잠금 밖에서 읽는다
        let baseline = Baseline::capture(&self.os.processes()?, &self.memory_now(), now);
        if baseline.names.is_empty() || baseline.names.len() > BASELINE_NAMES_MAX {
            return Err(ModeError::Invalid(Msg::new("modes.err.baseline_unreadable")));
        }
        let db = self.db();
        let conn = db.conn();
        if !replace && Self::stored_baseline(conn)?.is_some() {
            return Err(ModeError::BaselineExists);
        }
        store::optimize::set_baseline(conn, &baseline.to_json(), now)?;
        Ok(BaselineSummary::from(&baseline))
    }

    /// 기준 상태 미리보기 (F-18.12) — 아무것도 실행하지 않는다. 기준이 없으면 `NoBaseline`.
    ///
    /// 닫을 수 있는 것 = 계획(`plan::build` — 실행이 쓰는 것과 같은 판정)이 거부하지 않고 **보이는 창이 있는** 이름.
    pub fn optimize_preview_baseline(&self) -> Result<BaselinePreview, ModeError> {
        let preset = self.optimize_preset()?;
        let ((baseline, baseline_raw), replaces_run) = {
            let db = self.db();
            let conn = db.conn();
            let b = Self::stored_baseline(conn)?.ok_or(ModeError::NoBaseline)?;
            let open = store::open_run_for_preset(conn, preset.id)?;
            (b, open.is_some_and(|r| r.state == RunState::Active))
        };
        let procs = self.os.processes()?;
        // 창 목록을 읽지 못하면 아무것도 닫을 수 있다고 하지 않는다
        let windowed = self.os.windowed_pids().unwrap_or_default();
        let source = close_only_preset(&preset, &baseline.newcomers(&procs));
        let jinput = self.judge_input(&[])?;
        let plan = plan::build(&source, self.os.as_ref(), self.judge.session().as_mut(), &jinput)?;

        let mut skipped = BaselineSkipped::default();
        let mut lines = Vec::new();
        for a in &plan.actions {
            match a.status {
                ActionStatus::Pending => {
                    let has_window =
                        procs.iter().any(|p| p.exe_name.eq_ignore_ascii_case(&a.target) && windowed.contains(&p.pid));
                    if has_window {
                        lines.push(BaselineLine { exe_name: a.target.clone(), commit_bytes: a.commit_bytes.unwrap_or(0) });
                    } else {
                        skipped.no_window += 1;
                    }
                }
                // 계획을 만드는 사이 끝난 프로그램
                ActionStatus::Skipped => {}
                _ if a.reason == Some(reason::PROTECTED_TARGET) => skipped.protected += 1,
                _ => skipped.permission += 1,
            }
        }
        lines.sort_by(|a, b| b.commit_bytes.cmp(&a.commit_bytes).then_with(|| a.exe_name.cmp(&b.exe_name)));
        let hidden = lines.len().saturating_sub(BASELINE_LINES_MAX) as u32;
        lines.truncate(BASELINE_LINES_MAX);
        let token = (!lines.is_empty()).then(|| {
            let offer = BaselineOffer { names: lines.iter().map(|l| l.exe_name.clone()).collect(), baseline_raw };
            self.issue_token_with(TokenScope::Baseline, preset.id, 0, Some(offer))
        });
        Ok(BaselinePreview {
            baseline: BaselineSummary::from(&baseline),
            lines,
            hidden,
            skipped,
            replaces_run,
            token,
            memory: self.memory_now(),
        })
    }

    /// 토큰·이름·기준 확인(지우지 않는다). 시작할 때와 기록 직전에 부른다.
    pub(super) fn check_baseline_pick(
        gate: &Gate,
        conn: &rusqlite::Connection,
        token: Option<&str>,
        names: &[String],
        now: i64,
    ) -> Result<(), ModeError> {
        let t = Self::find_token(gate, TokenScope::Baseline, token, now)?;
        let offer = t.offer.as_ref().ok_or(ModeError::PreviewExpired)?;
        if names.is_empty() || !names.iter().all(|n| offer.names.iter().any(|o| o.eq_ignore_ascii_case(n))) {
            return Err(ModeError::NotOffered);
        }
        match Self::stored_baseline(conn)? {
            Some((b, raw)) if raw == offer.baseline_raw && !names.iter().any(|n| b.names.contains(&key_of(n))) => Ok(()),
            _ => Err(ModeError::PreviewExpired),
        }
    }

    /// 기준 상태로 실행 (F-18.13). 화면 명령에서만(F-18.9). `names` = 카드에서 체크된 이름. 오래 걸린다(닫기 대기 + 10초,
    /// ① 이 이어지면 10초 더) — 화면 스레드 밖에서 부른다. 닫기가 기록된 뒤에는 ① 이 안 되어도 오류로 돌려주지 않는다.
    pub fn optimize_apply_baseline(
        &self,
        req: &Requester,
        token: Option<&str>,
        names: &[String],
    ) -> Result<BaselineApplied, ModeError> {
        Self::optimize_manual_only(req)?;
        let mut picked: Vec<String> = Vec::with_capacity(names.len());
        for n in names {
            if !picked.iter().any(|p| p.eq_ignore_ascii_case(n)) {
                picked.push(n.clone());
            }
        }
        let preset = self.optimize_preset()?;
        let baseline = self.optimize_baseline_info()?.ok_or(ModeError::NoBaseline)?;
        let close = self.apply_via(preset.id, req, token, Via::Baseline(&picked))?;
        let trim = match self.trim_run(req, TrimAuth::AfterBaseline) {
            Ok(t) => TrimPart::Ran { outcome: t.outcome, recheck_due_at_ms: t.recheck_due_at_ms },
            Err(ModeError::Interrupted) => return Err(ModeError::Interrupted), // 시험 주입(프로세스 중단 흉내)
            Err(ModeError::MeetingConfirmRequired) => TrimPart::Skipped(TrimSkip::Meeting),
            Err(ModeError::TrimBlocked(name)) => TrimPart::Skipped(TrimSkip::ModeActive(name)),
            Err(ModeError::NothingToTrim) => TrimPart::Skipped(TrimSkip::Nothing),
            Err(e) => TrimPart::Skipped(TrimSkip::Failed(e.if06_code())),
        };
        Ok(BaselineApplied { baseline, close, trim, total_phys_bytes: self.os.phys_total() })
    }
}
