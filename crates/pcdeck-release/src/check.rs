//! 검증 — **앱 검증기의 공개 함수를 앱과 같은 순서로** 부른다(`pcdeck_core::update::manifest::verify` 와 같은 단계):
//! 바깥 JSON·base64·서명 길이(`unwrap_outer`) → 서명(`verify::p256`, 주어진 공개 키 중 하나) → payload 모양(`parse_payload`).
//! 다른 점은 키링뿐이다 — 앱 키링(`keys::CURRENT`·`NEXT` 상수)은 상수가 비어 있거나 시험 키만 받으므로, 이 도구는 사람이 넘긴 공개 키로
//! 같은 CNG 검증을 한다. 시험(`tests/roundtrip.rs`)은 앱 함수 `manifest::verify` + 시험 키링으로도 같은 결과를 확인한다.

use crate::Fail;
use pcdeck_core::update::keys::PublicKey;
use pcdeck_core::update::manifest::{self, Offer};
use pcdeck_core::update::source::Source;
use pcdeck_core::update::verify;

/// 검증 결과 — 통과한 목록과 맞은 공개 키의 순번.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    pub offer: Offer,
    pub key_index: usize,
}

/// `update.json` 바이트 검증. 실패 문구에는 단계 이름(앱의 진단 식별자)만 — 사용자 사유는 앱과 같이 `SIGNATURE_INVALID`.
pub fn verify_list(body: &[u8], keys: &[PublicKey], source: &Source) -> Result<Verified, Fail> {
    if keys.is_empty() {
        return Err(Fail::usage("공개 키가 없습니다(--pub)"));
    }
    let (payload, sig) =
        manifest::unwrap_outer(body).map_err(|r| Fail::refused(format!("SIGNATURE_INVALID — 바깥 형식 거부({})", r.detail)))?;
    let message = manifest::signed_message(&payload);
    let key_index = keys
        .iter()
        .position(|k| verify::p256(k, &message, &sig).unwrap_or(false))
        .ok_or_else(|| Fail::refused("SIGNATURE_INVALID — 주어진 공개 키 어느 것으로도 서명이 맞지 않습니다"))?;
    let offer = manifest::parse_payload(&payload, source)
        .map_err(|r| Fail::refused(format!("SIGNATURE_INVALID — 서명은 맞지만 payload 모양 거부({})", r.detail)))?;
    Ok(Verified { offer, key_index })
}

/// 앱에 들어간 공개 키 상수(`keys::CURRENT`·`NEXT`) 중 있는 것.
pub fn production_keys() -> Vec<PublicKey> {
    [pcdeck_core::update::keys::CURRENT, pcdeck_core::update::keys::NEXT].into_iter().flatten().collect()
}
