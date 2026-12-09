//! 업데이트 상태·거부 사유·사용자 문구 (SPEC-R6 §4.3·§4.5, 03 IF-07).
//!
//! 사유 코드(`event_log` `update_rejected` 의 `reason`)는 03 §4.5 의 6개뿐이다. 사용자에게는 [`Reason::text_ko`] 의 쉬운 말로 보인다
//! (03 IF-07 "사용자에게는 쉬운 말로 표시"). 같은 사유가 3번 이어지면 [`text::STREAK`] 안내(§4.3 `[R-8]` — 링크 글자만, 자동 열기 없음).
//! 연속 실패는 **막는 래치가 아니다** — 안내 문구만 바뀌고 주기 확인·[지금 확인]은 그대로 된다(차단 래치 탈출구 플레이북).

use super::version::Version;

/// 거부 사유(03 IF-07 표 그대로).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reason {
    HostMismatch,
    SignatureInvalid,
    Downgrade,
    HashMismatch,
    OsTooOld,
    Network,
}

impl Reason {
    pub const ALL: [Reason; 6] =
        [Reason::HostMismatch, Reason::SignatureInvalid, Reason::Downgrade, Reason::HashMismatch, Reason::OsTooOld, Reason::Network];

    /// `event_log` 값(03 §4.5).
    pub fn code(self) -> &'static str {
        match self {
            Reason::HostMismatch => "HOST_MISMATCH",
            Reason::SignatureInvalid => "SIGNATURE_INVALID",
            Reason::Downgrade => "DOWNGRADE",
            Reason::HashMismatch => "HASH_MISMATCH",
            Reason::OsTooOld => "OS_TOO_OLD",
            Reason::Network => "NETWORK",
        }
    }

    /// 사용자 문구(03 IF-07 사용자 문구 행).
    pub fn text_ko(self) -> &'static str {
        self.text().ko
    }

    /// 사용자 문구의 표 줄(`resp_update.rs`).
    pub fn text(self) -> crate::i18n::Text {
        use crate::i18n::table::resp_update as u;
        match self {
            Reason::HostMismatch => u::HOST_MISMATCH,
            Reason::SignatureInvalid => u::SIGNATURE_INVALID,
            Reason::Downgrade => u::DOWNGRADE,
            Reason::HashMismatch => u::HASH_MISMATCH,
            Reason::OsTooOld => u::OS_TOO_OLD,
            Reason::Network => u::NETWORK,
        }
    }
}

/// 상태 줄 문구(03 IF-07 `[R6]` 사용자 문구 행과 같은 글자 — 시험이 대조한다). 원본 = 문구 표 `resp_update.rs`, 여기는 그 한국어.
pub mod text {
    use crate::i18n::table::resp_update as u;

    pub const HOST_MISMATCH: &str = u::HOST_MISMATCH.ko;
    pub const SIGNATURE_INVALID: &str = u::SIGNATURE_INVALID.ko;
    pub const DOWNGRADE: &str = u::DOWNGRADE.ko;
    pub const HASH_MISMATCH: &str = u::HASH_MISMATCH.ko;
    pub const OS_TOO_OLD: &str = u::OS_TOO_OLD.ko;
    pub const NETWORK: &str = u::NETWORK.ko;
    /// 같은 사유 3번 연속(§4.3 `[R-8]`)
    pub const STREAK: &str = u::STREAK.ko;
    /// 설치 파일을 데이터 폴더에 쓰지 못함(거부 사유 아님 — `event_log` 에 남기지 않는다)
    pub const DISK: &str = u::DISK.ko;
    /// 업데이트 기록을 읽지 못함 — 롤백 방지 기억 없이 확인하지 않고 건너뜀(R6 S8-FIX2, 거부 사유 아님)
    pub const RECORD: &str = u::RECORD.ko;
}

/// 같은 사유 몇 번 연속이면 안내하는가.
pub const STREAK_NOTICE_AT: u32 = 3;

/// 상태(§4.5 `state`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Checking,
    Available,
    Downloading,
    Ready,
    Failed,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Idle => "idle",
            State::Checking => "checking",
            State::Available => "available",
            State::Downloading => "downloading",
            State::Ready => "ready",
            State::Failed => "failed",
        }
    }
}

/// 실패의 종류(화면 문구용).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Rejected(Reason),
    /// 디스크 쓰기 실패(거부 아님)
    Disk,
    /// 업데이트 기록(DB — 검증 통과 최고 버전)을 열지 못해 확인을 건너뜀(요청 0 — 거부 사유 아님, `event_log` 에 남기지 않는다)
    Record,
}

impl Problem {
    pub fn text_ko(self) -> &'static str {
        self.text().ko
    }

    /// 사용자 문구의 표 줄.
    pub fn text(self) -> crate::i18n::Text {
        use crate::i18n::table::resp_update as u;
        match self {
            Problem::Rejected(r) => r.text(),
            Problem::Disk => u::DISK,
            Problem::Record => u::RECORD,
        }
    }
}

/// `update.status` 응답 재료(§4.5). 화면은 `notes_ko` 를 `textContent` 로만 넣는다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateStatus {
    /// 설정 `update_check_enabled`
    pub enabled: bool,
    /// 배포처 상수가 있는 빌드인가(없으면 요청 0)
    pub source_set: bool,
    pub state: State,
    pub current: Version,
    pub offered: Option<Version>,
    pub notes_ko: Option<String>,
    /// 마지막으로 확인을 마친 시각(UTC ms)
    pub last_check_ms: Option<i64>,
    pub problem: Option<Problem>,
    /// 같은 사유 3번 연속이면 [`text::STREAK`]
    pub notice_ko: Option<&'static str>,
}

impl UpdateStatus {
    /// §4.5 `reason_ko`.
    pub fn reason_ko(&self) -> Option<&'static str> {
        self.problem.map(Problem::text_ko)
    }

    /// 사유 문구의 표 줄(응답 `reason` 을 지금 언어로).
    pub fn reason_text(&self) -> Option<crate::i18n::Text> {
        self.problem.map(Problem::text)
    }
}
