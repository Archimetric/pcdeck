//! 조회·편집 모드 명령을 화면 스레드 밖에서 돌리는 작업 스레드 (R2-T3b). 적용·되돌리기 같은 동작은 여기가 아니라
//! 앱의 모드 작업 스레드로 간다(`bridge.rs` 머리말 표, `links::mode_request`).
//!
//! `modes.candidates`·`modes.preview` 는 프로세스 표본과 보호 판정(카메라 대기 최대 1초)을 하고 `modes.save` 는 DB 에
//! 쓴다. 화면 스레드는 막대·패널·대시보드가 함께 쓰므로 거기서 기다리면 막대가 멈춘다. 그래서 다리(`bridge::route`)가
//! 낸 작업표를 스레드 하나에서 돌리고, 응답은 **화면 스레드로 되돌린다** — `PostWebMessageAsString` 은 웹뷰를 만든
//! 스레드에서만 부를 수 있다.
//!
//! - 응답 전달: 작업 스레드는 `(창 세대, 응답 문자열)` 을 대기열에 넣고 대시보드 창에 [`WM_DASH_REPLY`] 를 `PostMessageW`
//!   한다(스레드 사이에 안전한 호출). 창이 이미 닫혔으면 메시지는 사라지고, 창 세대가 다른 응답은 버린다.
//! - 동시에 도는 작업은 [`MAX_IN_FLIGHT`] 개까지 — 넘으면 `BUSY` 응답(페이지가 알아서 다시 묻는다).
//! - 작업 중 패닉은 `INTERNAL` 응답으로 바꾼다(페이지가 8초 기다리지 않게).
//! - 저장·삭제가 성공한 응답에는 표시가 붙어 화면 스레드가 꺼낼 때 막대·패널·트레이를 다시 읽게 한다(R2-T3c).

use super::bridge::{JobReply, ModeJob};
use crate::win;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// 대시보드 창에 보내는 "작업 스레드가 응답을 대기열에 넣었다" 신호 (이 창의 메시지 — 다른 창과 겹쳐도 무관).
pub const WM_DASH_REPLY: u32 = WM_APP + 0x31;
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
        replies().push((generation, reply));
        // SAFETY: 창 핸들은 창 세대로 걸러진다 — 이미 닫혀 있으면 PostMessageW 가 실패할 뿐이다.
        let _ = unsafe { PostMessageW(Some(win::from_raw(hwnd_raw)), WM_DASH_REPLY, WPARAM(0), LPARAM(0)) };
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

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(text: &str, presets_changed: bool) -> JobReply {
        JobReply { text: text.into(), presets_changed }
    }

    #[test]
    fn drain_keeps_only_the_current_generation_but_reports_any_preset_change() {
        replies().push((1, reply("old", true)));
        replies().push((2, reply("now", false)));
        assert_eq!(drain(2), (vec!["now".to_owned()], true), "이전 창의 저장도 막대·패널에는 반영");
        assert_eq!(drain(2), (Vec::new(), false), "꺼낸 것은 다시 나오지 않는다");
    }
}
