//! pcdeck 업데이트 서명 도구 (R-008 · R6 조각 S7 · SPEC-R6 §4.2·§8 `[M-12]` `[R-17]`) — **개발 전용, 배포물에 없다.**
//!
//! | 모듈 | 내용 |
//! |---|---|
//! | [`ecdsa`] | CNG ECDSA P-256 — 키 쌍 만들기·개인 블롭 내보내기·서명(P1363 `r ‖ s` 64바이트) |
//! | [`wrap`] | 개인 블롭 감싸기 — DPAPI(현재 사용자) + 암호를 추가 엔트로피로 / 휴대용(PBKDF2-SHA256 + AES-256-GCM) |
//! | [`keyfile`] | 키 파일(`KEY=value` 줄) 쓰기(새 파일·보호된 DACL — 소유자·SYSTEM·Administrators)·읽기·ACL 확인 |
//! | [`console`] | 콘솔 암호 입력(에코 끔, 파이프 거부)·확인 질문. 시험 기능 `test-pass` 에서만 환경 변수 |
//! | [`place`] | 출력 위치 판정 — git 저장소 안 거부·이동식(외장) 매체 판정 |
//! | [`payload`] | payload 원문(§4.2-3 필드·순서)·`notes_ko` 정리·`released_at`·배포처 URL 해석·바깥 `update.json` |
//! | [`check`] | 검증 — 앱 검증기(`pcdeck_core::update::manifest`)의 공개 함수를 같은 순서로 부른다 |
//! | [`hexkey`] | 공개 키 16진(65바이트 비압축 점) 읽기·쓰기 |
//! | [`cmd`] | 명령 `keygen`·`sign`·`verify`·`build-info` |
//!
//! 비밀 값(개인 키·암호·감싼 블롭)은 화면·로그·오류 문구에 싣지 않는다 — 오류에는 API 이름과 상태 번호만.

pub mod check;
pub mod cmd;
pub mod console;
pub mod ecdsa;
pub mod hexkey;
pub mod keyfile;
pub mod payload;
pub mod place;
pub mod wrap;

/// 시험 기능 빌드 표시 — `tools/publish_release.py` 가 서명에 쓰는 실행 파일 바이트에서 이 문자열을 찾는다(있으면 거부).
#[cfg(feature = "test-pass")]
pub const TEST_PASS_BUILD_MARKER: &str = "PCDECK_RELEASE_TEST_PASS_BUILD";

/// 이 빌드가 시험 기능(`test-pass`) 빌드인가.
pub const fn is_test_build() -> bool {
    cfg!(feature = "test-pass")
}

/// 도구 오류 — 사용자에게 보이는 한 줄(비밀 값 없음)과 종료 코드.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fail {
    pub code: i32,
    pub message: String,
}

/// 종료 코드: 사용 오류(인자·입력 파일 모양).
pub const EXIT_USAGE: i32 = 2;
/// 종료 코드: 거부(위치·키 짝·검증 실패·암호 틀림).
pub const EXIT_REFUSED: i32 = 1;
/// 종료 코드: OS·CNG 호출 실패.
pub const EXIT_OS: i32 = 3;

impl Fail {
    pub fn usage(message: impl Into<String>) -> Fail {
        Fail { code: EXIT_USAGE, message: message.into() }
    }
    pub fn refused(message: impl Into<String>) -> Fail {
        Fail { code: EXIT_REFUSED, message: message.into() }
    }
    pub fn os(message: impl Into<String>) -> Fail {
        Fail { code: EXIT_OS, message: message.into() }
    }
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Fail {}
