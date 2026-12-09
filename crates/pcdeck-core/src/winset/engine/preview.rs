//! 미리보기 (F-24.4) — 지금 값 → 바꿀 값, 등급·위험 사유·되돌림 가능 여부·반영 시점·근거 문서 제목. 쓰기 없음.
//!
//! [적용] 과 같은 행 계획([`super::plan::plan_rows`])을 쓴다. 화면 문자열은 담지 않고 문구 키만 담는다(IF-13 — 표는 T2).
//! 위험 경고 창(F-24.6)에 필요한 것: [`Preview::risk_picks`](토큰을 만들 집합)·[`Preview::has_irreversible`](첫 줄 "되돌릴 수 없습니다").

use super::plan::{Blocked, Selection, plan_rows, resolve};
use super::Engine;
use crate::error::CoreError;
use crate::winset::backend::Backend;
use crate::winset::catalog::{ApplyEffect, PolicyNotice};
use crate::winset::confirm::RiskPick;
use crate::winset::types::{Grade, RiskReasons, Scope};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewRow {
    pub scope: Scope,
    /// 지금 값(변경 값 규약 JSON). `None` = 읽지 못함·기록할 수 없는 값·PC 몫(R9)
    pub current_json: Option<String>,
    /// 바꿀 값
    pub target_json: String,
    /// 실행하지 않는 이유(있으면)
    pub blocked: Option<Blocked>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewItem {
    pub key: &'static str,
    pub direction: &'static str,
    pub grade: Grade,
    pub risk_reasons: RiskReasons,
    pub irreversible: bool,
    pub warn_key: Option<&'static str>,
    pub name_key: &'static str,
    pub loss_key: Option<&'static str>,
    /// 되돌리는 법 문구 키(되돌릴 수 없으면 `None` — 화면은 그 사실을 적는다)
    pub revert_key: Option<&'static str>,
    pub apply_effect: ApplyEffect,
    pub policy_notice: PolicyNotice,
    pub evidence_title: &'static str,
    pub rows: Vec<PreviewRow>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub items: Vec<PreviewItem>,
    /// 위험 방향 항목(경고 창 목록 = 토큰 집합 후보)
    pub risk_picks: Vec<RiskPick>,
    /// 위험 항목 중 되돌릴 수 없는 것이 있다
    pub has_irreversible: bool,
}

impl<B: Backend> Engine<B> {
    pub fn preview(&self, selections: &[Selection]) -> Result<Preview, CoreError> {
        if selections.is_empty() || selections.len() > self.catalog.len() {
            return Err(CoreError::invalid_text("winset.err.pick_count"));
        }
        let sys = self.backend.system_info();
        let mut seen = BTreeSet::new();
        let mut out = Preview { items: Vec::new(), risk_picks: Vec::new(), has_irreversible: false };
        for s in selections {
            if !seen.insert(s.key.as_str()) {
                return Err(CoreError::invalid_text("winset.err.same_item_twice"));
            }
            let (item, dir) = resolve(self.catalog, s)?;
            let rows = plan_rows(&self.backend, &sys, item, dir, s.number)?
                .into_iter()
                .map(|r| PreviewRow { scope: r.scope, current_json: r.before_json, target_json: r.after_json, blocked: r.blocked })
                .collect();
            if dir.grade == Grade::Risk {
                out.risk_picks.push(RiskPick { key: item.key.to_owned(), direction: dir.name.to_owned() });
                out.has_irreversible |= dir.irreversible;
            }
            out.items.push(PreviewItem {
                key: item.key,
                direction: dir.name,
                grade: dir.grade,
                risk_reasons: dir.risk_reasons,
                irreversible: dir.irreversible,
                warn_key: dir.warn_key,
                name_key: item.text.name_key,
                loss_key: item.text.loss_key,
                revert_key: (!dir.irreversible).then_some(item.text.revert_key),
                apply_effect: item.apply_effect,
                policy_notice: item.policy_managed_notice,
                evidence_title: item.evidence_ref.title,
                rows,
            });
        }
        Ok(out)
    }
}
