//! `close_app` — 최상위 창에 정상 종료 요청(`WM_CLOSE`)만 보낸다 (F-02.5·F-02.6·F-00.16).
//!
//! 공식 문서 대조(2026-11-09, MicrosoftDocs/sdk-api `nf-winuser-postmessagew`·`nf-winuser-enumwindows`):
//! - `PostMessageW` 는 큐에 넣고 바로 돌아온다(상대가 처리할 때까지 기다리지 않는다 → 막대가 멈추지 않음).
//! - Vista 부터 UIPI: 무결성이 같거나 낮은 프로세스의 창에만 보낼 수 있고, 막히면 마지막 오류 **5**(접근 거부)
//!   → `elevated_process` 로 거부한다(관리자 권한을 요청하지 않는다, F-00.7).
//! - `EnumWindows` 는 최상위 창만 열거한다(자식 창 제외). 소유자가 있는 창(대화상자·도구 창)은 소유자와 함께
//!   닫히므로 요청은 **보이는·소유자 없는** 창에만 보낸다.
//!
//! 기준 상태 미리보기의 "보이는 창이 있는가"([`windowed_pids`], R-048 — 2026-12-22 대조, sdk-api `nf-winuser-iswindowvisible`·
//! `ne-dwmapi-dwmwindowattribute`):
//! - `IsWindowVisible` 은 `WS_VISIBLE` 스타일만 본다 — 화면에 안 보여도 참일 수 있다.
//! - `DWMWA_CLOAKED`(Windows 8 부터)는 창이 가려진(cloaked) 이유를 준다: 1 앱, 2 셸, 4 소유자에게서 물려받음, 0 = 가려지지 않음.
//!   멈춰 둔 스토어 앱·입력기 창처럼 스타일만 "보임" 인 창을 이것으로 뺀다. 읽지 못하면 안 보이는 것으로 본다. 다른 가상
//!   데스크톱의 창도 가려진 창으로 읽혀 빠질 것으로 본다(추정 — 이 문서에는 없고 실제로 확인하지 못했다).
//!
//! 판정: 창 있는 인스턴스가 모두 끝나면 성공. `timeout_ms` 가 지나면 거부 — 그동안 그 프로세스에 **새** 최상위
//! 창이 보였으면 `dialog_suspected`(확인 창 추정, 휴리스틱 — 문구가 "추정"), 아니면 `timeout`. 창이 하나도
//! 없으면 `no_window`. 어떤 경우에도 강제 종료로 넘어가지 않는다(I5).

use super::procs::{has_exited, open_checked};
use crate::collector::os::{OwnedHandle, win32_code};
use crate::modes::os::{ActFail, Instance};
use crate::modes::types::reason;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Threading::PROCESS_SYNCHRONIZE;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};
use windows::core::BOOL;

/// 보이는 최상위 창 한 개.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TopWindow {
    pub hwnd: isize,
    pub pid: u32,
    pub owned: bool,
}

struct EnumCtx<'a> {
    /// `None` = 모든 프로세스
    pids: Option<&'a [u32]>,
    out: Vec<TopWindow>,
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: lparam 은 top_windows 가 넘긴 &mut EnumCtx 이고 EnumWindows 가 끝날 때까지 살아 있다.
    let ctx = unsafe { &mut *(lparam.0 as *mut EnumCtx<'_>) };
    let mut pid = 0u32;
    // SAFETY: hwnd 는 EnumWindows 가 준 창, pid 는 지역 변수.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    // SAFETY: 위와 같다.
    if ctx.pids.is_none_or(|p| p.contains(&pid)) && unsafe { IsWindowVisible(hwnd) }.as_bool() {
        // SAFETY: 위와 같다. 소유자가 없으면 Err 또는 NULL.
        let owned = unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok_and(|h| !h.is_invalid());
        ctx.out.push(TopWindow { hwnd: hwnd.0 as isize, pid, owned });
    }
    BOOL(1)
}

/// 이 프로세스들의 보이는 최상위 창.
pub fn top_windows(pids: &[u32]) -> Vec<TopWindow> {
    enum_windows(Some(pids)).0
}

/// 반환: (창들, 끝까지 훑었는가).
fn enum_windows(pids: Option<&[u32]>) -> (Vec<TopWindow>, bool) {
    let mut ctx = EnumCtx { pids, out: Vec::new() };
    // SAFETY: 콜백은 ctx 를 이 호출 동안만 쓴다.
    let done = unsafe { EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut EnumCtx<'_> as isize)) }.is_ok();
    (ctx.out, done)
}

/// 가려지지(cloaked) 않았는가. 읽지 못하면 거짓.
fn uncloaked(hwnd: isize) -> bool {
    let mut cloaked = u32::MAX;
    // SAFETY: 출력은 DWORD 하나(4바이트)이고 이 스택에 있다. 창이 그 사이 사라졌으면 오류로 돌아온다.
    let r = unsafe {
        DwmGetWindowAttribute(
            HWND(hwnd as *mut _),
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
    };
    r.is_ok() && cloaked == 0
}

/// 화면에 실제로 보이는·소유자 없는 최상위 창을 가진 프로세스 번호(중복 없음). [`close`] 가 요청을 보내는 창의 부분집합이다.
pub fn windowed_pids() -> Result<Vec<u32>, ActFail> {
    let (windows, done) = enum_windows(None);
    if !done {
        return Err(ActFail::new(reason::OS_ERROR));
    }
    let mut pids: Vec<u32> = windows.iter().filter(|w| !w.owned && uncloaked(w.hwnd)).map(|w| w.pid).collect();
    pids.sort_unstable();
    pids.dedup();
    Ok(pids)
}

pub(super) fn close(instances: &[Instance], timeout_ms: u32) -> Result<(), ActFail> {
    // 1. 번호 + 생성 시각으로 연다(번호 재사용 방지). 관리자 프로세스는 열리지 않는다 → 거부.
    let mut live: Vec<(u32, OwnedHandle)> = Vec::new();
    for inst in instances {
        match open_checked(inst.pid, inst.created, PROCESS_SYNCHRONIZE) {
            Ok(h) => live.push((inst.pid, h)),
            Err(f) if f.reason == reason::TARGET_GONE => {}
            Err(f) if f.reason == reason::ACCESS_DENIED => {
                return Err(ActFail { reason: reason::ELEVATED_PROCESS, code: f.code });
            }
            Err(f) => return Err(f),
        }
    }
    if live.is_empty() {
        return Err(ActFail::new(reason::TARGET_GONE));
    }
    let pids: Vec<u32> = live.iter().map(|(p, _)| *p).collect();

    // 2. 보이는 소유자 없는 창 = 닫기 요청을 받을 창
    let initial = top_windows(&pids);
    let mains: Vec<TopWindow> = initial.iter().copied().filter(|w| !w.owned).collect();
    if mains.is_empty() {
        return Err(ActFail::new(reason::NO_WINDOW));
    }
    let windowed: Vec<u32> = {
        let mut v: Vec<u32> = mains.iter().map(|w| w.pid).collect();
        v.dedup();
        v
    };

    // 3. 정상 종료 요청
    for w in &mains {
        // SAFETY: hwnd 는 방금 열거한 창 값(이미 사라졌으면 오류로 돌아올 뿐), 메시지 인자는 0.
        let posted = unsafe { PostMessageW(Some(HWND(w.hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Err(e) = posted {
            let code = win32_code(e.code().0 as u32);
            if code == 5 {
                return Err(ActFail { reason: reason::ELEVATED_PROCESS, code: Some(5) });
            }
            // 창이 그 사이 사라진 경우(1400 잘못된 창 핸들)는 넘어간다 — 끝났는지는 아래에서 본다
            if code != 1400 {
                return Err(ActFail::os(code));
            }
        }
    }

    // 4. 기다림 — 창 있던 인스턴스가 모두 끝나면 성공
    let deadline = Instant::now() + Duration::from_millis(u64::from(timeout_ms));
    let mut dialog = false;
    loop {
        let all_exited = live.iter().filter(|(p, _)| windowed.contains(p)).all(|(_, h)| has_exited(h));
        if all_exited {
            return Ok(());
        }
        if !dialog {
            dialog = top_windows(&pids).iter().any(|w| !initial.iter().any(|i| i.hwnd == w.hwnd));
        }
        if Instant::now() >= deadline {
            return Err(ActFail::new(if dialog { reason::DIALOG_SUSPECTED } else { reason::TIMEOUT }));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
