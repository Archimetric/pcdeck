//! 업데이트 채널의 WinHTTP 전송자 (SPEC-R6 §4.1 `[M-2]` `[R-7]`) — 업데이트 목록·설치 파일을 받는 **밖으로 나가는 HTTPS 의 두 번째
//! 허용 위치**(첫째 = `calendar/fetch.rs`). 금지 호출 검사(`tools/check_forbidden_calls.py` 네트워크 묶음)의 허용 위치가 이 파일이다.
//!
//! ## 요청 모양 (한 홉)
//! WinHTTP 동기 모드, `GET` 한 번. `WinHttpConnect` 에는 [`Host`] 의 **상수 호스트 문자열**과 상수 포트 443(헤더에서 온 글자가 아님),
//! `WinHttpOpenRequest` 에는 검사를 통과한 경로+쿼리만(`redirect.rs`). 머리말은 `User-Agent: pcdeck`(세션 에이전트)·`Accept:
//! application/octet-stream` 뿐 — 버전·기기·사용자 정보 없음, 본문 없음.
//!
//! ## 공식 문서 대조 (learn.microsoft.com, 2026-11-20 — S4-RESULT evidence 표. 캘린더 `fetch.rs` 머리 주석의 대조를 이어 쓴다)
//! - `WinHttpOpen(…, WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0)` — 프록시 없이 직접(캘린더와 같은 결정 S4-05).
//! - `WINHTTP_OPTION_REDIRECT_POLICY = WINHTTP_OPTION_REDIRECT_POLICY_NEVER` — "Redirects are never followed. The 30x status is returned
//!   to the application." + `WINHTTP_OPTION_DISABLE_FEATURE = COOKIES | REDIRECTS | AUTHENTICATION`("should only be passed … on request
//!   handles after the request handle is created … and before the request is sent").
//! - `WINHTTP_OPTION_SECURE_PROTOCOLS = TLS1_2 | TLS1_3` — "The default value for this setting varies by operating system version"
//!   (Windows 10 기본은 SSL3·TLS1.0·1.1·1.2) → 명시. TLS 1.3 을 모르는 시스템이 거부하면 TLS 1.2 만.
//! - `WINHTTP_OPTION_DECOMPRESSION` — "By default, WinHTTP will deliver compressed responses to the caller unmodified" 이고 이 옵션을
//!   켜야 `Accept-Encoding` 을 붙인다 → **설정하지 않는다**(= 자동 압축 풀기 끔). 해시는 받은 원문 바이트 그대로 계산한다.
//! - 인증서 오류 무시(`WINHTTP_OPTION_SECURITY_FLAGS` 의 `SECURITY_FLAG_IGNORE_*`) 없음. 해지 확인은 기본(끔) — 캘린더와 같은 결정.
//! - `WinHttpQueryHeaders(WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER)` — 상태 번호 DWORD.
//! - `WinHttpQueryHeaders(WINHTTP_QUERY_LOCATION, …, lpdwIndex)` — "Retrieves the absolute URI used in a Location response-header".
//!   `lpdwIndex` = "zero-based header index used to enumerate multiple headers with the same name … When the function returns, this
//!   parameter is the index of the next header. If the next index cannot be found, ERROR_WINHTTP_HEADER_NOT_FOUND is returned" → 0 번을
//!   읽은 뒤 1 번을 물어 **두 개 이상이면 `Location` 없음으로**(모호한 응답 거부). 크기 묻기 = 출력 버퍼 NULL → `ERROR_INSUFFICIENT_BUFFER`
//!   + 필요한 바이트 수.
//! - `WinHttpReadData` 동기: TRUE + 0 바이트 = 끝. `WinHttpCloseHandle` 은 요청 → 연결 → 세션 순으로 **이 스레드에서**.
//!
//! ## 시간 상한
//! 단계 시간 제한(이름 풀이 2,000 + 연결 3,000·재시도 1 + 보내기 2,500 + 받기 3,500 + 머리말 3,500 = 14,500 ms)은 캘린더와 같다.
//! 본문은 전체 마감(목록 15초·설치 파일 180초 — `redirect::get` 이 리디렉션 전부에 걸쳐 같은 마감을 넘긴다)까지 남은 시간과 읽기 한 번
//! 상한(목록 3.5초·설치 파일 15초) 중 작은 값을 받기 시간 제한으로 다시 건다.

use super::source::Host;
use super::transport::{Hop, HopOutcome, NetFail, Purpose, REDIRECT_STATUSES, Transport};
use crate::claude::receiver::sec::win32_of;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Networking::WinHttp::{
    ERROR_WINHTTP_HEADER_NOT_FOUND, ERROR_WINHTTP_TIMEOUT, INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_NO_PROXY,
    WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH, WINHTTP_DISABLE_AUTHENTICATION, WINHTTP_DISABLE_COOKIES, WINHTTP_DISABLE_REDIRECTS,
    WINHTTP_FLAG_REFRESH, WINHTTP_FLAG_SECURE, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
    WINHTTP_OPTION_AUTOLOGON_POLICY, WINHTTP_OPTION_CONNECT_RETRIES, WINHTTP_OPTION_DISABLE_FEATURE,
    WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, WINHTTP_OPTION_RECEIVE_TIMEOUT, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION,
    WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
};
use windows::core::{PCWSTR, w};

const RESOLVE_MS: i32 = 2_000;
const CONNECT_MS: i32 = 3_000;
const SEND_MS: i32 = 2_500;
const RECEIVE_MS: i32 = 3_500;
const HEADERS_MS: u32 = 3_500;
/// 단계 시간 제한의 합(목록 15초 안 — 시험이 본다).
pub const PHASE_SUM_MS: u64 = (RESOLVE_MS + CONNECT_MS + SEND_MS + RECEIVE_MS) as u64 + HEADERS_MS as u64;
/// 읽기 한 번 상한 — 설치 파일(느린 회선의 조각 사이 대기).
const INSTALLER_READ_MS: u32 = 15_000;
const READ_CHUNK: usize = 64 * 1024;
const MIN_LEFT: Duration = Duration::from_millis(50);
/// `Location` 머리말 상한(바이트, UTF-16) — 경로 4 KiB + 스킴·호스트 여유.
const MAX_LOCATION_BYTES: u32 = 16 * 1024;

/// 이 프로세스가 연 WinHTTP 세션 수(진단·시험 — "꺼짐·배포처 없음 = 요청 0").
static SESSIONS: AtomicU64 = AtomicU64::new(0);
/// 만든 운영 전송자 수(진단·시험 — "끄면 실제 전송자 미생성").
static CREATED: AtomicU64 = AtomicU64::new(0);

pub fn sessions_opened() -> u64 {
    SESSIONS.load(Ordering::Relaxed)
}

pub fn transports_created() -> u64 {
    CREATED.load(Ordering::Relaxed)
}

/// 운영 전송자(WinHTTP). 만드는 곳은 이 모듈의 서비스(`service.rs`) 하나 — 앱이 설정을 거치지 않고 요청하는 길을 만들지 않는다.
#[derive(Debug)]
pub(super) struct SystemTransport(());

impl SystemTransport {
    pub(super) fn new() -> SystemTransport {
        CREATED.fetch_add(1, Ordering::Relaxed);
        SystemTransport(())
    }
}

impl Transport for SystemTransport {
    fn hop(&mut self, hop: &Hop<'_>, body: &mut dyn FnMut(&[u8]) -> bool) -> Result<HopOutcome, NetFail> {
        let mut path: Vec<u16> = hop.path.encode_utf16().chain(std::iter::once(0)).collect();
        let r = request(hop.host, &path, hop.deadline, hop.purpose, body);
        path.iter_mut().for_each(|c| *c = 0);
        r
    }
}

/// 핸들 하나 — drop 에서 이 스레드가 닫는다.
struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: 유일한 소유자, 한 번만, 그 핸들을 쓰던 스레드에서(진행 중 호출 없음).
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn set_dword(h: &Handle, option: u32, value: u32) -> Result<(), u32> {
    let bytes = value.to_ne_bytes();
    // SAFETY: h 는 열린 핸들, 버퍼는 DWORD 4바이트.
    unsafe { WinHttpSetOption(Some(h.0.cast_const()), option, Some(&bytes)) }.map_err(|e| win32_of(&e))
}

fn net(code: u32) -> NetFail {
    if code == ERROR_WINHTTP_TIMEOUT { NetFail::Timeout } else { NetFail::Os(code) }
}

fn last_error() -> u32 {
    // SAFETY: 인자 없는 조회.
    unsafe { windows::Win32::Foundation::GetLastError() }.0
}

/// 호스트 상수 → NUL 끝 넓은 문자열(헤더 글자가 아니라 이 두 상수만 `WinHttpConnect` 에 간다).
fn host_wide(h: Host) -> PCWSTR {
    match h {
        Host::GitHub => w!("github.com"),
        Host::ReleaseAssets => w!("release-assets.githubusercontent.com"),
    }
}

/// 열고 옵션을 다 건 요청(보내기 전). 필드 순서대로 닫힌다 — 요청 → 연결 → 세션.
struct Prepared {
    req: Handle,
    _connect: Handle,
    _session: Handle,
}

/// 보내지 않는 확인(시험 기능 `test-keys` 에서만): 운영과 **같은 함수로** 세션·연결·요청을 열고 옵션을 모두 건 뒤 보내지 않고 닫는다.
/// 이름 풀이·연결은 `WinHttpSendRequest` 에서 일어난다(캘린더 `fetch.rs` 머리 "보내지 않는 확인") — 네트워크 요청 0.
#[cfg(feature = "test-keys")]
pub fn probe_options(host: Host) -> Result<(), NetFail> {
    let path: Vec<u16> = "/probe".encode_utf16().chain(std::iter::once(0)).collect();
    open_request(host, &path).map(drop)
}

fn open_request(host: Host, path: &[u16]) -> Result<Prepared, NetFail> {
    SESSIONS.fetch_add(1, Ordering::Relaxed);
    // SAFETY: 상수 NUL 끝 문자열, 프록시 이름·우회 목록 NULL(NO_PROXY), 동기(0).
    let session = Handle(unsafe { WinHttpOpen(w!("pcdeck"), WINHTTP_ACCESS_TYPE_NO_PROXY, PCWSTR::null(), PCWSTR::null(), 0) });
    if session.0.is_null() {
        return Err(NetFail::Os(last_error()));
    }
    if set_dword(&session, WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3).is_err() {
        set_dword(&session, WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2).map_err(net)?;
    }
    set_dword(&session, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER).map_err(net)?;
    set_dword(&session, WINHTTP_OPTION_CONNECT_RETRIES, 1).map_err(net)?;
    set_dword(&session, WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, HEADERS_MS).map_err(net)?;
    // SAFETY: 열린 세션, 음수 아닌 값.
    unsafe { WinHttpSetTimeouts(session.0, RESOLVE_MS, CONNECT_MS, SEND_MS, RECEIVE_MS) }.map_err(|e| net(win32_of(&e)))?;
    // SAFETY: 열린 세션, 상수 호스트(허용 목록 둘 중 하나), 상수 포트 443, 예약 0.
    let connect = Handle(unsafe { WinHttpConnect(session.0, host_wide(host), INTERNET_DEFAULT_HTTPS_PORT, 0) });
    if connect.0.is_null() {
        return Err(net(last_error()));
    }
    let accept = [w!("application/octet-stream"), PCWSTR::null()];
    // SAFETY: 열린 연결, NUL 끝 동사·경로(호출 동안 살아 있다), 버전·참조 NULL, 받는 형식 배열은 NULL 로 끝난다.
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
        return Err(net(last_error()));
    }
    set_dword(&req, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION)
        .map_err(net)?;
    set_dword(&req, WINHTTP_OPTION_AUTOLOGON_POLICY, WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH).map_err(net)?;
    Ok(Prepared { req, _connect: connect, _session: session })
}

fn request(
    host: Host,
    path: &[u16],
    deadline: Instant,
    purpose: Purpose,
    body: &mut dyn FnMut(&[u8]) -> bool,
) -> Result<HopOutcome, NetFail> {
    let prepared = open_request(host, path)?;
    let req = &prepared.req;
    // SAFETY: 열린 요청, 추가 머리말·본문 없음.
    unsafe { WinHttpSendRequest(req.0, None, None, 0, 0, 0) }.map_err(|e| net(win32_of(&e)))?;
    // SAFETY: 보낸 요청, 예약 인자 NULL.
    unsafe { WinHttpReceiveResponse(req.0, std::ptr::null_mut()) }.map_err(|e| net(win32_of(&e)))?;
    let status = status_code(req)?;
    if status == 200 {
        return read_body(req, deadline, purpose, body);
    }
    if REDIRECT_STATUSES.contains(&status) {
        return Ok(HopOutcome::Redirect { status, location: location(req) });
    }
    Ok(HopOutcome::Status(status))
}

fn status_code(req: &Handle) -> Result<u16, NetFail> {
    let mut status: u32 = 0;
    let mut len: u32 = 4;
    // SAFETY: 응답을 받은 요청, 이름 NULL(색인), 버퍼 = DWORD 4바이트, 색인 NULL.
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
    .map_err(|e| net(win32_of(&e)))?;
    Ok(u16::try_from(status).unwrap_or(u16::MAX))
}

/// `Location` 0 번(원문). 없음·두 개 이상·너무 김·UTF-16 아님 = `None`.
fn location(req: &Handle) -> Option<String> {
    let mut index: u32 = 0;
    let mut len: u32 = 0;
    // SAFETY: 크기만 묻는다(출력 버퍼 NULL) — 실패 + ERROR_INSUFFICIENT_BUFFER + 필요한 바이트 수.
    let _ = unsafe { WinHttpQueryHeaders(req.0, WINHTTP_QUERY_LOCATION, PCWSTR::null(), None, &mut len, &mut index) };
    if len == 0 || len > MAX_LOCATION_BYTES {
        return None;
    }
    let mut buf = vec![0u16; (len as usize).div_ceil(2) + 1];
    let mut cap = u32::try_from(buf.len() * 2).ok()?;
    index = 0;
    // SAFETY: buf 는 cap 바이트 쓰기 가능, 색인 0.
    unsafe { WinHttpQueryHeaders(req.0, WINHTTP_QUERY_LOCATION, PCWSTR::null(), Some(buf.as_mut_ptr().cast()), &mut cap, &mut index) }
        .ok()?;
    let chars = (cap as usize / 2).min(buf.len());
    let text = String::from_utf16(buf.get(..chars)?).ok()?;
    // 두 번째 Location 이 있는가 — 있으면 모호하므로 없음으로 친다.
    let mut probe_len: u32 = 0;
    let mut second: u32 = 1;
    // SAFETY: 크기만 묻는다, 색인 1.
    let r = unsafe { WinHttpQueryHeaders(req.0, WINHTTP_QUERY_LOCATION, PCWSTR::null(), None, &mut probe_len, &mut second) };
    let more = match r {
        Ok(()) => true,
        Err(e) => win32_of(&e) != ERROR_WINHTTP_HEADER_NOT_FOUND,
    };
    if more { None } else { Some(text) }
}

fn read_body(
    req: &Handle,
    deadline: Instant,
    purpose: Purpose,
    body: &mut dyn FnMut(&[u8]) -> bool,
) -> Result<HopOutcome, NetFail> {
    let per_read = match purpose {
        Purpose::List => RECEIVE_MS as u32,
        Purpose::Installer => INSTALLER_READ_MS,
    };
    let mut buf = vec![0u8; READ_CHUNK];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left < MIN_LEFT {
            return Err(NetFail::Timeout);
        }
        let ms = u32::try_from(left.as_millis()).unwrap_or(u32::MAX).min(per_read);
        set_dword(req, WINHTTP_OPTION_RECEIVE_TIMEOUT, ms).map_err(net)?;
        let mut n: u32 = 0;
        // SAFETY: 응답을 받은 요청, buf 는 READ_CHUNK 바이트(호출 동안 살아 있다), n 은 출력 자리.
        unsafe { WinHttpReadData(req.0, buf.as_mut_ptr().cast(), READ_CHUNK as u32, &mut n) }.map_err(|e| net(win32_of(&e)))?;
        let n = (n as usize).min(READ_CHUNK);
        if n == 0 {
            return Ok(HopOutcome::Complete);
        }
        if !body(buf.get(..n).unwrap_or(&[])) {
            return Ok(HopOutcome::Stopped);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_timeouts_fit_in_list_total() {
        assert!(PHASE_SUM_MS <= 15_000, "{PHASE_SUM_MS}");
    }
}
