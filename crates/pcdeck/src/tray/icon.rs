//! 트레이 상태 아이콘 그림 — 상태 색 원 + **모양 단서**(SPEC-R13 D-10: 색만으로 상태를 전하지 않는다).
//!
//! 툴팁에만 글자가 있어 아이콘은 색 하나로 상태를 알렸다. 모양을 더해 색을 못 가리는 사람·고대비에서도 구분된다:
//! 정상 = 꽉 찬 원 · 주의 = 가운데 가로 막대를 뺀 원(−) · 위험 = 느낌표를 뺀 원(!) · 알 수 없음 = 속이 빈 고리.
//! 뺀 자리는 투명해 작업 표시줄 바탕이 보인다(아이콘 한 변 16 px 에서도 구분되는 굵기 — 시험이 자리를 확인한다).

use pcdeck_core::model::GaugeLevel;

/// 원 안에서 투명하게 빼는 모양(원 중심 기준, 반지름 `r` 의 몇 배인가).
fn cutout(level: GaugeLevel, dx: f64, dy: f64, r: f64) -> bool {
    let (x, y) = (dx / r, dy / r);
    match level {
        GaugeLevel::Normal => false,
        // 가로 막대: 폭 0.9r · 높이 0.3r
        GaugeLevel::Caution => x.abs() <= 0.45 && y.abs() <= 0.15,
        // 느낌표: 위쪽 세로 막대(폭 0.28r) + 아래 점(지름 0.3r)
        GaugeLevel::Danger => (x.abs() <= 0.14 && (-0.55..=0.12).contains(&y)) || (x.powi(2) + (y - 0.45).powi(2)).sqrt() <= 0.16,
        // 고리: 안쪽 원을 뺀다
        GaugeLevel::Unknown => (x.powi(2) + y.powi(2)).sqrt() <= 0.55,
    }
}

/// 원 아이콘의 BGRA(미리 곱한 알파) 픽셀, 위→아래. 가장자리는 1px 부드럽게. `level` 의 모양 단서를 투명하게 뺀다.
pub fn circle_pixels(size: i32, color: (u8, u8, u8), level: GaugeLevel) -> Vec<u32> {
    let n = size.max(1);
    let c = (n as f64 - 1.0) / 2.0;
    let r = n as f64 * 0.42;
    let mut out = Vec::with_capacity((n * n) as usize);
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = (x as f64 - c, y as f64 - c);
            let d = (dx.powi(2) + dy.powi(2)).sqrt();
            let mut a = (r + 0.5 - d).clamp(0.0, 1.0);
            if cutout(level, dx, dy, r) {
                a = 0.0;
            }
            let ai = (a * 255.0).round() as u32;
            let pm = |v: u8| (f64::from(v) * a).round() as u32;
            out.push((ai << 24) | (pm(color.0) << 16) | (pm(color.1) << 8) | pm(color.2));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(px: &[u32], size: i32, x: i32, y: i32) -> u32 {
        px[(y * size + x) as usize] >> 24
    }

    #[test]
    fn normal_circle_is_opaque_in_center_and_clear_in_corner() {
        let px = circle_pixels(16, (0xff, 0x00, 0x00), GaugeLevel::Normal);
        assert_eq!(px.len(), 256);
        let center = px[8 * 16 + 8];
        assert_eq!(center >> 24, 255);
        assert_eq!((center >> 16) & 0xff, 0xff);
        assert_eq!(px[0] >> 24, 0, "모서리는 투명");
    }

    /// 네 상태의 그림이 서로 다르고(색을 빼도 구분), 16 px 에서 단서 자리가 실제로 투명하다.
    #[test]
    fn four_states_differ_by_shape_not_only_by_color() {
        let c = (0x80, 0x80, 0x80);
        let all = [GaugeLevel::Normal, GaugeLevel::Caution, GaugeLevel::Danger, GaugeLevel::Unknown].map(|l| circle_pixels(16, c, l));
        for i in 0..4 {
            for j in (i + 1)..4 {
                assert_ne!(all[i], all[j], "상태 {i} 와 {j} 의 모양이 같다");
            }
        }
        // 같은 색인데도 모양이 다르다 = 색이 없어도 구분된다. 단서 자리의 투명(가운데 가로 줄·느낌표 줄기·고리 속)
        assert_eq!(alpha(&all[1], 16, 7, 7), 0, "주의: 가운데 막대 자리는 투명");
        assert!(alpha(&all[1], 16, 7, 3) > 200, "주의: 막대 위쪽 살은 그대로");
        assert_eq!(alpha(&all[2], 16, 7, 5), 0, "위험: 느낌표 줄기 자리는 투명");
        assert!(alpha(&all[2], 16, 4, 7) > 200, "위험: 줄기 옆 살은 그대로");
        assert_eq!(alpha(&all[3], 16, 7, 7), 0, "알 수 없음: 고리 속은 투명");
        assert!(alpha(&all[3], 16, 7, 2) > 200, "알 수 없음: 고리 살은 그대로");
        assert_eq!(alpha(&all[0], 16, 7, 7), 255, "정상: 꽉 찬 원");
    }
}
