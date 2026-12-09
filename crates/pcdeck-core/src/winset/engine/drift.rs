//! 되돌려짐 점검 (F-37.2·37.3, SPEC-R13 D-13 — 03 §4.4 v1.2 `reverted_by_windows`).
//!
//! - **읽기만**: 이 파일은 뒷단의 읽기([`read_scope`])만 부른다 — `reg_set`·`reg_delete`·`user_set`·방송을 부르는 길이 없다(불변식 7,
//!   가짜 뒷단의 쓰기 호출 수로 시험). **자동 재적용 0** — 발견하면 행 상태·기록·알림만 남기고, 다시 적용은 사용자가 화면에서 고른다
//!   ([`Engine::reapply`] — 일반 적용 흐름 그대로).
//! - 대상·비교: [`store::drift::drift_candidates`](항목마다 가장 최근 행이 `applied`·`apply`/`reapply` 묶음) × 지금 값 vs `after_json` —
//!   시작 때 재확정(`recover.rs` `judge_pending`)과 같은 순서(카탈로그 항목 → 방향 → 그 몫의 동작 → `value::decode(after_json)` →
//!   `read_scope` → 슬롯 비교).
//! - 건너뜀(`checked_count` 에 넣지 않음, F-37.3 K-83): PC 전체 몫(관리자 권한 필요 — 읽지 않는다), 사용자 권한으로 읽지 못한 항목, 카탈로그·
//!   값 형식을 모르는 행. 권한 확인 창을 띄우는 길이 없다.
//! - 시간 상한: 항목마다 읽기 전에 `out_of_time()` 을 묻고 참이면 남은 항목은 이번 회차에서 보지 않는다(`deferred`). 다음 회차는 마지막으로
//!   본 항목 다음부터 돈다([`DriftReport::cursor`]) — 상한에 자주 걸려도 뒤쪽 항목이 영영 밀리지 않는다.
//! - 다르면(한 트랜잭션): 그 행 `reverted_by_windows` + `drift_detected_at_ms`, `event_log` `setting_drift`(`drifted_count`·`checked_count`),
//!   알림 `settings_reverted`(사건형 — 쿨다운 24시간, 쿨다운 안이면 마지막 행의 `suppressed_count` 만 올림). 0건이면 기록·알림 0.
//! - `BUSY` 잠금을 잡는다 — 적용·되돌리기가 도는 동안에는 점검하지 않는다(부르는 쪽이 조금 뒤에 다시 부른다).

use super::{Engine, internal};
use crate::alerts::rule::{Decision, SETTINGS_REVERTED, event_decision};
use crate::alerts::store as alert_store;
use crate::error::CoreError;
use crate::event_log::{self, Actor, EventKind, EventRecord, Level};
use crate::winset::backend::Backend;
use crate::winset::catalog;
use crate::winset::status::read_scope;
use crate::winset::store::drift::{self as drift_store, DriftCandidate};
use crate::winset::types::Scope;
use crate::winset::value;
use rusqlite::Connection;

/// 1회 점검 시간 상한(F-37.3 후보 2초 — SPEC-R13 D-13).
pub const DRIFT_BUDGET_MS: u64 = 2_000;

/// 한 회차의 결과.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DriftReport {
    /// 지금 값을 읽어 비교한 행 수(`checked_count`)
    pub checked: usize,
    /// 그중 바꾼 값과 달랐던 행 수(`drifted_count`)
    pub drifted: usize,
    /// 건너뛴 행 수(PC 전체 몫·읽지 못함·모르는 형식)
    pub skipped: usize,
    /// 시간 상한으로 이번 회차에 보지 않은 행 수
    pub deferred: usize,
    /// 이번에 새로 만든 알림 행(쿨다운으로 생략했으면 `None`)
    pub alert_id: Option<i64>,
    /// 다음 회차의 시작점(마지막으로 본 항목). 끝까지 봤으면 `None`
    pub cursor: Option<String>,
}

enum Seen {
    Same,
    Differs,
    Skip,
}

fn cursor_of(c: &DriftCandidate) -> String {
    format!("{}\u{1f}{}", c.catalog_key, c.scope.as_str())
}

impl<B: Backend> Engine<B> {
    /// 지금 값이 바꾼 값과 같은가 — 읽기만.
    fn seen_now(&self, c: &DriftCandidate) -> Seen {
        if c.scope == Scope::Machine {
            return Seen::Skip; // PC 전체 몫은 관리자 권한 없이 읽지 않는다(K-83)
        }
        let Some(item) = catalog::find(self.catalog, &c.catalog_key) else { return Seen::Skip };
        if item.direction(&c.direction).is_none() {
            return Seen::Skip;
        }
        let actions = item.actions_of(c.scope);
        let Some(after) = value::decode(&actions, &c.after_json) else { return Seen::Skip };
        match read_scope(&self.backend, &actions) {
            Ok(slots) if slots == after => Seen::Same,
            Ok(_) => Seen::Differs,
            Err(_) => Seen::Skip, // 사용자 권한으로 읽지 못함 — 이 회차에서 건너뜀
        }
    }

    /// 되돌려짐 점검 한 회차. `cursor` = 지난 회차가 돌려준 시작점, `out_of_time` = 상한을 넘었는가(항목마다 읽기 전에 묻는다).
    pub fn check_drift(
        &self,
        conn: &Connection,
        now_ms: i64,
        cursor: Option<&str>,
        out_of_time: &mut dyn FnMut() -> bool,
    ) -> Result<DriftReport, CoreError> {
        let _guard = self.try_lock()?;
        let mut cands = drift_store::drift_candidates(conn).map_err(internal)?;
        // 지난 회차가 멈춘 곳 다음부터 한 바퀴(키·몫 순서 — 목록이 바뀌어도 그 글자 다음부터)
        if let Some(cur) = cursor {
            let start = cands.iter().position(|c| cursor_of(c).as_str() > cur).unwrap_or(0);
            cands.rotate_left(start);
        }
        let mut rep = DriftReport::default();
        let mut drifted_ids = Vec::new();
        for (i, c) in cands.iter().enumerate() {
            if out_of_time() {
                rep.deferred = cands.len() - i;
                break;
            }
            match self.seen_now(c) {
                Seen::Same => rep.checked += 1,
                Seen::Differs => {
                    rep.checked += 1;
                    drifted_ids.push(c.id);
                }
                Seen::Skip => rep.skipped += 1,
            }
            rep.cursor = Some(cursor_of(c));
        }
        if rep.deferred == 0 {
            rep.cursor = None;
        }
        if drifted_ids.is_empty() {
            return Ok(rep);
        }
        let tx = conn.unchecked_transaction().map_err(internal)?;
        for id in &drifted_ids {
            rep.drifted += drift_store::mark_drifted(&tx, *id, now_ms).map_err(internal)?;
        }
        let as_i64 = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
        let ev = EventRecord::new(EventKind::SettingDrift, Level::Info, Actor::System, now_ms)
            .detail("drifted_count", as_i64(rep.drifted))
            .detail("checked_count", as_i64(rep.checked));
        event_log::write(&tx, &ev).map_err(internal)?;
        rep.alert_id = raise_alert(&tx, now_ms)?;
        tx.commit().map_err(internal)?;
        Ok(rep)
    }
}

/// `settings_reverted` 사건형 알림 — 본문 인자 `n` = 지금 알릴 행 수(이번에 찾은 것 + 아직 [무시] 하지 않은 것).
fn raise_alert(conn: &Connection, now_ms: i64) -> Result<Option<i64>, CoreError> {
    let spec = SETTINGS_REVERTED;
    let last = alert_store::last_created(conn, spec.key).map_err(internal)?;
    match event_decision(&spec, last, now_ms) {
        Decision::Create => {
            let n = drift_store::active_drifts(conn).map_err(internal)?.len().to_string();
            alert_store::insert_open_with(conn, &spec, now_ms, &[("n", n.as_str())]).map(Some).map_err(internal)
        }
        Decision::Suppress { last_id: Some(id) } => {
            alert_store::bump_suppressed(conn, id).map_err(internal)?;
            Ok(None)
        }
        _ => Ok(None),
    }
}
