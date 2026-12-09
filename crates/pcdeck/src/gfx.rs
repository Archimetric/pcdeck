//! 부드러운 도형 그리기 (R7-S0) — GDI+ flat API 를 `windows` 크레이트로 부른다(새 크레이트 없음).
//!
//! 쓰는 곳: 펼침 패널(덱)의 둥근 타일·링 게이지·추이 선. 글자는 지금처럼 GDI(`DrawTextW`, ClearType)로 그린다.
//!
//! 규칙 (공식 문서 대조 — `docs/r7/S0-RESULT.md` §1):
//! - `GdiplusStartup` 은 GDI+ 객체를 만들기 전에, `GdiplusShutdown` 은 **모든 GDI+ 객체를 지운 뒤** 부른다. 시작과 끝은 짝을 맞춘다.
//!   [`Session`] 하나 = 시작 1회 + 끝 1회(Drop). 패널 창 하나가 세션 하나를 갖고, 그 밖의 GDI+ 객체(그래픽·펜·붓·경로)는
//!   모두 한 번 그리는 동안만 살아 있다([`Canvas`] 와 내부 RAII) — 그래서 패널을 닫으며 세션을 끝낼 때 남은 객체가 없다.
//! - 배경 스레드는 기본값(억제 안 함 — `SuppressBackgroundThread = FALSE`)을 쓴다. 억제하면 메시지 루프 앞뒤로 훅 함수를 직접
//!   불러야 한다.
//! - 단위: 그래픽의 페이지 단위를 `UnitPixel` 로 두고 펜 굵기도 `UnitPixel` — 좌표·굵기 모두 물리 px. DIP → px 는 부르는 쪽이
//!   `win::px`/[`pxf`] 로 한다(DPI 를 두 번 곱하지 않는다).
//! - 각도: x 축(3시)에서 **시계 방향** 도(degree). 12시에서 시작하려면 -90.
//! - GDI 와 섞기: 같은 DC 에 GDI 로 글자를 쓰기 **전에** [`Canvas`] 를 버린다(그래픽 객체가 지워지며 그린 것이 DC 에 반영된다).

use windows::Win32::Graphics::Gdi::HDC;
use windows::Win32::Graphics::GdiPlus::{
    CombineModeReplace, DashStyleDot, FillModeAlternate, GdipAddPathArc, GdipClosePathFigure, GdipCreateFromHDC, GdipCreatePath,
    GdipCreatePen1, GdipCreateSolidFill, GdipDeleteBrush, GdipDeleteGraphics, GdipDeletePath, GdipDeletePen, GdipDrawArc,
    GdipDrawLines, GdipDrawPath, GdipFillEllipse, GdipFillPath, GdipFillPolygon, GdipFillRectangle, GdipResetClip, GdipSetClipRect, GdipSetPageUnit,
    GdipSetPenDashStyle, GdipSetPenEndCap, GdipSetPenLineJoin, GdipSetPenStartCap, GdipSetPixelOffsetMode, GdipSetSmoothingMode, GdiplusShutdown,
    GdiplusStartup, GdiplusStartupInput, GpBrush, GpGraphics, GpPath, GpPen, GpSolidFill, LineCapRound, LineJoinRound, Ok,
    PixelOffsetModeHalf, PointF, SmoothingModeAntiAlias8x8, Status, UnitPixel,
};
use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};

/// DIP → 물리 px (실수 — 안티에일리어싱 도형은 반올림하지 않는 편이 고르다).
pub fn pxf(dpi: u32, dip: f64) -> f32 {
    (dip * f64::from(dpi) / f64::from(crate::win::BASE_DPI)) as f32
}

/// 0xAARRGGBB (GDI+ `ARGB`).
pub fn argb(rgb: (u8, u8, u8), alpha: u8) -> u32 {
    (u32::from(alpha) << 24) | (u32::from(rgb.0) << 16) | (u32::from(rgb.1) << 8) | u32::from(rgb.2)
}

/// Windows "애니메이션 효과"(설정 > 접근성 > 시각 효과) — `SPI_GETCLIENTAREAANIMATION`. 읽지 못하면 움직이지 않는 쪽(false).
pub fn motion_enabled() -> bool {
    let mut on = windows::core::BOOL(0);
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut on as *mut windows::core::BOOL as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    ok.is_ok() && on.as_bool()
}

/// CSS `cubic-bezier(x1, y1, x2, y2)` 시간 함수 — 시안(`Deck.dc.html`)의 움직임 곡선을 그대로 옮긴다. `t` 는 0~1 로 자른다.
pub fn cubic_bezier(x1: f64, y1: f64, x2: f64, y2: f64, t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if t == 0.0 || t == 1.0 {
        return t;
    }
    // x(s) = t 인 s 를 찾는다 (뉴턴 몇 번 + 이분법 보조). 곡선 매개변수 s ∈ [0, 1].
    let bx = |s: f64| 3.0 * x1 * s * (1.0 - s).powi(2) + 3.0 * x2 * s * s * (1.0 - s) + s.powi(3);
    let by = |s: f64| 3.0 * y1 * s * (1.0 - s).powi(2) + 3.0 * y2 * s * s * (1.0 - s) + s.powi(3);
    let dx = |s: f64| 3.0 * x1 * (1.0 - s).powi(2) + 6.0 * (x2 - x1) * s * (1.0 - s) + 3.0 * (1.0 - x2) * s * s;
    let mut s = t;
    for _ in 0..8 {
        let err = bx(s) - t;
        let d = dx(s);
        if err.abs() < 1e-6 || d.abs() < 1e-9 {
            break;
        }
        s = (s - err / d).clamp(0.0, 1.0);
    }
    if (bx(s) - t).abs() > 1e-4 {
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..40 {
            s = (lo + hi) / 2.0;
            if bx(s) < t { lo = s } else { hi = s }
        }
    }
    by(s).clamp(0.0, 1.0)
}

/// GDI+ 시작·끝 한 쌍 (Drop 에서 `GdiplusShutdown`).
pub struct Session {
    token: usize,
}

impl Session {
    /// 실패하면 `Err(Status 값)` — 부르는 쪽은 GDI 만으로 그린다(도형 없이 글자만).
    pub fn start() -> Result<Session, i32> {
        let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
        let mut token = 0usize;
        // SuppressBackgroundThread = FALSE 이면 출력 구조체는 NULL 이어도 된다(GdiplusStartup 문서).
        let st = unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
        if st == Ok && token != 0 { Result::Ok(Session { token }) } else { Err(st.0) }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe { GdiplusShutdown(self.token) };
    }
}

fn ok(st: Status) -> bool {
    st == Ok
}

struct Pen(*mut GpPen);

impl Pen {
    fn new(color: u32, width: f32, round: bool) -> Option<Pen> {
        let mut p = std::ptr::null_mut();
        if !ok(unsafe { GdipCreatePen1(color, width, UnitPixel, &mut p) }) || p.is_null() {
            return None;
        }
        if round {
            unsafe {
                GdipSetPenStartCap(p, LineCapRound);
                GdipSetPenEndCap(p, LineCapRound);
                GdipSetPenLineJoin(p, LineJoinRound);
            }
        }
        Some(Pen(p))
    }
}

impl Drop for Pen {
    fn drop(&mut self) {
        unsafe { GdipDeletePen(self.0) };
    }
}

struct Brush(*mut GpSolidFill);

impl Brush {
    fn new(color: u32) -> Option<Brush> {
        let mut b = std::ptr::null_mut();
        (ok(unsafe { GdipCreateSolidFill(color, &mut b) }) && !b.is_null()).then_some(Brush(b))
    }

    fn as_brush(&self) -> *mut GpBrush {
        self.0.cast()
    }
}

impl Drop for Brush {
    fn drop(&mut self) {
        unsafe { GdipDeleteBrush(self.0.cast()) };
    }
}

struct Path(*mut GpPath);

impl Path {
    /// 둥근 사각형 윤곽 (x, y, w, h, 모서리 반지름 r).
    fn round_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
        let mut p = std::ptr::null_mut();
        if !ok(unsafe { GdipCreatePath(FillModeAlternate, &mut p) }) || p.is_null() {
            return None;
        }
        let path = Path(p);
        let d = (2.0 * r).min(w).min(h).max(0.0);
        unsafe {
            GdipAddPathArc(p, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(p, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(p, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(p, x, y + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(p);
        }
        Some(path)
    }
}

impl Drop for Path {
    fn drop(&mut self) {
        unsafe { GdipDeletePath(self.0) };
    }
}

/// 한 번 그리는 동안의 GDI+ 그래픽 (DC 하나 위). 버리면(`Drop`) 그린 것이 DC 에 반영된다.
pub struct Canvas {
    g: *mut GpGraphics,
}

impl Canvas {
    /// 안티에일리어싱 8×8, 반 픽셀 보정, 단위 px. 실패하면 None.
    pub fn new(hdc: HDC) -> Option<Canvas> {
        let mut g = std::ptr::null_mut();
        if !ok(unsafe { GdipCreateFromHDC(hdc, &mut g) }) || g.is_null() {
            return None;
        }
        let c = Canvas { g };
        unsafe {
            GdipSetPageUnit(g, UnitPixel);
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias8x8);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
        }
        Some(c)
    }

    /// 둥근 사각형 채움(+ 선택 테두리 1줄). 테두리는 안쪽 반 픽셀에 그어 번지지 않게 한다. `dashed` = 점선 테두리(누를 수 없는 버튼).
    pub fn round_rect(&self, x: f32, y: f32, w: f32, h: f32, r: f32, fill: u32, border: Option<(u32, f32)>, dashed: bool) {
        if let (Some(path), Some(b)) = (Path::round_rect(x, y, w, h, r), Brush::new(fill)) {
            unsafe { GdipFillPath(self.g, b.as_brush(), path.0) };
        }
        if let Some((color, width)) = border {
            let half = width / 2.0;
            if let (Some(path), Some(p)) =
                (Path::round_rect(x + half, y + half, w - width, h - width, (r - half).max(0.0)), Pen::new(color, width, false))
            {
                if dashed {
                    unsafe { GdipSetPenDashStyle(p.0, DashStyleDot) };
                }
                unsafe { GdipDrawPath(self.g, p.0, path.0) };
            }
        }
    }

    /// 원호. 중심 (cx, cy), 반지름 r(선의 가운데), 굵기 `width`, 시작 각 `start`(3시 기준 시계 방향 도), 쓸어 간 각 `sweep`.
    pub fn arc(&self, cx: f32, cy: f32, r: f32, width: f32, start: f32, sweep: f32, color: u32, round_caps: bool) {
        if sweep.abs() < 0.01 || r <= 0.0 {
            return;
        }
        if let Some(p) = Pen::new(color, width, round_caps) {
            unsafe { GdipDrawArc(self.g, p.0, cx - r, cy - r, 2.0 * r, 2.0 * r, start, sweep.clamp(-360.0, 360.0)) };
        }
    }

    pub fn dot(&self, cx: f32, cy: f32, r: f32, color: u32) {
        if let Some(b) = Brush::new(color) {
            unsafe { GdipFillEllipse(self.g, b.as_brush(), cx - r, cy - r, 2.0 * r, 2.0 * r) };
        }
    }

    /// 꺾은선 (둥근 끝·둥근 이음).
    pub fn polyline(&self, pts: &[(f32, f32)], width: f32, color: u32) {
        if pts.len() < 2 {
            return;
        }
        let v: Vec<PointF> = pts.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
        if let Some(p) = Pen::new(color, width, true) {
            unsafe { GdipDrawLines(self.g, p.0, v.as_ptr(), v.len() as i32) };
        }
    }

    /// 채운 다각형 (음악 버튼의 ▶·◀ 모양 — R7-S1).
    pub fn polygon(&self, pts: &[(f32, f32)], color: u32) {
        if pts.len() < 3 {
            return;
        }
        let v: Vec<PointF> = pts.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
        if let Some(b) = Brush::new(color) {
            unsafe { GdipFillPolygon(self.g, b.as_brush(), v.as_ptr(), v.len() as i32, FillModeAlternate) };
        }
    }

    /// 채운 사각형 (진행 막대·이퀄라이저 막대·일시정지 막대 — R7-S1).
    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        if let Some(b) = Brush::new(color) {
            unsafe { GdipFillRectangle(self.g, b.as_brush(), x, y, w, h) };
        }
    }

    /// 이 사각형 안에만 그린다(추이 선이 왼쪽부터 그려지는 움직임). [`Canvas::reset_clip`] 로 푼다.
    pub fn clip(&self, x: f32, y: f32, w: f32, h: f32) {
        unsafe { GdipSetClipRect(self.g, x, y, w.max(0.0), h.max(0.0), CombineModeReplace) };
    }

    pub fn reset_clip(&self) {
        unsafe { GdipResetClip(self.g) };
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe { GdipDeleteGraphics(self.g) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bezier_endpoints_and_shape() {
        let f = |t| cubic_bezier(0.2, 0.8, 0.2, 1.0, t);
        assert_eq!(f(0.0), 0.0);
        assert_eq!(f(1.0), 1.0);
        assert_eq!(f(-1.0), 0.0);
        assert_eq!(f(2.0), 1.0);
        // ease-out: 앞쪽이 빠르다(절반 시간에 절반보다 훨씬 많이 감), 단조 증가
        assert!(f(0.5) > 0.8, "{}", f(0.5));
        let mut last = 0.0;
        for i in 0..=100 {
            let v = f(f64::from(i) / 100.0);
            assert!(v + 1e-9 >= last, "단조 증가 {i}");
            last = v;
        }
        // 직선(0,0,1,1)은 항등
        for t in [0.1, 0.33, 0.5, 0.9] {
            assert!((cubic_bezier(0.0, 0.0, 1.0, 1.0, t) - t).abs() < 1e-4);
        }
    }

    #[test]
    fn units() {
        assert_eq!(argb((0x7e, 0xe0, 0xb5), 0xff), 0xff7e_e0b5);
        assert_eq!(argb((0xff, 0xff, 0xff), 0x14), 0x14ff_ffff);
        assert!((pxf(144, 18.0) - 27.0).abs() < 1e-6);
        assert!((pxf(96, 5.0) - 5.0).abs() < 1e-6);
    }
}
