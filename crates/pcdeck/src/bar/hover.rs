//! 막대 머무르기 판정(순수 — 시험 대상). 창 프로시저(`on_mouse_move`·`WM_MOUSELEAVE`)는 이 결과대로 Win32 를 부르기만 한다.
//!
//! 불변식: `tracking` 이 참인 동안에는 반드시 떠남 알림(`TrackMouseEvent(TME_LEAVE)`)이 걸려 있다. 떠남 알림만이
//! `tracking` 을 거짓으로 되돌리므로, 알림 없이 참이 되면 막대 위 머무르기가 다시는 덱을 열지 못한다.

/// 포인터가 막대 위에서 움직였을 때 할 일.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoverStep {
    /// 새 `BarState::tracking`
    pub tracking: bool,
    /// 떠남 알림(`TME_LEAVE`)을 건다
    pub arm_leave: bool,
    /// 머무르기 타이머(`TIMER_HOVER`)를 건다
    pub start_timer: bool,
}

/// 막대 위 움직임 한 번. `panel_open` = 지금 덱이 열려 있는가 — 또는 막대를 누르고 있는가(R-047 끌기: 누르는 동안·끄는 동안은 머무르기로
/// 덱을 열지 않는다. 떠남 알림은 그대로 건다 — 불변식은 끌기와 무관하다).
///
/// 들어올 때(`tracking` 거짓 → 참)는 덱이 열려 있어도 떠남 알림을 건다 — 머무르기 타이머만 덱이 닫혀 있을 때 건다.
/// 그래서 덱이 열린 채 막대로 들어왔다가 덱이 닫히면, 포인터가 한 번 벗어났다 다시 들어와야 머무르기가 다시 걸린다.
pub fn on_move(tracking: bool, panel_open: bool) -> HoverStep {
    if tracking {
        return HoverStep { tracking: true, arm_leave: false, start_timer: false };
    }
    HoverStep { tracking: true, arm_leave: true, start_timer: !panel_open }
}

/// 떠남 알림을 받았을 때의 새 `tracking`.
pub fn on_leave() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 창 쪽을 흉내 낸다: 떠남 알림은 걸어 둔 경우에만 온다.
    #[derive(Default)]
    struct Sim {
        tracking: bool,
        leave_armed: bool,
        timers: u32,
    }

    impl Sim {
        fn moved(&mut self, panel_open: bool) {
            let s = on_move(self.tracking, panel_open);
            self.tracking = s.tracking;
            self.leave_armed |= s.arm_leave;
            self.timers += u32::from(s.start_timer);
            assert!(!self.tracking || self.leave_armed, "tracking 이 참인데 떠남 알림이 없다(굳음)");
        }

        /// 포인터가 막대를 벗어남 — 알림이 걸려 있을 때만 창이 받는다.
        fn left(&mut self) {
            if self.leave_armed {
                self.leave_armed = false;
                self.tracking = on_leave();
            }
        }
    }

    #[test]
    fn entering_with_the_deck_closed_arms_leave_and_timer() {
        assert_eq!(on_move(false, false), HoverStep { tracking: true, arm_leave: true, start_timer: true });
    }

    #[test]
    fn repeated_moves_while_tracking_arm_nothing_again() {
        for open in [false, true] {
            assert_eq!(on_move(true, open), HoverStep { tracking: true, arm_leave: false, start_timer: false });
        }
    }

    #[test]
    fn entering_with_the_deck_open_still_arms_leave_but_no_timer() {
        let s = on_move(false, true);
        assert!(s.tracking && s.arm_leave && !s.start_timer, "{s:?}");
    }

    #[test]
    fn leave_resets_tracking() {
        assert!(!on_leave());
    }

    /// 덱 열림 중 막대로 다시 들어옴 → 덱 닫힘 → 막대를 벗어났다 다시 들어오면 머무르기 타이머가 다시 걸린다.
    #[test]
    fn reentry_while_deck_open_does_not_latch_hover() {
        let mut sim = Sim::default();
        sim.moved(false); // ① 막대에 들어옴(덱 닫힘) — 타이머로 덱이 열린다
        assert_eq!(sim.timers, 1);
        sim.left(); // ② 덱으로 내려감
        sim.moved(true); // ③ 덱이 열린 채 막대로 다시 올라옴
        sim.moved(true);
        // ④ 막대를 눌러 덱을 닫음 → ⑤ 막대를 벗어났다가 다시 들어와 머무름
        sim.left();
        sim.moved(false);
        assert_eq!(sim.timers, 2, "덱을 닫은 뒤 다시 들어오면 머무르기가 다시 걸려야 한다");
        assert!(sim.tracking && sim.leave_armed);
    }

    /// R-047: 막대를 누른 채(끄는 동안) 들어오고 움직여도 머무르기 타이머는 걸지 않고, 떠남 알림은 건다(굳지 않음). 놓은 뒤 벗어났다 다시
    /// 들어오면 머무르기가 다시 걸린다.
    #[test]
    fn pressing_suppresses_hover_open_but_keeps_the_leave_invariant() {
        let mut sim = Sim::default();
        sim.moved(true); // 누른 채 들어옴(끌기 — 창이 커서를 따라 움직인다)
        sim.moved(true);
        assert_eq!(sim.timers, 0);
        assert!(sim.tracking && sim.leave_armed);
        sim.left();
        sim.moved(false);
        assert_eq!(sim.timers, 1);
    }
}
