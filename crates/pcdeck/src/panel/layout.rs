//! 덱 배치 — Win32 호출 없는 순수 계산 (R7-S1, C안 Compact Deck `docs/r7/design/Deck.dc.html`).
//!
//! 덱 = 막대 아래 한 창(폭 760 DIP, 높이 ≤ 440 DIP — 1080p·150% 의 작업 영역 약 1280×680 DIP 에 들어간다). 4칸 격자(칸 사이 8 DIP):
//!
//! ```text
//! ┌────────── 시스템 (2칸) ──────────┬────────── 오늘 일정 (2칸) ───────┐  140
//! ├────────── 음악 (2칸) ────────────┼── 타이머 (1칸) ─┬─ Claude (1칸) ─┤   96   (Claude 꺼짐 → 타이머 2칸)
//! ├────────── 작업 모드 (2칸) ────────┼──── 가장 많이 쓰는 프로그램 ────┤   82 / 130
//! ├────────── 메모 (2칸) ────────────┤                                  │   76
//! │                                  ├ [대시보드 열기][끊김 표시][설정][고정] ┤   28
//! └──────────────────────────────────┴──────────────────────────────────┘
//! ```
//! 높이 = 10 + 140 + 8 + 96 + 8 + 166 + 10 = 438 DIP.
//!
//! 작업 영역이 좁으면(폭 < 덱 + 여백) 폭을 줄이고(4칸 그대로, 최소 [`MIN_4COL_W_DIP`]), 그보다 좁으면 2칸으로 다시 쌓는다
//! ([`fit`]). 2칸은 높이가 약 2배라 작은 화면에서는 아래가 작업 영역을 넘을 수 있다 — 보고서에 적은 한계.
//! 크기·자리는 언제나 지금 DPI 하나에서 새로 계산한다(막대와 같은 규칙 — 이전 값에 비율을 곱하지 않음).

use crate::win::px;
use windows::Win32::Foundation::RECT;

pub const DECK_W_DIP: f64 = 760.0;
/// 4칸을 유지하는 가장 좁은 폭 — 이보다 좁으면 2칸으로 다시 쌓는다
pub const MIN_4COL_W_DIP: f64 = 640.0;
/// 2칸일 때 가장 좁은 폭 (막대 폭)
pub const MIN_2COL_W_DIP: f64 = 360.0;
/// 덱이 작업 영역 가장자리에서 떨어지는 여백
pub const EDGE_MARGIN_DIP: f64 = 8.0;
pub const PAD_DIP: f64 = 10.0;
pub const GAP_DIP: f64 = 8.0;
pub const DECK_RADIUS_DIP: f64 = 16.0;
pub const TILE_RADIUS_DIP: f64 = 12.0;
pub const ROW_A_DIP: f64 = 140.0;
pub const ROW_B_DIP: f64 = 96.0;
pub const MODES_H_DIP: f64 = 82.0;
pub const MEMO_H_DIP: f64 = 76.0;
pub const FOOTER_H_DIP: f64 = 28.0;
pub const PROGRAMS_H_DIP: f64 = MODES_H_DIP + GAP_DIP + MEMO_H_DIP - GAP_DIP - FOOTER_H_DIP;
#[cfg(test)]
pub const DECK_H_DIP: f64 = PAD_DIP + ROW_A_DIP + GAP_DIP + ROW_B_DIP + GAP_DIP + MODES_H_DIP + GAP_DIP + MEMO_H_DIP + PAD_DIP;
/// 막대 알약 아래 간격
pub const PANEL_GAP_DIP: f64 = 4.0;
/// 미리보기·모드 말풍선 카드가 덱 옆에 설 자리(카드 폭 = 막대 폭 360 + 간격 6) — 화면이 넉넉하면 덱을 그만큼 왼쪽으로 민다
pub const CARD_LANE_DIP: f64 = 366.0;

const TILE_PX_DIP: f64 = 12.0;
const TILE_PY_DIP: f64 = 8.0;
pub const RING_BOX_DIP: f64 = 42.0;
pub const RING_R_DIP: f64 = 16.0;
pub const RING_STROKE_DIP: f64 = 4.5;
pub const TIMER_RING_DIP: f64 = 34.0;
pub const TIMER_RING_R_DIP: f64 = 13.5;
pub const TIMER_RING_STROKE_DIP: f64 = 4.0;
pub const MEDIA_BTN_DIP: f64 = 28.0;
pub const ART_DIP: f64 = 48.0;
const CAPTION_W_DIP: f64 = 80.0;
pub const NOTE_LABEL_W_DIP: f64 = 34.0;
pub const NOTE_SAVE_W_DIP: f64 = 52.0;
pub const OPTIMIZE_W_DIP: f64 = 88.0;
pub const YT_BTN_W_DIP: f64 = 128.0;
/// 오늘 일정 제목 줄의 [Google 캘린더 열기] 폭 (R-023)
pub const GCAL_BTN_W_DIP: f64 = 112.0;
pub const AGENDA_ROWS: usize = 4;
pub const PROGRAM_ROWS: usize = 5;

/// 덱 폭·칸 수 (작업 영역 폭으로 정한다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fit {
    pub w: i32,
    pub cols: u8,
}

/// `work_w` = 작업 영역 폭(px). None 이면 기본 760 DIP 4칸.
pub fn fit(dpi: u32, work_w: Option<i32>) -> Fit {
    let full = px(dpi, DECK_W_DIP);
    let Some(ww) = work_w else { return Fit { w: full, cols: 4 } };
    let avail = ww - 2 * px(dpi, EDGE_MARGIN_DIP);
    if avail >= full {
        Fit { w: full, cols: 4 }
    } else if avail >= px(dpi, MIN_4COL_W_DIP) {
        Fit { w: avail, cols: 4 }
    } else {
        Fit { w: avail.max(px(dpi, MIN_2COL_W_DIP)), cols: 2 }
    }
}

/// 시스템 타일 안 (창 좌표, 물리 px).
#[derive(Clone, Debug, PartialEq)]
pub struct SysLayout {
    pub tile: RECT,
    pub header: RECT,
    /// 메모리 커밋 · CPU · 디스크 사용 (링 상자)
    pub rings: [RECT; 3],
    /// 링 아래 이름 줄 ("메모리 ● 정상")
    pub labels: [RECT; 3],
    /// "커밋 차지 21.5 / 34.7 GB (62%) · 정상"
    pub commit_text: RECT,
    /// "여유 메모리 최근 5분 최소 0.7 GB" (왼쪽) · "C: 여유 170 GB" (오른쪽)
    pub avail: RECT,
    pub disk: RECT,
    pub spark_caption: RECT,
    pub spark: RECT,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AgendaLayout {
    pub tile: RECT,
    pub header: RECT,
    pub rows: [RECT; AGENDA_ROWS],
    /// "외 N개" 또는 빈 상태 안내 둘째 줄
    pub more: RECT,
    /// 제목 줄 오른쪽 끝의 작은 단추 [Google 캘린더 열기] (R-023 — 구글 캘린더 연결 여부와 상관없이 늘 있다, 일정 줄 위라 목록을 가리지 않음)
    pub open: RECT,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MusicLayout {
    pub tile: RECT,
    pub header: RECT,
    /// 앨범 그림 자리 (이퀄라이저 막대를 여기에 그린다)
    pub art: RECT,
    pub title: RECT,
    pub artist: RECT,
    /// 진행 줄 전체 (왼쪽 지난 시간 · 막대 · 오른쪽 곡 길이)
    pub progress: RECT,
    /// [이전] [재생/일시정지] [다음]
    pub buttons: [RECT; 3],
    /// 세션 없음: [YouTube Music 열기]
    pub open: RECT,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimerLayout {
    pub tile: RECT,
    /// 타이머 글("타이머 · 남은 18분")
    pub header: RECT,
    pub ring: RECT,
    /// "18:42"
    pub clock: RECT,
    /// 버튼 줄 (오른쪽 정렬 — `model::widget_buttons`)
    pub row: RECT,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClaudeLayout {
    pub tile: RECT,
    pub header: RECT,
    pub chip: RECT,
    pub detail: RECT,
}

/// 덱 안 배치 (창 좌표, 물리 px). 필드 이름은 R1~R2c 패널과 같은 것은 그대로 둔다(버튼 판정·시험 제어가 같은 이름을 쓴다).
#[derive(Clone, Debug, PartialEq)]
pub struct PanelLayout {
    pub w: i32,
    pub h: i32,
    pub cols: u8,
    pub sys: SysLayout,
    pub agenda: AgendaLayout,
    pub music: MusicLayout,
    pub timer: TimerLayout,
    /// Claude 기능이 꺼져 있으면 None (타일 자체가 없다 — F-04.1)
    pub claude: Option<ClaudeLayout>,
    /// 작업 모드 타일
    pub modes_tile: RECT,
    /// "작업 모드" 제목 (오른쪽 끝에 [일괄 최적화])
    pub mode_heading: RECT,
    pub optimize: RECT,
    /// 모드 버튼 줄 (적용 중이면 "● 수업 모드 12분" + [되돌리기])
    pub mode_row: RECT,
    pub mode_line: RECT,
    /// 가장 많이 쓰는 프로그램 타일
    pub programs_tile: RECT,
    pub heading: RECT,
    pub rows: Vec<RECT>,
    pub unreadable: RECT,
    /// 메모 타일
    pub memo_tile: RECT,
    pub note_label: RECT,
    pub note_box: RECT,
    pub note_save: RECT,
    pub note_warning: RECT,
    pub note_line: RECT,
    /// 아래 줄 [대시보드 열기] [끊김 표시] [설정] + [고정]
    pub footer: RECT,
    pub buttons: [(super::model::PanelButton, RECT); 3],
    pub pin: RECT,
    pub radius: i32,
    pub tile_radius: i32,
    pub dpi: u32,
}

impl PanelLayout {
    /// 그리는 타일 사각형 전부 (단위 시험)
    #[cfg(test)]
    pub fn tiles(&self) -> Vec<RECT> {
        let mut v = vec![self.sys.tile, self.agenda.tile, self.music.tile, self.timer.tile, self.modes_tile, self.programs_tile, self.memo_tile];
        v.extend(self.claude.as_ref().map(|c| c.tile));
        v
    }
}

fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
    RECT { left: l, top: t, right: r, bottom: b }
}

fn sys_layout(dpi: u32, tile: RECT) -> SysLayout {
    let p = |v: f64| px(dpi, v);
    let (x0, y0) = (tile.left, tile.top);
    let (l, r) = (x0 + p(TILE_PX_DIP), tile.right - p(TILE_PX_DIP));
    let y = |v: f64| y0 + p(v);
    let col_w = (r - l) / 3;
    let ring = p(RING_BOX_DIP);
    let col = |i: i32| (l + i * col_w, l + (i + 1) * col_w);
    let rings = [0, 1, 2].map(|i| {
        let (a, b) = col(i);
        let left = a + (b - a - ring) / 2;
        RECT { left, top: y(24.0), right: left + ring, bottom: y(24.0) + ring }
    });
    let labels = [0, 1, 2].map(|i| {
        let (a, b) = col(i);
        rect(a, y(67.0), b, y(81.0))
    });
    let facts_split = l + (r - l) * 64 / 100;
    let spark_caption = rect(l, y(116.0), l + p(CAPTION_W_DIP), y(132.0));
    SysLayout {
        tile,
        header: rect(l, y(TILE_PY_DIP), r, y(22.0)),
        rings,
        labels,
        commit_text: rect(l, y(84.0), r, y(99.0)),
        avail: rect(l, y(99.0), facts_split, y(114.0)),
        disk: rect(facts_split, y(99.0), r, y(114.0)),
        spark: rect(spark_caption.right + p(6.0), y(116.0), r, y(132.0)),
        spark_caption,
    }
}

fn agenda_layout(dpi: u32, tile: RECT) -> AgendaLayout {
    let p = |v: f64| px(dpi, v);
    let (l, r) = (tile.left + p(TILE_PX_DIP), tile.right - p(TILE_PX_DIP));
    let y = |v: f64| tile.top + p(v);
    let rows = [0, 1, 2, 3].map(|i| rect(l - p(4.0), y(26.0 + 24.0 * i as f64), r + p(4.0), y(48.0 + 24.0 * i as f64)));
    // 제목 줄(8~22) 오른쪽 끝에 높이 18 DIP 작은 단추(5~23) — 첫 일정 줄(26~)과 3 DIP 떨어진다. 제목 글자는 단추 왼쪽까지만.
    let open = rect(r - p(GCAL_BTN_W_DIP), y(5.0), r, y(23.0));
    AgendaLayout { tile, header: rect(l, y(TILE_PY_DIP), open.left - p(6.0), y(22.0)), rows, more: rect(l, y(122.0), r, y(136.0)), open }
}

fn music_layout(dpi: u32, tile: RECT) -> MusicLayout {
    let p = |v: f64| px(dpi, v);
    let (l, r) = (tile.left + p(TILE_PX_DIP), tile.right - p(TILE_PX_DIP));
    let y = |v: f64| tile.top + p(v);
    let b = p(MEDIA_BTN_DIP);
    let g = p(4.0);
    let btn_top = y(40.0);
    let buttons = [2, 1, 0].map(|k: i32| {
        let right = r - k * (b + g);
        rect(right - b, btn_top, right, btn_top + b)
    });
    let art = rect(l, y(30.0), l + p(ART_DIP), y(30.0) + p(ART_DIP));
    let text_l = art.right + p(10.0);
    let text_r = buttons[0].left - p(10.0);
    MusicLayout {
        tile,
        header: rect(l, y(TILE_PY_DIP), r, y(22.0)),
        art,
        title: rect(text_l, y(28.0), text_r, y(46.0)),
        artist: rect(text_l, y(47.0), text_r, y(61.0)),
        progress: rect(text_l, y(64.0), text_r, y(78.0)),
        buttons,
        open: rect(r - p(YT_BTN_W_DIP), y(41.0), r, y(67.0)),
    }
}

fn timer_layout(dpi: u32, tile: RECT) -> TimerLayout {
    let p = |v: f64| px(dpi, v);
    let (l, r) = (tile.left + p(TILE_PX_DIP), tile.right - p(TILE_PX_DIP));
    let y = |v: f64| tile.top + p(v);
    let ring = rect(l, y(26.0), l + p(TIMER_RING_DIP), y(26.0) + p(TIMER_RING_DIP));
    TimerLayout {
        tile,
        header: rect(l, y(TILE_PY_DIP), r, y(22.0)),
        clock: rect(ring.right + p(8.0), ring.top, r, ring.bottom),
        ring,
        row: rect(l, y(64.0), r, y(88.0)),
    }
}

fn claude_layout(dpi: u32, tile: RECT) -> ClaudeLayout {
    let p = |v: f64| px(dpi, v);
    let (l, r) = (tile.left + p(TILE_PX_DIP), tile.right - p(TILE_PX_DIP));
    let y = |v: f64| tile.top + p(v);
    ClaudeLayout { tile, header: rect(l, y(TILE_PY_DIP), r, y(22.0)), chip: rect(l, y(27.0), r, y(46.0)), detail: rect(l, y(50.0), r, y(88.0)) }
}

/// 덱 배치. `work_w` = 작업 영역 폭(px, 없으면 기본 폭), `claude` = Claude 타일을 둘까(기능이 켜졌을 때만 — F-04.1).
pub fn layout(dpi: u32, work_w: Option<i32>, claude: bool) -> PanelLayout {
    use super::model::PanelButton;
    let p = |v: f64| px(dpi, v);
    let Fit { w, cols } = fit(dpi, work_w);
    let pad = p(PAD_DIP);
    let gap = p(GAP_DIP);
    let n = i32::from(cols);
    let col_w = (w - 2 * pad - (n - 1) * gap) / n;
    let x = |c: i32| pad + c * (col_w + gap);
    // 칸 c 부터 k 칸 (2칸 배치에서는 2칸 = 한 줄 전체)
    let span = |c: i32, k: i32, top: i32, h: i32| rect(x(c), top, x(c + k - 1) + col_w, top + h);
    let (ha, hb, hm, hmemo, hf, hp) = (p(ROW_A_DIP), p(ROW_B_DIP), p(MODES_H_DIP), p(MEMO_H_DIP), p(FOOTER_H_DIP), p(PROGRAMS_H_DIP));

    let (sys, agenda, music, timer, claude_t, modes_tile, memo_tile, programs_tile, footer, h);
    if cols == 4 {
        let ya = pad;
        let yb = ya + ha + gap;
        let yc = yb + hb + gap;
        sys = span(0, 2, ya, ha);
        agenda = span(2, 2, ya, ha);
        music = span(0, 2, yb, hb);
        if claude {
            timer = span(2, 1, yb, hb);
            claude_t = Some(span(3, 1, yb, hb));
        } else {
            timer = span(2, 2, yb, hb);
            claude_t = None;
        }
        modes_tile = span(0, 2, yc, hm);
        memo_tile = span(0, 2, yc + hm + gap, hmemo);
        programs_tile = span(2, 2, yc, hp);
        footer = span(2, 2, memo_tile.bottom - hf, hf);
        h = memo_tile.bottom + pad;
    } else {
        // 2칸: 위에서 아래로 한 줄씩 (타이머·Claude 만 반씩)
        let mut y = pad;
        let mut next = |hh: i32| {
            let top = y;
            y += hh + gap;
            top
        };
        sys = span(0, 2, next(ha), ha);
        agenda = span(0, 2, next(ha), ha);
        music = span(0, 2, next(hb), hb);
        let yt = next(hb);
        if claude {
            timer = span(0, 1, yt, hb);
            claude_t = Some(span(1, 1, yt, hb));
        } else {
            timer = span(0, 2, yt, hb);
            claude_t = None;
        }
        modes_tile = span(0, 2, next(hm), hm);
        memo_tile = span(0, 2, next(hmemo), hmemo);
        programs_tile = span(0, 2, next(hp), hp);
        footer = span(0, 2, next(hf), hf);
        h = footer.bottom + pad;
    }

    // 작업 모드 타일 안
    let (ml, mr) = (modes_tile.left + p(TILE_PX_DIP), modes_tile.right - p(TILE_PX_DIP));
    let my = |v: f64| modes_tile.top + p(v);
    let mode_heading = rect(ml, my(TILE_PY_DIP), mr, my(28.0));
    let optimize = RECT { left: mr - p(OPTIMIZE_W_DIP), ..mode_heading };
    // 프로그램 타일 안
    let (pl, pr) = (programs_tile.left + p(TILE_PX_DIP), programs_tile.right - p(TILE_PX_DIP));
    let py = |v: f64| programs_tile.top + p(v);
    let rows = (0..PROGRAM_ROWS).map(|i| rect(pl, py(25.0 + 17.0 * i as f64), pr, py(42.0 + 17.0 * i as f64))).collect();
    // 메모 타일 안
    let (nl, nr) = (memo_tile.left + p(TILE_PX_DIP), memo_tile.right - p(TILE_PX_DIP));
    let ny = |v: f64| memo_tile.top + p(v);
    let (nt, nb) = (ny(TILE_PY_DIP), ny(34.0));
    // 아래 줄 버튼 4개 (같은 폭)
    let fgap = p(6.0);
    let bw = (footer.right - footer.left - 3 * fgap) / 4;
    let fb = |i: i32| rect(footer.left + i * (bw + fgap), footer.top, footer.left + i * (bw + fgap) + bw, footer.bottom);
    PanelLayout {
        w,
        h,
        cols,
        sys: sys_layout(dpi, sys),
        agenda: agenda_layout(dpi, agenda),
        music: music_layout(dpi, music),
        timer: timer_layout(dpi, timer),
        claude: claude_t.map(|t| claude_layout(dpi, t)),
        modes_tile,
        mode_heading,
        optimize,
        mode_row: rect(ml, my(32.0), mr, my(58.0)),
        mode_line: rect(ml, my(60.0), mr, my(74.0)),
        programs_tile,
        heading: rect(pl, py(TILE_PY_DIP), pr, py(22.0)),
        rows,
        unreadable: rect(pl, py(111.0), pr, py(125.0)),
        memo_tile,
        note_label: rect(nl, nt, nl + p(NOTE_LABEL_W_DIP), nb),
        note_box: rect(nl + p(NOTE_LABEL_W_DIP), nt, nr - p(NOTE_SAVE_W_DIP + 6.0), nb),
        note_save: rect(nr - p(NOTE_SAVE_W_DIP), nt, nr, nb),
        note_warning: rect(nl, ny(38.0), nr, ny(53.0)),
        note_line: rect(nl, ny(54.0), nr, ny(68.0)),
        footer,
        buttons: [(PanelButton::Dashboard, fb(0)), (PanelButton::Glitch, fb(1)), (PanelButton::Settings, fb(2))],
        pin: fb(3),
        radius: p(DECK_RADIUS_DIP),
        tile_radius: p(TILE_RADIUS_DIP),
        dpi,
    }
}

/// 덱 창 사각형: 보이는 알약 바로 아래(4 DIP 간격), 알약과 가운데를 맞춘다. `work` = 작업 영역(있으면):
/// ① 오른쪽에 카드 자리(막대 폭 + 6 DIP)가 모자라고 왼쪽으로 밀 여유가 있으면 그만큼 왼쪽으로 민다(1080p·150% 에서 미리보기
/// 카드가 덱을 덮지 않게 — `modes_ui::card::stack_rects` 가 덱 오른쪽에 둔다) ② 작업 영역 안으로 좌우를 맞춘다.
pub fn panel_rect(pill: RECT, l: &PanelLayout, work: Option<RECT>) -> RECT {
    let dpi = l.dpi;
    let cx = (pill.left + pill.right) / 2;
    let mut left = cx - l.w / 2;
    let top = pill.bottom + px(dpi, PANEL_GAP_DIP);
    if let Some(wk) = work {
        let m = px(dpi, EDGE_MARGIN_DIP);
        let lane = px(dpi, CARD_LANE_DIP);
        let room_right = wk.right - m - (left + l.w);
        let room_left = left - (wk.left + m);
        if room_right < lane && room_left > 0 {
            left -= (lane - room_right).min(room_left);
        }
        let max_left = wk.right - m - l.w;
        let min_left = wk.left + m;
        left = if max_left >= min_left { left.clamp(min_left, max_left) } else { min_left };
    }
    RECT { left, top, right: left + l.w, bottom: top + l.h }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inside(r: &RECT, o: &RECT) -> bool {
        r.left >= o.left && r.right <= o.right && r.top >= o.top && r.bottom <= o.bottom
    }

    fn overlap(a: &RECT, b: &RECT) -> bool {
        a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
    }

    /// 760 × 438 DIP, 4칸, 타일끼리 안 겹침, 모든 칸이 덱 안 — 100·125·150·200%.
    #[test]
    fn deck_is_compact_and_tiles_do_not_overlap() {
        assert!(DECK_H_DIP <= 440.0, "{DECK_H_DIP}");
        assert_eq!(DECK_H_DIP, 438.0);
        for claude in [true, false] {
            for dpi in [96, 120, 144, 192] {
                let l = layout(dpi, None, claude);
                assert_eq!((l.w, l.cols), (px(dpi, 760.0), 4), "dpi {dpi}");
                assert!((l.h - px(dpi, 438.0)).abs() <= 2, "dpi {dpi}: h {}", l.h);
                let whole = rect(0, 0, l.w, l.h);
                let mut tiles = l.tiles();
                tiles.push(l.footer);
                for (i, a) in tiles.iter().enumerate() {
                    assert!(inside(a, &whole), "dpi {dpi}: {a:?}");
                    for b in &tiles[i + 1..] {
                        assert!(!overlap(a, b), "dpi {dpi}: {a:?} {b:?}");
                    }
                }
                assert_eq!(l.claude.is_some(), claude);
                // Claude 가 꺼지면 타이머가 두 칸
                let tw = l.timer.tile.right - l.timer.tile.left;
                let mw = l.music.tile.right - l.music.tile.left;
                assert_eq!(tw == mw, !claude, "dpi {dpi}");
            }
        }
    }

    #[test]
    fn inner_rects_stay_inside_their_tile() {
        for dpi in [96, 120, 144, 192] {
            for work in [None, Some(px(dpi, 650.0)), Some(px(dpi, 480.0))] {
                let l = layout(dpi, work, true);
                let s = &l.sys;
                for r in [s.header, s.commit_text, s.avail, s.disk, s.spark_caption, s.spark].iter().chain(&s.rings).chain(&s.labels) {
                    assert!(inside(r, &s.tile), "dpi {dpi} {work:?}: {r:?} in {:?}", s.tile);
                }
                let m = &l.music;
                for r in [m.header, m.art, m.title, m.artist, m.progress, m.open].iter().chain(&m.buttons) {
                    assert!(inside(r, &m.tile), "dpi {dpi} {work:?}: {r:?}");
                }
                assert!(m.title.left < m.title.right && m.title.right <= m.buttons[0].left, "dpi {dpi} {work:?}");
                for w in m.buttons.windows(2) {
                    assert!(w[0].right <= w[1].left);
                }
                let t = &l.timer;
                for r in [t.header, t.ring, t.clock, t.row] {
                    assert!(inside(&r, &t.tile), "dpi {dpi} {work:?}: {r:?}");
                }
                let c = l.claude.as_ref().unwrap();
                for r in [c.header, c.chip, c.detail] {
                    assert!(inside(&r, &c.tile));
                }
                for r in l.agenda.rows.iter().chain([&l.agenda.header, &l.agenda.more, &l.agenda.open]) {
                    assert!(inside(r, &l.agenda.tile), "dpi {dpi}: {r:?}");
                }
                // R-023: 단추는 제목 줄 안에서 제목·일정 줄·"외 N개" 와 겹치지 않는다
                let a = &l.agenda;
                assert!(a.header.right <= a.open.left && a.open.bottom <= a.rows[0].top, "dpi {dpi} {work:?}: {a:?}");
                assert!(a.open.right > a.open.left && a.open.bottom > a.open.top);
                for r in [l.mode_heading, l.optimize, l.mode_row, l.mode_line] {
                    assert!(inside(&r, &l.modes_tile), "dpi {dpi}: {r:?}");
                }
                for r in l.rows.iter().chain([&l.heading, &l.unreadable]) {
                    assert!(inside(r, &l.programs_tile), "dpi {dpi} {work:?}: {r:?} in {:?}", l.programs_tile);
                }
                for r in [l.note_label, l.note_box, l.note_save, l.note_warning, l.note_line] {
                    assert!(inside(&r, &l.memo_tile), "dpi {dpi}: {r:?}");
                }
                for (_, r) in &l.buttons {
                    assert!(inside(r, &l.footer));
                }
                assert!(inside(&l.pin, &l.footer));
                assert!(l.mode_heading.bottom <= l.mode_row.top && l.mode_row.bottom <= l.mode_line.top);
                assert!(l.note_label.right <= l.note_box.left && l.note_box.right <= l.note_save.left);
                assert!(l.note_box.bottom <= l.note_warning.top && l.note_warning.bottom <= l.note_line.top);
                assert!(l.rows.last().unwrap().bottom <= l.unreadable.top);
            }
        }
    }

    /// 좁은 작업 영역: 폭을 줄인 4칸 → 더 좁으면 2칸. 어느 쪽이든 덱 폭이 작업 영역(여백 빼고) 안.
    #[test]
    fn narrow_work_area_clamps_then_reflows() {
        let dpi = 96;
        assert_eq!(fit(dpi, Some(1920)), Fit { w: 760, cols: 4 });
        assert_eq!(fit(dpi, Some(700)), Fit { w: 684, cols: 4 });
        assert_eq!(fit(dpi, Some(640)), Fit { w: 624, cols: 2 });
        assert_eq!(fit(dpi, Some(300)), Fit { w: 360, cols: 2 }, "막대 폭보다 좁게는 줄이지 않는다");
        // 300% 로 주입한 1920 px 모니터 = 640 DIP → 2칸
        let f = fit(288, Some(1920));
        assert_eq!(f.cols, 2);
        assert!(f.w <= 1920 - 2 * px(288, EDGE_MARGIN_DIP));
        let l = layout(288, Some(1920), true);
        assert_eq!(l.cols, 2);
        let mut tiles = l.tiles();
        tiles.push(l.footer);
        for (i, a) in tiles.iter().enumerate() {
            assert!(inside(a, &rect(0, 0, l.w, l.h)));
            for b in &tiles[i + 1..] {
                assert!(!overlap(a, b), "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn deck_sits_below_pill_inside_work_area_with_card_lane() {
        let pill = RECT { left: 735, top: 0, right: 1185, bottom: 35 };
        let l = layout(120, None, true);
        let r = panel_rect(pill, &l, None);
        assert_eq!(r.top, 35 + 5);
        assert_eq!(r.right - r.left, 950);
        assert_eq!((r.left + r.right) / 2, (735 + 1185) / 2);
        // 1920 폭 125%: 오른쪽 여유 (1920-950)/2=485 ≥ 카드 자리 457+10 → 가운데 그대로
        let wk = RECT { left: 0, top: 0, right: 1920, bottom: 1032 };
        assert_eq!(panel_rect(pill, &l, Some(wk)), r);
        // 1920 폭 150%: 덱 1140, 가운데면 오른쪽 여유 390 < 549+12 → 왼쪽으로 민다, 알약은 계속 덮는다
        let l = layout(144, Some(1920), true);
        let pill = RECT { left: 690, top: 0, right: 1230, bottom: 42 };
        let wk = RECT { left: 0, top: 0, right: 1920, bottom: 1008 };
        let r = panel_rect(pill, &l, Some(wk));
        assert!(wk.right - r.right >= px(144, CARD_LANE_DIP + EDGE_MARGIN_DIP) - 1, "{r:?}");
        assert!(r.left >= px(144, EDGE_MARGIN_DIP) && r.left <= pill.left && r.right >= pill.right, "{r:?}");
        assert!(r.bottom <= wk.bottom, "150% 1080p 에서 아래가 작업 영역 안: {r:?}");
        // 좁은 작업 영역: 좌우가 그 안
        let l = layout(96, Some(700), true);
        let pill = RECT { left: 170, top: 0, right: 530, bottom: 28 };
        let wk = RECT { left: 0, top: 0, right: 700, bottom: 500 };
        let r = panel_rect(pill, &l, Some(wk));
        assert!(r.left >= 8 && r.right <= 692, "{r:?}");
    }
}
