//! 네이티브 창 전부 다시 그리기 — 화면 언어(`language.rs`, SPEC-R13 D-4)와 화면 테마(`theme_switch.rs`, D-8)가 같은 길을 쓴다.
//!
//! 대상 = 앱이 가진 네이티브 창 전부(`App::own_hwnds` — 막대·덱·알림 말풍선·작업 모드 카드 둘·세션 카드, 주 창 빼고). 그리기는 문구·색을
//! 그때마다 찾으므로(붙잡아 두지 않음) 새 언어·새 테마로 그려진다.
//!
//! `[문서 대조]` RedrawWindow: `RDW_INVALIDATE` = 갱신 영역을 무효화, `RDW_ALLCHILDREN` = 자식 창(덱의 메모 입력 칸)도 포함. 메시지 큐의
//! `WM_PAINT` 로 그려진다 — 이 함수 안에서 바로 그리지 않음(`RDW_UPDATENOW`·`RDW_ERASENOW` 를 주지 않았으므로). 앱 상태 빌림 밖에서 부른다
//! (`app.rs` 머리말 규칙 1).

use super::with;
use crate::win;
use windows::Win32::Graphics::Gdi::{RDW_ALLCHILDREN, RDW_INVALIDATE, RedrawWindow};

/// 다시 그릴 창 — 앱이 가진 창 중 주 창(보이지 않음)·빈 핸들을 빼고, 같은 창은 한 번만.
pub(crate) fn redraw_targets(own: &[isize], main: isize) -> Vec<isize> {
    let mut out: Vec<isize> = Vec::with_capacity(own.len());
    for &h in own {
        if h != 0 && h != main && !out.contains(&h) {
            out.push(h);
        }
    }
    out
}

/// 대상마다 다시 그리기 신호를 한 번 보낸다(보내는 일은 `send` — 실제로는 `RedrawWindow`, 시험은 가짜). 보낸 수를 돌려준다.
pub(crate) fn send_redraw(targets: &[isize], mut send: impl FnMut(isize)) -> usize {
    for &h in targets {
        send(h);
    }
    targets.len()
}

/// 앱이 가진 네이티브 창 전부에 다시 그리기를 보낸다. 돌려주는 값 = 보낸 창 수(빌림 중이면 `None` — 부르는 쪽이 기록).
pub(super) fn redraw_own_windows() -> Option<usize> {
    let (own, main) = with(|a| (a.own_hwnds().into_iter().map(win::raw).collect::<Vec<_>>(), win::raw(a.main)))?;
    let targets = redraw_targets(&own, main);
    // 빌림 밖에서 — RedrawWindow 는 무효화만 하고 그리기는 큐의 WM_PAINT 로 온다
    Some(send_redraw(&targets, |h| unsafe {
        let _ = RedrawWindow(Some(win::from_raw(h)), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN);
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redraw_goes_to_every_native_window_once_but_not_to_the_main_window() {
        // 가짜 창 목록: 주 창 1, 막대 2, 덱 3, 말풍선 4, 카드 5, 같은 창이 두 번(3), 빈 핸들 0
        let own = [1, 2, 3, 4, 5, 3, 0];
        let targets = redraw_targets(&own, 1);
        assert_eq!(targets, vec![2, 3, 4, 5]);
        let mut got = Vec::new();
        let n = send_redraw(&targets, |h| got.push(h));
        assert_eq!(n, 4);
        assert_eq!(got, vec![2, 3, 4, 5], "막대·덱·말풍선·카드에 한 번씩");
        // 창이 주 창뿐이면(막대를 만들지 못한 실행 등) 보낼 곳이 없다
        let mut none = 0;
        assert_eq!(send_redraw(&redraw_targets(&[1], 1), |_| none += 1), 0);
        assert_eq!(none, 0);
    }
}
