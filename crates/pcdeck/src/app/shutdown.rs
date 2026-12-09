//! 종료 — [`quit`](트레이 "종료"·시험 `quit`·`WM_ENDSESSION`)의 창·공급원·단축키·트레이 정리 순서와
//! 메시지 루프가 끝난 뒤의 마지막 정리([`after_loop`] — Claude 훅 수신기 멈춤 포함). 정상 종료 표식은 `safe_mode::mark_clean_exit`.

use super::visibility::close_panel;
use super::{APP, log, with};
use crate::hotkey;
use crate::notify::flow::close_bubble;
use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

pub(super) fn quit() {
    let first = with(|a| {
        if a.quitting {
            return false;
        }
        a.quitting = true;
        true
    });
    if first != Some(true) {
        return;
    }
    close_panel("quit");
    close_bubble("quit");
    crate::modes_ui::flow::close_all();
    crate::dashboard::close(); // 열려 있으면 창·웹뷰를 파괴 (수집기를 멈추기 전 — dashboard_open 을 끄려면 수집기가 필요)
    let parts = with(|a| {
        if let Some(s) = a.supplier.take() {
            s.stop();
        }
        for r in &a.hotkeys {
            hotkey::unregister(a.main, r.id);
        }
        if let Some(t) = a.tray.as_mut() {
            t.remove();
        }
        (a.bar.take(), a.main)
    });
    if let Some((bar_state, main)) = parts {
        if let Some(b) = bar_state {
            // 띠(R7 S6): 창을 부수기 전에 AppBar 등록을 푼다(작업 영역을 바로 돌려준다 — WM_DESTROY 쪽은 두 번째 안전망)
            crate::bar::release_appbar("quit");
            unsafe {
                let _ = DestroyWindow(b.hwnd);
            }
            log("bar-destroyed");
            drop(b);
        }
        unsafe {
            let _ = DestroyWindow(main);
        }
    }
}

/// 메시지 루프가 끝난 뒤 (`run` 의 마지막): 공급원 멈춤·트레이 제거(Drop)·DB 닫기.
pub(super) fn after_loop() {
    // Claude Code 훅 수신기(R4-T2): 파이프를 닫고 남은 거부 집계를 쓴다(중계기는 이후 즉시 "서버 없음"으로 끝남)
    super::startup::stop_claude_receiver();
    // 내 기기(R5-T6): 진행 중 페어링 중단 → 수신 소켓 닫기 → 남은 peer_rejected 집계 기록
    super::startup::stop_peers();
    // 작업 모드: 새 요청을 받지 않고, 진행 중인 적용·되돌리기는 최대 10초 기다린다(넘으면 다음 시작의 복구가 마무리)
    crate::modes_ui::worker::stop();
    // 음악(R7-S2): 미디어 작업 스레드를 멈추고 합류(진행 중 GSMTC 호출이 있으면 최대 3초 — 코어)
    crate::media_ui::shutdown();
    // 구글 캘린더(R7 S4): 작업 스레드를 멈추고 합류(진행 중 요청이 있으면 최대 3초 — 코어)
    crate::calendar_ui::shutdown();
    // 업데이트(R6 S6): 쥔 준비 파일을 놓고 작업 스레드를 멈춘다(내려받기·확인이 진행 중이면 최대 3초 — 코어. 못 끝낸 .part 는 다음 시작 정리가 지운다)
    crate::dashboard::update_job::shutdown();
    let app = APP.with(|c| c.borrow_mut().take());
    if let Some(mut a) = app {
        if let Some(s) = a.supplier.take() {
            s.stop();
        }
        a.tray.take();
        drop(a);
    }
    log("exit");
}
