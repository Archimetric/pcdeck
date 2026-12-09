//! 일정 파일 받기 (SPEC-R7 S4 §4.5) — **pcdeck 에서 밖으로 HTTPS 요청을 하는 유일한 파일**. 금지 호출 검사
//! (`tools/check_forbidden_calls.py` 네트워크 묶음)의 허용 위치가 이 파일 하나다.
//!
//! ## 요청 모양
//! WinHTTP 동기 모드, `GET` 한 번, 호스트 `calendar.google.com:443`(주소 검사가 이 값만 통과시킨다 — 요청 직전에 다시 검사),
//! 머리말 `User-Agent: pcdeck`(버전·기기 정보 없음)·`Accept: text/calendar`, 본문 없음. 그 밖의 식별 정보 없음.
//!
//! ## 공식 문서 대조 (learn.microsoft.com, 2026-11-19 — 결과 노트 evidence)
//! - `WinHttpOpen`: 사용자 에이전트 = `pszAgentW`. 접근 형식 **`WINHTTP_ACCESS_TYPE_NO_PROXY`** — "Resolves all host names directly
//!   without a proxy". 보안 검토 S4-05 의 CTO 결정([위임] 2026-11-19): 프록시 자동 설정(PAC 스크립트·WPAD)이 경로까지 든 비공개 주소를
//!   받는지 확인되지 않았으므로 프록시를 쓰지 않는다 — **직접 연결만**. 프록시가 필수인 망에서는 읽지 못한다(상태 줄 "구글 캘린더에
//!   연결하지 못했습니다"). 자동 탐지가 없으므로 그 시간도 15초 상한 밖에 남지 않는다. 다른 형식일 때 프록시 이름·우회 목록은 NULL
//!   이어야 한다. `dwFlags` 0 = 동기.
//! - `WinHttpConnect(session, 서버 이름, 포트, 0)` — 실패면 NULL.
//! - `WinHttpOpenRequest`: 동사 `GET`, 버전 NULL = HTTP/1.1, 참조 NULL, 받는 형식 = NULL 로 끝나는 문자열 포인터 배열
//!   (`text/calendar` → `Accept` 머리말), 플래그 `WINHTTP_FLAG_SECURE`("Uses secure transaction semantics … SSL/TLS")·
//!   `WINHTTP_FLAG_REFRESH`(프록시 캐시 대신 원 서버). 경로 이스케이프 플래그는 쓰지 않는다 — 기본은 "all unsafe characters except
//!   the percent symbol are converted", 주소 검사가 경로를 비예약 글자·`%XX` 로 좁혀 둔다.
//! - `WinHttpSetOption`:
//!   - `WINHTTP_OPTION_REDIRECT_POLICY = WINHTTP_OPTION_REDIRECT_POLICY_NEVER` — "Redirects are never followed. The 30x status is
//!     returned to the application." → 3xx = 실패.
//!   - `WINHTTP_OPTION_DISABLE_FEATURE = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION` —
//!     "should only be passed to WinHttpSetOption on request handles after the request handle is created with WinHttpOpenRequest, and
//!     before the request is sent". 쿠키·자동 인증 끔(넘김도 이중으로 끔).
//!   - `WINHTTP_OPTION_AUTOLOGON_POLICY = WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH` — "Default credentials are not used"(프록시가 기본
//!     자격 증명을 요구해도 보내지 않는다).
//!   - `WINHTTP_OPTION_SECURE_PROTOCOLS` = TLS 1.2 | TLS 1.3 — 기본값은 OS 마다 다르다("Windows 10, and Windows 8.1. By default, only
//!     SSL3, TLS1.0, TLS1.1, and TLS1.2"). TLS 1.3 값을 모르는 옛 시스템이 거부하면 TLS 1.2 만으로 다시 건다(세션 핸들 전용 옵션).
//!   - `WINHTTP_OPTION_CONNECT_RETRIES = 1` — 기본 5회, "the connect timeout … for each individual connection" 이라 시간 상한 계산에
//!     넣으려면 1회로 묶어야 한다.
//!   - `WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT` — 응답 머리말 전체 대기(기본 90초). "checked only when data is received … the delay …
//!     could be as large as the timeout value set using the dwReceiveTimeout" → 상한 계산에 받기 시간 제한을 한 번 더 넣는다.
//!   - `WINHTTP_OPTION_RECEIVE_TIMEOUT` — 본문 읽기 한 번마다 **남은 시간**으로 다시 건다(전체 15초 마감).
//!   - 인증서 오류 무시 옵션(`WINHTTP_OPTION_SECURITY_FLAGS` 의 `SECURITY_FLAG_IGNORE_*`)은 쓰지 않는다 — 기본 검증 그대로.
//! - `WinHttpSetTimeouts(이름 풀이, 연결, 보내기, 받기)` — 단위 ms, 이름 풀이 기본 0 = 무한, 연결 기본 60초, 보내기·받기 30초.
//! - `WinHttpSendRequest(req, 추가 머리말 없음, 본문 없음, 0, 0, 0)` → `WinHttpReceiveResponse(req, NULL)` — "When
//!   WinHttpReceiveResponse completes successfully, the status code and response headers have been received".
//! - `WinHttpQueryHeaders(WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER)` — 상태 번호를 DWORD 로.
//! - `WinHttpReadData` — "If you are using WinHttpReadData synchronously, and the return value is TRUE and the number of bytes read is
//!   zero, the transfer has been completed". 읽기 버퍼는 WinHTTP 내부 버퍼(8 KB) 이상 — 16 KiB.
//! - `WinHttpCloseHandle` — 요청 → 연결 → 세션 순으로 **이 스레드에서** 닫는다. "An application should never call WinHttpCloseHandle
//!   on a synchronous request" (다른 스레드에서 진행 중인 동기 요청을 닫지 말라) → 끔·지움은 작업 스레드가 결과를 버리는 방식
//!   (세대 번호, `service.rs`)으로 처리하고 이 파일은 핸들을 다른 스레드에 내주지 않는다.
//! - 오류 `ERROR_WINHTTP_TIMEOUT`(12002) → 시간 초과.
//!
//! ## 시간 상한 15초
//! 단계별 시간 제한 합 = 이름 풀이 2,000 + 연결 3,000(재시도 1회) + 보내기 2,500 + 받기 3,500 + 머리말 대기 3,500 = 14,500 ms.
//! 본문 읽기는 단조 시계 마감(시작 + 15초)까지 남은 시간만 받기 시간 제한으로 걸고 읽기 사이마다 마감을 본다.
//! 남는 한계(보고): TLS 인증서 해지 확인은 기본대로 꺼 둔다(켜면 인증 기관으로 가는 새 연결이 생겨 "밖으로 한 곳" 원칙과 시간 상한을
//! 깬다 — 보안 검토가 받아들인 위험).
//!
//! ## 보내지 않는 확인 (S4-06)
//! [`probe_setup`](시험 기능 `test-calendar` 에서만)은 세션·연결·요청 핸들을 열고 위 옵션을 모두 건 뒤 **보내지 않고 닫는다**. 문서상
//! 이름 풀이·연결은 보내기에서 일어난다 — `WinHttpSendRequest` 만 `ERROR_WINHTTP_NAME_NOT_RESOLVED` 를 돌려줄 수 있고 진행 알림
//! `RESOLVING_NAME`·`CONNECTING_TO_SERVER` 도 보내기의 것이다. `WinHttpConnect` 는 "specifies the target HTTP server", `WinHttpOpenRequest`
//! 는 "creates a new HTTP request handle and stores the specified parameters in that handle" — 둘 다 이름 풀이 오류가 없다.
//!
//! ## 본문 상한 8 MiB
//! 읽는 동안 센다 — 넘으면 그때까지 받은 바이트를 지우고 [`FetchError::TooLarge`].

use super::url::{self, Address};
use crate::claude::receiver::sec::win32_of;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Networking::WinHttp::{
    ERROR_WINHTTP_TIMEOUT, INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
    WINHTTP_DISABLE_AUTHENTICATION, WINHTTP_DISABLE_COOKIES, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_REFRESH, WINHTTP_FLAG_SECURE,
    WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3, WINHTTP_OPTION_AUTOLOGON_POLICY,
    WINHTTP_OPTION_CONNECT_RETRIES, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT,
    WINHTTP_OPTION_RECEIVE_TIMEOUT, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
    WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts,
};
use windows::core::{PCWSTR, w};

/// 본문 상한(SPEC "8 MiB").
pub const MAX_BODY: usize = 8 * 1024 * 1024;
/// 전체 시간 상한(SPEC "15초").
pub const TOTAL: Duration = Duration::from_secs(15);
const RESOLVE_MS: i32 = 2_000;
const CONNECT_MS: i32 = 3_000;
const SEND_MS: i32 = 2_500;
const RECEIVE_MS: i32 = 3_500;
const HEADERS_MS: u32 = 3_500;
/// 단계 시간 제한의 합(시험이 15초 이하인지 본다).
pub const PHASE_SUM_MS: u64 = (RESOLVE_MS + CONNECT_MS + SEND_MS + RECEIVE_MS) as u64 + HEADERS_MS as u64;
const READ_CHUNK: usize = 16 * 1024;
/// 마감까지 이보다 적게 남으면 더 읽지 않고 시간 초과로 끝낸다.
const MIN_LEFT: Duration = Duration::from_millis(50);

/// 받기 실패. 사용자 문구는 [`FetchError::reason_ko`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchError {
    /// 요청 직전 주소 검사에서 떨어짐 — 네트워크 호출 0
    Rejected,
    /// 3xx — 넘김을 따라가지 않는다
    Redirect(u16),
    /// 403·404·410 — 주소가 더 이상 맞지 않음
    Gone(u16),
    /// 그 밖의 상태 번호
    Status(u16),
    /// 본문 8 MiB 초과
    TooLarge,
    /// 15초 마감·WinHTTP 시간 초과
    Timeout,
    /// 그 밖의 연결 실패(Win32·WinHTTP 오류 번호)
    Network(u32),
}

/// 03 `[R7 S4]` 사유 문구의 키(문구 표 `resp_calendar.rs` — 한국어 열이 03 원문).
pub mod reason_key {
    pub const GONE: &str = "calendar.reason.gone";
    pub const TOO_LARGE: &str = "calendar.reason.too_large";
    pub const CONNECT: &str = "calendar.reason.connect";
}

impl FetchError {
    /// 상태 번호 → 결과(200 만 성공).
    pub fn from_status(code: u16) -> Option<FetchError> {
        match code {
            200 => None,
            300..=399 => Some(FetchError::Redirect(code)),
            403 | 404 | 410 => Some(FetchError::Gone(code)),
            _ => Some(FetchError::Status(code)),
        }
    }

    /// 사유 문구 키.
    pub fn reason_key(self) -> &'static str {
        match self {
            FetchError::Gone(_) => reason_key::GONE,
            FetchError::TooLarge => reason_key::TOO_LARGE,
            _ => reason_key::CONNECT,
        }
    }

    /// 사유 문구(한국어).
    pub fn reason_ko(self) -> &'static str {
        crate::i18n::ko(self.reason_key())
    }

    /// 진단용 짧은 이름(주소·본문 없음).
    pub fn code(self) -> &'static str {
        match self {
            FetchError::Rejected => "rejected",
            FetchError::Redirect(_) => "redirect",
            FetchError::Gone(_) => "gone",
            FetchError::Status(_) => "status",
            FetchError::TooLarge => "too_large",
            FetchError::Timeout => "timeout",
            FetchError::Network(_) => "network",
        }
    }
}

/// 일정 파일을 가져오는 쪽. 운영 = [`SystemFetcher`]. 시험 가짜는 `tests/` 에만 있고, 그것을 넣는 생성자는 cargo 기능
/// `test-calendar` 로만 열린다(`service.rs`).
pub trait Fetcher: Send {
    fn fetch(&mut self, address: &Address) -> Result<Vec<u8>, FetchError>;
}

/// 이 프로세스가 연 WinHTTP 세션 수(진단·시험 — "거부된 주소는 네트워크 호출 0" 을 센다).
static SESSIONS: AtomicU64 = AtomicU64::new(0);

/// 지금까지 연 세션 수.
pub fn sessions_opened() -> u64 {
    SESSIONS.load(Ordering::Relaxed)
}

/// 운영 가져오기(WinHTTP). 이 모듈 밖에서는 `service` 만 쓴다(S4-08 — 앱 코드가 설정을 거치지 않고 요청하는 길을 만들지 않는다).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct SystemFetcher;

impl Fetcher for SystemFetcher {
    fn fetch(&mut self, address: &Address) -> Result<Vec<u8>, FetchError> {
        fetch(address)
    }
}

/// 핸들 하나 — drop 에서 이 스레드가 닫는다.
struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: 이 구조체가 유일한 소유자이고 한 번만, 그 핸들을 쓰던 스레드에서 닫는다(진행 중인 호출 없음).
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn set_dword(h: &Handle, option: u32, value: u32) -> Result<(), u32> {
    let bytes = value.to_ne_bytes();
    // SAFETY: h 는 열린 핸들, 버퍼는 DWORD 4바이트(옵션 표의 자료형 DWORD).
    unsafe { WinHttpSetOption(Some(h.0.cast_const()), option, Some(&bytes)) }.map_err(|e| win32_of(&e))
}

fn net_err(code: u32) -> FetchError {
    if code == ERROR_WINHTTP_TIMEOUT { FetchError::Timeout } else { FetchError::Network(code) }
}

fn last(e: &windows::core::Error) -> FetchError {
    net_err(win32_of(e))
}

/// 글자 주소를 검사하고 받는다. 검사에서 떨어지면 세션을 열지 않고 [`FetchError::Rejected`] — 시험이 [`sessions_opened`] 로 확인한다.
/// 시험 기능 `test-calendar` 에서만(S4-08).
#[cfg(feature = "test-calendar")]
pub fn fetch_text(text: &str) -> Result<Vec<u8>, FetchError> {
    let a = url::check(text).map_err(|_| FetchError::Rejected)?;
    fetch(&a)
}

/// 주소 하나를 받는다(작업 스레드에서 — 최대 15초 막힘). 주소를 **다시 검사**하고, 통과하지 못하면 WinHTTP 를 열지 않는다.
fn fetch(address: &Address) -> Result<Vec<u8>, FetchError> {
    match url::check(address.expose()) {
        Ok(again) if again == *address => {}
        _ => return Err(FetchError::Rejected),
    }
    let deadline = Instant::now() + TOTAL;
    let mut path: Vec<u16> = address.path().encode_utf16().chain(std::iter::once(0)).collect();
    let r = request(&path, deadline);
    crate::peers::crypto::wipe_wide(&mut path);
    r
}

/// 열고 옵션을 다 건 요청(아직 보내지 않음). 필드 순서대로 닫힌다 — 요청 → 연결 → 세션.
struct Prepared {
    req: Handle,
    _connect: Handle,
    _session: Handle,
}

/// 보내지 않는 확인(S4-06, 시험 기능 `test-calendar` 에서만): 세션·연결·요청을 열고 운영과 **같은 함수로** 옵션을 모두 건 뒤 보내지 않고
/// 닫는다. 경로는 비밀이 아닌 고정 값. 네트워크 요청 0(모듈 머리 "보내지 않는 확인").
#[cfg(feature = "test-calendar")]
pub fn probe_setup() -> Result<(), FetchError> {
    let path: Vec<u16> = "/calendar/ical/probe.ics".encode_utf16().chain(std::iter::once(0)).collect();
    open_request(&path).map(drop)
}

fn open_request(path: &[u16]) -> Result<Prepared, FetchError> {
    SESSIONS.fetch_add(1, Ordering::Relaxed);
    // SAFETY: 상수 NUL 끝 문자열, 프록시 이름·우회 목록 NULL(NO_PROXY 형식), 동기(0).
    let session = Handle(unsafe { WinHttpOpen(w!("pcdeck"), WINHTTP_ACCESS_TYPE_NO_PROXY, PCWSTR::null(), PCWSTR::null(), 0) });
    if session.0.is_null() {
        return Err(FetchError::Network(last_error()));
    }
    if set_dword(&session, WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3).is_err() {
        set_dword(&session, WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2).map_err(net_err)?;
    }
    set_dword(&session, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER).map_err(net_err)?;
    set_dword(&session, WINHTTP_OPTION_CONNECT_RETRIES, 1).map_err(net_err)?;
    set_dword(&session, WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, HEADERS_MS).map_err(net_err)?;
    // SAFETY: 열린 세션 핸들, 음수 아닌 값.
    unsafe { WinHttpSetTimeouts(session.0, RESOLVE_MS, CONNECT_MS, SEND_MS, RECEIVE_MS) }.map_err(|e| last(&e))?;
    // SAFETY: 열린 세션, 상수 호스트(주소 검사가 이 호스트만 통과시킨다), 443, 예약 0.
    let connect = Handle(unsafe { WinHttpConnect(session.0, w!("calendar.google.com"), INTERNET_DEFAULT_HTTPS_PORT, 0) });
    if connect.0.is_null() {
        return Err(net_err(last_error()));
    }
    let accept = [w!("text/calendar"), PCWSTR::null()];
    // SAFETY: 열린 연결, NUL 끝 동사·경로(path 는 호출 동안 살아 있다), 버전·참조 NULL, 받는 형식 배열은 NULL 로 끝난다.
    let req = Handle(unsafe {
        WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            accept.as_ptr(),
            WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH,
        )
    });
    if req.0.is_null() {
        return Err(net_err(last_error()));
    }
    set_dword(&req, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION)
        .map_err(net_err)?;
    set_dword(&req, WINHTTP_OPTION_AUTOLOGON_POLICY, WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH).map_err(net_err)?;
    Ok(Prepared { req, _connect: connect, _session: session })
}

fn request(path: &[u16], deadline: Instant) -> Result<Vec<u8>, FetchError> {
    let prepared = open_request(path)?;
    let req = &prepared.req;
    // SAFETY: 열린 요청, 추가 머리말·본문 없음.
    unsafe { WinHttpSendRequest(req.0, None, None, 0, 0, 0) }.map_err(|e| last(&e))?;
    // SAFETY: 보낸 요청, 예약 인자 NULL.
    unsafe { WinHttpReceiveResponse(req.0, std::ptr::null_mut()) }.map_err(|e| last(&e))?;
    let mut status: u32 = 0;
    let mut len: u32 = 4;
    // SAFETY: 응답을 받은 요청, 이름 NULL(색인으로), 버퍼 = DWORD 4바이트, 색인 NULL.
    unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut len,
            std::ptr::null_mut(),
        )
    }
    .map_err(|e| last(&e))?;
    if let Some(e) = FetchError::from_status(u16::try_from(status).unwrap_or(u16::MAX)) {
        return Err(e);
    }
    read_body(req, deadline)
}

fn last_error() -> u32 {
    // SAFETY: 인자 없는 조회 함수.
    unsafe { windows::Win32::Foundation::GetLastError() }.0
}

fn read_body(req: &Handle, deadline: Instant) -> Result<Vec<u8>, FetchError> {
    let mut body: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; READ_CHUNK];
    let fail = |body: &mut Vec<u8>, e: FetchError| {
        crate::peers::crypto::wipe(body);
        Err(e)
    };
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left < MIN_LEFT {
            return fail(&mut body, FetchError::Timeout);
        }
        let ms = u32::try_from(left.as_millis()).unwrap_or(u32::MAX).min(RECEIVE_MS as u32);
        if let Err(c) = set_dword(req, WINHTTP_OPTION_RECEIVE_TIMEOUT, ms) {
            return fail(&mut body, net_err(c));
        }
        let mut n: u32 = 0;
        // SAFETY: 응답을 받은 요청, buf 는 READ_CHUNK 바이트(호출 동안 살아 있다), n 은 출력 자리.
        let r = unsafe { WinHttpReadData(req.0, buf.as_mut_ptr().cast(), READ_CHUNK as u32, &mut n) };
        if let Err(e) = r {
            return fail(&mut body, last(&e));
        }
        let n = (n as usize).min(READ_CHUNK);
        if n == 0 {
            break;
        }
        if body.len().saturating_add(n) > MAX_BODY {
            crate::peers::crypto::wipe(&mut buf);
            return fail(&mut body, FetchError::TooLarge);
        }
        body.extend_from_slice(buf.get(..n).unwrap_or(&[]));
        if Instant::now() >= deadline {
            crate::peers::crypto::wipe(&mut buf);
            return fail(&mut body, FetchError::Timeout);
        }
    }
    crate::peers::crypto::wipe(&mut buf);
    Ok(body)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn phase_timeouts_fit_in_the_total() {
        assert!(PHASE_SUM_MS <= TOTAL.as_millis() as u64, "{PHASE_SUM_MS}");
    }

    #[test]
    fn status_mapping() {
        assert_eq!(FetchError::from_status(200), None);
        for c in [301u16, 302, 303, 307, 308] {
            assert_eq!(FetchError::from_status(c), Some(FetchError::Redirect(c)));
            assert_eq!(FetchError::Redirect(c).reason_key(), reason_key::CONNECT);
        }
        for c in [403u16, 404, 410] {
            assert_eq!(FetchError::from_status(c).unwrap().reason_key(), reason_key::GONE);
        }
        for c in [201u16, 204, 400, 401, 429, 500, 503] {
            assert_eq!(FetchError::from_status(c), Some(FetchError::Status(c)));
            assert_eq!(FetchError::Status(c).reason_key(), reason_key::CONNECT);
        }
        assert_eq!(FetchError::TooLarge.reason_key(), reason_key::TOO_LARGE);
        assert_eq!(FetchError::Timeout.reason_key(), reason_key::CONNECT);
    }
}
