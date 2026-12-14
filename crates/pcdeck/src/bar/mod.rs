//! 막대 창 (F-01.1·.2·.9·.12, S-8b 결함 수정).
//!
//! 창 구조 (오버레이 플레이북 — 넓은 투명 창 금지):
//! - `WS_POPUP`(테두리 없음) + `WS_EX_TOPMOST`(항상 위) + `WS_EX_TOOLWINDOW`(작업 표시줄·Alt+Tab 없음) +
//!   `WS_EX_NOACTIVATE`(+ `WM_MOUSEACTIVATE` → `MA_NOACTIVATE`: 눌러도 입력 초점을 뺏지 않음).
//! - 창 사각형 = 보이는 알약(360×28 DIP), 창 영역 = 둥근 알약(`CreateRoundRectRgn`) — 모서리 바깥은 아래 창이 클릭을 받는다.
//! - 투명·레이어드 창을 쓰지 않는다(보이지 않는 부분이 클릭을 삼킬 여지를 만들지 않음).
//!
//! DPI (S-8b 결함 — 150% 에서 오른쪽 잘림·사각 모서리, 125% 로 돌아와도 남음):
//! - Per-Monitor V2. `WM_GETDPISCALEDSIZE` 에 우리 크기를 돌려주고, `WM_DPICHANGED` 에서 wParam 의 새 DPI 로
//!   너비·높이·둥근 영역·글꼴을 **새로** 만든다(이전 값에 비율을 곱하지 않음). `WM_DISPLAYCHANGE` 는 모니터
//!   DPI 를 다시 읽어 같은 경로.
//! - 배치 300 ms 뒤 창 사각형·영역 상자를 다시 읽어 기대값과 다르면 최대 2번 다시 건다(시스템이 뒤늦게 크기를
//!   바꾸는 경우 대비), 그다음 자기 검사(F-01.9).
//!
//! 모니터·모양 (R7 S6 — 03 F-13·F-14 `[R7 S6]`):
//! - 배치([`relayout`])할 때마다 설정 `bar_monitor` 의 모니터를 다시 찾는다([`monitor::choose`] — 없으면 주 모니터, 값은 그대로).
//! - `bar_shape=strip` 이면 그 모니터 맨 위 전체 폭 띠를 AppBar 로 등록하고([`appbar`]) 승인 사각형에 놓는다. 창 영역 없음.
//!   사용자가 숨겼거나 자기 검사가 실패해 숨긴 동안은 등록을 풀어 빈 띠 자리를 남기지 않는다([`sync_appbar`]). 전체 화면 양보 중에는
//!   등록을 유지한다(끝남 알림 `ABN_FULLSCREENAPP` FALSE 를 받아야 하므로).
//! - 덱·카드·말풍선의 기준 자리는 [`layout::Geometry::pill_rect`](띠면 가운데 360 DIP)라 알약일 때와 같은 계산을 그대로 쓴다.
//!
//! 크기·위치 (R-047 — 2026-12-14 "크롬 탭을 가려서"): 알약 왼쪽·오른쪽 가장자리를 끌면 폭, 아래 가장자리를 끌면 높이(막대 안 글꼴·
//! 여백도 함께), 가운데를 끌면 모니터 맨 위를 따라 옆으로 옮긴다. 띠는 아래 가장자리(높이)만. 판정은 [`drag`](순수), 값은 설정
//! `bar_width_dip`·`bar_height_dip`·`bar_center_permille` 에 **놓을 때 한 번** 저장하고, 배치([`relayout`])는 언제나 그 설정에서 새로 계산한다.
//! - 끌기는 시스템 크기 조정 루프(`WM_NCHITTEST` → `HTLEFT`/`HTCAPTION` → `WM_SYSCOMMAND SC_SIZE`/`SC_MOVE`)를 쓰지 않고 `SetCapture`·
//!   `ReleaseCapture` 로 직접 한다 — 시스템 루프는 창을 활성화해 입력 초점을 뺏을 수 있고(이 창은 `WS_EX_NOACTIVATE`), 위 변 고정·옆으로만
//!   옮기기·높이에 따른 최소 폭 같은 제약을 걸 수 없다. 대조한 공식 문서(learn.microsoft.com, 2026-12-14 받아 읽음):
//!   ① SetCapture — "captures mouse input either when the mouse is over the capturing window, or when the mouse button was pressed while
//!   the mouse was over the capturing window and the button is still down", 단 "Only the foreground window can capture the mouse. When a
//!   background window attempts to do so, the window receives messages only for mouse events that occur when the cursor hot spot is within
//!   the visible portion of the window." — 이 창은 전경이 되지 않으므로 캡처가 창 밖 움직임을 다 넘겨 주리라 기대하지 않는다: 끄는 동안
//!   [`TIMER_DRAG`] 가 `GetCursorPos` 로 커서를 따라가고, 버튼이 놓였는지를 `GetAsyncKeyState` 로 본다(아래 ④).
//!   ② WM_CAPTURECHANGED — "A window receives this message even if it calls ReleaseCapture itself" → 우리가 놓을 때는 누름 상태를 먼저
//!   비운 뒤 `ReleaseCapture` 하고, 누름 상태가 남은 채 이 메시지가 오면(다른 창이 캡처를 가져감) 끌기를 취소하고 원래 크기로 돌린다.
//!   ③ GetSystemMetrics `SM_CXDRAG`/`SM_CYDRAG` — "The number of pixels on either side of a mouse-down point that the mouse pointer can move
//!   before a drag operation begins" → 이 문턱을 넘어야 끌기, 아니면 놓을 때 보통 클릭(덱 열기/닫기·Claude 칩 — 누를 때가 아니라 놓을 때).
//!   ④ GetAsyncKeyState — "checks on the state of the physical mouse buttons, not on the logical mouse buttons" → 좌우 바꿈(`SM_SWAPBUTTON`)
//!   이면 물리 오른쪽 버튼을 본다. Esc 도 이것으로 본다(이 창은 키보드 초점을 받지 않아 `WM_KEYDOWN` 이 오지 않는다). 오른쪽 버튼도 취소.
//!   ⑤ WM_SETCURSOR — lParam 아래 낱말 = 적중 결과(`HTCLIENT`), 처리했으면 TRUE → 가장자리 위에서만 크기 조정 커서, 옮기는 동안만 이동 커서.
//! - 끄는 동안 머무르기로 덱을 열지 않고(떠남 알림 불변식은 그대로 — [`hover`]), 끌기가 시작되면 열린 덱을 닫는다(놓은 뒤 다시 배치하면서
//!   덱·카드는 새 [`layout::Geometry::pill_rect`] 를 기준으로 열린다). 창 사각형은 끄는 동안에도 보이는 알약 그대로다(넓은 투명 창 없음).

mod appbar;
mod drag;
mod hover;
pub mod layout;
pub mod monitor;
mod paint;
mod sizing;

use crate::app::{self, Action, UiError, WM_APP_RELAYOUT};
use crate::ui_text;
use crate::win::{self, Font};
use layout::{BarShape, Geometry, SelfCheck};
use pcdeck_core::event_log::{Actor, EventKind, EventRecord, Level};
use pcdeck_core::model::{BarView, GaugeLevel, RedrawGate};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateRoundRectRgn, DeleteObject, HGDIOBJ, HMONITOR, InvalidateRect, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
    MonitorFromPoint, MonitorFromRect, SetWindowRgn,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::{ABN_FULLSCREENAPP, ABN_POSCHANGED};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, GetWindowTextLengthW, GetWindowTextW, HTCLIENT, HWND_TOPMOST, IDC_ARROW,
    IsWindowVisible, KillTimer, LoadCursorW, MA_NOACTIVATE, PostMessageW, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SendMessageW, SetTimer, SetWindowPos, SetWindowTextW, ShowWindow, WM_ACTIVATE, WM_APP,
    WM_CAPTURECHANGED, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ERASEBKGND, WM_GETDPISCALEDSIZE, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONDOWN, WM_SETCURSOR, WM_TIMER,
    WM_WINDOWPOSCHANGED, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WindowFromPoint,
};
use windows::core::{PCWSTR, w};

/// `ABN_POSCHANGED` 뒤 자리 다시 묻기 (탐색기가 보낸 알림 처리 안에서 다시 탐색기를 부르지 않도록 게시해 나중에 — 여러 번 오면 하나로)
const WM_APP_APPBAR_POS: u32 = WM_APP + 0x41;
static APPBAR_POS_PENDING: AtomicBool = AtomicBool::new(false);

const BAR_CLASS: PCWSTR = w!("pcdeck-bar");
/// winuser.h WM_MOUSELEAVE (windows 크레이트는 KeyboardAndMouse 쪽에 두지 않는다)
const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_HOVER: usize = 10;
const TIMER_FLASH: usize = 11;
const TIMER_SETTLE: usize = 12;
const FLASH_MS: u32 = 350;
const SETTLE_MS: u32 = 300;
const SETTLE_RETRIES: u8 = 2;
/// ③ Claude 칩 강조 (F-04.8 — 3초)
const TIMER_CLAUDE_FLASH: usize = 13;
pub const CLAUDE_FLASH_MS: u32 = 3_000;
/// R-047 끌기: 누르고 있는 동안만 — 커서 따라가기(창 밖 움직임)·버튼 놓임·Esc 확인 (모듈 머리말 ①④)
const TIMER_DRAG: usize = 14;
const DRAG_POLL_MS: u32 = 30;

static WIDE: AtomicBool = AtomicBool::new(false);

/// 음성 대조군(`--test-wide-window`) 켜기.
pub fn set_wide(on: bool) {
    WIDE.store(on, Ordering::SeqCst);
}

pub fn is_wide() -> bool {
    WIDE.load(Ordering::SeqCst)
}

pub struct BarFonts {
    pub dpi: u32,
    /// 막대 높이 설정(DIP, R-047) — 글꼴 크기 = DIP 상수 × 높이/28
    pub h_dip: u32,
    pub main: Font,
    pub dot: Font,
}

impl BarFonts {
    /// 기본 높이(28 DIP) 글꼴 — 시험용
    #[cfg(test)]
    fn new(dpi: u32) -> BarFonts {
        BarFonts::for_metric(layout::Metric::from(dpi))
    }

    fn for_metric(m: layout::Metric) -> BarFonts {
        BarFonts {
            dpi: m.dpi,
            h_dip: m.h_dip,
            main: win::make_font(m.dpi, layout::FONT_DIP * m.scale(), false),
            dot: win::make_font(m.dpi, layout::DOT_FONT_DIP * m.scale(), false),
        }
    }

    fn metric(&self) -> layout::Metric {
        layout::Metric::new(self.dpi, self.h_dip)
    }

    pub fn for_role(&self, r: layout::FontRole) -> &Font {
        match r {
            layout::FontRole::Main => &self.main,
            layout::FontRole::Dot => &self.dot,
        }
    }
}

pub struct BarState {
    pub hwnd: HWND,
    pub geometry: Geometry,
    pub fonts: Option<BarFonts>,
    pub view: BarView,
    /// ② 모드 자리 "수업 모드 12분" (+ 직접 확인) — 화면 쪽 `refresh_views` 가 채운다(R2-T3a)
    pub mode: Option<crate::modes_ui::model::BarMode>,
    /// ⑤ 타이머 자리 "남은 18분" / "타이머 끝" — 화면 쪽 `refresh_views` 가 채운다(R2b)
    pub timer: Option<crate::widgets_ui::model::BarTimer>,
    /// ③ Claude 칩 "Claude 2" — `claude_ui` 가 채운다(R4-T4a). Claude 홈이 없거나 칩이 꺼졌으면 언제나 None(F-04.1 부재)
    pub claude: Option<crate::claude_ui::model::ClaudeChip>,
    /// ③ 칩 3초 강조 중 (F-04.8 — 작업 중 → 완료·입력 대기)
    pub claude_flash: bool,
    /// R7 선택 칩: "다음 일정 12분"·곡 제목 — 화면 쪽 `refresh_views` 가 채운다(R7-S1)
    pub extras: layout::Extras,
    pub gate: RedrawGate,
    pub disk_level: GaugeLevel,
    pub drive: String,
    pub flash: bool,
    pub tracking: bool,
    /// 보이지 않을 때 미룬 자기 검사
    pub selfcheck_pending: bool,
    pub settle_retries: u8,
    pub last_check: Option<SelfCheck>,
    pub last_verify: String,
    pub redraws: u64,
    /// 마지막 배치가 쓴 설정 (모양, `bar_monitor` 값, 크기·위치 — R-047) — 설정 적용 때 바뀌었으면 다시 배치한다(R7 S6)
    pub requested: Option<(BarShape, String, layout::BarSize)>,
    /// 왼쪽 버튼을 누르고 있는 동안 (R-047 — 누름 ~ 놓음·취소, [`drag`])
    pub press: Option<drag::Press>,
    /// 지금 놓인 모니터 (R7 S6)
    pub placed: Placed,
    /// 띠를 원했지만 `ABM_NEW` 가 실패해 알약으로 남았다 (ack 는 `pill` → 불일치)
    pub appbar_failed: bool,
    /// `ABN_FULLSCREENAPP` 열림을 받았고 아직 닫힘을 못 받았다 (전체 화면 판정에 더한다 — 탈출구는 [`abn_step`] 머리말)
    pub abn_fullscreen: bool,
    /// 알림이 켜진 채 같은 모니터에 전체 화면이 아닌 전경 창이 이어진 횟수(1초 판정마다)
    pub abn_clear_streak: u8,
    /// 창 텍스트(접근성 이름)를 마지막으로 쓴 언어 — 언어가 바뀌면 표시값이 같아도 창 텍스트를 다시 쓴다(R13 T-B1)
    pub text_lang: pcdeck_core::i18n::Lang,
}

/// 막대가 놓인 모니터 (R7 S6).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placed {
    /// `\\.\DISPLAY<n>` (목록을 못 읽었으면 빈 글자)
    pub device: String,
    /// `EnumDisplayMonitors` 순서 번호 (`hit_test_failed.monitor_index`)
    pub index: usize,
    /// 고른 모니터가 없어 주 모니터에 놓았다
    pub fell_back: bool,
    /// 설정 값 (`primary` 또는 장치 이름)
    pub wanted: String,
    pub rect: RECT,
}

impl BarState {
    pub fn new(hwnd: HWND, drive: String) -> BarState {
        let mon = win::monitor_info(win::primary_monitor()).map(|m| m.0).unwrap_or_default();
        BarState {
            requested: None,
            press: None,
            placed: Placed { wanted: monitor::PRIMARY.to_owned(), rect: mon, ..Default::default() },
            appbar_failed: false,
            abn_fullscreen: false,
            abn_clear_streak: 0,
            text_lang: ui_text::lang(),
            hwnd,
            geometry: layout::geometry(win::BASE_DPI, mon, is_wide()),
            fonts: None,
            view: BarView { commit_percent: None, level: GaugeLevel::Unknown, disk_chip_free_gb: None, presentation_mode: false },
            mode: None,
            timer: None,
            claude: None,
            claude_flash: false,
            extras: layout::Extras::default(),
            gate: RedrawGate::new(),
            disk_level: GaugeLevel::Unknown,
            drive,
            flash: false,
            tracking: false,
            selfcheck_pending: true,
            settle_retries: 0,
            last_check: None,
            last_verify: String::new(),
            redraws: 0,
        }
    }

    /// 지금 그릴 조각 (그리기·자기 검사·막대 클릭 판정이 같은 값을 쓴다). `flash` = 끊김 표시 점 깜빡임.
    pub fn segments(&self, flash: bool) -> Vec<layout::Seg> {
        let base = layout::segments_full(
            &self.view,
            &self.drive,
            self.disk_level,
            flash,
            self.mode.as_ref(),
            self.timer.as_ref(),
            self.claude.as_ref().map(|c| (c, self.claude_flash)),
        );
        layout::with_extras(base, &self.extras)
    }

    /// 지금 배치를 그리기·자기 검사·클릭 판정이 같이 쓴다(R7 S6 — 띠면 세 묶음).
    pub fn arrange_with(&self, segs: Vec<layout::Seg>, measure: impl Fn(&layout::Seg) -> i32) -> (Vec<layout::Seg>, layout::Placement) {
        let g = &self.geometry;
        layout::arrange_for(g.shape, segs, measure, g.metric(), g.width())
    }

    /// `bar_shape` ack 값 — 실제 모양 (띠를 원했지만 등록하지 못했으면 `pill`).
    pub fn effective_shape(&self) -> &'static str {
        self.geometry.shape.as_str()
    }

    /// `bar_monitor` ack 값 — 고른 모니터에 놓았으면 그 값, 주 모니터로 대신했으면 `primary`.
    pub fn effective_monitor(&self) -> String {
        monitor::effective_value(&self.placed.wanted, self.placed.fell_back)
    }

    /// 창 텍스트 = 접근성 이름. 그린 글자와 같은 내용.
    pub fn accessible_text(&self) -> String {
        let mut s = ui_text::format(
            "native.bar.accessible",
            &[("mem", &crate::text::bar_memory(&self.view)), ("level", crate::text::level_label(self.view.level))],
        );
        if let Some(m) = &self.mode {
            s.push_str(&format!(" · {}", m.text));
            if let Some(a) = &m.attention {
                s.push_str(&format!(" · {}", ui_text::format("native.bar.accessible_check", &[("a", a)])));
            }
        }
        // ③ Claude — 색만으로 구분하지 않도록 종류별 수를 글자로 (D-7). 막대에서 짧게 줄어도 이름은 전체 문장.
        if let Some(c) = &self.claude {
            s.push_str(&format!(" · {}", c.accessible));
        }
        if let Some(t) = &self.timer {
            s.push_str(&format!(" · {}", t.text));
        }
        // R7-S1 칩 (그린 글자와 같은 순서) — 곡 제목은 발표 모드면 칩 자체가 없다
        for x in [&self.extras.agenda, &self.extras.song].into_iter().flatten() {
            s.push_str(&format!(" · {x}"));
        }
        if let Some(gb) = self.view.disk_chip_free_gb {
            s.push_str(&format!(" · {}", crate::text::disk_chip(&self.drive, gb)));
        }
        if self.view.presentation_mode {
            s.push_str(&format!(" · {}", ui_text::text("native.bar.presentation")));
        }
        s
    }
}

/// 막대 창 제목 = 접근성 이름의 머리 — 지금 언어.
pub fn window_title() -> &'static str {
    ui_text::text("native.bar.title")
}

pub fn register_class(hinst: HINSTANCE) -> Result<(), UiError> {
    let wc = WNDCLASSW {
        lpfnWndProc: Some(bar_proc),
        hInstance: hinst,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: BAR_CLASS,
        ..Default::default()
    };
    if unsafe { RegisterClassW(&wc) } == 0 {
        return Err(UiError { stage: "RegisterClassW(bar)", code: win::last_error() as i32 });
    }
    Ok(())
}

/// 숨긴 채 만든다(위치·크기·영역은 `relayout`, 보이기는 `show`).
pub fn create(hinst: HINSTANCE) -> Result<HWND, UiError> {
    let title = win::wide(window_title());
    unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            BAR_CLASS,
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(hinst),
            None,
        )
    }
    .map_err(|e| UiError { stage: "CreateWindowExW(bar)", code: e.code().0 })
}

fn apply_geometry(hwnd: HWND, g: &Geometry) {
    unsafe {
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), g.rect.left, g.rect.top, g.width(), g.height(), SWP_NOACTIVATE);
        if g.region {
            let (a, b, c, d, e, f) = g.region_args();
            let rgn = CreateRoundRectRgn(a, b, c, d, e, f);
            // 성공하면 영역은 시스템 소유가 된다(SetWindowRgn 문서) — 실패했을 때만 지운다.
            if SetWindowRgn(hwnd, Some(rgn), true) == 0 {
                let _ = DeleteObject(HGDIOBJ(rgn.0));
            }
        } else {
            SetWindowRgn(hwnd, None, true);
        }
    }
}

/// AppBar 등록을 풀어 둘 때인가 — 사용자가 숨겼거나 자기 검사가 실패해 숨긴 동안·종료 중(빈 띠 자리를 남기지 않는다).
/// 전체 화면 양보는 아니다(등록을 유지해야 끝남 알림을 받는다).
fn appbar_suspended(a: &app::App) -> bool {
    a.hide.user || a.hide.hit_test_failed || a.quitting
}

/// 고른 모니터·모양·DPI(없으면 그 모니터의 DPI)로 크기·위치·영역·글꼴을 새로 만든다. 띠면 AppBar 를 등록하고 승인 자리에 놓고,
/// 알약이면 등록돼 있던 것을 푼다. 상태를 빌릴 수 없으면 false.
pub fn relayout(dpi: Option<u32>, reason: &str) -> bool {
    let Some(Some((hwnd, shape, wanted, size_setting, suspended, before))) = app::with(|a| {
        let b = a.bar.as_ref()?;
        Some((
            b.hwnd,
            a.settings.bar_shape,
            a.settings.bar_monitor.clone(),
            a.settings.bar_size,
            appbar_suspended(a),
            (b.effective_shape(), b.effective_monitor()),
        ))
    }) else {
        return app::with(|_| ()).is_some(); // 빌림 중이면 false(다시 게시), 막대가 없으면 true
    };
    let (mon, fell_back) = monitor::choose(&wanted);
    let dpi = dpi.unwrap_or_else(|| win::monitor_dpi(mon.hmon));
    // R-047: 크기·위치·높이는 설정에서 새로 — 높이가 막대 안 글꼴·여백을, 그 높이의 최소 폭(핵심 내용이 잘리지 않는 폭)이 폭의 아래를 정한다
    let size = size_setting.clamped();
    let metric = layout::Metric::new(dpi, size.height_dip);
    let pill = || layout::pill_geometry(dpi, mon.rect, size, sizing::min_width_for(metric), is_wide());
    // 띠: 등록(이미 했으면 그대로) → 모니터 맨 위 높이 설정만큼을 묻고 → 높이를 다시 맞춰 정한다. 이 호출들은 상태를 빌리지 않은 채로(규칙 1).
    let mut appbar_failed = false;
    let mut appbar_line = String::new();
    let g = if shape == BarShape::Strip && !is_wide() {
        let band = layout::strip_band(dpi, size.height_dip, mon.rect);
        if suspended {
            if appbar::remove() {
                appbar_line = "appbar=removed(suspended)".into();
            }
            layout::strip_geometry(dpi, size.height_dip, band)
        } else if appbar::register(hwnd) {
            let asked = appbar::query(hwnd, band, layout::strip_height(dpi, size.height_dip));
            let fin = appbar::set_pos(hwnd, asked);
            appbar_line = format!("appbar=set band={} approved={}", win::rect_str(&band), win::rect_str(&fin));
            layout::strip_geometry(dpi, size.height_dip, fin)
        } else {
            appbar_failed = true;
            appbar_line = "appbar=register_failed -> pill".into();
            pill()
        }
    } else {
        if appbar::remove() {
            appbar_line = "appbar=removed".into();
        }
        pill()
    };
    let placed = Placed { device: mon.device.clone(), index: mon.index, fell_back, wanted: wanted.clone(), rect: mon.rect };
    app::log(&format!(
        "bar-placement reason={reason} hwnd={} shape_wanted={} shape={} monitor_wanted={wanted} monitor={} index={} fell_back={fell_back} dpi={dpi} \
         size_dip={}x{} center_permille={} rect={} {appbar_line}",
        win::raw(hwnd),
        shape.as_str(),
        g.shape.as_str(),
        mon.device,
        mon.index,
        size.width_dip,
        size.height_dip,
        size.center_permille,
        win::rect_str(&g.rect).replace(' ', "_")
    ));
    let got = app::with(|a| {
        let b = a.bar.as_mut()?;
        if b.fonts.as_ref().map(BarFonts::metric) != Some(metric) {
            b.fonts = Some(BarFonts::for_metric(metric));
        }
        b.geometry = g;
        b.gate.invalidate();
        b.settle_retries = 0;
        b.requested = Some((shape, wanted.clone(), size_setting));
        b.placed = placed;
        b.appbar_failed = appbar_failed;
        if g.shape == BarShape::Strip && !suspended {
            // 새로 등록·다시 배치 — 지난 전체 화면 알림은 버린다(래치 탈출구)
            b.abn_fullscreen = false;
            b.abn_clear_streak = 0;
        }
        // 누르는 중에 다시 배치(설정 적용·배율·모니터 변경)하면 끌기는 버린다 — 새 배치가 이긴다
        let dropped_press = b.press.take().is_some();
        Some((b.hwnd, (b.effective_shape(), b.effective_monitor()), dropped_press))
    });
    let Some(opt) = got else { return false };
    let Some((hwnd, after, dropped_press)) = opt else { return true };
    if dropped_press {
        sizing::end_capture(hwnd);
        app::log(&format!("bar-drag-cancel reason=relayout:{reason}"));
    }
    if reason != "initial" {
        app::close_panel("bar_relayout");
    }
    // 설정 적용이 아닌 길(모니터 연결·배율·AppBar 알림)에서 실제 모양·모니터가 바뀌면 ack 를 다시 맞추게 한다(설정 다시 읽기 → ack)
    if before != after && !matches!(reason, "initial" | "settings") {
        app::notify_settings_changed();
    }
    apply_geometry(hwnd, &g);
    invalidate(hwnd);
    verify(&format!("layout:{reason}"));
    app::refresh();
    unsafe {
        SetTimer(Some(hwnd), TIMER_SETTLE, SETTLE_MS, None);
    }
    true
}

/// 창 사각형·영역 상자·글자 너비를 기대값과 비교해 기록한다. 반환: 사각형·영역이 맞는가.
pub fn verify(stage: &str) -> bool {
    let r = app::with(|a| {
        let b = a.bar.as_mut()?;
        let g = b.geometry;
        let got = win::window_rect(b.hwnd);
        let (kind, rbox) = win::region_box(b.hwnd);
        let rect_ok = got == g.rect;
        let region_ok = if g.region { kind != 0 && rbox == g.expected_region_box() } else { kind == 0 };
        let fonts = b.fonts.as_ref()?;
        let dc = win::ScreenDc::new();
        let measure_c = |view: &BarView,
                         mode: Option<&crate::modes_ui::model::BarMode>,
                         timer: Option<&crate::widgets_ui::model::BarTimer>,
                         claude: Option<&crate::claude_ui::model::ClaudeChip>| {
            let segs = layout::segments_full(view, &b.drive, b.disk_level, false, mode, timer, claude.map(|c| (c, false)));
            layout::arrange_for(g.shape, segs, |s| win::text_width(dc.0, fonts.for_role(s.font), &s.text), g.metric(), g.width())
        };
        let measure = |view: &BarView, mode: Option<&crate::modes_ui::model::BarMode>, timer: Option<&crate::widgets_ui::model::BarTimer>| {
            measure_c(view, mode, timer, None)
        };
        // 지금 그리는 조각 그대로(R7-S1 칩 포함 — 그리기·클릭 판정과 같은 `segments`)
        let (_, now) = b.arrange_with(b.segments(false), |s| win::text_width(dc.0, fonts.for_role(s.font), &s.text));
        // 가장 긴 내용: 100%, "알 수 없음", 디스크 칩 4자리, 발표 표시, 모드 "일괄 최적화 ② 999분"(R2c — "녹화 모드 999분" 보다 김) + 직접 확인
        let worst_view = BarView { commit_percent: Some(100), level: GaugeLevel::Unknown, disk_chip_free_gb: Some(9999), presentation_mode: true };
        let (_, worst) = measure(&worst_view, None, None);
        let worst_mode = crate::modes_ui::model::BarMode {
            text: crate::modes_ui::model::elapsed_text_bar(&crate::modes_ui::model::optimize_close_title(), 999),
            attention: Some(String::new()),
        };
        let (_, worst_m) = measure(&worst_view, Some(&worst_mode), None);
        // R2b: 타이머 "남은 180분" 까지 — 모드·직접 확인과 함께(디스크 칩을 먼저 빼고 남는지), 모드 없이(디스크 칩과 함께 다 드는지)
        let worst_timer = crate::widgets_ui::model::worst_bar_timer();
        let (t_segs, worst_t) = measure(&worst_view, Some(&worst_mode), Some(&worst_timer));
        // 타이머가 남았는가, 남았으면 원래 글자("full")인가 짧은 글자("short")인가
        let worst_t_kept = worst_t
            .items
            .iter()
            .find_map(|(i, _, _)| t_segs.get(*i).filter(|s| s.drop_rank == layout::DROP_TIMER))
            .map_or("dropped", |s| if s.text == worst_timer.text { "full" } else { "short" });
        let (_, worst_t_nomode) = measure(&worst_view, None, Some(&worst_timer));
        // R4-T4a MASTERPLAN-R4 D-7 최악 폭 그대로: 발표 고리 + 100% "위험" + 모드 "일괄 최적화 ② 59분" + 직접 확인 + ③ "Claude 12"
        // + 타이머 "남은 180분" + 디스크 칩 4자리 → 넘침 0, 메모리·모드 온전. 줄이는 순서는 디스크 → 타이머 짧게 → 타이머 →
        // Claude 짧게 → Claude. 칩이 남았는가(full/short/dropped)를 적는다(칩이 실제로 켜졌는지와 무관한 계산 — 화면 요소 아님).
        // (위의 worst_mode·worst_timer 는 R2c 의 만들어 낸 조합 "알 수 없음 + 100% + ② 999분" 이라 칩이 없어도 넘친다 — 기록만)
        let worst_chip = crate::claude_ui::model::worst_chip();
        let d7_view = BarView { level: GaugeLevel::Danger, ..worst_view.clone() };
        let d7_mode = crate::modes_ui::model::BarMode {
            text: crate::modes_ui::model::elapsed_text_bar(&crate::modes_ui::model::optimize_close_title(), 59),
            attention: Some(String::new()),
        };
        let (c_segs, worst_c) = measure_c(&d7_view, Some(&d7_mode), Some(&worst_timer), Some(&worst_chip));
        let worst_c_kept = worst_c
            .items
            .iter()
            .find_map(|(i, _, _)| c_segs.get(*i).filter(|s| s.claude && s.font == layout::FontRole::Main))
            .map_or("dropped", |s| if s.text == worst_chip.text { "full" } else { "short" });
        let worst_c_core = worst_c.items.iter().filter(|(i, _, _)| c_segs.get(*i).is_some_and(|s| s.drop_rank == 0)).count()
            == c_segs.iter().filter(|s| s.drop_rank == 0).count();
        // R7-S1: D-7 최악 폭 + "다음 일정 60분" + 곡 제목 칩(14자 + 기호) → 곡·일정 칩이 먼저 빠지고 메모리·모드는 온전한가
        let r7_extras = layout::Extras {
            agenda: Some(crate::agenda_ui::chip_text(pcdeck_core::agenda::CHIP_WITHIN_MIN)),
            song: Some(format!("{} {}", crate::media_ui::CHIP_MARK, "가".repeat(crate::media_ui::CHIP_MAX_CHARS))), // text-exempt: 가장 넓은 글자로 재는 최악 폭 값(화면 글자 아님)
        };
        let r7_segs = layout::with_extras(
            layout::segments_full(&d7_view, &b.drive, b.disk_level, false, Some(&d7_mode), Some(&worst_timer), Some((&worst_chip, false))),
            &r7_extras,
        );
        let (r7_got, worst_r7) = b.arrange_with(r7_segs, |s| win::text_width(dc.0, fonts.for_role(s.font), &s.text));
        let r7_core = worst_r7.items.iter().filter(|(i, _, _)| r7_got.get(*i).is_some_and(|s| s.drop_rank == 0)).count()
            == r7_got.iter().filter(|s| s.drop_rank == 0).count();
        let pad = g.metric().px(layout::PAD_DIP);
        let line = format!(
            "bar-verify stage={stage} dpi={} expected_rect={} got_rect={} rect_ok={rect_ok} rgn_type={kind} rgn_box={} \
             expected_box={} region_ok={region_ok} text_w={} worst_text_w={} avail_w={} text_fits={} worst_fits={} \
             worst_dropped={} worst_mode_w={} worst_mode_fits={} worst_mode_dropped={} worst_timer_w={} worst_timer_fits={} \
             worst_timer_dropped={} worst_timer_kept={} worst_timer_nomode_w={} worst_timer_nomode_fits={} worst_timer_nomode_dropped={} \
             worst_claude_w={} worst_claude_fits={} worst_claude_dropped={} worst_claude_kept={worst_c_kept} \
             worst_claude_core_kept={worst_c_core} worst_r7_w={} worst_r7_fits={} worst_r7_dropped={} worst_r7_core_kept={r7_core} claude_chip={} extras_agenda={} extras_song={} window_dpi={} shape={} monitor={} fell_back={} appbar={} \
             h_dip={}",
            g.dpi,
            win::rect_str(&g.rect),
            win::rect_str(&got),
            win::rect_str(&rbox),
            win::rect_str(&g.expected_region_box()),
            now.content_w,
            worst.content_w,
            g.width() - 2 * pad,
            now.fits,
            worst.fits && worst.dropped == 0,
            worst.dropped,
            worst_m.content_w,
            worst_m.fits,
            worst_m.dropped,
            worst_t.content_w,
            worst_t.fits,
            worst_t.dropped,
            worst_t_kept,
            worst_t_nomode.content_w,
            worst_t_nomode.fits,
            worst_t_nomode.dropped,
            worst_c.content_w,
            worst_c.fits,
            worst_c.dropped,
            worst_r7.content_w,
            worst_r7.fits,
            worst_r7.dropped,
            b.claude.is_some(),
            b.extras.agenda.is_some(),
            b.extras.song.is_some(),
            unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(b.hwnd) },
            g.shape.as_str(),
            b.placed.device,
            b.placed.fell_back,
            appbar::is_registered(b.hwnd),
            g.h_dip
        );
        b.last_verify = line.clone();
        Some((line, rect_ok && region_ok))
    })
    .flatten();
    match r {
        Some((line, ok)) => {
            app::log(&line);
            ok
        }
        None => false,
    }
}

fn on_settle(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_SETTLE);
    }
    let ok = verify("settle");
    if !ok {
        let retry = app::with(|a| {
            let b = a.bar.as_mut()?;
            if b.settle_retries >= SETTLE_RETRIES {
                return None;
            }
            b.settle_retries += 1;
            Some(b.geometry)
        })
        .flatten();
        if let Some(g) = retry {
            app::log("bar-settle-mismatch -> re-applying");
            apply_geometry(hwnd, &g);
            invalidate(hwnd);
            unsafe {
                SetTimer(Some(hwnd), TIMER_SETTLE, SETTLE_MS, None);
            }
            return;
        }
    }
    self_check("after_layout");
}

/// 자기 검사 (F-01.9): 보이는 알약 가장자리 바깥 1px 지점에서 `WindowFromPoint` 가 막대 자신이면 실패.
pub fn self_check(reason: &str) {
    let Some(Some((hwnd, g))) = app::with(|a| a.bar.as_ref().map(|b| (b.hwnd, b.geometry))) else { return };
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        app::with(|a| {
            if let Some(b) = a.bar.as_mut() {
                b.selfcheck_pending = true;
            }
        });
        app::log(&format!("self-check deferred reason={reason} (bar not visible)"));
        return;
    }
    let mut results = Vec::new();
    let mut skipped = Vec::new();
    for p in layout::probe_points(&g) {
        if p.needs_monitor && unsafe { MonitorFromPoint(p.pt, MONITOR_DEFAULTTONULL) }.is_invalid() {
            skipped.push(p.name);
            continue;
        }
        let hit = unsafe { WindowFromPoint(p.pt) } == hwnd;
        results.push((p, hit));
    }
    let verdict = layout::judge(&results);
    let detail: Vec<String> =
        results.iter().map(|(p, hit)| format!("{}@{},{}={}", p.name, p.pt.x, p.pt.y, if *hit { "self" } else { "other" })).collect();
    app::log(&format!(
        "self-check reason={reason} verdict={verdict:?} probes={} skipped={skipped:?} [{}]",
        results.len(),
        detail.join(" ")
    ));
    let failed = matches!(verdict, SelfCheck::Fail(_));
    app::with(|a| {
        // 03 §4.5: monitor_index = 지금 모니터의 목록 번호, bar_shape = 실제 모양(pill/strip) — R7 S6
        let (index, shape) = a.bar.as_ref().map(|b| (b.placed.index as i64, b.geometry.shape.as_str())).unwrap_or((0, "pill"));
        if let Some(b) = a.bar.as_mut() {
            b.selfcheck_pending = false;
            b.last_check = Some(verdict.clone());
        }
        if failed {
            a.hide.hit_test_failed = true;
            let rec = EventRecord::new(EventKind::HitTestFailed, Level::Error, Actor::System, pcdeck_core::now_ms())
                .detail("monitor_index", index)
                .detail("bar_shape", shape);
            a.write_event(&rec);
            if let Some(t) = a.tray.as_mut() {
                let ok = t.warn(
                    ui_text::text("native.bar.hidden_title"),
                    &ui_text::format("native.bar.hidden_body", &[("retry", ui_text::text("native.tray.retry_short"))]),
                );
                app::log(&format!("tray-warning shown={ok}"));
            }
        }
    });
    if failed {
        app::apply_visibility(); // 숨긴 뒤 띠면 등록을 푼다(sync_appbar — 빈 띠 자리를 남기지 않게)
    }
}

pub fn show(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

pub fn hide(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

pub fn invalidate(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

pub fn set_text_and_redraw(hwnd: HWND, text: &str) {
    set_window_text(hwnd, text);
    invalidate(hwnd);
}

/// 창 텍스트(접근성 이름)만 바꾼다 — 다시 그리기는 부르는 쪽이 필요한 곳만(덱 CPU 값, R7-S1). 앱 상태를 빌리지 않은 채로 부른다.
pub fn set_window_text(hwnd: HWND, text: &str) {
    let w = win::wide(text);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(w.as_ptr()));
    }
}

pub fn window_text(hwnd: HWND) -> String {
    let n = unsafe { GetWindowTextLengthW(hwnd) }.max(0) as usize;
    let mut buf = vec![0u16; n + 1];
    let got = unsafe { GetWindowTextW(hwnd, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..got.min(n)])
}

/// 끊김 표시 반응: 점 한 번 깜빡임 (소리·글자 없음, F-01.8).
pub fn flash() {
    let Some(Some(hwnd)) = app::with(|a| {
        a.bar.as_mut().map(|b| {
            b.flash = true;
            b.hwnd
        })
    }) else {
        return;
    };
    invalidate(hwnd);
    unsafe {
        SetTimer(Some(hwnd), TIMER_FLASH, FLASH_MS, None);
    }
}

/// 시험: `WM_DPICHANGED` 를 그 DPI 로 주입한다 (실제 배율 변경 없이 S-8b 경로 재현).
pub fn inject_dpi(dpi: u32) {
    let Some(Some(hwnd)) = app::with(|a| a.bar.as_ref().map(|b| b.hwnd)) else { return };
    let Some((mrect, _)) = win::monitor_info(win::primary_monitor()) else { return };
    let mut suggested = layout::geometry(dpi, mrect, is_wide()).rect;
    app::log(&format!("inject WM_DPICHANGED dpi={dpi}"));
    unsafe {
        SendMessageW(hwnd, WM_DPICHANGED, Some(WPARAM((dpi | (dpi << 16)) as usize)), Some(LPARAM(&mut suggested as *mut RECT as isize)));
    }
}

/// 시험: 셸이 보내는 `ABN_FULLSCREENAPP` 을 막대 창에 게시한다(R7 S6 — 알림 처리 길만 확인. 실제 알림은 진짜 전체 화면 창으로 따로 본다).
/// 띠로 등록돼 있지 않으면 하지 않는다.
pub fn inject_abn_fullscreen(opening: bool) -> bool {
    let Some(Some(hwnd)) = app::with(|a| a.bar.as_ref().map(|b| b.hwnd)) else { return false };
    if !appbar::is_registered(hwnd) {
        return false;
    }
    app::log(&format!("inject ABN_FULLSCREENAPP opening={opening}"));
    unsafe { PostMessageW(Some(hwnd), appbar::WM_APP_APPBAR, WPARAM(ABN_FULLSCREENAPP as usize), LPARAM(isize::from(opening))) }.is_ok()
}

/// 시험: 모니터 변경(`WM_DISPLAYCHANGE`) 주입.
pub fn inject_display_change() {
    let Some(Some(hwnd)) = app::with(|a| a.bar.as_ref().map(|b| b.hwnd)) else { return };
    app::log("inject WM_DISPLAYCHANGE");
    unsafe {
        SendMessageW(hwnd, WM_DISPLAYCHANGE, Some(WPARAM(32)), Some(LPARAM(0)));
    }
}

/// 띠·모니터를 다시 맞춘다 (R7 S6) — 보이기 상태가 바뀐 뒤([`app::apply_visibility`] 끝). 띠인데 등록 여부가 지금 있어야 할
/// 상태(숨김·자기 검사 실패·종료 중이면 풀림, 아니면 등록)와 다르면 다시 배치한다. 알약이면 아무것도 하지 않는다.
pub fn sync_appbar(reason: &str) {
    let Some(Some((hwnd, want))) = app::with(|a| {
        let b = a.bar.as_ref()?;
        (b.geometry.shape == BarShape::Strip || appbar::is_registered(b.hwnd))
            .then(|| (b.hwnd, a.settings.bar_shape == BarShape::Strip && !appbar_suspended(a) && !b.appbar_failed))
    }) else {
        return;
    };
    if want != appbar::is_registered(hwnd) {
        relayout(None, reason);
    }
}

/// 종료 직전 (`quit`·`WM_ENDSESSION`): AppBar 등록을 푼다 — 창을 부수기 전에(문서 "should always send ABM_REMOVE before destroying").
pub fn release_appbar(reason: &str) {
    if appbar::remove() {
        app::log(&format!("appbar ABM_REMOVE reason={reason}"));
    }
}

/// `TaskbarCreated`(탐색기 다시 시작): 셸의 AppBar 목록이 새로 시작되므로 우리 등록 표시를 버리고(ABM_REMOVE 를 보내지 않음 — 새 셸은
/// 이 창을 모른다), 띠면 다시 배치(= ABM_NEW 부터)한다. 실기 미실행(탐색기를 끄지 않는다).
pub fn on_taskbar_created() {
    if appbar::forget() {
        app::log("appbar taskbar-created -> registering again");
        relayout(None, "taskbar_created");
    }
}

/// 막대가 놓인 모니터 (핸들, 모니터 사각형, 작업 영역) — 덱 자리·전체 화면 판정(R7 S6). 막대가 없으면 주 모니터.
pub fn monitor_now() -> Option<(HMONITOR, RECT, RECT)> {
    let rect = app::with(|a| a.bar.as_ref().map(|b| b.geometry.bar_rect())).flatten();
    monitor_of(rect)
}

/// [`monitor_now`] 과 같되 막대 사각형을 받는다 — 이미 `app::with` 안에서 막대 상태를 빌린 곳(카드 자리 계산)이 다시 빌리지 않게.
pub fn monitor_of(bar_rect: Option<RECT>) -> Option<(HMONITOR, RECT, RECT)> {
    let h = match bar_rect {
        Some(r) => unsafe { MonitorFromRect(&r, MONITOR_DEFAULTTOPRIMARY) },
        None => win::primary_monitor(),
    };
    win::monitor_info(h).map(|(m, w)| (h, m, w))
}

/// 전체 화면 판정에 `ABN_FULLSCREENAPP` 을 더한다 (1초 판정마다 — `app::visibility::check_fullscreen`). 반환 = 숨길까.
/// 알림 상태를 푸는 길(래치 탈출구): 끝남 알림(FALSE) · 다시 등록·배치([`relayout`]) · 트레이 "막대 보이기"([`clear_abn`]) ·
/// 같은 모니터의 전경 창이 전체 화면이 아닌 채 3번(3초) 이어짐([`crate::fullscreen::abn_step`]).
pub fn abn_step(probe_hide: bool, reason: &str) -> bool {
    let r = app::with(|a| {
        let b = a.bar.as_mut()?;
        let step = crate::fullscreen::abn_step(b.abn_fullscreen, b.abn_clear_streak, probe_hide, reason);
        if b.abn_fullscreen && !step.abn {
            app::log(&format!("appbar-fullscreen-cleared reason=not_fullscreen_foreground streak={}", step.streak));
        }
        b.abn_fullscreen = step.abn;
        b.abn_clear_streak = step.streak;
        Some(step.hide)
    })
    .flatten();
    r.unwrap_or(probe_hide)
}

/// 트레이 "막대 보이기"·단축키 — 전체 화면 알림 상태를 버린다(사용자가 보이라고 했으므로).
pub fn clear_abn(reason: &str) {
    app::with(|a| {
        if let Some(b) = a.bar.as_mut().filter(|b| b.abn_fullscreen) {
            b.abn_fullscreen = false;
            b.abn_clear_streak = 0;
            app::log(&format!("appbar-fullscreen-cleared reason={reason}"));
        }
    });
}

/// AppBar 알림 (`appbar::WM_APP_APPBAR`, wParam = 알림 종류). 상태를 빌릴 수 없으면 다시 게시한다(규칙 2).
fn on_appbar_notify(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) {
    match wparam.0 as u32 {
        ABN_POSCHANGED => {
            // 이 알림 처리 안에서 바로 탐색기를 다시 부르지 않고 게시해 둔다(여러 번 오면 하나로)
            if !APPBAR_POS_PENDING.swap(true, Ordering::SeqCst) {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_APP_APPBAR_POS, WPARAM(0), LPARAM(0));
                }
            }
        }
        ABN_FULLSCREENAPP => {
            let opening = lparam.0 != 0;
            let done = app::with(|a| {
                if let Some(b) = a.bar.as_mut() {
                    b.abn_fullscreen = opening;
                    b.abn_clear_streak = 0;
                }
            });
            if done.is_none() {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), appbar::WM_APP_APPBAR, wparam, lparam);
                }
                return;
            }
            app::log(&format!("appbar ABN_FULLSCREENAPP opening={opening}"));
            app::perform(Action::FullscreenCheck);
        }
        other => app::log(&format!("appbar notify={other} lparam={}", lparam.0)),
    }
}

/// `ABN_POSCHANGED` 뒤(게시된 것): 승인 자리를 다시 묻고, 지금과 같으면 아무것도 하지 않는다 — `ABM_SETPOS` 를 보내면 그것이 다시
/// 모든 AppBar 에 `ABN_POSCHANGED` 를 보내므로(문서) 바뀐 경우에만 [`relayout`](QUERYPOS → SETPOS → 옮기기).
fn on_appbar_pos(hwnd: HWND) {
    APPBAR_POS_PENDING.store(false, Ordering::SeqCst);
    if !appbar::is_registered(hwnd) {
        return;
    }
    let Some(Some((g, mon))) = app::with(|a| a.bar.as_ref().map(|b| (b.geometry, b.placed.rect))) else {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_APPBAR_POS, WPARAM(0), LPARAM(0));
        }
        return;
    };
    let asked = appbar::query(hwnd, layout::strip_band(g.dpi, g.h_dip, mon), layout::strip_height(g.dpi, g.h_dip));
    if asked == g.rect {
        app::log(&format!("appbar ABN_POSCHANGED unchanged rect={}", win::rect_str(&asked)));
        return;
    }
    app::log(&format!("appbar ABN_POSCHANGED moved {} → {}", win::rect_str(&g.rect), win::rect_str(&asked)));
    if !relayout(None, "appbar_poschanged") {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_APPBAR_POS, WPARAM(0), LPARAM(0));
        }
    }
}

/// 띠 조각의 화면 가로 범위 (시험 기록 — 글자 없이 묶음·번호만: 곡 제목을 남기지 않는다).
fn spans(b: &BarState) -> String {
    let Some(fonts) = b.fonts.as_ref() else { return String::new() };
    let dc = win::ScreenDc::new();
    let (segs, placed) = b.arrange_with(b.segments(false), |s| win::text_width(dc.0, fonts.for_role(s.font), &s.text));
    let x0 = b.geometry.rect.left;
    placed
        .items
        .iter()
        .map(|(i, x, w)| {
            let g = segs.get(*i).map_or('?', |s| match s.group {
                layout::Group::Left => 'L',
                layout::Group::Centre => 'C',
                layout::Group::Right => 'R',
            });
            format!("{g}{i}:{}-{}", x0 + x, x0 + x + w)
        })
        .collect::<Vec<_>>()
        .join(",")
}

pub fn describe(b: &BarState) -> String {
    let (kind, rbox) = win::region_box(b.hwnd);
    let aff = win::affinity_readback(b.hwnd);
    format!(
        "dump bar hwnd=0x{:x} visible={} rect={} expected={} rgn_type={kind} rgn_box={} expected_box={} {} \
         dpi_state={} window_dpi={} awareness={} affinity_readback={} shape={} anchor={} monitor={} monitor_index={} monitor_wanted={} \
         fell_back={} appbar_registered={} appbar_failed={} abn_fullscreen={} spans=[{}] view={:?} mode={:?} timer={:?} claude={:?} claude_flash={} \
         claude_span={:?} agenda_chip={:?} song_chip_chars={:?} extras_drawn={:?} wintext={:?} selfcheck={:?} redraws={} h_dip={} pressing={}",
        win::raw(b.hwnd),
        unsafe { IsWindowVisible(b.hwnd) }.as_bool(),
        win::rect_str(&win::window_rect(b.hwnd)),
        win::rect_str(&b.geometry.rect),
        win::rect_str(&rbox),
        win::rect_str(&b.geometry.expected_region_box()),
        win::describe_styles(b.hwnd),
        b.geometry.dpi,
        unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(b.hwnd) },
        win::awareness(b.hwnd),
        aff.map(|v| format!("0x{v:x}")).unwrap_or_else(|| "unreadable".into()),
        b.geometry.shape.as_str(),
        win::rect_str(&b.geometry.pill_rect()).replace(' ', "_"),
        b.placed.device,
        b.placed.index,
        b.placed.wanted,
        b.placed.fell_back,
        appbar::is_registered(b.hwnd),
        b.appbar_failed,
        b.abn_fullscreen,
        spans(b),
        b.view,
        b.mode,
        b.timer,
        b.claude.as_ref().map(|c| (c.text.as_str(), c.tone, c.counts)),
        b.claude_flash,
        claude_span(b),
        b.extras.agenda,
        b.extras.song.as_ref().map(|s| s.chars().count()),
        extras_drawn(b),
        window_text(b.hwnd),
        b.last_check,
        b.redraws,
        b.geometry.h_dip,
        b.press.is_some()
    )
}

/// 지금 배치에서 R7 칩이 실제로 그려졌는가 (다음 일정, 곡 제목) — 자리가 모자라 빠졌으면 false (시험 기록용).
pub fn extras_drawn(b: &BarState) -> (bool, bool) {
    let Some(fonts) = b.fonts.as_ref() else { return (false, false) };
    let dc = win::ScreenDc::new();
    let (segs, placed) = b.arrange_with(b.segments(false), |s| win::text_width(dc.0, fonts.for_role(s.font), &s.text));
    let kept = |rank: u8| placed.items.iter().any(|(i, _, _)| segs.get(*i).is_some_and(|s| s.drop_rank == rank));
    (kept(layout::DROP_AGENDA), kept(layout::DROP_SONG))
}

/// 지금 배치에서 ③ Claude 칩의 가로 범위(창 좌표). 칩이 없거나 빠졌으면 None. 그리기와 같은 [`layout::arrange`].
pub fn claude_span(b: &BarState) -> Option<(i32, i32)> {
    b.claude.as_ref()?;
    let fonts = b.fonts.as_ref()?;
    let dc = win::ScreenDc::new();
    let (segs, placed) = b.arrange_with(b.segments(false), |s| win::text_width(dc.0, fonts.for_role(s.font), &s.text));
    layout::claude_span(&segs, &placed)
}

/// 칩 둘레 여유(DIP) — 글자와 점 사이·바깥 반 칸까지 칩으로 본다.
const CHIP_HIT_SLACK_DIP: f64 = 3.0;

/// 막대 왼쪽 클릭이 ③ Claude 칩 위인가 (창 좌표 x).
fn claude_chip_hit(x: i32) -> bool {
    app::with(|a| {
        let b = a.bar.as_ref()?;
        let (l, r) = claude_span(b)?;
        let slack = b.geometry.metric().px(CHIP_HIT_SLACK_DIP);
        Some(x >= l - slack && x < r + slack)
    })
    .flatten()
    .unwrap_or(false)
}

/// ③ 칩 3초 강조 시작 (F-04.8). 이미 강조 중이면 3초를 다시 센다.
pub fn claude_flash() {
    let Some(Some(hwnd)) = app::with(|a| {
        a.bar.as_mut().filter(|b| b.claude.is_some()).map(|b| {
            b.claude_flash = true;
            b.hwnd
        })
    }) else {
        return;
    };
    app::log("claude-chip-flash on");
    invalidate(hwnd);
    unsafe {
        SetTimer(Some(hwnd), TIMER_CLAUDE_FLASH, CLAUDE_FLASH_MS, None);
    }
}

/// 시험: 칩 가운데에 왼쪽 버튼 누름·놓음을 게시한다(사람이 누를 때와 같은 창 프로시저 경로 — R-047 부터 클릭은 놓을 때 실행). 칩이 없으면 false.
pub fn post_chip_click() -> bool {
    let Some(Some((hwnd, x, y))) = app::with(|a| {
        let b = a.bar.as_ref()?;
        let (l, r) = claude_span(b)?;
        Some((b.hwnd, (l + r) / 2, b.geometry.pill_h / 2))
    }) else {
        return false;
    };
    app::log(&format!("claude-chip-click-posted x={x} y={y}"));
    let lp = ((y as u32 & 0xffff) << 16) | (x as u32 & 0xffff);
    let down = unsafe { PostMessageW(Some(hwnd), WM_LBUTTONDOWN, WPARAM(0), LPARAM(lp as isize)) }.is_ok();
    down && unsafe { PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), LPARAM(lp as isize)) }.is_ok()
}

fn log_click(hwnd: HWND, button: &str, lparam: LPARAM) {
    let mut p = POINT { x: (lparam.0 & 0xffff) as i16 as i32, y: ((lparam.0 >> 16) & 0xffff) as i16 as i32 };
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut p);
    }
    app::click_log(&format!("button={button} x={} y={}", p.x, p.y));
}

fn on_mouse_move(hwnd: HWND) {
    let step = app::with(|a| {
        let panel_open = a.panel.is_some();
        let b = a.bar.as_mut()?;
        // 누르는 동안(R-047 끌기)은 머무르기 타이머를 걸지 않는다 — 떠남 알림 불변식은 그대로(hover 머리말)
        let pressing = b.press.is_some();
        let s = hover::on_move(b.tracking, panel_open || pressing);
        b.tracking = s.tracking;
        Some((s, pressing))
    })
    .flatten();
    let Some((step, pressing)) = step else { return };
    if pressing {
        sizing::drag_move(hwnd);
    }
    if step.arm_leave {
        let mut t = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        unsafe {
            let _ = TrackMouseEvent(&mut t);
        }
    }
    if step.start_timer {
        unsafe {
            SetTimer(Some(hwnd), TIMER_HOVER, crate::panel::model::HOVER_OPEN_MS, None);
        }
    }
}

fn on_hover_timer(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_HOVER);
    }
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_err() {
        return;
    }
    // 띠는 띠 전체에서 머무르면 연다(R7 S6 — 알약은 bar_rect = 알약)
    let inside = app::with(|a| {
        a.bar.as_ref().is_some_and(|b| b.press.is_none() && win::rect_contains(&b.geometry.bar_rect(), pt)) && a.panel.is_none()
    });
    if inside == Some(true) {
        app::perform(Action::OpenPanel);
    }
}

unsafe extern "system" fn bar_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint::paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        // 눌러도 활성화하지 않는다 (WS_EX_NOACTIVATE 는 전경, 이것은 클릭 활성화를 막는다)
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN => {
            log_click(hwnd, "0", lparam);
            // R-047: 누름만 기록 — 끌지 않고 놓으면(WM_LBUTTONUP) 클릭 동작(Claude 칩 / 패널 열기·닫기)
            sizing::begin_press(hwnd, lparam);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            sizing::finish_press(hwnd, "button_up");
            LRESULT(0)
        }
        WM_SETCURSOR => {
            // 가장자리 위에서만 크기 조정 커서 (모듈 머리말 ⑤ — lParam 아래 낱말 = 적중 결과)
            if (lparam.0 & 0xffff) as u32 == HTCLIENT && sizing::on_set_cursor(hwnd) {
                return LRESULT(1);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CAPTURECHANGED => {
            // 누름 상태가 남은 채 캡처를 잃음 = 다른 창이 가져감 → 취소(우리가 놓을 때는 누름 상태를 먼저 비운다 — 머리말 ②)
            if sizing::pressing() {
                sizing::cancel_press(hwnd, "capture_lost");
            }
            LRESULT(0)
        }
        WM_MBUTTONDOWN => {
            log_click(hwnd, "1", lparam);
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            log_click(hwnd, "2", lparam);
            if sizing::pressing() {
                sizing::cancel_press(hwnd, "right_button");
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            on_mouse_move(hwnd);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            app::with(|a| {
                if let Some(b) = a.bar.as_mut() {
                    b.tracking = hover::on_leave();
                }
            });
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_HOVER);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            match wparam.0 {
                TIMER_HOVER => on_hover_timer(hwnd),
                TIMER_FLASH => {
                    unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_FLASH);
                    }
                    app::with(|a| {
                        if let Some(b) = a.bar.as_mut() {
                            b.flash = false;
                        }
                    });
                    invalidate(hwnd);
                }
                TIMER_SETTLE => on_settle(hwnd),
                TIMER_DRAG => sizing::drag_poll(hwnd),
                TIMER_CLAUDE_FLASH => {
                    unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_CLAUDE_FLASH);
                    }
                    app::with(|a| {
                        if let Some(b) = a.bar.as_mut() {
                            b.claude_flash = false;
                        }
                    });
                    app::log("claude-chip-flash off");
                    invalidate(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_GETDPISCALEDSIZE => {
            // 새 DPI 에서의 우리 크기를 알려 준다 → 시스템이 제안하는 사각형이 처음부터 맞다. 띠는 폭 = 지금 모니터 폭(R7 S6).
            // R-047: 크기 설정(폭·높이)을 새 DPI 로 — 모니터 폭 깎기는 배치(WM_DPICHANGED → relayout)가 다시 한다
            let dpi = (wparam.0 & 0xffff) as u32;
            let now = app::with(|a| a.bar.as_ref().map(|b| (b.geometry.shape, b.geometry.width(), a.settings.bar_size.clamped()))).flatten();
            let size = match now {
                Some((BarShape::Strip, w, s)) => SIZE { cx: w, cy: layout::strip_height(dpi, s.height_dip) },
                Some((BarShape::Pill, _, s)) => {
                    let min = sizing::min_width_for(layout::Metric::new(dpi, s.height_dip));
                    let g = layout::pill_geometry(dpi, RECT::default(), s, min, is_wide());
                    SIZE { cx: g.width(), cy: g.height() }
                }
                None => {
                    let g = layout::geometry(dpi, RECT::default(), is_wide());
                    SIZE { cx: g.width(), cy: g.height() }
                }
            };
            if lparam.0 != 0 {
                unsafe {
                    *(lparam.0 as *mut SIZE) = size;
                }
            }
            LRESULT(1)
        }
        // R7 S6 AppBar: 알림(wParam = ABN_*) · ABN_POSCHANGED 뒤 게시한 다시 묻기 · 문서가 요구하는 ACTIVATE/WINDOWPOSCHANGED 전달
        appbar::WM_APP_APPBAR => {
            on_appbar_notify(hwnd, wparam, lparam);
            LRESULT(0)
        }
        WM_APP_APPBAR_POS => {
            on_appbar_pos(hwnd);
            LRESULT(0)
        }
        WM_ACTIVATE => {
            appbar::on_activate(hwnd);
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_WINDOWPOSCHANGED => {
            appbar::on_window_pos_changed(hwnd);
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_DPICHANGED => {
            let dpi = (wparam.0 & 0xffff) as u32;
            if !relayout(Some(dpi), "dpi_changed") {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_APP_RELAYOUT, WPARAM(dpi as usize), LPARAM(0));
                }
            }
            LRESULT(0)
        }
        WM_APP_RELAYOUT => {
            let dpi = (wparam.0 != 0).then_some(wparam.0 as u32);
            if !relayout(dpi, "deferred") {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_APP_RELAYOUT, wparam, LPARAM(0));
                }
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            if !relayout(None, "display_change") {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_APP_RELAYOUT, WPARAM(0), LPARAM(0));
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            // 창을 부수기 전에 ABM_REMOVE (종료 경로가 먼저 불렀으면 아무것도 하지 않는다 — 한 번만)
            if appbar::is_registered(hwnd) {
                release_appbar("wm_destroy");
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests;
