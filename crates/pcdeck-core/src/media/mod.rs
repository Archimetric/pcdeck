//! 음악 — Windows 미디어 세션(GSMTC) 읽기·누르기 (F-10.3, AC-64, SPEC-R7 S2). 화면(덱 음악 타일·막대 곡 제목 칩)은 앱이 그린다.
//!
//! | 파일 | 내용 |
//! |---|---|
//! | 이 파일 | 값 형식(스냅숏·재생 상태·조작·결과), 공급자 트레이트 [`MediaProvider`], 문구 |
//! | [`service`] | 전용 작업 스레드 + 앱이 쥐는 손잡이 [`MediaHandle`](스냅숏·조작 큐·연타 방지·변경 알림·종료) |
//! | [`gsmtc`] | 실제 공급자 — `GlobalSystemMediaTransportControlsSessionManager`(작업 스레드가 MTA 로 초기화해 소유) |
//! | [`text`] | 다른 프로그램이 준 글자 정규화(NFC·제어/방향 문자 제거·120자), 출처 이름 |
//! | [`handler`] | IF-09 `widgets.media.*` 처리(요청·응답 타입은 [`crate::ipc::widgets`]) |
//!
//! **바깥 통신 0**(F-10.3 ①·F-00.6): YouTube 계정·API·재생 목록에 접근하지 않는다. Windows 가 보여 주는 재생 세션을 읽고 누르는
//! 것뿐이다. [YouTube Music 열기]는 코어가 아무것도 실행하지 않고 고정 주소 [`YOUTUBE_MUSIC_URL`] 만 돌려준다 — 기본 브라우저를
//! 여는 것은 앱의 기존 링크 규칙이다.
//!
//! **곡 제목은 메모리에만**(F-10.3 ⑤): 제목·아티스트는 [`text::MediaText`] 로만 들고 다니며 `Debug` 에 글자 수만 나온다. 이 모듈은
//! DB·`event_log`·로그 파일에 아무것도 쓰지 않는다. 오류에는 HRESULT 숫자만 싣는다.

pub mod gsmtc;
pub mod handler;
pub mod service;
pub mod text;

pub use service::{MediaHandle, Queued, ServiceOptions, Waker};
pub use text::MediaText;

use std::fmt;

/// [YouTube Music 열기] 의 고정 주소(F-10.3 ④). 코어는 열지 않는다 — 앱이 기존 링크 규칙으로 기본 브라우저에 넘긴다.
pub const YOUTUBE_MUSIC_URL: &str = "https://music.youtube.com";

/// 문구(03 F-10.3 `[R7 S2]` 원문 — `tests/r7_doc_strings.rs` 가 대조). 원본 = 문구 표(`native_common.rs` 의 `MEDIA_*`·`resp_media.rs`),
/// 여기는 그 한국어(시험·앱 크레이트 호환 — 응답은 지금 언어로).
pub mod ui_text {
    use crate::i18n::table::{native_common as n, resp_media as m};

    /// 세션이 없을 때(F-10.3 ④·AC-64 원문)
    pub const NO_SESSION: &str = n::MEDIA_NO_SESSION.ko;
    /// 미디어 세션을 읽을 수 없을 때(세션 관리자를 얻지 못함)
    pub const UNAVAILABLE: &str = n::MEDIA_UNAVAILABLE.ko;
    pub const OPEN_YOUTUBE_MUSIC: &str = n::MEDIA_OPEN_YTM.ko;
    /// 접근성 이름
    pub const BTN_PREV: &str = n::MEDIA_PREV.ko;
    pub const BTN_PLAY: &str = n::MEDIA_PLAY.ko;
    pub const BTN_PAUSE: &str = n::MEDIA_PAUSE.ko;
    pub const BTN_NEXT: &str = n::MEDIA_NEXT.ko;
    /// 상태 글자
    pub const STATUS_PLAYING: &str = n::MEDIA_PLAYING.ko;
    pub const STATUS_PAUSED: &str = n::MEDIA_PAUSED.ko;
    /// 조작 결과
    pub const REFUSED: &str = m::REFUSED.ko;
    pub const NOT_AVAILABLE: &str = m::NOT_AVAILABLE.ko;
    pub const FAILED: &str = m::FAILED.ko;
}

/// 재생 상태(GSMTC `PlaybackStatus` 6값을 화면용 4값으로 — Playing=4·Paused=5 그대로, Stopped=3·Closed=0 → 멈춤,
/// Opened=1·Changing=2 → 모름. learn.microsoft.com `GlobalSystemMediaTransportControlsSessionPlaybackStatus` 대조).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PlaybackStatus {
    Playing,
    Paused,
    Stopped,
    #[default]
    Unknown,
}

impl PlaybackStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            PlaybackStatus::Playing => "playing",
            PlaybackStatus::Paused => "paused",
            PlaybackStatus::Stopped => "stopped",
            PlaybackStatus::Unknown => "unknown",
        }
    }

    /// 상태 글자("재생 중"/"일시정지", 한국어). 멈춤·모름은 글자 없음.
    pub fn label_ko(self) -> Option<&'static str> {
        self.label_text().map(|t| t.ko)
    }

    /// 상태 글자의 표 줄.
    pub fn label_text(self) -> Option<crate::i18n::Text> {
        use crate::i18n::table::native_common as n;
        match self {
            PlaybackStatus::Playing => Some(n::MEDIA_PLAYING),
            PlaybackStatus::Paused => Some(n::MEDIA_PAUSED),
            _ => None,
        }
    }
}

/// 조작 세 가지.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MediaAction {
    Prev,
    Toggle,
    Next,
}

impl MediaAction {
    pub const ALL: [MediaAction; 3] = [MediaAction::Prev, MediaAction::Toggle, MediaAction::Next];

    pub fn as_str(self) -> &'static str {
        match self {
            MediaAction::Prev => "prev",
            MediaAction::Toggle => "toggle",
            MediaAction::Next => "next",
        }
    }

    pub fn parse(s: &str) -> Option<MediaAction> {
        MediaAction::ALL.into_iter().find(|a| a.as_str() == s)
    }

    /// 버튼 접근성 이름. 재생/일시정지 버튼은 지금 재생 중이면 "일시정지", 아니면 "재생".
    pub fn button_name_ko(self, status: PlaybackStatus) -> &'static str {
        match self {
            MediaAction::Prev => ui_text::BTN_PREV,
            MediaAction::Next => ui_text::BTN_NEXT,
            MediaAction::Toggle if status == PlaybackStatus::Playing => ui_text::BTN_PAUSE,
            MediaAction::Toggle => ui_text::BTN_PLAY,
        }
    }
}

/// 지금 세션의 화면용 값. 메모리에만 있다. `Debug` 에 제목·아티스트 원문이 없다.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct MediaSnapshot {
    /// 세션 관리자를 얻었나(거짓 = 이 PC 에서 미디어 세션을 읽을 수 없음 — [`ui_text::UNAVAILABLE`])
    pub available: bool,
    /// 지금 세션(`GetCurrentSession` — Windows 가 고른 것)이 있나
    pub present: bool,
    /// 출처 이름([`text::source_label`])
    pub source_label: String,
    pub title: MediaText,
    pub artist: MediaText,
    pub status: PlaybackStatus,
    pub can_prev: bool,
    pub can_toggle: bool,
    pub can_next: bool,
    /// 재생 위치(밀리초) — `timeline_updated_unix_ms` 시점의 값. 재생 중이면 화면이 지난 시간을 더해 그린다
    pub position_ms: Option<u64>,
    /// 곡 길이(밀리초) — 알 때만(0 이면 None)
    pub duration_ms: Option<u64>,
    /// 위치를 잰 시각(UTC 유닉스 밀리초, GSMTC `LastUpdatedTime`)
    pub timeline_updated_unix_ms: Option<i64>,
    /// 시스템의 세션 수(`GetSessions`) — 여러 세션 고르기는 이번에 없음(SPEC §2.2)
    pub session_count: u32,
}

impl MediaSnapshot {
    /// 세션 없음(관리자를 얻었는지만 표시).
    pub fn none(available: bool) -> MediaSnapshot {
        MediaSnapshot { available, ..MediaSnapshot::default() }
    }

    /// 그 조작을 지금 쓸 수 있나.
    pub fn can(&self, a: MediaAction) -> bool {
        self.present
            && match a {
                MediaAction::Prev => self.can_prev,
                MediaAction::Toggle => self.can_toggle,
                MediaAction::Next => self.can_next,
            }
    }

    /// 화면에 그릴 곡 제목: 발표 모드면 [`crate::agenda::MASK`](제목이 있을 때), 아니면 정규화한 제목.
    pub fn display_title(&self, presentation: bool) -> &str {
        if presentation && !self.title.is_empty() { crate::agenda::MASK } else { self.title.as_str() }
    }

    /// 화면에 그릴 아티스트(발표 모드 가림 규칙은 제목과 같다 — 곡을 알아볼 수 있는 글자).
    pub fn display_artist(&self, presentation: bool) -> &str {
        if presentation && !self.artist.is_empty() { crate::agenda::MASK } else { self.artist.as_str() }
    }

    /// 화면을 다시 그려야 할 만큼 달라졌나. 재생 위치는 잰 시각이 갱신될 때마다 바뀌므로 **위치 점프**(재생 중 외삽과
    /// 3초 넘게 어긋남 = 넘기기·처음으로)만 변화로 친다 — 진행 막대는 화면이 시각으로 외삽한다.
    pub fn differs_for_ui(&self, newer: &MediaSnapshot) -> bool {
        let strip = |s: &MediaSnapshot| MediaSnapshot {
            position_ms: None,
            timeline_updated_unix_ms: None,
            ..s.clone()
        };
        if strip(self) != strip(newer) {
            return true;
        }
        match (self.position_ms, self.timeline_updated_unix_ms, newer.position_ms, newer.timeline_updated_unix_ms) {
            (Some(p0), Some(t0), Some(p1), Some(t1)) => {
                let elapsed = if self.status == PlaybackStatus::Playing { (t1 - t0).max(0) } else { 0 };
                let expect = i64::try_from(p0).unwrap_or(i64::MAX).saturating_add(elapsed);
                (i64::try_from(p1).unwrap_or(i64::MAX) - expect).abs() > 3000
            }
            (None, _, None, _) => false,
            _ => self.position_ms.is_some() != newer.position_ms.is_some(),
        }
    }
}

impl fmt::Debug for MediaSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MediaSnapshot")
            .field("available", &self.available)
            .field("present", &self.present)
            .field("source_label", &self.source_label)
            .field("title", &self.title)
            .field("artist", &self.artist)
            .field("status", &self.status)
            .field("can", &(self.can_prev, self.can_toggle, self.can_next))
            .field("position_ms", &self.position_ms)
            .field("duration_ms", &self.duration_ms)
            .field("session_count", &self.session_count)
            .finish()
    }
}

/// 조작 결과(SPEC §2.2 "성공/거부/세션 없음").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlResult {
    /// `Try…Async` 가 true
    Done,
    /// `Try…Async` 가 false — 음악 앱이 받지 않음
    Refused,
    /// 그 세션이 그 조작을 막아 둠(`Is…Enabled` 거짓) — 부르지 않았다
    NotAvailable,
    /// 지금 세션이 없다
    NoSession,
    /// 부르지 못했다·시간 초과(HRESULT)
    Failed(i32),
    /// 종료 중이라 실행하지 않았다
    Cancelled,
}

impl ControlResult {
    pub fn as_str(self) -> &'static str {
        match self {
            ControlResult::Done => "done",
            ControlResult::Refused => "refused",
            ControlResult::NotAvailable => "not_available",
            ControlResult::NoSession => "no_session",
            ControlResult::Failed(_) => "failed",
            ControlResult::Cancelled => "cancelled",
        }
    }

    /// 사용자 문구(성공·종료 중은 없음, 한국어).
    pub fn message_ko(self) -> Option<&'static str> {
        self.message_text().map(|t| t.ko)
    }

    /// 사용자 문구의 표 줄.
    pub fn message_text(self) -> Option<crate::i18n::Text> {
        use crate::i18n::table::{native_common as n, resp_media as m};
        match self {
            ControlResult::Done | ControlResult::Cancelled => None,
            ControlResult::Refused => Some(m::REFUSED),
            ControlResult::NotAvailable => Some(m::NOT_AVAILABLE),
            ControlResult::NoSession => Some(n::MEDIA_NO_SESSION),
            ControlResult::Failed(_) => Some(m::FAILED),
        }
    }
}

/// 끝난 조작 하나(가장 최근 것만 남는다 — [`MediaHandle::last_control`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlOutcome {
    /// [`MediaHandle::control`] 이 돌려준 번호
    pub ticket: u64,
    pub action: MediaAction,
    pub result: ControlResult,
}

/// 세션 공급자 — 실제 = [`gsmtc::GsmtcProvider`], 시험 = 가짜. **작업 스레드 안에서만** 만들어지고 쓰인다(그래서 `Send` 가
/// 필요 없다 — 실제 공급자의 COM 아파트는 그 스레드 것이다).
pub trait MediaProvider {
    /// 작업 스레드가 시작할 때 한 번. 공급자는 바뀐 것을 알면(이벤트) `waker.wake()` 를 부른다 — 어느 스레드에서 불러도 된다.
    fn attach(&mut self, waker: Waker);
    /// 지금 값을 읽는다. 실패해도 패닉·오류 없이 `available=false` 또는 `present=false` 로 돌려준다.
    fn read(&mut self) -> MediaSnapshot;
    /// 조작 하나를 실행하고 결과를 돌려준다(오래 걸리면 공급자가 시간 상한을 둔다).
    fn control(&mut self, action: MediaAction) -> ControlResult;
}
