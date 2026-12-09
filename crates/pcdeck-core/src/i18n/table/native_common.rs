//! 네이티브 창(막대·덱·카드·말풍선·트레이)이 함께 쓰는 문구 (R13 T-B1 — `crates/pcdeck/src/text.rs` 의 문구).
//!
//! 영어: 짧고 자연스럽게. 크기는 F-36.6 — 숫자 뒤 단위는 그대로("GB"), 괄호 앞에는 공백.

use crate::i18n::text::{Text, t};

pub const LEVEL_NORMAL: Text = t("native.level.normal", "정상", "Normal");
pub const LEVEL_CAUTION: Text = t("native.level.caution", "주의", "Caution");
pub const LEVEL_DANGER: Text = t("native.level.danger", "위험", "Danger");
pub const LEVEL_UNKNOWN: Text = t("native.level.unknown", "알 수 없음", "Unknown");
pub const MEDIA_NO_SESSION: Text = t("native.media.no_session", "재생 중인 음악 없음", "No music playing");
pub const MEDIA_UNAVAILABLE: Text = t("native.media.unavailable", "Windows 재생 정보를 읽을 수 없습니다", "Windows playback info is not available");
pub const MEDIA_OPEN_YTM: Text = t("native.media.open_youtube_music", "YouTube Music 열기", "Open YouTube Music");
pub const MEDIA_PREV: Text = t("native.media.prev", "이전 곡", "Previous track");
pub const MEDIA_PLAY: Text = t("native.media.play", "재생", "Play");
pub const MEDIA_PAUSE: Text = t("native.media.pause", "일시정지", "Pause");
pub const MEDIA_NEXT: Text = t("native.media.next", "다음 곡", "Next track");
pub const MEDIA_PLAYING: Text = t("native.media.playing", "재생 중", "Playing");
pub const MEDIA_PAUSED: Text = t("native.media.paused", "일시정지", "Paused");
pub const MEDIA_UNKNOWN_SOURCE: Text = t("native.media.unknown_source", "알 수 없는 앱", "Unknown app");

pub const ENTRIES: &[Text] = &[
    // 상태 글자 — 색만으로 구분하지 않는다(F-39.4). 막대·덱·트레이 툴팁이 같이 쓴다
    LEVEL_NORMAL,
    LEVEL_CAUTION,
    LEVEL_DANGER,
    LEVEL_UNKNOWN,
    // 메모리·디스크 줄
    t("native.mem.bar", "메모리 {p}%", "Memory {p}%"),
    t("native.mem.bar_none", "메모리 —", "Memory —"),
    t("native.mem.commit", "커밋 차지 {used} / {limit} GB ({pct}%)", "Commit charge {used} / {limit} GB ({pct}%)"),
    t("native.mem.commit_none", "커밋 차지 — (읽지 못함)", "Commit charge — n/a"),
    t("native.mem.commit_wait", "커밋 차지 — (아직 값 없음)", "Commit charge — (no value yet)"),
    t("native.mem.avail_min", "여유 메모리 최근 5분 최소 {gb} GB", "Lowest free (5 min) {gb} GB"),
    t("native.mem.avail_min_none", "여유 메모리 최근 5분 최소 — (표본 없음)", "Lowest free (5 min) — n/a"),
    t("native.disk.chip", "{drive} {gb} GB", "{drive} {gb} GB"),
    t("native.disk.free", "{drive} 여유 {gb} GB", "{drive} {gb} GB free"),
    t("native.disk.free_none", "{drive} 여유 — (읽지 못함)", "{drive} free — n/a"),
    // 프로그램 표
    t("native.programs.unreadable", "읽을 수 없음 {n}개", "{n} unreadable"),
    t("native.programs.detail", "{n}개 · {size}", "{n} processes · {size}"),
    t("native.programs.none_yet", "프로그램 표 — 아직 값 없음", "Apps — no value yet"),
    t("native.programs.none_read", "프로그램 표 — 읽은 프로그램 없음", "Apps — none could be read"),
    // 알려진 이름 중 Windows 가 언어마다 다르게 부르는 것
    t("native.name.file_explorer", "파일 탐색기", "File Explorer"),
    // 미디어(음악) — 코어 `media::ui_text` 와 같은 한국어 문장
    MEDIA_NO_SESSION,
    MEDIA_UNAVAILABLE,
    MEDIA_OPEN_YTM,
    MEDIA_PREV,
    MEDIA_PLAY,
    MEDIA_PAUSE,
    MEDIA_NEXT,
    MEDIA_PLAYING,
    MEDIA_PAUSED,
    MEDIA_UNKNOWN_SOURCE,
    // 오늘 일정 — 코어 `agenda::text` 와 같은 한국어 문장(코어는 한국어만 만들어서 앱이 같은 값으로 다시 만든다)
    t("native.agenda.empty", "오늘 일정이 없습니다", "No events today"),
    t("native.agenda.empty_hint", "작업 모드에 예약을 넣으면 여기에 보입니다", "Schedule a work mode and it will show up here"),
    t("native.agenda.past", "끝", "Done"),
    t("native.agenda.now", "지금", "Now"),
    t("native.agenda.in_minutes", "{n}분 뒤", "in {n} min"),
    t("native.agenda.more", "외 {n}개", "+{n} more"),
    t("native.agenda.chip", "다음 일정 {n}분", "Next event {n} min"),
    t("native.agenda.all_day", "종일", "All day"),
    t("native.agenda.source_google", "구글", "Google"),
    t("native.agenda.source_pcdeck", "pcdeck", "pcdeck"),
    t("native.common.not_pressable", "{label}(누를 수 없음)", "{label} (not available)"),
    t("native.storage.not_ready", "저장공간 기능이 아직 준비되지 않았습니다", "Storage cleanup is not ready yet"),
    t("native.storage.safe_mode", "안전 모드에서는 저장공간 정리를 쓰지 않습니다", "Storage cleanup is not used in safe mode"),
    t("native.agenda.open_google", "Google 캘린더 열기", "Open Calendar"),
];
