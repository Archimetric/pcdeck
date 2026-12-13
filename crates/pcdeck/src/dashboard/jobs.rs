//! 조회·편집 모드 명령을 화면 스레드 밖에서 돌리는 작업 스레드 (R2-T3b). 적용·되돌리기 같은 동작은 여기가 아니라
//! 앱의 모드 작업 스레드로 간다(`bridge.rs` 머리말 표, `links::mode_request`).
//!
//! `modes.candidates`·`modes.preview` 는 프로세스 표본과 보호 판정(카메라 대기 최대 1초)을 하고 `modes.save` 는 DB 에
//! 쓴다. 화면 스레드는 막대·패널·대시보드가 함께 쓰므로 거기서 기다리면 막대가 멈춘다. 그래서 다리(`bridge::route`)가
//! 낸 작업표를 스레드 하나에서 돌리고, 응답은 **화면 스레드로 되돌린다** — `PostWebMessageAsString` 은 웹뷰를 만든
//! 스레드에서만 부를 수 있다.
//!
//! - 응답 전달: 작업 스레드는 `(창 세대, 응답 문자열)` 을 대기열에 넣고 대시보드 창에 [`WM_DASH_REPLY`] 를 `PostMessageW`
//!   한다(스레드 사이에 안전한 호출). 창 세대가 다른 응답은 버린다(지우고). 창이 이미 닫혀 게시가 실패하면 주 창에
//!   [`WM_APP_DASH_JOBS`] 를 보내 주 창이 대기열을 정리한다 — 닫힌 뒤 끝난 저장도 막대·패널에 반영되고, 버리는 응답은 지워지고,
//!   Claude 연결 기록도 DB 에 쓰인다. 창이 파괴될 때(`teardown`)도 같은 신호를 한 번 보낸다(대기 중이던 `WM_DASH_REPLY` 가 창과 함께 사라지므로).
//! - 동시에 도는 작업은 [`MAX_IN_FLIGHT`] 개까지 — 넘으면 `BUSY` 응답(페이지가 알아서 다시 묻는다).
//! - 작업 중 패닉은 `INTERNAL` 응답으로 바꾼다(페이지가 8초 기다리지 않게).
//! - 저장·삭제가 성공한 응답에는 표시가 붙어 화면 스레드가 꺼낼 때 막대·패널·트레이를 다시 읽게 한다(R2-T3c).

use super::bridge::{JobReply, ModeJob};
use crate::win;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// 대시보드 창에 보내는 "작업 스레드가 응답을 대기열에 넣었다" 신호 (이 창의 메시지 — 다른 창과 겹쳐도 무관).
pub const WM_DASH_REPLY: u32 = WM_APP + 0x31;
/// 주 창에 보내는 "대시보드 창이 받지 못한 작업 응답을 정리하라" 신호 (주 창 메시지 번호 — `app/main_window.rs` 의 `WM_APP + 1..16` 다음).
pub const WM_APP_DASH_JOBS: u32 = WM_APP + 17;
pub const MAX_IN_FLIGHT: usize = 4;

static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);
static REPLIES: Mutex<Vec<(u64, JobReply)>> = Mutex::new(Vec::new());

fn replies() -> std::sync::MutexGuard<'static, Vec<(u64, JobReply)>> {
    REPLIES.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// 끝나면 진행 중 수를 내린다(패닉이어도).
struct Slot;

impl Drop for Slot {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
    }
}

/// 작업표를 작업 스레드에 맡긴다. 맡기지 못하면 곧바로 보낼 응답을 돌려준다.
pub(super) fn submit(job: ModeJob, generation: u64, hwnd_raw: isize) -> Option<String> {
    // 나의 기록 내보내기(R7 S7): 저장 위치를 고르기 전이면 스레드를 만들지 않고 맡긴다 — 대화상자는 웹 메시지 처리 밖(창 메시지)에서
    // 열고, 고른 뒤 이 함수로 다시 들어온다(`history_job.rs` 머리말)
    if job.needs_save_dialog() {
        return super::history_job::park(job, generation, hwnd_raw);
    }
    if IN_FLIGHT.fetch_add(1, Ordering::SeqCst) >= MAX_IN_FLIGHT {
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
        return Some(job.busy_reply());
    }
    // 스레드가 시작되지 못하면 job 이 클로저와 함께 사라지므로 실패 응답은 미리 만들어 둔다.
    let failed = job.failed_reply();
    let on_spawn_error = failed.clone();
    let name = job.command_name();
    let spawned = std::thread::Builder::new().name("pcdeck-dash-modes".into()).spawn(move || {
        let _slot = Slot;
        let reply = catch_unwind(AssertUnwindSafe(|| job.run()))
            .unwrap_or(JobReply { text: failed, presets_changed: false });
        queue_and_announce(generation, reply, win::from_raw(hwnd_raw), crate::app::main_hwnd());
    });
    match spawned {
        Ok(_) => None,
        Err(e) => {
            // 클로저(와 Slot)가 만들어지지 않았으므로 여기서 내린다
            IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
            crate::app::log(&format!("dashboard-mode-job-spawn-failed cmd={name} err={e}"));
            Some(on_spawn_error)
        }
    }
}

/// 작업 스레드: 응답을 대기열에 넣고 대시보드 창(`dash`)에 [`WM_DASH_REPLY`] 를 보낸다. 창이 이미 닫혀 게시가 실패하면 주 창(`main`)에
/// [`WM_APP_DASH_JOBS`] 를 보내 주 창이 대기열을 정리하게 한다(응답을 대기열에 둔 채 잊지 않게 — 닫힌 뒤 끝난 저장도 막대·패널에 반영).
/// 반환 = 대시보드 창에 보냈나.
fn queue_and_announce(generation: u64, reply: JobReply, dash: HWND, main: HWND) -> bool {
    replies().push((generation, reply));
    // SAFETY: 창 핸들은 창 세대로 걸러진다 — 이미 닫혀 있으면 PostMessageW 가 실패할 뿐이다.
    let posted = unsafe { PostMessageW(Some(dash), WM_DASH_REPLY, WPARAM(0), LPARAM(0)) }.is_ok();
    if !posted {
        post_settle_to(main);
    }
    posted
}

/// 화면 스레드: 대기열에서 지금 창 세대의 응답을 꺼낸다(다른 세대 것은 페이지에 보내지 않는다). 반환: (보낼 응답들,
/// 모드 목록이 바뀌었나 — 세대와 무관하게, 창이 닫힌 뒤 끝난 저장도 막대·패널에 반영해야 한다).
pub(super) fn drain(generation: u64) -> (Vec<String>, bool) {
    let all = std::mem::take(&mut *replies());
    let changed = all.iter().any(|(_, r)| r.presets_changed);
    let mut out = Vec::with_capacity(all.len());
    for (g, mut r) in all {
        if g == generation {
            out.push(r.text);
        } else {
            // 보내지 않고 버리는 응답도 지운다(코드가 든 응답일 수 있다 — R5-T8b, T8 발견 1).
            pcdeck_core::peers::crypto::wipe_string(&mut r.text);
        }
    }
    (out, changed)
}

/// 화면 스레드: 열린 창 세대(`None` = 창 없음 — 모든 응답을 지우고 버린다)로 대기열을 꺼낸다. 창 세대는 1부터라 0 은 어느 응답과도 같지 않다.
pub(super) fn drain_for(open_generation: Option<u64>) -> (Vec<String>, bool) {
    drain(open_generation.unwrap_or(0))
}

/// 주 창(`main`)에 [`WM_APP_DASH_JOBS`] 를 보낸다(어느 스레드에서든). 주 창이 아직 없으면(시작 전·시험 — 빈 핸들) 아무 일 없음
/// (빈 핸들로 게시하면 부른 스레드의 대기열로 가 버린다).
pub(super) fn post_settle_to(main: HWND) {
    if main.is_invalid() {
        return;
    }
    // SAFETY: 주 창은 앱 수명 동안 산다 — 실패하면(종료 중) 대기열은 프로세스와 함께 끝난다.
    let _ = unsafe { PostMessageW(Some(main), WM_APP_DASH_JOBS, WPARAM(0), LPARAM(0)) };
}

/// 시험 도구: 작업 응답 대기열은 프로세스 하나에 하나라 그것을 만지는 시험(이 파일·`dashboard`·`app::main_window`)끼리 줄 세운다.
/// 화면에 뜨지 않는 메시지 전용 창(`HWND_MESSAGE`)으로 주 창·대시보드 창 자리를 대신한다.
#[cfg(test)]
pub(crate) mod test_support {
    use super::{JobReply, replies};
    use std::sync::Mutex;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE, MSG, PM_REMOVE, PeekMessageW, WINDOW_EX_STYLE, WINDOW_STYLE};
    use windows::core::w;

    pub fn lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn push(generation: u64, text: &str, presets_changed: bool) {
        replies().push((generation, JobReply { text: text.into(), presets_changed }));
    }

    pub fn queued() -> usize {
        replies().len()
    }

    pub fn clear() {
        let _ = super::drain(0);
    }

    /// 메시지 전용 창 — 만든 스레드의 메시지 대기열에 붙는다. 놓으면 파괴한다.
    pub struct MessageWindow(pub HWND);

    impl MessageWindow {
        pub fn new() -> Self {
            // SAFETY: 시스템 클래스 STATIC 으로 부모 HWND_MESSAGE 아래 보이지 않는 창을 만든다.
            let hwnd = unsafe {
                CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None)
            }
            .unwrap_or_else(|e| panic!("message-only window: {e}"));
            Self(hwnd)
        }

        /// 이 창에 `msg` 가 게시돼 있으면 꺼내고 true.
        pub fn take_posted(&self, msg: u32) -> bool {
            let mut m = MSG::default();
            // SAFETY: 이 스레드가 만든 창의 대기열만 본다.
            unsafe { PeekMessageW(&mut m, Some(self.0), msg, msg, PM_REMOVE) }.as_bool()
        }
    }

    impl Drop for MessageWindow {
        fn drop(&mut self) {
            // SAFETY: 이 스레드가 만든 창이다(이미 파괴됐으면 실패할 뿐).
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(text: &str, presets_changed: bool) -> JobReply {
        JobReply { text: text.into(), presets_changed }
    }

    use super::test_support::{MessageWindow, lock};

    #[test]
    fn a_reply_for_a_closed_window_asks_the_main_window_to_settle_the_queue() {
        let _g = lock();
        let _ = drain(0);
        let main = MessageWindow::new();
        let dash = MessageWindow::new();
        let closed = dash.0;
        drop(dash); // 대시보드 창이 닫혔다
        assert!(!queue_and_announce(3, reply("saved", true), closed, main.0), "닫힌 창에는 보내지 못한다");
        assert!(main.take_posted(WM_APP_DASH_JOBS), "주 창이 대기열을 정리하라는 신호를 받는다");
        assert_eq!(super::test_support::queued(), 1, "응답은 주 창이 꺼낼 때까지 대기열에 있다");
        let _ = drain(0);
    }

    #[test]
    fn a_reply_for_an_open_window_goes_to_it_and_not_to_the_main_window() {
        let _g = lock();
        let _ = drain(0);
        let main = MessageWindow::new();
        let dash = MessageWindow::new();
        assert!(queue_and_announce(1, reply("now", false), dash.0, main.0));
        assert!(dash.take_posted(WM_DASH_REPLY));
        assert!(!main.take_posted(WM_APP_DASH_JOBS), "창이 받으면 주 창은 정리하지 않는다");
        let _ = drain(0);
    }

    #[test]
    fn closed_window_settle_reports_the_preset_change_and_sends_nothing() {
        let _g = lock();
        let _ = drain(0);
        // 창이 닫힌 뒤 끝난 저장(모드 목록 바뀜)과 코드가 든 응답
        replies().push((3, reply("saved", true)));
        replies().push((3, reply("{\"code\":\"123456\"}", false)));
        assert_eq!(drain_for(None), (Vec::new(), true), "창이 없으면 보내지 않지만 모드 목록 바뀜은 알린다");
        assert!(replies().is_empty(), "대기열에 남기지 않는다");
    }

    #[test]
    fn main_window_settle_message_does_not_collide_with_main_window_messages() {
        use crate::app::{WM_APP_BUBBLE, WM_APP_CALENDAR, WM_APP_CLAUDE, WM_APP_CLOSE_PANEL, WM_APP_MEDIA, WM_APP_MODE_UI, WM_APP_RELAYOUT, WM_APP_WIDGET};
        let taken = [WM_APP_BUBBLE, WM_APP_CALENDAR, WM_APP_CLAUDE, WM_APP_CLOSE_PANEL, WM_APP_MEDIA, WM_APP_MODE_UI, WM_APP_RELAYOUT, WM_APP_WIDGET];
        assert!(!taken.contains(&WM_APP_DASH_JOBS));
        // 주 창 메시지는 WM_APP + 1..16 (main_window.rs — 16 = 화면 테마)
        assert!(WM_APP_DASH_JOBS > WM_APP + 16);
        assert_ne!(WM_APP_DASH_JOBS, super::super::update_job::WM_APP_UPDATE);
        assert_ne!(WM_APP_DASH_JOBS, WM_DASH_REPLY);
    }

    #[test]
    fn drain_keeps_only_the_current_generation_but_reports_any_preset_change() {
        let _g = lock();
        let _ = drain(0);
        replies().push((1, reply("old", true)));
        replies().push((2, reply("now", false)));
        assert_eq!(drain(2), (vec!["now".to_owned()], true), "이전 창의 저장도 막대·패널에는 반영");
        assert_eq!(drain(2), (Vec::new(), false), "꺼낸 것은 다시 나오지 않는다");
    }
}
