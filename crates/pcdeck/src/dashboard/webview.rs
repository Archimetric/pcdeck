//! WebView2 만들기와 보안 설정. 근거는 WebView2 SDK 1.0.3485.44 의 `WebView2.idl` 주석(2026-11-06 대조 — 아래 `evidence`).
//!
//! ## 보안 (웹 페이지는 믿지 않는 쪽으로 닫는다)
//! 1. **페이지는 본체가 메모리에서 내준다**: `WebResourceRequested`(필터 `*`, 모든 자원 종류)를 받아 우리 가상 주소의 파일은
//!    `assets` 에서 응답하고, 그 밖의 모든 요청은 403 으로 막는다 — 외부로 나가는 요청이 구조적으로 없다(`.example` 호스트).
//! 2. **탐색 차단**: `NavigationStarting` 에서 앱 주소가 아니면 취소. **새 창 차단**: `NewWindowRequested` 를 처리됨으로.
//! 3. **웹 메시지 출처 확인**: `WebMessageReceived` 의 `Source` 가 앱 주소가 아니면 버린다. 메시지는 문자열만 — JSON 형태(`get_WebMessageAsJson`)로
//!    받아 문자열 리터럴만 직접 푼다(R5-T8c — 런타임이 푼 사본을 앱 프로세스에 남기지 않게).
//! 4. **CSP 헤더**(`assets::CSP`): 인라인 스크립트·`eval`·외부 연결·프레임·폼 없음.
//! 5. **release 에서 끔**: 개발자 도구, 기본 컨텍스트 메뉴, 브라우저 가속 키(F5·Ctrl+P·F12 …). 항상 끔: 호스트 개체, 스크립트 대화상자,
//!    상태 표시줄, 기본 오류 페이지, 비밀번호·자동 채우기, 스와이프 탐색, 확대/축소. 모든 권한 요청(카메라·위치 등)은 거부.
//!
//! ## evidence (개발 규칙 §5 — 공식 문서 대조)
//! | # | 항목 | 확인한 내용 (`WebView2.idl`) |
//! |---|---|---|
//! | 1 | `WebResourceRequested` | 필터에 맞는 요청마다 발생, "기본으로 file·http·https 에 발생", 필터를 하나 이상 더해야 한다. `Response` 를 정하면 그 응답으로 요청이 끝난다 |
//! | 2 | `AddWebResourceRequestedFilter` | 와일드카드 `*` = 모든 URI, 정규화된 URI(조각 제거·punycode)와 비교. 깃발: 이 함수는 iframe 에서 한계가 있어 새 함수가 권장되나 우리 페이지는 프레임이 없다(CSP `frame-src 'none'`) |
//! | 3 | `get_WebMessageAsJson` | "converted to a JSON string" — `postMessage('example')` → `L"\"example\""`(2026-11-19 learn.microsoft.com 대조). 예전 `TryGetWebMessageAsString` 은 문자열이 아니면 `E_INVALIDARG` — 같은 거부를 우리 해석기가 한다 |
//! | 4 | `IsWebMessageEnabled` | 최상위 문서만 호스트와 통신, `false` 면 `postMessage` 가 던진다. 기본 `TRUE` |
//! | 5 | `AreDevToolsEnabled` / `AreDefaultContextMenusEnabled` / `AreBrowserAcceleratorKeysEnabled` | 기본 `TRUE` — release 에서 `FALSE` 로 |
//! | 6 | `AreHostObjectsAllowed` | 기본 `TRUE` — 우리는 호스트 개체를 쓰지 않으므로 `FALSE` |
//! | 7 | 닫기 | `ICoreWebView2Controller::Close` 가 웹뷰와 브라우저 인스턴스를 정리한다 (R0 S-1 실측: 프로세스 7 -> 1) |

use super::{assets, bridge, host, jobs, policy};
use crate::app;
use crate::win;
use std::path::Path;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_PERMISSION_STATE_DENY, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, CreateCoreWebView2EnvironmentWithOptions,
    ICoreWebView2, ICoreWebView2Controller, ICoreWebView2Environment, ICoreWebView2EnvironmentOptions, ICoreWebView2Settings3,
    ICoreWebView2Settings4, ICoreWebView2Settings6, ICoreWebView2Settings8,
};
use webview2_com::{
    CoTaskMemPWSTR, CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, ExecuteScriptCompletedHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler, PermissionRequestedEventHandler,
    WebMessageReceivedEventHandler, WebResourceRequestedEventHandler,
};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, w};

/// 브라우저 인자 (측정으로 정했다 — 2026-11-06, 이 PC, release, 대시보드 열고 25~120초).
///
/// - `--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection`: wry(Tauri)가 넘기는 기본값 — R0 에서 잰 것과 같은 기능.
/// - 외부 통신 끄기 `--disable-background-networking --disable-component-update --disable-sync --no-pings --disable-domain-reliability
///   --disable-client-side-phishing-detection --disable-quic`: 이 인자 없이는 대시보드가 열린 동안 `msedgewebview2.exe` 가 Microsoft 주소
///   (TCP 443·UDP 443)로 연결을 맺었다(우리 코드가 아니라 런타임의 일). 이 인자로는 120초 관찰 동안 연결 0건. pcdeck 은 "앱은 밖으로
///   아무것도 보내지 않는다"(F-00.6)를 지켜야 하므로 런타임의 연결도 막는다.
/// - `--host-resolver-rules="MAP * ~NOTFOUND"`: 모든 호스트 이름 해석을 실패시킨다(우리 페이지는 `WebResourceRequested` 로 메모리에서 내주므로 영향 없음).
///   탐색·`<link rel=preconnect>` 같은 시도는 요청을 막아도 DNS 조회와 TCP 연결(preconnect)이 먼저 나갔다(예: 시도한 호스트 이름이 DNS 에 남고
///   Cloudflare 주소로 연결). 이 규칙으로 같은 시도 뒤 40초 동안 연결 0건·DNS 흔적 0건.
/// - `--disable-gpu`: GPU 프로세스(61 MiB)를 소프트웨어 렌더링으로 바꿔 열린 동안 웹뷰 트리 합계를 115 -> 62 MiB 로 줄인다(본체 포함
///   열린 동안 약 68 MiB, 닫으면 웹뷰 프로세스 0). 대시보드는 글자·표·막대뿐이라 화면 품질 차이가 없다(스크린샷 확인).
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --disable-background-networking --disable-component-update --disable-sync --no-pings --disable-domain-reliability --disable-client-side-phishing-detection --disable-quic --disable-gpu --host-resolver-rules=\"MAP * ~NOTFOUND\"";

fn log(text: &str) {
    app::log(text);
}

/// 짧게 줄인 주소 (events.log 용).
fn short(uri: &str) -> String {
    uri.chars().take(120).collect()
}

fn read_string(f: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> Option<String> {
    let mut p = PWSTR::null();
    f(&mut p).ok()?;
    Some(CoTaskMemPWSTR::from(p).to_string())
}

/// 페이지가 보낸 요청을 **JSON 형태**(`get_WebMessageAsJson` — 문자열 메시지면 그 JSON 문자열 리터럴, IDL: `postMessage('example')` →
/// `L"\"example\""`)로 받아 우리가 직접 풀고, 웹뷰가 준 UTF-16 버퍼(CoTaskMem)는 **0 으로 덮은 뒤** 돌려준다. 문자열이 아닌 메시지
/// (객체·숫자 — JSON 이 `"` 로 시작하지 않음)·형식이 틀린 JSON 은 `None`(예전 `TryGetWebMessageAsString` 의 `E_INVALIDARG` 와 같은 거부).
///
/// 왜 JSON 형태인가(R5-T8c — T8C-RESULT §1): `TryGetWebMessageAsString` 은 런타임이 앱 프로세스 안에서 JSON 을 풀어 비이스케이프
/// 사본(UTF-8·UTF-16)을 자기 할당자에 만들고 지우지 않은 채 놓는다 — `pairing.enter_code` 요청이면 `"code":"<코드>"` 문맥 그대로(덤프
/// A/B 10회 중 7회). JSON 형태는 런타임이 가진 이스케이프된 표현을 그대로 넘기므로 풀린 사본은 우리 버퍼 하나뿐이다. 받은 문자열은
/// 처리한 뒤 호출자가 지운다(`wipe_string`). 재할당 사본이 생기지 않게 결과는 UTF-8 최대 길이(UTF-16 단위 × 3)로 한 번에 잡는다.
fn read_message_wiped(f: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> Option<String> {
    let mut p = PWSTR::null();
    f(&mut p).ok()?;
    let owned = CoTaskMemPWSTR::from(p); // 버릴 때 CoTaskMemFree
    if p.is_null() {
        return None;
    }
    // SAFETY: 성공한 호출이 준 NUL 로 끝나는 UTF-16 문자열 — 해제(owned 버림) 전까지 유효하다.
    let len = unsafe { p.len() };
    // SAFETY: p..p+len 은 이 버퍼(우리 소유 — 호출자가 해제한다)의 글자들.
    let units = unsafe { std::slice::from_raw_parts_mut(p.as_ptr(), len) };
    let s = decode_json_string_utf16(units);
    for u in units.iter_mut() {
        // SAFETY: u 는 유효한 &mut u16.
        unsafe { std::ptr::write_volatile(u, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    drop(owned);
    s
}

/// JSON 문자열 리터럴 하나(앞뒤 JSON 공백 허용)를 UTF-16 단위에서 바로 푼다(RFC 8259 §7). 결과는 처음 잡은 용량(단위 × 3 바이트 —
/// 어떤 이스케이프도 그보다 길게 풀리지 않는다) 안에서만 자란다 — 재할당이 남기는 옛 버퍼가 없다. 짝 없는 대리 단위(날것·`\u` 둘 다)는
/// U+FFFD(예전 `char::decode_utf16` 대체와 같다). 문자열이 아니거나 형식이 틀리면 `None` — 중간에 만든 결과는 지우고 버린다.
fn decode_json_string_utf16(units: &[u16]) -> Option<String> {
    let mut out = String::with_capacity(units.len() * 3);
    let ok = decode_json_string_into(units, &mut out).is_some();
    if ok {
        Some(out)
    } else {
        pcdeck_core::peers::crypto::wipe_string(&mut out);
        None
    }
}

fn decode_json_string_into(units: &[u16], out: &mut String) -> Option<()> {
    const REPL: char = char::REPLACEMENT_CHARACTER;
    let is_ws = |u: u16| matches!(u, 0x20 | 0x09 | 0x0A | 0x0D);
    let hex4 = |i: usize| -> Option<u16> {
        let mut v: u16 = 0;
        for k in 0..4 {
            let d = char::from_u32(u32::from(*units.get(i + k)?))?.to_digit(16)?;
            v = (v << 4) | u16::try_from(d).ok()?;
        }
        Some(v)
    };
    let mut i = 0;
    while units.get(i).is_some_and(|u| is_ws(*u)) {
        i += 1;
    }
    if units.get(i) != Some(&0x22) {
        return None;
    }
    i += 1;
    loop {
        let u = *units.get(i)?;
        i += 1;
        match u {
            0x22 => break,
            0x00..=0x1F => return None, // JSON 문자열 안 날것 제어 문자 금지
            0x5C => {
                let e = *units.get(i)?;
                i += 1;
                let ch = match e {
                    0x22 => '"',
                    0x5C => '\\',
                    0x2F => '/',
                    0x62 => '\u{8}',
                    0x66 => '\u{c}',
                    0x6E => '\n',
                    0x72 => '\r',
                    0x74 => '\t',
                    0x75 => {
                        let cu = hex4(i)?;
                        i += 4;
                        match cu {
                            0xD800..=0xDBFF => {
                                // 바로 뒤가 `\uDC00`~`\uDFFF` 면 한 글자로.
                                let lo = if units.get(i) == Some(&0x5C) && units.get(i + 1) == Some(&0x75) {
                                    hex4(i + 2).filter(|lo| (0xDC00..=0xDFFF).contains(lo))
                                } else {
                                    None
                                };
                                match lo {
                                    Some(lo) => {
                                        i += 6;
                                        char::from_u32(0x10000 + ((u32::from(cu) - 0xD800) << 10) + (u32::from(lo) - 0xDC00))?
                                    }
                                    None => REPL,
                                }
                            }
                            0xDC00..=0xDFFF => REPL,
                            _ => char::from_u32(u32::from(cu))?,
                        }
                    }
                    _ => return None,
                };
                out.push(ch);
            }
            0xD800..=0xDBFF => match units.get(i) {
                Some(&lo) if (0xDC00..=0xDFFF).contains(&lo) => {
                    i += 1;
                    out.push(char::from_u32(0x10000 + ((u32::from(u) - 0xD800) << 10) + (u32::from(lo) - 0xDC00))?);
                }
                _ => out.push(REPL),
            },
            0xDC00..=0xDFFF => out.push(REPL),
            _ => out.push(char::from_u32(u32::from(u))?),
        }
    }
    while units.get(i).is_some_and(|u| is_ws(*u)) {
        i += 1;
    }
    (i == units.len()).then_some(())
}

/// 문자열 한 건을 페이지로. 넘기는 UTF-16 버퍼는 우리가 만들고 호출 뒤 0 으로 덮는다(`HSTRING` 은 덮을 수 없다 — R5-T8b, T8
/// 발견 1). 웹뷰가 이 호출 안에서 만드는 사본은 런타임 몫이다(사양 §6.6 I-P1 잔여 — WebView2 와 같은 등급).
fn post_wiped(wv: &ICoreWebView2, text: &str) -> windows::core::Result<()> {
    let mut wide: Vec<u16> = Vec::with_capacity(text.len() + 1);
    wide.extend(text.encode_utf16());
    wide.push(0);
    // SAFETY: wide 는 NUL 로 끝나고 호출이 끝날 때까지 살아 있다.
    let r = unsafe { wv.PostWebMessageAsString(PCWSTR::from_raw(wide.as_ptr())) };
    pcdeck_core::peers::crypto::wipe_wide(&mut wide);
    r
}

/// 열기 순서: 환경 -> 컨트롤러 -> 설정·핸들러 -> 탐색. 각 단계 완료 통지는 메시지 루프로 온다.
pub(super) fn start(_hwnd: HWND, generation: u64, root: &Path, tab: &'static str) {
    let user_data = root.join("webview2");
    let _ = std::fs::create_dir_all(&user_data);
    let options = CoreWebView2EnvironmentOptions::default();
    unsafe { options.set_additional_browser_arguments(BROWSER_ARGS.to_string()) };
    // 외부 통신을 줄이는 공식 환경 옵션(R5-T8b, T8 발견 2 — learn.microsoft.com 원문 대조, 2026-11-18):
    // - IsCustomCrashReportingEnabled = TRUE: "Windows won't send crash data to Microsoft endpoint"(ICoreWebView2EnvironmentOptions3).
    //   기본 FALSE 면 OS 동의 설정을 따른다(data-privacy: 충돌 시 미니덤프를 Microsoft 로 보냄).
    // - EnableTrackingPrevention = FALSE: "if the app only renders content in the WebView2 that is known to be safe"(…Options5) —
    //   우리 웹뷰는 앱이 메모리에서 내주는 자기 화면만 그리고 외부 탐색을 막는다. 관련 코드를 건너뛴다.
    // - AllowSingleSignOnUsingOSPrimaryAccount = FALSE(R5-T8c): 문서 기본값과 같고 webview2-com 0.39.1 의 `Default` 도 false 지만, 계정
    //   인증 구성요소가 올라오는 것이 관찰돼(T8C-RESULT §2) 뜻을 코드에 적어 둔다(ICoreWebView2EnvironmentOptions). 이 값도, InPrivate
    //   컨트롤러(`ICoreWebView2ControllerOptions::put_IsInPrivateModeEnabled`)도 그 연결을 막지 못했다(T8C-RESULT §2 — 실측).
    unsafe {
        options.set_is_custom_crash_reporting_enabled(true);
        options.set_enable_tracking_prevention(false);
        options.set_allow_single_sign_on_using_os_primary_account(false);
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, env| {
        on_environment(generation, tab, result, env);
        Ok(())
    }));
    let r = unsafe {
        CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &HSTRING::from(user_data.as_os_str()), &options, &handler)
    };
    if let Err(e) = r {
        log(&format!("dashboard-webview2-env-failed {e}"));
        fail_open(generation, "native.tray.webview.start");
    }
}

/// 웹뷰를 만들 수 없는 PC (런타임 없음 등): 창에 이유를 알리지 못하므로 창을 닫고 트레이 말풍선으로 알린다.
fn fail_open(generation: u64, why_key: &'static str) {
    if super::current_hwnd(generation).is_some() {
        super::close();
    }
    let _ = app::with(|a| {
        if let Some(t) = a.tray.as_mut() {
            t.warn("pcdeck", &crate::ui_text::format("native.tray.dash_failed", &[("why", crate::ui_text::text(why_key))]));
        }
    });
}

fn on_environment(generation: u64, tab: &'static str, result: windows::core::Result<()>, env: Option<ICoreWebView2Environment>) {
    // 환경이 준비되기 전에 닫혔으면 아무것도 붙이지 않고 놓는다.
    let Some(hwnd) = super::current_hwnd(generation) else {
        log("dashboard-webview2-env-ready after close (released)");
        return;
    };
    let env = match (result, env) {
        (Ok(()), Some(e)) => e,
        (r, _) => {
            log(&format!("dashboard-webview2-env-failed {r:?}"));
            fail_open(generation, "native.tray.webview.env");
            return;
        }
    };
    super::with_dash(|d| d.env = Some(env.clone()));
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, controller| {
        on_controller(generation, tab, result, controller);
        Ok(())
    }));
    if let Err(e) = unsafe { env.CreateCoreWebView2Controller(hwnd, &handler) } {
        log(&format!("dashboard-webview2-controller-failed {e}"));
        fail_open(generation, "native.tray.webview.controller");
    }
}

fn on_controller(generation: u64, tab: &'static str, result: windows::core::Result<()>, controller: Option<ICoreWebView2Controller>) {
    let Some(hwnd) = super::current_hwnd(generation) else {
        if let Some(c) = controller {
            let _ = unsafe { c.Close() };
        }
        log("dashboard-webview2-controller-ready after close (closed)");
        return;
    };
    let controller = match (result, controller) {
        (Ok(()), Some(c)) => c,
        (r, _) => {
            log(&format!("dashboard-webview2-controller-failed {r:?}"));
            fail_open(generation, "native.tray.webview.controller");
            return;
        }
    };
    let webview = match unsafe { controller.CoreWebView2() } {
        Ok(w) => w,
        Err(e) => {
            log(&format!("dashboard-webview2-core-failed {e}"));
            let _ = unsafe { controller.Close() };
            fail_open(generation, "native.tray.webview.open");
            return;
        }
    };
    unsafe {
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let _ = controller.SetBounds(rc);
        let _ = controller.SetIsVisible(true);
    }
    configure(&webview);
    install_handlers(&webview);
    let pid = {
        let mut pid = 0u32;
        let _ = unsafe { webview.BrowserProcessId(&mut pid) };
        pid
    };
    let nav = unsafe { webview.Navigate(&HSTRING::from(policy::page_url(tab))) };
    log(&format!("dashboard-webview2-ready browser_pid={pid} navigate_ok={}", nav.is_ok()));
    super::with_dash(|d| {
        d.controller = Some(controller);
        d.webview = Some(webview);
    });
}

/// 설정 (근거 표의 5·6). 개발 중(debug 빌드)에는 개발자 도구·메뉴·가속 키를 남긴다.
fn configure(webview: &ICoreWebView2) {
    let Ok(settings) = (unsafe { webview.Settings() }) else {
        log("dashboard-webview2-settings-failed");
        return;
    };
    let release = !cfg!(debug_assertions);
    unsafe {
        let _ = settings.SetIsScriptEnabled(true);
        let _ = settings.SetIsWebMessageEnabled(true);
        let _ = settings.SetAreHostObjectsAllowed(false);
        let _ = settings.SetAreDefaultScriptDialogsEnabled(false);
        let _ = settings.SetIsStatusBarEnabled(false);
        let _ = settings.SetIsZoomControlEnabled(false);
        let _ = settings.SetIsBuiltInErrorPageEnabled(false);
        let _ = settings.SetAreDevToolsEnabled(!release);
        let _ = settings.SetAreDefaultContextMenusEnabled(!release);
        if let Ok(s) = settings.cast::<ICoreWebView2Settings3>() {
            let _ = s.SetAreBrowserAcceleratorKeysEnabled(!release);
        }
        if let Ok(s) = settings.cast::<ICoreWebView2Settings4>() {
            let _ = s.SetIsPasswordAutosaveEnabled(false);
            let _ = s.SetIsGeneralAutofillEnabled(false);
        }
        if let Ok(s) = settings.cast::<ICoreWebView2Settings6>() {
            let _ = s.SetIsSwipeNavigationEnabled(false);
        }
        // SmartScreen(평판 확인) 끄기 — 공식 API(R5-T8b, T8 발견 2). 브라우저 인자 `msSmartScreenProtection` 끄기와 별개로, 이 값의
        // 기본은 TRUE 이고 탐색·ExecuteScript 때 같은 사용자 데이터 폴더의 모든 웹뷰에 적용된다(learn.microsoft.com
        // ICoreWebView2Settings8::put_IsReputationCheckingRequired). 우리 페이지는 메모리에서 내주는 자기 화면뿐이라 평판 확인 대상이 없다.
        if let Ok(s) = settings.cast::<ICoreWebView2Settings8>() {
            let _ = s.SetIsReputationCheckingRequired(false);
        }
    }
    log(&format!("dashboard-webview2-settings release_hardening={release}"));
}

fn install_handlers(webview: &ICoreWebView2) {
    let mut token = 0i64;
    unsafe {
        // 탐색 차단 (앱 주소만)
        let _ = webview.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    let uri = read_string(|p| args.Uri(p)).unwrap_or_default();
                    if !policy::navigation_allowed(&uri) {
                        let _ = args.SetCancel(true);
                        log(&format!("dashboard-navigation-blocked uri={}", short(&uri)));
                    }
                }
                Ok(())
            })),
            &mut token,
        );
        // 새 창 차단
        let _ = webview.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    let uri = read_string(|p| args.Uri(p)).unwrap_or_default();
                    let _ = args.SetHandled(true);
                    log(&format!("dashboard-new-window-blocked uri={}", short(&uri)));
                }
                Ok(())
            })),
            &mut token,
        );
        // 권한 요청(카메라·위치·알림 …) 전부 거부
        let _ = webview.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                    log("dashboard-permission-denied");
                }
                Ok(())
            })),
            &mut token,
        );
        let _ = webview.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(|_, _| {
                // 준비 전에 들어온 탭 요청(`open_named`)이 있으면 지금 보낸다 — 빌림이 끝난 뒤에. 페이지의 message 리스너는
                // 본문 끝의 동기 스크립트(bridge.js·main.js)가 load 전에 달아 두므로 이 시점에는 받을 곳이 있다
                let pending = super::with_dash(super::Dash::mark_page_ready).flatten();
                log(&format!("dashboard-page-loaded pending_tab={}", pending.unwrap_or("-")));
                if let Some(tab) = pending {
                    super::push_navigate(tab);
                }
                Ok(())
            })),
            &mut token,
        );
        // 자원 요청: 우리 파일은 메모리에서, 나머지는 403
        let _ = webview.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);
        let _ = webview.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    on_resource_requested(&args);
                }
                Ok(())
            })),
            &mut token,
        );
        // 웹 메시지 (IF-09)
        let _ = webview.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(|sender, args| {
                if let (Some(sender), Some(args)) = (sender, args) {
                    on_web_message(&sender, &args);
                }
                Ok(())
            })),
            &mut token,
        );
    }
}

fn on_resource_requested(args: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2WebResourceRequestedEventArgs) {
    let Ok(request) = (unsafe { args.Request() }) else { return };
    let uri = read_string(|p| unsafe { request.Uri(p) }).unwrap_or_default();
    let method = read_string(|p| unsafe { request.Method(p) }).unwrap_or_default();
    let (status, reason, headers, body): (i32, &str, String, &[u8]) = match assets::serve(&uri, &method) {
        assets::Served::File(a) => (200, "OK", assets::headers_for(a.mime), a.body),
        assets::Served::NotFound => (404, "Not Found", assets::blocked_headers(), b"not found"),
        assets::Served::MethodNotAllowed => (405, "Method Not Allowed", assets::blocked_headers(), b"method not allowed"),
        assets::Served::Blocked => {
            log(&format!("dashboard-request-blocked {method} {}", short(&uri)));
            (403, "Forbidden", assets::blocked_headers(), b"blocked")
        }
    };
    let Some(env) = super::with_dash(|d| d.env.clone()).flatten() else { return };
    let stream = unsafe { SHCreateMemStream(Some(body)) };
    let Some(stream) = stream else { return };
    let response = unsafe {
        env.CreateWebResourceResponse(&stream, status, &HSTRING::from(reason), &HSTRING::from(headers))
    };
    if let Ok(response) = response {
        let _ = unsafe { args.SetResponse(&response) };
    }
}

fn on_web_message(sender: &ICoreWebView2, args: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2WebMessageReceivedEventArgs) {
    let source = read_string(|p| unsafe { args.Source(p) }).unwrap_or_default();
    if !policy::message_source_allowed(&source) {
        log(&format!("dashboard-message-refused source={}", short(&source)));
        return;
    }
    // 문자열이 아닌 메시지(JSON 이 문자열 리터럴이 아님)는 거부 — 우리 다리는 문자열 한 건 = 요청 한 건이다(R5-T8c: JSON 형태로 받아 직접 푼다)
    let Some(mut text) = read_message_wiped(|p| unsafe { args.WebMessageAsJson(p) }) else {
        log("dashboard-message-refused non-string message");
        return;
    };
    let routed = bridge::route(&text, &mut host::AppHost);
    // 요청 원문을 지운다(코드가 든 요청일 수 있다 — R5-T8b, T8 발견 1). 해석된 명령은 `CodeArg` 로 따로 들고 버릴 때 지운다.
    pcdeck_core::peers::crypto::wipe_string(&mut text);
    let mut reply = match routed {
        bridge::Routed::Reply(r) => r,
        // 모드 명령: 엔진이 몇 초 걸릴 수 있어 작업 스레드에서 돌리고, 응답은 화면 스레드로 되돌아온다(jobs.rs)
        bridge::Routed::Mode(job) => {
            let Some((generation, hwnd)) = super::with_dash(|d| (d.generation, d.hwnd)) else { return };
            match jobs::submit(job, generation, win::raw(hwnd)) {
                None => return,
                Some(immediate) => immediate,
            }
        }
        // 적용·되돌리기 등: 앱의 모드 작업 스레드로(막대·패널과 같은 줄). 응답은 화면 스레드에서, 나중에 온다
        bridge::Routed::App { id, command } => {
            let Some(generation) = super::with_dash(|d| d.generation) else { return };
            crate::links::mode_request(command, Box::new(move |r| post_mode_reply(generation, id, r)));
            return;
        }
    };
    if let Err(e) = post_wiped(sender, &reply) {
        log(&format!("dashboard-reply-failed {e}"));
    }
    pcdeck_core::peers::crypto::wipe_string(&mut reply);
}

/// 앱 작업 스레드가 끝낸 모드 동작의 응답을 페이지로 (그 요청을 보낸 창이 아직 열려 있을 때만 — 창 세대로 거른다).
fn post_mode_reply(generation: u64, id: i64, r: Result<pcdeck_core::ipc::ModePayload, pcdeck_core::error::CoreError>) {
    if super::with_dash(|d| d.generation) != Some(generation) {
        log(&format!("dashboard-mode-reply-dropped id={id} (window changed)"));
        return;
    }
    let text = match r {
        Ok(p) => pcdeck_core::ipc::Response::ok(id, pcdeck_core::ipc::Payload::Mode(p)).to_json(),
        Err(e) => pcdeck_core::ipc::Response::error(Some(id), e).to_json(),
    };
    post_to_page(&text);
}

/// 열려 있는 페이지에 문자열 한 건 푸시 (페이지가 아직 안 떴으면 버림).
pub(super) fn post_to_page(text: &str) {
    let Some(Some(wv)) = super::with_dash(|d| d.webview.clone()) else { return };
    if let Err(e) = post_wiped(&wv, text) {
        log(&format!("dashboard-push-failed {e}"));
    }
}

/// 시험 전용: 페이지에서 자바스크립트를 실행하고 결과(JSON 문자열)를 events.log 에 남긴다.
pub(super) fn eval(js: &str) {
    let Some(Some(wv)) = super::with_dash(|d| d.webview.clone()) else {
        log("dashboard-eval-failed the dashboard is not open");
        return;
    };
    let handler = ExecuteScriptCompletedHandler::create(Box::new(|result, json| {
        log(&format!("dashboard-eval result={json} ok={}", result.is_ok()));
        Ok(())
    }));
    if let Err(e) = unsafe { wv.ExecuteScript(&HSTRING::from(js), &handler) } {
        log(&format!("dashboard-eval-failed {e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::decode_json_string_utf16 as dec;

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// R5-T8c: `get_WebMessageAsJson` 의 문자열 리터럴을 직접 푼다 — 이스케이프 전부, `\u` 대리 쌍, 날것 비 ASCII·대리 쌍, 짝 없는 대리
    /// 단위는 U+FFFD, 문자열이 아니거나 틀린 형식은 None, 결과 용량은 처음 잡은 그대로(재할당 없음).
    #[test]
    fn decodes_json_string_literal_from_utf16() {
        let req = r#"{"v":1,"id":24,"cmd":"pairing.enter_code","args":{"code":"012345"}}"#;
        let lit = format!("\"{}\"", req.replace('\\', "\\\\").replace('"', "\\\""));
        assert_eq!(dec(&w(&lit)).as_deref(), Some(req), "요청 봉투 왕복");
        assert_eq!(dec(&w(r#""a\"b\\c\/d\b\f\n\r\t""#)).as_deref(), Some("a\"b\\c/d\u{8}\u{c}\n\r\t"));
        assert_eq!(dec(&w(r#""\uD55C\uAE00 \u0041""#)).as_deref(), Some("한글 A"), "BMP 이스케이프");
        assert_eq!(dec(&w(r#""\uD83D\uDE00""#)).as_deref(), Some("\u{1F600}"), "이스케이프 대리 쌍");
        assert_eq!(dec(&w("\"한글 \u{1F600}\"")).as_deref(), Some("한글 \u{1F600}"), "날것 비 ASCII·대리 쌍");
        assert_eq!(dec(&w(r#""x\uD83Dy""#)).as_deref(), Some("x\u{FFFD}y"), "짝 없는 앞 대리 이스케이프");
        assert_eq!(dec(&w(r#""\uDE00""#)).as_deref(), Some("\u{FFFD}"), "짝 없는 뒤 대리 이스케이프");
        let mut lone = w("\"a");
        lone.push(0xD83D);
        lone.extend(w("b\""));
        assert_eq!(dec(&lone).as_deref(), Some("a\u{FFFD}b"), "짝 없는 날것 대리");
        assert_eq!(dec(&w(" \r\n\t\"ok\" ")).as_deref(), Some("ok"), "앞뒤 JSON 공백");
        assert_eq!(dec(&w(r#""""#)).as_deref(), Some(""));
        for bad in [r#"{"a":"b"}"#, "1.2", "null", r#""unterminated"#, r#""a"x"#, r#""\x""#, r#""\u12G4""#, r#""\u12""#, "", " "] {
            assert_eq!(dec(&w(bad)), None, "{bad:?}");
        }
        assert_eq!(dec(&w("\"a\u{1}b\"")), None, "날것 제어 문자");
        // 용량: 처음 잡은 단위 × 3 그대로(자라며 옮겨 간 옛 버퍼가 없다).
        let units = w(&lit);
        let got = dec(&units).unwrap();
        assert_eq!(got.capacity(), units.len() * 3);
    }
}
