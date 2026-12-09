//! 미리보기 보관 (SPEC-R6 §6 `[M-10]`, 03 F-17.1) — `summary.preview` 가 만든 **그 바이트열**을 토큰과 함께 코어가 쥐고 있다가
//! `summary.export` 가 그대로 저장하게 한다. 미리본 내용 = 저장 내용이다(저장 때 다시 계산하지 않는다).
//!
//! - 토큰 = 시스템 난수 16바이트의 16진 소문자 32자(화면에는 `json` 과 함께 한 번 나간다).
//! - **1회용**: [`PreviewStore::take`] 가 맞는 토큰을 만나면 보관분을 꺼내 비운다(저장이 실패하거나 취소돼도 다시 쓰지 않는다 — 화면이 새 미리보기를 받는다).
//! - **5분 만료**: 만든 시각에서 [`TTL_MS`] 가 지나면 [`TakeError::Expired`]. 만료·불일치·재사용은 같은 오류 코드(`PREVIEW_EXPIRED`)로 응답한다.
//! - 자리는 **하나**: 새 미리보기가 오면 이전 보관분과 그 토큰은 사라진다 — 별칭을 바꿔 다시 받으면 옛 토큰으로는 저장할 수 없다.
//! - 틀린 토큰은 보관분을 건드리지 않는다(남이 추측으로 사용자의 미리보기를 지울 수 없게). 비교는 상수 시간.

use crate::peers::crypto::{cng, constant_time_eq};
use std::sync::{Mutex, PoisonError};

/// 만료 시간(5분).
pub const TTL_MS: i64 = 5 * 60 * 1000;
/// 토큰 글자 수(16진 32자).
pub const TOKEN_LEN: usize = 32;

/// 보관한 미리보기 하나.
#[derive(Debug, PartialEq, Eq)]
pub struct Held {
    /// 미리본 JSON 의 UTF-8 바이트(저장할 바이트 그대로)
    pub bytes: Vec<u8>,
    /// 이 미리보기를 만든 별칭(기본 파일 이름용)
    pub alias: String,
    /// 미리보기를 만든 시각(밀리초)
    pub created_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeError {
    /// 보관분이 없거나(이미 썼거나 새 미리보기로 바뀜) 토큰이 다르다
    Unknown,
    /// 5분이 지났다(보관분은 이때 비운다)
    Expired,
}

struct Slot {
    token: String,
    held: Held,
}

/// 미리보기 한 자리. 앱이 전역으로 하나 둔다(`const fn new` — 정적 변수 가능).
pub struct PreviewStore {
    slot: Mutex<Option<Slot>>,
}

impl Default for PreviewStore {
    fn default() -> Self {
        Self::new()
    }
}

fn token_from_random() -> Option<String> {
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

impl PreviewStore {
    pub const fn new() -> PreviewStore {
        PreviewStore { slot: Mutex::new(None) }
    }

    /// 새 미리보기를 맡기고 토큰을 돌려준다(이전 보관분은 사라진다). 난수를 얻지 못하면 `None`(보관하지 않는다).
    pub fn put(&self, alias: &str, bytes: Vec<u8>, now_ms: i64) -> Option<String> {
        let token = token_from_random()?;
        let slot = Slot { token: token.clone(), held: Held { bytes, alias: alias.to_owned(), created_ms: now_ms } };
        *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(slot);
        Some(token)
    }

    /// 토큰이 맞고 만료 전이면 보관분을 꺼낸다(1회용).
    pub fn take(&self, token: &str, now_ms: i64) -> Result<Held, TakeError> {
        let mut guard = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        let matches = guard.as_ref().is_some_and(|s| constant_time_eq(s.token.as_bytes(), token.as_bytes()));
        if !matches {
            return Err(TakeError::Unknown);
        }
        let Some(slot) = guard.take() else { return Err(TakeError::Unknown) };
        // 시계가 거꾸로 가도(음수 경과) 만료로 본다 — 알 수 없는 시각의 보관분을 쓰지 않는다
        let age = now_ms - slot.held.created_ms;
        if !(0..=TTL_MS).contains(&age) {
            return Err(TakeError::Expired);
        }
        Ok(slot.held)
    }

    /// 보관분을 비운다(대시보드를 닫을 때).
    pub fn clear(&self) {
        *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// 보관분이 있는가(시험용 관찰).
    pub fn is_empty(&self) -> bool {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner).is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_single_use_and_returns_the_exact_bytes() {
        let s = PreviewStore::new();
        let bytes = b"{\n  \"a\": 1\n}\n".to_vec();
        let t = s.put("pc1", bytes.clone(), 1_000).unwrap();
        assert_eq!(t.len(), TOKEN_LEN);
        assert!(t.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        let held = s.take(&t, 2_000).unwrap();
        assert_eq!(held.bytes, bytes, "미리본 바이트 그대로");
        assert_eq!(held.alias, "pc1");
        assert_eq!(s.take(&t, 2_001), Err(TakeError::Unknown), "두 번째는 없다");
        assert!(s.is_empty());
    }

    #[test]
    fn expires_after_five_minutes_and_not_before() {
        let s = PreviewStore::new();
        let t = s.put("pc1", vec![1], 0).unwrap();
        assert!(s.take(&t, TTL_MS).is_ok(), "정확히 5분은 아직 유효");
        let t = s.put("pc1", vec![1], 0).unwrap();
        assert_eq!(s.take(&t, TTL_MS + 1), Err(TakeError::Expired));
        assert!(s.is_empty(), "만료된 보관분은 비워진다");
        let t = s.put("pc1", vec![1], 10_000).unwrap();
        assert_eq!(s.take(&t, 9_999), Err(TakeError::Expired), "시계가 거꾸로 가면 만료로 본다");
    }

    #[test]
    fn a_new_preview_invalidates_the_old_token() {
        let s = PreviewStore::new();
        let old = s.put("a", vec![1], 0).unwrap();
        let new = s.put("b", vec![2], 1).unwrap();
        assert_ne!(old, new);
        assert_eq!(s.take(&old, 2), Err(TakeError::Unknown), "별칭을 바꿔 다시 받으면 옛 토큰은 무효");
        assert_eq!(s.take(&new, 2).unwrap().bytes, vec![2]);
    }

    #[test]
    fn a_wrong_token_does_not_disturb_the_held_preview() {
        let s = PreviewStore::new();
        let t = s.put("pc1", vec![9], 0).unwrap();
        for bad in ["", "x", &"0".repeat(TOKEN_LEN), &t[..TOKEN_LEN - 1], &format!("{t}0")] {
            assert_eq!(s.take(bad, 1), Err(TakeError::Unknown), "{bad:?}");
        }
        assert_eq!(s.take(&t, 1).unwrap().bytes, vec![9], "틀린 시도가 보관분을 지우지 않는다");
        let t2 = s.put("pc1", vec![1], 0).unwrap();
        s.clear();
        assert_eq!(s.take(&t2, 1), Err(TakeError::Unknown));
    }
}
