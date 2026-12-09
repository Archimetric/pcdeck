//! 클라우드 온라인 전용 (R3-T2, MASTERPLAN-R3 D-11 · 03 F-03.13~15 · IF-05).
//!
//! 하는 일 네 가지 — **동기화 루트 열거**(SyncRootManager 레지스트리 읽기 → `cloud_roots`), **신뢰 판정**(OneDrive 개인
//! 계정만 `verified`), **온라인 전용 미리보기·적용·재측정**(파일 속성만 — 삭제·이동 0), **기록**(`cloud_actions`·
//! `cloud_event`).
//!
//! | 모듈 | 내용 | OS 호출 |
//! |---|---|---|
//! | [`registry`] | SyncRootManager 키 읽기 + 현재 사용자 SID 문자열 | 레지스트리 읽기, 토큰 조회 |
//! | [`roots`] | 동기화 루트 ID 해석 → 제공자·표시 이름·실행 파일 → `cloud_roots` 반영(`visible`), `ENUM_FAILED` | 없음(원천 주입) |
//! | [`trust`] | OneDrive 개인 = `verified`, 그 밖 `experimental` | 없음 |
//! | [`fs`] | 속성 계층 주입점(`CloudFs`)·동기화 앱 실행 여부(`ClientProbe`) + 실제 구현 | 열거·속성 읽기, 프로세스 목록 |
//! | [`online_only`] | preview / apply / verify + 속성 쓰기 **유일 위치** | 속성 쓰기 1곳 |
//! | [`record`] | `cloud_actions` 행·`cloud_event`·`capability_probe`·재측정 예약 조회 | 없음(DB) |
//!
//! 지키는 것(MASTERPLAN-R3 §0·D-11, IF-05 계약상 보장):
//! - 등록된 루트 **밖**의 경로에는 어떤 속성도 쓰지 않는다. 루트 안에서도 파일을 지우거나 옮기지 않는다.
//! - "항상 유지"(`PINNED`) 파일은 건너뛴다. 폴더에는 쓰지 않는다(파일 단위만 — S-3 미시험).
//! - 데이터를 읽지 않는다 — 속성 읽기 권한 + 재분석 지점 자신 열기로만(S-4: 읽기 시도만으로 `UNPINNED` 가 지워진다).
//! - 효과는 `AllocationSize` 를 **다시 재서만** 말한다(`verify`, S-3 발견 2).
//! - 자리표시자 노출 모드는 T0 의 [`crate::storage::fsops::placeholder`] 를 쓴다(작업 함수가 스스로 켜고, 끝나면 그
//!   스레드 모드를 되돌린다).
//!
//! 이 모듈이 하지 않는 것(T4): IF-09 명령 해석, 미리보기 토큰(1회용·10분), F-03.18 단일 잠금, 느린 큐 예약 연결.

pub mod fs;
pub mod online_only;
pub mod record;
pub mod registry;
pub mod roots;
pub mod trust;

/// T0 이 `storage/fsops/` 에 둔 자리표시자 노출 모드(계획서 D-1 의 `cloud/placeholder.rs` 자리) — 옮기지 않고 다시 내보낸다.
pub use crate::storage::fsops::placeholder;

use crate::storage::fsops::FsError;
use std::fmt;

/// 클라우드 동작의 오류. [`CloudError::code`] 가 IF-05·IF-09 의 오류 코드 글자다(T4 가 응답으로 옮긴다).
/// 메시지에 경로·파일 이름을 넣지 않는다(§0 텔레메트리).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloudError {
    /// SyncRootManager 를 읽지 못했다(IF-05 `ENUM_FAILED` — 클라우드 화면을 숨긴다). 값 = Win32 오류 번호.
    EnumFailed(i64),
    /// 루트 id 가 없거나 지금 감지되지 않는다(`visible=0`).
    RootNotFound,
    /// 경로가 그 루트 안이 아니다(또는 이름 대리 재분석 지점이라 루트 밖을 가리킬 수 있다).
    NotUnderRoot,
    /// 경로 모양이 OS 에 넘길 수 없는 꼴(상대·UNC·`..`·대체 스트림 등) 또는 폴더가 아님.
    InvalidPath(&'static str),
    /// 동기화 앱이 실행 중이 아니다(D-11 — 꺼진 동안은 공간이 줄지 않는다, S-4).
    ClientNotRunning,
    /// 실험적 클라이언트인데 두 번째 확인(`confirm_experimental:true`)이 없다(F-03.15).
    ExperimentalNotConfirmed,
    /// 자리표시자 노출 모드를 스레드·프로세스 어느 쪽으로도 켜지 못했다(§5 — 카드는 표시만).
    PlaceholderUnavailable,
    /// 그 `cloud_actions` 행이 없다.
    ActionNotFound,
    /// 취소됨(호출자의 취소 확인이 참).
    Cancelled,
    /// 파일 시스템 오류(대상 폴더 열기 등).
    Fs(FsError),
    /// DB 오류(문구만).
    Db(String),
}

impl CloudError {
    /// IF-05·IF-09 오류 코드. `CLIENT_NOT_RUNNING` 은 MASTERPLAN-R3 D-15 의 03 정정 목록 추가분이다.
    pub fn code(&self) -> &'static str {
        match self {
            CloudError::EnumFailed(_) => "ENUM_FAILED",
            CloudError::RootNotFound => "ROOT_NOT_FOUND",
            CloudError::NotUnderRoot => "NOT_UNDER_ROOT",
            CloudError::InvalidPath(_) | CloudError::ExperimentalNotConfirmed | CloudError::ActionNotFound => {
                "INVALID_REQUEST"
            }
            CloudError::ClientNotRunning => "CLIENT_NOT_RUNNING",
            CloudError::Fs(e) if e.is_access_denied() => "ACCESS_DENIED",
            CloudError::Cancelled => "CANCELLED",
            CloudError::PlaceholderUnavailable | CloudError::Fs(_) | CloudError::Db(_) => "INTERNAL",
        }
    }
}

impl fmt::Display for CloudError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CloudError::EnumFailed(code) => write!(f, "could not read the sync root list (error {code})"),
            CloudError::RootNotFound => f.write_str("sync root not found"),
            CloudError::NotUnderRoot => f.write_str("path is not inside a sync root"),
            CloudError::InvalidPath(why) => write!(f, "path refused ({why})"),
            CloudError::ClientNotRunning => f.write_str("sync app is not running"),
            CloudError::ExperimentalNotConfirmed => f.write_str("experimental client not confirmed"),
            CloudError::PlaceholderUnavailable => f.write_str("could not turn on placeholder exposure mode"),
            CloudError::ActionNotFound => f.write_str("record not found"),
            CloudError::Cancelled => f.write_str("cancelled"),
            CloudError::Fs(e) => write!(f, "{e}"),
            CloudError::Db(e) => write!(f, "DB error: {e}"),
        }
    }
}

impl std::error::Error for CloudError {}

impl From<rusqlite::Error> for CloudError {
    fn from(e: rusqlite::Error) -> Self {
        CloudError::Db(e.to_string())
    }
}

/// 사용자에게 보여 줄 문구(D-11) — 원본 = 문구 표 `resp_storage.rs`(`cloud.*`). 여기는 그 한국어(시험·03 대조 호환), 응답은 표 줄로 두 언어를 싣는다.
pub mod text {
    use crate::i18n::table::resp_storage as rs;

    /// 실험적 클라이언트·모든 미리보기에 붙는 안내(IF-05 계약 ③, U-27).
    pub const CHANGING_FILES_MAY_STAY: &str = rs::CLOUD_CHANGING.ko;
    /// `CLIENT_NOT_RUNNING`(D-11, S-4).
    pub const CLIENT_NOT_RUNNING: &str = rs::CLOUD_CLIENT_NOT_RUNNING.ko;
    /// 재측정 결과 0(F-03.14).
    pub const NO_EFFECT: &str = rs::CLOUD_NO_EFFECT.ko;
}
