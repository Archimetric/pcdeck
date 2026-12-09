//! IF-09 `winset.*` 처리기 — 미리보기 토큰 한 자리와 엔진 호출. 엔진 로직(검사·잠금·선기록·다시 읽기·위험 토큰)은 엔진에 있고 여기서
//! 다시 쓰지 않는다. 이 파일이 가진 것은 03 §5.10 이 정한 **미리보기 토큰**(1회용·5분)과 화면 모양 변환뿐이다.
//!
//! 위험 확인 흐름(F-24.6·24.7): `winset.preview` → 위험 항목이 있으면 경고 창 → [실행] 이 `winset.confirm_risk(preview_token, keys)`(keys =
//! 체크가 남은 위험 항목) → `risk_token` → `winset.apply(preview_token, risk_token)`. 체크를 뺀 위험 항목은 `skipped`(AC-74 ②). 위험 항목이
//! 있는데 `risk_token` 이 없거나 키 집합이 다르면 엔진이 요청 전체를 `RISK_NOT_CONFIRMED` 로 거부하고 아무것도 쓰지 않는다(AC-74 ③) —
//! 이때 미리보기 토큰은 그대로 남아 경고 창을 거쳐 다시 부를 수 있다. "위험 항목만 빼고 진행"(F-24.7) = 위험 항목을 뺀 목록으로
//! `winset.preview` 를 다시 받는다.

use super::payload::{batch_value, catalog_item, change_value, drift_value, preview_value, status_value, table_value};
use crate::winset::drift::reapply_selection;
use crate::winset::store::drift as drift_store;
use super::{RevertTarget, RiskTarget, WinsetCommand};
use crate::error::{CoreError, ErrorCode};
use crate::i18n::Lang;
use crate::json::Value;
use crate::winset::backend::Backend;
use crate::winset::confirm::{RiskPick, random_token};
use crate::winset::{ApplyRequest, Engine, RevertRequest, Selection, store};
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

/// 미리보기 토큰 만료(5분 — 03 §5.10 `apply`).
pub const PREVIEW_TTL_MS: i64 = 5 * 60 * 1000;

struct PreviewEntry {
    token: String,
    created_ms: i64,
    selections: Vec<Selection>,
    /// 되돌려짐 [다시 적용] 의 미리보기인가(참이면 적용 묶음 `origin='reapply'` — 길은 [적용]과 같다)
    reapply: bool,
    /// 미리보기의 위험 항목(키·방향)
    risk: Vec<RiskPick>,
    /// 경고 창 [실행] 이 확인한 위험 키(없으면 아직 확인 전)
    confirmed: Option<BTreeSet<String>>,
}

/// 엔진 하나와 미리보기 토큰 한 자리. 앱은 하나만 둔다(엔진의 `BUSY` 잠금·위험 토큰 자리가 엔진 안에 있다).
pub struct WinsetService<B: Backend> {
    engine: Engine<B>,
    preview: Mutex<Option<PreviewEntry>>,
}

fn internal() -> CoreError {
    CoreError::new(ErrorCode::Internal)
}

impl<B: Backend> WinsetService<B> {
    pub fn new(engine: Engine<B>) -> WinsetService<B> {
        WinsetService { engine, preview: Mutex::new(None) }
    }

    pub fn engine(&self) -> &Engine<B> {
        &self.engine
    }

    /// 명령 하나를 처리한다. `lang` = 응답 문구 언어(앱은 [`i18n::current`] 를 넘긴다).
    pub fn handle(&self, conn: &Connection, command: WinsetCommand, now_ms: i64, lang: Lang) -> Result<Value, CoreError> {
        match command {
            WinsetCommand::Catalog => {
                let sys = self.engine.backend().system_info();
                let items = self.engine.catalog().iter().map(|i| catalog_item(i, &sys, lang)).collect();
                Ok(Value::object([("catalog_version", Value::from(self.engine.catalog_version())), ("items", Value::Array(items))]))
            }
            WinsetCommand::Status { category } => {
                let keys: Vec<&str> = self.engine.catalog().iter().filter(|i| category.is_none_or(|c| i.category == c)).map(|i| i.key).collect();
                if keys.is_empty() {
                    return Ok(status_value(&[]));
                }
                Ok(status_value(&self.engine.statuses(&keys)?))
            }
            WinsetCommand::Preview { items } => self.preview(&items, false, now_ms, lang),
            WinsetCommand::PreviewReapply { change_ids } => {
                let items = self.reapply_selections(conn, &change_ids)?;
                self.preview(&items, true, now_ms, lang)
            }
            WinsetCommand::DriftList => self.drift_list(conn, lang),
            WinsetCommand::DriftDismiss { change_ids } => self.drift_dismiss(conn, &change_ids),
            WinsetCommand::ConfirmRisk { target, keys } => self.confirm_risk(conn, target, &keys, now_ms),
            WinsetCommand::Apply { preview_token, risk_token } => self.apply(conn, &preview_token, risk_token, now_ms, lang),
            WinsetCommand::History { limit, revertible_only } => self.history(conn, limit, revertible_only, lang),
            WinsetCommand::Revert { target, risk_token } => {
                let mut req = self.revert_request(conn, &target)?;
                req.confirm_token = risk_token;
                Ok(batch_value(&self.engine.revert(conn, &req, now_ms)?, lang))
            }
            WinsetCommand::MarkRevertDone { change_id } => {
                self.engine.mark_revert_done(conn, change_id, now_ms)?;
                Ok(Value::object([("marked", Value::from(true))]))
            }
            WinsetCommand::I18nTable { lang: asked } => Ok(table_value(asked.unwrap_or(lang))),
        }
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Option<PreviewEntry>> {
        self.preview.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn preview(&self, items: &[Selection], reapply: bool, now_ms: i64, lang: Lang) -> Result<Value, CoreError> {
        let p = self.engine.preview(items)?;
        let token = random_token().ok_or_else(internal)?;
        let value = preview_value(&p, &token, now_ms.saturating_add(PREVIEW_TTL_MS), lang);
        *self.slot() =
            Some(PreviewEntry { token, created_ms: now_ms, selections: items.to_vec(), reapply, risk: p.risk_picks, confirmed: None });
        Ok(value)
    }

    /// [다시 적용] 의 선택 — 모든 id 가 지금 알릴 되돌려진 행이어야 하고(아니면 `INVALID_REQUEST`), 같은 항목이 두 번이면 거부한다.
    fn reapply_selections(&self, conn: &Connection, ids: &[i64]) -> Result<Vec<Selection>, CoreError> {
        let mut out: Vec<Selection> = Vec::with_capacity(ids.len());
        for id in ids {
            let row = drift_store::active_drift(conn, *id).map_err(|_| internal())?.ok_or_else(|| CoreError::invalid_text("winset.err.not_drift_row"))?;
            let sel = reapply_selection(self.engine.catalog(), &row).ok_or_else(|| CoreError::invalid_text("winset.err.not_in_catalog"))?;
            if out.iter().any(|s| s.key == sel.key) {
                return Err(CoreError::invalid_text("winset.err.same_item_twice"));
            }
            out.push(sel);
        }
        Ok(out)
    }

    fn drift_list(&self, conn: &Connection, lang: Lang) -> Result<Value, CoreError> {
        let rows = drift_store::active_drifts(conn).map_err(|_| internal())?;
        let drifts: Vec<Value> =
            rows.iter().map(|r| drift_value(r, crate::winset::catalog::find(self.engine.catalog(), &r.catalog_key), lang)).collect();
        Ok(Value::object([("count", Value::from(i64::try_from(drifts.len()).unwrap_or(i64::MAX))), ("drifts", Value::Array(drifts))]))
    }

    /// [무시] — 모두 지금 알릴 행이어야 한다(하나라도 아니면 아무것도 바꾸지 않고 `INVALID_REQUEST`).
    fn drift_dismiss(&self, conn: &Connection, ids: &[i64]) -> Result<Value, CoreError> {
        for id in ids {
            if drift_store::active_drift(conn, *id).map_err(|_| internal())?.is_none() {
                return Err(CoreError::invalid_text("winset.err.not_drift_row"));
            }
        }
        let n = drift_store::dismiss(conn, ids).map_err(|_| internal())?;
        Ok(Value::object([("dismissed", Value::from(i64::try_from(n).unwrap_or(i64::MAX)))]))
    }

    fn confirm_risk(&self, conn: &Connection, target: RiskTarget, keys: &[String], now_ms: i64) -> Result<Value, CoreError> {
        let kept: BTreeSet<&str> = keys.iter().map(String::as_str).collect();
        if kept.len() != keys.len() {
            return Err(CoreError::invalid_text("winset.err.same_item_twice"));
        }
        match target {
            RiskTarget::Preview(token) => {
                let mut slot = self.slot();
                let entry = Self::live_entry(&mut slot, &token, now_ms)?;
                if !kept.iter().all(|k| entry.risk.iter().any(|p| p.key == *k)) {
                    return Err(CoreError::invalid_text("winset.err.not_preview_risk"));
                }
                let picks: Vec<RiskPick> = entry.risk.iter().filter(|p| kept.contains(p.key.as_str())).cloned().collect();
                let risk_token = self.engine.confirm_risk(&picks, now_ms)?;
                entry.confirmed = Some(kept.iter().map(|k| (*k).to_owned()).collect());
                let excluded: Vec<Value> = entry.risk.iter().filter(|p| !kept.contains(p.key.as_str())).map(|p| Value::from(p.key.as_str())).collect();
                Ok(risk_value(&risk_token, keys, excluded))
            }
            RiskTarget::Revert(t) => {
                let req = self.revert_request(conn, &t)?;
                let picks = self.engine.revert_risk_picks(conn, &req)?;
                let need: BTreeSet<&str> = picks.iter().map(|p| p.key.as_str()).collect();
                if picks.is_empty() || need != kept {
                    return Err(CoreError::invalid_text("winset.err.revert_keys_mismatch"));
                }
                Ok(risk_value(&self.engine.confirm_risk(&picks, now_ms)?, keys, Vec::new()))
            }
        }
    }

    fn apply(&self, conn: &Connection, token: &str, risk_token: Option<String>, now_ms: i64, lang: Lang) -> Result<Value, CoreError> {
        let req = {
            let mut slot = self.slot();
            let entry = Self::live_entry(&mut slot, token, now_ms)?;
            let excluded_risk = match &entry.confirmed {
                Some(kept) => entry.risk.iter().filter(|p| !kept.contains(&p.key)).map(|p| p.key.clone()).collect(),
                None => Vec::new(),
            };
            (ApplyRequest { selections: entry.selections.clone(), confirm_token: risk_token, excluded_risk }, entry.reapply)
        };
        let (req, reapply) = req;
        let result = if reapply { self.engine.reapply(conn, &req, now_ms) } else { self.engine.apply(conn, &req, now_ms) };
        // 1회용: 성공하거나 되풀이해도 소용없는 실패면 버린다. 경고 창을 거치면 다시 쓸 수 있는 실패(`BUSY`·`RISK_NOT_CONFIRMED`)는 남긴다.
        let retryable = matches!(&result, Err(e) if matches!(e.code, ErrorCode::Busy | ErrorCode::RiskNotConfirmed));
        if !retryable {
            *self.slot() = None;
        }
        Ok(batch_value(&result?, lang))
    }

    /// 토큰이 맞고 5분 안인 미리보기 자리. 틀리거나 만료면 `PREVIEW_EXPIRED`(만료는 자리도 비운다).
    fn live_entry<'a>(slot: &'a mut Option<PreviewEntry>, token: &str, now_ms: i64) -> Result<&'a mut PreviewEntry, CoreError> {
        let expired = || CoreError::new(ErrorCode::PreviewExpired);
        let same = slot.as_ref().is_some_and(|e| crate::peers::crypto::constant_time_eq(e.token.as_bytes(), token.as_bytes()));
        if !same {
            return Err(expired());
        }
        let fresh = slot.as_ref().is_some_and(|e| (0..=PREVIEW_TTL_MS).contains(&(now_ms - e.created_ms)));
        if !fresh {
            *slot = None;
            return Err(expired());
        }
        slot.as_mut().ok_or_else(expired)
    }

    fn revert_request(&self, conn: &Connection, target: &RevertTarget) -> Result<RevertRequest, CoreError> {
        let none = || CoreError::invalid_text("winset.err.nothing_to_revert");
        let (change_ids, all) = match target {
            RevertTarget::Changes(ids) => (ids.clone(), false),
            RevertTarget::Batch(b) => (store::batch_revertible_ids(conn, *b).map_err(|_| internal())?, false),
            RevertTarget::All => (store::revertible_ids(conn).map_err(|_| internal())?, true),
        };
        if change_ids.is_empty() {
            return Err(none());
        }
        Ok(RevertRequest { change_ids, all, confirm_token: None })
    }

    fn history(&self, conn: &Connection, limit: u32, revertible_only: bool, lang: Lang) -> Result<Value, CoreError> {
        let limit = i64::from(limit);
        let rows = if revertible_only {
            let ids = store::revertible_ids(conn).map_err(|_| internal())?;
            let mut out = Vec::new();
            for id in ids.into_iter().take(usize::try_from(limit).unwrap_or(0)) {
                out.extend(store::load_change(conn, id).map_err(|_| internal())?);
            }
            out
        } else {
            store::recent_changes(conn, limit).map_err(|_| internal())?
        };
        let mut changes = Vec::with_capacity(rows.len());
        for row in &rows {
            let origin = store::batch_origin(conn, row.batch_id).map_err(|_| internal())?;
            let started = store::batch_started_ms(conn, row.batch_id).map_err(|_| internal())?;
            let item = crate::winset::catalog::find(self.engine.catalog(), &row.catalog_key);
            changes.push(change_value(row, origin, started, item, lang));
        }
        Ok(Value::object([("changes", Value::Array(changes))]))
    }
}

fn risk_value(risk_token: &str, confirmed: &[String], excluded: Vec<Value>) -> Value {
    Value::object([
        ("risk_token", Value::from(risk_token)),
        ("confirmed_keys", Value::Array(confirmed.iter().map(|k| Value::from(k.as_str())).collect())),
        ("excluded_keys", Value::Array(excluded)),
    ])
}
