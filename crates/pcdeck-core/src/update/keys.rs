//! 업데이트 서명 공개 키 (SPEC-R6 §4.2 2·5, §8) — 현재·다음 2개, 각각 65바이트 비압축 점(`04 ‖ X ‖ Y`, 빅 엔디언).
//!
//! - **실제 키**: 제품 소유자가 2026-12-09 `pcdeck-release keygen` 으로 다시 만든 키의 공개 값(2026-11-22 키 둘은 암호 분실로
//!   교체 — 그 키로 서명된 것은 이 빌드부터 받지 않는다. RELEASE-HOWTO 다 "두 키 모두 못 씀") — [`CURRENT`] = 이 PC(DPAPI+암호),
//!   [`NEXT`] = 외장하드(`--wrap portable`). 개인 키는 저장소 밖(§8). 교체 절차 = `docs/r6/RELEASE-HOWTO.md` 다.
//! - 시험 키([`TEST_PUBLIC_KEY`])는 cargo 기능 `test-keys` 에서만 있다. 운영 키링에는 기능 빌드에서도 섞이지 않는다 — 시험 키링은
//!   [`Keyring::for_test`] 로만 만들고, 그것을 받는 생성자도 같은 기능 뒤에 있다(`service.rs`). release 결과물에 시험 키 65바이트가
//!   없는지는 S1 바이너리 검사(`[M-7]`)와 금지 호출 검사의 표시 문자열(`PCDECK_TEST_KEYS_BUILD`)이 본다.
//! - 개인 키는 이 저장소에 없다(§8 — 저장소 밖 파일, DPAPI + 서명 암호). 저장소의 시험 개인 키는
//!   `tests/data/update_vectors/TEST-KEYS-NOT-FOR-RELEASE.txt` 하나뿐이고 "시험 전용·배포물에 없음" 표시가 있다.

use super::verify;

/// 공개 키 길이(비압축 점).
pub const PUBLIC_KEY_LEN: usize = 65;
/// 서명 길이(P1363 `r ‖ s`, 각 32바이트 빅 엔디언 — DER 아님).
pub const SIGNATURE_LEN: usize = 64;

/// 공개 키 한 개.
pub type PublicKey = [u8; PUBLIC_KEY_LEN];

/// 현재 키 — 2026-12-09 `pcdeck-release keygen`(이 PC, `docs/r6/RELEASE-HOWTO.md` 가)으로 만든 키의 공개 값(`.pub` 16진 130자를
/// `Some([0x04, …])` 65바이트로 옮긴 것). `None` 으로 두면 이 자리는 키링에서 빠진다(둘 다 `None` 이면 모든 서명 거부). 단위 시험
/// `production_key_constants_shape` 가 모양(65바이트·`04` 시작·곡선 위 점·시험 키 아님·현재 ≠ 다음)을 본다.
pub const CURRENT: Option<PublicKey> = Some([
    0x04, 0xb9, 0x72, 0x97, 0xa3, 0xf7, 0x9f, 0x78, 0xb2, 0x95, 0xdf, 0x7e, 0x7b, 0x4b, 0x1e, 0x83, 0x23, 0x17, 0x3d, 0xe2, 0x9f, 0x20,
    0xd8, 0xa5, 0x98, 0xb8, 0xb8, 0xdd, 0x49, 0xe5, 0x18, 0xdf, 0xf0, 0xaf, 0xd0, 0x49, 0x3e, 0xa8, 0xe6, 0x12, 0xd6, 0x5d, 0xc8, 0x03,
    0x8c, 0x43, 0x1b, 0xc4, 0x17, 0x01, 0x2f, 0x5a, 0xc6, 0x5e, 0xa1, 0x23, 0xeb, 0x6b, 0xdf, 0x2b, 0xc6, 0x9e, 0x77, 0xd6, 0xab,
]);
/// 다음 키 — 2026-12-09 키. 현재 키와 다른 매체(외장하드, 제품 결정 2026-11-20)에 둔 키의 공개 값(`RELEASE-HOWTO.md` 나). `None` 으로
/// 두면 이 자리는 키링에서 빠진다.
pub const NEXT: Option<PublicKey> = Some([
    0x04, 0x16, 0xdd, 0xf0, 0x8b, 0xe2, 0x40, 0xe7, 0x15, 0x37, 0xbe, 0xea, 0x9f, 0x15, 0x16, 0x5e, 0x57, 0x0a, 0x51, 0xc7, 0xe2, 0xc9,
    0x06, 0x6f, 0x16, 0x80, 0xb2, 0xc5, 0xf8, 0x89, 0x3d, 0x3f, 0x51, 0xb8, 0xa6, 0xfb, 0xe1, 0xd4, 0x6a, 0x56, 0x41, 0x98, 0x8e, 0xa9,
    0x4c, 0xe1, 0x6f, 0x70, 0x82, 0x72, 0xad, 0xe8, 0x4e, 0x49, 0x02, 0xbe, 0x0f, 0x97, 0xbe, 0xb0, 0x85, 0xd3, 0xa6, 0xee, 0x28,
]);

/// 시험 전용 공개 키 — **배포물에 없음**(cargo 기능 `test-keys` 에서만). 짝 개인 키 = `tests/data/update_vectors/
/// TEST-KEYS-NOT-FOR-RELEASE.txt` 의 `test_d`. 시험 벡터 3개(§4.2 6)가 이 키로 서명돼 있다.
#[cfg(feature = "test-keys")]
pub const TEST_PUBLIC_KEY: PublicKey = [
    0x04, 0xde, 0x9c, 0xd0, 0xd3, 0x1f, 0xfe, 0x9b, 0x5c, 0x33, 0xf1, 0xa7, 0xf1, 0x42, 0xd6, 0xc5, 0x06, 0xda, 0xea, 0x85, 0x87, 0xc8,
    0xfc, 0xff, 0x46, 0x73, 0x33, 0x63, 0x9e, 0x75, 0xa0, 0xe8, 0x79, 0x06, 0x32, 0x69, 0x10, 0x1b, 0xc2, 0x27, 0xa9, 0x81, 0x47, 0x5e,
    0x17, 0x5d, 0x34, 0x8b, 0x5d, 0xa7, 0x9f, 0x37, 0x53, 0x1c, 0xdd, 0x3b, 0x48, 0x51, 0xb9, 0x7a, 0x79, 0xaa, 0x65, 0x95, 0xf7,
];

/// 검증에 쓰는 키 묶음(최대 2개 — 현재·다음).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keyring {
    keys: Vec<PublicKey>,
}

impl Keyring {
    /// 운영 키링 = [`CURRENT`]·[`NEXT`] 중 있는 것. 지금은 둘 다 있다(둘 중 하나로 맞으면 통과). 둘 다 `None` 이면 비어 모든 서명 거부.
    pub fn production() -> Keyring {
        Keyring { keys: [CURRENT, NEXT].into_iter().flatten().collect() }
    }

    /// 시험 키링(시험 기능 `test-keys` 에서만 — release 결과물에 없다).
    #[cfg(feature = "test-keys")]
    pub fn for_test(keys: &[PublicKey]) -> Keyring {
        Keyring { keys: keys.iter().take(2).copied().collect() }
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// 키 중 하나로 `message` 의 서명이 맞으면 참. 비어 있으면 늘 거짓(§4.2 — "빈 키면 모든 서명 거부"). CNG 호출 실패도 거짓.
    pub fn verify(&self, message: &[u8], signature: &[u8; SIGNATURE_LEN]) -> bool {
        self.keys.iter().any(|k| verify::p256(k, message, signature).unwrap_or(false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 시험 벡터 공개 키들(`tests/data/update_vectors/TEST-KEYS-NOT-FOR-RELEASE.txt` 의 `*_pub=` 줄) — 운영 상수에 들어가면 안 된다.
    fn test_vector_publics() -> Vec<String> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/update_vectors/TEST-KEYS-NOT-FOR-RELEASE.txt");
        let text = std::fs::read_to_string(path).expect("시험 키 파일");
        text.lines()
            .filter_map(|l| l.split_once('='))
            .filter(|(k, _)| k.trim().ends_with("_pub"))
            .map(|(_, v)| v.trim().to_ascii_lowercase())
            .collect()
    }

    #[test]
    fn production_key_constants_shape() {
        // 비었을 때와 찼을 때 모두 맞는 모양 검사(S7). 비었으면 그 자리는 키링에 없다(둘 다 비면 모든 서명 거부).
        // 곡선 위 점인지는 여기서 보지 않는다 — CNG 가져오기 거부도 `p256` 이 Ok(false) 라 구분이 안 된다. 그 확인은 값을 넣기 전
        // `pcdeck-release verify --pub <16진>`(곡선 밖 점이면 사용 오류)과 넣은 뒤 `pcdeck-release sign` 의 "앱에 들어간 키" 대조가 한다.
        let set: Vec<PublicKey> = [CURRENT, NEXT].into_iter().flatten().collect();
        let k = Keyring::production();
        assert_eq!(k.len(), set.len());
        let test_pubs = test_vector_publics();
        assert!(test_pubs.len() >= 2, "시험 키 파일 읽기");
        for key in &set {
            assert_eq!(key.len(), PUBLIC_KEY_LEN);
            assert_eq!(key[0], 0x04, "비압축 점");
            assert!(verify::public_blob(key).is_some());
            assert!(key[1..].iter().any(|&b| b != 0), "빈 자리(0) 그대로");
            let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
            assert!(!test_pubs.contains(&hex), "시험 키가 운영 상수에 들어갔다");
        }
        if let (Some(c), Some(n)) = (CURRENT, NEXT) {
            assert_ne!(c, n, "현재·다음은 서로 다른 키");
        }
        if set.is_empty() {
            assert!(k.is_empty());
            assert!(!k.verify(b"pcdeck-update-v1\n{}", &[0u8; SIGNATURE_LEN]), "빈 키링 = 모든 서명 거부");
        }
    }
}
