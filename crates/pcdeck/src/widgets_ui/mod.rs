//! 위젯 화면 (R2b — F-10.1 타이머·F-10.2 메모): 막대 ⑤ 자리, 패널 위젯 칸, 끝남 알림. UI 스레드에서만.
//!
//! | 파일 | 책임 |
//! |---|---|
//! | `mod.rs` | 상태(`WidgetUi`)·흐름: 시작 때 읽기·만료 확인, 패널 버튼·Enter → 코어 처리기, 분 경계 깨우기, 끝남 알림 |
//! | `model.rs` | 순수 계산: 막대 글자·패널 글자·버튼·끝남 표시 기간 (단위 시험) |
//! | `note_edit.rs` | 메모 입력 칸(시스템 EDIT, 한글 IME)·초점·가림 |
//!
//! ## 코어로 가는 길
//! 패널 버튼·Enter·시험 제어(`widget req …`)는 모두 [`run`] 하나로 core `widgets::handler::handle`(IF-09 `widgets.*` 처리기)에
//! 들어간다. 화면 쪽 DB 연결(`App::db`)을 쓴다 — 행이 사람 손으로만 생겨 작업 스레드가 필요 없다.
//!
//! ## 다시 그리기 — 분 경계에서만 (상주·CPU)
//! 막대는 "남은 N분"(올림)이 바뀌는 순간에만 다시 그린다. 주 창 타이머 [`WIDGET_TIMER`] 를 **다음 표시 변화 시각**(최대 1분,
//! 마지막 1분이면 종료 시각)에 한 번 걸고, 울리면 다시 계산·다시 건다. 1초 타이머는 없다. 잠자기 뒤처럼 타이머가 늦게 울려도
//! 값은 벽시계로 다시 계산하므로 틀리지 않고, 개요 수신(5초)마다 메모리 안 값으로 "종료 시각 지났나" 만 본다(DB 안 읽음).
//!
//! ## 끝남 알림 — 한 번
//! 코어 `timer::take_expired` 가 `running → done` 을 바꾼 행만 돌려준다 → 그 행마다 [`on_expired`] 한 번: 막대 ⑤ "타이머 끝"(주의 색,
//! 발표 모드면 글자 없는 색 점) 5분 + 말풍선(기존 알림 말풍선 길 — 발표 모드면 말풍선 없음, F-01.15). 앱이 꺼져 있던 사이에 끝났으면
//! 다음 시작의 [`init`] 이 같은 길로 한 번 알린다. 그다음 시작에는 행이 이미 `done` 이라 아무것도 없다(AC-50).
//! 끝남 표시의 탈출구: 말풍선 [닫기], 타이머 버튼, 5분 경과(래치 없음 — 차단 래치 플레이북).
//!
//! ## 메모 본문이 가지 않는 곳
//! events.log 에는 메모 id·글자 수만 쓴다. 시험 제어 `widget req` 의 메모 응답은 JSON 원문 대신 개수만 기록하고, `dump` 의 패널 창
//! 텍스트에서는 최근 메모 본문을 표시로 바꿔 적는다([`redact`]). `Note`·`WidgetPayload` 의 `Debug` 는 코어가 본문을 뺀다.

pub mod model;
pub mod note_edit;

use crate::app::{self, log, with};
use model::{BarTimer, DoneFlag, WidgetPanel};
use pcdeck_core::error::CoreError;
use pcdeck_core::ipc::widgets::{WidgetCommand, WidgetPayload};
use pcdeck_core::widgets::notes::{self, Note};
use pcdeck_core::widgets::timer::{self, Timer};
use pcdeck_core::widgets::handler;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

/// 주 창 타이머 번호 (다음 표시 변화 시각에 한 번)
pub const WIDGET_TIMER: usize = 5;
/// 분 경계를 확실히 넘긴 뒤 울리도록 더하는 여유
const WAKE_SLACK_MS: i64 = 50;
/// `WM_APP_WIDGET` 의 wParam — 메모 저장(Enter)
pub const ACT_NOTE_SAVE: usize = 1;
/// dump 에서 메모 본문 대신 쓰는 표시
pub const REDACTED: &str = "(메모 본문 — 기록 안 함)"; // text-exempt: 시험 dump 표시(시험 하네스가 대조)

#[derive(Debug, Default)]
pub struct WidgetUi {
    /// 진행 중 타이머 (코어 응답으로만 바뀐다)
    pub timer: Option<Timer>,
    pub done: Option<DoneFlag>,
    /// 최근 메모 1개 (패널 한 줄 — `Debug` 는 본문 없음)
    pub latest_note: Option<Note>,
    pub note_status: Option<model::NoteStatus>,
    /// 패널을 닫을 때 저장하지 않은 입력 칸 글자 (메모리에만)
    pub draft: String,
    /// 시작 때 읽기에 성공했다 (실패하면 패널 위젯 버튼을 그리지 않는다)
    pub available: bool,
    /// 입력 칸에 지금 걸린 가림 상태 (발표 모드와 다르면 맞춘다)
    pub edit_masked: Option<bool>,
}

impl WidgetUi {
    pub fn bar_view(&self, masked: bool, now_ms: i64) -> Option<BarTimer> {
        model::bar_timer(self.timer.as_ref(), self.done.as_ref(), masked, now_ms)
    }

    pub fn panel_view(&self, masked: bool, now_ms: i64) -> WidgetPanel {
        if !self.available {
            return WidgetPanel::default();
        }
        model::panel(self.timer.as_ref(), self.done.as_ref(), self.latest_note.as_ref(), self.note_status.as_ref(), masked, now_ms)
    }

    pub fn done_live_for(&self, timer_id: i64, now_ms: i64) -> bool {
        self.done.is_some_and(|d| d.timer_id == timer_id && d.live(now_ms))
    }

    /// 다음에 깨어날 때까지 ms (표시 변화·끝남 표시 만료 중 이른 것). 없으면 None.
    pub fn next_wake_ms(&self, now_ms: i64) -> Option<i64> {
        let a = self.timer.as_ref().and_then(|t| t.ms_until_display_change(now_ms));
        let b = self.done.filter(|d| d.live(now_ms)).map(|d| (d.until_ms - now_ms).max(1));
        match (a, b) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (x, y) => x.or(y),
        }
    }

    /// 메모리 값만으로 "지금 할 일이 있나" (개요 수신마다 — DB 안 읽음).
    pub fn needs_wake(&self, now_ms: i64) -> bool {
        self.timer.as_ref().is_some_and(|t| t.is_due(now_ms)) || self.done.is_some_and(|d| !d.live(now_ms))
    }

    /// 시험 덤프 한 줄 (메모 본문 없음).
    pub fn describe(&self, now_ms: i64) -> String {
        format!(
            "dump widgets available={} timer={:?} remaining_ms={:?} display_min={:?} done={:?} next_wake_ms={:?} note_latest={:?} note_status={:?} draft_chars={} edit_masked={:?}",
            self.available,
            self.timer.as_ref().map(|t| (t.id, t.state.as_str(), t.duration_ms, t.started_at_ms, t.ends_at_ms)),
            self.timer.as_ref().map(|t| t.remaining_at(now_ms)),
            self.timer.as_ref().map(|t| t.display_minutes(now_ms)),
            self.done,
            self.next_wake_ms(now_ms),
            self.latest_note.as_ref().map(|n| (n.id, n.body.chars().count())),
            self.note_status,
            self.draft.chars().count(),
            self.edit_masked
        )
    }
}

/// `dump` 등 기록용: 글에서 최근 메모 본문을 [`REDACTED`] 로 바꾼다.
pub fn redact(text: &str, w: &WidgetUi) -> String {
    match w.latest_note.as_ref().map(|n| n.body.as_str()).filter(|b| !b.is_empty()) {
        Some(body) => text.replace(body, REDACTED),
        None => text.to_owned(),
    }
}

/// 시작 때 (막대를 만든 뒤): 진행 중 타이머·최근 메모를 읽고, 꺼져 있던 사이에 끝난 타이머를 한 번 알린다.
pub fn init(reason: &str) {
    let r = with(|a| {
        let c = a.db.conn();
        let t = timer::active(c);
        let n = notes::latest(c);
        match (t, n) {
            (Ok(t), Ok(n)) => {
                a.widgets.timer = t;
                a.widgets.latest_note = n;
                a.widgets.available = true;
                Ok(a.widgets.describe(pcdeck_core::now_ms()))
            }
            (Err(e), _) | (_, Err(e)) => Err(e.to_string()),
        }
    });
    match r {
        Some(Ok(line)) => log(&format!("widgets-init reason={reason} {}", line.trim_start_matches("dump widgets "))),
        Some(Err(e)) => log(&format!("widgets-init-failed reason={reason} err={e} - no widget area in the deck")),
        None => {}
    }
    check_expired(reason);
    app::refresh();
    reschedule();
}

/// 종료 시각이 지난 타이머를 마감하고, 마감된 것마다 한 번 알린다.
pub fn check_expired(reason: &str) {
    let expired = with(|a| {
        if !a.widgets.available {
            return Vec::new();
        }
        timer::take_expired(a.db.conn(), pcdeck_core::now_ms()).unwrap_or_else(|e| {
            log(&format!("timer-expire-check-failed err={e}"));
            Vec::new()
        })
    })
    .unwrap_or_default();
    for t in expired {
        on_expired(&t, reason);
    }
}

/// 타이머 하나가 끝났다 (한 번만 불린다 — 머리말).
fn on_expired(t: &Timer, reason: &str) {
    let now = pcdeck_core::now_ms();
    let flag = DoneFlag::new(t, now);
    with(|a| {
        if a.widgets.timer.as_ref().is_some_and(|x| x.id == t.id) {
            a.widgets.timer = None;
        }
        a.widgets.done = Some(flag);
    });
    log(&format!(
        "timer-expired id={} minutes={} ends_at_ms={} late_ms={} reason={reason}",
        t.id,
        flag.minutes,
        t.ends_at_ms,
        now.saturating_sub(t.ends_at_ms)
    ));
    crate::notify::flow::show_bubble(app::PendingBubble {
        id: t.id,
        source: crate::notify::model::BubbleSource::Timer { minutes: flag.minutes },
        reminder: false,
    });
    app::refresh();
    reschedule();
}

/// 끝남 표시 지우기 (말풍선 [닫기]·타이머 버튼).
pub fn ack_done(reason: &str) {
    let had = with(|a| a.widgets.done.take().is_some()).unwrap_or(false);
    if had {
        log(&format!("timer-done-ack reason={reason}"));
        app::refresh();
        reschedule();
    }
}

/// 다음 표시 변화 시각에 주 창 타이머를 건다(없으면 끈다).
pub fn reschedule() {
    let Some((wake, main)) = with(|a| (a.widgets.next_wake_ms(pcdeck_core::now_ms()), a.main)) else { return };
    unsafe {
        match wake {
            Some(ms) => {
                let delay = u32::try_from(ms.saturating_add(WAKE_SLACK_MS)).unwrap_or(u32::MAX).max(1);
                SetTimer(Some(main), WIDGET_TIMER, delay, None);
            }
            None => {
                let _ = KillTimer(Some(main), WIDGET_TIMER);
            }
        }
    }
}

/// 주 창 `WIDGET_TIMER` — 표시가 바뀌는 시각 또는 끝나는 시각.
pub fn on_wake() {
    let main = with(|a| a.main);
    if let Some(m) = main {
        unsafe {
            let _ = KillTimer(Some(m), WIDGET_TIMER);
        }
    }
    check_expired("timer");
    let now = pcdeck_core::now_ms();
    let cleared = with(|a| {
        if a.widgets.done.is_some_and(|d| !d.live(now)) {
            a.widgets.done = None;
            return true;
        }
        false
    });
    if cleared == Some(true) {
        log("timer-done-cleared reason=shown_5min");
    }
    app::refresh();
    reschedule();
}

/// 개요 수신(5초)마다: 메모리 값만 보고 늦은 깨우기가 필요하면 (잠자기 뒤 등).
pub fn on_feed_tick() {
    if with(|a| a.widgets.needs_wake(pcdeck_core::now_ms())) == Some(true) {
        on_wake();
    }
}

/// 위젯 명령 하나 (패널 버튼·Enter·시험 제어 공통 입구). 결과는 기록용으로 돌려준다.
pub fn run(cmd: WidgetCommand, origin: &str) -> Option<Result<WidgetPayload, CoreError>> {
    let now = pcdeck_core::now_ms();
    let name = cmd.name();
    let out = with(|a| {
        let h = handler::handle(a.db.conn(), &cmd, now);
        let w = &mut a.widgets;
        match (&cmd, &h.result) {
            (WidgetCommand::NotesSave { .. }, Ok(WidgetPayload::NoteSaved { id, chars, .. })) => {
                w.latest_note = notes::latest(a.db.conn()).ok().flatten();
                w.note_status = Some(model::NoteStatus::Saved);
                w.draft.clear();
                log(&format!("note-saved id={id} chars={chars} origin={origin}"));
            }
            (WidgetCommand::NotesSave { .. }, Err(e)) => {
                w.note_status = Some(model::NoteStatus::Failed(e.clone()));
                log(&format!("note-save-rejected code={} msg={} origin={origin}", e.code.as_str(), e.message_ko));
            }
            (_, Ok(WidgetPayload::Timer { timer, .. })) => {
                w.timer = timer.clone();
                // 타이머를 다시 만지면 앞선 끝남 표시는 본 것으로 친다
                if w.done.take().is_some() {
                    log("timer-done-ack reason=timer_command");
                }
                log(&format!(
                    "timer-command cmd={name} origin={origin} result={:?}",
                    timer.as_ref().map(|t| (t.id, t.state.as_str(), t.duration_ms, t.ends_at_ms, t.remaining_at(now)))
                ));
            }
            (_, Ok(_)) => {}
            (_, Err(e)) => {
                log(&format!("timer-command-rejected cmd={name} origin={origin} code={} msg={}", e.code.as_str(), e.message_ko));
            }
        }
        h
    })?;
    for t in &out.expired {
        on_expired(t, "command");
    }
    app::refresh();
    reschedule();
    Some(out.result)
}

/// 패널 위젯 버튼.
pub fn on_panel_button(b: crate::panel::model::PanelButton) {
    use crate::panel::model::PanelButton as B;
    match b {
        B::TimerStart(m) => {
            run(WidgetCommand::TimerStart { minutes: m }, "panel");
        }
        B::TimerPause => {
            run(WidgetCommand::TimerPause, "panel");
        }
        B::TimerResume => {
            run(WidgetCommand::TimerResume, "panel");
        }
        B::TimerCancel => {
            run(WidgetCommand::TimerCancel, "panel");
        }
        B::NoteSave => save_note("panel_button"),
        _ => {}
    }
}

/// 입력 칸의 글자를 저장한다 ([저장]·Enter). 성공하면 칸을 비운다.
pub fn save_note(origin: &str) {
    let Some(edit) = note_edit::current() else {
        return log(&format!("note-save-skipped origin={origin} (no input box - the deck is closed)"));
    };
    let body = note_edit::text(edit); // 앱 상태를 빌리지 않은 채로 (WM_GETTEXT)
    let ok = matches!(run(WidgetCommand::NotesSave { body }, origin), Some(Ok(_)));
    if ok && note_edit::current() == Some(edit) {
        note_edit::set_text(edit, "");
    }
}

/// `WM_APP_WIDGET` (입력 칸 Enter 등).
pub fn on_app_message(act: usize) {
    if act == ACT_NOTE_SAVE {
        save_note("enter");
    }
}

/// 패널을 만든 직후: 입력 칸을 만들고 저장하지 않은 글자를 되돌린다. **앱 상태를 빌리지 않은 채로** 부른다.
pub fn on_panel_created(panel: windows::Win32::Foundation::HWND) {
    let Some(Some((rect, font, hinst, draft, masked))) = with(|a| {
        if !a.widgets.available {
            return None;
        }
        let p = a.panel.as_ref().filter(|p| p.hwnd == panel)?;
        let font = p.note_font();
        let th = {
            let dc = crate::win::ScreenDc::new();
            crate::win::text_height(dc.0, font)
        };
        let rect = crate::panel::model::note_edit_rect(&p.layout, th);
        // 글꼴 개체는 패널 상태가 갖고 있다(패널 창과 함께 사라짐 — 입력 칸은 그 자식이라 먼저 파괴된다)
        Some((rect, font.0, a.hinst, a.widgets.draft.clone(), a.presentation_active))
    }) else {
        return;
    };
    match note_edit::create(panel, hinst, rect, font, &draft, masked) {
        Ok(edit) => {
            with(|a| a.widgets.edit_masked = Some(masked));
            log(&format!(
                "note-edit-created hwnd=0x{:x} rect={} draft_chars={} masked={masked}",
                crate::win::raw(edit),
                crate::win::rect_str(&rect),
                draft.chars().count()
            ));
        }
        Err(e) => log(&format!("note-edit-create-failed {e}")),
    }
}

/// 패널을 파괴하기 직전: 저장하지 않은 글자를 메모리에 남기고 입력 칸을 잊는다. **앱 상태를 빌리지 않은 채로** 부른다.
pub fn on_panel_closing() {
    let Some(edit) = note_edit::current() else { return };
    let text = note_edit::text(edit);
    note_edit::forget(edit);
    with(|a| {
        a.widgets.draft = text;
        a.widgets.edit_masked = None;
        a.widgets.note_status = None;
    });
}

/// 발표 모드가 바뀌었으면 입력 칸 가림을 맞춘다 (`app::refresh` 끝에서 — 빌림 밖).
pub fn sync_note_mask() {
    let Some(edit) = note_edit::current() else { return };
    let Some(Some(want)) = with(|a| {
        let want = a.presentation_active;
        (a.widgets.edit_masked != Some(want)).then_some(want)
    }) else {
        return;
    };
    note_edit::set_masked(edit, want);
    with(|a| a.widgets.edit_masked = Some(want));
    log(&format!("note-edit-mask masked={want}"));
}
