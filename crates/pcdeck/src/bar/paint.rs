//! 막대 그리기 (GDI, 이중 버퍼 — 깜빡임 없이 한 번에 옮긴다).

use super::layout::Ink;
use super::BarState;
use crate::app;
use crate::theme::{self, Color};
use crate::win;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateSolidBrush, DeleteDC, DeleteObject, EndPaint,
    FillRect, GetStockObject, HDC, HGDIOBJ, NULL_PEN, PAINTSTRUCT, RoundRect, SRCCOPY, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT, TextOutW,
};

fn ink_color(ink: Ink) -> (u8, u8, u8) {
    match ink {
        Ink::Text => theme::get(Color::Text),
        Ink::Muted => theme::get(Color::Muted),
        Ink::Level(l) => theme::level_rgb(l),
        Ink::Flash => theme::get(Color::Flash),
        Ink::Claude(t) => crate::claude_ui::model::tone_rgb(t),
    }
}

pub fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
    app::with(|a| {
        if let Some(b) = a.bar.as_ref() {
            draw(hdc, b);
        }
    });
    unsafe {
        let _ = EndPaint(hwnd, &ps);
    }
}

fn draw(hdc: HDC, b: &BarState) {
    let Some(fonts) = b.fonts.as_ref() else { return };
    let g = b.geometry;
    let (w, h) = (g.width(), g.height());
    unsafe {
        let mem = CreateCompatibleDC(Some(hdc));
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem, HGDIOBJ(bmp.0));
        let bg = CreateSolidBrush(theme::c(theme::get(Color::Bg)));
        FillRect(mem, &RECT { left: 0, top: 0, right: w, bottom: h }, bg);
        let _ = DeleteObject(HGDIOBJ(bg.0));
        SetBkMode(mem, TRANSPARENT);

        let segs = b.segments(b.flash);
        let (segs, placed) = b.arrange_with(segs, |s| win::text_width(mem, fonts.for_role(s.font), &s.text));
        for (i, x, sw) in placed.items {
            let s = &segs[i];
            let font = fonts.for_role(s.font);
            let th = win::text_height(mem, font);
            let y = (g.pill_h - th) / 2;
            if s.chip {
                // ② 모드 자리 바탕 (R7-S1 C안: 막대 바탕 위 강조색 16% + 강조색 글자, 글자 위아래 2 DIP, 둥근 끝)
                let pad = g.metric().px(2.0); // R-047: 막대 높이를 따라 함께 줄어들고 커진다
                let r = RECT { left: x, top: (y - pad).max(1), right: x + sw, bottom: (y + th + pad).min(g.pill_h - 1) };
                let brush = CreateSolidBrush(theme::c(theme::get(Color::ChipFill)));
                let ob = SelectObject(mem, HGDIOBJ(brush.0));
                let op = SelectObject(mem, GetStockObject(NULL_PEN));
                let rad = r.bottom - r.top;
                let _ = RoundRect(mem, r.left, r.top, r.right + 1, r.bottom + 1, rad, rad);
                SelectObject(mem, op);
                SelectObject(mem, ob);
                let _ = DeleteObject(HGDIOBJ(brush.0));
            }
            if let Some(level) = s.mark {
                // 상태 기호 도형(위험 = 꽉 찬 원에서 "!" 를 뺀 도형) — ● 글자 자리 가운데에, 글자 높이만큼(도형의 원은 그 84%)
                let n = th.max(10);
                let cell = RECT { left: x, top: (g.pill_h - n) / 2, right: x + sw, bottom: (g.pill_h - n) / 2 + n };
                crate::level_mark::draw(mem, cell, n, level, ink_color(s.ink), theme::get(Color::Bg));
                continue;
            }
            let old_font = SelectObject(mem, HGDIOBJ(font.0.0));
            SetTextColor(mem, theme::c(if s.chip { theme::get(Color::OnAccentFill) } else { ink_color(s.ink) }));
            let text: Vec<u16> = s.text.encode_utf16().collect();
            let _ = TextOutW(mem, x, y, &text);
            SelectObject(mem, old_font);
        }

        // 밝은·고대비 테마의 막대 가장자리 1px(SPEC-R13 D-18) — 알약은 둥근 둘레, 띠는 아래 선(어두운 테마는 그리지 않는다)
        if let Some(e) = theme::edge() {
            if g.region {
                win::stroke_round(mem, RECT { left: 0, top: 0, right: w - 1, bottom: g.pill_h - 1 }, g.pill_h, g.dpi, e);
            } else if g.shape == super::layout::BarShape::Strip {
                let line = CreateSolidBrush(theme::c(e));
                let t = win::px(g.dpi, 1.0).max(1);
                FillRect(mem, &RECT { left: 0, top: g.pill_h - t, right: w, bottom: g.pill_h }, line);
                let _ = DeleteObject(HGDIOBJ(line.0));
            }
        }
        let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old_bmp);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
    }
}
