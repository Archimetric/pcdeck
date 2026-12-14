//! 막대 기하·내용 배치·자기 검사 지점 — Win32 호출 없는 순수 계산(단위 시험 대상).
//!
//! S-8b 결함(150% 에서 오른쪽 잘림·오른쪽 모서리 사각, 125% 로 돌아와도 그대로)의 재발 방지:
//! 크기·영역·글꼴은 **언제나 지금 DPI 하나에서 새로** 계산한다. 이전 크기에 비율을 곱하지 않으므로
//! 125 → 150 → 125 왕복 뒤 값이 처음과 정확히 같다(시험 `dpi_roundtrip_is_exact`).
//!
//! R-047 크기·위치: 알약 폭·높이·가로 위치는 설정([`BarSize`] — DIP·천분율)에서 **언제나 새로** 계산한다. 높이를 바꾸면 막대 안의
//! 모든 DIP 상수(글꼴·점·여백·간격 — 둥근 모서리는 높이 그 자체)가 높이/28 배가 된다([`Metric`]). 높이 28 이면 배율이 정확히 1.0 이라
//! R-047 이전과 같은 값이 나온다(기본값 = 이전 막대).

use crate::win::px;
use pcdeck_core::model::{BarView, GaugeLevel};
use windows::Win32::Foundation::{POINT, RECT};

pub const BAR_W_DIP: f64 = 360.0;
pub const BAR_H_DIP: f64 = 28.0;
/// 음성 대조군(`--test-wide-window`)에서 창 아래로 더 붙이는 투명하지 않은 여백.
pub const WIDE_EXTRA_DIP: f64 = 16.0;
pub const PAD_DIP: f64 = 12.0;
pub const GAP_DIP: f64 = 7.0;
pub const HALF_GAP_DIP: f64 = 4.0;
pub const FONT_DIP: f64 = 12.0;
pub const DOT_FONT_DIP: f64 = 10.0;

/// 띠에서 조각 묶음(왼쪽·가운데·오른쪽) 사이 최소 간격 (R7 S6 — 시안 막대의 간격 14 DIP 보다 조금 넉넉하게)
pub const GROUP_GAP_DIP: f64 = 16.0;

pub use pcdeck_core::settings::BarShape;
pub use pcdeck_core::settings::BarSize;

/// 알약 폭 상한 (R-047) — 모니터 폭보다 넓어지지도 않는다.
pub const BAR_W_MAX_DIP: f64 = pcdeck_core::settings::defs::BAR_WIDTH_MAX_DIP as f64;
/// 최소 폭의 바닥 (R-047, DIP — 높이와 무관). 실제 최소 폭은 [`min_width_px`].
pub const BAR_W_FLOOR_DIP: f64 = pcdeck_core::settings::defs::BAR_WIDTH_MIN_DIP as f64;

/// 막대 안 크기 계산의 기준 (R-047): DPI + 막대 높이(DIP). [`Metric::px`] = DIP 상수 × (높이/28) 를 그 DPI 의 물리 px 로.
/// 높이 28 이면 배율이 정확히 1.0 이므로 `px(dpi, dip)` 와 같다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Metric {
    pub dpi: u32,
    pub h_dip: u32,
}

impl Metric {
    pub fn new(dpi: u32, h_dip: u32) -> Metric {
        Metric { dpi, h_dip }
    }

    /// 높이/28 (28 이면 정확히 1.0)
    pub fn scale(self) -> f64 {
        f64::from(self.h_dip) / BAR_H_DIP
    }

    /// 막대 내용 DIP 상수(28 DIP 막대 기준 값)를 이 높이·DPI 의 물리 px 로.
    pub fn px(self, dip: f64) -> i32 {
        px(self.dpi, dip * self.scale())
    }

    /// 막대 높이 (물리 px)
    pub fn bar_h(self) -> i32 {
        px(self.dpi, f64::from(self.h_dip))
    }
}

/// 기존 호출(DPI 만 넘김) = 높이 28 DIP.
impl From<u32> for Metric {
    fn from(dpi: u32) -> Metric {
        Metric { dpi, h_dip: pcdeck_core::settings::defs::BAR_HEIGHT_DEFAULT_DIP }
    }
}

/// 막대 창의 위치·크기 (물리 px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub dpi: u32,
    /// 창 사각형 (화면 좌표)
    pub rect: RECT,
    /// 보이는 알약(띠)의 높이 (정상이면 창 높이와 같다)
    pub pill_h: i32,
    /// 둥근 창 영역을 거는가 (음성 대조군·띠면 false)
    pub region: bool,
    /// 알약 / 띠 (R7 S6 — 띠는 AppBar 로 등록된 뒤에만 [`strip_geometry`] 로 만든다)
    pub shape: BarShape,
    /// 막대 높이 설정 (DIP, R-047) — 막대 안 글꼴·여백이 이 값/28 배
    pub h_dip: u32,
}

impl Geometry {
    pub fn width(&self) -> i32 {
        self.rect.right - self.rect.left
    }

    pub fn height(&self) -> i32 {
        self.rect.bottom - self.rect.top
    }

    /// 막대 안 크기 계산의 기준 (R-047)
    pub fn metric(&self) -> Metric {
        Metric::new(self.dpi, self.h_dip)
    }

    /// 덱·카드·말풍선이 기준으로 삼는 막대 자리 (화면 좌표). 알약이면 보이는 알약 그대로, 띠면 띠 **가운데 360 DIP 폭** — 알약이
    /// 있던 자리와 같은 계산이라 덱·카드가 알약일 때와 같은 곳(띠 바로 아래)에 놓이고, 이 폭을 쓰는 카드가 화면 폭으로 커지지 않는다.
    pub fn pill_rect(&self) -> RECT {
        let full = self.bar_rect();
        match self.shape {
            BarShape::Pill => full,
            BarShape::Strip => {
                let w = px(self.dpi, BAR_W_DIP).min(self.width());
                let left = self.rect.left + (self.width() - w) / 2;
                RECT { left, right: left + w, ..full }
            }
        }
    }

    /// 보이는 막대 전체 (알약 = [`Self::pill_rect`], 띠 = 띠 전체) — 머무르기·덱 닫기 판정용.
    pub fn bar_rect(&self) -> RECT {
        RECT { bottom: self.rect.top + self.pill_h, ..self.rect }
    }

    /// `GetWindowRgnBox` 가 돌려줘야 할 상자 (창 좌표).
    pub fn expected_region_box(&self) -> RECT {
        RECT { left: 0, top: 0, right: self.width(), bottom: self.pill_h }
    }

    /// `CreateRoundRectRgn` 인자: 오른쪽·아래 변은 영역에서 빠지므로 +1 해야 상자가 정확히 w×h 다.
    pub fn region_args(&self) -> (i32, i32, i32, i32, i32, i32) {
        (0, 0, self.width() + 1, self.pill_h + 1, self.pill_h, self.pill_h)
    }
}

/// 기본 크기(360×28 DIP)로 주 모니터 위 가운데. `monitor` = 모니터 전체 사각형(작업 영역이 아님 — 알약은 공간을 예약하지 않는다).
pub fn geometry(dpi: u32, monitor: RECT, wide: bool) -> Geometry {
    pill_geometry(dpi, monitor, BarSize::default(), 0, wide)
}

/// 알약 폭 (물리 px, R-047): 설정 폭을 `min_w_px`(그 높이에서 핵심 내용이 들어가는 폭 — [`min_width_px`]) 이상, 900 DIP·모니터 폭
/// 이하로. 둘이 부딪치면 모니터 폭이 이긴다(창이 모니터 밖으로 나가지 않게). `mon_w` 가 0 이하(모니터를 모름)면 모니터 상한을 보지 않는다.
pub fn pill_width_px(dpi: u32, size: BarSize, min_w_px: i32, mon_w: i32) -> i32 {
    let size = size.clamped();
    let mut max = px(dpi, BAR_W_MAX_DIP);
    if mon_w > 0 {
        max = max.min(mon_w);
    }
    px(dpi, f64::from(size.width_dip)).max(min_w_px).min(max).max(1)
}

/// 알약 왼쪽 x (R-047): 가운데 = 모니터 왼쪽 + 모니터 폭 × 천분율. 정수 계산 `(폭×p/500 − w) ÷ 2`(내림)이라 p = 500 이면 R-047 이전
/// 식 `(폭 − w) / 2` 와 같은 값이다. 그 뒤 모니터 안으로 민다(왼쪽·오른쪽 끝 밖으로 나가지 않음).
pub fn pill_left(monitor: RECT, w: i32, center_permille: u32) -> i32 {
    let mon_w = i64::from(monitor.right - monitor.left);
    let p = i64::from(center_permille.min(pcdeck_core::settings::defs::BAR_CENTER_MAX_PERMILLE));
    let left = i64::from(monitor.left) + (mon_w * p / 500 - i64::from(w)).div_euclid(2);
    let max_left = i64::from((monitor.right - w).max(monitor.left));
    left.clamp(i64::from(monitor.left), max_left) as i32
}

/// [`pill_left`] 의 거꾸로 (R-047 — 끌기를 놓을 때 저장할 값): 왼쪽 x·폭 → 가운데의 천분율(반올림, 0~1000). 모니터 왼쪽·오른쪽 끝에
/// 붙어 있으면 정확히 0·1000 — 천분율 한 칸(모니터 폭/1000 px)만큼 끝에서 떨어지지 않고, 폭·배율이 바뀌어도 끝에 남는다.
pub fn center_permille(monitor: RECT, left: i32, w: i32) -> u32 {
    let mon_w = i64::from(monitor.right - monitor.left);
    if mon_w <= 0 {
        return pcdeck_core::settings::defs::BAR_CENTER_DEFAULT_PERMILLE;
    }
    if w < monitor.right - monitor.left {
        if left <= monitor.left {
            return 0;
        }
        if left + w >= monitor.right {
            return pcdeck_core::settings::defs::BAR_CENTER_MAX_PERMILLE;
        }
    }
    let twice_center = 2 * i64::from(left - monitor.left) + i64::from(w);
    // round(twice_center × 500 / mon_w) — 음수가 될 수 없게 먼저 0 이상으로
    let p = (twice_center.max(0) * 1000 + mon_w) / (2 * mon_w);
    p.clamp(0, i64::from(pcdeck_core::settings::defs::BAR_CENTER_MAX_PERMILLE)) as u32
}

/// 알약 (R-047): 설정 크기·위치로 고른 모니터 맨 위에. 높이 = 설정 높이, 폭 = [`pill_width_px`], 왼쪽 = [`pill_left`].
/// 기본 크기·`min_w_px` ≤ 360 DIP 이면 R-047 이전 [`geometry`] 와 같은 사각형이다.
pub fn pill_geometry(dpi: u32, monitor: RECT, size: BarSize, min_w_px: i32, wide: bool) -> Geometry {
    let size = size.clamped();
    let m = Metric::new(dpi, size.height_dip);
    let w = pill_width_px(dpi, size, min_w_px, monitor.right - monitor.left);
    let h = m.bar_h();
    let win_h = if wide { h + px(dpi, WIDE_EXTRA_DIP) } else { h };
    let left = pill_left(monitor, w, size.center_permille);
    Geometry {
        dpi,
        rect: RECT { left, top: monitor.top, right: left + w, bottom: monitor.top + win_h },
        pill_h: h,
        region: !wide,
        shape: BarShape::Pill,
        h_dip: size.height_dip,
    }
}

/// 최소 폭 (물리 px, R-047): `core_px` = 그 높이에서 빼지 않는 조각(발표 고리·메모리·상태·모드 칩·직접 확인)의 가장 넓은 경우 +
/// 좌우 여백([`core_width`]). 바닥 80 DIP. 기본 높이(28 DIP)에서만 천장 = 기본 폭 360 DIP — 그래서 기본 크기는 언제나 R-047 이전
/// 그대로다(그 내용이 360 DIP 에서도 넘친다면 R-047 이전에도 넘쳤다 — 더 나빠지지 않는다). 다른 높이에는 천장이 없다 — 작은 글꼴은
/// 글자 모양 맞춤(힌팅) 때문에 높이에 비례해 줄지 않아, 360 × 높이/28 로 막으면 실제로 잘리는 경우가 생긴다(18 DIP·100% 실측).
pub fn min_width_px(m: Metric, core_px: i32) -> i32 {
    let floor = px(m.dpi, BAR_W_FLOOR_DIP);
    let min = core_px.max(floor);
    if m.h_dip == pcdeck_core::settings::defs::BAR_HEIGHT_DEFAULT_DIP { min.min(px(m.dpi, BAR_W_DIP).max(floor)) } else { min }
}

/// 빼지 않는 조각(`drop_rank` 0)만 놓았을 때의 내용 폭 + 좌우 여백 (R-047 최소 폭 재기 — 배치와 같은 간격 규칙).
pub fn core_width(segs: &[Seg], measure: impl Fn(&Seg) -> i32, m: impl Into<Metric>) -> i32 {
    let m = m.into();
    let widths: Vec<i32> = segs.iter().map(&measure).collect();
    place_upto(segs, &widths, m, 0, 0).content_w + 2 * m.px(PAD_DIP)
}

/// 띠 높이 (물리 px) — 알약과 같은 높이 설정(R-047, 기본 28 DIP).
pub fn strip_height(dpi: u32, h_dip: u32) -> i32 {
    Metric::new(dpi, h_dip).bar_h()
}

/// 띠를 제안할 사각형: 모니터 맨 위 전체 폭, 높이 = 높이 설정 (`ABM_QUERYPOS` 에 넣는다).
pub fn strip_band(dpi: u32, h_dip: u32, monitor: RECT) -> RECT {
    RECT { bottom: monitor.top + strip_height(dpi, h_dip), ..monitor }
}

/// 띠 (R7 S6): `approved` = `ABM_SETPOS` 가 돌려준 사각형. 창 = 그 사각형(높이는 높이 설정으로 다시 맞춤), 창 영역 없음 —
/// 창 사각형 전체가 보이는 막대다(투명한 클릭 흡수 부분 없음, A3).
pub fn strip_geometry(dpi: u32, h_dip: u32, approved: RECT) -> Geometry {
    let h = strip_height(dpi, h_dip);
    Geometry { dpi, rect: RECT { bottom: approved.top + h, ..approved }, pill_h: h, region: false, shape: BarShape::Strip, h_dip }
}

/// 글자색 역할 (그리기에서 실제 색으로 바꾼다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Text,
    Muted,
    Level(GaugeLevel),
    /// 끊김 표시 직후 한 번 깜빡이는 점 · Claude 칩 3초 강조(F-04.8)
    Flash,
    /// ③ Claude 칩 점 색 (입력 대기 주의 색 / 작업 중 파랑 / 그 밖 회색 — `claude_ui::model`)
    Claude(crate::claude_ui::model::ChipTone),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontRole {
    Main,
    Dot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lead {
    None,
    Half,
    Full,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seg {
    pub text: String,
    pub ink: Ink,
    pub font: FontRole,
    pub lead: Lead,
    /// 0 = 빼지 않음. 넘치면 큰 수부터 뺀다.
    pub drop_rank: u8,
    /// 보라색 둥근 바탕을 깐다 (② 모드 자리 — 03 §2.1 "적용 중이면 보라색 배경")
    pub chip: bool,
    /// 넘쳐서 빠질 때 대신 넣어 볼 짧은 글자 ([`arrange`] — ⑤ 타이머 "남은 18분" → "18분", ③ "Claude 2" → "C 2")
    pub short: Option<String>,
    /// ③ Claude 칩 조각(글자·점) — 막대 클릭이 이 조각 위면 Claude 카드를 연다([`claude_span`])
    pub claude: bool,
    /// 띠에서 놓일 묶음 (R7 S6 — 알약은 보지 않는다)
    pub group: Group,
    /// 글자가 아니라 상태 기호 도형으로 그린다(`level_mark` — 디스크 칩 점, 재감사 B). 자리 너비는 `text`("●")로 잰다.
    pub mark: Option<GaugeLevel>,
}

/// 띠의 조각 묶음 (R7 S6, 시안 `Deck.dc.html` 막대): 왼쪽 = 상태(메모리·Claude·디스크), 가운데 = 곡 제목, 오른쪽 = 모드·타이머·일정.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Left,
    Centre,
    Right,
}

fn seg(text: impl Into<String>, ink: Ink, font: FontRole, lead: Lead, drop_rank: u8) -> Seg {
    Seg { text: text.into(), ink, font, lead, drop_rank, chip: false, short: None, claude: false, group: Group::Left, mark: None }
}

/// 막대 내용 (모드·타이머 자리 없음 — R1 과 같은 결과). 시험 전용(화면은 `segments_with_mode`).
#[cfg(test)]
pub fn segments(view: &BarView, drive: &str, disk_level: GaugeLevel, flash: bool) -> Vec<Seg> {
    segments_with_mode(view, drive, disk_level, flash, None, None)
}

/// 넘칠 때 줄이는 순서 (큰 수부터, MASTERPLAN-R4 D-7 — R4-T4a 에서 재배정): 디스크 칩 → 타이머 짧게 → 타이머 →
/// Claude 짧게 → Claude. 메모리·모드는 빼지 않는다. Claude 를 타이머보다 오래 남기는 이유: 입력 대기 알림이 이 기능의
/// 핵심(J4)이고 타이머는 패널에서 늘 보인다. (R2b 까지는 디스크 2·타이머 1)
pub const DROP_DISK: u8 = 3;
pub const DROP_TIMER: u8 = 2;
pub const DROP_CLAUDE: u8 = 1;

/// 막대 내용 (왼쪽 → 오른쪽, 03 §2.1).
/// ① 메모리 "메모리 62%" + 색 점 + "정상/주의/위험"(색만으로 구분하지 않음)
/// ② 모드 "수업 모드 12분"(보라색 바탕) + 직접 확인이 필요하면 "직접 확인"(주의 색, F-02.6 — 전체 문장은 창 텍스트)
/// ③ Claude — [`segments_full`] (Claude 홈이 있고 칩이 켜졌을 때만, F-04.1)
/// ⑤ 타이머 "남은 18분"(R2b — 끝나면 "타이머 끝" 주의 색, 발표 모드면 주의 색 점만)
/// ⑥ 디스크 칩(`bar_show_disk` 또는 disk_low 중 — 넘치면 이것부터 빼고, 그래도 넘치면 타이머를 뺀다)
/// 발표 모드면 맨 앞에 흐린 작은 고리 하나(눈에 띄지 않는 표시, F-01.15). 모드 글자에는 프로그램 이름이 없다.
#[cfg(test)] // 화면·자기 검사는 segments_full (R4-T4a)
pub fn segments_with_mode(
    view: &BarView,
    drive: &str,
    disk_level: GaugeLevel,
    flash: bool,
    mode: Option<&crate::modes_ui::model::BarMode>,
    timer: Option<&crate::widgets_ui::model::BarTimer>,
) -> Vec<Seg> {
    segments_full(view, drive, disk_level, flash, mode, timer, None)
}

/// 막대 내용 전부 (R4-T4a): [`segments_with_mode`] + ③ Claude 칩 "Claude 2" + 색 점(② 모드 뒤·⑤ 타이머 앞, D-7).
/// `claude` = (칩, 3초 강조 중인가 — F-04.8). 칩이 없으면(`None` — Claude 홈 없음·칩 꺼짐) 조각 자체가 없다(F-04.1).
/// 막대에는 숫자·짧은 글자·색만 — 세션·폴더 이름은 넣지 않는다.
pub fn segments_full(
    view: &BarView,
    drive: &str,
    disk_level: GaugeLevel,
    flash: bool,
    mode: Option<&crate::modes_ui::model::BarMode>,
    timer: Option<&crate::widgets_ui::model::BarTimer>,
    claude: Option<(&crate::claude_ui::model::ClaudeChip, bool)>,
) -> Vec<Seg> {
    let mut out = Vec::new();
    if view.presentation_mode {
        out.push(seg("○", Ink::Muted, FontRole::Dot, Lead::None, 0));
    }
    let first_lead = if out.is_empty() { Lead::None } else { Lead::Half };
    out.push(seg(crate::text::bar_memory(view), Ink::Text, FontRole::Main, first_lead, 0));
    let dot_ink = if flash { Ink::Flash } else { Ink::Level(view.level) };
    out.push(seg("●", dot_ink, FontRole::Dot, Lead::Half, 0));
    out.push(seg(crate::text::level_label(view.level), Ink::Level(view.level), FontRole::Main, Lead::Half, 0));
    if let Some(m) = mode {
        // 앞뒤 공백 = 보라색 바탕의 안쪽 여백(같은 글꼴로 재므로 배치 계산이 그대로 맞다)
        out.push(Seg { chip: true, group: Group::Right, ..seg(format!(" {} ", m.text), Ink::Text, FontRole::Main, Lead::Full, 0) });
        if m.attention.is_some() {
            out.push(Seg { group: Group::Right, ..seg(crate::ui_text::text("native.modes.check_manually"), Ink::Level(GaugeLevel::Caution), FontRole::Main, Lead::Half, 0) });
        }
    }
    if let Some((c, hot)) = claude {
        let text_ink = if hot { Ink::Flash } else { Ink::Text };
        let dot_ink = if hot { Ink::Flash } else { Ink::Claude(c.tone) };
        out.push(Seg {
            short: Some(c.short.clone()),
            claude: true,
            ..seg(c.text.clone(), text_ink, FontRole::Main, Lead::Full, DROP_CLAUDE)
        });
        out.push(Seg { claude: true, ..seg(c.tone.glyph(), dot_ink, FontRole::Dot, Lead::Half, DROP_CLAUDE) });
    }
    if let Some(t) = timer {
        let (ink, font) = match (t.done, t.text.as_str()) {
            (true, "●") => (Ink::Level(GaugeLevel::Caution), FontRole::Dot),
            (true, _) => (Ink::Level(GaugeLevel::Caution), FontRole::Main),
            (false, _) => (Ink::Text, FontRole::Main),
        };
        out.push(Seg { short: t.short.clone(), group: Group::Right, ..seg(t.text.clone(), ink, font, Lead::Full, DROP_TIMER) });
    }
    if let Some(gb) = view.disk_chip_free_gb {
        out.push(seg("·", Ink::Muted, FontRole::Main, Lead::Full, DROP_DISK));
        out.push(seg(crate::text::disk_chip(drive, gb), Ink::Text, FontRole::Main, Lead::Full, DROP_DISK));
        // 디스크 칩의 점은 글자(정상/주의…)가 없다 — 색만으로 구분하지 않게 모양도 상태마다 다르다(D-10). 도형으로 그리고(위험 = 꽉 찬 원에서 "!" 를 뺀
        // 도형 — 트레이 아이콘과 같다) 자리 너비는 ● 글자로 잰다
        out.push(Seg { mark: Some(disk_level), ..seg("●", Ink::Level(disk_level), FontRole::Dot, Lead::Half, DROP_DISK) });
    }
    out
}

/// R7 선택 칩 (R7-S1): 다음 일정 "다음 일정 12분"(60분 안일 때만) · 곡 제목 "♪ 곡"(재생 중일 때만, 발표 모드면 없음).
/// 넘치면 **곡 제목을 가장 먼저, 다음 일정을 두 번째로** 뺀다 — 기존 칩(디스크 → 타이머 → Claude)의 순서는 그대로 그 뒤다.
pub const DROP_SONG: u8 = 5;
pub const DROP_AGENDA: u8 = 4;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Extras {
    pub agenda: Option<String>,
    pub song: Option<String>,
}

/// [`segments_full`] 에 R7 칩을 더한다 — ⑤ 타이머 뒤·⑥ 디스크 앞에 "다음 일정 N분", 그 뒤에 곡 제목.
pub fn with_extras(mut segs: Vec<Seg>, x: &Extras) -> Vec<Seg> {
    let at = segs.iter().position(|s| s.drop_rank == DROP_DISK).unwrap_or(segs.len());
    let mut add = Vec::new();
    if let Some(a) = &x.agenda {
        add.push(Seg { group: Group::Right, ..seg(a.clone(), Ink::Text, FontRole::Main, Lead::Full, DROP_AGENDA) });
    }
    if let Some(s) = &x.song {
        add.push(Seg { group: Group::Centre, ..seg(s.clone(), Ink::Muted, FontRole::Main, Lead::Full, DROP_SONG) });
    }
    segs.splice(at..at, add);
    segs
}

/// 배치 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    /// (segments 의 원래 번호, 왼쪽 x — 창 좌표, 너비)
    pub items: Vec<(usize, i32, i32)>,
    /// 내용 전체 너비
    pub content_w: i32,
    /// 안쪽 여백 안에 들어가는가
    pub fits: bool,
    /// 넘쳐서 뺀 조각 수
    pub dropped: usize,
}

/// `widths[i]` = segments[i] 의 글자 너비(px). 가운데 정렬, 좌우 여백 `pad` 안에 들어가야 한다.
/// 넘치면 `drop_rank` 큰 조각부터 빼고 다시 잰다. 시험 전용 — 화면·자기 검사는 짧은 글자 사다리까지 하는 [`arrange`] (R4-T4a).
#[cfg(test)]
pub fn place(segs: &[Seg], widths: &[i32], m: impl Into<Metric>, bar_w: i32) -> Placement {
    let m = m.into();
    let mut max_rank = segs.iter().map(|s| s.drop_rank).max().unwrap_or(0);
    loop {
        let p = place_upto(segs, widths, m, bar_w, max_rank);
        if p.fits || max_rank == 0 {
            return p;
        }
        max_rank -= 1;
    }
}

/// `drop_rank <= max_rank` 인 조각만 놓는다(가운데 정렬). 들어가는지는 `fits` 로 알린다.
fn place_upto(segs: &[Seg], widths: &[i32], m: Metric, bar_w: i32, max_rank: u8) -> Placement {
    let pad = m.px(PAD_DIP);
    let gap = |l: Lead| match l {
        Lead::None => 0,
        Lead::Half => m.px(HALF_GAP_DIP),
        Lead::Full => m.px(GAP_DIP),
    };
    let keep: Vec<usize> = (0..segs.len().min(widths.len())).filter(|&i| segs[i].drop_rank <= max_rank).collect();
    let mut total = 0;
    for (n, &i) in keep.iter().enumerate() {
        total += if n == 0 { 0 } else { gap(segs[i].lead) } + widths[i];
    }
    let fits = total <= bar_w - 2 * pad;
    let mut x = (bar_w - total) / 2;
    let mut items = Vec::with_capacity(keep.len());
    for (n, &i) in keep.iter().enumerate() {
        if n > 0 {
            x += gap(segs[i].lead);
        }
        items.push((i, x, widths[i]));
        x += widths[i];
    }
    Placement { items, content_w: total, fits, dropped: segs.len() - keep.len() }
}

/// 배치 + 짧은 글자 대체 — 넘치면 **한 단계씩** 줄인다(MASTERPLAN-R4 D-7 사다리): 가장 큰 `drop_rank` 부터, 그 순위에
/// 짧은 글자(`short`)가 있는 조각이 있으면 먼저 짧은 글자로 바꿔 보고, 그래도 넘치면 그 순위를 뺀다. 순위 3·2·1 =
/// 디스크(짧은 글자 없음 → 바로 뺌) → 타이머 짧게 → 타이머 → Claude 짧게 → Claude. 그린 글자·자기 검사·막대 클릭 판정이
/// 같은 함수를 쓴다. 반환 = (실제로 쓴 조각 — 짧게 바꾼 글자 포함, 배치).
pub fn arrange(segs: Vec<Seg>, measure: impl Fn(&Seg) -> i32, m: impl Into<Metric>, bar_w: i32) -> (Vec<Seg>, Placement) {
    arrange_with(segs, measure, m.into(), bar_w, place_upto)
}

/// 모양에 맞는 배치 — 알약 = [`arrange`](가운데 정렬), 띠 = [`arrange_strip`](세 묶음). 그리기·자기 검사·클릭 판정이 같이 쓴다.
pub fn arrange_for(shape: BarShape, segs: Vec<Seg>, measure: impl Fn(&Seg) -> i32, m: impl Into<Metric>, bar_w: i32) -> (Vec<Seg>, Placement) {
    match shape {
        BarShape::Pill => arrange(segs, measure, m, bar_w),
        BarShape::Strip => arrange_strip(segs, measure, m, bar_w),
    }
}

/// 띠 배치 (R7 S6): 줄이는 사다리는 [`arrange`] 와 같고, 놓는 자리만 세 묶음 — 왼쪽 묶음은 왼쪽 여백에서, 오른쪽 묶음은 오른쪽
/// 여백까지, 가운데 묶음은 띠 가운데(양옆 묶음과 [`GROUP_GAP_DIP`] 이상 떨어지게 밀어 넣는다). 들어가는지 = 세 묶음 + 묶음 사이 간격이
/// 좌우 여백 안에 드는가.
pub fn arrange_strip(segs: Vec<Seg>, measure: impl Fn(&Seg) -> i32, m: impl Into<Metric>, bar_w: i32) -> (Vec<Seg>, Placement) {
    arrange_with(segs, measure, m.into(), bar_w, place_upto_strip)
}

/// 띠: `drop_rank <= max_rank` 인 조각만 세 묶음으로 놓는다.
fn place_upto_strip(segs: &[Seg], widths: &[i32], m: Metric, bar_w: i32, max_rank: u8) -> Placement {
    let pad = m.px(PAD_DIP);
    let ggap = m.px(GROUP_GAP_DIP);
    let gap = |l: Lead| match l {
        Lead::None => 0,
        Lead::Half => m.px(HALF_GAP_DIP),
        Lead::Full => m.px(GAP_DIP),
    };
    let keep: Vec<usize> = (0..segs.len().min(widths.len())).filter(|&i| segs[i].drop_rank <= max_rank).collect();
    // 묶음마다 (원래 번호, 묶음 안 x, 너비) 와 묶음 너비 — 묶음 첫 조각 앞에는 간격이 없다
    let lay = |g: Group| {
        let mut items = Vec::new();
        let mut x = 0;
        for &i in keep.iter().filter(|&&i| segs[i].group == g) {
            if !items.is_empty() {
                x += gap(segs[i].lead);
            }
            items.push((i, x, widths[i]));
            x += widths[i];
        }
        (items, x)
    };
    let (left, lw) = lay(Group::Left);
    let (centre, cw) = lay(Group::Centre);
    let (right, rw) = lay(Group::Right);
    let groups = [!left.is_empty(), !centre.is_empty(), !right.is_empty()];
    let n_groups = groups.iter().filter(|&&g| g).count() as i32;
    let total = lw + cw + rw + (n_groups - 1).max(0) * ggap;
    let fits = total <= bar_w - 2 * pad;
    let left_x = pad;
    let right_x = bar_w - pad - rw;
    let min_c = pad + lw + if groups[0] { ggap } else { 0 };
    let max_c = right_x - if groups[2] { ggap } else { 0 } - cw;
    let centre_x = if max_c >= min_c { ((bar_w - cw) / 2).clamp(min_c, max_c) } else { min_c };
    let mut items: Vec<(usize, i32, i32)> = left
        .into_iter()
        .map(|(i, x, w)| (i, left_x + x, w))
        .chain(centre.into_iter().map(|(i, x, w)| (i, centre_x + x, w)))
        .chain(right.into_iter().map(|(i, x, w)| (i, right_x + x, w)))
        .collect();
    items.sort_by_key(|(i, _, _)| *i);
    Placement { items, content_w: total, fits, dropped: segs.len() - keep.len() }
}

fn arrange_with(
    mut segs: Vec<Seg>,
    measure: impl Fn(&Seg) -> i32,
    m: Metric,
    bar_w: i32,
    place: fn(&[Seg], &[i32], Metric, i32, u8) -> Placement,
) -> (Vec<Seg>, Placement) {
    let mut widths: Vec<i32> = segs.iter().map(&measure).collect();
    let mut max_rank = segs.iter().map(|s| s.drop_rank).max().unwrap_or(0);
    loop {
        let p = place(&segs, &widths, m, bar_w, max_rank);
        if p.fits || max_rank == 0 {
            return (segs, p);
        }
        let shortable: Vec<usize> =
            (0..segs.len()).filter(|&i| segs[i].drop_rank == max_rank && segs[i].short.is_some()).collect();
        if shortable.is_empty() {
            max_rank -= 1;
            continue;
        }
        for i in shortable {
            if let Some(s) = segs[i].short.take() {
                segs[i].text = s;
                widths[i] = measure(&segs[i]);
            }
        }
    }
}

/// 배치된 ③ Claude 칩 조각들의 가로 범위 (창 좌표 왼쪽, 오른쪽 — 오른쪽 배타). 칩이 빠졌거나 없으면 `None`.
pub fn claude_span(segs: &[Seg], placed: &Placement) -> Option<(i32, i32)> {
    let mut span: Option<(i32, i32)> = None;
    for &(i, x, w) in &placed.items {
        if segs.get(i).is_some_and(|s| s.claude) {
            span = Some(match span {
                Some((l, r)) => (l.min(x), r.max(x + w)),
                None => (x, x + w),
            });
        }
    }
    span
}

/// 자기 검사 지점 하나 (F-01.9).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Probe {
    pub name: &'static str,
    pub pt: POINT,
    /// true = 막대 자신이 돌아와야 하는 양성 대조 지점(알약 가운데)
    pub expect_self: bool,
    /// true = 이 지점이 어떤 모니터 위에 있을 때만 검사(막대 위쪽 1px — 위에 모니터가 없으면 화면 밖)
    pub needs_monitor: bool,
}

/// 보이는 알약 가장자리 바깥 1px(위·아래·좌·우)과 둥근 모서리 바깥 4곳, 아래 3px 1곳, 가운데 양성 대조 1곳.
/// 기준은 **보이는 알약**이다 — 창이 보이는 것보다 크면(음성 대조군) 아래 지점들이 창 안에 들어가 잡힌다.
pub fn probe_points(g: &Geometry) -> Vec<Probe> {
    if g.shape == BarShape::Strip {
        return strip_probe_points(g);
    }
    let p = g.pill_rect();
    let h = g.pill_h;
    let cx = (p.left + p.right) / 2;
    let cy = (p.top + p.bottom) / 2;
    let pt = |x, y| POINT { x, y };
    let outside = |name, x, y| Probe { name, pt: pt(x, y), expect_self: false, needs_monitor: false };
    vec![
        Probe { name: "inside_center", pt: pt(cx, cy), expect_self: true, needs_monitor: false },
        outside("left", p.left - 1, cy),
        outside("right", p.right, cy),
        outside("bottom_center", cx, p.bottom),
        outside("bottom_left", p.left + h / 2, p.bottom),
        outside("bottom_right", p.right - 1 - h / 2, p.bottom),
        outside("bottom_center_3px", cx, p.bottom + 2),
        outside("corner_top_left", p.left, p.top),
        outside("corner_top_right", p.right - 1, p.top),
        outside("corner_bottom_left", p.left, p.bottom - 1),
        outside("corner_bottom_right", p.right - 1, p.bottom - 1),
        Probe { name: "top_center", pt: pt(cx, p.top - 1), expect_self: false, needs_monitor: true },
    ]
}

/// 띠 (R7 S6): 창 영역이 없으므로 모서리 지점은 없다(창 사각형 전체가 띠). 띠 아래 1 px(왼쪽·가운데·오른쪽)·아래 3 px,
/// 왼쪽·오른쪽 바깥 1 px(옆에 모니터가 있을 때만 — 띠는 모니터 폭 전체), 위 1 px(위에 모니터가 있을 때만), 가운데 양성 대조.
fn strip_probe_points(g: &Geometry) -> Vec<Probe> {
    let p = g.bar_rect();
    let cx = (p.left + p.right) / 2;
    let cy = (p.top + p.bottom) / 2;
    let pt = |x, y| POINT { x, y };
    let below = |name, x, y| Probe { name, pt: pt(x, y), expect_self: false, needs_monitor: false };
    let beside = |name, x, y| Probe { name, pt: pt(x, y), expect_self: false, needs_monitor: true };
    let edge = g.pill_h;
    vec![
        Probe { name: "inside_center", pt: pt(cx, cy), expect_self: true, needs_monitor: false },
        below("bottom_center", cx, p.bottom),
        below("bottom_left", p.left + edge, p.bottom),
        below("bottom_right", p.right - 1 - edge, p.bottom),
        below("bottom_center_3px", cx, p.bottom + 2),
        beside("left", p.left - 1, cy),
        beside("right", p.right, cy),
        beside("top_center", cx, p.top - 1),
    ]
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelfCheck {
    Pass,
    /// 바깥 지점에서 막대가 돌아왔다 — 클릭을 삼키는 창 (막대를 숨긴다)
    Fail(Vec<&'static str>),
    /// 가운데 지점에서도 막대가 안 돌아왔다 (다른 창이 덮음 등) — 판정 보류, 숨기지 않는다
    Inconclusive,
}

/// `results` = (지점, 막대 자신이 돌아왔는가). 검사하지 않은 지점은 넣지 않는다.
pub fn judge(results: &[(Probe, bool)]) -> SelfCheck {
    let failed: Vec<&'static str> =
        results.iter().filter(|(p, hit)| !p.expect_self && *hit).map(|(p, _)| p.name).collect();
    if !failed.is_empty() {
        return SelfCheck::Fail(failed);
    }
    if results.iter().any(|(p, hit)| p.expect_self && !*hit) {
        return SelfCheck::Inconclusive;
    }
    SelfCheck::Pass
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON: RECT = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };

    #[test]
    fn geometry_at_100_125_150() {
        for (dpi, w, h) in [(96, 360, 28), (120, 450, 35), (144, 540, 42)] {
            let g = geometry(dpi, MON, false);
            assert_eq!((g.width(), g.height(), g.pill_h), (w, h, h), "dpi {dpi}");
            assert_eq!(g.rect.left, (1920 - w) / 2);
            assert_eq!(g.rect.top, 0);
            assert_eq!(g.expected_region_box(), RECT { left: 0, top: 0, right: w, bottom: h });
            assert!(g.region);
        }
    }

    /// S-8b 재현 시험의 순수 계산 부분: 125 → 150 → 125 뒤 처음과 같다.
    #[test]
    fn dpi_roundtrip_is_exact() {
        let a = geometry(120, MON, false);
        let b = geometry(144, MON, false);
        let c = geometry(120, MON, false);
        assert_ne!(a, b);
        assert_eq!(a, c);
        assert_eq!(a.region_args(), c.region_args());
    }

    #[test]
    fn secondary_monitor_offset() {
        let mon = RECT { left: -1920, top: -200, right: 0, bottom: 880 };
        let g = geometry(96, mon, false);
        assert_eq!(g.rect.left, -1920 + (1920 - 360) / 2);
        assert_eq!(g.rect.top, -200);
    }

    #[test]
    fn wide_negative_control_is_taller_without_region() {
        let g = geometry(120, MON, true);
        assert_eq!(g.pill_h, 35);
        assert_eq!(g.height(), 35 + 20);
        assert!(!g.region);
    }

    fn view(disk: Option<u32>, pres: bool) -> BarView {
        BarView { commit_percent: Some(62), level: GaugeLevel::Normal, disk_chip_free_gb: disk, presentation_mode: pres }
    }

    #[test]
    fn segments_have_text_label_and_optional_disk() {
        let s = segments(&view(None, false), "C:", GaugeLevel::Normal, false);
        let texts: Vec<&str> = s.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(texts, ["메모리 62%", "●", "정상"]);
        let s = segments(&view(Some(170), true), "C:", GaugeLevel::Normal, true);
        let texts: Vec<&str> = s.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(texts, ["○", "메모리 62%", "●", "정상", "·", "C: 170 GB", "●"]);
        assert_eq!(s[2].ink, Ink::Flash);
    }

    /// T-B1 넘긴 낮음 ④: 디스크가 위험이어도 막대의 "메모리 62%" 글자는 일반 글자색 그대로다(살구색으로 바뀌지 않는다).
    /// 디스크 상태는 디스크 칩의 점(도형)에만 실리고, 메모리 쪽 상태 색은 메모리 자신의 점·상태 글자에만 간다.
    #[test]
    fn a_dangerous_disk_never_recolors_the_memory_text() {
        for disk in [GaugeLevel::Normal, GaugeLevel::Caution, GaugeLevel::Danger, GaugeLevel::Unknown] {
            let s = segments(&view(Some(12), false), "C:", disk, false);
            assert_eq!((s[0].text.as_str(), s[0].ink), ("메모리 62%", Ink::Text), "{disk:?}");
            assert_eq!(s[1].ink, Ink::Level(GaugeLevel::Normal), "메모리 점은 메모리 상태");
            assert_eq!(s[2].ink, Ink::Level(GaugeLevel::Normal), "메모리 상태 글자도");
            let chip = s.iter().find(|x| x.text.starts_with("C:")).unwrap();
            assert_eq!(chip.ink, Ink::Text, "디스크 글자도 일반 글자색");
            assert_eq!(s.last().unwrap().mark, Some(disk), "디스크 상태는 칩 점 도형에만");
        }
    }

    #[test]
    fn mode_chip_sits_after_memory_and_before_disk() {
        let m = crate::modes_ui::model::BarMode { text: "수업 모드 12분".into(), attention: Some("x".into()) };
        let s = segments_with_mode(&view(Some(170), false), "C:", GaugeLevel::Normal, false, Some(&m), None);
        let texts: Vec<&str> = s.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(texts, ["메모리 62%", "●", "정상", " 수업 모드 12분 ", "직접 확인", "·", "C: 170 GB", "●"]);
        assert!(s[3].chip && !s[4].chip);
        // 넘치면 디스크 칩을 먼저 빼고 모드는 남긴다
        let widths = vec![80, 8, 30, 120, 60, 4, 60, 8];
        let p = place(&s, &widths, 96, 360);
        assert_eq!(p.dropped, 3);
        assert!(p.items.iter().any(|(i, _, _)| *i == 3) && p.items.iter().any(|(i, _, _)| *i == 4));
        assert_eq!(segments(&view(None, false), "C:", GaugeLevel::Normal, false).len(), 3, "모드가 없으면 R1 과 같다");
    }

    /// R2b ⑤ 타이머: 모드 뒤·디스크 앞. 넘치면 디스크를 먼저, 그래도 넘치면 타이머를 뺀다(메모리·모드는 남는다).
    #[test]
    fn timer_sits_before_disk_and_drops_after_disk() {
        use crate::widgets_ui::model::BarTimer;
        let m = crate::modes_ui::model::BarMode { text: "수업 모드 12분".into(), attention: None };
        let t = BarTimer { text: "남은 18분".into(), short: Some("18분".into()), done: false };
        let s = segments_with_mode(&view(Some(170), false), "C:", GaugeLevel::Normal, false, Some(&m), Some(&t));
        let texts: Vec<&str> = s.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(texts, ["메모리 62%", "●", "정상", " 수업 모드 12분 ", "남은 18분", "·", "C: 170 GB", "●"]);
        assert_eq!(s[4].ink, Ink::Text);
        // 디스크만 빼면 들어갈 때
        let widths = vec![80, 8, 30, 120, 60, 4, 60, 8];
        let p = place(&s, &widths, 96, 360);
        assert_eq!(p.dropped, 3);
        assert!(p.items.iter().any(|(i, _, _)| *i == 4), "타이머는 남는다");
        // 디스크를 빼도 넘치면 타이머까지
        let widths = vec![80, 8, 30, 200, 60, 4, 60, 8];
        let p = place(&s, &widths, 96, 360);
        assert_eq!(p.dropped, 4);
        assert!(p.items.iter().any(|(i, _, _)| *i == 3), "모드는 남는다");
        // 끝남 표시: 주의 색, 발표 모드면 점 글꼴
        let done = BarTimer { text: "타이머 끝".into(), short: Some("끝".into()), done: true };
        let s = segments_with_mode(&view(None, false), "C:", GaugeLevel::Normal, false, None, Some(&done));
        assert_eq!((s[3].text.as_str(), s[3].ink, s[3].font), ("타이머 끝", Ink::Level(GaugeLevel::Caution), FontRole::Main));
        let dot = BarTimer { text: "●".into(), short: None, done: true };
        let s = segments_with_mode(&view(None, true), "C:", GaugeLevel::Normal, false, None, Some(&dot));
        assert_eq!((s.last().unwrap().ink, s.last().unwrap().font), (Ink::Level(GaugeLevel::Caution), FontRole::Dot));
    }

    /// 짧은 글자 대체: 자리가 있으면 "남은 18분", 디스크를 빼도 모자라면 "18분" 으로 남는다. 짧게도 안 들어가면 빠진다.
    #[test]
    fn arrange_uses_short_timer_text_before_dropping() {
        use crate::widgets_ui::model::BarTimer;
        let m = crate::modes_ui::model::BarMode { text: "수업 모드 12분".into(), attention: None };
        let t = BarTimer { text: "남은 18분".into(), short: Some("18분".into()), done: false };
        let segs = segments_with_mode(&view(Some(170), false), "C:", GaugeLevel::Normal, false, Some(&m), Some(&t));
        // 글자 수 × 10 px 로 잰다 (공백 포함)
        let measure = |s: &Seg| s.text.chars().count() as i32 * 10;
        let (got, p) = arrange(segs.clone(), measure, 96, 600);
        assert_eq!((got[4].text.as_str(), p.dropped), ("남은 18분", 0), "넉넉하면 원래 글자");
        let (got, p) = arrange(segs.clone(), measure, 96, 300);
        assert!(p.fits && p.items.iter().any(|(i, _, _)| *i == 4), "{p:?}");
        assert_eq!((got[4].text.as_str(), p.dropped), ("18분", 3), "디스크를 빼고 짧은 글자로 남는다");
        let (_, p) = arrange(segs, measure, 96, 200);
        assert!(!p.items.iter().any(|(i, _, _)| *i == 4), "짧게도 안 들어가면 빠진다(모드·메모리는 남는다)");
    }

    fn claude_chip(waiting: u32) -> crate::claude_ui::model::ClaudeChip {
        crate::claude_ui::model::chip(crate::claude_ui::model::Counts { waiting, working: 1, ..Default::default() })
    }

    /// R4-T4a ③ Claude: ② 모드 뒤·⑤ 타이머 앞, 글자 + 색 점, 3초 강조 중엔 둘 다 Flash. 없으면 조각 0(F-04.1).
    #[test]
    fn claude_chip_sits_after_mode_before_timer() {
        use crate::widgets_ui::model::BarTimer;
        let m = crate::modes_ui::model::BarMode { text: "수업 모드 12분".into(), attention: Some("x".into()) };
        let t = BarTimer { text: "남은 18분".into(), short: Some("18분".into()), done: false };
        let c = claude_chip(1);
        let s = segments_full(&view(Some(170), false), "C:", GaugeLevel::Normal, false, Some(&m), Some(&t), Some((&c, false)));
        let texts: Vec<&str> = s.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(texts, ["메모리 62%", "●", "정상", " 수업 모드 12분 ", "직접 확인", "Claude 2", "▲", "남은 18분", "·", "C: 170 GB", "●"]);
        assert!(s[5].claude && s[6].claude && !s[4].claude && !s[7].claude);
        assert_eq!((s[5].drop_rank, s[6].drop_rank, s[7].drop_rank, s[10].drop_rank), (DROP_CLAUDE, DROP_CLAUDE, DROP_TIMER, DROP_DISK));
        assert_eq!(s[5].short.as_deref(), Some("C 2"));
        assert_eq!((s[5].ink, s[6].ink), (Ink::Text, Ink::Claude(crate::claude_ui::model::ChipTone::Waiting)));
        let hot = segments_full(&view(None, false), "C:", GaugeLevel::Normal, false, None, None, Some((&c, true)));
        assert_eq!((hot[3].ink, hot[4].ink), (Ink::Flash, Ink::Flash), "3초 강조");
        let none = segments_full(&view(None, false), "C:", GaugeLevel::Normal, false, None, None, None);
        assert!(none.iter().all(|x| !x.claude) && none.len() == 3, "칩이 없으면 조각도 없다");
    }

    /// D-7 사다리: 디스크 → 타이머 짧게 → 타이머 → Claude 짧게 → Claude. 메모리·모드는 끝까지 남는다.
    #[test]
    fn drop_ladder_disk_timer_short_timer_claude_short_claude() {
        use crate::widgets_ui::model::BarTimer;
        let m = crate::modes_ui::model::BarMode { text: "수업 모드 12분".into(), attention: None };
        let t = BarTimer { text: "남은 18분".into(), short: Some("18분".into()), done: false };
        let c = claude_chip(1);
        let segs = segments_full(&view(Some(170), false), "C:", GaugeLevel::Normal, false, Some(&m), Some(&t), Some((&c, false)));
        let measure = |s: &Seg| s.text.chars().count() as i32 * 10;
        // 단계별로 필요한 너비 (gap 은 96 DPI: Full 7, Half 4, 좌우 여백 12×2)
        let state = |w: i32| {
            let (got, p) = arrange(segs.clone(), measure, 96, w);
            let kept = |pred: &dyn Fn(&Seg) -> bool| p.items.iter().find(|(i, _, _)| pred(&got[*i])).map(|(i, _, _)| got[*i].text.clone());
            let disk = kept(&|s| s.drop_rank == DROP_DISK).is_some();
            let timer = kept(&|s| s.drop_rank == DROP_TIMER);
            let claude = kept(&|s| s.claude && s.font == FontRole::Main);
            assert!(p.items.iter().any(|(i, _, _)| got[*i].chip), "w {w}: 모드는 남는다");
            assert!(p.items.iter().any(|(i, _, _)| got[*i].text == "메모리 62%"), "w {w}: 메모리는 남는다");
            (disk, timer, claude, p.fits)
        };
        let full = state(2000);
        assert_eq!(full, (true, Some("남은 18분".into()), Some("Claude 2".into()), true));
        // 폭을 1px 씩 줄여 가며 상태가 바뀌는 순서를 모은다
        let mut seen = vec![full.clone()];
        for w in (100..2000).rev() {
            let s = state(w);
            if *seen.last().unwrap() != s {
                seen.push(s);
            }
        }
        let steps: Vec<(bool, Option<String>, Option<String>)> = seen.into_iter().filter(|s| s.3).map(|s| (s.0, s.1, s.2)).collect();
        assert_eq!(
            steps,
            [
                (true, Some("남은 18분".into()), Some("Claude 2".into())),
                (false, Some("남은 18분".into()), Some("Claude 2".into())),
                (false, Some("18분".into()), Some("Claude 2".into())),
                (false, None, Some("Claude 2".into())),
                (false, None, Some("C 2".into())),
                (false, None, None),
            ],
            "디스크 → 타이머 짧게 → 타이머 → Claude 짧게 → Claude"
        );
    }

    /// R7-S1: 다음 일정·곡 제목 칩은 타이머 뒤·디스크 앞. 넘치면 곡 제목 → 다음 일정 → (기존) 디스크 → 타이머 짧게 … 순서로 줄인다.
    #[test]
    fn r7_chips_drop_first_song_then_agenda() {
        use crate::widgets_ui::model::BarTimer;
        let m = crate::modes_ui::model::BarMode { text: "수업 모드 12분".into(), attention: None };
        let t = BarTimer { text: "남은 18분".into(), short: Some("18분".into()), done: false };
        let c = claude_chip(1);
        let x = Extras { agenda: Some("다음 일정 12분".into()), song: Some("♪ 시험 곡".into()) };
        let base = segments_full(&view(Some(170), false), "C:", GaugeLevel::Normal, false, Some(&m), Some(&t), Some((&c, false)));
        let segs = with_extras(base.clone(), &x);
        let texts: Vec<&str> = segs.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(
            texts,
            ["메모리 62%", "●", "정상", " 수업 모드 12분 ", "Claude 2", "▲", "남은 18분", "다음 일정 12분", "♪ 시험 곡", "·", "C: 170 GB", "●"]
        );
        assert_eq!(with_extras(base.clone(), &Extras::default()), base, "칩이 없으면 그대로");
        let measure = |s: &Seg| s.text.chars().count() as i32 * 10;
        let kept = |w: i32| {
            let (got, p) = arrange(segs.clone(), measure, 96, w);
            let has = |rank: u8| p.items.iter().any(|(i, _, _)| got[*i].drop_rank == rank);
            (has(DROP_SONG), has(DROP_AGENDA), has(DROP_DISK), p.fits)
        };
        let mut seen = vec![kept(3000)];
        for w in (100..3000).rev() {
            let s = kept(w);
            if *seen.last().unwrap() != s {
                seen.push(s);
            }
        }
        let steps: Vec<(bool, bool, bool)> = seen.into_iter().filter(|s| s.3).map(|s| (s.0, s.1, s.2)).collect();
        assert_eq!(&steps[..4], [(true, true, true), (false, true, true), (false, false, true), (false, false, false)]);
    }

    /// 짧은 Claude 글자에도 색 점은 함께 남는다(같은 순위). 칩 범위는 글자 왼쪽 ~ 점 오른쪽.
    #[test]
    fn short_claude_keeps_dot_and_span_covers_both() {
        let c = claude_chip(1);
        let segs = segments_full(&view(None, false), "C:", GaugeLevel::Normal, false, None, None, Some((&c, false)));
        let measure = |s: &Seg| s.text.chars().count() as i32 * 10;
        let (got, p) = arrange(segs.clone(), measure, 96, 2000);
        let (l, r) = claude_span(&got, &p).unwrap();
        let text = p.items.iter().find(|(i, _, _)| got[*i].text == "Claude 2").unwrap();
        let dot = p.items.iter().find(|(i, _, _)| got[*i].claude && got[*i].font == FontRole::Dot).unwrap();
        assert_eq!((l, r), (text.1, dot.1 + dot.2));
        // 메모리 62%(70) + 4 + ●(10) + 4 + 정상(20) + 7 + Claude 2(80) + 4 + ●(10) = 209 → 짧게("C 2" 30)면 159, 칩 없이 108
        let (got, p) = arrange(segs.clone(), measure, 96, 160 + 24);
        assert!(p.fits);
        assert!(got.iter().any(|s| s.text == "C 2") && claude_span(&got, &p).is_some());
        assert_eq!(p.items.iter().filter(|(i, _, _)| got[*i].claude).count(), 2, "짧은 글자 + 점");
        let (got, p) = arrange(segs, measure, 96, 120 + 24);
        assert_eq!(claude_span(&got, &p), None, "짧게도 안 들어가면 칩이 빠진다");
    }

    #[test]
    fn placement_centers_and_drops_disk_when_too_wide() {
        let segs = segments(&view(Some(170), false), "C:", GaugeLevel::Normal, false);
        let widths = vec![60, 8, 24, 4, 50, 8];
        let p = place(&segs, &widths, 96, 360);
        assert!(p.fits);
        assert_eq!(p.dropped, 0);
        let gaps = 4 + 4 + 7 + 7 + 4;
        assert_eq!(p.content_w, 60 + 8 + 24 + 4 + 50 + 8 + gaps);
        assert_eq!(p.items[0].1, (360 - p.content_w) / 2);
        // 너무 넓으면 디스크 칩(drop_rank DROP_DISK — R4-T4a 에서 3, 예전 주석 "1" 은 R1 값)을 뺀다
        let widths = vec![200, 8, 24, 4, 200, 8];
        let p = place(&segs, &widths, 96, 360);
        assert_eq!(p.dropped, 3);
        assert_eq!(p.items.len(), 3);
        assert!(p.fits);
    }

    #[test]
    fn probes_are_outside_the_visible_pill() {
        let g = geometry(120, MON, false);
        let pill = g.pill_rect();
        for p in probe_points(&g) {
            let inside_rect = crate::win::rect_contains(&pill, p.pt);
            if p.expect_self {
                assert!(inside_rect);
            } else if p.name.starts_with("corner") {
                assert!(inside_rect, "{} 는 사각형 안·둥근 영역 밖", p.name);
            } else {
                assert!(!inside_rect, "{} must be outside", p.name);
            }
        }
        // 음성 대조군: 아래 지점들이 창 사각형 안에 들어간다
        let wide = geometry(120, MON, true);
        let inside_window: Vec<&str> = probe_points(&wide)
            .into_iter()
            .filter(|p| !p.expect_self && crate::win::rect_contains(&wide.rect, p.pt))
            .map(|p| p.name)
            .collect();
        assert!(inside_window.contains(&"bottom_center"));
    }

    /// R7 S6 띠: 승인 사각형 그대로 + 높이 28 DIP, 영역 없음. 덱·카드 기준 자리는 띠 가운데 360 DIP(알약 자리와 같다).
    #[test]
    fn strip_geometry_and_anchor() {
        for (dpi, h, w) in [(96, 28, 360), (120, 35, 450), (144, 42, 540)] {
            let band = strip_band(dpi, 28, MON);
            assert_eq!(band, RECT { left: 0, top: 0, right: 1920, bottom: h });
            // 시스템이 위 변을 내린 경우(다른 AppBar 위) — 높이는 다시 28 DIP
            let g = strip_geometry(dpi, 28, RECT { left: 0, top: 30, right: 1920, bottom: 50 });
            assert_eq!(g.rect, RECT { left: 0, top: 30, right: 1920, bottom: 30 + h });
            assert_eq!((g.shape, g.region, g.pill_h), (BarShape::Strip, false, h));
            assert_eq!(g.bar_rect(), g.rect);
            let anchor = g.pill_rect();
            let pill = geometry(dpi, MON, false);
            assert_eq!((anchor.left, anchor.right, anchor.right - anchor.left), (pill.rect.left, pill.rect.right, w), "dpi {dpi}");
            assert_eq!((anchor.top, anchor.bottom), (30, 30 + h));
        }
        // 알약은 그대로: 기준 자리 = 보이는 알약 = 막대 전체
        let p = geometry(96, MON, false);
        assert_eq!((p.shape, p.pill_rect(), p.bar_rect()), (BarShape::Pill, p.rect, p.rect));
        // 두 번째 모니터
        let g = strip_geometry(96, 28, RECT { left: 1920, top: 0, right: 3840, bottom: 28 });
        assert_eq!(g.pill_rect().left, 1920 + (1920 - 360) / 2);
    }

    /// 띠 배치: 왼쪽 묶음은 왼쪽 여백에서, 오른쪽 묶음은 오른쪽 여백까지, 곡 제목은 가운데. 넘치면 같은 사다리(곡 → 일정 → 디스크 …).
    #[test]
    fn strip_places_three_groups() {
        use crate::widgets_ui::model::BarTimer;
        let m = crate::modes_ui::model::BarMode { text: "수업 모드 12분".into(), attention: None };
        let t = BarTimer { text: "남은 18분".into(), short: Some("18분".into()), done: false };
        let c = claude_chip(1);
        let x = Extras { agenda: Some("다음 일정 12분".into()), song: Some("♪ 시험 곡".into()) };
        let segs = with_extras(
            segments_full(&view(Some(170), false), "C:", GaugeLevel::Normal, false, Some(&m), Some(&t), Some((&c, false))),
            &x,
        );
        let groups: Vec<(&str, Group)> = segs.iter().map(|s| (s.text.as_str(), s.group)).collect();
        assert_eq!(
            groups,
            [
                ("메모리 62%", Group::Left),
                ("●", Group::Left),
                ("정상", Group::Left),
                (" 수업 모드 12분 ", Group::Right),
                ("Claude 2", Group::Left),
                ("▲", Group::Left),
                ("남은 18분", Group::Right),
                ("다음 일정 12분", Group::Right),
                ("♪ 시험 곡", Group::Centre),
                ("·", Group::Left),
                ("C: 170 GB", Group::Left),
                ("●", Group::Left),
            ]
        );
        let measure = |s: &Seg| s.text.chars().count() as i32 * 10;
        let (got, p) = arrange_strip(segs.clone(), measure, 96, 1920);
        assert!(p.fits && p.dropped == 0, "{p:?}");
        let at = |text: &str| p.items.iter().find(|(i, _, _)| got[*i].text == text).map(|(_, x, w)| (*x, *w)).unwrap();
        assert_eq!(at("메모리 62%").0, 12, "왼쪽 여백 12");
        let (dx, dw) = at("다음 일정 12분");
        assert_eq!(dx + dw, 1920 - 12, "오른쪽 묶음의 끝 = 오른쪽 여백");
        let (sx, sw) = at("♪ 시험 곡");
        assert_eq!(sx, (1920 - sw) / 2, "곡 제목은 가운데");
        // 묶음끼리 안 겹친다: 왼쪽 끝 < 가운데 < 오른쪽 시작
        let left_end = p.items.iter().filter(|(i, _, _)| got[*i].group == Group::Left).map(|(_, x, w)| x + w).max().unwrap();
        let right_start = p.items.iter().filter(|(i, _, _)| got[*i].group == Group::Right).map(|(_, x, _)| *x).min().unwrap();
        assert!(left_end + 16 <= sx && sx + sw + 16 <= right_start, "{left_end} {sx} {right_start}");
        // 좁으면 알약과 같은 사다리로 줄인다: 곡 → 일정 → 디스크
        let kept = |w: i32| {
            let (got, p) = arrange_strip(segs.clone(), measure, 96, w);
            let has = |rank: u8| p.items.iter().any(|(i, _, _)| got[*i].drop_rank == rank);
            (has(DROP_SONG), has(DROP_AGENDA), has(DROP_DISK), p.fits)
        };
        let mut seen = vec![kept(1920)];
        for w in (100..1920).rev() {
            let s = kept(w);
            if *seen.last().unwrap() != s {
                seen.push(s);
            }
        }
        let steps: Vec<(bool, bool, bool)> = seen.into_iter().filter(|s| s.3).map(|s| (s.0, s.1, s.2)).collect();
        assert_eq!(&steps[..4], [(true, true, true), (false, true, true), (false, false, true), (false, false, false)]);
        // 가운데 묶음이 없으면 왼쪽·오른쪽만, Claude 칩 범위는 그대로 잡힌다
        let segs2 = segments_full(&view(None, false), "C:", GaugeLevel::Normal, false, Some(&m), None, Some((&c, false)));
        let (got, p) = arrange_for(BarShape::Strip, segs2, measure, 96, 1920);
        let (l, r) = claude_span(&got, &p).unwrap();
        assert!(l > 12 && r < 1920 / 2, "Claude 칩은 왼쪽 묶음: {l}..{r}");
    }

    /// 띠 자기 검사 지점: 가운데만 띠 안, 나머지는 모두 띠 밖(모서리 지점 없음 — 영역이 없다). 옆·위는 모니터가 있을 때만.
    #[test]
    fn strip_probes_are_outside_the_strip() {
        let g = strip_geometry(120, 28, strip_band(120, 28, MON));
        let pts = probe_points(&g);
        assert!(pts.iter().all(|p| !p.name.starts_with("corner")));
        for p in &pts {
            let inside = crate::win::rect_contains(&g.rect, p.pt);
            assert_eq!(inside, p.expect_self, "{}", p.name);
        }
        let beside: Vec<&str> = pts.iter().filter(|p| p.needs_monitor).map(|p| p.name).collect();
        assert_eq!(beside, ["left", "right", "top_center"]);
        assert!(pts.iter().any(|p| p.name == "bottom_center_3px" && p.pt.y == g.rect.bottom + 2));
    }

    #[test]
    fn judge_outcomes() {
        let g = geometry(96, MON, false);
        let pts = probe_points(&g);
        let ok: Vec<(Probe, bool)> = pts.iter().map(|p| (*p, p.expect_self)).collect();
        assert_eq!(judge(&ok), SelfCheck::Pass);
        let mut bad = ok.clone();
        bad[3].1 = true;
        assert_eq!(judge(&bad), SelfCheck::Fail(vec!["bottom_center"]));
        let mut covered = ok;
        covered[0].1 = false;
        assert_eq!(judge(&covered), SelfCheck::Inconclusive);
    }

    // ---- R-047 크기·위치 ----

    fn size(w: u32, h: u32, p: u32) -> BarSize {
        BarSize { width_dip: w, height_dip: h, center_permille: p }
    }

    /// 기본 크기 = R-047 이전 막대 그대로 (모든 배율·모니터 홀짝 폭, 최소 폭이 360 DIP 이하인 한).
    #[test]
    fn default_size_reproduces_the_old_bar_exactly() {
        for mon in [MON, RECT { left: 0, top: 0, right: 1365, bottom: 768 }, RECT { left: -1366, top: -100, right: 1, bottom: 668 }] {
            for dpi in [96u32, 120, 144, 168, 192] {
                let w = px(dpi, BAR_W_DIP);
                let h = px(dpi, BAR_H_DIP);
                let old_left = mon.left + ((mon.right - mon.left) - w) / 2;
                for min in [0, w / 2, w] {
                    let g = pill_geometry(dpi, mon, BarSize::default(), min, false);
                    assert_eq!(g.rect, RECT { left: old_left, top: mon.top, right: old_left + w, bottom: mon.top + h }, "dpi {dpi} mon {mon:?} min {min}");
                    assert_eq!((g.pill_h, g.h_dip, g.region, g.shape), (h, 28, true, BarShape::Pill));
                }
                assert_eq!(geometry(dpi, mon, false), pill_geometry(dpi, mon, BarSize::default(), 0, false));
            }
        }
    }

    /// 사용자 크기: 폭·높이 그대로(배율 곱), 가로 위치 = 가운데의 천분율. 영역 상자·인자도 새 크기를 따른다.
    #[test]
    fn custom_size_and_position() {
        let g = pill_geometry(96, MON, size(240, 20, 500), 0, false);
        assert_eq!(g.rect, RECT { left: (1920 - 240) / 2, top: 0, right: (1920 - 240) / 2 + 240, bottom: 20 });
        assert_eq!((g.pill_h, g.h_dip), (20, 20));
        assert_eq!(g.expected_region_box(), RECT { left: 0, top: 0, right: 240, bottom: 20 });
        assert_eq!(g.region_args(), (0, 0, 241, 21, 20, 20), "둥근 모서리 = 높이");
        assert_eq!(g.pill_rect(), g.rect, "덱·카드 기준 자리 = 새 알약");
        // 가운데 = 1920 × 0.25 = 480 → 왼쪽 360
        assert_eq!(pill_geometry(96, MON, size(240, 20, 250), 0, false).rect.left, 360);
        // 끝: 왼쪽 끝·오른쪽 끝에 붙고 모니터 밖으로 나가지 않는다
        assert_eq!(pill_geometry(96, MON, size(240, 20, 0), 0, false).rect.left, 0);
        let r = pill_geometry(96, MON, size(240, 20, 1000), 0, false).rect;
        assert_eq!((r.left, r.right), (1920 - 240, 1920));
        assert_eq!(pill_geometry(96, MON, size(240, 20, 30), 0, false).rect.left, 0, "가운데 57.6 px → 왼쪽이 음수 → 0");
    }

    /// 폭 깎기: 최소 폭 이상, 900 DIP·모니터 폭 이하 — 부딪치면 모니터 폭이 이긴다.
    #[test]
    fn width_clamps() {
        assert_eq!(pill_width_px(96, size(200, 28, 500), 300, 1920), 300, "최소 폭으로 올림");
        assert_eq!(pill_width_px(96, size(900, 28, 500), 0, 1920), 900);
        assert_eq!(pill_width_px(144, size(900, 28, 500), 0, 1920), 1350, "900 DIP × 1.5");
        assert_eq!(pill_width_px(96, size(900, 28, 500), 0, 800), 800, "모니터보다 넓지 않다");
        assert_eq!(pill_width_px(96, size(400, 28, 500), 900, 800), 800, "최소 폭보다 모니터 폭이 이긴다");
        assert_eq!(pill_width_px(96, size(400, 28, 500), 0, 0), 400, "모니터를 모르면 모니터 상한 없음");
        assert_eq!(pill_width_px(96, size(5000, 28, 500), 0, 4000), 900, "범위 밖 값은 900 DIP 로");
        let g = pill_geometry(96, RECT { left: 0, top: 0, right: 800, bottom: 600 }, size(900, 28, 700), 0, false);
        assert_eq!((g.rect.left, g.rect.right), (0, 800));
        // 높이 범위 밖도 깎는다(18~40)
        assert_eq!(pill_geometry(96, MON, size(360, 99, 500), 0, false).pill_h, 40);
        assert_eq!(pill_geometry(96, MON, size(360, 1, 500), 0, false).pill_h, 18);
    }

    /// 두 번째 모니터(음수 좌표): 위 변 = 그 모니터 맨 위, 왼쪽·오른쪽 끝도 그 모니터 안.
    #[test]
    fn negative_coordinate_monitor() {
        let mon = RECT { left: -1920, top: -200, right: 0, bottom: 880 };
        let g = pill_geometry(96, mon, size(300, 24, 0), 0, false);
        assert_eq!(g.rect, RECT { left: -1920, top: -200, right: -1620, bottom: -176 });
        let g = pill_geometry(96, mon, size(300, 24, 1000), 0, false);
        assert_eq!((g.rect.left, g.rect.right), (-300, 0));
        let g = pill_geometry(96, mon, size(300, 24, 500), 0, false);
        assert_eq!(g.rect.left, -1920 + (1920 - 300) / 2);
        // 위쪽 모니터 오른쪽 아래처럼 왼쪽이 양수인 모니터
        let mon2 = RECT { left: 1920, top: -1080, right: 3840, bottom: 0 };
        assert_eq!(pill_geometry(96, mon2, size(300, 24, 250), 0, false).rect, RECT { left: 1920 + 480 - 150, top: -1080, right: 1920 + 480 + 150, bottom: -1056 });
    }

    /// 저장할 천분율 ↔ 왼쪽 x: 다시 계산한 왼쪽은 1 px 안(1920 px 모니터 — 한 칸 1.92 px), 가운데·끝은 정확히.
    #[test]
    fn center_permille_round_trip() {
        for (mon, w) in [(MON, 360), (MON, 241), (RECT { left: -1366, top: 0, right: 0, bottom: 768 }, 300), (RECT { left: 100, top: 0, right: 3940, bottom: 2160 }, 1350)] {
            let mon_w = mon.right - mon.left;
            for left in mon.left..=(mon.right - w) {
                let p = center_permille(mon, left, w);
                assert!(p <= 1000);
                let back = pill_left(mon, w, p);
                // 한 칸 = 모니터 폭/1000 px — 다시 계산한 왼쪽은 한 칸 안(1920 px 모니터면 1 px)
                assert!((back - left).abs() <= (mon_w / 1000).max(1), "mon {mon:?} w {w} left {left} → p {p} → {back}");
            }
            assert_eq!(center_permille(mon, mon.left + (mon_w - w) / 2, w), 500, "가운데 = 500");
            assert_eq!(pill_left(mon, w, center_permille(mon, mon.left, w)), mon.left, "왼쪽 끝");
            assert_eq!(pill_left(mon, w, center_permille(mon, mon.right - w, w)), mon.right - w, "오른쪽 끝");
        }
        assert_eq!(center_permille(RECT::default(), 0, 100), 500, "모니터를 모르면 가운데");
    }

    /// DPI 왕복은 사용자 크기에서도 정확하다 (S-8b — 언제나 설정에서 새로 계산).
    #[test]
    fn dpi_roundtrip_is_exact_for_custom_sizes() {
        for sz in [size(300, 20, 700), size(240, 18, 0), size(900, 40, 1000), size(361, 33, 123)] {
            let a = pill_geometry(120, MON, sz, 0, false);
            let b = pill_geometry(144, MON, sz, 0, false);
            let c = pill_geometry(120, MON, sz, 0, false);
            assert_ne!(a, b);
            assert_eq!(a, c, "{sz:?}");
            assert_eq!(a.region_args(), c.region_args());
            assert_eq!(a.metric(), c.metric());
            let s = strip_geometry(120, sz.height_dip, strip_band(120, sz.height_dip, MON));
            let _ = strip_geometry(144, sz.height_dip, strip_band(144, sz.height_dip, MON));
            assert_eq!(s, strip_geometry(120, sz.height_dip, strip_band(120, sz.height_dip, MON)));
        }
        // 100·125·150 % 의 사용자 크기 300×20 DIP
        for (dpi, w, h) in [(96, 300, 20), (120, 375, 25), (144, 450, 30)] {
            let g = pill_geometry(dpi, MON, size(300, 20, 500), 0, false);
            assert_eq!((g.width(), g.height(), g.pill_h), (w, h, h), "dpi {dpi}");
            assert_eq!(g.expected_region_box(), RECT { left: 0, top: 0, right: w, bottom: h });
        }
    }

    /// 높이가 막대 안 모든 DIP 상수를 함께 키우고 줄인다(높이/28). 28 이면 배율 1.0 그대로.
    #[test]
    fn metric_scales_fonts_and_paddings() {
        assert_eq!(Metric::from(120), Metric::new(120, 28));
        for dpi in [96u32, 120, 144] {
            let m = Metric::new(dpi, 28);
            assert_eq!(m.scale(), 1.0);
            for dip in [PAD_DIP, GAP_DIP, HALF_GAP_DIP, FONT_DIP, DOT_FONT_DIP, GROUP_GAP_DIP, BAR_H_DIP] {
                assert_eq!(m.px(dip), px(dpi, dip), "28 DIP = R-047 이전 값");
            }
        }
        let m = Metric::new(96, 20);
        assert_eq!((m.px(PAD_DIP), m.px(GAP_DIP), m.px(HALF_GAP_DIP), m.px(FONT_DIP), m.px(DOT_FONT_DIP)), (9, 5, 3, 9, 7));
        assert_eq!(m.bar_h(), 20);
        let m = Metric::new(144, 40);
        assert_eq!((m.px(PAD_DIP), m.px(FONT_DIP), m.bar_h()), (26, 26, 60), "12 × 40/28 × 1.5 = 25.7");
        // 배치 간격도 같은 배율: 높이 20 이면 여백 9 + 간격 Half 3
        let segs = segments(&view(None, false), "C:", GaugeLevel::Normal, false);
        let p = place(&segs, &[50, 6, 20], Metric::new(96, 20), 200);
        assert_eq!(p.content_w, 50 + 3 + 6 + 3 + 20);
        let p28 = place(&segs, &[50, 6, 20], 96, 200);
        assert_eq!(p28.content_w, 50 + 4 + 6 + 4 + 20, "28 DIP 는 R-047 이전 간격");
    }

    /// 최소 폭: 핵심 내용 폭, 바닥 80 DIP, 기본 높이에서만 천장 360 DIP. 핵심 내용 폭 = 빼지 않는 조각 + 좌우 여백.
    #[test]
    fn min_width_and_core_width() {
        assert_eq!(min_width_px(Metric::new(96, 28), 500), 360, "기본 높이의 천장 = 기본 폭(기본 크기를 바꾸지 않는다)");
        assert_eq!(min_width_px(Metric::new(144, 28), 900), 540, "기본 높이 150 %");
        assert_eq!(min_width_px(Metric::new(96, 28), 10), 80, "바닥");
        assert_eq!(min_width_px(Metric::new(96, 28), 250), 250);
        assert_eq!(min_width_px(Metric::new(96, 18), 240), 240, "다른 높이는 천장 없음(작은 글꼴은 비례해 줄지 않는다)");
        assert_eq!(min_width_px(Metric::new(96, 40), 600), 600);
        assert_eq!(min_width_px(Metric::new(144, 18), 10), 120, "바닥 80 DIP × 1.5");
        // 기본 크기는 최소 폭이 아무리 커도 R-047 이전 사각형
        let g = pill_geometry(96, MON, BarSize::default(), min_width_px(Metric::new(96, 28), 999), false);
        assert_eq!(g.rect, geometry(96, MON, false).rect);
        let m = crate::modes_ui::model::BarMode { text: "수업 모드 12분".into(), attention: None };
        let segs = segments_with_mode(&view(Some(170), true), "C:", GaugeLevel::Normal, false, Some(&m), None);
        let measure = |s: &Seg| s.text.chars().count() as i32 * 10;
        // ○(10) + 4 + 메모리 62%(70) + 4 + ●(10) + 4 + 정상(20) + 7 + " 수업 모드 12분 "(110) = 239, 디스크(빼는 조각)는 세지 않는다, 여백 24
        assert_eq!(core_width(&segs, measure, 96), 239 + 24);
        // 그 폭이면 빼는 조각만 빠지고 핵심은 모두 들어간다
        let (_, p) = arrange(segs.clone(), measure, 96, 239 + 24);
        assert!(p.fits && p.dropped == 3, "{p:?}");
        let (_, p) = arrange(segs.clone(), measure, 96, 239 + 23);
        assert!(!p.fits, "1 px 좁으면 핵심이 넘친다");
        // 높이 20 이면 간격·여백도 줄어든다: 간격 3+3+3+5 + 여백 9×2
        let narrow = |s: &Seg| s.text.chars().count() as i32 * 7;
        assert_eq!(core_width(&segs, narrow, Metric::new(96, 20)), 7 + 49 + 7 + 14 + 77 + 3 + 3 + 3 + 5 + 18);
    }

    /// 작은·큰 알약에서도 자기 검사 지점은 보이는 알약 바깥이다(창이 보이는 알약보다 크지 않다 — 오버레이 함정).
    #[test]
    fn probes_follow_custom_geometry() {
        for sz in [size(200, 18, 0), size(900, 40, 1000), size(300, 22, 640)] {
            for dpi in [96u32, 144] {
                let g = pill_geometry(dpi, MON, sz, 0, false);
                assert_eq!((g.width(), g.height()), (g.pill_rect().right - g.pill_rect().left, g.pill_h), "창 = 보이는 알약");
                for p in probe_points(&g) {
                    let inside = crate::win::rect_contains(&g.pill_rect(), p.pt);
                    assert_eq!(inside, p.expect_self || p.name.starts_with("corner"), "{sz:?} dpi {dpi} {}", p.name);
                }
            }
        }
    }

    /// 띠 높이 = 높이 설정 (R-047). 덱 기준 자리는 띠 가운데 360 DIP 그대로, 자기 검사 아래 지점은 새 높이를 따른다.
    #[test]
    fn strip_uses_height_setting_only() {
        let band = strip_band(120, 20, MON);
        assert_eq!(band, RECT { left: 0, top: 0, right: 1920, bottom: 25 });
        let g = strip_geometry(120, 20, band);
        assert_eq!((g.pill_h, g.h_dip, g.rect.bottom), (25, 20, 25));
        let a = g.pill_rect();
        assert_eq!(a.right - a.left, 450, "기준 자리 폭은 360 DIP 그대로(폭 설정은 띠에 쓰지 않는다)");
        for p in probe_points(&g) {
            assert_eq!(crate::win::rect_contains(&g.rect, p.pt), p.expect_self, "{}", p.name);
        }
        assert_eq!(strip_band(96, 28, MON), RECT { left: 0, top: 0, right: 1920, bottom: 28 }, "기본 = R-047 이전");
    }
}
