//! 시스템 타일 (R7-S0 실험 → R7-S1 덱의 첫 타일): 둥근 타일 + 링 게이지 3개(메모리 커밋·CPU·디스크 사용) + 메모리 추이 선 +
//! 기존 패널의 세 줄("커밋 차지 a / b GB (n%) · 정상" · "여유 메모리 최근 5분 최소 x GB" · "C: 여유 n GB" — 03 고정 문구 그대로).
//!
//! 도형은 [`Scene`] 에 쌓아 GDI+ 로, 숫자·이름은 GDI 글자로 그린다(`scene.rs`).

use super::model::{NO_VALUE, sys_cpu, sys_disk, sys_header, sys_memory, sys_trend};
use super::layout::{RING_R_DIP, RING_STROKE_DIP};
use super::scene::{Align, F, Scene, Shape, Txt};
use super::tiles::{Ctx, tile_bg};
use super::trend;
use crate::gfx;
use crate::theme::{self, Color as C};
use pcdeck_core::model::GaugeLevel;
use windows::Win32::Foundation::RECT;

/// 추이 선 점들 (물리 px). 가로 = 시간: 맨 오른쪽이 최신, 점 사이 = 한 틱(`trend::CAP` 칸을 폭에 나눔) — 값이 적으면 선이
/// 오른쪽 일부만 차지한다(시간 축을 늘려 꾸미지 않음). 세로 = 커밋 비율, 최소 10%p 폭으로 자동 맞춤.
fn spark_points(values: &[f64], r: RECT, inset: f32) -> Vec<(f32, f32)> {
    if values.len() < 2 {
        return Vec::new();
    }
    let (lo, hi) = values.iter().fold((f64::MAX, f64::MIN), |(a, b), &v| (a.min(v), b.max(v)));
    let span = (hi - lo).max(0.10);
    let base = (hi + lo) / 2.0 - span / 2.0;
    let (l, rr) = (r.left as f32 + inset, r.right as f32 - inset);
    let (t, b) = (r.top as f32 + inset, r.bottom as f32 - inset);
    let step = (rr - l) / (trend::CAP - 1) as f32;
    let n = values.len();
    values
        .iter()
        .enumerate()
        .map(|(i, &v)| (rr - (n - 1 - i) as f32 * step, b - ((v - base) / span) as f32 * (b - t)))
        .collect()
}

/// 링 하나 (바탕 원 + 12시에서 시계 방향으로 채운 원호).
pub(super) fn ring(sc: &mut Scene, r: RECT, radius: f32, stroke: f32, value: Option<f64>, rgb: (u8, u8, u8)) {
    let (cx, cy) = ((r.left + r.right) as f32 / 2.0, (r.top + r.bottom) as f32 / 2.0);
    sc.shapes.push(Shape::Arc { cx, cy, r: radius, w: stroke, start: 0.0, sweep: 360.0, color: theme::ring_track_argb(), round: false });
    if let Some(v) = value {
        // 12시에서 시계 방향 (GDI+ 각도 = 3시 기준 시계 방향 → -90)
        let sweep = 360.0 * v.clamp(0.0, 1.0) as f32;
        sc.shapes.push(Shape::Arc { cx, cy, r: radius, w: stroke, start: -90.0, sweep, color: gfx::argb(rgb, 0xff), round: true });
    }
}

/// 라벨 한 줄 — 상태가 있으면 `이름 [기호 도형] 상태 글자`, 없으면(CPU) 이름만. `bg` = 타일 바탕색.
fn status_line(name: &str, level: Option<GaugeLevel>, r: RECT, bg: (u8, u8, u8)) -> Txt {
    match level {
        Some(lv) => Txt::Status {
            name: (name.to_owned(), theme::get(C::Muted)),
            level: lv,
            mark: theme::level_rgb(lv),
            label: (crate::text::level_label(lv).to_owned(), theme::get(C::Muted)),
            bg,
            r,
            f: F::Small,
            align: Align::Center,
        },
        None => Txt::Parts { parts: vec![(name.to_owned(), theme::get(C::Muted))], r, f: F::Small, align: Align::Center },
    }
}

/// 시스템 타일 장면.
pub(super) fn build(sc: &mut Scene, cx: &Ctx) {
    let p = cx.p;
    let s = &p.layout.sys;
    let c = &p.content.system;
    let fx = |dip: f64| gfx::pxf(p.dpi, dip);
    tile_bg(sc, cx, s.tile);
    let commit_rgb = theme::level_rgb(c.commit_level);
    let rings: [(Option<u32>, (u8, u8, u8)); 3] =
        [(c.commit_pct, commit_rgb), (p.cpu, theme::get(C::Accent)), (c.disk_pct, theme::level_rgb(c.disk_level))];
    for (i, (v, rgb)) in rings.iter().enumerate() {
        let share = v.map(|v| f64::from(v.min(100)) / 100.0 * cx.mo.rings[i]);
        ring(sc, s.rings[i], fx(RING_R_DIP), fx(RING_STROKE_DIP), share, *rgb);
    }
    let values = trend::snapshot();
    let inset = fx(3.0);
    let pts = spark_points(&values, s.spark, inset);
    if !pts.is_empty() {
        let sp = s.spark;
        let w = (sp.right - sp.left) as f32;
        let last = pts.last().copied();
        sc.shapes.push(Shape::Line {
            pts,
            w: fx(1.5),
            color: gfx::argb(commit_rgb, 0xff),
            clip: (cx.mo.spark < 1.0).then(|| (sp.left as f32, sp.top as f32, w * cx.mo.spark as f32 + inset, (sp.bottom - sp.top) as f32)),
        });
        if cx.mo.spark >= 1.0
            && let Some((x, y)) = last
        {
            sc.shapes.push(Shape::Dot { cx: x, cy: y, r: fx(2.0), color: gfx::argb(commit_rgb, 0xff) });
        }
    }
    sc.text(sys_header(), s.header, F::Header, theme::get(C::Muted), Align::Left);
    let names = [sys_memory(), sys_cpu(), sys_disk()];
    let levels = [Some(c.commit_level), None, Some(c.disk_level)];
    for i in 0..3 {
        let num = rings[i].0.map_or_else(|| NO_VALUE.to_owned(), |v| v.to_string());
        sc.text(num, s.rings[i], F::Title, theme::get(C::Text), Align::Center);
        // 색만으로 상태를 전하지 않는다: 이름 + 상태 기호 도형(막대 디스크 칩과 같은 `level_mark` — 위험 "!" 는 글자가 아니라 도형) + "정상/주의/위험"
        sc.texts.push(status_line(names[i], levels[i], s.labels[i], theme::get(C::Card)));
    }
    let pc = &p.content;
    sc.text(pc.commit_line.clone(), s.commit_text, F::Small, theme::get(C::Text), Align::Left);
    sc.text(pc.avail_line.clone(), s.avail, F::Small, theme::get(C::Muted), Align::Left);
    sc.text(pc.disk_line.clone(), s.disk, F::Small, theme::get(C::Muted), Align::Right);
    sc.text(sys_trend(), s.spark_caption, F::Small, theme::get(C::Muted), Align::Left);
    if values.len() < 2 {
        sc.text(NO_VALUE, s.spark, F::Small, theme::get(C::Muted), Align::Left);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r() -> RECT {
        RECT { left: 0, top: 0, right: 100, bottom: 16 }
    }

    /// 시스템 타일의 상태 줄: 상태가 있으면 이름 + 도형 + 상태 글자, 상태 글자에 "!" 같은 기호 글자가 섞이지 않는다.
    #[test]
    fn labels_with_a_level_use_the_mark_shape_and_the_cpu_label_has_none() {
        for lv in [GaugeLevel::Normal, GaugeLevel::Caution, GaugeLevel::Danger, GaugeLevel::Unknown] {
            match status_line("Memory", Some(lv), r(), (0, 0, 0)) {
                Txt::Status { name, level, label, .. } => {
                    assert_eq!((name.0.as_str(), level), ("Memory", lv));
                    assert!(!label.0.contains(['!', '●', '▲', '○']), "상태 기호는 글자가 아니라 도형: {}", label.0);
                }
                _ => panic!("{lv:?}: 상태가 있으면 도형 줄이어야 한다"),
            }
        }
        match status_line("CPU", None, r(), (0, 0, 0)) {
            Txt::Parts { parts, .. } => assert_eq!(parts.len(), 1, "CPU 는 이름만"),
            _ => panic!("상태 없는 줄은 글자만"),
        }
    }
}
