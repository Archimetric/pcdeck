//! 음악 화면 쪽 (R7-S2 의 UI 절반, F-10.3) — 코어 `media::MediaHandle` 을 하나 쥐고, 바뀌면 덱 음악 타일·막대 곡 제목 칩을 다시 그린다.
//!
//! ## 스레드 (코어 `docs/r7/S2S3-CORE-RESULT.md` "UI 작업이 알아야 할 것")
//! - `MediaHandle` 메서드는 막지 않는다. 변경 알림 `notify` 는 **코어의 작업 스레드에서** 불린다 → 여기서는 `PostMessageW` 로 주 창에
//!   `WM_APP_MEDIA` 하나만 게시하고(같은 알림은 하나로 합침 — `claude_ui::notify` 와 같은 방식), 주 창이 UI 스레드에서
//!   [`on_message`] → `snapshot()` 을 읽는다.
//! - 종료: [`shutdown`](`app::shutdown::after_loop`) — 진행 중인 GSMTC 호출이 있으면 최대 3초 합류한다.
//!
//! ## 시험 모드는 가짜 공급자
//! 시험 모드(`PCDECK_HOME`)에서는 실제 Windows 미디어 세션을 **읽지도 누르지도 않는다** — 시험 중에 사람의 음악을 멈추거나 곡 제목이
//! 시험 기록에 들어가지 않게. 대신 [`FakeProvider`](세션 없음으로 시작)를 쓰고, 시험 명령 `media fake none|playing|paused|unavailable`
//! 로 상태를 바꾼다(`app::test_control`). 운영 모드에는 이 길이 없다(시험 제어 파일이 없음).
//!
//! ## 곡 제목이 가지 않는 곳 (F-10.3 ⑤)
//! events.log 에는 상태·글자 수만 쓴다(`MediaSnapshot` 의 `Debug` 가 제목을 뺀다). `dump` 의 막대·덱 창 텍스트에서는 [`redact`] 가 제목·
//! 아티스트를 표시로 바꾼다. DB 에는 아무것도 쓰지 않는다.

use crate::app::{self, log, with};
use pcdeck_core::ipc::widgets::{MediaWidgetCommand, MediaWidgetPayload};
use pcdeck_core::media::handler as media_handler;
use pcdeck_core::media::{
    ControlResult, MediaAction, MediaHandle, MediaProvider, MediaSnapshot, PlaybackStatus, Queued, ServiceOptions, Waker, text as mtext,
};
use pcdeck_core::peers::net::TickClock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// dump 에서 곡 제목·아티스트 대신 쓰는 표시
pub const REDACTED: &str = "(곡 정보 — 기록 안 함)"; // text-exempt: 시험 dump 표시(시험 하네스가 대조)
/// 막대 곡 제목 칩에 남기는 최대 글자 수 (막대 배치는 말줄임이 없다 — 미리 자른다)
pub const CHIP_MAX_CHARS: usize = 14;
/// 막대 곡 제목 칩 앞 기호 (R7 새 문구 — 03 §2.1 `[R7 S1]`)
pub const CHIP_MARK: &str = "♪";

/// 화면 쪽 음악 상태 (`App::media`).
#[derive(Default)]
pub struct MediaUi {
    pub handle: Option<MediaHandle>,
    /// 마지막으로 그린 스냅숏 (재생 위치는 점프할 때만 갈아 끼운다 — 그 사이는 그릴 때 외삽)
    pub snap: MediaSnapshot,
    /// 시험 모드 가짜 공급자 손잡이
    pub fake: Option<Arc<FakeShared>>,
    pub messages: u64,
    pub controls: u64,
}

static PENDING: AtomicBool = AtomicBool::new(false);

/// 코어 작업 스레드 → 주 창 (합침).
fn notify() {
    if !PENDING.swap(true, Ordering::SeqCst) {
        let main = app::main_hwnd();
        if main.is_invalid() {
            PENDING.store(false, Ordering::SeqCst);
            return;
        }
        unsafe {
            let _ = PostMessageW(Some(main), app::WM_APP_MEDIA, WPARAM(0), LPARAM(0));
        }
    }
}

/// 앱 시작 때 (막대를 만든 뒤, 안전 모드가 아닐 때). `test_mode` 면 가짜 공급자.
pub fn start(test_mode: bool) {
    let started = if test_mode {
        let shared = Arc::new(FakeShared::default());
        let s2 = shared.clone();
        MediaHandle::start_with_provider(move || FakeProvider { shared: s2 }, notify, ServiceOptions::default(), Arc::new(TickClock))
            .map(|h| (h, Some(shared)))
    } else {
        MediaHandle::start_system(notify).map(|h| (h, None))
    };
    match started {
        Ok((h, fake)) => {
            let kind = if fake.is_some() { "fake" } else { "system" };
            with(|a| {
                a.media.handle = Some(h);
                a.media.fake = fake;
            });
            log(&format!("media-started provider={kind}"));
        }
        Err(e) => log(&format!("media-start-failed err={e} - the music tile only offers [Open YouTube Music]")),
    }
}

/// `WM_APP_MEDIA` — 스냅숏을 읽고 화면용 값이 바뀌었으면 다시 그린다.
pub fn on_message() {
    PENDING.store(false, Ordering::SeqCst);
    let r = with(|a| {
        let h = a.media.handle.as_ref()?;
        let s = h.snapshot();
        let last = h.last_control();
        a.media.messages += 1;
        let changed = a.media.snap.differs_for_ui(&s);
        if changed {
            a.media.snap = s.clone();
        }
        Some((changed, s, last))
    })
    .flatten();
    let Some((changed, s, last)) = r else { return };
    if changed {
        log(&format!(
            "media-snapshot available={} present={} status={} can={:?} title_chars={} position={:?} duration={:?} sessions={}",
            s.available,
            s.present,
            s.status.as_str(),
            (s.can_prev, s.can_toggle, s.can_next),
            s.title.chars(),
            s.position_ms,
            s.duration_ms,
            s.session_count
        ));
    }
    if let Some(c) = last {
        log(&format!("media-control-result ticket={} action={} result={}", c.ticket, c.action.as_str(), c.result.as_str()));
    }
    if changed {
        app::refresh();
    }
}

/// IF-09 `widgets.media.*` 한 건 (덱 버튼·시험 제어 공통 입구 — 코어 `media::handler`, SPEC-R7 §2.3 "패널은 `widgets_ui::run` 경로").
/// 손잡이가 없으면(작업 스레드를 못 띄움) 목록은 `available=false`, 조작은 `stopped` — 코어 처리기 규칙.
pub fn run(cmd: MediaWidgetCommand) -> Option<MediaWidgetPayload> {
    with(|a| media_handler::handle(a.media.handle.as_ref(), cmd, a.presentation_active))
}

/// 덱 음악 버튼.
pub fn control(a: MediaAction, origin: &str) {
    with(|app| app.media.controls += 1);
    let q = match run(MediaWidgetCommand::Control { action: a }) {
        Some(MediaWidgetPayload::Control(Queued::Queued { ticket })) => format!("queued ticket={ticket}"),
        Some(MediaWidgetPayload::Control(Queued::Debounced)) => "debounced".to_owned(),
        Some(MediaWidgetPayload::Control(Queued::Stopped)) => "stopped".to_owned(),
        _ => "busy".to_owned(),
    };
    log(&format!("media-control action={} origin={origin} {q}", a.as_str()));
}

/// 끝낼 때 (메시지 루프 뒤). 작업 스레드를 멈추고 합류한다(최대 3초 — 코어).
pub fn shutdown() {
    let h = with(|a| a.media.handle.take()).flatten();
    if let Some(h) = h {
        let t0 = std::time::Instant::now();
        h.shutdown();
        log(&format!("media-stopped join_ms={}", t0.elapsed().as_millis()));
    }
}

/// 막대 곡 제목 칩 글자 — 재생 중이고 발표 모드가 아닐 때만(발표 모드면 칩 자체를 뺀다 — 곡 이름 가림, AC-64).
pub fn bar_chip(s: &MediaSnapshot, presentation: bool) -> Option<String> {
    if presentation || !s.present || s.status != PlaybackStatus::Playing || s.title.is_empty() {
        return None;
    }
    let t = s.title.as_str();
    let short: String = if t.chars().count() > CHIP_MAX_CHARS {
        let mut x: String = t.chars().take(CHIP_MAX_CHARS - 1).collect();
        x.push('…');
        x
    } else {
        t.to_owned()
    };
    Some(format!("{CHIP_MARK} {short}"))
}

/// 기록용: 글에서 지금 곡 제목·아티스트를 [`REDACTED`] 로 바꾼다(막대 칩의 자른 제목 포함).
pub fn redact(text: &str, s: &MediaSnapshot) -> String {
    let mut out = text.to_owned();
    let title = s.title.as_str();
    let mut needles: Vec<String> = vec![title.to_owned(), s.artist.as_str().to_owned()];
    if let Some(chip) = bar_chip(s, false) {
        needles.push(chip.trim_start_matches(CHIP_MARK).trim().to_owned());
    }
    for n in needles.into_iter().filter(|n| !n.is_empty()) {
        out = out.replace(&n, REDACTED);
    }
    out
}

// ---------------------------------------------------------------- 시험 모드 가짜 공급자

/// 가짜 세션 상태 (시험 명령으로 바꾼다).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FakeMode {
    /// 세션 없음 (시작 값)
    #[default]
    None,
    Playing,
    Paused,
    /// 세션 관리자를 얻지 못함
    Unavailable,
}

impl FakeMode {
    pub fn parse(s: &str) -> Option<FakeMode> {
        Some(match s {
            "none" => FakeMode::None,
            "playing" => FakeMode::Playing,
            "paused" => FakeMode::Paused,
            "unavailable" => FakeMode::Unavailable,
            _ => return None,
        })
    }
}

/// 가짜 세션 값 — 재생 위치는 재생 중에만 흘러간다(실제 앱처럼 — 위치 점프로 오인되지 않게).
#[derive(Clone, Copy, Debug, Default)]
struct FakeState {
    mode: FakeMode,
    controls: u32,
    /// `since_ms` 시점의 재생 위치
    pos_ms: i64,
    since_ms: i64,
}

impl FakeState {
    fn position(&self, now: i64) -> i64 {
        let p = if self.mode == FakeMode::Playing { self.pos_ms + (now - self.since_ms).max(0) } else { self.pos_ms };
        p.rem_euclid(FAKE_DURATION_MS)
    }

    fn switch(&mut self, m: FakeMode, now: i64) {
        self.pos_ms = self.position(now);
        self.since_ms = now;
        self.mode = m;
    }
}

const FAKE_START_MS: i64 = 72_000;
const FAKE_DURATION_MS: i64 = 188_000;

#[derive(Default)]
pub struct FakeShared {
    state: Mutex<FakeState>,
    waker: Mutex<Option<Waker>>,
}

impl FakeShared {
    /// 상태를 바꾸고 작업 스레드를 깨운다.
    pub fn set(&self, m: FakeMode) {
        {
            let mut g = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if g.since_ms == 0 {
                g.pos_ms = FAKE_START_MS;
            }
            g.switch(m, pcdeck_core::now_ms());
        }
        self.wake();
    }

    /// (상태, 받은 조작 수)
    pub fn mode(&self) -> (FakeMode, u32) {
        let g = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        (g.mode, g.controls)
    }

    fn wake(&self) {
        if let Some(w) = self.waker.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            w.wake();
        }
    }
}

/// 시험 모드 공급자 — 실제 세션을 읽지 않는다. 글자는 시험용 고정 문구(실제 곡 이름 아님).
pub struct FakeProvider {
    shared: Arc<FakeShared>,
}

impl MediaProvider for FakeProvider {
    fn attach(&mut self, waker: Waker) {
        *self.shared.waker.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker);
    }

    fn read(&mut self) -> MediaSnapshot {
        let now = pcdeck_core::now_ms();
        let st = *self.shared.state.lock().unwrap_or_else(PoisonError::into_inner);
        let status = match st.mode {
            FakeMode::Unavailable => return MediaSnapshot::none(false),
            FakeMode::None => return MediaSnapshot::none(true),
            FakeMode::Playing => PlaybackStatus::Playing,
            FakeMode::Paused => PlaybackStatus::Paused,
        };
        MediaSnapshot {
            available: true,
            present: true,
            source_label: "시험 앱".to_owned(), // text-exempt: 시험 모드 가짜 곡 데이터(시험 하네스가 이 글자로 대조)
            title: mtext::normalize("시험 곡 제목 (가짜 공급자)"), // text-exempt: 시험 모드 가짜 곡 데이터(시험 하네스가 이 글자로 대조)
            artist: mtext::normalize("시험 아티스트"), // text-exempt: 시험 모드 가짜 곡 데이터(시험 하네스가 이 글자로 대조)
            status,
            can_prev: true,
            can_toggle: true,
            can_next: true,
            position_ms: u64::try_from(st.position(now)).ok(),
            duration_ms: u64::try_from(FAKE_DURATION_MS).ok(),
            timeline_updated_unix_ms: Some(now),
            session_count: 1,
        }
    }

    fn control(&mut self, action: MediaAction) -> ControlResult {
        let now = pcdeck_core::now_ms();
        let mut g = self.shared.state.lock().unwrap_or_else(PoisonError::into_inner);
        let r = match (g.mode, action) {
            (FakeMode::None | FakeMode::Unavailable, _) => ControlResult::NoSession,
            (FakeMode::Playing, MediaAction::Toggle) => {
                g.switch(FakeMode::Paused, now);
                ControlResult::Done
            }
            (FakeMode::Paused, MediaAction::Toggle) => {
                g.switch(FakeMode::Playing, now);
                ControlResult::Done
            }
            (m, MediaAction::Prev | MediaAction::Next) => {
                // 곡 넘기기 = 위치를 처음으로 (실제 앱처럼 위치가 점프한다)
                g.pos_ms = 0;
                g.since_ms = now;
                g.mode = m;
                ControlResult::Done
            }
        };
        g.controls += 1;
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(title: &str, status: PlaybackStatus) -> MediaSnapshot {
        MediaSnapshot {
            available: true,
            present: true,
            title: mtext::normalize(title),
            artist: mtext::normalize("아티스트"),
            status,
            ..MediaSnapshot::default()
        }
    }

    #[test]
    fn chip_only_while_playing_and_not_in_presentation() {
        assert_eq!(bar_chip(&snap("짧은 곡", PlaybackStatus::Playing), false).as_deref(), Some("♪ 짧은 곡"));
        assert_eq!(bar_chip(&snap("짧은 곡", PlaybackStatus::Paused), false), None);
        assert_eq!(bar_chip(&snap("짧은 곡", PlaybackStatus::Playing), true), None, "발표 모드면 칩 없음");
        assert_eq!(bar_chip(&MediaSnapshot::none(true), false), None);
        let long = bar_chip(&snap("가나다라마바사아자차카타파하거너더", PlaybackStatus::Playing), false).unwrap();
        assert_eq!(long, "♪ 가나다라마바사아자차카타파…");
        assert_eq!(long.chars().count(), 2 + CHIP_MAX_CHARS);
    }

    #[test]
    fn redact_removes_title_artist_and_chip() {
        let s = snap("가나다라마바사아자차카타파하거너더", PlaybackStatus::Playing);
        let text = format!("막대 · {} · 덱 가나다라마바사아자차카타파하거너더 | 아티스트 · 시험 앱", bar_chip(&s, false).unwrap());
        let r = redact(&text, &s);
        assert!(!r.contains("가나다") && !r.contains("아티스트"), "{r}");
    }

    #[test]
    fn fake_provider_toggles() {
        let shared = Arc::new(FakeShared::default());
        let mut p = FakeProvider { shared: shared.clone() };
        assert!(!p.read().present);
        assert_eq!(p.control(MediaAction::Toggle), ControlResult::NoSession);
        shared.set(FakeMode::Playing);
        assert_eq!(p.read().status, PlaybackStatus::Playing);
        assert_eq!(p.control(MediaAction::Toggle), ControlResult::Done);
        assert_eq!(p.read().status, PlaybackStatus::Paused);
        shared.set(FakeMode::Unavailable);
        assert!(!p.read().available);
        assert_eq!(FakeMode::parse("paused"), Some(FakeMode::Paused));
        assert_eq!(FakeMode::parse("x"), None);
    }
}
