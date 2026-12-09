//! 상태 기호를 GDI 로 직접 그린다 — 막대 디스크 칩·말풍선 머리 점이 쓴다 (R13 T-B1 재감사 B·C).
//!
//! 기호 사전(트레이 아이콘·덱 타일·막대·말풍선이 같다): 정상 ● 꽉 찬 원 · 주의 ▲ 삼각형 · 위험 = **꽉 찬 원에서 "!" 를 뺀 도형**(트레이 아이콘과 같은 그림,
//! `tray/icon.rs`) · 알 수 없음 ○ 고리. 위험 "!" 를 글자로 쓰면 가늘어 문장부호처럼 읽혀서 도형으로 그린다.
//!
//! 가장자리는 부드럽게(알파) — 바탕색이 단색(막대·말풍선 바탕)이라 알파를 바탕색과 미리 섞어 `SetPixelV` 로 찍는다(비트맵·AlphaBlend 불필요).

use crate::tray::icon::circle_pixels;
use crate::win;
use pcdeck_core::model::GaugeLevel;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{HDC, SetPixelV};

type Rgb = (u8, u8, u8);

/// `size`×`size` 칸에서 그 상태의 모양 알파(0~1) — 위→아래, 왼→오른.
pub fn alpha_map(level: GaugeLevel, size: i32) -> Vec<f64> {
    let n = size.max(1);
    match level {
        GaugeLevel::Caution => triangle_alpha(n),
        _ => circle_pixels(n, (255, 255, 255), level).into_iter().map(|p| f64::from(p >> 24) / 255.0).collect(),
    }
}

/// 위로 뾰족한 삼각형(밑변 0.92n · 높이 0.8n, 칸 가운데) — 4×4 표본으로 가장자리를 부드럽게.
fn triangle_alpha(n: i32) -> Vec<f64> {
    let nf = f64::from(n);
    let (top, bottom, half_base) = (nf * 0.12, nf * 0.92, nf * 0.46);
    let cx = nf / 2.0;
    let inside = |x: f64, y: f64| {
        if y < top || y > bottom {
            return false;
        }
        let w = half_base * (y - top) / (bottom - top);
        (x - cx).abs() <= w
    };
    let mut out = Vec::with_capacity((n * n) as usize);
    for py in 0..n {
        for px in 0..n {
            let mut hit = 0;
            for sy in 0..4 {
                for sx in 0..4 {
                    if inside(f64::from(px) + (f64::from(sx) + 0.5) / 4.0, f64::from(py) + (f64::from(sy) + 0.5) / 4.0) {
                        hit += 1;
                    }
                }
            }
            out.push(f64::from(hit) / 16.0);
        }
    }
    out
}

/// `r` 의 가운데에 `size`×`size` 로 그린다. `color` = 상태 색, `bg` = 그 자리의 바탕색(알파를 미리 섞는다).
pub fn draw(hdc: HDC, r: RECT, size: i32, level: GaugeLevel, color: Rgb, bg: Rgb) {
    let n = size.max(1);
    let left = r.left + ((r.right - r.left) - n) / 2;
    let top = r.top + ((r.bottom - r.top) - n) / 2;
    let map = alpha_map(level, n);
    let mix = |c: u8, b: u8, a: f64| (f64::from(c) * a + f64::from(b) * (1.0 - a)).round() as u8;
    for y in 0..n {
        for x in 0..n {
            let a = map[(y * n + x) as usize];
            if a <= 0.0 {
                continue;
            }
            let c = (mix(color.0, bg.0, a), mix(color.1, bg.1, a), mix(color.2, bg.2, a));
            // SAFETY: 우리가 만든 메모리 DC 의 한 점 — 범위 밖이면 SetPixelV 가 실패할 뿐이다.
            unsafe {
                let _ = SetPixelV(hdc, left + x, top + y, win::rgb(c.0, c.1, c.2));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(m: &[f64], n: i32, x: i32, y: i32) -> f64 {
        m[(y * n + x) as usize]
    }

    /// 네 상태의 모양이 서로 다르고, 위험은 꽉 찬 원에서 "!" 자리만 빠진다(트레이 아이콘과 같은 그림).
    #[test]
    fn four_marks_differ_and_danger_is_a_filled_circle_without_the_bang() {
        let n = 16;
        let all = [GaugeLevel::Normal, GaugeLevel::Caution, GaugeLevel::Danger, GaugeLevel::Unknown].map(|l| alpha_map(l, n));
        for i in 0..4 {
            for j in (i + 1)..4 {
                assert_ne!(all[i], all[j], "{i} 와 {j}");
            }
        }
        assert_eq!(at(&all[0], n, 7, 7), 1.0, "정상: 꽉 찬 원");
        assert!(at(&all[2], n, 4, 7) > 0.9 && at(&all[2], n, 11, 7) > 0.9, "위험: 원은 그대로");
        assert_eq!(at(&all[2], n, 7, 5), 0.0, "위험: '!' 줄기 자리가 빠짐");
        assert_eq!(at(&all[3], n, 7, 7), 0.0, "알 수 없음: 고리 속");
        assert!(at(&all[1], n, 7, 12) > 0.9 && at(&all[1], n, 1, 2) == 0.0, "주의: 아래가 넓은 삼각형");
        // 위험 모양은 트레이 아이콘의 알파와 같다(기호가 하나)
        let tray = circle_pixels(n, (255, 255, 255), GaugeLevel::Danger);
        for (i, p) in tray.iter().enumerate() {
            assert!((f64::from(p >> 24) / 255.0 - all[2][i]).abs() < 1e-9);
        }
    }
}
