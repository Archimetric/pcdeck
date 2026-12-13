//! GDI 그리기 도우미 — 덱 장면(`panel/scene.rs`)·작업 모드 카드(`modes_ui/card.rs`)·Claude 카드(`claude_ui/card.rs`)·
//! 알림 말풍선(`notify/mod.rs`)이 함께 쓴다. 글자 한 줄·여러 줄, 둥근 채움, 메모리 DC(뒤 버퍼)를 창마다 따로 두지 않는다.
//!
//! 색은 언제나 테마 표의 값(`theme::c`)으로 바꿔 칠한다.

use crate::modes_ui::model::Tone;
use crate::theme::{self, Color};
use crate::win::Font;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, CreateSolidBrush,
    DIB_RGB_COLORS, DRAW_TEXT_FORMAT, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_TOP, DT_VCENTER, DT_WORDBREAK,
    DeleteDC, DeleteObject, DrawTextW, FillRect, GetStockObject, HBITMAP, HDC, HGDIOBJ, NULL_PEN, RoundRect, SRCCOPY,
    SelectObject, SetTextColor,
};

pub type Rgb = (u8, u8, u8);

/// 한 줄 글자: 세로 가운데, 넘치면 말줄임. `align` = `DT_LEFT`·`DT_CENTER`·`DT_RIGHT` 의 값.
pub fn draw_line(hdc: HDC, font: &Font, text: &str, rect: RECT, color: Rgb, align: u32) {
    draw(hdc, font, text, rect, color, DT_SINGLELINE.0 | DT_VCENTER.0 | DT_NOPREFIX.0 | DT_END_ELLIPSIS.0 | align);
}

/// 여러 줄 글자의 감기 방식.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wrap {
    /// 칸 위쪽에서 이만큼(물리 px) 내려 시작한다
    pub top_inset: i32,
    /// 칸을 넘으면 마지막 줄 끝에 말줄임
    pub ellipsis: bool,
}

impl Wrap {
    pub const PLAIN: Wrap = Wrap { top_inset: 0, ellipsis: false };
}

/// 여러 줄 글자: 위에서부터, 단어 단위 줄바꿈, 왼쪽 맞춤.
pub fn draw_wrapped(hdc: HDC, font: &Font, text: &str, rect: RECT, color: Rgb, wrap: Wrap) {
    let r = RECT { top: rect.top + wrap.top_inset, ..rect };
    draw(hdc, font, text, r, color, wrapped_format(wrap));
}

/// 여러 줄 글자의 `DrawTextW` 형식(순수 — 시험 대상).
pub fn wrapped_format(wrap: Wrap) -> u32 {
    let ellipsis = if wrap.ellipsis { DT_END_ELLIPSIS.0 } else { 0 };
    DT_WORDBREAK.0 | DT_NOPREFIX.0 | ellipsis | DT_LEFT.0 | DT_TOP.0
}

fn draw(hdc: HDC, font: &Font, text: &str, rect: RECT, color: Rgb, format: u32) {
    let mut u: Vec<u16> = text.encode_utf16().collect();
    let mut r = rect;
    unsafe {
        let old = SelectObject(hdc, HGDIOBJ(font.0.0));
        SetTextColor(hdc, theme::c(color));
        DrawTextW(hdc, &mut u, &mut r, DRAW_TEXT_FORMAT(format));
        SelectObject(hdc, old);
    }
}

/// 테두리 없는 둥근 사각형 채움(`radius` = 모서리 지름). 오른쪽·아래 끝까지 칠한다.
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

/// 사각형 채움(창 배경).
pub fn fill_rect(hdc: HDC, r: &RECT, color: Rgb) {
    unsafe {
        let b = CreateSolidBrush(theme::c(color));
        FillRect(hdc, r, b);
        let _ = DeleteObject(HGDIOBJ(b.0));
    }
}

/// 카드 한 줄의 글자색.
pub fn tone_color(t: Tone) -> Rgb {
    match t {
        Tone::Normal => theme::get(Color::Text),
        Tone::Muted => theme::get(Color::Muted),
        Tone::Warn => theme::level_rgb(pcdeck_core::model::GaugeLevel::Caution),
    }
}

/// 메모리 DC + 그 위에 고른 비트맵(뒤 버퍼). 버리면 원래 비트맵을 되돌려 고른 뒤 비트맵·DC 를 지운다.
pub struct MemDc {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    w: i32,
    h: i32,
}

impl MemDc {
    /// 장치 호환 비트맵 뒤 버퍼.
    pub fn compatible(hdc: HDC, w: i32, h: i32) -> MemDc {
        unsafe { MemDc::select(hdc, CreateCompatibleBitmap(hdc, w, h), w, h) }
    }

    /// 32비트 DIB 섹션(위에서 아래로) 뒤 버퍼 — GDI+ 가 메모리에 바로 그린다(R7-S0 실측: 장치 호환 비트맵보다 타일
    /// 그리기가 빠름, `docs/r7/S0-RESULT.md`). 못 만들면 장치 호환 비트맵.
    pub fn dib(hdc: HDC, w: i32, h: i32) -> MemDc {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bmp = match unsafe { CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) } {
            Ok(b) if !b.is_invalid() => b,
            _ => unsafe { CreateCompatibleBitmap(hdc, w, h) },
        };
        unsafe { MemDc::select(hdc, bmp, w, h) }
    }

    unsafe fn select(hdc: HDC, bmp: HBITMAP, w: i32, h: i32) -> MemDc {
        unsafe {
            let dc = CreateCompatibleDC(Some(hdc));
            let old = SelectObject(dc, HGDIOBJ(bmp.0));
            MemDc { dc, bmp, old, w, h }
        }
    }

    pub fn size(&self) -> (i32, i32) {
        (self.w, self.h)
    }

    /// 지금 고른 비트맵(시험: 다시 쓰는지 확인).
    #[cfg(test)]
    pub fn bitmap(&self) -> HBITMAP {
        self.bmp
    }

    /// 뒤 버퍼의 `r` 부분을 `hdc` 의 같은 자리로 옮긴다.
    pub fn blit(&self, hdc: HDC, r: &RECT) {
        unsafe {
            let _ = BitBlt(hdc, r.left, r.top, r.right - r.left, r.bottom - r.top, Some(self.dc), r.left, r.top, SRCCOPY);
        }
    }
}

impl Drop for MemDc {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            let _ = DeleteDC(self.dc);
        }
    }
}

/// 이미 있는 뒤 버퍼(크기 `have`)를 `w`×`h` 그리기에 그대로 쓸 수 있는가(순수 — 시험 대상). 크기가 다르면 새로 만든다.
pub fn can_reuse(have: Option<(i32, i32)>, w: i32, h: i32) -> bool {
    have == Some((w, h))
}

/// 오래 사는 DIB 뒤 버퍼(덱): 크기가 같으면 다시 쓰고, 다르거나 없으면 새로 만든다. 반환: 쓸 뒤 버퍼.
pub fn ensure_dib(slot: &mut Option<MemDc>, hdc: HDC, w: i32, h: i32) -> &MemDc {
    if !can_reuse(slot.as_ref().map(MemDc::size), w, h) {
        *slot = None; // 옛 버퍼를 먼저 지운다(두 장이 동시에 살지 않게)
    }
    slot.get_or_insert_with(|| MemDc::dib(hdc, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win::ScreenDc;

    #[test]
    fn reuse_only_when_the_size_matches() {
        assert!(!can_reuse(None, 10, 10));
        assert!(can_reuse(Some((10, 20)), 10, 20));
        assert!(!can_reuse(Some((10, 20)), 11, 20));
        assert!(!can_reuse(Some((10, 20)), 10, 21));
    }

    /// 같은 크기로 여러 번 그려도 뒤 버퍼(비트맵)는 한 장이고, 크기가 바뀌면 그때만 새로 만든다.
    #[test]
    fn deck_back_buffer_is_reused_until_the_size_changes() {
        let screen = ScreenDc::new();
        let mut slot: Option<MemDc> = None;
        let first = ensure_dib(&mut slot, screen.0, 64, 32).bitmap();
        assert!(!first.is_invalid());
        for _ in 0..5 {
            assert_eq!(ensure_dib(&mut slot, screen.0, 64, 32).bitmap(), first, "같은 크기면 다시 써야 한다");
        }
        let bigger = ensure_dib(&mut slot, screen.0, 80, 32);
        assert_eq!(bigger.size(), (80, 32));
        let second = bigger.bitmap();
        assert_eq!(ensure_dib(&mut slot, screen.0, 80, 32).bitmap(), second);
    }

    /// 감기 형식은 예전 세 벌과 값이 같다: 카드(`WORDBREAK|NOPREFIX|LEFT|TOP`)·덱 안내(`WORDBREAK|NOPREFIX|LEFT`, TOP=0)·
    /// 말풍선 본문(+ `END_ELLIPSIS`).
    #[test]
    fn wrapped_format_matches_the_three_old_copies() {
        let card = DT_WORDBREAK.0 | DT_NOPREFIX.0 | DT_LEFT.0 | DT_TOP.0;
        let deck = DT_WORDBREAK.0 | DT_NOPREFIX.0 | DT_LEFT.0;
        let bubble = DT_WORDBREAK.0 | DT_NOPREFIX.0 | DT_END_ELLIPSIS.0 | DT_LEFT.0 | DT_TOP.0;
        assert_eq!(wrapped_format(Wrap { top_inset: 3, ellipsis: false }), card);
        assert_eq!(wrapped_format(Wrap::PLAIN), deck);
        assert_eq!(wrapped_format(Wrap { top_inset: 0, ellipsis: true }), bubble);
    }
}
