//! R7 S2 — 음악 코어(F-10.3, SPEC-R7 §2.2·§2.4) 가짜 공급자 시험: 세션 없음·제목 없음·조작 불가·세션 교체·연타 방지·조작이
//! 큐에 있을 때 종료·변경 알림은 바뀔 때만·곡 제목 비노출(`Debug`)·IF-09 `widgets.media.*` 해석/응답 모양.
//!
//! 실제 Windows 세션을 만지는 시험은 `media_r7_probe.rs`(`#[ignore]`)에 따로 있다 — 이 파일은 사용자의 재생에 손대지 않는다.
//! 잠자기 없이 돈다: 기다림은 변경 알림 채널의 `recv_timeout` 이고, 연타 방지 시각은 가짜 단조 시계다.

use pcdeck_core::error::ErrorCode;
use pcdeck_core::ipc::widgets::{
    MediaWidgetCommand, MediaWidgetPayload, MediaWidgetRequest, WidgetAnyRequest, WidgetRequest, decode_widget_any,
};
use pcdeck_core::ipc::{Payload, Response};
use pcdeck_core::json::{self, Value};
use pcdeck_core::media::text::{self, normalize};
use pcdeck_core::media::{
    ControlResult, MediaAction, MediaHandle, MediaProvider, MediaSnapshot, PlaybackStatus, Queued, ServiceOptions,
    YOUTUBE_MUSIC_URL, Waker, handler, ui_text,
};
use pcdeck_core::peers::net::MonoClock;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SECRET_TITLE: &str = "합성 시험 곡 제목 XYZZY";
const SECRET_ARTIST: &str = "합성 아티스트 PLUGH";

#[derive(Default)]
struct FakeState {
    snap: MediaSnapshot,
    results: VecDeque<ControlResult>,
    /// (조작, 그때의 출처 이름)
    calls: Vec<(MediaAction, String)>,
    waker: Option<Waker>,
    reads: u64,
    dropped: bool,
}

struct Fake {
    st: Arc<Mutex<FakeState>>,
    /// 있으면 조작마다 (들어왔다고 알린 뒤) 이 채널에서 하나를 받을 때까지 막는다(진행 중 조작 흉내)
    gate: Option<(Sender<()>, Receiver<()>)>,
}

impl MediaProvider for Fake {
    fn attach(&mut self, waker: Waker) {
        self.st.lock().unwrap().waker = Some(waker);
    }

    fn read(&mut self) -> MediaSnapshot {
        let mut s = self.st.lock().unwrap();
        s.reads += 1;
        s.snap.clone()
    }

    fn control(&mut self, action: MediaAction) -> ControlResult {
        if let Some((entered, g)) = &self.gate {
            let _ = entered.send(());
            let _ = g.recv_timeout(Duration::from_secs(10));
        }
        let mut s = self.st.lock().unwrap();
        let label = s.snap.source_label.clone();
        s.calls.push((action, label));
        if !s.snap.present {
            ControlResult::NoSession
        } else if !s.snap.can(action) {
            ControlResult::NotAvailable
        } else {
            s.results.pop_front().unwrap_or(ControlResult::Done)
        }
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.st.lock().unwrap().dropped = true;
    }
}

struct FakeMono(AtomicU64);

impl MonoClock for FakeMono {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

fn session(label: &str, title: &str, status: PlaybackStatus, can: (bool, bool, bool)) -> MediaSnapshot {
    MediaSnapshot {
        available: true,
        present: true,
        source_label: label.to_owned(),
        title: normalize(title),
        artist: normalize(SECRET_ARTIST),
        status,
        can_prev: can.0,
        can_toggle: can.1,
        can_next: can.2,
        position_ms: Some(1_000),
        duration_ms: Some(200_000),
        timeline_updated_unix_ms: Some(1_700_000_000_000),
        session_count: 1,
    }
}

struct Rig {
    handle: Option<MediaHandle>,
    st: Arc<Mutex<FakeState>>,
    mono: Arc<FakeMono>,
    notes: Receiver<()>,
}

impl Rig {
    fn new(snap: MediaSnapshot, gate: Option<(Sender<()>, Receiver<()>)>) -> Rig {
        let st = Arc::new(Mutex::new(FakeState { snap, ..FakeState::default() }));
        let mono = Arc::new(FakeMono(AtomicU64::new(1_000)));
        let (ntx, notes) = mpsc::channel::<()>();
        let fake = Fake { st: st.clone(), gate };
        let opts = ServiceOptions { poll: Duration::from_secs(3600), debounce_ms: 300, min_refresh_gap: Duration::ZERO };
        let handle = MediaHandle::start_with_provider(
            move || fake,
            move || {
                let _ = ntx.send(());
            },
            opts,
            mono.clone(),
        )
        .unwrap();
        Rig { handle: Some(handle), st, mono, notes }
    }

    fn h(&self) -> &MediaHandle {
        self.handle.as_ref().unwrap()
    }

    /// 변경 알림을 받으며 조건이 맞을 때까지(최대 5초). 잠자기 없음.
    fn wait_for(&self, what: &str, cond: impl Fn(&MediaHandle) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !cond(self.h()) {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "시간 초과: {what}");
            let _ = self.notes.recv_timeout(left.min(Duration::from_millis(200)));
        }
    }

    fn wake(&self) {
        self.st.lock().unwrap().waker.clone().unwrap().wake();
    }
}

fn list_json(h: Option<&MediaHandle>, presentation: bool) -> Value {
    let p = handler::handle(h, MediaWidgetCommand::List, presentation);
    let text = Response::ok(7, Payload::Storage(p.to_value())).to_json();
    json::parse(&text).unwrap().get("ok").unwrap().clone()
}

#[test]
fn no_session() {
    let rig = Rig::new(MediaSnapshot::none(true), None);
    rig.wait_for("첫 읽기", |h| h.reads() >= 1);
    let s = rig.h().snapshot();
    assert!(s.available && !s.present);
    let v = list_json(rig.h().into(), false);
    let m = v.get("media").unwrap();
    assert_eq!(m.get("present"), Some(&Value::Bool(false)));
    assert_eq!(m.get("can_toggle"), Some(&Value::Bool(false)));
    assert_eq!(v.get("last_control"), Some(&Value::Null));
    // 조작 → 세션 없음
    let Queued::Queued { ticket } = rig.h().control(MediaAction::Toggle) else { panic!() };
    rig.wait_for("조작 결과", |h| h.last_control().is_some_and(|c| c.ticket == ticket));
    let c = rig.h().last_control().unwrap();
    assert_eq!(c.result, ControlResult::NoSession);
    assert_eq!(c.result.message_ko(), Some(ui_text::NO_SESSION));
    // 손잡이가 없으면(작업 스레드를 못 띄움) 목록은 available=false, 조작은 stopped
    let v = list_json(None, false);
    assert_eq!(v.get("media").and_then(|m| m.get("available")), Some(&Value::Bool(false)));
    assert_eq!(handler::handle(None, MediaWidgetCommand::Control { action: MediaAction::Next }, false), MediaWidgetPayload::Control(Queued::Stopped));
}

#[test]
fn empty_title_is_not_masked_and_stays_empty() {
    let rig = Rig::new(session("Chrome", "", PlaybackStatus::Playing, (true, true, true)), None);
    rig.wait_for("첫 읽기", |h| h.snapshot().present);
    let s = rig.h().snapshot();
    assert!(s.title.is_empty());
    assert_eq!(s.display_title(true), "", "빈 제목은 가릴 것이 없다");
    let v = list_json(rig.h().into(), true);
    let m = v.get("media").unwrap();
    assert_eq!(m.get("title").and_then(Value::as_str), Some(""));
    assert_eq!(m.get("title_masked"), Some(&Value::Bool(false)));
    assert_eq!(m.get("status_label").and_then(Value::as_str), Some("재생 중"));
}

#[test]
fn presentation_masks_title_and_artist_and_debug_never_shows_them() {
    let rig = Rig::new(session("Chrome", SECRET_TITLE, PlaybackStatus::Playing, (true, true, true)), None);
    rig.wait_for("첫 읽기", |h| h.snapshot().present);
    let shown = list_json(rig.h().into(), false);
    assert_eq!(shown.get("media").and_then(|m| m.get("title")).and_then(Value::as_str), Some(SECRET_TITLE));
    let masked = list_json(rig.h().into(), true);
    let m = masked.get("media").unwrap();
    assert_eq!(m.get("title").and_then(Value::as_str), Some("●●●"));
    assert_eq!(m.get("artist").and_then(Value::as_str), Some("●●●"));
    assert_eq!(m.get("title_masked"), Some(&Value::Bool(true)));
    let masked_text = json::to_string(&masked);
    assert!(!masked_text.contains("XYZZY") && !masked_text.contains("PLUGH"), "{masked_text}");
    // Debug(로그에 들어갈 수 있는 길)에는 원문이 없다
    for dbg in [
        format!("{:?}", rig.h().snapshot()),
        format!("{:?}", handler::handle(rig.h().into(), MediaWidgetCommand::List, false)),
    ] {
        assert!(!dbg.contains("XYZZY") && !dbg.contains("PLUGH"), "{dbg}");
        assert!(dbg.contains("chars"), "{dbg}");
    }
    assert!(MediaWidgetCommand::List.carries_title());
    assert!(!MediaWidgetCommand::Control { action: MediaAction::Next }.carries_title());
}

#[test]
fn controls_not_available() {
    let rig = Rig::new(session("Chrome", "곡", PlaybackStatus::Paused, (false, true, false)), None);
    rig.wait_for("첫 읽기", |h| h.snapshot().present);
    let s = rig.h().snapshot();
    assert!(!s.can(MediaAction::Prev) && s.can(MediaAction::Toggle) && !s.can(MediaAction::Next));
    assert_eq!(MediaAction::Toggle.button_name_ko(s.status), "재생");
    assert_eq!(MediaAction::Toggle.button_name_ko(PlaybackStatus::Playing), "일시정지");
    let Queued::Queued { ticket } = rig.h().control(MediaAction::Next) else { panic!() };
    rig.wait_for("결과", |h| h.last_control().is_some_and(|c| c.ticket == ticket));
    assert_eq!(rig.h().last_control().unwrap().result, ControlResult::NotAvailable);
    assert_eq!(ControlResult::NotAvailable.message_ko(), Some(ui_text::NOT_AVAILABLE));
    // 앱이 거부(false) → Refused
    rig.st.lock().unwrap().results.push_back(ControlResult::Refused);
    rig.mono.0.fetch_add(1_000, Ordering::SeqCst);
    let Queued::Queued { ticket } = rig.h().control(MediaAction::Toggle) else { panic!() };
    rig.wait_for("결과", |h| h.last_control().is_some_and(|c| c.ticket == ticket));
    let c = rig.h().last_control().unwrap();
    assert_eq!((c.action, c.result), (MediaAction::Toggle, ControlResult::Refused));
    let v = list_json(rig.h().into(), false);
    let lc = v.get("last_control").unwrap();
    assert_eq!(lc.get("result").and_then(Value::as_str), Some("refused"));
    assert_eq!(lc.get("message").and_then(Value::as_str), Some(ui_text::REFUSED));
}

#[test]
fn session_replaced_mid_flight() {
    let rig = Rig::new(session("Chrome", "곡 하나", PlaybackStatus::Playing, (true, true, true)), None);
    rig.wait_for("첫 세션", |h| h.snapshot().source_label == "Chrome");
    let v0 = rig.h().version();
    // 다른 세션으로 바뀌고 이벤트가 온다
    rig.st.lock().unwrap().snap = session("Spotify", "곡 둘", PlaybackStatus::Paused, (true, true, true));
    rig.wake();
    rig.wait_for("교체", |h| h.snapshot().source_label == "Spotify");
    assert!(rig.h().version() > v0, "변경 알림 번호가 올랐다");
    assert_eq!(rig.h().snapshot().status, PlaybackStatus::Paused);
    // 조작은 그때의 지금 세션에 간다
    let Queued::Queued { ticket } = rig.h().control(MediaAction::Next) else { panic!() };
    rig.wait_for("결과", |h| h.last_control().is_some_and(|c| c.ticket == ticket));
    assert_eq!(rig.st.lock().unwrap().calls.last().unwrap(), &(MediaAction::Next, "Spotify".to_owned()));
    // 세션이 사라짐
    rig.st.lock().unwrap().snap = MediaSnapshot::none(true);
    rig.wake();
    rig.wait_for("사라짐", |h| !h.snapshot().present);
}

#[test]
fn debounce_300ms_on_injected_clock() {
    let rig = Rig::new(session("Chrome", "곡", PlaybackStatus::Playing, (true, true, true)), None);
    let h = rig.h();
    assert_eq!(h.control(MediaAction::Toggle), Queued::Queued { ticket: 1 });
    rig.mono.0.fetch_add(100, Ordering::SeqCst);
    assert_eq!(h.control(MediaAction::Toggle), Queued::Debounced);
    rig.mono.0.fetch_add(199, Ordering::SeqCst);
    assert_eq!(h.control(MediaAction::Next), Queued::Debounced, "종류가 달라도 299 ms");
    rig.mono.0.fetch_add(1, Ordering::SeqCst);
    assert_eq!(h.control(MediaAction::Next), Queued::Queued { ticket: 2 }, "300 ms 째부터 받는다");
    rig.wait_for("둘 다 실행", |h| h.last_control().is_some_and(|c| c.ticket == 2));
    let calls: Vec<MediaAction> = rig.st.lock().unwrap().calls.iter().map(|c| c.0).collect();
    assert_eq!(calls, vec![MediaAction::Toggle, MediaAction::Next], "버린 조작은 공급자에 가지 않는다");
    // IF-09 응답 모양
    rig.mono.0.fetch_add(10, Ordering::SeqCst);
    let v = MediaWidgetPayload::Control(h.control(MediaAction::Prev)).to_value();
    assert_eq!(v.get("queued"), Some(&Value::Bool(false)));
    assert_eq!(v.get("reason").and_then(Value::as_str), Some("debounced"));
}

#[test]
fn shutdown_while_a_command_is_queued() {
    let (gate_tx, gate_rx): (Sender<()>, Receiver<()>) = mpsc::channel();
    let (entered_tx, entered_rx): (Sender<()>, Receiver<()>) = mpsc::channel();
    let rig = Rig::new(session("Chrome", "곡", PlaybackStatus::Playing, (true, true, true)), Some((entered_tx, gate_rx)));
    let Rig { handle, st, mono, notes: _notes } = rig;
    let handle = handle.unwrap();
    let w = st.lock().unwrap().waker.clone();
    assert_eq!(handle.control(MediaAction::Toggle), Queued::Queued { ticket: 1 });
    // 첫 조작이 공급자 안에서 막혀 있는 동안 두 번째를 넣는다
    entered_rx.recv_timeout(Duration::from_secs(5)).expect("첫 조작이 공급자에 들어감");
    mono.0.fetch_add(1_000, Ordering::SeqCst);
    assert_eq!(handle.control(MediaAction::Next), Queued::Queued { ticket: 2 });
    let (done_tx, done_rx) = mpsc::channel();
    let t = std::thread::spawn(move || {
        handle.shutdown();
        let _ = done_tx.send(());
    });
    // 종료가 진행 중인 조작을 기다리는 동안 문을 연다
    assert!(done_rx.recv_timeout(Duration::from_millis(300)).is_err(), "진행 중 조작이 끝나기 전엔 합류하지 않는다");
    gate_tx.send(()).unwrap();
    let _ = gate_tx.send(()); // 두 번째가 (잘못) 실행되더라도 막히지 않게 — 실행되면 아래 단언이 잡는다
    done_rx.recv_timeout(Duration::from_secs(5)).expect("종료가 5초 안에 합류");
    t.join().unwrap();
    let s = st.lock().unwrap();
    assert_eq!(s.calls.iter().map(|c| c.0).collect::<Vec<_>>(), vec![MediaAction::Toggle], "큐에 남은 조작은 실행하지 않는다");
    assert!(s.dropped, "공급자를 작업 스레드에서 버렸다(누수 없음)");
    drop(s);
    // 종료 뒤 늦은 이벤트(깨우기)는 안전
    if let Some(w) = w {
        w.wake();
    }
}

#[test]
fn notify_only_on_visible_change() {
    let rig = Rig::new(session("Chrome", "곡", PlaybackStatus::Playing, (true, true, true)), None);
    rig.wait_for("첫 읽기", |h| h.snapshot().present);
    let v0 = rig.h().version();
    // 같은 값 — 몇 번 다시 읽어도 알림 번호 그대로
    for _ in 0..5 {
        let before = rig.h().reads();
        rig.h().refresh();
        rig.wait_for("다시 읽기", |h| h.reads() > before);
    }
    assert_eq!(rig.h().version(), v0);
    // 재생 위치가 시각만큼 흘러감(외삽과 같음) → 알림 없음
    {
        let mut s = rig.st.lock().unwrap();
        s.snap.position_ms = Some(11_000);
        s.snap.timeline_updated_unix_ms = Some(1_700_000_010_000);
    }
    let before = rig.h().reads();
    rig.h().refresh();
    rig.wait_for("다시 읽기", |h| h.reads() > before);
    assert_eq!(rig.h().version(), v0, "진행 막대는 화면이 외삽한다");
    // 넘기기(위치 점프) → 알림
    rig.st.lock().unwrap().snap.position_ms = Some(120_000);
    rig.h().refresh();
    rig.wait_for("점프 알림", |h| h.version() > v0);
}

#[test]
fn media_requests_decode_and_reject() {
    let req = |cmd: &str, args: &str| format!(r#"{{"v":1,"id":5,"cmd":"{cmd}","args":{args}}}"#);
    for name in MediaWidgetCommand::NAMES {
        let args = if name == "widgets.media.control" { r#"{"action":"toggle"}"# } else { "{}" };
        let r = MediaWidgetRequest::decode(&req(name, args)).unwrap();
        assert_eq!((r.id, r.command.name()), (5, name));
        assert!(matches!(decode_widget_any(&req(name, args)).unwrap(), WidgetAnyRequest::Media(_)));
        // 기존 위젯 해석기는 여전히 모른다(앱의 빠짐없는 match 를 깨지 않음)
        assert_eq!(WidgetRequest::decode(&req(name, args)).unwrap_err().error.code, ErrorCode::UnsupportedType);
    }
    for a in ["prev", "toggle", "next"] {
        let r = MediaWidgetRequest::decode(&req("widgets.media.control", &format!(r#"{{"action":"{a}"}}"#))).unwrap();
        assert_eq!(r.command, MediaWidgetCommand::Control { action: MediaAction::parse(a).unwrap() });
    }
    for bad in [r#"{}"#, r#"{"action":"play"}"#, r#"{"action":1}"#, r#"{"action":"next","x":1}"#] {
        let e = MediaWidgetRequest::decode(&req("widgets.media.control", bad)).unwrap_err();
        assert_eq!((e.id, e.error.code), (Some(5), ErrorCode::InvalidRequest), "{bad}");
    }
    assert_eq!(MediaWidgetRequest::decode(&req("widgets.media.list", r#"{"x":1}"#)).unwrap_err().error.code, ErrorCode::InvalidRequest);
    assert_eq!(MediaWidgetRequest::decode(&req("widgets.timer.get", "{}")).unwrap_err().error.code, ErrorCode::UnsupportedType);
    assert!(matches!(decode_widget_any(&req("widgets.timer.get", "{}")).unwrap(), WidgetAnyRequest::Widget(_)));
    // 대시보드 다리(decode_any)는 음악 명령을 모른다
    assert!(pcdeck_core::ipc::decode_any(&req("widgets.media.list", "{}")).is_err());
}

#[test]
fn open_youtube_music_only_returns_the_fixed_target() {
    let p = handler::handle(None, MediaWidgetCommand::OpenYoutubeMusic, false);
    assert_eq!(p, MediaWidgetPayload::OpenYoutubeMusic { url: YOUTUBE_MUSIC_URL });
    assert_eq!(p.to_value().get("url").and_then(Value::as_str), Some("https://music.youtube.com"));
}

#[test]
fn outside_text_is_normalised() {
    let t = normalize("\u{202E}  Song\u{0000} e\u{0301} \u{200B}");
    assert_eq!(t.as_str(), "Song \u{00E9}");
    assert_eq!(normalize(&"x".repeat(500)).chars(), text::MAX_CHARS);
    assert_eq!(text::source_label("Chrome"), "Chrome");
    assert_eq!(text::source_label("D:\\some\\where\\tool.exe"), "tool", "경로 앞부분은 버린다");
}

/// 실제 공급자를 한 프로세스에서 세 번 띄웠다 끈다 — **읽기만**(조작 없음, 재생에 영향 없음). 실측 발견: MTA 를 살려 두지 않으면
/// 두 번째 시작의 `RequestAsync` 가 접근 위반으로 프로세스를 죽였다(`gsmtc::keep_mta_alive`). 미디어 세션 서비스가 없는 PC 에서도
/// `available=false` 로 끝나야 한다(패닉 없음).
#[test]
fn real_provider_restarts_in_one_process_read_only() {
    for round in 0..3 {
        let (tx, rx) = mpsc::channel::<()>();
        let h = MediaHandle::start_system(move || {
            let _ = tx.send(());
        })
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while h.reads() == 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "round {round}: 첫 읽기 시간 초과");
            let _ = rx.recv_timeout(left.min(Duration::from_millis(100)));
        }
        let t = Instant::now();
        h.shutdown();
        assert!(t.elapsed() < Duration::from_secs(5), "round {round}: 종료 합류");
    }
}
