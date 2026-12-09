//! 정리 위험 확인 (R12-T5, 03 F-35.3 · F-00.17 · IF-09 "디스크 정리 보강" 행) — `delete_irreversible` 항목(휴지통 비우기·내 계정 충돌
//! 덤프)은 R9 위험 확인 토큰(1회용·5분, [`crate::winset::confirm::ConfirmStore`] 재사용)으로만 실행된다.
//!
//! - 토큰은 경고 창의 [실행] 이 부르는 `storage.confirm_risk`(미리보기 토큰) 하나에서만 나온다. 묶이는 집합 = 그 미리보기의
//!   `delete_irreversible` 항목 id 전부(`cleanup_item:<id>` / `delete`). `storage.execute` 는 같은 집합을 다시 만들어 대조한다 —
//!   다른 미리보기·항목 추가·누락이면 `RISK_NOT_CONFIRMED`, 변경 0.
//! - 대조를 통과하면 [`RiskProof`] 가 나온다. 실행(`exec::execute`)은 이 증서가 덮는 항목만 `delete_irreversible` 로 실행하고, 의도 기록에
//!   `risk_confirmed=1` 을 함께 쓴다(DDL CHECK — 확인 없이 실행된 되돌릴 수 없는 항목은 저장 자체가 거부된다). 증서의 필드는 비공개이고
//!   만드는 길은 [`StorageRisk::take`] 하나다.
//! - 원격·자동·예약 경로에는 이 값을 만들 길이 없다(F-00.18 — 원격 정리 처리기는 이 모듈을 부르지 않는다, `storage::remote`).

use crate::winset::confirm::{ConfirmError, ConfirmStore, RiskPick};
use std::collections::BTreeSet;

/// 묶음 안 위험 항목 하나의 키 접두.
pub const PICK_PREFIX: &str = "cleanup_item:";
/// 방향(되돌릴 수 없는 삭제 하나뿐).
pub const PICK_DIRECTION: &str = "delete";

/// 항목 id 들 → 위험 확인 집합.
pub fn picks(item_ids: &BTreeSet<i64>) -> BTreeSet<RiskPick> {
    item_ids.iter().map(|id| RiskPick { key: format!("{PICK_PREFIX}{id}"), direction: PICK_DIRECTION.to_owned() }).collect()
}

/// 위험 확인 증서 — 대조를 통과한 `delete_irreversible` 항목 id 집합.
#[derive(Debug)]
pub struct RiskProof {
    item_ids: BTreeSet<i64>,
}

impl RiskProof {
    pub fn covers(&self, item_id: i64) -> bool {
        self.item_ids.contains(&item_id)
    }
}

/// 저장공간 엔진 하나에 하나(자리 하나 — 경고 창은 한 번에 하나).
#[derive(Default)]
pub struct StorageRisk {
    store: ConfirmStore,
}

impl std::fmt::Debug for StorageRisk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StorageRisk").field("empty", &self.store.is_empty()).finish()
    }
}

impl StorageRisk {
    pub fn new() -> StorageRisk {
        StorageRisk::default()
    }

    /// 경고 창 [실행] — 위험 항목 집합에 묶인 새 토큰(빈 집합·난수 실패 = `None`).
    pub fn issue(&self, item_ids: &BTreeSet<i64>, now_ms: i64) -> Option<String> {
        let p: Vec<RiskPick> = picks(item_ids).into_iter().collect();
        self.store.issue(&p, now_ms)
    }

    /// 토큰을 꺼내 `item_ids` 와 대조한다(1회용 — 맞는 토큰이면 결과와 무관하게 비운다).
    pub fn take(&self, token: &str, item_ids: &BTreeSet<i64>, now_ms: i64) -> Result<RiskProof, ConfirmError> {
        self.store.take(token, &picks(item_ids), now_ms)?;
        Ok(RiskProof { item_ids: item_ids.clone() })
    }

    /// 보관분이 비었나(시험 관찰).
    pub fn is_empty(&self) -> bool {
        self.store.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bound_to_exact_item_set_and_single_use() {
        let r = StorageRisk::new();
        let a: BTreeSet<i64> = [3, 5].into_iter().collect();
        assert!(r.issue(&BTreeSet::new(), 0).is_none(), "빈 집합은 토큰 없음");
        let t = r.issue(&a, 0).unwrap();
        let other: BTreeSet<i64> = [3].into_iter().collect();
        assert_eq!(r.take(&t, &other, 1).unwrap_err(), ConfirmError::Mismatch, "다른 집합");
        assert!(r.is_empty(), "불일치도 토큰을 태운다");
        let t = r.issue(&a, 0).unwrap();
        let p = r.take(&t, &a, 1).unwrap();
        assert!(p.covers(3) && p.covers(5) && !p.covers(4));
        assert_eq!(r.take(&t, &a, 2).unwrap_err(), ConfirmError::Unknown, "1회용");
    }
}
