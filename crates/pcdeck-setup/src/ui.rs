//! 설치기 창 — 작고 촘촘한 한 창(가로 420 DIP, 세로는 내용만큼), Win32 + GDI 로 직접 그린다(공통 컨트롤 없음).
//! 색 = `theme.rs` 의 팔레트(앱의 테마 표 하나에서 — 이 파일에는 색 값이 없다), 문구 = `text.rs`(두 언어 표, 03 §2.4).
//!
//! 한 화면 = [`View`](제목·버전·타일 안의 줄들·체크 상자·안내 한 줄·문서 링크 한 줄·단추 두 개). 일은 작업 스레드(`flow`)가 하고,
//! 진행·결과는 채널 + `WM_APP_MSG` 로 받는다(화면 스레드는 기다리지 않는다). 키보드: Enter = 주 단추, Esc = 보조 단추,
//! Space = 체크 상자, F1 = 면책·개인정보·이용 조건 보기(링크가 있는 화면). 제목 표시줄 [X] = 보조 단추와 같다(작업 중에는 무시 —
//! 파일을 바꾸는 도중에 멈추지 않는다). 테마가 바뀌면(`WM_SYSCOLORCHANGE`·`WM_SETTINGCHANGE`·`WM_THEMECHANGED`) 다시 읽어 다시 그린다 —
//! 시험 기능이 테마를 고정한 경우만 빼고.
//!
//! 시험 기능 자동 진행(`/test-auto`·`/test-auto-start`): 확인 화면에서 0.5초 뒤 주 단추를 누르고, 끝 화면에서는 보조 단추([닫기])
//! 또는 [pcdeck 시작] 을 누른다 — 사람이 누르는 것과 같은 처리 함수를 탄다.

use crate::flow::{self, Ctx, Outcome};
use crate::install::{self, Mode};
use crate::text;
use crate::theme::{self, Palette, Rgb, Theme};
use std::cell::RefCell;
use std::sync::mpsc::{Receiver, Sender, channel};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DEFAULT_CHARSET, DT_CALCRECT, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_PATH_ELLIPSIS, DT_RIGHT, DT_SINGLELINE,
    DT_VCENTER, DT_CENTER, DT_WORDBREAK, DeleteDC, DeleteObject, DrawTextW, EndPaint, FW_NORMAL, FW_SEMIBOLD, FillRect, GetDC, HDC,
    HFONT, HGDIOBJ, InvalidateRect, LineTo, MoveToEx, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, ReleaseDC, RoundRect, SRCCOPY,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT, DRAW_TEXT_FORMAT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE, VK_F1, VK_RETURN, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowRect, IDC_ARROW, IDC_HAND, KillTimer, LoadCursorW, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SPI_GETWORKAREA,
    SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetCursor, SetForegroundWindow, SetTimer, SetWindowPos, SetWindowTextW,
    ShowWindow,
    SystemParametersInfoW, TranslateMessage, WM_APP, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_CAPTION, WS_EX_APPWINDOW, WS_MINIMIZEBOX, WS_OVERLAPPED,
    WS_SYSMENU, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};
use windows::core::{PCWSTR, w};

const WM_APP_MSG: u32 = WM_APP + 1;
/// `WM_MOUSELEAVE`(0x02A3) — windows 크레이트는 UI_Controls 기능에 두므로 그 기능을 켜지 않고 값만 둔다
const WM_MOUSELEAVE: u32 = 0x02A3;
/// winuser.h `WM_SYSCOLORCHANGE`(0x0015)·`WM_SETTINGCHANGE`(0x001A)·`WM_THEMECHANGED`(0x031A) — 고대비·시스템 색이 바뀌었다는 알림
/// (윈도우 크레이트에서 어느 기능에 있는지 따지지 않고 값만 둔다 — SPEC-R13 D-8 의 같은 세 알림).
const WM_SYSCOLORCHANGE: u32 = 0x0015;
const WM_SETTINGCHANGE: u32 = 0x001A;
const WM_THEMECHANGED: u32 = 0x031A;
/// `HTCLIENT`(1) — `WM_SETCURSOR` 의 lParam 아래 16비트가 이 값일 때만 커서를 바꾼다
const HTCLIENT: isize = 1;
const TIMER_AUTO: usize = 1;
const WIDTH_DIP: f64 = 420.0;

fn rgb(c: Rgb) -> COLORREF {
    COLORREF(u32::from(c.0) | (u32::from(c.1) << 8) | (u32::from(c.2) << 16))
}

pub(crate) fn px(dpi: u32, dip: f64) -> i32 {
    (dip * f64::from(dpi) / 96.0).round() as i32
}

pub(crate) fn wz(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wn(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Muted,
    Good,
    Warn,
    Bad,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub label: Option<String>,
    pub text: String,
    pub tone: Tone,
    /// 경로 줄 — 넘치면 가운데를 줄임(DT_PATH_ELLIPSIS)
    pub path: bool,
}

fn row(label: Option<&str>, text: impl Into<String>, tone: Tone) -> Row {
    Row { label: label.map(str::to_owned), text: text.into(), tone, path: false }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Install(Mode),
    Uninstall,
    Start,
    Close(i32),
    /// 면책·개인정보·이용 조건 보기 창
    Docs,
}

#[derive(Clone, Debug)]
pub struct Btn {
    pub label: String,
    pub act: Act,
}

#[derive(Clone, Debug)]
pub struct View {
    pub title: String,
    pub meta: String,
    pub rows: Vec<Row>,
    pub check: bool,
    pub note: Option<String>,
    /// 안내 줄 아래 "면책·개인정보·이용 조건 읽기" 링크 한 줄(설치 확인 화면에만)
    pub docs_link: bool,
    pub primary: Option<Btn>,
    pub secondary: Option<Btn>,
    /// 제목 표시줄 [X] 의 종료 코드(작업 중이면 `None` = 무시)
    pub close_code: Option<i32>,
}

/// 첫 화면.
pub enum Start {
    InstallAsk,
    UninstallAsk,
    Update,
    Continue,
    Message { title: String, lines: Vec<String>, code: i32 },
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Auto {
    pub confirm: bool,
    pub start: bool,
}

enum Msg {
    Progress(String),
    Done(Outcome),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Check,
    Link,
    Primary,
    Secondary,
}

#[derive(Default)]
struct Layout {
    height: i32,
    heading: RECT,
    tile: RECT,
    rows: Vec<(Option<RECT>, RECT)>,
    check: Option<RECT>,
    note: Option<RECT>,
    link: Option<RECT>,
    primary: Option<RECT>,
    secondary: Option<RECT>,
}

/// 맑은 고딕 글꼴 하나(크기는 DIP, 창 배율에 맞춘다). 보기 창(`docview`)도 같은 글꼴을 쓴다.
pub(crate) fn make_font(dpi: u32, dip: f64, semibold: bool, underline: bool) -> HFONT {
    // SAFETY: 값 인자뿐인 GDI 호출 — 반환한 글꼴은 부르는 쪽이 `DeleteObject` 로 돌려준다.
    unsafe {
        CreateFontW(
            -px(dpi, dip),
            0,
            0,
            0,
            if semibold { FW_SEMIBOLD.0 as i32 } else { FW_NORMAL.0 as i32 },
            0,
            u32::from(underline),
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Malgun Gothic"),
        )
    }
}

struct Fonts {
    title: HFONT,
    body: HFONT,
    small: HFONT,
    /// 작은 글씨 + 밑줄(문서 링크)
    link: HFONT,
}

impl Fonts {
    fn new(dpi: u32) -> Fonts {
        Fonts {
            title: make_font(dpi, 15.0, true, false),
            body: make_font(dpi, 12.5, false, false),
            small: make_font(dpi, 11.5, false, false),
            link: make_font(dpi, 11.5, false, true),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.title.0));
            let _ = DeleteObject(HGDIOBJ(self.body.0));
            let _ = DeleteObject(HGDIOBJ(self.small.0));
            let _ = DeleteObject(HGDIOBJ(self.link.0));
        }
    }
}

struct State {
    hwnd: HWND,
    dpi: u32,
    ctx: Ctx,
    view: View,
    layout: Layout,
    fonts: Fonts,
    /// 지금 색(팔레트) — 시작할 때 Windows 상태(고대비 여부)로 정하고, 시험 기능이 고정하지 않았다면 알림을 받을 때 다시 읽는다
    pal: Palette,
    /// 시험 기능 `/test-theme` 으로 고정한 테마(운영 빌드 = 항상 `None`)
    forced_theme: Option<Theme>,
    autostart: bool,
    hover: Option<Hit>,
    tracking: bool,
    busy: bool,
    exit: i32,
    auto: Auto,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|c| c.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(f)))
}

// ---------------------------------------------------------------- 화면 만들기

fn installed_rows(ctx: &Ctx, mode: Mode, installed: Option<crate::version::Version>) -> Vec<Row> {
    let me = ctx.version.to_string();
    let old = installed.map(|v| v.to_string()).unwrap_or_default();
    let (status, tone) = match mode {
        Mode::Fresh => (text::STATUS_FRESH.get().to_owned(), Tone::Normal),
        Mode::Reinstall => (text::status_reinstall(&me), Tone::Normal),
        Mode::Update => (text::status_update(&old, &me), Tone::Good),
        Mode::Downgrade => (text::status_downgrade(&old), Tone::Warn),
    };
    let mut loc = row(Some(text::LOCATION_LABEL.get()), ctx.target.install_dir.display().to_string(), Tone::Normal);
    loc.path = true;
    vec![loc, row(Some(text::STATUS_LABEL.get()), status, tone)]
}

fn install_ask(ctx: &Ctx) -> View {
    let installed = install::detect(&ctx.target).version;
    let mode = install::mode_for(installed, ctx.version);
    let downgrade = mode == Mode::Downgrade;
    View {
        title: text::TITLE_INSTALL.get().into(),
        meta: text::version_line(&ctx.version.to_string()),
        rows: installed_rows(ctx, mode, installed),
        check: mode == Mode::Fresh,
        note: Some(text::UNSIGNED_NOTE.get().into()),
        docs_link: true,
        primary: (!downgrade).then(|| Btn { label: text::BTN_INSTALL.get().into(), act: Act::Install(mode) }),
        secondary: Some(if downgrade {
            Btn { label: text::BTN_CLOSE.get().into(), act: Act::Close(4) }
        } else {
            Btn { label: text::BTN_CANCEL.get().into(), act: Act::Close(1) }
        }),
        close_code: Some(if downgrade { 4 } else { 1 }),
    }
}

fn uninstall_ask(ctx: &Ctx) -> View {
    View {
        title: text::TITLE_UNINSTALL.get().into(),
        meta: text::version_line(&ctx.version.to_string()),
        rows: vec![row(None, text::UNINSTALL_CONFIRM.get(), Tone::Normal)],
        check: false,
        note: None,
        docs_link: false,
        primary: Some(Btn { label: text::BTN_UNINSTALL.get().into(), act: Act::Uninstall }),
        secondary: Some(Btn { label: text::BTN_CANCEL.get().into(), act: Act::Close(1) }),
        close_code: Some(1),
    }
}

fn working(title: &str, meta: &str, what: String) -> View {
    View {
        title: title.into(),
        meta: meta.into(),
        rows: vec![row(None, what, Tone::Muted)],
        check: false,
        note: None,
        docs_link: false,
        primary: None,
        secondary: None,
        close_code: None,
    }
}

fn message(title: &str, meta: &str, lines: &[String], code: i32) -> View {
    let tone = if code == 0 { Tone::Normal } else { Tone::Bad };
    View {
        title: title.into(),
        meta: meta.into(),
        rows: lines.iter().enumerate().map(|(i, l)| row(None, l.clone(), if i == 0 { tone } else { Tone::Muted })).collect(),
        check: false,
        note: None,
        docs_link: false,
        primary: None,
        secondary: Some(Btn { label: text::BTN_CLOSE.get().into(), act: Act::Close(code) }),
        close_code: Some(code),
    }
}

fn installed_done(ctx: &Ctx, r: &install::Report) -> View {
    let mut rows = vec![row(None, text::DONE_INSTALL.get(), Tone::Good)];
    let mut loc = row(Some(text::LOCATION_LABEL.get()), ctx.target.install_dir.display().to_string(), Tone::Normal);
    loc.path = true;
    rows.push(loc);
    if r.shortcut_failed {
        rows.push(row(None, text::WARN_SHORTCUT.get(), Tone::Warn));
    }
    if r.autostart_failed {
        rows.push(row(None, text::WARN_AUTOSTART.get(), Tone::Warn));
    }
    if r.pending_old > 0 {
        rows.push(row(None, text::WARN_PENDING_OLD.get(), Tone::Muted));
    }
    View {
        title: text::TITLE_INSTALL.get().into(),
        meta: text::version_line(&ctx.version.to_string()),
        rows,
        check: false,
        note: None,
        docs_link: false,
        primary: Some(Btn { label: text::BTN_START.get().into(), act: Act::Start }),
        secondary: Some(Btn { label: text::BTN_CLOSE.get().into(), act: Act::Close(0) }),
        close_code: Some(0),
    }
}

fn uninstalled_done(ctx: &Ctx, f: &crate::uninstall::Finished, q: &Option<Option<String>>) -> View {
    let mut rows = vec![row(None, text::DONE_UNINSTALL.get(), Tone::Good)];
    if !f.left.is_empty() {
        let names: Vec<&str> = f.left.iter().map(|(n, _)| n.as_str()).collect();
        rows.push(row(None, text::left_files(f.left.len(), &names.join(", ")), Tone::Warn));
    }
    let mut data = row(Some(text::DATA_LABEL.get()), ctx.target.data_dir.display().to_string(), Tone::Normal);
    data.path = true;
    rows.push(data);
    let qtext = match q {
        Some(Some(p)) => p.clone(),
        Some(None) => text::QUARANTINE_UNSET.get().to_owned(),
        None => text::QUARANTINE_UNKNOWN.get().to_owned(),
    };
    let mut qrow = row(Some(text::QUARANTINE_LABEL.get()), qtext, Tone::Normal);
    qrow.path = matches!(q, Some(Some(_)));
    rows.push(qrow);
    rows.push(row(None, text::RESTORE_NOTE.get(), Tone::Muted));
    rows.push(row(None, text::SECRET_NOTE.get(), Tone::Muted));
    View {
        title: text::TITLE_UNINSTALL.get().into(),
        meta: text::version_line(&ctx.version.to_string()),
        rows,
        check: false,
        note: None,
        docs_link: false,
        primary: None,
        secondary: Some(Btn { label: text::BTN_CLOSE.get().into(), act: Act::Close(0) }),
        close_code: Some(0),
    }
}

// ---------------------------------------------------------------- 배치·그리기

/// 글자를 `width` 안에서 그릴 때 차지하는 (너비, 높이).
fn measure_size(hdc: HDC, font: HFONT, s: &str, width: i32, flags: DRAW_TEXT_FORMAT) -> (i32, i32) {
    let mut r = RECT { left: 0, top: 0, right: width, bottom: 0 };
    let mut t = wn(s);
    unsafe {
        let old = SelectObject(hdc, HGDIOBJ(font.0));
        DrawTextW(hdc, &mut t, &mut r, flags | DT_CALCRECT | DT_NOPREFIX);
        SelectObject(hdc, old);
    }
    (r.right - r.left, r.bottom - r.top)
}

fn measure(hdc: HDC, font: HFONT, s: &str, width: i32, flags: DRAW_TEXT_FORMAT) -> i32 {
    measure_size(hdc, font, s, width, flags).1
}

fn layout(hdc: HDC, dpi: u32, fonts: &Fonts, v: &View) -> Layout {
    let p = |d: f64| px(dpi, d);
    let w = p(WIDTH_DIP);
    let pad = p(16.0);
    let mut l = Layout { heading: RECT { left: pad, top: p(14.0), right: w - pad, bottom: p(14.0) + p(24.0) }, ..Default::default() };
    let tile_top = l.heading.bottom + p(10.0);
    let inner_l = pad + p(12.0);
    let inner_r = w - pad - p(12.0);
    let mut y = tile_top + p(12.0);
    for (i, r) in v.rows.iter().enumerate() {
        if i > 0 {
            y += p(8.0);
        }
        let label = r.label.as_ref().map(|s| {
            let h = measure(hdc, fonts.small, s, inner_r - inner_l, DT_SINGLELINE);
            let rc = RECT { left: inner_l, top: y, right: inner_r, bottom: y + h };
            y += h + p(2.0);
            rc
        });
        let flags = if r.path { DT_SINGLELINE } else { DT_WORDBREAK };
        let h = measure(hdc, fonts.body, &r.text, inner_r - inner_l, flags);
        l.rows.push((label, RECT { left: inner_l, top: y, right: inner_r, bottom: y + h }));
        y += h;
    }
    l.tile = RECT { left: pad, top: tile_top, right: w - pad, bottom: y + p(12.0) };
    y = l.tile.bottom;
    if v.check {
        y += p(12.0);
        l.check = Some(RECT { left: pad, top: y, right: w - pad, bottom: y + p(20.0) });
        y += p(20.0);
    }
    if let Some(n) = &v.note {
        y += p(8.0);
        let h = measure(hdc, fonts.small, n, w - 2 * pad, DT_WORDBREAK);
        l.note = Some(RECT { left: pad, top: y, right: w - pad, bottom: y + h });
        y += h;
    }
    if v.docs_link {
        y += p(8.0);
        // 누르는 자리 = 글자가 차지하는 만큼만(오른쪽 빈 곳을 눌렀는데 창이 열리지 않게). 세로는 누르기 쉽게 위아래 2 DIP 씩 더한다.
        let (tw, th) = measure_size(hdc, fonts.link, text::DOCS_LINK.get(), w - 2 * pad, DT_WORDBREAK);
        l.link = Some(RECT { left: pad, top: y - p(2.0), right: pad + tw, bottom: y + th + p(2.0) });
        y += th;
    }
    y += p(16.0);
    let bh = p(30.0);
    let mut right = w - pad;
    let mut place = |b: &Option<Btn>| -> Option<RECT> {
        let b = b.as_ref()?;
        let width = button_width(hdc, fonts, &b.label, dpi);
        let rc = RECT { left: right - width, top: y, right, bottom: y + bh };
        right -= width + p(8.0);
        Some(rc)
    };
    l.primary = place(&v.primary);
    l.secondary = place(&v.secondary);
    if v.primary.is_none() && v.secondary.is_none() {
        y -= p(16.0);
        l.height = y + p(16.0);
    } else {
        l.height = y + bh + p(16.0);
    }
    l
}

fn button_width(hdc: HDC, fonts: &Fonts, label: &str, dpi: u32) -> i32 {
    let mut r = RECT::default();
    let mut t = wn(label);
    unsafe {
        let old = SelectObject(hdc, HGDIOBJ(fonts.body.0));
        DrawTextW(hdc, &mut t, &mut r, DT_SINGLELINE | DT_CALCRECT | DT_NOPREFIX);
        SelectObject(hdc, old);
    }
    (r.right - r.left + px(dpi, 28.0)).max(px(dpi, 84.0))
}

fn text_at(hdc: HDC, font: HFONT, color: Rgb, s: &str, rc: RECT, flags: DRAW_TEXT_FORMAT) {
    let mut r = rc;
    let mut t = wn(s);
    unsafe {
        let old = SelectObject(hdc, HGDIOBJ(font.0));
        SetTextColor(hdc, rgb(color));
        DrawTextW(hdc, &mut t, &mut r, flags | DT_NOPREFIX);
        SelectObject(hdc, old);
    }
}

fn round_fill(hdc: HDC, rc: RECT, fill: Rgb, border: Rgb, radius: i32) {
    unsafe {
        let brush = CreateSolidBrush(rgb(fill));
        let pen = CreatePen(PS_SOLID, 1, rgb(border));
        let ob = SelectObject(hdc, HGDIOBJ(brush.0));
        let op = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, radius, radius);
        SelectObject(hdc, ob);
        SelectObject(hdc, op);
        let _ = DeleteObject(HGDIOBJ(brush.0));
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

/// 줄의 어조 → 글자 색. 고대비에서는 어조 색이 모두 같은 시스템 글자 색이 된다 — 상태는 문구가 전한다(색만으로 전하지 않는다).
fn tone_color(pal: &Palette, t: Tone) -> Rgb {
    match t {
        Tone::Normal => pal.text,
        Tone::Muted => pal.muted,
        Tone::Good => pal.normal,
        Tone::Warn => pal.caution,
        Tone::Bad => pal.danger,
    }
}

fn paint(s: &State, hdc: HDC, width: i32, height: i32) {
    let p = |d: f64| px(s.dpi, d);
    let v = &s.view;
    let l = &s.layout;
    let pal = &s.pal;
    unsafe {
        let bg = CreateSolidBrush(rgb(pal.ground));
        FillRect(hdc, &RECT { left: 0, top: 0, right: width, bottom: height }, bg);
        let _ = DeleteObject(HGDIOBJ(bg.0));
        SetBkMode(hdc, TRANSPARENT);
    }
    text_at(hdc, s.fonts.title, pal.text, &v.title, l.heading, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    text_at(hdc, s.fonts.small, pal.muted, &v.meta, l.heading, DT_RIGHT | DT_SINGLELINE | DT_VCENTER);
    round_fill(hdc, l.tile, pal.tile, pal.hairline, p(10.0));
    for (r, (label, rc)) in v.rows.iter().zip(&l.rows) {
        if let (Some(t), Some(lrc)) = (&r.label, label) {
            text_at(hdc, s.fonts.small, pal.muted, t, *lrc, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS);
        }
        let flags = if r.path { DT_LEFT | DT_SINGLELINE | DT_PATH_ELLIPSIS } else { DT_LEFT | DT_WORDBREAK };
        text_at(hdc, s.fonts.body, tone_color(pal, r.tone), &r.text, *rc, flags);
    }
    if let Some(rc) = l.check {
        let b = p(14.0);
        let top = rc.top + (rc.bottom - rc.top - b) / 2;
        let bx = RECT { left: rc.left, top, right: rc.left + b, bottom: top + b };
        let hot = s.hover == Some(Hit::Check);
        let look = match (s.autostart, hot) {
            (true, false) => pal.check_on,
            (true, true) => pal.check_on_hot,
            (false, false) => pal.check_off,
            (false, true) => pal.check_off_hot,
        };
        round_fill(hdc, bx, look.fill, look.edge.unwrap_or(look.fill), p(4.0));
        if s.autostart {
            unsafe {
                let pen = CreatePen(PS_SOLID, p(2.0).max(1), rgb(look.fg));
                let op = SelectObject(hdc, HGDIOBJ(pen.0));
                let _ = MoveToEx(hdc, bx.left + b * 3 / 14, bx.top + b * 7 / 14, None);
                let _ = LineTo(hdc, bx.left + b * 6 / 14, bx.top + b * 10 / 14);
                let _ = LineTo(hdc, bx.left + b * 11 / 14, bx.top + b * 4 / 14);
                SelectObject(hdc, op);
                let _ = DeleteObject(HGDIOBJ(pen.0));
            }
        }
        let trc = RECT { left: bx.right + p(8.0), ..rc };
        text_at(hdc, s.fonts.body, pal.text, text::CHECK_AUTOSTART.get(), trc, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    }
    if let (Some(n), Some(rc)) = (&v.note, l.note) {
        text_at(hdc, s.fonts.small, pal.muted, n, rc, DT_LEFT | DT_WORDBREAK);
    }
    if let (true, Some(rc)) = (v.docs_link, l.link) {
        let color = if s.hover == Some(Hit::Link) { pal.link_hot } else { pal.link };
        // 그리는 자리는 누르는 자리에서 위아래 여유(2 DIP)를 뺀 글자 줄
        let text_rc = RECT { top: rc.top + p(2.0), bottom: rc.bottom - p(2.0), ..rc };
        text_at(hdc, s.fonts.link, color, text::DOCS_LINK.get(), text_rc, DT_LEFT | DT_WORDBREAK);
    }
    for (btn, rc, hit, primary) in
        [(&v.primary, l.primary, Hit::Primary, true), (&v.secondary, l.secondary, Hit::Secondary, false)]
    {
        let (Some(b), Some(rc)) = (btn, rc) else { continue };
        let hot = s.hover == Some(hit);
        let look = match (primary, hot) {
            (true, false) => pal.primary,
            (true, true) => pal.primary_hot,
            (false, false) => pal.secondary,
            (false, true) => pal.secondary_hot,
        };
        round_fill(hdc, rc, look.fill, look.edge.unwrap_or(look.fill), p(8.0));
        text_at(hdc, s.fonts.body, look.fg, &b.label, rc, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
    }
}

// ---------------------------------------------------------------- 창

fn window_size(dpi: u32, client_height: i32) -> (i32, i32) {
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let mut rc = RECT { left: 0, top: 0, right: px(dpi, WIDTH_DIP), bottom: client_height };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut rc, style, false, WS_EX_APPWINDOW, dpi);
    }
    (rc.right - rc.left, rc.bottom - rc.top)
}

/// 화면을 바꾸고(배치 다시 계산·창 높이 맞춤·자동 진행 타이머) 다시 그린다. 상태 빌림 밖에서 부른다.
fn set_view(v: View) {
    let resize = with(|s| {
        let hdc = unsafe { GetDC(Some(s.hwnd)) };
        s.layout = layout(hdc, s.dpi, &s.fonts, &v);
        unsafe { ReleaseDC(Some(s.hwnd), hdc) };
        let title = wz(&v.title);
        let auto_timer = s.auto.confirm && v.close_code.is_some();
        s.view = v;
        s.hover = None;
        (s.hwnd, window_size(s.dpi, s.layout.height), title, auto_timer)
    });
    if let Some((hwnd, (cw, ch), title, auto_timer)) = resize {
        unsafe {
            let _ = SetWindowTextW(hwnd, PCWSTR(title.as_ptr()));
            let _ = SetWindowPos(hwnd, None, 0, 0, cw, ch, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            let _ = InvalidateRect(Some(hwnd), None, false);
            if auto_timer {
                SetTimer(Some(hwnd), TIMER_AUTO, 500, None);
            }
        }
    }
}

fn perform(act: Act) {
    match act {
        Act::Install(mode) => {
            if mode == Mode::Downgrade {
                return;
            }
            let Some((autostart, title, meta)) = with(|s| (s.autostart, s.view.title.clone(), s.view.meta.clone())) else {
                return;
            };
            set_view(working(&title, &meta, text::WORK_INSTALL.get().into()));
            // 작업 스레드에는 체크 상자 값을 담아 보낸다(처음 설치일 때만 쓰인다 — install::Opts)
            start_work(move |c, p| flow::install(c, mode, autostart && mode == Mode::Fresh, p));
        }
        Act::Uninstall => {
            let Some((title, meta)) = with(|s| (s.view.title.clone(), s.view.meta.clone())) else { return };
            set_view(working(&title, &meta, text::WORK_CLEANUP.get().into()));
            start_work(flow::uninstall);
        }
        Act::Start => {
            if let Some(t) = with(|s| s.ctx.target.clone()) {
                flow::start_app(&t);
            }
            finish(0);
        }
        Act::Close(code) => finish(code),
        Act::Docs => {
            let Some((hwnd, dpi, pal)) = with(|s| (s.hwnd, s.dpi, s.pal)) else { return };
            crate::docview::show(hwnd, dpi, &pal);
        }
    }
}

/// Windows 가 고대비·시스템 색이 바뀌었다고 알리면 다시 읽어 팔레트를 바꾸고 다시 그린다(시험 기능이 테마를 고정했으면 그대로 둔다).
fn retheme() {
    let changed = with(|s| {
        if s.forced_theme.is_some() {
            return None;
        }
        let pal = Palette::of(theme::detect());
        (pal != s.pal).then(|| {
            s.pal = pal;
            (s.hwnd, pal.theme)
        })
    })
    .flatten();
    if let Some((hwnd, t)) = changed {
        crate::log::line(format!("theme changed {t:?}"));
        crate::titlebar::set_dark(hwnd, t == Theme::Dark);
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
}

fn start_work<F>(job: F)
where
    F: FnOnce(&Ctx, &dyn Fn(String)) -> Outcome + Send + 'static,
{
    let Some((ctx, tx, hwnd)) = with(|s| {
        s.busy = true;
        (s.ctx.clone(), s.tx.clone(), s.hwnd.0 as isize)
    }) else {
        return;
    };
    std::thread::spawn(move || {
        let post = |m: Msg, tx: &Sender<Msg>| {
            let _ = tx.send(m);
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as *mut core::ffi::c_void)), WM_APP_MSG, WPARAM(0), LPARAM(0));
            }
        };
        let progress = |s: String| post(Msg::Progress(s), &tx);
        let out = job(&ctx, &progress);
        post(Msg::Done(out), &tx);
    });
}

fn finish(code: i32) {
    if let Some(hwnd) = with(|s| {
        s.exit = code;
        s.hwnd
    }) {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

fn on_msg() {
    loop {
        let Some(m) = with(|s| s.rx.try_recv().ok()).flatten() else { return };
        match m {
            Msg::Progress(what) => {
                if let Some((title, meta)) = with(|s| (s.view.title.clone(), s.view.meta.clone())) {
                    set_view(working(&title, &meta, what));
                }
            }
            Msg::Done(out) => {
                let Some(ctx) = with(|s| {
                    s.busy = false;
                    s.ctx.clone()
                }) else {
                    return;
                };
                let (title, meta) = with(|s| (s.view.title.clone(), s.view.meta.clone())).unwrap_or_default();
                match out {
                    Outcome::Installed(r) => set_view(installed_done(&ctx, &r)),
                    Outcome::Updated | Outcome::HandedOff => finish(0),
                    Outcome::Uninstalled(f, q) => set_view(uninstalled_done(&ctx, &f, &q)),
                    Outcome::Failed { lines, code } => set_view(message(&title, &meta, &lines, code)),
                }
            }
        }
    }
}

fn hit_at(l: &Layout, x: i32, y: i32) -> Option<Hit> {
    let inside = |r: &Option<RECT>| r.is_some_and(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom);
    if inside(&l.primary) {
        Some(Hit::Primary)
    } else if inside(&l.secondary) {
        Some(Hit::Secondary)
    } else if inside(&l.check) {
        Some(Hit::Check)
    } else if inside(&l.link) {
        Some(Hit::Link)
    } else {
        None
    }
}

fn press(hit: Hit) {
    let act = with(|s| {
        if s.busy {
            return None;
        }
        match hit {
            Hit::Check => {
                s.autostart = !s.autostart;
                unsafe {
                    let _ = InvalidateRect(Some(s.hwnd), None, false);
                }
                None
            }
            Hit::Link => s.view.docs_link.then_some(Act::Docs),
            Hit::Primary => s.view.primary.as_ref().map(|b| b.act),
            Hit::Secondary => s.view.secondary.as_ref().map(|b| b.act),
        }
    })
    .flatten();
    if let Some(a) = act {
        perform(a);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let size = with(|s| (px(s.dpi, WIDTH_DIP), s.layout.height));
            if let Some((w, h)) = size {
                unsafe {
                    let mem = CreateCompatibleDC(Some(hdc));
                    let bmp = CreateCompatibleBitmap(hdc, w, h);
                    let old = SelectObject(mem, HGDIOBJ(bmp.0));
                    with(|s| paint(s, mem, w, h));
                    let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
                    SelectObject(mem, old);
                    let _ = DeleteObject(HGDIOBJ(bmp.0));
                    let _ = DeleteDC(mem);
                }
            }
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = (i32::from(lparam.0 as i16), i32::from((lparam.0 >> 16) as i16));
            let changed = with(|s| {
                if !s.tracking {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                    s.tracking = true;
                }
                let h = if s.busy { None } else { hit_at(&s.layout, x, y) };
                let changed = h != s.hover;
                s.hover = h;
                changed
            });
            if changed == Some(true) {
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with(|s| {
                s.tracking = false;
                s.hover = None;
            });
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = (i32::from(lparam.0 as i16), i32::from((lparam.0 >> 16) as i16));
            if let Some(h) = with(|s| hit_at(&s.layout, x, y)).flatten() {
                press(h);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let k = wparam.0 as u16;
            if k == VK_RETURN.0 {
                press(Hit::Primary);
            } else if k == VK_ESCAPE.0 {
                press(Hit::Secondary);
            } else if k == VK_SPACE.0 && with(|s| s.view.check) == Some(true) {
                press(Hit::Check);
            } else if k == VK_F1.0 && with(|s| s.view.docs_link) == Some(true) {
                press(Hit::Link);
            }
            LRESULT(0)
        }
        WM_SETCURSOR if (lparam.0 & 0xffff) == HTCLIENT && with(|s| s.hover == Some(Hit::Link)) == Some(true) => {
            // 링크 위에서는 손 모양 커서(누를 수 있는 글자임을 알린다)
            if let Ok(hand) = unsafe { LoadCursorW(None, IDC_HAND) } {
                unsafe { SetCursor(Some(hand)) };
                return LRESULT(1);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_SYSCOLORCHANGE | WM_SETTINGCHANGE | WM_THEMECHANGED => {
            retheme();
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_TIMER if wparam.0 == TIMER_AUTO => {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_AUTO);
            }
            // 확인 화면 = 주 단추, 끝 화면 = [pcdeck 시작](자동 시작 요청 시) 또는 보조 단추
            let pick = with(|s| {
                let p = s.view.primary.as_ref().map(|b| b.act);
                match p {
                    Some(Act::Install(_)) | Some(Act::Uninstall) => Some(Hit::Primary),
                    Some(Act::Start) if s.auto.start => Some(Hit::Primary),
                    _ => Some(Hit::Secondary),
                }
            })
            .flatten();
            if let Some(h) = pick {
                press(h);
            }
            LRESULT(0)
        }
        m if m == WM_APP_MSG => {
            on_msg();
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let dpi = u32::from((wparam.0 & 0xffff) as u16);
            let v = with(|s| {
                s.dpi = dpi;
                s.fonts = Fonts::new(dpi);
                s.view.clone()
            });
            // SAFETY: WM_DPICHANGED 의 lParam 은 제안 창 사각형(RECT*)
            let suggested = unsafe { *(lparam.0 as *const RECT) };
            unsafe {
                let _ = SetWindowPos(hwnd, None, suggested.left, suggested.top, 0, 0, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE);
            }
            if let Some(v) = v {
                set_view(v);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            if let Some(Some(code)) = with(|s| if s.busy { None } else { s.view.close_code }) {
                finish(code);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// 창을 띄우고 메시지 루프를 돈다. 반환 = 종료 코드. `forced_theme` = 시험 기능이 고정한 테마(운영 빌드 = `None` → Windows 상태를 읽는다).
pub fn run(ctx: Ctx, start: Start, auto: Auto, autostart_default: bool, forced_theme: Option<Theme>) -> i32 {
    let hwnd = match open(ctx, &start, auto, autostart_default, forced_theme) {
        Ok(h) => h,
        Err(code) => return code,
    };
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
    match start {
        Start::Update => start_work(flow::update),
        Start::Continue => start_work(flow::uninstall_continue),
        _ => {}
    }
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    STATE.with(|c| c.borrow_mut().take()).map_or(2, |s| s.exit)
}

/// 창을 만들고(**보이지 않게**) 첫 화면까지 배치한다 — 상태(`STATE`)를 이 스레드에 둔다. 시험이 창을 보이지 않은 채 그려 보는 데도 쓴다.
fn open(ctx: Ctx, start: &Start, auto: Auto, autostart_default: bool, forced_theme: Option<Theme>) -> Result<HWND, i32> {
    let hinst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let class = w!("pcdeck-setup");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wndproc),
        hInstance: hinst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: class,
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let hwnd = match unsafe {
        CreateWindowExW(WS_EX_APPWINDOW, class, w!("pcdeck"), style, CW_USEDEFAULT, CW_USEDEFAULT, 100, 100, None, None, Some(hinst.into()), None)
    } {
        Ok(h) => h,
        Err(_) => return Err(2),
    };
    // 지금 색 — 고대비면 시스템 색, 아니면 어두운(밝은은 고르지 않는다 — theme.rs 머리말). 시험 기능이 고정했으면 그 값.
    let pal = Palette::of(forced_theme.unwrap_or_else(theme::detect));
    // 어두운 본문이면 제목 표시줄도 어둡게(R6 S8). 고대비·밝은 본문이면 끈다. 실패(구버전 Windows)는 무시 — 밝은 제목 표시줄로 둘 뿐이다.
    let dark_title = crate::titlebar::set_dark(hwnd, pal.theme == Theme::Dark);
    crate::log::line(format!("theme={:?} lang={} dark titlebar={dark_title}", pal.theme, crate::lang::current().code()));
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let (tx, rx) = channel();
    let meta = crate::text::version_line(&ctx.version.to_string());
    let first = match start {
        Start::InstallAsk => install_ask(&ctx),
        Start::UninstallAsk => uninstall_ask(&ctx),
        Start::Update => working(text::TITLE_UPDATE.get(), &meta, text::work_update(&ctx.version.to_string())),
        Start::Continue => working(text::TITLE_UNINSTALL.get(), &meta, text::WORK_UNINSTALL.get().into()),
        Start::Message { title, lines, code } => message(title, &meta, lines, *code),
    };
    STATE.with(|c| {
        *c.borrow_mut() = Some(State {
            hwnd,
            dpi,
            ctx,
            view: first.clone(),
            layout: Layout::default(),
            fonts: Fonts::new(dpi),
            pal,
            forced_theme,
            autostart: autostart_default,
            hover: None,
            tracking: false,
            busy: false,
            exit: 2,
            auto,
            tx,
            rx,
        })
    });
    set_view(first);
    center(hwnd);
    Ok(hwnd)
}

#[cfg(test)]
#[path = "ui_tests.rs"]
mod tests;

pub(crate) fn center(hwnd: HWND) {
    let mut wa = RECT::default();
    let mut wr = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut wa).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        let _ = GetWindowRect(hwnd, &mut wr);
    }
    let (w, h) = (wr.right - wr.left, wr.bottom - wr.top);
    let x = wa.left + ((wa.right - wa.left) - w) / 2;
    let y = wa.top + ((wa.bottom - wa.top) - h) / 3;
    unsafe {
        let _ = SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE);
    }
}
