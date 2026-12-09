//! WCAG 2.x 상대 휘도·명암비 (시험 전용 — SPEC-R13 D-9). `tools/check_theme.py` 와 같은 공식.
//!
//! sRGB 채널 c(0~1): c ≤ 0.04045 면 c/12.92, 아니면 ((c+0.055)/1.055)^2.4. 휘도 L = 0.2126 R + 0.7152 G + 0.0722 B.
//! 명암비 = (밝은 L + 0.05) / (어두운 L + 0.05) — 1 ~ 21.

fn channel(v: u8) -> f64 {
    let c = f64::from(v) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// 상대 휘도(0 = 검정, 1 = 흰색).
pub fn luminance(rgb: (u8, u8, u8)) -> f64 {
    0.2126 * channel(rgb.0) + 0.7152 * channel(rgb.1) + 0.0722 * channel(rgb.2)
}

/// 두 색의 명암비(순서 무관).
pub fn ratio(a: (u8, u8, u8), b: (u8, u8, u8)) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        assert!((ratio((0, 0, 0), (255, 255, 255)) - 21.0).abs() < 1e-9);
        assert!((ratio((7, 7, 7), (7, 7, 7)) - 1.0).abs() < 1e-9);
        // 널리 쓰는 예: #777777 on 흰색 ≈ 4.48 (본문 기준 미달)
        let r = ratio((0x77, 0x77, 0x77), (255, 255, 255));
        assert!((r - 4.48).abs() < 0.01, "{r}");
        assert_eq!(ratio((1, 2, 3), (200, 100, 50)), ratio((200, 100, 50), (1, 2, 3)));
    }
}
