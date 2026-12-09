//! Windows 설정 엔진 (F-24.4·24.6~24.9·24.11·24.16, 03 §4.4 v1.2 상태 머신, K-87).
//!
//! 흐름: 요청 검사(카탈로그 밖 키·허용 밖 값 = `INVALID_REQUEST`) → `BUSY` 잠금 → 위험 확인 토큰 검사(`RISK_NOT_CONFIRMED`) →
//! 행 계획(지금 값 읽기) → **`pending` 선기록**(한 트랜잭션) → 사용자 몫 실행 → 다시 읽기 → 행마다 결과 확정 → 묶음 마감 +
//! `setting_change`. 되돌리기는 새 묶음·새 행(원래 행은 `state`·`reverted_at_ms`·`revert_batch_id` 만). 시작 때 [`Engine::recover_pending`].
//!
//! - **행위자 = 사용자뿐**(불변식 6): 이 엔진의 어떤 공개 함수도 행위자를 받지 않고 묶음은 늘 `actor='user'`(DB CHECK 도 같다).
//!   IF-09 의 화면 명령(T3)만 이 엔진을 부른다 — 원격·자동·예약 경로는 이 모듈을 부르지 않는다(F-00.18).
//! - **PC 전체 몫은 R9 에서 실행하지 않는다**: 그 행은 `skipped` + `error_code='ELEVATION_REQUIRED'`(03 §5.1 — "관리자 권한 없이 할 수
//!   없습니다"), 묶음 `needs_elevation=0`. 혼합 항목은 사용자 몫만 실행.
//! - `BUSY` 잠금은 프로세스 수명의 메모리 값이고 [`BusyGuard`] 가 drop(패닉 포함)에서 푼다 — 영구 `BUSY` 없음.

mod apply;
mod drift;
mod exec;
mod plan;
mod preview;
mod recover;
mod revert;

pub use drift::{DRIFT_BUDGET_MS, DriftReport};
pub use plan::{Blocked, Selection};
pub use preview::{Preview, PreviewItem, PreviewRow};
pub use recover::RecoverReport;

use super::backend::Backend;
use super::catalog::Item;
use super::catalog::check::{Issue, check_catalog};
use super::confirm::{ConfirmStore, RiskPick};
use super::status::{ItemStatus, item_status};
use super::store::BatchCounts;
use super::types::{ChangeResult, ChangeState, Grade, Scope};
use crate::error::{CoreError, ErrorCode};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// [적용] 요청 (IF-09 `winset.apply` 의 코어 쪽 모양 — T3 가 JSON 에서 만든다).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApplyRequest {
    pub selections: Vec<Selection>,
    /// 경고 창 [실행] 이 만든 토큰(위험 항목이 없으면 `None`)
    pub confirm_token: Option<String>,
    /// 경고 창에서 사용자가 뺀 위험 항목 키(F-24.6 ④·F-24.7 "위험 항목만 빼고 진행") — 그 행은 `skipped`
    pub excluded_risk: Vec<String>,
}

/// [되돌리기] 요청 — 원래 행 id 목록. `all` = [전체 되돌리기](`origin='revert_all'`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RevertRequest {
    pub change_ids: Vec<i64>,
    pub all: bool,
    /// 되돌리는 방향이 위험인 행이 있으면 필요
    pub confirm_token: Option<String>,
}

/// 묶음 결과의 한 행.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowOutcome {
    pub change_id: i64,
    pub key: &'static str,
    pub direction: &'static str,
    pub scope: Scope,
    pub grade: Grade,
    pub result: ChangeResult,
    pub state: ChangeState,
    pub error_code: Option<String>,
    /// 결과 메모: 쓰기 뒤 `WM_SETTINGCHANGE` 방송이 실패했다(값 쓰기 결과·`result` 는 그대로 — SPEC-R9 §5). 방송이 없는 행은 늘 `false`
    pub broadcast_failed: bool,
}

/// 묶음 결과 — 화면의 결과 한 줄(성공 수 = `counts.ok_count` 뿐, F-24.9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchOutcome {
    pub batch_id: i64,
    pub rows: Vec<RowOutcome>,
    pub counts: BatchCounts,
}

/// 실행 중 잠금. 값이 버려질 때(패닉으로 풀릴 때 포함) 풀린다.
pub struct BusyGuard {
    flag: Arc<AtomicBool>,
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

/// 엔진. 앱은 하나만 둔다(잠금·확인 토큰 자리가 엔진 안에 있다).
pub struct Engine<B: Backend> {
    backend: B,
    catalog: &'static [Item],
    catalog_version: i64,
    busy: Arc<AtomicBool>,
    confirm: ConfirmStore,
}

/// DB·내부 오류 → `INTERNAL`(경로·SQL 원문을 화면 문구에 넣지 않는다 — 고정 문구).
pub(crate) fn internal<E>(_e: E) -> CoreError {
    CoreError::new(ErrorCode::Internal)
}

impl<B: Backend> Engine<B> {
    /// 내장 카탈로그(`items::ITEMS`)로 만든다. 정적 검사에 걸리면 만들지 않는다.
    pub fn new(backend: B) -> Result<Engine<B>, Vec<Issue>> {
        Self::with_catalog(backend, super::items::ITEMS, super::items::CATALOG_VERSION)
    }

    /// 주어진 카탈로그로 만든다(시험의 가짜 항목). 정적 검사([`check_catalog`])를 통과해야 한다.
    pub fn with_catalog(backend: B, catalog: &'static [Item], catalog_version: i64) -> Result<Engine<B>, Vec<Issue>> {
        let issues = check_catalog(catalog);
        if !issues.is_empty() {
            return Err(issues);
        }
        Ok(Engine { backend, catalog, catalog_version, busy: Arc::new(AtomicBool::new(false)), confirm: ConfirmStore::new() })
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn catalog(&self) -> &'static [Item] {
        self.catalog
    }

    pub fn catalog_version(&self) -> i64 {
        self.catalog_version
    }

    /// 지금 적용·되돌리기 중인가.
    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::Acquire)
    }

    /// 잠금을 잡는다. 이미 잡혀 있으면 `BUSY`.
    pub fn try_lock(&self) -> Result<BusyGuard, CoreError> {
        self.busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| BusyGuard { flag: Arc::clone(&self.busy) })
            .map_err(|_| CoreError::new(ErrorCode::Busy))
    }

    /// 항목들의 상태(F-24.3). `keys` 가 비면 카탈로그 전체.
    pub fn statuses(&self, keys: &[&str]) -> Result<Vec<ItemStatus>, CoreError> {
        let sys = self.backend.system_info();
        let mut out = Vec::new();
        for item in self.catalog.iter().filter(|i| keys.is_empty() || keys.contains(&i.key)) {
            out.push(item_status(&self.backend, item, &sys));
        }
        if !keys.is_empty() && out.len() != keys.len() {
            return Err(CoreError::invalid_text("winset.err.not_in_catalog"));
        }
        Ok(out)
    }

    /// 경고 창 [실행] — 위험 항목 집합에 묶인 1회용 토큰(F-24.6 ⑤). 집합의 모든 항목이 카탈로그의 위험 방향이어야 한다.
    pub fn confirm_risk(&self, picks: &[RiskPick], now_ms: i64) -> Result<String, CoreError> {
        for p in picks {
            let dir = super::catalog::find(self.catalog, &p.key).and_then(|i| i.direction(&p.direction));
            if !dir.is_some_and(|d| d.grade == Grade::Risk) {
                return Err(CoreError::invalid_text("winset.err.not_risk_direction"));
            }
        }
        if picks.is_empty() {
            return Err(CoreError::invalid_text("winset.err.no_risk_to_confirm"));
        }
        self.confirm.issue(picks, now_ms).ok_or_else(|| CoreError::new(ErrorCode::Internal))
    }
}
