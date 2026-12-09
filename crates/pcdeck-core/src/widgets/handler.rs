//! 위젯 명령 처리기 — IF-09 `widgets.*` 를 [`super::timer`]·[`super::notes`] 로 잇는다. 화면(패널)과 시험 제어가 같은 입구를 쓴다.
//!
//! 타이머 명령은 무엇이든 **먼저 [`super::timer::take_expired`]** 를 돌린다. 그래서 종료 시각이 지난 타이머에 [일시정지]를
//! 눌러도 먼저 `done` 으로 마감되고, 마감된 것은 [`Handled::expired`] 로 부르는 쪽에 넘어가 만료 알림이 한 번 뜬다.

use super::notes::{self, NoteError};
use super::timer::{self, Timer, TimerError};
use crate::error::{CoreError, ErrorCode};
use crate::ipc::widgets::{WidgetCommand, WidgetPayload};
use rusqlite::Connection;

/// 처리 결과 + 이번에 `done` 으로 마감한 타이머(만료 알림 대상).
#[derive(Debug)]
pub struct Handled {
    pub result: Result<WidgetPayload, CoreError>,
    pub expired: Vec<Timer>,
}

fn timer_err(e: TimerError) -> CoreError {
    match e {
        TimerError::Db(_) => CoreError::new(ErrorCode::Internal),
        other => CoreError::invalid_msg(other.msg()),
    }
}

fn note_err(e: NoteError) -> CoreError {
    match e {
        NoteError::Db(_) => CoreError::new(ErrorCode::Internal),
        other => CoreError::invalid_msg(other.msg()),
    }
}

fn db_err(_: rusqlite::Error) -> CoreError {
    CoreError::new(ErrorCode::Internal)
}

pub fn handle(conn: &Connection, cmd: &WidgetCommand, now_ms: i64) -> Handled {
    let timer_cmd = !cmd.is_notes();
    let expired = if timer_cmd {
        match timer::take_expired(conn, now_ms) {
            Ok(v) => v,
            Err(e) => return Handled { result: Err(db_err(e)), expired: Vec::new() },
        }
    } else {
        Vec::new()
    };
    let result = match cmd {
        WidgetCommand::TimerGet => timer::active(conn).map_err(db_err),
        WidgetCommand::TimerStart { minutes } => timer::start(conn, *minutes, now_ms).map(Some).map_err(timer_err),
        // 일시정지·재개는 바뀐 진행 중 타이머를, 취소는 진행 중 없음(None)을 돌려준다 — 화면은 응답 하나로 다시 그린다
        WidgetCommand::TimerPause => timer::pause(conn, now_ms).map(Some).map_err(timer_err),
        WidgetCommand::TimerResume => timer::resume(conn, now_ms).map(Some).map_err(timer_err),
        WidgetCommand::TimerCancel => timer::cancel(conn, now_ms).map(|_| None).map_err(timer_err),
        WidgetCommand::NotesList { limit } => {
            return Handled { result: notes::list(conn, *limit).map(WidgetPayload::Notes).map_err(db_err), expired };
        }
        WidgetCommand::NotesSave { body } => {
            let r = notes::save(conn, body, now_ms).map(|n| WidgetPayload::NoteSaved {
                id: n.id,
                chars: n.body.chars().count(),
                created_at_ms: n.created_at_ms,
            });
            return Handled { result: r.map_err(note_err), expired };
        }
    };
    Handled { result: result.map(|timer| WidgetPayload::Timer { timer, now_ms }), expired }
}
