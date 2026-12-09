//! 설치기에 담긴 앱 파일(빌드 때 `include_bytes!` — build.rs 머리말 §2). 풀 때 함께 담긴 SHA-256 으로 대조한다(SPEC-R6 §2.6).
//!
//! 담긴 파일이 없는 개발 빌드는 [`verified`] 가 표식 문자열 `PCDECK_SETUP_NO_PAYLOAD` 로 거부한다 — 그 문자열은 그 빌드에만
//! 들어가고(`build_release.py --setup` 이 배포 설치기에 이 표식이 없음을 확인한다), 담긴 빌드에는 코드째 없다.

/// 담긴 파일 하나.
#[derive(Clone, Copy, Debug)]
pub struct Embedded {
    pub name: &'static str,
    pub bytes: &'static [u8],
    pub sha256: &'static str,
}

#[cfg(pcdeck_setup_payload)]
const PAYLOAD: [Embedded; 2] = [
    Embedded {
        name: crate::target::APP_EXE,
        bytes: include_bytes!(env!("PCDECK_SETUP_APP_PATH")),
        sha256: env!("PCDECK_SETUP_APP_HASH"),
    },
    Embedded {
        name: crate::target::HOOK_EXE,
        bytes: include_bytes!(env!("PCDECK_SETUP_HOOK_PATH")),
        sha256: env!("PCDECK_SETUP_HOOK_HASH"),
    },
];

/// 실행 때 다시 대조(빌드 때도 build.rs 가 대조했다 — 담긴 바이트가 바뀌지 않았는지 한 번 더).
#[cfg(pcdeck_setup_payload)]
pub fn verified() -> Result<[Embedded; 2], &'static str> {
    for e in &PAYLOAD {
        if crate::sha256::hex_of(e.bytes) != e.sha256 {
            return Err("payload_hash_mismatch");
        }
    }
    Ok(PAYLOAD)
}

/// 담긴 파일 없는 개발 빌드 — 설치·업데이트를 거부한다(표식은 기록 줄에 실린다).
#[cfg(not(pcdeck_setup_payload))]
pub fn verified() -> Result<[Embedded; 2], &'static str> {
    Err("PCDECK_SETUP_NO_PAYLOAD")
}
