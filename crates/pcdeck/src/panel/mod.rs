//! 덱 창 (F-01.3, 03 §2.2 — R7-S1 C안 Compact Deck) — 막대와 **별개의 창**, 열 때 만들고 닫을 때 파괴한다.
//!
//! - 막대처럼 `WS_POPUP` + `TOPMOST` + `TOOLWINDOW` + `NOACTIVATE`, 창 크기 = 보이는 크기, 둥근 영역(반지름 16 DIP). 창이 그리는
//!   것보다 크지 않다(오버레이 클릭 흡수 플레이북 — 덱 바깥 1~3 px 는 아래 창이 받는다).
//! - 버튼은 직접 그린다(표준 BUTTON 컨트롤은 누르면 입력 초점을 가져간다). `WM_MOUSEACTIVATE` →
//!   `MA_NOACTIVATE` 라 눌러도 다른 앱의 입력 초점이 그대로이고, 클릭 메시지는 그대로 온다.
//! - 닫기: 100 ms 마다 포인터가 막대·덱 밖인지 보고, 1.5초 이어지면 주 창에 닫기를 게시 → `DestroyWindow`.
//!   [고정]을 누르면 자동으로 닫지 않는다(막대를 다시 누르면 닫힘). 메모 입력 칸에 타자 중(덱이 전경 창)이어도 닫지 않는다.
//! - 메모 입력 칸만 시스템 EDIT 자식 창이고, 그 칸을 누를 때만 덱이 입력 초점을 받는다(`WM_MOUSEACTIVATE` → `MA_ACTIVATE` +
//!   `widgets_ui::note_edit::focus` — 근거는 그 파일 머리말). EDIT 색은 `WM_CTLCOLOREDIT` 로 입력 칸 색에 맞춘다.
//! - 그리기(R7-S0 확정 방식): 도형은 GDI+(`gfx`, 안티에일리어싱), 글자는 GDI. 32비트 DIB 뒤 버퍼에 그린 뒤 한 번에 옮긴다.
//!   타일마다 장면(`scene.rs`)을 쌓는다 — 갱신 영역과 겹치는 타일만(움직임 틱·초 틱은 작은 사각형만 무효화한다).
//! - 열림 움직임(R7-S0): Windows "애니메이션 효과" 가 켜져 있으면 창을 계층 창으로 만들어 480 ms 동안 불투명도를 올리고, 링은
//!   1100 ms 동안 차오르고(120 ms 씩 늦게, 타이머 링은 첫째 링과 같이), 추이 선은 1400 ms 동안 그려진다. 16 ms 타이머 하나가 몰고,
//!   1400 ms 가 지나면 **타이머를 멈추고 계층 창 표시를 지워** 보통 창으로 돌아간다. 설정이 꺼져 있으면 계층 창도 타이머도 없이 끝
//!   상태를 바로 그린다. 타이머가 멈추지 못해도 100 ms 닫기 감시가 끝을 강제한다(탈출구).
//!   **덱이 아래로 미끄러지는 움직임·타일별 시차 등장은 넣지 않았다**(S0 실측: 창을 옮기면 버튼 판정·카드 자리가 같이 흔들림).
//! - 살아 있는 값(R7-S1): 타이머 mm:ss·음악 진행 막대는 **진행 중일 때만** 1초 타이머([`TIMER_TICK`]), 이퀄라이저는 **재생 중이고
//!   애니메이션 효과가 켜져 있을 때만** 100 ms 타이머([`TIMER_EQ`]). 둘 다 그 조건이 끝나면([`sync_live`]) 멈추고, 덱을 닫으면 창과
//!   함께 사라진다. 아무것도 진행 중이 아니면 덱이 열려 있어도 타이머는 닫기 감시(100 ms, R1 부터) 하나뿐이다.

pub mod layout;
pub mod model;
mod scene;
mod systile;
mod tiles;
pub mod trend;

use crate::app::{self, Action, GlitchSource, UiError, WM_APP_CLOSE_PANEL};
use crate::gfx;
use crate::links::DashboardTab;
use crate::theme::{self, Color};
use crate::win::{self, Font};
use crate::widgets_ui::note_edit;
use model::{PanelButton, PanelContent, PanelLayout};
use scene::{PanelFonts, Scene};
use std::time::Instant;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection,
    CreateRoundRectRgn, CreateSolidBrush, DIB_RGB_COLORS, DeleteDC, DeleteObject, EndPaint, FillRect, HBITMAP, HBRUSH, HDC, HGDIOBJ,
    InvalidateRect, PAINTSTRUCT, RDW_ALLCHILDREN, RDW_INVALIDATE, RedrawWindow, SRCCOPY, SelectObject, SetBkColor, SetBkMode,
    SetTextColor, SetWindowRgn, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GWL_EXSTYLE, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, HWND_TOPMOST, IDC_ARROW,
    IsWindowVisible, KillTimer, LWA_ALPHA, LoadCursorW, MA_ACTIVATE, MA_NOACTIVATE, PostMessageW, RegisterClassW,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_PAINT, WM_TIMER,
    WNDCLASSW, WS_CLIPCHILDREN, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, w};

const PANEL_CLASS: PCWSTR = w!("pcdeck-panel");
const TIMER_POLL: usize = 20;
const POLL_MS: u32 = 100;
/// 열림 움직임 타이머 (R7-S0) — 움직임이 끝나면 멈춘다
const TIMER_ANIM: usize = 21;
const ANIM_FRAME_MS: u32 = 16;
/// 1초 타이머 — 타이머 mm:ss·음악 진행 막대 (진행 중일 때만, [`sync_live`])
pub const TIMER_TICK: usize = 22;
const TICK_MS: u32 = 1000;
/// 이퀄라이저 타이머 — 재생 중이고 애니메이션 효과가 켜져 있을 때만
pub const TIMER_EQ: usize = 23;
const EQ_MS: u32 = 100;
/// 움직임이 이만큼 넘게 안 끝나면(타이머가 멈춘 경우) 닫기 감시가 끝을 강제한다
const ANIM_STUCK_MS: u64 = model::ANIM_TOTAL_MS + 1000;
/// CPU 값(수집기 1분 표본)을 다시 읽는 간격 — 패널이 열려 있을 때만
const CPU_REFRESH_MS: u128 = 5000;

/// 열림 움직임·그리기 횟수 (시험 기록용 — events.log 는 시험 모드에서만 쓴다)
#[derive(Default)]
struct PaintStats {
    /// 움직임 타이머 틱 수
    ticks: u32,
    /// 움직임이 끝나기 전 그린 횟수
    anim_paints: u32,
    /// 전체 그린 횟수
    paints: u32,
    paint_us_sum: u128,
    paint_us_max: u128,
    /// 그중 도형·글자 장면 그리기에 든 시간
    sys_us_sum: u128,
    /// 덱 일부만 다시 그린 횟수(움직임·초 틱)
    tile_only_paints: u32,
    /// 처음 그리기 (GDI+ 첫 사용 비용 포함)
    first_paint_us: Option<(u128, u128)>,
    anim_done: bool,
    /// 1초 틱·이퀄라이저 틱 수
    live_ticks: u32,
    eq_ticks: u32,
}

pub struct PanelState {
    pub hwnd: HWND,
    pub dpi: u32,
    pub layout: PanelLayout,
    fonts: PanelFonts,
    pub content: PanelContent,
    pub pinned: bool,
    outside_since: Option<u128>,
    opened: Instant,
    /// R7-S0: 이 창의 GDI+ 세션 (상태와 함께 사라질 때 `GdiplusShutdown`). 시작 실패면 None — 도형 없이 글자만 그린다.
    gdip: Option<gfx::Session>,
    /// 열림 움직임을 하는가 (= `create` 가 계층 창으로 만들었는가 — Windows "애니메이션 효과" 설정)
    motion: bool,
    stats: PaintStats,
    /// 시스템 CPU % (수집기 1분 표본 — 없거나 낡았으면 None = "—")
    pub cpu: Option<u32>,
    cpu_read: Option<Instant>,
    /// 지금 걸어 둔 1초·이퀄라이저 타이머
    live_tick: bool,
    live_eq: bool,
}

impl PanelState {
    pub fn new(hwnd: HWND, layout: PanelLayout, content: PanelContent) -> PanelState {
        let dpi = layout.dpi;
        let motion = is_layered(hwnd);
        let t0 = Instant::now();
        let gdip = gfx::Session::start();
        app::log(&format!(
            "panel-gdiplus start={} us={} motion={motion}",
            match &gdip {
                Ok(_) => "ok".to_owned(),
                Err(code) => format!("err({code})"),
            },
            t0.elapsed().as_micros()
        ));
        log_layout(&layout);
        PanelState {
            hwnd,
            dpi,
            layout,
            fonts: PanelFonts::new(dpi),
            content,
            pinned: false,
            outside_since: None,
            opened: Instant::now(),
            gdip: gdip.ok(),
            motion,
            stats: PaintStats::default(),
            cpu: None,
            cpu_read: None,
            live_tick: false,
            live_eq: false,
        }
    }

    /// 메모 입력 칸 글꼴 (덱 본문 글꼴 — 덱 상태가 소유)
    pub fn note_font(&self) -> &Font {
        &self.fonts.main
    }

    /// 수집기의 마지막 CPU 표본을 다시 읽는다(읽기 전용). 반환: 값이 바뀌었는가.
    fn refresh_cpu(&mut self, db: &pcdeck_core::db::Database) -> bool {
        let v = pcdeck_core::peers::local::latest_system_cpu(db, pcdeck_core::now_ms());
        let changed = v != self.cpu || self.cpu_read.is_none();
        if changed {
            app::log(&format!("panel-sys cpu={v:?} trend_points={}", trend::snapshot().len()));
        }
        self.cpu_read = Some(Instant::now());
        self.cpu = v;
        changed
    }

    fn elapsed_ms(&self) -> u64 {
        u64::try_from(self.opened.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// 지금 필요한 살아 있는 타이머 (1초 틱, 이퀄라이저).
    fn live_needs(&self) -> (bool, bool) {
        let ring_running = self.content.widgets.ring.is_some_and(|r| !r.paused());
        let m = &self.content.music;
        let progress = m.playing() && m.duration_ms.is_some() && m.position_ms.is_some();
        (ring_running || progress, m.playing() && gfx::motion_enabled())
    }

    /// 1초 틱마다 다시 그릴 곳 (타이머 링·mm:ss, 음악 진행 줄)
    fn tick_rects(&self) -> [RECT; 3] {
        let t = &self.layout.timer;
        [t.ring, t.clock, self.layout.music.progress]
    }

    /// 움직임 틱마다 다시 그릴 곳 (시스템 타일, 타이머 링)
    fn anim_rects(&self) -> [RECT; 2] {
        [self.layout.sys.tile, self.layout.timer.ring]
    }
}

fn log_layout(l: &PanelLayout) {
    let s = &l.sys;
    app::log(&format!(
        "panel-sys-layout dpi={} w={} h={} cols={} tile={} ring0={} ring1={} ring2={} spark={}",
        l.dpi,
        l.w,
        l.h,
        l.cols,
        win::rect_str(&s.tile),
        win::rect_str(&s.rings[0]),
        win::rect_str(&s.rings[1]),
        win::rect_str(&s.rings[2]),
        win::rect_str(&s.spark)
    ));
    let mut tiles = vec![
        ("sys", s.tile),
        ("agenda", l.agenda.tile),
        ("music", l.music.tile),
        ("timer", l.timer.tile),
        ("modes", l.modes_tile),
        ("programs", l.programs_tile),
        ("memo", l.memo_tile),
        ("footer", l.footer),
    ];
    if let Some(c) = &l.claude {
        tiles.push(("claude", c.tile));
    }
    let list: Vec<String> = tiles.iter().map(|(n, r)| format!("{n}={}", win::rect_str(r))).collect();
    // `agenda_open` = 오늘 일정 [Google 캘린더 열기] 단추 자리(덱 창 좌표 — 실제 마우스 시험이 누를 곳, R-023)
    app::log(&format!("panel-deck-layout dpi={} {} agenda_open={}", l.dpi, list.join(" "), win::rect_str(&l.agenda.open)));
}

impl Drop for PanelState {
    fn drop(&mut self) {
        // 창은 이미 파괴됐다(`close_panel`) — 타이머도 창과 함께 사라졌다. GDI+ 객체는 그리는 동안만 살아 있으므로 남은 것이 없다.
        app::log(&format!(
            "panel-paint-stats {} anim_done={} gdiplus_shutdown={}",
            self.stats.summary(),
            self.stats.anim_done,
            self.gdip.is_some()
        ));
    }
}

impl PaintStats {
    fn summary(&self) -> String {
        let n = u128::from(self.paints.max(1));
        let (fp, fs) = self.first_paint_us.unwrap_or((0, 0));
        format!(
            "paints={} anim_paints={} tile_only_paints={} ticks={} live_ticks={} eq_ticks={} paint_us_avg={} paint_us_max={} sys_us_avg={} first_paint_us={fp} first_sys_us={fs}",
            self.paints,
            self.anim_paints,
            self.tile_only_paints,
            self.ticks,
            self.live_ticks,
            self.eq_ticks,
            self.paint_us_sum / n,
            self.paint_us_max,
            self.sys_us_sum / n
        )
    }
}

fn is_layered(hwnd: HWND) -> bool {
    win::style_bits(hwnd).1 & WS_EX_LAYERED.0 != 0
}

/// 계층 창 불투명도 (0~1). 0 이면 클릭이 아래 창으로 지나가므로(계층 창 문서) 가장 낮게도 1/255 로 둔다.
fn set_alpha(hwnd: HWND, fade: f64) -> bool {
    let a = (fade.clamp(0.0, 1.0) * 255.0).round().max(1.0) as u8;
    unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), a, LWA_ALPHA) }.is_ok() // theme-exempt: 색 키 자리 — LWA_COLORKEY 를 주지 않아 쓰이지 않는다
}

fn invalidate(hwnd: HWND, rects: &[RECT]) {
    for r in rects {
        unsafe {
            let _ = InvalidateRect(Some(hwnd), Some(r), false);
        }
    }
}

/// 움직임을 끝낸다: 타이머 멈춤 → 완전 불투명 → 계층 창 표시를 지워 보통 창으로 → 다시 그리기. 앱 상태를 빌리지 않은 채로 부른다
/// (`SetWindowLongPtrW` 가 이 창에 스타일 메시지를 동기로 보낸다).
fn finish_anim(hwnd: HWND, reason: &str) {
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_ANIM);
    }
    if is_layered(hwnd) {
        set_alpha(hwnd, 1.0);
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex & !(WS_EX_LAYERED.0 as isize));
        }
    }
    unsafe {
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN);
    }
    let info = app::with(|a| {
        let p = a.panel.as_mut().filter(|p| p.hwnd == hwnd)?;
        p.stats.anim_done = true;
        Some((p.elapsed_ms(), p.stats.summary()))
    })
    .flatten();
    if let Some((ms, stats)) = info {
        app::log(&format!(
            "panel-anim-done reason={reason} ms={ms} {stats} timer_stopped=true {} affinity_readback={:?}",
            win::describe_styles(hwnd),
            win::affinity_readback(hwnd)
        ));
    }
}

fn on_anim(hwnd: HWND) {
    let r = app::with(|a| {
        a.panel.as_mut().filter(|p| p.hwnd == hwnd).map(|p| {
            p.stats.ticks += 1;
            (p.elapsed_ms(), p.anim_rects())
        })
    });
    let (el, rects) = match r {
        Some(Some(v)) => v,
        Some(None) => {
            // 이 창의 상태가 없다(닫히는 중) — 타이머만 멈춘다
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_ANIM);
            }
            return;
        }
        None => return, // 앱 상태를 다른 곳이 빌리는 중 — 다음 틱에
    };
    if el >= model::ANIM_TOTAL_MS {
        finish_anim(hwnd, "done");
        return;
    }
    let mo = model::motion_at(el, true);
    if is_layered(hwnd) {
        set_alpha(hwnd, mo.fade);
    }
    // 움직이는 것은 시스템 타일·타이머 링뿐 — 그 자리만 다시 그린다(창 전체 불투명도는 DWM 이 합성)
    invalidate(hwnd, &rects);
}

/// 덱 내용이 바뀐 뒤(또는 열 때): 1초·이퀄라이저 타이머를 지금 필요한 만큼만 걸고 나머지는 멈춘다. 앱 상태를 빌리지 않은 채로 부른다.
pub fn sync_live(hwnd: HWND) {
    let Some(Some((tick, eq, had_tick, had_eq))) = app::with(|a| {
        let p = a.panel.as_mut().filter(|p| p.hwnd == hwnd)?;
        let (tick, eq) = p.live_needs();
        let had = (p.live_tick, p.live_eq);
        p.live_tick = tick;
        p.live_eq = eq;
        Some((tick, eq, had.0, had.1))
    }) else {
        return;
    };
    unsafe {
        if tick != had_tick {
            if tick {
                SetTimer(Some(hwnd), TIMER_TICK, TICK_MS, None);
            } else {
                let _ = KillTimer(Some(hwnd), TIMER_TICK);
            }
        }
        if eq != had_eq {
            if eq {
                SetTimer(Some(hwnd), TIMER_EQ, EQ_MS, None);
            } else {
                let _ = KillTimer(Some(hwnd), TIMER_EQ);
            }
        }
    }
    if tick != had_tick || eq != had_eq {
        app::log(&format!("panel-live tick={tick} eq={eq}"));
    }
}

fn on_live(hwnd: HWND, which: usize) {
    let rects = app::with(|a| {
        let p = a.panel.as_mut().filter(|p| p.hwnd == hwnd)?;
        if which == TIMER_EQ {
            p.stats.eq_ticks += 1;
            Some(vec![p.layout.music.art])
        } else {
            p.stats.live_ticks += 1;
            Some(p.tick_rects().to_vec())
        }
    });
    match rects {
        Some(Some(r)) => invalidate(hwnd, &r),
        Some(None) => unsafe {
            let _ = KillTimer(Some(hwnd), which);
        },
        None => {}
    }
}

thread_local! {
    /// 메모 입력 칸 바탕 붓과 그 색 (`WM_CTLCOLOREDIT` — UI 스레드에 하나). 테마가 바뀌어 색이 달라지면 새로 만들고 옛 붓은 지운다
    /// (SPEC-R13 D-6 — 그릴 때마다 지금 테마의 색을 읽는다. 붓만 같은 색일 때 다시 쓴다).
    static EDIT_BRUSH: std::cell::Cell<(isize, (u8, u8, u8))> = const { std::cell::Cell::new((0, (0, 0, 0))) };
}

fn edit_brush() -> HBRUSH {
    let want = theme::get(Color::Field);
    EDIT_BRUSH.with(|b| {
        let (old, color) = b.get();
        if old == 0 || color != want {
            let fresh = unsafe { CreateSolidBrush(theme::c(want)) }.0 as isize;
            if old != 0 {
                // SAFETY: 이 스레드가 만든 붓. EDIT 은 WM_CTLCOLOREDIT 응답으로 붓을 빌려 쓸 뿐 소유하지 않는다 — 다음 그리기는 새 붓을 받는다
                let _ = unsafe { DeleteObject(HGDIOBJ(old as *mut core::ffi::c_void)) };
            }
            b.set((fresh, want));
        }
        HBRUSH(b.get().0 as *mut core::ffi::c_void)
    })
}

pub fn register_class(hinst: HINSTANCE) -> Result<(), UiError> {
    let wc = WNDCLASSW {
        lpfnWndProc: Some(panel_proc),
        hInstance: hinst,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: PANEL_CLASS,
        ..Default::default()
    };
    if unsafe { RegisterClassW(&wc) } == 0 {
        return Err(UiError { stage: "RegisterClassW(panel)", code: win::last_error() as i32 });
    }
    Ok(())
}

/// 숨긴 채 그 사각형에 만들고 둥근 영역을 건다. Windows "애니메이션 효과" 가 켜져 있으면 계층 창(불투명도 1/255)으로 만든다 —
/// `show` 가 움직임 타이머로 불투명도를 올리고, 끝나면 계층 창 표시를 지운다(R7-S0).
pub fn create(hinst: HINSTANCE, rect: &RECT, l: &PanelLayout) -> Result<HWND, UiError> {
    let title = win::wide(model::window_title());
    let motion = gfx::motion_enabled();
    let layered = if motion { WS_EX_LAYERED } else { WINDOW_EX_STYLE(0) };
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | layered,
            PANEL_CLASS,
            PCWSTR(title.as_ptr()),
            // 자식(메모 입력 칸 EDIT)을 덮어 그리지 않게 — 덱 그리기는 창 전체를 한 번에 옮긴다(BitBlt)
            WS_POPUP | WS_CLIPCHILDREN,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            None,
            None,
            Some(hinst),
            None,
        )
    }
    .map_err(|e| UiError { stage: "CreateWindowExW(panel)", code: e.code().0 })?;
    unsafe {
        let rgn = CreateRoundRectRgn(0, 0, l.w + 1, l.h + 1, l.radius * 2, l.radius * 2);
        if SetWindowRgn(hwnd, Some(rgn), false) == 0 {
            let _ = DeleteObject(HGDIOBJ(rgn.0));
        }
    }
    // 계층 창은 투명도를 걸기 전에는 보이지 않는다(계층 창 문서). 못 걸면 계층을 풀어 보통 창으로(움직임 없음).
    if motion && !set_alpha(hwnd, 0.0) {
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex & !(WS_EX_LAYERED.0 as isize));
        }
        app::log("panel-anim-layered-failed (continuing as a plain window without motion)");
    }
    Ok(hwnd)
}

pub fn show(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        SetTimer(Some(hwnd), TIMER_POLL, POLL_MS, None);
    }
    if is_layered(hwnd) {
        let ok = unsafe { SetTimer(Some(hwnd), TIMER_ANIM, ANIM_FRAME_MS, None) } != 0;
        app::log(&format!("panel-anim-start motion=true timer={ok} frame_ms={ANIM_FRAME_MS} total_ms={}", model::ANIM_TOTAL_MS));
        if !ok {
            finish_anim(hwnd, "timer_failed");
        }
    } else {
        app::log("panel-anim-start motion=false (Windows animation effects are off - drawing the final state at once)");
    }
    sync_live(hwnd);
}

/// 뒤 버퍼 비트맵: 32비트 DIB 섹션(위에서 아래로) — GDI+ 가 메모리에 바로 그린다(R7-S0 실측: 장치 호환 비트맵보다 타일
/// 그리기가 빠름, `docs/r7/S0-RESULT.md`). 못 만들면 예전처럼 장치 호환 비트맵.
fn back_buffer(hdc: HDC, w: i32, h: i32) -> HBITMAP {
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
    match unsafe { CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) } {
        Ok(b) if !b.is_invalid() => b,
        _ => unsafe { CreateCompatibleBitmap(hdc, w, h) },
    }
}

fn intersects(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// 덱을 메모리 DC 에 그린 뒤 한 번에 옮긴다. `dirty` 와 겹치는 타일만 장면에 넣는다(옮기기는 갱신 영역만큼만 화면에 닿는다).
/// 반환: 장면 그리기에 든 µs.
fn draw(hdc: HDC, p: &PanelState, dirty: &RECT) -> u128 {
    let l = &p.layout;
    unsafe {
        let mem = CreateCompatibleDC(Some(hdc));
        let bmp = back_buffer(hdc, l.w, l.h);
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        let bg = CreateSolidBrush(theme::c(theme::get(Color::Bg)));
        FillRect(mem, &RECT { left: 0, top: 0, right: l.w, bottom: l.h }, bg);
        let _ = DeleteObject(HGDIOBJ(bg.0));
        SetBkMode(mem, TRANSPARENT);

        // 움직임 진행도는 열린 뒤 지난 시간으로만 정한다 — 내용 갱신이 움직임을 다시 시작하지 않는다
        let mo = if p.stats.anim_done { model::Motion::DONE } else { model::motion_at(p.elapsed_ms(), p.motion) };
        let live_eq = p.live_eq;
        let cx = tiles::Ctx {
            p,
            hdc: mem,
            mo,
            now_ms: pcdeck_core::now_ms(),
            eq_t: live_eq.then(|| p.opened.elapsed().as_secs_f64()),
        };
        let t0 = Instant::now();
        let mut sc = Scene::default();
        let builders: [(RECT, fn(&mut Scene, &tiles::Ctx)); 8] = [
            (l.sys.tile, systile::build),
            (l.agenda.tile, tiles::agenda),
            (l.music.tile, tiles::music),
            (l.timer.tile, tiles::timer),
            (l.modes_tile, tiles::modes),
            (l.programs_tile, tiles::programs),
            (l.memo_tile, tiles::memo),
            (l.footer, tiles::footer),
        ];
        for (r, f) in builders {
            if intersects(&r, dirty) {
                f(&mut sc, &cx);
            }
        }
        if let Some(c) = &l.claude
            && intersects(&c.tile, dirty)
        {
            tiles::claude(&mut sc, &cx);
        }
        sc.render(mem, &p.fonts, p.gdip.is_some(), p.dpi);
        let scene_us = t0.elapsed().as_micros();
        // 밝은·고대비 테마의 덱 가장자리 1px (SPEC-R13 D-18)
        if let Some(e) = theme::edge() {
            win::stroke_round(mem, RECT { left: 0, top: 0, right: l.w - 1, bottom: l.h - 1 }, l.radius * 2, p.dpi, e);
        }

        let _ = BitBlt(hdc, 0, 0, l.w, l.h, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
        scene_us
    }
}

fn on_poll(hwnd: HWND) {
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_err() {
        return;
    }
    // R7-S0: CPU 다시 읽기(5초마다, 바뀌면 시스템 타일만 다시 그림 + 창 텍스트) · 움직임이 안 끝났는데 시간이 넘었으면 끝을 강제
    let side = app::with(|a| {
        let db = &a.db;
        let p = a.panel.as_mut().filter(|p| p.hwnd == hwnd)?;
        let due = p.cpu_read.is_none_or(|t| t.elapsed().as_millis() >= CPU_REFRESH_MS);
        let changed = due && p.refresh_cpu(db);
        let stuck = p.motion && !p.stats.anim_done && p.elapsed_ms() >= ANIM_STUCK_MS;
        let text = changed.then(|| model::accessible_text(&p.content, p.cpu));
        Some((text, stuck, p.layout.sys.tile))
    })
    .flatten();
    if let Some((text, stuck, tile)) = side {
        if stuck {
            finish_anim(hwnd, "stuck_poll");
        } else if let Some(t) = text {
            crate::bar::set_window_text(hwnd, &t);
            invalidate(hwnd, &[tile]);
        }
    }
    let close = app::with(|a| {
        let bar_rect = a
            .bar
            .as_ref()
            .filter(|b| unsafe { IsWindowVisible(b.hwnd) }.as_bool())
            .map(|b| b.geometry.bar_rect()); // 보이는 막대 전체(알약 = 알약, R7 S6 띠 = 띠 전체)
        // 미리보기·모드 말풍선 위에 있는 동안에도 덱을 닫지 않는다(덱에서 연 미리보기를 누르러 가는 길)
        let on_card = [a.modes.preview.as_ref(), a.modes.bubble.as_ref()]
            .into_iter()
            .flatten()
            .any(|c| win::rect_contains(&win::window_rect(c.hwnd), pt))
            || crate::claude_ui::card_contains(a, pt); // Claude 카드(R4-T4a)를 읽는 동안에도 닫지 않는다
        let p = a.panel.as_mut()?;
        // 메모 입력 칸에 타자 중이면(덱이 전경) 포인터가 밖이어도 닫지 않는다 — 다른 곳을 누르면 전경이 넘어가 보통 규칙으로
        let typing = unsafe { GetForegroundWindow() } == p.hwnd;
        let inside = on_card
            || typing
            || win::rect_contains(&win::window_rect(p.hwnd), pt)
            || bar_rect.is_some_and(|r| win::rect_contains(&r, pt));
        let now = p.opened.elapsed().as_millis();
        Some(model::should_close(p.pinned, inside, &mut p.outside_since, now))
    })
    .flatten();
    if close == Some(true) {
        unsafe {
            let _ = PostMessageW(Some(app::main_hwnd()), WM_APP_CLOSE_PANEL, WPARAM(1), LPARAM(0));
        }
    }
}

fn on_click(lparam: LPARAM) {
    let pt = POINT { x: (lparam.0 & 0xffff) as i16 as i32, y: ((lparam.0 >> 16) & 0xffff) as i16 as i32 };
    let Some(Some(button)) = app::with(|a| a.panel.as_ref().and_then(|p| model::deck_hit(&p.layout, &p.content, pt))) else {
        return;
    };
    app::log(&format!("panel-click button={button:?}"));
    app::click_log(&format!("panel button={button:?}"));
    let action = match button {
        PanelButton::Dashboard => Action::OpenDashboard(DashboardTab::Home),
        PanelButton::Glitch => Action::Glitch(GlitchSource::Button),
        PanelButton::Settings => Action::OpenDashboard(DashboardTab::Settings),
        PanelButton::Pin => Action::TogglePin,
        PanelButton::ModeAdd => Action::OpenDashboard(DashboardTab::Modes),
        PanelButton::ModeRevert => Action::RevertMode,
        PanelButton::Mode(slot) => return crate::modes_ui::flow::open_preview_slot(slot),
        PanelButton::Optimize => return crate::modes_ui::optimize::open("panel"),
        PanelButton::Media(a) => return crate::media_ui::control(a, "deck"),
        PanelButton::OpenYouTubeMusic => return crate::links::open_youtube_music("deck"),
        PanelButton::OpenGoogleCalendar => return crate::links::open_google_calendar("deck"),
        PanelButton::ClaudeTile => return crate::claude_ui::toggle_card("deck_tile"),
        PanelButton::TimerStart(_)
        | PanelButton::TimerPause
        | PanelButton::TimerResume
        | PanelButton::TimerCancel
        | PanelButton::NoteSave => return crate::widgets_ui::on_panel_button(button),
    };
    app::perform(action);
}

unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            app::with(|a| {
                let db = &a.db;
                if let Some(p) = a.panel.as_mut().filter(|p| p.hwnd == hwnd) {
                    if p.cpu_read.is_none() {
                        p.refresh_cpu(db); // 처음 그릴 때 한 번(그 뒤로는 닫기 감시가 5초마다)
                    }
                    let r = ps.rcPaint;
                    let partial = r.left > 0 || r.top > 0 || r.right < p.layout.w || r.bottom < p.layout.h;
                    let t0 = Instant::now();
                    let scene_us = draw(hdc, p, &r);
                    let us = t0.elapsed().as_micros();
                    let st = &mut p.stats;
                    if st.first_paint_us.is_none() {
                        st.first_paint_us = Some((us, scene_us));
                    }
                    st.sys_us_sum += scene_us;
                    st.tile_only_paints += u32::from(partial);
                    st.paints += 1;
                    if !st.anim_done {
                        st.anim_paints += 1;
                    }
                    st.paint_us_sum += us;
                    st.paint_us_max = st.paint_us_max.max(us);
                }
            });
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => {
            // 메모 입력 칸을 누를 때만 활성화(타자를 받으려면 전경이어야 한다). 그 밖은 다른 앱의 입력 초점을 그대로 둔다.
            let mut pt = POINT::default();
            let on_edit = unsafe { GetCursorPos(&mut pt) }.is_ok()
                && note_edit::current().is_some_and(|e| win::rect_contains(&win::window_rect(e), pt));
            if on_edit {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), note_edit::WM_APP_NOTE_FOCUS, WPARAM(0), LPARAM(0));
                }
                LRESULT(MA_ACTIVATE as isize)
            } else {
                LRESULT(MA_NOACTIVATE as isize)
            }
        }
        note_edit::WM_APP_NOTE_FOCUS => {
            note_edit::focus(hwnd);
            LRESULT(0)
        }
        note_edit::WM_CTLCOLOREDIT => {
            let hdc = HDC(wparam.0 as *mut core::ffi::c_void);
            unsafe {
                SetTextColor(hdc, theme::c(theme::get(Color::Text)));
                SetBkColor(hdc, theme::c(theme::get(Color::Field)));
            }
            LRESULT(edit_brush().0 as isize)
        }
        WM_LBUTTONUP => {
            on_click(lparam);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_POLL => {
            on_poll(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_ANIM => {
            on_anim(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_TICK || wparam.0 == TIMER_EQ => {
            on_live(hwnd, wparam.0);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            // 막대가 새 DPI 로 다시 배치될 때 덱은 닫는다(다음에 열면 새 DPI 로 만든다).
            unsafe {
                let _ = PostMessageW(Some(app::main_hwnd()), WM_APP_CLOSE_PANEL, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
