//! 위험 확인 토큰 (F-00.17 · F-24.6 ⑤) — 경고 창의 [실행] 이 만드는 1회용 값.
//!
//! - 토큰은 **그 묶음의 위험 항목 목록**(`키:방향` 집합)에 묶인다. 엔진은 요청의 위험 항목 집합(사용자가 경고 창에서 뺀 것 제외)이
//!   토큰의 집합과 **정확히 같을 때만** 위험 항목을 실행한다. 다르면(다른 묶음·항목 추가·누락) 요청 전체가 `RISK_NOT_CONFIRMED`.
//! - **1회용**: 맞든 틀리든 한 번 꺼내면 비운다(틀린 토큰 값은 보관분을 건드리지 않는다 — 추측으로 남의 확인을 지울 수 없게).
//! - **5분 만료**([`TTL_MS`]). 시계가 거꾸로 가도 만료로 본다.
//! - 자리는 **하나**(경고 창은 한 번에 하나): 새 토큰이 나오면 이전 토큰은 사라진다.
//! - 토큰을 만드는 함수는 화면의 경고 창 [실행] 경로(IF-09, T3)만 부른다. 자동·예약·원격·작업 모드 경로에는 이 값을 만들 길이 없다
//!   (그런 경로는 이 모듈을 부르지 않는다 — F-00.18).

use crate::peers::crypto::{cng, constant_time_eq};
use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

/// 만료(5분).
pub const TTL_MS: i64 = 5 * 60 * 1000;
/// 토큰 글자 수(16진 32자).
pub const TOKEN_LEN: usize = 32;

/// 위험 항목 하나 — 카탈로그 키와 그 방향.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RiskPick {
    pub key: String,
    pub direction: String,
}

struct Slot {
    token: String,
    picks: BTreeSet<RiskPick>,
    created_ms: i64,
}

/// 토큰 확인 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmError {
    /// 토큰이 없다·다르다·이미 썼다
    Unknown,
    /// 5분이 지났다
    Expired,
    /// 토큰은 맞지만 묶인 위험 항목 집합이 요청과 다르다(다른 묶음)
    Mismatch,
}

#[derive(Default)]
pub struct ConfirmStore {
    slot: Mutex<Option<Slot>>,
}

/// 16진 32자 난수 글자(CNG). 위험 확인 토큰과 IF-09 미리보기 토큰이 같은 만드는 법을 쓴다.
pub(crate) fn random_token() -> Option<String> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut raw = [0u8; TOKEN_LEN / 2];
    cng::random(&mut raw).ok()?;
    let mut out = String::with_capacity(TOKEN_LEN);
    for b in raw {
        out.push(char::from(HEX[usize::from(b >> 4)]));
        out.push(char::from(HEX[usize::from(b & 0x0F)]));
    }
    Some(out)
}

impl ConfirmStore {
    pub fn new() -> ConfirmStore {
        ConfirmStore::default()
    }

    /// 경고 창 [실행] — 위험 항목 집합에 묶인 새 토큰. 빈 집합이면 만들지 않는다([실행] 비활성과 같음). 난수 실패도 `None`.
    pub fn issue(&self, picks: &[RiskPick], now_ms: i64) -> Option<String> {
        if picks.is_empty() {
            return None;
        }
        let token = random_token()?;
        let slot = Slot { token: token.clone(), picks: picks.iter().cloned().collect(), created_ms: now_ms };
        *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(slot);
        Some(token)
    }

    /// 토큰을 꺼내 `needed` 와 대조한다(1회용 — 맞는 토큰이면 결과와 무관하게 비운다).
    pub fn take(&self, token: &str, needed: &BTreeSet<RiskPick>, now_ms: i64) -> Result<(), ConfirmError> {
        let mut guard = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        let matches = guard.as_ref().is_some_and(|s| constant_time_eq(s.token.as_bytes(), token.as_bytes()));
        if !matches {
            return Err(ConfirmError::Unknown);
        }
        let Some(slot) = guard.take() else { return Err(ConfirmError::Unknown) };
        let age = now_ms - slot.created_ms;
        if !(0..=TTL_MS).contains(&age) {
            return Err(ConfirmError::Expired);
        }
        if &slot.picks != needed {
            return Err(ConfirmError::Mismatch);
        }
        Ok(())
    }

    /// 보관분이 있는가(시험 관찰).
    pub fn is_empty(&self) -> bool {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner).is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(k: &str, d: &str) -> RiskPick {
        RiskPick { key: k.to_owned(), direction: d.to_owned() }
    }

    fn set(v: &[RiskPick]) -> BTreeSet<RiskPick> {
        v.iter().cloned().collect()
    }

    #[test]
    fn single_use_bound_to_exact_set_and_five_minutes() {
        let s = ConfirmStore::new();
        assert_eq!(s.issue(&[], 0), None, "빈 집합은 토큰 없음");
        let t = s.issue(&[p("a", "on")], 1_000).unwrap();
        assert_eq!(t.len(), TOKEN_LEN);
        assert_eq!(s.take("0".repeat(32).as_str(), &set(&[p("a", "on")]), 1_001), Err(ConfirmError::Unknown));
        assert!(!s.is_empty(), "틀린 토큰 값은 보관분을 건드리지 않는다");
        assert_eq!(s.take(&t, &set(&[p("a", "on")]), 1_000 + TTL_MS), Ok(()));
        assert_eq!(s.take(&t, &set(&[p("a", "on")]), 1_002), Err(ConfirmError::Unknown), "두 번째는 없다");

        let t = s.issue(&[p("a", "on")], 0).unwrap();
        assert_eq!(s.take(&t, &set(&[p("a", "on")]), TTL_MS + 1), Err(ConfirmError::Expired));
        let t = s.issue(&[p("a", "on")], 10).unwrap();
        assert_eq!(s.take(&t, &set(&[p("a", "on")]), 9), Err(ConfirmError::Expired), "시계 역행 = 만료");
        let t = s.issue(&[p("a", "on")], 0).unwrap();
        assert_eq!(s.take(&t, &set(&[p("a", "on"), p("b", "on")]), 1), Err(ConfirmError::Mismatch), "다른 묶음");
        assert!(s.is_empty(), "불일치도 토큰을 태운다");
        let old = s.issue(&[p("a", "on")], 0).unwrap();
        let _new = s.issue(&[p("a", "on")], 0).unwrap();
        assert_eq!(s.take(&old, &set(&[p("a", "on")]), 1), Err(ConfirmError::Unknown), "새 토큰이 옛 토큰을 지운다");
    }
}
