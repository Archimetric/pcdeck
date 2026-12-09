//! IF-09 위젯 명령 (03 §5.10 "위젯" 행 — `widgets.timer.*`, `widgets.notes.*`, R2b). 처리는 [`crate::widgets::handler`].
//!
//! | 명령 | 인자 | 응답 `ok` |
//! |---|---|---|
//! | `widgets.timer.get` | 없음 | `{timer: null \| 타이머, now_ms}` |
//! | `widgets.timer.start` | `minutes`(1~180, 기본 25) | 같은 모양 |
//! | `widgets.timer.pause` · `resume` · `cancel` | 없음 | 같은 모양 |
//! | `widgets.notes.list` | `limit`(1~50, 기본 10) | `{notes:[{id, body, pinned, created_at_ms, updated_at_ms}]}` |
//! | `widgets.notes.save` | `body`(문자열) | `{note:{id, chars, created_at_ms}}` — **본문을 되돌려 보내지 않는다** |
//!
//! 타이머 값 = `{id, duration_ms, started_at_ms, ends_at_ms, remaining_ms, state}` (`remaining_ms` = 응답 시점 남은 시간).
//!
//! **메모 본문이 실리는 응답은 `widgets.notes.list` 하나다.** 화면(패널)이 부르는 명령이고, 개요(`overview.*`)·진단 응답에는
//! 메모 개수도 싣지 않는다(F-10.2·F-17.2). 대시보드 다리(`decode_any`)는 이 묶음을 모른다 — 대시보드에 메모 화면이 없다.
//! `Debug` 출력에는 본문 대신 글자 수만 나온다([`crate::widgets::notes::Note`]).
//!
//! 봉투는 [`super::request::decode_envelope`] 와 같다. 응답은 `Response::ok(id, Payload::Widget(p))`.
//!
//! **음악 `widgets.media.*`(R7 S2)** 는 별도 형식 [`MediaWidgetRequest`]·[`MediaWidgetPayload`] 다(아래 "음악" 절 — 이유 포함).
//! 응답 봉투는 `Response::ok(id, Payload::Storage(p.to_value()))`(값 그대로 싣는 기존 변형 — `Payload` 에 변형을 더하지 않는다).

use super::modes::{only_keys, opt_u32};
use super::request::{RequestError, envelope};
use crate::error::{CoreError, ErrorCode};
use crate::json::{Object, Value};
use crate::widgets::notes::{LIST_DEFAULT, LIST_MAX, Note};
use crate::widgets::timer::{DEFAULT_MINUTES, MAX_MINUTES, MIN_MINUTES, Timer};
use std::fmt;

#[derive(Clone, PartialEq, Eq)]
pub enum WidgetCommand {
    TimerGet,
    TimerStart { minutes: u32 },
    TimerPause,
    TimerResume,
    TimerCancel,
    NotesList { limit: u32 },
    NotesSave { body: String },
}

/// 본문을 찍지 않는다 (`NotesSave` 는 글자 수만).
impl fmt::Debug for WidgetCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WidgetCommand::NotesSave { body } => write!(f, "NotesSave {{ body_chars: {} }}", body.chars().count()),
            WidgetCommand::TimerStart { minutes } => write!(f, "TimerStart {{ minutes: {minutes} }}"),
            WidgetCommand::NotesList { limit } => write!(f, "NotesList {{ limit: {limit} }}"),
            other => f.write_str(other.name()),
        }
    }
}

impl WidgetCommand {
    pub const NAMES: [&'static str; 7] = [
        "widgets.timer.get",
        "widgets.timer.start",
        "widgets.timer.pause",
        "widgets.timer.resume",
        "widgets.timer.cancel",
        "widgets.notes.list",
        "widgets.notes.save",
    ];

    pub fn name(&self) -> &'static str {
        match self {
            WidgetCommand::TimerGet => "widgets.timer.get",
            WidgetCommand::TimerStart { .. } => "widgets.timer.start",
            WidgetCommand::TimerPause => "widgets.timer.pause",
            WidgetCommand::TimerResume => "widgets.timer.resume",
            WidgetCommand::TimerCancel => "widgets.timer.cancel",
            WidgetCommand::NotesList { .. } => "widgets.notes.list",
            WidgetCommand::NotesSave { .. } => "widgets.notes.save",
        }
    }

    /// 메모 묶음인가 (응답·요청에 본문이 있을 수 있다 — 기록할 때 JSON 원문을 남기지 않는다).
    pub fn is_notes(&self) -> bool {
        matches!(self, WidgetCommand::NotesList { .. } | WidgetCommand::NotesSave { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WidgetRequest {
    pub id: i64,
    pub command: WidgetCommand,
}

impl WidgetRequest {
    /// `widgets.*` 명령 해석 (다른 명령이면 `UNSUPPORTED_TYPE`).
    pub fn decode(text: &str) -> Result<WidgetRequest, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        super::tools::refuse_off_dashboard(id, &cmd, &args)?; // 대시보드 전용 문지기(R12 M-6)
        let command = parse(&cmd, &args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(WidgetRequest { id, command })
    }
}

fn parse(cmd: &str, args: &Object) -> Result<WidgetCommand, CoreError> {
    match cmd {
        "widgets.timer.get" | "widgets.timer.pause" | "widgets.timer.resume" | "widgets.timer.cancel" => {
            only_keys(args, &[])?;
            Ok(match cmd {
                "widgets.timer.get" => WidgetCommand::TimerGet,
                "widgets.timer.pause" => WidgetCommand::TimerPause,
                "widgets.timer.resume" => WidgetCommand::TimerResume,
                _ => WidgetCommand::TimerCancel,
            })
        }
        "widgets.timer.start" => {
            only_keys(args, &["minutes"])?;
            let minutes = opt_u32(args, "minutes", DEFAULT_MINUTES)?;
            if !(MIN_MINUTES..=MAX_MINUTES).contains(&minutes) {
                return Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.minutes_range").with("min_minutes", MIN_MINUTES.to_string()).with("max_minutes", MAX_MINUTES.to_string())));
            }
            Ok(WidgetCommand::TimerStart { minutes })
        }
        "widgets.notes.list" => {
            only_keys(args, &["limit"])?;
            let limit = opt_u32(args, "limit", LIST_DEFAULT)?;
            if !(1..=LIST_MAX).contains(&limit) {
                return Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.limit_list_max").with("list_max", LIST_MAX.to_string())));
            }
            Ok(WidgetCommand::NotesList { limit })
        }
        "widgets.notes.save" => {
            only_keys(args, &["body"])?;
            match args.get("body") {
                Some(Value::String(s)) => Ok(WidgetCommand::NotesSave { body: s.clone() }),
                _ => Err(CoreError::invalid_text("request.body_string")),
            }
        }
        _ => Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    }
}

/// 위젯 명령 결과.
#[derive(Clone, PartialEq, Eq)]
pub enum WidgetPayload {
    /// 타이머 명령 — 지금(또는 방금 바뀐) 진행 중 타이머. 진행 중이 없으면 None
    Timer { timer: Option<Timer>, now_ms: i64 },
    Notes(Vec<Note>),
    NoteSaved { id: i64, chars: usize, created_at_ms: i64 },
}

/// 본문을 찍지 않는다.
impl fmt::Debug for WidgetPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WidgetPayload::Timer { timer, now_ms } => f.debug_struct("Timer").field("timer", timer).field("now_ms", now_ms).finish(),
            WidgetPayload::Notes(n) => f.debug_tuple("Notes").field(n).finish(),
            WidgetPayload::NoteSaved { id, chars, created_at_ms } => {
                f.debug_struct("NoteSaved").field("id", id).field("chars", chars).field("created_at_ms", created_at_ms).finish()
            }
        }
    }
}

fn timer_value(t: &Timer, now_ms: i64) -> Value {
    Value::object([
        ("id", Value::from(t.id)),
        ("duration_ms", Value::from(t.duration_ms)),
        ("started_at_ms", Value::from(t.started_at_ms)),
        ("ends_at_ms", Value::from(t.ends_at_ms)),
        ("remaining_ms", Value::from(t.remaining_at(now_ms))),
        ("state", Value::from(t.state.as_str())),
    ])
}

fn note_value(n: &Note) -> Value {
    Value::object([
        ("id", Value::from(n.id)),
        ("body", Value::from(n.body.as_str())),
        ("pinned", Value::from(n.pinned)),
        ("created_at_ms", Value::from(n.created_at_ms)),
        ("updated_at_ms", Value::from(n.updated_at_ms)),
    ])
}

// ---------------- 음악 `widgets.media.*` (R7 S2, F-10.3) ----------------
//
// | 명령 | 인자 | 응답 `ok` |
// |---|---|---|
// | `widgets.media.list` | 없음 | `{media:{available, present, source_label, title, artist, title_masked, status, status_label, can_prev, can_toggle, can_next, position_ms, duration_ms, timeline_updated_unix_ms, session_count}, last_control: null \| {ticket, action, result, message}}` |
// | `widgets.media.control` | `action`(`prev`/`toggle`/`next`) | `{queued: bool, ticket: n \| null, reason: null \| "debounced" \| "stopped"}` — 결과는 변경 알림 뒤 `list` 의 `last_control` |
// | `widgets.media.open_youtube_music` | 없음 | `{url: "https://music.youtube.com"}` — 코어는 아무것도 열지 않는다(앱의 링크 규칙) |
//
// 위 [`WidgetCommand`]·[`WidgetPayload`] 에 변형을 더하지 않고 묶음을 나눴다 — 앱 크레이트(`app/test_control.rs`)가
// `WidgetPayload` 를 빠짐없이 match 하고, 코어 `widgets::handler` 가 `WidgetCommand` 를 빠짐없이 match 한다(R7 S2 범위 밖 파일).
// 그래서 [`WidgetRequest::decode`] 는 지금처럼 `widgets.media.*` 를 `UNSUPPORTED_TYPE` 로 돌려주고, 음악은 [`MediaWidgetRequest`]
// 가 받는다. 두 묶음을 한 입구로 받으려면 [`decode_widget_any`].
//
// **곡 제목이 실리는 응답은 `widgets.media.list` 하나다**(F-10.3 ⑤) — [`MediaWidgetCommand::carries_title`]. 기록할 때 JSON
// 원문을 남기지 않는다(메모와 같은 규칙). 발표 모드(`presentation=true`)면 제목·아티스트가 "●●●" 로 나간다.

use crate::media::{ControlOutcome, MediaAction, MediaSnapshot, Queued};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaWidgetCommand {
    List,
    Control { action: MediaAction },
    OpenYoutubeMusic,
}

impl MediaWidgetCommand {
    pub const NAMES: [&'static str; 3] = ["widgets.media.list", "widgets.media.control", "widgets.media.open_youtube_music"];

    pub fn name(&self) -> &'static str {
        match self {
            MediaWidgetCommand::List => "widgets.media.list",
            MediaWidgetCommand::Control { .. } => "widgets.media.control",
            MediaWidgetCommand::OpenYoutubeMusic => "widgets.media.open_youtube_music",
        }
    }

    /// 응답에 곡 제목이 실리는가(기록할 때 JSON 원문을 남기지 않는다).
    pub fn carries_title(&self) -> bool {
        matches!(self, MediaWidgetCommand::List)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaWidgetRequest {
    pub id: i64,
    pub command: MediaWidgetCommand,
}

impl MediaWidgetRequest {
    /// `widgets.media.*` 해석(다른 명령이면 `UNSUPPORTED_TYPE`).
    pub fn decode(text: &str) -> Result<MediaWidgetRequest, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        super::tools::refuse_off_dashboard(id, &cmd, &args)?; // 대시보드 전용 문지기(R12 M-6)
        let command = parse_media(&cmd, &args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(MediaWidgetRequest { id, command })
    }
}

fn parse_media(cmd: &str, args: &Object) -> Result<MediaWidgetCommand, CoreError> {
    match cmd {
        "widgets.media.list" => {
            only_keys(args, &[])?;
            Ok(MediaWidgetCommand::List)
        }
        "widgets.media.open_youtube_music" => {
            only_keys(args, &[])?;
            Ok(MediaWidgetCommand::OpenYoutubeMusic)
        }
        "widgets.media.control" => {
            only_keys(args, &["action"])?;
            match args.get("action").and_then(Value::as_str).and_then(MediaAction::parse) {
                Some(action) => Ok(MediaWidgetCommand::Control { action }),
                None => Err(CoreError::invalid_text("request.media_action_values")),
            }
        }
        _ => Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    }
}

/// 위젯 두 묶음(타이머·메모 / 음악) 중 하나.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WidgetAnyRequest {
    Widget(WidgetRequest),
    Media(MediaWidgetRequest),
}

/// `widgets.media.*` 면 음악 묶음, 그 밖은 [`WidgetRequest::decode`] 그대로.
pub fn decode_widget_any(text: &str) -> Result<WidgetAnyRequest, RequestError> {
    match envelope(text) {
        Ok((_, cmd, _)) if cmd.starts_with("widgets.media.") => MediaWidgetRequest::decode(text).map(WidgetAnyRequest::Media),
        _ => WidgetRequest::decode(text).map(WidgetAnyRequest::Widget),
    }
}

/// 음악 명령 결과. `Debug` 에 곡 제목이 없다(스냅숏의 `Debug` 가 글자 수만 낸다).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaWidgetPayload {
    List { snapshot: MediaSnapshot, last_control: Option<ControlOutcome>, presentation: bool },
    Control(Queued),
    OpenYoutubeMusic { url: &'static str },
}

fn opt_u64(v: Option<u64>) -> Value {
    Value::from(v.map(|n| i64::try_from(n).unwrap_or(i64::MAX)))
}

fn media_value(s: &MediaSnapshot, presentation: bool) -> Value {
    Value::object([
        ("available", Value::from(s.available)),
        ("present", Value::from(s.present)),
        ("source_label", Value::from(s.source_label.as_str())),
        ("title", Value::from(s.display_title(presentation))),
        ("artist", Value::from(s.display_artist(presentation))),
        ("title_masked", Value::from(presentation && !s.title.is_empty())),
        ("status", Value::from(s.status.as_str())),
        ("status_label", Value::from(s.status.label_text().map(|t| t.now()))),
        ("status_label_ko", Value::from(s.status.label_ko())),
        ("can_prev", Value::from(s.can(MediaAction::Prev))),
        ("can_toggle", Value::from(s.can(MediaAction::Toggle))),
        ("can_next", Value::from(s.can(MediaAction::Next))),
        ("position_ms", opt_u64(s.position_ms)),
        ("duration_ms", opt_u64(s.duration_ms)),
        ("timeline_updated_unix_ms", Value::from(s.timeline_updated_unix_ms)),
        ("session_count", Value::from(s.session_count)),
    ])
}

impl MediaWidgetPayload {
    pub fn to_value(&self) -> Value {
        match self {
            MediaWidgetPayload::List { snapshot, last_control, presentation } => Value::object([
                ("media", media_value(snapshot, *presentation)),
                (
                    "last_control",
                    last_control.map_or(Value::Null, |c| {
                        Value::object([
                            ("ticket", Value::from(i64::try_from(c.ticket).unwrap_or(i64::MAX))),
                            ("action", Value::from(c.action.as_str())),
                            ("result", Value::from(c.result.as_str())),
                            ("message", Value::from(c.result.message_text().map(|t| t.now()))),
                            ("message_ko", Value::from(c.result.message_ko())),
                        ])
                    }),
                ),
            ]),
            MediaWidgetPayload::Control(q) => {
                let (queued, ticket, reason) = match q {
                    Queued::Queued { ticket } => (true, Some(i64::try_from(*ticket).unwrap_or(i64::MAX)), None),
                    Queued::Debounced => (false, None, Some("debounced")),
                    Queued::Stopped => (false, None, Some("stopped")),
                };
                Value::object([
                    ("queued", Value::from(queued)),
                    ("ticket", Value::from(ticket)),
                    ("reason", Value::from(reason)),
                ])
            }
            MediaWidgetPayload::OpenYoutubeMusic { url } => Value::object([("url", Value::from(*url))]),
        }
    }
}

impl WidgetPayload {
    pub fn to_value(&self) -> Value {
        match self {
            WidgetPayload::Timer { timer, now_ms } => Value::object([
                ("timer", timer.as_ref().map_or(Value::Null, |t| timer_value(t, *now_ms))),
                ("now_ms", Value::from(*now_ms)),
            ]),
            WidgetPayload::Notes(list) => Value::object([("notes", Value::Array(list.iter().map(note_value).collect()))]),
            WidgetPayload::NoteSaved { id, chars, created_at_ms } => Value::object([(
                "note",
                Value::object([
                    ("id", Value::from(*id)),
                    ("chars", Value::from(i64::try_from(*chars).unwrap_or(i64::MAX))),
                    ("created_at_ms", Value::from(*created_at_ms)),
                ]),
            )]),
        }
    }
}
