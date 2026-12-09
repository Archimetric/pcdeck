//! 시험 명령 `drift inject <n>` 의 몸통 (R13 T-P — 마지막 게이트에서 T-C 화면("원래대로 돌아간 설정" 줄·막대 알림)을 캡처하려고).
//!
//! **시험 기능 `test-winset` 빌드(와 앱 단위 시험)에만 있다**(`dashboard/mod.rs` 의 `#[cfg(any(test, feature = "test-winset"))] mod winset_inject;`) — 운영 결과물에는 이 파일이
//! 컴파일되지 않고, 그 빌드에는 `PCDECK_TEST_WINSET_BUILD` 표식이 남아 `tools/build_release.py` 의 시험 표식 검사가 막는다. 그 위에 이 함수는 **가짜 뒷단
//! (`AppBackend::Fake` — 메모리 안 레지스트리)일 때만** 쓴다: 엔진이 가짜 뒷단이 아니면 아무것도 쓰지 않고 거절한다(`NotFake`). 실제 레지스트리·Windows
//! 설정(SPI·셸 상태)은 어느 길로도 건드리지 않는다.
//!
//! 하는 일: 가짜 뒷단에서 **지금 "적용됨" 으로 기록된 내 계정 항목**(되돌려짐 점검 대상 — 코어 `drift_candidates`) 중 앞의 `n` 개의 첫 동작 값을 바꿔
//! "Windows 가 되돌렸다" 와 같은 상태를 만든다(바꿀 값은 그 항목이 받는 값 중 지금과 다른 것). 점검은 부르는 쪽(`app/test_drift.rs`)이 앱의 점검
//! 예약에 "지금 한 번" 을 걸어 돌린다 — 그 길은 운영과 같은 `check_drift`(읽기만)다.

use super::winset_job::{AppBackend, with_test_engine};
use pcdeck_core::db::Database;
use pcdeck_core::winset::backend::{Backend, RegValue};
use pcdeck_core::winset::catalog::{self, Action, Target};
use pcdeck_core::winset::store::drift as drift_store;
use pcdeck_core::winset::types::Scope;
use pcdeck_core::winset::value::{self, Slot};

/// 못 한 까닭(기록용 — 값·경로 없음).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InjectError {
    /// Windows 설정 서비스가 아직 없다
    NoService,
    /// 엔진의 뒷단이 가짜가 아니다 — 아무것도 쓰지 않는다
    NotFake,
    /// DB 를 열거나 읽지 못했다
    Db,
}

/// 그 동작이 받는 값 중 `after`(바꿔 둔 값)와 다른 값 하나. 없으면 `None`(그 항목은 건너뛴다). `Some(None)` = 값을 지움(레지스트리 값 없음).
fn differing(action: &Action, after: &Slot) -> Option<Slot> {
    match &action.target {
        Target::UserApi(op) => {
            let Some(RegValue::Dword(cur)) = after else { return None };
            // 그 하위 동작의 문서 범위 안(`valid`) 값만 — 가짜 뒷단도 범위 밖은 거부한다
            (0..=40u32).chain([100, 400]).find(|v| v != cur && op.valid(*v)).map(|v| Some(RegValue::Dword(v)))
        }
        Target::Registry(_) | Target::RegistryNotify(_) => Some(match after {
            None => Some(RegValue::Dword(1)),
            Some(RegValue::Dword(n)) => Some(RegValue::Dword(n ^ 1)),
            Some(RegValue::Qword(n)) => Some(RegValue::Qword(n ^ 1)),
            Some(_) => None, // 문자열 등 — 값을 지워 "다르게" 만든다
        }),
        Target::NonRegistry(_) => None,
    }
}

/// 가짜 뒷단에 쓴다. 성공했는가.
fn write_slot(b: &AppBackend, target: &Target, slot: &Slot) -> bool {
    match (target, slot) {
        (Target::Registry(loc) | Target::RegistryNotify(loc), Some(v)) => b.reg_set(loc, v).is_ok(),
        (Target::Registry(loc) | Target::RegistryNotify(loc), None) => b.reg_delete(loc).is_ok(),
        (Target::UserApi(op), Some(RegValue::Dword(n))) => b.user_set(*op, *n).is_ok(),
        _ => false,
    }
}

/// 적용된 내 계정 항목 `n` 개를 "되돌려진" 상태로 만든다. 돌려주는 값 = 실제로 바꾼 항목 수(적용된 항목이 모자라면 `n` 보다 작다).
pub fn inject(n: usize) -> Result<usize, InjectError> {
    with_test_engine(|engine, home| {
        if !matches!(engine.backend(), AppBackend::Fake(_)) {
            return Err(InjectError::NotFake);
        }
        let db = Database::open(home, pcdeck_core::APP_VERSION, pcdeck_core::now_ms()).map_err(|_| InjectError::Db)?;
        let candidates = drift_store::drift_candidates(db.conn()).map_err(|_| InjectError::Db)?;
        let mut changed = 0;
        for c in candidates.iter().filter(|c| c.scope == Scope::User) {
            if changed >= n {
                break;
            }
            let Some(item) = catalog::find(engine.catalog(), &c.catalog_key) else { continue };
            let actions = item.actions_of(c.scope);
            let Some(after) = value::decode(&actions, &c.after_json) else { continue };
            let (Some(action), Some(slot)) = (actions.first(), after.first()) else { continue };
            let Some(next) = differing(action, slot) else { continue };
            if write_slot(engine.backend(), &action.target, &next) {
                changed += 1;
            }
        }
        Ok(changed)
    })
    .unwrap_or(Err(InjectError::NoService))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pcdeck_core::winset::backend_fake::FakeBackend;
    use pcdeck_core::winset::items::ITEMS;

    /// 가짜 뒷단이 받는 "다른 값" 이 모든 내장 항목(내 계정 몫)의 첫 동작에서 고를 수 있다 — 값이 같아 바뀌지 않는 항목이 없다.
    #[test]
    fn every_user_item_has_a_differing_value() {
        for item in ITEMS.iter().filter(|i| i.has_scope(Scope::User)) {
            let actions = item.actions_of(Scope::User);
            let action = actions.first().expect("동작");
            let fake = FakeBackend::new();
            // 지금 값을 읽어 "바꿔 둔 값" 으로 삼는다 — 그와 다른 값이 있어야 한다
            let now = match &action.target {
                Target::UserApi(op) => fake.user_get(*op).ok().map(|n| Some(RegValue::Dword(n))),
                Target::Registry(loc) | Target::RegistryNotify(loc) => fake.reg_read(loc).ok(),
                Target::NonRegistry(_) => None,
            };
            let Some(now) = now else { continue };
            let next = differing(action, &now).unwrap_or_else(|| panic!("{}: 다른 값을 못 골랐다", item.key));
            assert_ne!(next, now, "{}", item.key);
        }
    }

    /// 쓰기는 가짜 뒷단에만 닿는다: 가짜 뒷단이 아닌 뒷단(`Inert`)에는 아무것도 쓰지 못하고 `false`.
    #[test]
    fn writing_to_a_non_fake_backend_does_nothing() {
        let inert = AppBackend::Inert;
        assert!(!write_slot(&inert, &Target::UserApi(pcdeck_core::winset::catalog::UserOp::ShowExtensions), &Some(RegValue::Dword(1))));
    }
}
