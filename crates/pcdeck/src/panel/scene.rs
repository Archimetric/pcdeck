//! 덱 한 번 그리기의 "장면" — 도형 목록과 글자 목록 (R7-S1).
//!
//! 타일 그리는 함수(`systile.rs`·`tiles.rs`)는 Win32 를 직접 부르지 않고 [`Scene`] 에 도형·글자를 쌓는다. [`Scene::render`] 가
//! **도형을 먼저 GDI+ 로 한 번에**(안티에일리어싱) 그리고, 그래픽 객체를 버린 **뒤에** 글자를 GDI 로 쓴다(`gfx` 머리말 규칙 —
//! 그래픽 객체가 지워질 때 그린 것이 DC 에 반영된다). GDI+ 를 못 쓰면 둥근 사각형만 GDI 로 그리고 글자는 그대로 쓴다.

use crate::gfx;
use crate::theme;
use pcdeck_core::model::GaugeLevel;
use crate::win::{self, Font};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK,
    DeleteObject, DrawTextW, GetStockObject, HDC, HGDIOBJ, NULL_PEN, RoundRect, SelectObject, SetTextColor,
};

pub type Rgb = (u8, u8, u8);

/// 덱 글꼴 (DPI 하나에서 만든다 — 덱 창과 함께 사라진다).
pub struct PanelFonts {
    /// 타일 머리글 10 DIP semibold
    pub header: Font,
    /// 작은 글자 11 DIP
    pub small: Font,
    /// 본문 12 DIP
    pub main: Font,
    /// 강조 13 DIP semibold (곡 제목·링 숫자·다음 일정)
    pub title: Font,
    /// 타이머 mm:ss 18 DIP semibold
    pub big: Font,
}

impl PanelFonts {
    pub fn new(dpi: u32) -> PanelFonts {
        PanelFonts {
            header: win::make_font(dpi, 10.0, true),
            small: win::make_font(dpi, 11.0, false),
            main: win::make_font(dpi, 12.0, false),
            title: win::make_font(dpi, 13.0, true),
            big: win::make_font(dpi, 18.0, true),
        }
    }

    pub fn get(&self, f: F) -> &Font {
        match f {
            F::Header => &self.header,
            F::Small => &self.small,
            F::Main => &self.main,
            F::Title => &self.title,
            F::Big => &self.big,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum F {
    Header,
    Small,
    Main,
    Title,
    Big,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub enum Shape {
    /// 둥근 사각형 채움 (+ 테두리 한 줄)
    Round { r: RECT, radius: f32, fill: u32, border: Option<u32>, dashed: bool },
    /// 원호 (중심·반지름 px, 굵기, 시작·쓸어 간 각 — 3시 기준 시계 방향 도)
    Arc { cx: f32, cy: f32, r: f32, w: f32, start: f32, sweep: f32, color: u32, round: bool },
    /// 꺾은선 — `clip` 이 있으면 그 사각형 안만 (x, y, w, h)
    Line { pts: Vec<(f32, f32)>, w: f32, color: u32, clip: Option<(f32, f32, f32, f32)> },
    Dot { cx: f32, cy: f32, r: f32, color: u32 },
    Poly { pts: Vec<(f32, f32)>, color: u32 },
    Rect { x: f32, y: f32, w: f32, h: f32, color: u32 },
}

pub enum Txt {
    One { s: String, r: RECT, f: F, color: Rgb, align: Align },
    /// 단어 단위 줄바꿈 (안내 문구)
    Wrap { s: String, r: RECT, f: F, color: Rgb },
    /// 여러 색 조각을 한 줄로 ("메모리" + 상태 색 "●" + "정상") — 가운데 또는 왼쪽 정렬
    Parts { parts: Vec<(String, Rgb)>, r: RECT, f: F, align: Align },
    /// `이름 ● 상태 글자` 한 줄 — 가운데 기호는 글자가 아니라 **상태 기호 도형**(`level_mark`: 정상 ● · 주의 ▲ · 위험 = 원에서 "!" 를 뺀 도형 · 알 수 없음 ○)
    /// 으로 그린다. 막대 디스크 칩·말풍선 머리·트레이 아이콘과 같은 기호(SPEC-R13 D-10 — 위험 "!" 를 글자로 쓰면 가늘어 문장부호처럼 읽힌다).
    /// `bg` = 그 자리의 바탕색(도형의 알파를 바탕과 미리 섞는다 — 타일 바탕).
    Status { name: (String, Rgb), level: GaugeLevel, mark: Rgb, label: (String, Rgb), bg: Rgb, r: RECT, f: F, align: Align },
}

#[derive(Default)]
pub struct Scene {
    pub shapes: Vec<Shape>,
    pub texts: Vec<Txt>,
}

impl Scene {
    pub fn round(&mut self, r: RECT, radius: i32, fill: Rgb, border: Option<Rgb>) {
        self.shapes.push(Shape::Round { r, radius: radius as f32, fill: gfx::argb(fill, 0xff), border: border.map(|b| gfx::argb(b, 0xff)), dashed: false });
    }

    /// 버튼 모양: 채움 + 상태별 가장자리(`theme::button_edge` — 없음·실선·점선).
    pub fn round_button(&mut self, r: RECT, radius: i32, fill: Rgb, edge: Option<theme::BtnEdge>) {
        self.shapes.push(Shape::Round {
            r,
            radius: radius as f32,
            fill: gfx::argb(fill, 0xff),
            border: edge.map(|e| gfx::argb(e.color, 0xff)),
            dashed: edge.is_some_and(|e| e.dashed),
        });
    }

    pub fn text(&mut self, s: impl Into<String>, r: RECT, f: F, color: Rgb, align: Align) {
        self.texts.push(Txt::One { s: s.into(), r, f, color, align });
    }

    /// 그린다. `gdip` = GDI+ 세션이 있는가. 반환: 도형을 GDI+ 로 그렸는가.
    pub fn render(&self, hdc: HDC, fonts: &PanelFonts, gdip: bool, dpi: u32) -> bool {
        let hair = gfx::pxf(dpi, 1.0).max(1.0);
        let drew = gdip
            && gfx::Canvas::new(hdc).is_some_and(|cv| {
                for s in &self.shapes {
                    match s {
                        Shape::Round { r, radius, fill, border, dashed } => cv.round_rect(
                            r.left as f32,
                            r.top as f32,
                            (r.right - r.left) as f32,
                            (r.bottom - r.top) as f32,
                            *radius,
                            *fill,
                            border.map(|b| (b, hair)),
                            *dashed,
                        ),
                        Shape::Arc { cx, cy, r, w, start, sweep, color, round } => cv.arc(*cx, *cy, *r, *w, *start, *sweep, *color, *round),
                        Shape::Line { pts, w, color, clip } => {
                            if let Some((x, y, cw, ch)) = clip {
                                cv.clip(*x, *y, *cw, *ch);
                            }
                            cv.polyline(pts, *w, *color);
                            if clip.is_some() {
                                cv.reset_clip();
                            }
                        }
                        Shape::Dot { cx, cy, r, color } => cv.dot(*cx, *cy, *r, *color),
                        Shape::Poly { pts, color } => cv.polygon(pts, *color),
                        Shape::Rect { x, y, w, h, color } => cv.rect(*x, *y, *w, *h, *color),
                    }
                }
                true
            }); // 여기서 Canvas 가 지워져 그린 것이 DC 에 반영된다 — 아래 GDI 글자는 그 위에
        if !drew {
            // GDI+ 를 못 쓰면 둥근 사각형만 GDI 로(링·선 없이 글자는 그대로)
            for s in &self.shapes {
                if let Shape::Round { r, radius, fill, .. } = s {
                    let rgb = ((fill >> 16) as u8, (fill >> 8) as u8, *fill as u8);
                    fill_round(hdc, *r, (*radius * 2.0) as i32, rgb);
                }
            }
        }
        for t in &self.texts {
            match t {
                Txt::One { s, r, f, color, align } => draw_text(hdc, fonts.get(*f), s, *r, *color, *align),
                Txt::Wrap { s, r, f, color } => draw_wrapped(hdc, fonts.get(*f), s, *r, *color),
                Txt::Parts { parts, r, f, align } => draw_parts(hdc, fonts.get(*f), parts, *r, *align),
                Txt::Status { name, level, mark, label, bg, r, f, align } => {
                    draw_status(hdc, fonts.get(*f), (&name.0, name.1), *level, *mark, (&label.0, label.1), *bg, *r, *align);
                }
            }
        }
        drew
    }
}

pub fn draw_text(hdc: HDC, font: &Font, text: &str, rect: RECT, color: Rgb, align: Align) {
    let mut u: Vec<u16> = text.encode_utf16().collect();
    let mut r = rect;
    let a = match align {
        Align::Left => DT_LEFT.0,
        Align::Center => DT_CENTER.0,
        Align::Right => DT_RIGHT.0,
    };
    unsafe {
        let old = SelectObject(hdc, HGDIOBJ(font.0.0));
        SetTextColor(hdc, theme::c(color));
        let fmt =
            windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(DT_SINGLELINE.0 | DT_VCENTER.0 | DT_NOPREFIX.0 | DT_END_ELLIPSIS.0 | a);
        DrawTextW(hdc, &mut u, &mut r, fmt);
        SelectObject(hdc, old);
    }
}

/// 여러 줄(단어 단위 줄바꿈) — 안내 문구가 잘리지 않게.
pub fn draw_wrapped(hdc: HDC, font: &Font, text: &str, rect: RECT, color: Rgb) {
    let mut u: Vec<u16> = text.encode_utf16().collect();
    let mut r = rect;
    unsafe {
        let old = SelectObject(hdc, HGDIOBJ(font.0.0));
        SetTextColor(hdc, theme::c(color));
        let fmt = windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(DT_WORDBREAK.0 | DT_NOPREFIX.0 | DT_LEFT.0);
        DrawTextW(hdc, &mut u, &mut r, fmt);
        SelectObject(hdc, old);
    }
}

fn draw_parts(hdc: HDC, font: &Font, parts: &[(String, Rgb)], rect: RECT, align: Align) {
    let gap = win::text_width(hdc, font, " ");
    let widths: Vec<i32> = parts.iter().map(|(t, _)| win::text_width(hdc, font, t)).collect();
    let total: i32 = widths.iter().sum::<i32>() + gap * (parts.len() as i32 - 1).max(0);
    let mut x = match align {
        Align::Left => rect.left,
        Align::Center => rect.left + ((rect.right - rect.left) - total).max(0) / 2,
        Align::Right => (rect.right - total).max(rect.left),
    };
    for ((t, color), w) in parts.iter().zip(widths) {
        if x >= rect.right {
            break;
        }
        draw_text(hdc, font, t, RECT { left: x, right: (x + w + 1).min(rect.right), ..rect }, *color, Align::Left);
        x += w + gap;
    }
}

/// `Status` 한 줄의 가로 배치(순수 — 시험 대상): 세 조각의 너비와 사이 간격 하나로 각 조각의 왼쪽 x 를 정한다. 줄이 칸보다 길면 왼쪽부터 채운다.
pub fn status_xs(widths: [i32; 3], gap: i32, rect: RECT, align: Align) -> [i32; 3] {
    let total = widths.iter().sum::<i32>() + gap * 2;
    let x0 = match align {
        Align::Left => rect.left,
        Align::Center => rect.left + ((rect.right - rect.left) - total).max(0) / 2,
        Align::Right => (rect.right - total).max(rect.left),
    };
    let x1 = x0 + widths[0] + gap;
    [x0, x1, x1 + widths[1] + gap]
}

/// 상태 기호 칸의 한 변(물리 px) — 글자 높이만큼(도형의 원은 그 84%, 막대 칩과 같은 규칙).
pub fn status_mark_size(text_height: i32) -> i32 {
    text_height.max(10)
}

fn draw_status(hdc: HDC, font: &Font, name: (&str, Rgb), level: GaugeLevel, mark: Rgb, label: (&str, Rgb), bg: Rgb, rect: RECT, align: Align) {
    let gap = win::text_width(hdc, font, " ");
    let n = status_mark_size(win::text_height(hdc, font));
    let widths = [win::text_width(hdc, font, name.0), n, win::text_width(hdc, font, label.0)];
    let [x_name, x_mark, x_label] = status_xs(widths, gap, rect, align);
    let part = |x: i32, w: i32| RECT { left: x, right: (x + w + 1).min(rect.right), ..rect };
    if x_name < rect.right {
        draw_text(hdc, font, name.0, part(x_name, widths[0]), name.1, Align::Left);
    }
    if x_mark < rect.right {
        let top = rect.top + ((rect.bottom - rect.top) - n) / 2;
        crate::level_mark::draw(hdc, RECT { left: x_mark, top, right: x_mark + n, bottom: top + n }, n, level, mark, bg);
    }
    if x_label < rect.right {
        draw_text(hdc, font, label.0, part(x_label, widths[2]), label.1, Align::Left);
    }
}

pub fn fill_round(hdc: HDC, r: RECT, radius: i32, color: Rgb) {
    unsafe {
        let b = CreateSolidBrush(theme::c(color));
        let ob = SelectObject(hdc, HGDIOBJ(b.0));
        let op = SelectObject(hdc, GetStockObject(NULL_PEN));
        let _ = RoundRect(hdc, r.left, r.top, r.right + 1, r.bottom + 1, radius, radius);
        SelectObject(hdc, op);
        SelectObject(hdc, ob);
        let _ = DeleteObject(HGDIOBJ(b.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, FillRect, GetPixel, SetBkMode, TRANSPARENT,
    };

    const BG: Rgb = (24, 28, 36);
    const MARK: Rgb = (250, 190, 90);

    fn rect(l: i32, r: i32) -> RECT {
        RECT { left: l, top: 0, right: r, bottom: 40 }
    }

    #[test]
    fn status_line_pieces_follow_the_alignment_and_never_start_left_of_the_box() {
        let w = [50, 12, 30];
        // 가운데: 줄 전체(50+12+30+간격 4×2 = 100)가 칸(200 너비) 가운데
        assert_eq!(status_xs(w, 4, rect(0, 200), Align::Center), [50, 104, 120]);
        assert_eq!(status_xs(w, 4, rect(10, 110), Align::Left), [10, 64, 80]);
        assert_eq!(status_xs(w, 4, rect(0, 200), Align::Right), [100, 154, 170]);
        // 칸보다 길면 왼쪽 끝부터(음수로 밀려나지 않는다)
        assert_eq!(status_xs(w, 4, rect(0, 60), Align::Center)[0], 0);
        assert_eq!(status_xs(w, 4, rect(0, 60), Align::Right)[0], 0);
        assert_eq!(status_mark_size(7), 10, "작은 글꼴에서도 도형이 뭉개지지 않는 최소 크기");
        assert_eq!(status_mark_size(16), 16);
    }

    /// 실제 메모리 DC 에 그려서 본다: 위험 상태 기호는 글자 "!" 가 아니라 **꽉 찬 원에서 "!" 자리를 뺀 도형**이다
    /// (정상 도형은 같은 자리가 꽉 참 — 바탕과 상태 색으로 갈린다).
    #[test]
    fn danger_mark_is_drawn_as_a_shape_with_the_bang_cut_out() {
        let fonts = PanelFonts::new(96);
        let screen = win::ScreenDc::new();
        let draw = |level: GaugeLevel| -> (Vec<u32>, i32, i32, i32) {
            unsafe {
                let mem = CreateCompatibleDC(Some(screen.0));
                let bmp = CreateCompatibleBitmap(screen.0, 240, 40);
                let old = SelectObject(mem, HGDIOBJ(bmp.0));
                let bg = CreateSolidBrush(theme::c(BG));
                FillRect(mem, &rect(0, 240), bg);
                let _ = DeleteObject(HGDIOBJ(bg.0));
                SetBkMode(mem, TRANSPARENT);
                let r = rect(0, 240);
                draw_status(mem, &fonts.small, ("Memory", MARK), level, MARK, ("Danger", MARK), BG, r, Align::Left);
                let gap = win::text_width(mem, &fonts.small, " ");
                let n = status_mark_size(win::text_height(mem, &fonts.small));
                let xs = status_xs([win::text_width(mem, &fonts.small, "Memory"), n, win::text_width(mem, &fonts.small, "Danger")], gap, r, Align::Left);
                let top = (40 - n) / 2;
                let mut px = Vec::new();
                for y in 0..n {
                    for x in 0..n {
                        px.push(GetPixel(mem, xs[1] + x, top + y).0);
                    }
                }
                SelectObject(mem, old);
                let _ = DeleteObject(HGDIOBJ(bmp.0));
                let _ = DeleteDC(mem);
                (px, n, xs[1], top)
            }
        };
        let (danger, n, ..) = draw(GaugeLevel::Danger);
        let (normal, n2, ..) = draw(GaugeLevel::Normal);
        assert_eq!(n, n2);
        let bg_px = theme::c(BG).0;
        let map_d = crate::level_mark::alpha_map(GaugeLevel::Danger, n);
        let map_n = crate::level_mark::alpha_map(GaugeLevel::Normal, n);
        // 모양 정의에서 "정상은 꽉 차고 위험은 비는" 칸을 찾는다 — 느낌표 줄기·점 자리
        let holes: Vec<usize> = (0..map_d.len()).filter(|&i| map_n[i] == 1.0 && map_d[i] == 0.0).collect();
        assert!(!holes.is_empty(), "위험 도형에는 '!' 자리가 비어 있다");
        for &i in &holes {
            assert_ne!(normal[i], bg_px, "정상 도형은 그 자리가 상태 색으로 찬다 (칸 {i})");
            assert_eq!(danger[i], bg_px, "위험 도형은 그 자리가 바탕 그대로 비어 있다 (칸 {i})");
        }
        // 원의 몸통은 위험에서도 상태 색으로 찬다 — 글자 하나(가는 선)가 아니라 면이다
        let filled = (0..map_d.len()).filter(|&i| map_d[i] == 1.0 && danger[i] != bg_px).count();
        assert!(filled * 2 > (n * n) as usize / 2, "위험 도형의 몸통이 칠해진다: {filled}/{}", n * n);
    }
}
