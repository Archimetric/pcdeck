//! 덱 타일 장면 (R7-S1) — 오늘 일정 · 음악 · 타이머 · Claude · 작업 모드 · 가장 많이 쓰는 프로그램 · 메모 · 아래 줄.
//! 시스템 타일은 `systile.rs`. 도형·글자는 [`Scene`] 에 쌓고 `scene.rs` 가 그린다.
//!
//! 색만으로 상태를 전하지 않는다: 다음 일정 = "▶" + "N분 뒤", 지난 일정 = "끝", 재생 상태 = "재생 중"/"일시정지" 글자,
//! 적용 중 모드 = "●" 기호, 못 쓰는 버튼 = 흐림 + 접근성 이름 "(누를 수 없음)".

use super::PanelState;
use super::layout::{TIMER_RING_R_DIP, TIMER_RING_STROKE_DIP};
use super::model::{
    self, ACTIVE_MARK, MusicKind, NO_VALUE, PanelButton, agenda_header, glitch_label, modes_header, music_header, open_dashboard_label,
    optimize_label, pin_label, pinned_label, programs_header, session_header, settings_label, timer_header,
};
use super::scene::{Align, F, Scene, Shape, Txt};
use crate::gfx;
use crate::theme::{self, BtnState, Color as C};
use crate::widgets_ui::model as wmodel;
use crate::win;
use pcdeck_core::agenda;
use crate::ui_text;
use pcdeck_core::media::MediaAction;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::HDC;

/// 한 번 그리는 동안의 값.
pub(super) struct Ctx<'a> {
    pub p: &'a PanelState,
    /// 글자 너비 재기용 (메모리 DC)
    pub hdc: HDC,
    pub mo: super::model::Motion,
    /// 지금 (UTC ms — 타이머·음악 진행)
    pub now_ms: i64,
    /// 이퀄라이저 위상(초) — 움직임이 꺼져 있으면 None(정지 그림)
    pub eq_t: Option<f64>,
}

impl Ctx<'_> {
    fn px(&self, dip: f64) -> i32 {
        win::px(self.p.dpi, dip)
    }

    fn fx(&self, dip: f64) -> f32 {
        gfx::pxf(self.p.dpi, dip)
    }

    fn width(&self, f: F, s: &str) -> i32 {
        win::text_width(self.hdc, self.p.fonts.get(f), s)
    }
}

/// 타일 바탕(둥근 채움 + 1px 테두리).
pub(super) fn tile_bg(sc: &mut Scene, cx: &Ctx, r: RECT) {
    sc.round(r, cx.p.layout.tile_radius, theme::get(C::Card), Some(theme::get(C::Hair)));
}

/// 버튼 하나 (둥근 채움 + 가운데 글자). 가장자리는 상태·테마별(`theme::button_edge` 표): 밝은 테마는 보통 버튼에 선이 없고(진한 `btn` 채움만),
/// 고른 버튼만 강조색 선, 고대비는 실선. **누를 수 없는 버튼**은 채움 없이(타일 바탕) 가장자리만 — 어두운 테마는 실선, 밝은·고대비는 점선 —
/// 글자는 흐린 색(`Dim`, 고대비 GRAYTEXT)이라 색만으로 구분하지 않는다(D-10).
fn button(sc: &mut Scene, cx: &Ctx, r: RECT, label: &str, fill: (u8, u8, u8), ink: (u8, u8, u8), f: F, state: BtnState) {
    let (fill, ink) = if state == BtnState::Disabled { (theme::get(C::Card), theme::get(C::Dim)) } else { (fill, ink) };
    sc.round_button(r, cx.px(8.0), fill, theme::button_edge(state));
    sc.text(label, r, f, ink, Align::Center);
}

/// 원 버튼 가장자리 — 실선은 고리 하나, 점선은 짧은 호 12개.
fn circle_edge(sc: &mut Scene, cx: &Ctx, (x, y): (f32, f32), radius: f32, edge: theme::BtnEdge) {
    let w = cx.fx(1.0).max(1.0);
    let color = gfx::argb(edge.color, 0xff);
    let r = radius - w / 2.0;
    if edge.dashed {
        for i in 0..12 {
            sc.shapes.push(Shape::Arc { cx: x, cy: y, r, w, start: i as f32 * 30.0, sweep: 15.0, color, round: false });
        }
    } else {
        sc.shapes.push(Shape::Arc { cx: x, cy: y, r, w, start: 0.0, sweep: 360.0, color, round: false });
    }
}

// ---------------------------------------------------------------- 오늘 일정

pub(super) fn agenda(sc: &mut Scene, cx: &Ctx) {
    let l = &cx.p.layout.agenda;
    let a = &cx.p.content.agenda;
    tile_bg(sc, cx, l.tile);
    sc.text(agenda_header(), l.header, F::Header, theme::get(C::Muted), Align::Left);
    // 제목 줄 오른쪽 작은 단추 [Google 캘린더 열기] (R-023) — 일정이 있든 없든, 구글 캘린더 연결 여부와 상관없이 늘 그린다
    button(sc, cx, l.open, crate::agenda_ui::open_google_calendar(), theme::get(C::Btn), theme::get(C::Text), F::Small, BtnState::Normal);
    if a.rows.is_empty() {
        if let Some(t) = a.empty_text {
            let r = RECT { left: l.rows[0].left + cx.px(4.0), right: l.rows[0].right - cx.px(4.0), ..l.rows[0] };
            sc.text(t, r, F::Main, theme::get(C::Text), Align::Left);
        }
        if let Some(h) = a.empty_hint {
            let r = RECT { left: l.rows[1].left + cx.px(4.0), right: l.rows[1].right - cx.px(4.0), ..l.rows[1] };
            sc.texts.push(Txt::Wrap { s: h.to_owned(), r: RECT { bottom: l.rows[2].bottom, ..r }, f: F::Small, color: theme::get(C::Muted) });
        }
        return;
    }
    let mark_w = cx.px(12.0);
    let time_w = cx.px(38.0);
    let gap = cx.px(8.0);
    for (i, (row, r)) in a.rows.iter().zip(l.rows.iter()).enumerate() {
        let meta = cx.p.content.agenda_meta.get(i);
        let inner = RECT { left: r.left + cx.px(6.0), right: r.right - cx.px(6.0), ..*r };
        if row.next {
            sc.round(*r, cx.px(7.0), theme::get(C::NextRow), None);
            sc.shapes.push(Shape::Rect { x: r.left as f32, y: r.top as f32 + cx.fx(3.0), w: cx.fx(2.0), h: (r.bottom - r.top) as f32 - cx.fx(6.0), color: gfx::argb(theme::get(C::CautionStrong), 0xff) });
            sc.text(agenda::text::NEXT_MARK, RECT { right: inner.left + mark_w, ..inner }, F::Small, theme::get(C::Caution), Align::Left);
        }
        let time_r = RECT { left: inner.left + mark_w, right: inner.left + mark_w + time_w, ..inner };
        let (time_ink, title_ink, title_f) = if row.past {
            (theme::get(C::Muted), theme::get(C::Muted), F::Main)
        } else if row.next {
            (theme::get(C::Caution), theme::get(C::Text), F::Title)
        } else {
            (theme::get(C::Soft), theme::get(C::Text), F::Main)
        };
        // 시각 자리(종일이면 "종일" — R7 S4). 제목·글자는 `agenda::view` 값만 그린다(요구 6), GDI 는 한 줄·말줄임·DT_NOPREFIX(`scene.rs`)
        sc.text(super::model::agenda_time(row, meta), time_r, F::Main, time_ink, Align::Left);
        // 오른쪽 메모: 상태("끝"·"42분 뒤") · 모드 이름 · 출처("구글"/"pcdeck")
        let mut parts: Vec<(String, (u8, u8, u8))> = Vec::new();
        if let Some(st) = &row.status_text {
            parts.push((st.clone(), if row.next { theme::get(C::Caution) } else { theme::get(C::Muted) }));
        }
        if let Some(m) = &row.mode_name {
            if !parts.is_empty() {
                parts.push(("·".to_owned(), theme::get(C::Muted)));
            }
            parts.push((m.clone(), theme::get(C::Muted)));
        }
        if let Some(m) = meta {
            if !parts.is_empty() {
                parts.push(("·".to_owned(), theme::get(C::Muted)));
            }
            parts.push((m.source.label().to_owned(), theme::get(C::Muted)));
        }
        let note_w = if parts.is_empty() {
            0
        } else {
            let sp = cx.width(F::Small, " ");
            parts.iter().map(|(s, _)| cx.width(F::Small, s)).sum::<i32>() + sp * (parts.len() as i32 - 1)
        };
        let max_note = (inner.right - time_r.right) * 45 / 100;
        let note_l = inner.right - note_w.min(max_note);
        sc.text(row.title.clone(), RECT { left: time_r.right + gap, right: note_l - gap, ..inner }, title_f, title_ink, Align::Left);
        if !parts.is_empty() {
            sc.texts.push(Txt::Parts { parts, r: RECT { left: note_l, ..inner }, f: F::Small, align: Align::Right });
        }
    }
    if a.more > 0 {
        sc.text(crate::agenda_ui::more_text(a.more), l.more, F::Small, theme::get(C::Muted), Align::Left);
    }
}

// ---------------------------------------------------------------- 음악

/// 미디어 버튼 그림 (◀▌ · ▶ / ▌▌ · ▐▶) — 원 안에.
fn media_icon(sc: &mut Scene, cx: &Ctx, a: MediaAction, playing: bool, r: RECT, ink: (u8, u8, u8)) {
    let (mx, my) = ((r.left + r.right) as f32 / 2.0, (r.top + r.bottom) as f32 / 2.0);
    let s = cx.fx(5.0);
    let c = gfx::argb(ink, 0xff);
    let bar = cx.fx(1.8);
    match a {
        MediaAction::Prev => {
            sc.shapes.push(Shape::Rect { x: mx - s, y: my - s, w: bar, h: 2.0 * s, color: c });
            sc.shapes.push(Shape::Poly { pts: vec![(mx + s, my - s), (mx + s, my + s), (mx - s + bar, my)], color: c });
        }
        MediaAction::Next => {
            sc.shapes.push(Shape::Rect { x: mx + s - bar, y: my - s, w: bar, h: 2.0 * s, color: c });
            sc.shapes.push(Shape::Poly { pts: vec![(mx - s, my - s), (mx - s, my + s), (mx + s - bar, my)], color: c });
        }
        MediaAction::Toggle if playing => {
            let w = cx.fx(2.6);
            sc.shapes.push(Shape::Rect { x: mx - s * 0.75, y: my - s, w, h: 2.0 * s, color: c });
            sc.shapes.push(Shape::Rect { x: mx + s * 0.75 - w, y: my - s, w, h: 2.0 * s, color: c });
        }
        MediaAction::Toggle => {
            sc.shapes.push(Shape::Poly { pts: vec![(mx - s * 0.7, my - s), (mx - s * 0.7, my + s), (mx + s, my)], color: c });
        }
    }
}

pub(super) fn music(sc: &mut Scene, cx: &Ctx) {
    let l = &cx.p.layout.music;
    let m = &cx.p.content.music;
    tile_bg(sc, cx, l.tile);
    sc.text(music_header(), l.header, F::Header, theme::get(C::Muted), Align::Left);
    // 앨범 자리: 강조색 옅은 둥근 사각형 + 이퀄라이저 막대 4개(재생 중일 때만 움직임 — 애니메이션 효과가 꺼져 있으면 정지 그림)
    sc.round(l.art, cx.px(10.0), theme::get(C::ArtFill), None);
    let bars = 4;
    let bw = cx.fx(3.0);
    let bg = cx.fx(3.0);
    let total = bars as f32 * bw + (bars - 1) as f32 * bg;
    let (al, ab) = ((l.art.left + l.art.right) as f32 / 2.0 - total / 2.0, l.art.bottom as f32 - cx.fx(14.0));
    let hmax = cx.fx(20.0);
    let ink = if m.playing() { theme::get(C::Accent) } else { theme::get(C::Muted) };
    for i in 0..bars {
        let h = match (m.playing(), cx.eq_t) {
            (true, Some(t)) => 0.3 + 0.7 * ((t * std::f64::consts::PI * 1.6 + f64::from(i) * 0.9).sin().abs()),
            (true, None) => [0.55, 0.9, 0.4, 0.7][i as usize],
            (false, _) => 0.25,
        } as f32;
        sc.shapes.push(Shape::Rect { x: al + i as f32 * (bw + bg), y: ab - hmax * h, w: bw, h: hmax * h, color: gfx::argb(ink, 0xff) });
    }
    match m.kind {
        MusicKind::Session => {
            if let Some(st) = crate::text::playback_label(m.status) {
                sc.text(st, l.header, F::Small, if m.playing() { theme::get(C::Accent) } else { theme::get(C::Muted) }, Align::Right);
            }
            sc.text(m.title.clone(), l.title, F::Title, theme::get(C::Text), Align::Left);
            sc.text(m.artist_line.clone(), l.artist, F::Small, theme::get(C::Muted), Align::Left);
            if let Some((pos, dur)) = m.progress(pcdeck_core::now_ms()) {
                let pr = l.progress;
                let tw = cx.width(F::Small, &model::mmss(dur.max(pos))) + cx.px(6.0);
                let left_t = RECT { right: pr.left + tw, ..pr };
                let right_t = RECT { left: pr.right - tw, ..pr };
                sc.text(model::mmss(pos), left_t, F::Small, theme::get(C::Muted), Align::Left);
                sc.text(model::mmss(dur), right_t, F::Small, theme::get(C::Muted), Align::Right);
                let (bl, br) = (left_t.right as f32, right_t.left as f32);
                let cy = (pr.top + pr.bottom) as f32 / 2.0;
                let h = cx.fx(3.0);
                sc.shapes.push(Shape::Rect { x: bl, y: cy - h / 2.0, w: br - bl, h, color: gfx::argb(theme::get(C::Track), 0xff) });
                let share = if dur > 0 { pos as f32 / dur as f32 } else { 0.0 };
                sc.shapes.push(Shape::Rect { x: bl, y: cy - h / 2.0, w: (br - bl) * share.clamp(0.0, 1.0), h, color: gfx::argb(theme::get(C::Accent), 0xff) });
            }
            for (b, r, ok) in model::music_buttons(&cx.p.layout, m) {
                let PanelButton::Media(a) = b else { continue };
                let primary = a == MediaAction::Toggle && ok;
                let fill = if primary { theme::get(C::Accent) } else { theme::get(C::Btn) };
                let (cxr, cyr) = ((r.left + r.right) as f32 / 2.0, (r.top + r.bottom) as f32 / 2.0);
                let radius = (r.right - r.left) as f32 / 2.0;
                // 누를 수 없는 원 버튼은 채움 없이 가장자리만(D-10 모양 단서 — 어두운 실선·밝은/고대비 점선), 보통 버튼의 선은 테마 표(`button_edge`)
                if ok {
                    sc.shapes.push(Shape::Dot { cx: cxr, cy: cyr, r: radius, color: gfx::argb(fill, 0xff) });
                }
                if let Some(e) = theme::button_edge(if ok { BtnState::Normal } else { BtnState::Disabled }) {
                    circle_edge(sc, cx, (cxr, cyr), radius, e);
                }
                let ink = if !ok { theme::get(C::Dim) } else if primary { theme::get(C::OnAccent) } else { theme::get(C::Text) };
                media_icon(sc, cx, a, m.playing(), r, ink);
            }
        }
        MusicKind::NoSession | MusicKind::Unavailable => {
            let t = ui_text::text(if m.kind == MusicKind::NoSession { "native.media.no_session" } else { "native.media.unavailable" });
            let r = RECT { top: l.title.top, bottom: l.artist.bottom, right: l.open.left - cx.px(8.0), ..l.title };
            sc.texts.push(Txt::Wrap { s: t.to_owned(), r, f: F::Main, color: theme::get(C::Muted) });
            button(sc, cx, l.open, ui_text::text("native.media.open_youtube_music"), theme::get(C::Btn), theme::get(C::Text), F::Small, BtnState::Normal);
        }
    }
}

// ---------------------------------------------------------------- 타이머

pub(super) fn timer(sc: &mut Scene, cx: &Ctx) {
    let l = &cx.p.layout.timer;
    let w = &cx.p.content.widgets;
    tile_bg(sc, cx, l.tile);
    if !w.available {
        sc.text(timer_header(), l.header, F::Header, theme::get(C::Muted), Align::Left);
        return;
    }
    sc.text(w.timer_text.clone(), l.header, F::Small, theme::get(C::Muted), Align::Left);
    let (share, clock, rgb) = match w.ring {
        Some(r) => (Some(r.share(cx.now_ms) * cx.mo.rings[0]), r.clock(cx.now_ms), if r.paused() { theme::get(C::Muted) } else { theme::get(C::CautionStrong) }),
        None => (None, NO_VALUE.to_owned(), theme::get(C::Muted)),
    };
    super::systile::ring(sc, l.ring, cx.fx(TIMER_RING_R_DIP), cx.fx(TIMER_RING_STROKE_DIP), share, rgb);
    sc.text(clock, l.clock, F::Big, if w.ring.is_some() { theme::get(C::Text) } else { theme::get(C::Muted) }, Align::Left);
    for (b, r, label) in model::widget_buttons(&cx.p.layout, w) {
        if b == PanelButton::NoteSave {
            continue; // 메모 타일이 그린다
        }
        let default = wmodel::is_default_choice(b);
        let (fill, ink) = if default { (theme::get(C::AccentFill), theme::get(C::OnAccentFill)) } else { (theme::get(C::Btn), theme::get(C::Text)) };
        button(sc, cx, r, &label, fill, ink, F::Small, if default { BtnState::Selected } else { BtnState::Normal });
    }
}

// ---------------------------------------------------------------- Claude

pub(super) fn claude(sc: &mut Scene, cx: &Ctx) {
    let (Some(l), Some(c)) = (&cx.p.layout.claude, &cx.p.content.claude) else { return };
    tile_bg(sc, cx, l.tile);
    sc.text(session_header(), l.header, F::Header, theme::get(C::Muted), Align::Left);
    // 막대 칩과 같은 점 색 + 칩 글자 (점 색만으로 알리지 않는다 — 아래 줄에 종류별 수를 글자로)
    sc.texts.push(Txt::Parts {
        parts: vec![(c.tone.glyph().to_owned(), crate::claude_ui::model::tone_rgb(c.tone)), (c.text.clone(), theme::get(C::Text))],
        r: l.chip,
        f: F::Title,
        align: Align::Left,
    });
    let detail = c.accessible.split_once(" — ").map_or(c.accessible.as_str(), |(_, d)| d);
    sc.texts.push(Txt::Wrap { s: detail.to_owned(), r: l.detail, f: F::Small, color: theme::get(C::Muted) });
}

// ---------------------------------------------------------------- 작업 모드

pub(super) fn modes(sc: &mut Scene, cx: &Ctx) {
    let lay = &cx.p.layout;
    let m = &cx.p.content.modes;
    tile_bg(sc, cx, lay.modes_tile);
    sc.text(modes_header(), lay.mode_heading, F::Header, theme::get(C::Muted), Align::Left);
    if m.optimize {
        // [일괄 최적화] (R2c-T3a) — 누르면 미리보기만, 진행 중이면 흐리게
        let r = RECT { top: lay.optimize.top - cx.px(2.0), ..lay.optimize };
        button(sc, cx, r, optimize_label(), theme::get(C::Btn), theme::get(C::Text), F::Small, if m.enabled { BtnState::Normal } else { BtnState::Disabled });
    }
    if let Some(active) = &m.active {
        let r = model::mode_active_rect(lay);
        sc.round_button(r, cx.px(8.0), theme::get(C::AccentFill), theme::button_edge(BtnState::Selected));
        let inner = RECT { left: r.left + cx.px(10.0), right: r.right - cx.px(6.0), ..r };
        sc.texts.push(Txt::Parts {
            parts: vec![(ACTIVE_MARK.to_owned(), theme::get(C::OnAccentFill)), (active.clone(), theme::get(C::OnAccentFill))],
            r: inner,
            f: F::Main,
            align: Align::Left,
        });
    }
    for (b, r, label) in model::mode_buttons(lay, m) {
        let usable = m.enabled || b == PanelButton::ModeAdd;
        let (fill, ink) = match (b, usable) {
            (PanelButton::ModeRevert, true) => (theme::get(C::Accent), theme::get(C::OnAccent)),
            _ => (theme::get(C::Btn), theme::get(C::Text)),
        };
        button(sc, cx, r, &label, fill, ink, F::Main, if usable { BtnState::Normal } else { BtnState::Disabled });
    }
    if let Some(line) = &m.line {
        sc.text(line.clone(), lay.mode_line, F::Small, theme::get(C::Muted), Align::Left);
    }
}

// ---------------------------------------------------------------- 가장 많이 쓰는 프로그램

pub(super) fn programs(sc: &mut Scene, cx: &Ctx) {
    let l = &cx.p.layout;
    let c = &cx.p.content;
    tile_bg(sc, cx, l.programs_tile);
    sc.text(programs_header(), l.heading, F::Header, theme::get(C::Muted), Align::Left);
    for (i, r) in l.rows.iter().enumerate() {
        if let Some((name, detail)) = c.programs.get(i) {
            let dw = cx.width(F::Small, detail) + cx.px(8.0);
            sc.text(name.clone(), RECT { right: r.right - dw, ..*r }, F::Small, theme::get(C::Text), Align::Left);
            sc.text(detail.clone(), *r, F::Small, theme::get(C::Muted), Align::Right);
        } else if i == 0
            && let Some(note) = &c.programs_note
        {
            sc.text(note.clone(), *r, F::Small, theme::get(C::Muted), Align::Left);
        }
    }
    if let Some(u) = &c.unreadable_line {
        sc.text(u.clone(), l.unreadable, F::Small, theme::get(C::Muted), Align::Left);
    }
}

// ---------------------------------------------------------------- 메모

pub(super) fn memo(sc: &mut Scene, cx: &Ctx) {
    let l = &cx.p.layout;
    let wp = &cx.p.content.widgets;
    tile_bg(sc, cx, l.memo_tile);
    if !wp.available {
        sc.text(wmodel::note_label(), l.note_label, F::Small, theme::get(C::Muted), Align::Left);
        return;
    }
    sc.text(wmodel::note_label(), l.note_label, F::Small, theme::get(C::Muted), Align::Left);
    // 입력 칸 테두리 (안의 글자는 EDIT 자식 창이 그린다)
    sc.round(l.note_box, cx.px(7.0), theme::get(C::Field), Some(theme::get(C::FieldLine)));
    button(sc, cx, l.note_save, wmodel::note_save_label(), theme::get(C::Btn), theme::get(C::Text), F::Main, BtnState::Normal);
    sc.texts.push(Txt::Wrap { s: wmodel::note_warning().to_owned(), r: l.note_warning, f: F::Small, color: theme::get(C::Muted) });
    let line = match &wp.note_status {
        Some(s) => format!("{s} · {}", wp.note_line),
        None => wp.note_line.clone(),
    };
    sc.text(line, l.note_line, F::Small, theme::get(C::Muted), Align::Left);
}

// ---------------------------------------------------------------- 아래 줄

pub(super) fn footer(sc: &mut Scene, cx: &Ctx) {
    let l = &cx.p.layout;
    for (b, r) in &l.buttons {
        let label = match b {
            PanelButton::Dashboard => open_dashboard_label(),
            PanelButton::Glitch => glitch_label(),
            PanelButton::Settings => settings_label(),
            _ => "",
        };
        button(sc, cx, *r, label, theme::get(C::Btn), theme::get(C::Text), F::Small, BtnState::Normal);
    }
    let (label, fill, ink) = if cx.p.pinned { (pinned_label(), theme::get(C::AccentFill), theme::get(C::OnAccentFill)) } else { (pin_label(), theme::get(C::Btn), theme::get(C::Text)) };
    button(sc, cx, l.pin, label, fill, ink, F::Small, if cx.p.pinned { BtnState::Selected } else { BtnState::Normal });
}
