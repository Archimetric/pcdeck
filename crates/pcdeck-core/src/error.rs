//! 공통 에러 코드 (03 §5.1) — 기기 간 메시지·화면↔코어 명령(IF-09) 공용.
//!
//! 코드 문자열·뜻·사용자 문구·재시도 규칙은 03 §5.1 표를 그대로 옮겼다. 시험
//! (`tests/doc_contract.rs`)이 03 원문 표의 코드 목록과 `ErrorCode::ALL` 을 대조한다.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    AuthFailed,
    UnknownDevice,
    Revoked,
    Replay,
    ClockSkew,
    PermissionDenied,
    Busy,
    UnsupportedVersion,
    UnsupportedType,
    InvalidRequest,
    AddressNotAllowed,
    RateLimited,
    LocalRefused,
    Timeout,
    Internal,
    NotAllowedByPeer,
    PreviewExpired,
    ElevationRequired,
    // ---- R3 추가(MASTERPLAN-R3 D-10·D-15 — 03 §5.1 반영됨) ----
    /// 격리 항목이 있는데 보관함이 없다·금지 위치·분리
    QuarantineRootRequired,
    /// 보관함 드라이브가 분리되어 있다(F-03.20)
    VolumeDetached,
    /// 동기화 앱이 꺼져 있다(D-11, S-4)
    ClientNotRunning,
    /// 경로가 그 클라우드 루트 안이 아니다(IF-05)
    NotUnderRoot,
    /// 클라우드 루트가 없거나 지금 감지되지 않는다(IF-05)
    RootNotFound,
    // ---- v1.2 추가(03 §5.1 `[v1.2]` 행 — R9-T1 이 옮김) ----
    /// 위험 항목에 유효한 경고 확인 토큰이 없다(F-00.17)
    RiskNotConfirmed,
    /// 권한 확인 창에서 [아니요](F-25.6)
    ElevationDeclined,
    /// 도우미가 요청을 거부(F-25.3·25.4)
    HelperRejected,
    /// 도우미 파일이 없거나 해시가 다름·시작 실패(F-25.9)
    HelperUnavailable,
    /// 코어와 도우미의 카탈로그 버전이 다름(F-25.12)
    CatalogMismatch,
    /// 동작은 끝났는데 다시 읽은 값이 그대로(F-24.9) — 결과 코드로만 쓴다
    NotApplied,
    /// 이 PC 에서 무시되거나 맞지 않는 항목(F-24.12·F-29.2)
    UnsupportedHere,
    /// 보호 목록 대상·pcdeck 자신(F-24.13)
    ProtectedTarget,
    // ---- R12-T1b 추가(SPEC-R12 불변식 8 · M-10 — 03 §5.1 `[R12-T1b]` 행) ----
    /// 도구 동작·열거가 화면 응답 제한(열거 10초·동작 30초) 안에 끝나지 않음 — 동작은 멈추지 않고 끝까지 기다려 기록을 확정한다
    ToolsTimeout,
    // ---- R12-T3 추가(SPEC-R12 §1 D-2·D-3 — 03 §5.1 `[R12-T3]` 행) ----
    /// 제거하려는 스토어 앱이 실행 중 — 제거하지 않았다(D-2, 프로세스 강제 종료 없음)
    AppRunning,
    /// Windows 가 스토어 앱 제거를 거부(D-3) — 오류 번호(HRESULT)를 함께 돌려주고 "제거할 수 없음" 으로 기록한다
    AppRemoveFailed,
}

/// 재시도 규칙 (03 §5.1 "재시도" 열).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retry {
    Never,
    Allowed,
    AfterClockFix,
    AfterUpdate,
    AfterNewPreview,
}

impl ErrorCode {
    pub const ALL: [ErrorCode; 34] = [
        ErrorCode::AuthFailed,
        ErrorCode::UnknownDevice,
        ErrorCode::Revoked,
        ErrorCode::Replay,
        ErrorCode::ClockSkew,
        ErrorCode::PermissionDenied,
        ErrorCode::Busy,
        ErrorCode::UnsupportedVersion,
        ErrorCode::UnsupportedType,
        ErrorCode::InvalidRequest,
        ErrorCode::AddressNotAllowed,
        ErrorCode::RateLimited,
        ErrorCode::LocalRefused,
        ErrorCode::Timeout,
        ErrorCode::Internal,
        ErrorCode::NotAllowedByPeer,
        ErrorCode::PreviewExpired,
        ErrorCode::ElevationRequired,
        // R3 추가(MASTERPLAN-R3 D-10·D-15) — 03 §5.1 표에 반영됨(2026-11-12 CTO)
        ErrorCode::QuarantineRootRequired,
        ErrorCode::VolumeDetached,
        ErrorCode::ClientNotRunning,
        ErrorCode::NotUnderRoot,
        ErrorCode::RootNotFound,
        // v1.2 추가 — 03 §5.1 `[v1.2]` 행(R9-T1)
        ErrorCode::RiskNotConfirmed,
        ErrorCode::ElevationDeclined,
        ErrorCode::HelperRejected,
        ErrorCode::HelperUnavailable,
        ErrorCode::CatalogMismatch,
        ErrorCode::NotApplied,
        ErrorCode::UnsupportedHere,
        ErrorCode::ProtectedTarget,
        // R12-T1b — 03 §5.1 `[R12-T1b]` 행
        ErrorCode::ToolsTimeout,
        // R12-T3 — 03 §5.1 `[R12-T3]` 행
        ErrorCode::AppRunning,
        ErrorCode::AppRemoveFailed,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorCode::AuthFailed => "AUTH_FAILED",
            ErrorCode::UnknownDevice => "UNKNOWN_DEVICE",
            ErrorCode::Revoked => "REVOKED",
            ErrorCode::Replay => "REPLAY",
            ErrorCode::ClockSkew => "CLOCK_SKEW",
            ErrorCode::PermissionDenied => "PERMISSION_DENIED",
            ErrorCode::Busy => "BUSY",
            ErrorCode::UnsupportedVersion => "UNSUPPORTED_VERSION",
            ErrorCode::UnsupportedType => "UNSUPPORTED_TYPE",
            ErrorCode::InvalidRequest => "INVALID_REQUEST",
            ErrorCode::AddressNotAllowed => "ADDRESS_NOT_ALLOWED",
            ErrorCode::RateLimited => "RATE_LIMITED",
            ErrorCode::LocalRefused => "LOCAL_REFUSED",
            ErrorCode::Timeout => "TIMEOUT",
            ErrorCode::Internal => "INTERNAL",
            ErrorCode::NotAllowedByPeer => "NOT_ALLOWED_BY_PEER",
            ErrorCode::PreviewExpired => "PREVIEW_EXPIRED",
            ErrorCode::ElevationRequired => "ELEVATION_REQUIRED",
            ErrorCode::QuarantineRootRequired => "QUARANTINE_ROOT_REQUIRED",
            ErrorCode::VolumeDetached => "VOLUME_DETACHED",
            ErrorCode::ClientNotRunning => "CLIENT_NOT_RUNNING",
            ErrorCode::NotUnderRoot => "NOT_UNDER_ROOT",
            ErrorCode::RootNotFound => "ROOT_NOT_FOUND",
            ErrorCode::RiskNotConfirmed => "RISK_NOT_CONFIRMED",
            ErrorCode::ElevationDeclined => "ELEVATION_DECLINED",
            ErrorCode::HelperRejected => "HELPER_REJECTED",
            ErrorCode::HelperUnavailable => "HELPER_UNAVAILABLE",
            ErrorCode::CatalogMismatch => "CATALOG_MISMATCH",
            ErrorCode::NotApplied => "NOT_APPLIED",
            ErrorCode::UnsupportedHere => "UNSUPPORTED_HERE",
            ErrorCode::ProtectedTarget => "PROTECTED_TARGET",
            ErrorCode::ToolsTimeout => "TOOLS_TIMEOUT",
            ErrorCode::AppRunning => "APP_RUNNING",
            ErrorCode::AppRemoveFailed => "APP_REMOVE_FAILED",
        }
    }

    pub fn parse(s: &str) -> Option<ErrorCode> {
        ErrorCode::ALL.into_iter().find(|c| c.as_str() == s)
    }

    /// 사용자에게 보이는 말(요지). 03 이 "조용히 거부·기록만" 이라고 한 코드는 받는 쪽에서
    /// 화면에 띄우지 않는다 — 그 경우에도 개발 기록용 문구를 돌려준다.
    pub fn message_ko(&self) -> &'static str {
        // 문구 원본 = 문구 표 `errors.rs`(03 §5.1 의 한국어 열과 글자까지 같다 — `tests/doc_contract.rs`·`tests/i18n_table.rs`).
        crate::i18n::text(&crate::i18n::error_key(*self), crate::i18n::Lang::Ko).unwrap_or(self.as_str())
    }

    pub fn retry(&self) -> Retry {
        match self {
            ErrorCode::ClockSkew => Retry::AfterClockFix,
            ErrorCode::UnsupportedVersion | ErrorCode::UnsupportedType => Retry::AfterUpdate,
            // 도구 시간 제한: 그 동작은 아직 돈다 — 같은 요청을 다시 보내지 말고 목록을 다시 받아 실제 상태를 본다(M-10)
            ErrorCode::PreviewExpired | ErrorCode::ToolsTimeout => Retry::AfterNewPreview,
            ErrorCode::Busy | ErrorCode::RateLimited | ErrorCode::Timeout | ErrorCode::Internal => {
                Retry::Allowed
            }
            _ => Retry::Never,
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 화면·기기로 돌려보내는 오류 = 코드 + 한국어 문구(+ 있으면 언어마다 푸는 문구). 문구에 경로·시크릿을 넣지 않는다(F-00.8).
///
/// `text` 가 있으면 IF-09 오류 응답의 `message` 는 그 문구를 응답 언어로 푼 것이고, `message_ko` 는 같은 문구의 한국어다(SPEC-R13 D-2 —
/// [`CoreError::localized`]). 없으면 예전 규칙(한국어 = `message_ko`, 영어 = 그 코드의 기본 영어 문구). T-B4 가 구체 문구를 모두
/// `localized` 로 옮기면 `message_ko` 칸을 뺀다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreError {
    pub code: ErrorCode,
    pub message_ko: String,
    pub text: Option<crate::i18n::Msg>,
}

impl CoreError {
    /// 코드의 기본 문구로 만든다.
    pub fn new(code: ErrorCode) -> Self {
        CoreError {
            code,
            message_ko: code.message_ko().to_owned(),
            text: None,
        }
    }

    /// 문구를 구체적으로 바꾼다(예: 어느 필드가 틀렸는지). 경로·값을 넣지 말 것. 영어 응답에는 그 코드의 기본 영어 문구가 간다 —
    /// 화면에 보이는 문구면 [`CoreError::localized`] 를 쓴다.
    pub fn with_message(code: ErrorCode, message_ko: impl Into<String>) -> Self {
        CoreError {
            code,
            message_ko: message_ko.into(),
            text: None,
        }
    }

    /// 문구 표의 문구로 만든다(D-2) — 응답 `message` 는 응답 언어로, `message_ko` 는 같은 문구의 한국어.
    pub fn localized(code: ErrorCode, text: crate::i18n::Msg) -> Self {
        CoreError {
            code,
            message_ko: text.render(crate::i18n::Lang::Ko),
            text: Some(text),
        }
    }

    pub fn invalid(message_ko: impl Into<String>) -> Self {
        CoreError::with_message(ErrorCode::InvalidRequest, message_ko)
    }

    /// 문구 표 키(자리 표시자 없음)로 만든다 — [`CoreError::localized`] 의 짧은 꼴.
    pub fn text(code: ErrorCode, key: &'static str) -> Self {
        CoreError::localized(code, crate::i18n::Msg::new(key))
    }

    /// `INVALID_REQUEST` + 문구 표 키.
    pub fn invalid_text(key: &'static str) -> Self {
        CoreError::text(ErrorCode::InvalidRequest, key)
    }

    /// `INVALID_REQUEST` + 문구 표 키 + 자리 표시자.
    pub fn invalid_msg(text: crate::i18n::Msg) -> Self {
        CoreError::localized(ErrorCode::InvalidRequest, text)
    }

    /// 응답 언어의 사람용 문구(IF-09 `message`).
    pub fn message(&self, lang: crate::i18n::Lang) -> String {
        match (&self.text, lang) {
            (Some(t), l) => t.render(l),
            (None, crate::i18n::Lang::Ko) => self.message_ko.clone(),
            (None, crate::i18n::Lang::En) => crate::i18n::error_message(self.code, crate::i18n::Lang::En).to_owned(),
        }
    }
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message_ko)
    }
}

impl std::error::Error for CoreError {}
