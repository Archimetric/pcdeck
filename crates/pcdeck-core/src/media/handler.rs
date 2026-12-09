//! IF-09 `widgets.media.*` 처리 — 요청·응답 타입은 [`crate::ipc::widgets`] 의 음악 절. 패널(덱 음악 타일)·시험 제어가 같은
//! 입구를 쓴다. 대시보드 다리는 받지 않는다(`widgets.*` 전체와 같다 — SPEC-R7 §2.3).
//!
//! 막지 않는다: 목록은 손잡이의 스냅숏 복사, 조작은 큐에 넣기만 한다. `open_youtube_music` 은 아무것도 실행하지 않고 고정 주소만
//! 돌려준다 — 기본 브라우저를 여는 것은 앱의 링크 규칙(사용자가 누를 때만, F-10.3 ④).

use super::{MediaHandle, MediaSnapshot, Queued, YOUTUBE_MUSIC_URL};
use crate::ipc::widgets::{MediaWidgetCommand, MediaWidgetPayload};

/// `media` = 앱이 쥔 손잡이(작업 스레드를 못 띄웠으면 `None` — 목록은 `available=false`, 조작은 `stopped`).
/// `presentation` = 발표 모드(곡 제목·아티스트 가림, F-01.15·AC-64).
pub fn handle(media: Option<&MediaHandle>, cmd: MediaWidgetCommand, presentation: bool) -> MediaWidgetPayload {
    match cmd {
        MediaWidgetCommand::List => MediaWidgetPayload::List {
            snapshot: media.map_or_else(|| MediaSnapshot::none(false), MediaHandle::snapshot),
            last_control: media.and_then(MediaHandle::last_control),
            presentation,
        },
        MediaWidgetCommand::Control { action } => {
            MediaWidgetPayload::Control(media.map_or(Queued::Stopped, |m| m.control(action)))
        }
        MediaWidgetCommand::OpenYoutubeMusic => MediaWidgetPayload::OpenYoutubeMusic { url: YOUTUBE_MUSIC_URL },
    }
}
