//! 막대 끌기 판정 (R-047 — 크기 조정·옆으로 옮기기). Win32 호출 없는 순수 계산(단위 시험 대상) — 창 프로시저(`bar::mod`)는 이 결과대로
//! `SetCapture`·`SetWindowPos`·설정 저장을 부르기만 한다.
//!
//! - 누른 자리([`zone_at`]): 알약 왼쪽·오른쪽 가장자리 = 폭, 아래 가장자리 = 높이, 아래 두 모서리 = 둘 다, 그 밖(가운데) = 옆으로 옮기기.
//!   띠는 아래 가장자리(높이)만 — 폭·위치는 띠에 쓰지 않는다. 음성 대조군 창(`--test-wide-window`)은 끌지 않는다([`Zone::ClickOnly`]).
//! - 끌기 시작 = 누른 자리에서 시스템 끌기 문턱(`SM_CXDRAG`·`SM_CYDRAG` — "the number of pixels on either side of a mouse-down point that the
//!   mouse pointer can move before a drag operation begins", GetSystemMetrics 문서)을 **넘게** 움직였을 때. 넘지 않고 놓으면 보통 클릭
//!   ([`Release::Click`]) — 덱 열기/닫기·Claude 칩은 R-047 이전처럼 그대로 동작한다(누를 때가 아니라 놓을 때 실행).
//! - 옮기기: 위 변은 모니터 맨 위에 붙은 채 가로로만, 모니터 밖으로 나가지 않는다. 크기: 높이 18~40 DIP, 폭은 그 높이의 최소 폭
//!   (`layout::min_width_px` — 핵심 내용이 잘리지 않는 폭) ~ 900 DIP·모니터 폭.
//! - 결과는 언제나 설정 모양([`BarSize`] — DIP·천분율)으로 낸다. 화면 사각형은 그 값으로 `layout::pill_geometry` 가 만든다 — 끄는 동안 보이는
//!   막대 = 놓을 때 저장하는 값 = 다음 배치(배율·모니터가 바뀌어도)가 만드는 막대.

use super::layout::{self, BarShape, BarSize};
use crate::win::px;
use pcdeck_core::settings::defs::{BAR_HEIGHT_MAX_DIP, BAR_HEIGHT_MIN_DIP, BAR_WIDTH_MAX_DIP, BAR_WIDTH_MIN_DIP};
use windows::Win32::Foundation::{POINT, RECT};

/// 왼쪽·오른쪽 가장자리 잡는 폭 (DIP — 막대 높이와 무관, 배율만 따른다). 막대 폭의 1/4 을 넘지 않는다.
pub const EDGE_DIP: f64 = 6.0;
/// 아래 가장자리 잡는 높이 (DIP). 막대 높이의 1/3 을 넘지 않는다(18 DIP 막대에서도 가운데가 남는다).
pub const BOTTOM_EDGE_DIP: f64 = 5.0;

/// 누른 자리의 뜻.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// 가운데 — 옆으로 옮기기
    Move,
    Left,
    Right,
    Bottom,
    BottomLeft,
    BottomRight,
    /// 끌지 않는다(띠의 가운데·음성 대조군) — 놓으면 클릭
    ClickOnly,
}

impl Zone {
    fn left_edge(self) -> bool {
        matches!(self, Zone::Left | Zone::BottomLeft)
    }

    /// 시험에서만 쓴다([`Self::resizes`]).
    #[cfg(test)]
    fn right_edge(self) -> bool {
        matches!(self, Zone::Right | Zone::BottomRight)
    }

    fn bottom_edge(self) -> bool {
        matches!(self, Zone::Bottom | Zone::BottomLeft | Zone::BottomRight)
    }

    /// 크기 조정 자리인가 (가리키면 크기 조정 커서를 보인다 — 가운데는 보통 화살표, 옮기는 동안만 이동 커서)
    #[cfg(test)]
    pub fn resizes(self) -> bool {
        self.left_edge() || self.right_edge() || self.bottom_edge()
    }
}

/// 창 좌표 (x, y) 가 어느 자리인가. `w`·`h` = 보이는 막대 폭·높이(px), `dpi` = 지금 DPI.
pub fn zone_at(shape: BarShape, x: i32, y: i32, w: i32, h: i32, dpi: u32) -> Zone {
    let ex = px(dpi, EDGE_DIP).min(w / 4).max(1);
    let ey = px(dpi, BOTTOM_EDGE_DIP).min(h / 3).max(1);
    let bottom = y >= h - ey;
    if shape == BarShape::Strip {
        return if bottom { Zone::Bottom } else { Zone::ClickOnly };
    }
    let left = x < ex;
    let right = x >= w - ex;
    match (left, right, bottom) {
        (true, _, true) => Zone::BottomLeft,
        (_, true, true) => Zone::BottomRight,
        (true, _, false) => Zone::Left,
        (_, true, false) => Zone::Right,
        (false, false, true) => Zone::Bottom,
        (false, false, false) => Zone::Move,
    }
}

/// 누른 자리에서 끌기 문턱을 넘었는가 — 문턱과 **같으면** 아직 클릭이다(문서: 그만큼은 움직여도 끌기가 시작되지 않는다).
pub fn exceeded(start: POINT, now: POINT, cx: i32, cy: i32) -> bool {
    (now.x - start.x).abs() > cx.max(0) || (now.y - start.y).abs() > cy.max(0)
}

/// 왼쪽 버튼을 누르고 있는 동안의 상태 (누름 ~ 놓음·취소).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Press {
    pub zone: Zone,
    /// 누른 순간 커서 (화면 좌표)
    pub cursor: POINT,
    /// 누른 자리 (창 좌표 x — 클릭으로 끝나면 Claude 칩 판정에 쓴다)
    pub client_x: i32,
    /// 누른 순간 막대 창 사각형 (화면 좌표 — 알약이면 보이는 알약 그대로)
    pub rect: RECT,
    pub dpi: u32,
    /// 막대가 놓인 모니터 사각형
    pub monitor: RECT,
    pub shape: BarShape,
    /// 누른 순간의 설정 (취소하면 이 값으로 돌아간다 — 설정은 놓을 때만 쓴다)
    pub base: BarSize,
    /// 문턱을 넘어 끌기가 시작됐다
    pub dragging: bool,
    /// 마지막으로 화면에 낸 값 (없음 = 아직 바꾼 적 없음)
    pub last: Option<BarSize>,
}

/// 움직임 한 번의 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// 이번 움직임으로 끌기가 시작됐다 (덱 닫기·머무르기 타이머 끄기)
    pub began: bool,
    /// 새로 낼 값 (지난번과 같으면 None — 창을 다시 옮기지 않는다)
    pub changed: Option<BarSize>,
}

/// 놓았을 때 할 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Release {
    /// 끌지 않았다 — 보통 클릭(창 좌표 x)
    Click { x: i32 },
    /// 끌어서 값이 바뀌었다 — 한 번 저장
    Commit(BarSize),
    /// 끌었지만 처음 값 그대로 — 할 일 없음
    Unchanged,
}

impl Press {
    #[allow(clippy::too_many_arguments)]
    pub fn new(zone: Zone, cursor: POINT, client_x: i32, rect: RECT, dpi: u32, monitor: RECT, shape: BarShape, base: BarSize) -> Press {
        Press { zone, cursor, client_x, rect, dpi, monitor, shape, base: base.clamped(), dragging: false, last: None }
    }

    /// 커서가 `now`(화면 좌표)로 움직였다. `threshold` = (SM_CXDRAG, SM_CYDRAG), `min_w` = 높이(DIP) → 그 높이의 최소 폭(px).
    pub fn on_move(&mut self, now: POINT, threshold: (i32, i32), min_w: impl Fn(u32) -> i32) -> Step {
        let mut began = false;
        if !self.dragging {
            if self.zone == Zone::ClickOnly || !exceeded(self.cursor, now, threshold.0, threshold.1) {
                return Step { began: false, changed: None };
            }
            self.dragging = true;
            began = true;
        }
        let next = propose(self, now, min_w);
        let changed = (self.last.unwrap_or(self.base) != next).then_some(next);
        if changed.is_some() {
            self.last = Some(next);
        }
        Step { began, changed }
    }

    /// 버튼을 놓았다.
    pub fn on_release(&self) -> Release {
        if !self.dragging {
            return Release::Click { x: self.client_x };
        }
        match self.last {
            Some(s) if s != self.base => Release::Commit(s),
            _ => Release::Unchanged,
        }
    }

    /// 취소(Esc·오른쪽 버튼·캡처 잃음)할 때 화면을 처음 값으로 되돌려야 하는가 — 끌어서 화면을 바꾼 적이 있을 때만.
    pub fn needs_restore(&self) -> bool {
        self.dragging && self.last.is_some_and(|s| s != self.base)
    }
}

/// 물리 px → DIP (반올림)
fn to_dip(v: i32, dpi: u32) -> i64 {
    (f64::from(v) * f64::from(crate::win::BASE_DPI) / f64::from(dpi.max(1))).round() as i64
}

/// 누른 상태 + 지금 커서 → 새 설정 값. 바꾸지 않는 값은 누른 순간의 설정 그대로 둔다(옮기기는 폭·높이를, 높이 조정은 위치를 건드리지 않는다).
pub fn propose(p: &Press, now: POINT, min_w: impl Fn(u32) -> i32) -> BarSize {
    let dx = now.x - p.cursor.x;
    let dy = now.y - p.cursor.y;
    let base = p.base;
    let rect_w = p.rect.right - p.rect.left;
    let rect_h = p.rect.bottom - p.rect.top;
    let height_dip = if p.zone.bottom_edge() {
        to_dip(rect_h + dy, p.dpi).clamp(i64::from(BAR_HEIGHT_MIN_DIP), i64::from(BAR_HEIGHT_MAX_DIP)) as u32
    } else {
        base.height_dip
    };
    // 띠: 높이만
    if p.shape == BarShape::Strip {
        return BarSize { height_dip, ..base };
    }
    let mon = p.monitor;
    let mon_w = mon.right - mon.left;
    let max_w = {
        let m = px(p.dpi, layout::BAR_W_MAX_DIP);
        if mon_w > 0 { m.min(mon_w) } else { m }
    };
    let min = min_w(height_dip).min(max_w);
    let clamp_left = |left: i32, w: i32| left.clamp(mon.left, (mon.right - w).max(mon.left));
    match p.zone {
        Zone::Move => {
            let left = clamp_left(p.rect.left + dx, rect_w);
            BarSize { center_permille: layout::center_permille(mon, left, rect_w), ..base }
        }
        Zone::Bottom => BarSize { height_dip, ..base },
        Zone::Left | Zone::BottomLeft | Zone::Right | Zone::BottomRight => {
            let (left, w) = if p.zone.left_edge() {
                // 오른쪽 변은 그대로, 왼쪽 변이 커서를 따른다(모니터 왼쪽 끝까지)
                let right = p.rect.right;
                let w = (right - (p.rect.left + dx).max(mon.left)).clamp(min, max_w);
                (right - w, w)
            } else {
                // 왼쪽 변은 그대로, 오른쪽 변이 커서를 따른다(모니터 오른쪽 끝까지)
                let w = ((p.rect.right + dx).min(mon.right) - p.rect.left).clamp(min, max_w);
                (p.rect.left, w)
            };
            let left = clamp_left(left, w);
            let width_dip = to_dip(w, p.dpi).clamp(i64::from(BAR_WIDTH_MIN_DIP), i64::from(BAR_WIDTH_MAX_DIP)) as u32;
            BarSize { width_dip, height_dip, center_permille: layout::center_permille(mon, left, w) }
        }
        Zone::ClickOnly => base,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON: RECT = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
    const T: (i32, i32) = (4, 4);

    fn pt(x: i32, y: i32) -> POINT {
        POINT { x, y }
    }

    fn base() -> BarSize {
        BarSize::default()
    }

    /// 기본 막대(96 DPI, 360×28, 가운데)를 창 좌표 (x, y) 에서 누른 상태. 최소 폭은 시험마다 따로.
    fn press_at(x: i32, y: i32) -> Press {
        let g = layout::pill_geometry(96, MON, base(), 0, false);
        let zone = zone_at(BarShape::Pill, x, y, g.width(), g.pill_h, 96);
        Press::new(zone, pt(g.rect.left + x, g.rect.top + y), x, g.rect, 96, MON, BarShape::Pill, base())
    }

    fn no_min(_: u32) -> i32 {
        0
    }

    #[test]
    fn zones_on_the_pill() {
        // 360×28 @96: 가장자리 6 px, 아래 5 px(28/3 = 9 보다 작음)
        let z = |x, y| zone_at(BarShape::Pill, x, y, 360, 28, 96);
        assert_eq!(z(180, 10), Zone::Move);
        assert_eq!(z(0, 10), Zone::Left);
        assert_eq!(z(5, 10), Zone::Left);
        assert_eq!(z(6, 10), Zone::Move);
        assert_eq!(z(354, 10), Zone::Right);
        assert_eq!(z(353, 10), Zone::Move);
        assert_eq!(z(359, 22), Zone::Right, "오른쪽 가장자리, 아래 가장자리 위");
        assert_eq!(z(180, 23), Zone::Bottom);
        assert_eq!(z(180, 22), Zone::Move);
        assert_eq!(z(2, 27), Zone::BottomLeft);
        assert_eq!(z(358, 27), Zone::BottomRight);
        // 작은 알약(높이 18 px): 아래 가장자리는 높이의 1/3 = 6 → 5 px, 가운데가 남는다
        let s = |x, y| zone_at(BarShape::Pill, x, y, 200, 18, 96);
        assert_eq!((s(100, 12), s(100, 13), s(100, 0)), (Zone::Move, Zone::Bottom, Zone::Move));
        // 150 %: 가장자리 9 px, 아래 8 px(42/3 = 14)
        let b = |x, y| zone_at(BarShape::Pill, x, y, 540, 42, 144);
        assert_eq!((b(8, 20), b(9, 20), b(270, 34), b(270, 33)), (Zone::Left, Zone::Move, Zone::Bottom, Zone::Move));
        assert!(Zone::Left.resizes() && Zone::BottomRight.resizes() && !Zone::Move.resizes() && !Zone::ClickOnly.resizes());
    }

    #[test]
    fn strip_has_only_the_bottom_edge() {
        let z = |x, y| zone_at(BarShape::Strip, x, y, 1920, 28, 96);
        assert_eq!((z(0, 10), z(1919, 10), z(960, 10)), (Zone::ClickOnly, Zone::ClickOnly, Zone::ClickOnly));
        assert_eq!((z(0, 27), z(960, 23)), (Zone::Bottom, Zone::Bottom));
    }

    /// 문턱 안 움직임은 클릭 — 놓으면 누른 자리 x 로 클릭(덱 열기/닫기·칩). 문턱과 같으면 아직 클릭.
    #[test]
    fn a_plain_click_stays_a_click() {
        let mut p = press_at(180, 14);
        assert_eq!(p.zone, Zone::Move);
        let s = p.on_move(pt(p.cursor.x + 4, p.cursor.y - 4), T, no_min);
        assert_eq!(s, Step { began: false, changed: None });
        assert!(!p.dragging);
        assert_eq!(p.on_release(), Release::Click { x: 180 });
        assert!(!p.needs_restore());
        assert!(!exceeded(pt(0, 0), pt(4, -4), 4, 4) && exceeded(pt(0, 0), pt(5, 0), 4, 4) && exceeded(pt(0, 0), pt(0, -5), 4, 4));
        // 가장자리를 눌렀다 놓아도 클릭
        let p = press_at(2, 14);
        assert_eq!((p.zone, p.on_release()), (Zone::Left, Release::Click { x: 2 }));
    }

    #[test]
    fn move_drags_horizontally_only_and_stays_inside_the_monitor() {
        let mut p = press_at(180, 14);
        let s = p.on_move(pt(p.cursor.x + 480, p.cursor.y + 300), T, no_min);
        assert!(s.began);
        // 왼쪽 780 + 480 = 1260 → 가운데 1440 = 1920 × 0.75
        assert_eq!(s.changed, Some(BarSize { center_permille: 750, ..base() }), "세로 움직임은 무시, 폭·높이 그대로");
        let g = layout::pill_geometry(96, MON, s.changed.unwrap(), 0, false);
        assert_eq!((g.rect.left, g.rect.top), (1260, 0));
        // 같은 자리로 또 움직이면 바꾸지 않는다
        assert_eq!(p.on_move(pt(p.cursor.x + 480, p.cursor.y), T, no_min), Step { began: false, changed: None });
        // 오른쪽 끝 너머 → 오른쪽 끝에 붙음
        let s = p.on_move(pt(p.cursor.x + 5000, p.cursor.y), T, no_min);
        let g = layout::pill_geometry(96, MON, s.changed.unwrap(), 0, false);
        assert_eq!(g.rect.right, 1920);
        // 왼쪽 끝 너머 → 왼쪽 끝
        let s = p.on_move(pt(p.cursor.x - 5000, p.cursor.y), T, no_min);
        assert_eq!(layout::pill_geometry(96, MON, s.changed.unwrap(), 0, false).rect.left, 0);
        assert_eq!(p.on_release(), Release::Commit(BarSize { center_permille: 0, ..base() }), "왼쪽 끝에 붙으면 0(폭이 바뀌어도 끝에 남는다)");
    }

    #[test]
    fn edges_resize_width_with_the_other_edge_fixed() {
        // 왼쪽 가장자리를 오른쪽으로 120 → 폭 240, 오른쪽 변(1140)은 그대로
        let mut p = press_at(2, 14);
        let s = p.on_move(pt(p.cursor.x + 120, p.cursor.y), T, no_min).changed.unwrap();
        assert_eq!((s.width_dip, s.height_dip), (240, 28));
        let g = layout::pill_geometry(96, MON, s, 0, false);
        assert!((g.rect.right - 1140).abs() <= 1, "오른쪽 변 고정: {:?}", g.rect);
        // 오른쪽 가장자리를 오른쪽으로 100 → 폭 460, 왼쪽 변(780) 그대로
        let mut p = press_at(358, 14);
        let s = p.on_move(pt(p.cursor.x + 100, p.cursor.y), T, no_min).changed.unwrap();
        assert_eq!(s.width_dip, 460);
        let g = layout::pill_geometry(96, MON, s, 0, false);
        assert!((g.rect.left - 780).abs() <= 1, "{:?}", g.rect);
        // 900 DIP 상한·모니터 끝
        let s = p.on_move(pt(p.cursor.x + 5000, p.cursor.y), T, no_min).changed.unwrap();
        let g = layout::pill_geometry(96, MON, s, 0, false);
        assert_eq!((s.width_dip, g.rect.right <= 1920), (900, true));
        // 최소 폭보다 좁게 끌면 최소 폭에서 멈춘다
        let mut p = press_at(2, 14);
        let s = p.on_move(pt(p.cursor.x + 340, p.cursor.y), T, |_| 250).changed.unwrap();
        assert_eq!(s.width_dip, 250);
        let s = p.on_move(pt(p.cursor.x + 340, p.cursor.y), T, |_| 0);
        assert_eq!(s.changed.unwrap().width_dip, 80, "바닥 80 DIP");
    }

    #[test]
    fn bottom_edge_changes_height_only_and_clamps() {
        let mut p = press_at(180, 26);
        assert_eq!(p.zone, Zone::Bottom);
        let s = p.on_move(pt(p.cursor.x + 30, p.cursor.y - 8), T, no_min).changed.unwrap();
        assert_eq!(s, BarSize { height_dip: 20, ..base() }, "가로 움직임은 무시");
        assert_eq!(p.on_move(pt(p.cursor.x, p.cursor.y - 100), T, no_min).changed.unwrap().height_dip, 18);
        assert_eq!(p.on_move(pt(p.cursor.x, p.cursor.y + 100), T, no_min).changed.unwrap().height_dip, 40);
        // 150 % 에서 6 px 위로 = 4 DIP
        let g = layout::pill_geometry(144, MON, base(), 0, false);
        let mut q = Press::new(Zone::Bottom, pt(1000, 40), 270, g.rect, 144, MON, BarShape::Pill, base());
        assert_eq!(q.on_move(pt(1000, 34), T, no_min).changed.unwrap().height_dip, 24);
        // 모서리 = 폭과 높이 둘 다
        let mut c = press_at(358, 27);
        assert_eq!(c.zone, Zone::BottomRight);
        let s = c.on_move(pt(c.cursor.x - 60, c.cursor.y - 8), T, no_min).changed.unwrap();
        assert_eq!((s.width_dip, s.height_dip), (300, 20));
    }

    /// 높이를 줄이면 최소 폭도 줄어든다 — 폭 조정의 최소 폭은 **새 높이**로 잰다.
    #[test]
    fn min_width_follows_the_new_height() {
        let mut c = press_at(2, 27);
        assert_eq!(c.zone, Zone::BottomLeft);
        let min = |h: u32| if h <= 20 { 150 } else { 300 };
        let s = c.on_move(pt(c.cursor.x + 300, c.cursor.y - 8), T, min).changed.unwrap();
        assert_eq!((s.width_dip, s.height_dip), (150, 20));
        let s = c.on_move(pt(c.cursor.x + 300, c.cursor.y), T, min).changed.unwrap();
        assert_eq!((s.width_dip, s.height_dip), (300, 28));
    }

    /// 취소: 끌어서 화면을 바꿨을 때만 되돌린다. 저장은 놓을 때 한 번(움직이는 동안 값은 `last` 에만).
    #[test]
    fn cancel_and_unchanged_release() {
        let mut p = press_at(180, 14);
        assert!(!p.needs_restore());
        p.on_move(pt(p.cursor.x + 50, p.cursor.y), T, no_min);
        assert!(p.needs_restore());
        // 처음 자리로 돌아와 놓으면 저장할 것이 없다
        p.on_move(p.cursor, T, no_min);
        assert_eq!(p.on_release(), Release::Unchanged);
        assert!(!p.needs_restore());
    }

    #[test]
    fn strip_and_click_only_never_move_or_resize_width() {
        let g = layout::strip_geometry(96, 28, layout::strip_band(96, 28, MON));
        let mut p = Press::new(Zone::ClickOnly, pt(960, 10), 960, g.rect, 96, MON, BarShape::Strip, base());
        assert_eq!(p.on_move(pt(1500, 10), T, no_min), Step { began: false, changed: None });
        assert_eq!(p.on_release(), Release::Click { x: 960 });
        let mut b = Press::new(Zone::Bottom, pt(960, 26), 960, g.rect, 96, MON, BarShape::Strip, BarSize { width_dip: 500, height_dip: 28, center_permille: 100 });
        let s = b.on_move(pt(1500, 18), T, no_min).changed.unwrap();
        assert_eq!(s, BarSize { width_dip: 500, height_dip: 20, center_permille: 100 }, "띠는 높이만 — 폭·위치 값은 그대로");
    }

    /// 두 번째 모니터(음수 좌표)에서도 그 모니터 안에서만 움직이고, 천분율은 그 모니터 기준이다.
    #[test]
    fn negative_coordinate_monitor() {
        let mon = RECT { left: -1920, top: -200, right: 0, bottom: 880 };
        let g = layout::pill_geometry(96, mon, base(), 0, false);
        let mut p = Press::new(Zone::Move, pt(g.rect.left + 100, -190), 100, g.rect, 96, mon, BarShape::Pill, base());
        let s = p.on_move(pt(g.rect.left + 100 - 3000, -150), T, no_min).changed.unwrap();
        let ng = layout::pill_geometry(96, mon, s, 0, false);
        assert_eq!((ng.rect.left, ng.rect.top), (-1920, -200));
        let s = p.on_move(pt(g.rect.left + 100 + 3000, -150), T, no_min).changed.unwrap();
        assert_eq!(layout::pill_geometry(96, mon, s, 0, false).rect.right, 0);
        assert_eq!(s.center_permille, 1000, "오른쪽 끝에 붙으면 1000");
    }
}
