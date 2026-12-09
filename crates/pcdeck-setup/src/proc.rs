//! 프로세스 — 자식 시작(SPEC-R6 §2.6 `[M-6]`)·실행 중 pcdeck 닫기 요청(§2.3, 강제 종료 없음)·권한 확인(`[R-3]`)·설치기 동시 실행 막기.
//!
//! ## 자식 시작 규칙
//! 모든 자식(`pcdeck.exe`·`pcdeck.exe --uninstall-cleanup`·제거 임시 사본)은 `CreateProcessW` 의 `lpApplicationName` 에 **절대 경로**를
//! 주고 명령줄 첫 토큰도 따옴표로 감싼다(공백 있는 사용자 폴더 — 경로 검색에 기대지 않음). 인자는 `CommandLineToArgvW` 규칙으로
//! 따옴표 처리한다. 환경은 명시적 블록(바꿀 변수만 바꾼 현재 환경)으로 넘긴다.
//!
//! ## 실행 중 pcdeck (§2.3, F-00.16 강제 종료 없음)
//! 뮤텍스 `Local\pcdeck-<열쇠>` 가 있으면 `EnumWindows` 로 클래스 `pcdeck-main` + 제목 `pcdeck-main-<열쇠>` 인 최상위 창을 찾고,
//! 그 창 프로세스의 이미지 파일 이름이 `pcdeck.exe` 일 때만 `WM_CLOSE` 를 **게시**한다. 그 뒤 최대 15초 뮤텍스가 사라지기를 기다린다.
//! 사라지지 않으면 실패 — 부르는 쪽은 아무것도 바꾸지 않는다. 이 모듈에는 프로세스를 끝내는 호출이 없다.

use crate::fsops::{wide, wide_os, win32};
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    CloseHandle, DuplicateHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HANDLE_FLAG_INHERIT, HWND,
    LPARAM, SetHandleInformation, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Security::{
    GetTokenInformation, IsWellKnownSid, PSID, SECURITY_ATTRIBUTES, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER, TokenElevation,
    TokenUser, WinLocalSystemSid,
};
use windows::Win32::Storage::FileSystem::ReadFile;
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateMutexW, CreateProcessW, GetCurrentProcess, GetCurrentProcessId, GetExitCodeProcess, GetProcessId,
    OpenMutexW, OpenProcess, OpenProcessToken, PROCESS_INFORMATION, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, STARTF_USESTDHANDLES, STARTUPINFOW, SYNCHRONIZATION_SYNCHRONIZE,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowTextW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE};
use windows::core::{BOOL, PCWSTR, PWSTR};

/// 제거 임시 사본에게 원본 프로세스 핸들 값을 알려 주는 환경 변수(SPEC-R6 §2.4 ⑤·⑥ `[R-12]`).
pub const ENV_PARENT: &str = "PCDECK_SETUP_PARENT";
/// 제거 임시 사본에게 격리 보관함 위치(앱 `--uninstall-cleanup` 이 알려 준 값 — 화면 표시용)를 넘기는 환경 변수.
pub const ENV_QROOT: &str = "PCDECK_SETUP_QROOT";
/// 앱 주 창 클래스(앱 `instance::MAIN_CLASS`)
pub const MAIN_CLASS: &str = "pcdeck-main";
/// 닫기 요청 뒤 기다리는 시간(§2.3)
pub const CLOSE_WAIT: Duration = Duration::from_secs(15);

pub struct Owned(pub HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// `CommandLineToArgvW` 규칙의 인자 따옴표 처리(공백·탭·따옴표가 없고 비어 있지 않으면 그대로).
pub fn quote_arg(a: &str) -> String {
    if !a.is_empty() && !a.contains([' ', '\t', '\n', '\u{b}', '"']) {
        return a.to_owned();
    }
    let mut s = String::from('"');
    let mut backslashes = 0usize;
    for c in a.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                s.push_str(&"\\".repeat(backslashes * 2 + 1));
                s.push('"');
                backslashes = 0;
            }
            _ => {
                s.push_str(&"\\".repeat(backslashes));
                s.push(c);
                backslashes = 0;
            }
        }
    }
    s.push_str(&"\\".repeat(backslashes * 2));
    s.push('"');
    s
}

/// 명령줄 = `"<절대 경로>"` + 따옴표 처리한 인자들. 실행 파일 경로에는 따옴표가 들어갈 수 없다(Windows 파일 이름 규칙).
pub fn command_line(exe: &Path, args: &[String]) -> String {
    let mut s = format!("\"{}\"", exe.display());
    for a in args {
        s.push(' ');
        s.push_str(&quote_arg(a));
    }
    s
}

/// 현재 환경에 바꿀 변수만 바꾼 환경 블록(UTF-16, 이름 순, 끝 NUL 두 개).
pub fn env_block(changes: &[(String, Option<String>)]) -> Vec<u16> {
    let mut vars: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    for (name, value) in changes {
        vars.retain(|(k, _)| !k.to_string_lossy().eq_ignore_ascii_case(name));
        if let Some(v) = value {
            vars.push((OsString::from(name), OsString::from(v)));
        }
    }
    vars.sort_by_key(|(k, _)| k.to_string_lossy().to_uppercase());
    let mut block = Vec::new();
    for (k, v) in vars {
        let mut kv = k.clone();
        kv.push("=");
        kv.push(&v);
        block.extend(wide_os(&kv)); // 끝 NUL 포함
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

/// 시작한 자식.
pub struct Child {
    pub process: Owned,
    stdout: Option<Owned>,
}

/// 자식 시작 선택 사항.
#[derive(Default)]
pub struct SpawnOpts {
    pub env: Vec<(String, Option<String>)>,
    /// 이 핸들(우리 프로세스 자신의 복제)을 상속 가능하게 넘기고 값을 [`ENV_PARENT`] 로 알린다
    pub pass_self_handle: bool,
    /// 표준 출력을 파이프로 받는다(작은 출력 — 4 KiB 이하)
    pub capture_stdout: bool,
    /// 자식의 작업 폴더(`CreateProcessW` 의 `lpCurrentDirectory`, 절대 경로만). `None` = 우리의 작업 폴더를 물려준다 —
    /// 내려받기 폴더 같은 곳에서 실행된 설치기가 앱에 그 폴더를 물려주지 않게 앱을 띄울 때는 설치 폴더를 준다(R6 S8-FIX2).
    pub cwd: Option<std::path::PathBuf>,
}

pub fn spawn(exe: &Path, args: &[String], opts: SpawnOpts) -> Result<Child, u32> {
    if !exe.is_absolute() || opts.cwd.as_deref().is_some_and(|d| !d.is_absolute()) {
        return Err(0xA0); // ERROR_BAD_ARGUMENTS
    }
    let cwd_wide: Option<Vec<u16>> = opts.cwd.as_deref().map(wide);
    let mut env = opts.env;
    let mut inherit = false;
    let mut self_dup = Owned(HANDLE::default());
    if opts.pass_self_handle {
        // 기다리기(SYNCHRONIZE) + 사본이 "프로세스 핸들인가" 를 확인하는 GetProcessId(QUERY_LIMITED_INFORMATION 필요)만 — 끝낼 권한 없음
        let access = PROCESS_SYNCHRONIZE.0 | PROCESS_QUERY_LIMITED_INFORMATION.0;
        let mut h = HANDLE::default();
        unsafe { DuplicateHandle(GetCurrentProcess(), GetCurrentProcess(), GetCurrentProcess(), &mut h, access, true, Default::default()) }
            .map_err(|e| win32(&e))?;
        self_dup = Owned(h);
        env.push((ENV_PARENT.to_owned(), Some((h.0 as usize).to_string())));
        inherit = true;
    }
    let mut si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut read_end = None;
    let mut write_end = Owned(HANDLE::default());
    if opts.capture_stdout {
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: true.into(),
        };
        let (mut r, mut w) = (HANDLE::default(), HANDLE::default());
        unsafe { CreatePipe(&mut r, &mut w, Some(&sa), 4096) }.map_err(|e| win32(&e))?;
        let r = Owned(r);
        write_end = Owned(w);
        unsafe { SetHandleInformation(r.0, HANDLE_FLAG_INHERIT.0, Default::default()) }.map_err(|e| win32(&e))?;
        si.dwFlags |= STARTF_USESTDHANDLES;
        si.hStdOutput = write_end.0;
        read_end = Some(r);
        inherit = true;
    }
    let block = env_block(&env);
    let app = wide(exe);
    let mut cmd: Vec<u16> = wide_os(OsStr::new(&command_line(exe, args)));
    let mut pi = PROCESS_INFORMATION::default();
    let r = unsafe {
        CreateProcessW(
            PCWSTR(app.as_ptr()),
            Some(PWSTR(cmd.as_mut_ptr())),
            None,
            None,
            inherit,
            CREATE_UNICODE_ENVIRONMENT,
            Some(block.as_ptr().cast()),
            cwd_wide.as_ref().map_or(PCWSTR::null(), |c| PCWSTR(c.as_ptr())),
            &si,
            &mut pi,
        )
    };
    drop(write_end); // 우리 쪽 쓰기 끝을 닫아야 자식이 끝날 때 읽기가 끝난다
    drop(self_dup); // 자식은 상속받은 자기 사본을 쥔다
    r.map_err(|e| win32(&e))?;
    let _thread = Owned(pi.hThread);
    Ok(Child { process: Owned(pi.hProcess), stdout: read_end })
}

impl Child {
    /// 끝나기를 최대 `limit` 기다린다. 끝났으면 종료 코드, 아니면 `None`(끝내지 않는다).
    pub fn wait(&self, limit: Duration) -> Option<u32> {
        let ms = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
        if unsafe { WaitForSingleObject(self.process.0, ms) } != WAIT_OBJECT_0 {
            return None;
        }
        let mut code = 0u32;
        unsafe { GetExitCodeProcess(self.process.0, &mut code) }.ok()?;
        Some(code)
    }

    /// (끝난 뒤) 표준 출력 — 최대 4 KiB.
    pub fn take_stdout(&mut self) -> String {
        let Some(r) = self.stdout.take() else { return String::new() };
        let mut out = Vec::new();
        let mut buf = [0u8; 1024];
        while out.len() < 4096 {
            let mut got = 0u32;
            if unsafe { ReadFile(r.0, Some(&mut buf), Some(&mut got), None) }.is_err() || got == 0 {
                break;
            }
            out.extend_from_slice(&buf[..got as usize]);
        }
        out.truncate(4096);
        String::from_utf8_lossy(&out).into_owned()
    }
}

/// 제거 임시 사본: 환경 변수로 받은 원본 프로세스 핸들(상속됨)이 신호될 때까지 최대 `limit`. 반환:
/// `Ok(true)` = 원본이 **끝났음**(프로세스 핸들은 프로세스가 끝나야 신호됨) · `Ok(false)` = 시한 안에 안 끝남(부르는 쪽은 아무것도
/// 바꾸지 않는다) · `Err` = 핸들 없음·모양 이상·의사 핸들·프로세스 핸들 아님·자기 자신(사본은 원본이 띄운 경우에만 동작한다).
pub fn wait_parent(limit: Duration) -> Result<bool, &'static str> {
    let v = std::env::var(ENV_PARENT).map_err(|_| "parent_handle_missing")?;
    let raw: usize = v.parse().map_err(|_| "parent_handle_shape")?;
    wait_parent_handle(raw, limit)
}

/// [`wait_parent`] 의 핸들 검증·대기(환경 변수와 분리 — 시험이 값을 직접 준다).
///
/// 거부는 핸들을 닫지 않는다(모르는 값을 닫아 다른 핸들을 끊지 않음 — 프로세스는 곧 끝난다). 검증을 통과한 핸들만 쓰고 닫는다.
/// - 의사 핸들: `GetCurrentProcess()` = `(HANDLE)-1`(공식 문서) 등 음수 값과 0 은 실제 핸들이 아니다. `GetProcessId(-1)` 은 **자기 자신의
///   번호**를 돌려주므로 "0 이 아님" 검사만으로는 통과해 버린다 — 값 모양으로 먼저 거른다.
/// - 자기 자신: 프로세스 번호가 현재 프로세스와 같으면 거부(자기 자신은 끝나지 않으니 "끝났음" 이 될 수 없다).
pub fn wait_parent_handle(raw: usize, limit: Duration) -> Result<bool, &'static str> {
    if (raw as isize) <= 0 {
        return Err("parent_handle_pseudo");
    }
    let h = HANDLE(raw as *mut core::ffi::c_void);
    let pid = unsafe { GetProcessId(h) };
    if pid == 0 {
        return Err("parent_handle_invalid");
    }
    if pid == unsafe { GetCurrentProcessId() } {
        return Err("parent_handle_self");
    }
    let ms = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
    let done = unsafe { WaitForSingleObject(h, ms) } == WAIT_OBJECT_0;
    unsafe {
        let _ = CloseHandle(h);
    }
    Ok(done)
}

// ------------------------------------------------------------------ 실행 중 pcdeck

/// 앱 단일 인스턴스 뮤텍스가 있는가(= pcdeck 이 실행 중). 열어 본 핸들은 바로 닫는다(우리가 쥐고 있으면 사라지지 않는다).
pub fn mutex_exists(name: &str) -> bool {
    let n = wide_os(OsStr::new(name));
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(n.as_ptr())) } {
        Ok(h) => {
            drop(Owned(h));
            true
        }
        // 없음(2) 만 "실행 중 아님" — 다른 오류(접근 거부 등)는 실행 중으로 본다(안전한 쪽)
        Err(e) => win32(&e) != 2,
    }
}

struct Find {
    title: Vec<u16>,
    hwnds: Vec<HWND>,
}

unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: lparam 은 `find_main_windows` 가 넘긴 `&mut Find` 이고 EnumWindows 가 끝날 때까지 살아 있다.
    let f = unsafe { &mut *(lparam.0 as *mut Find) };
    let mut cls = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut cls) };
    let class: Vec<u16> = MAIN_CLASS.encode_utf16().collect();
    if n <= 0 || cls[..n as usize] != class[..] {
        return true.into();
    }
    let mut t = [0u16; 128];
    let n = unsafe { GetWindowTextW(hwnd, &mut t) };
    if n > 0 && t[..n as usize] == f.title[..] {
        f.hwnds.push(hwnd);
    }
    true.into()
}

/// 클래스·제목이 맞는 최상위 창들.
fn find_main_windows(title: &str) -> Vec<HWND> {
    let mut f = Find { title: title.encode_utf16().collect(), hwnds: Vec::new() };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&raw mut f as isize));
    }
    f.hwnds
}

/// 창 프로세스의 이미지 파일 이름(마지막 조각).
fn image_name_of(hwnd: HWND) -> Option<String> {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return None;
    }
    let h = Owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    unsafe { QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.ok()?;
    let full = String::from_utf16_lossy(&buf[..len as usize]);
    full.rsplit(['\\', '/']).next().map(str::to_owned)
}

/// 닫기 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Close {
    NotRunning,
    /// `WM_CLOSE` 를 보낸 창 수
    Closed(usize),
    /// 기다려도 뮤텍스가 남음(가짜 창·뮤텍스 선점 포함 — 안전한 실패)
    StillRunning(usize),
}

/// §2.3 전체: 실행 중이면 확인된 창에만 `WM_CLOSE` 를 게시하고 `wait` 동안 뮤텍스가 사라지기를 기다린다.
pub fn close_running(mutex: &str, title: &str, wait: Duration) -> Close {
    if !mutex_exists(mutex) {
        return Close::NotRunning;
    }
    let mut sent = 0;
    for hwnd in find_main_windows(title) {
        if image_name_of(hwnd).is_some_and(|n| n.eq_ignore_ascii_case(crate::target::APP_EXE))
            && unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()
        {
            sent += 1;
        }
    }
    let start = Instant::now();
    while start.elapsed() < wait {
        if !mutex_exists(mutex) {
            return Close::Closed(sent);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    if mutex_exists(mutex) { Close::StillRunning(sent) } else { Close::Closed(sent) }
}

// ------------------------------------------------------------------ 설치기 동시 실행 막기

/// 설치기 자신의 뮤텍스(`Local\pcdeck-setup-<열쇠>`) — 살아 있는 동안 쥔다. 이미 있으면 `None`.
pub fn setup_lock(instance_key: &str) -> Option<Owned> {
    let n = wide_os(OsStr::new(&format!(r"Local\pcdeck-setup-{instance_key}")));
    let h = unsafe { CreateMutexW(None, false, PCWSTR(n.as_ptr())) }.ok()?;
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let h = Owned(h);
    if already { None } else { Some(h) }
}

// ------------------------------------------------------------------ 권한 (R-3)

/// 순수 판정 — 상승 토큰 또는 SYSTEM 이면 거부 이유.
pub fn judge_token(elevated: bool, system: bool) -> Option<&'static str> {
    if system {
        Some("system")
    } else if elevated {
        Some("elevated")
    } else {
        None
    }
}

/// 이 프로세스 토큰을 읽어 판정. 읽지 못하면 거부(`token_unreadable`) — 판정 못 한 것은 통과가 아니다.
pub fn refused_token() -> Option<&'static str> {
    let mut tok = HANDLE::default();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok) }.is_err() {
        return Some("token_unreadable");
    }
    let tok = Owned(tok);
    let mut elev = TOKEN_ELEVATION::default();
    let mut len = 0u32;
    if unsafe {
        GetTokenInformation(tok.0, TokenElevation, Some((&raw mut elev).cast()), std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut len)
    }
    .is_err()
    {
        return Some("token_unreadable");
    }
    // TOKEN_USER 뒤에 SID 가 붙는다 — 넉넉한 u64 정렬 버퍼
    let mut buf = [0u64; 32];
    if unsafe { GetTokenInformation(tok.0, TokenUser, Some(buf.as_mut_ptr().cast()), (buf.len() * 8) as u32, &mut len) }.is_err() {
        return Some("token_unreadable");
    }
    // SAFETY: 성공한 TokenUser 호출은 버퍼 앞에 TOKEN_USER 를 쓰고 Sid 는 같은 버퍼 안을 가리킨다.
    let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    let sid: PSID = user.User.Sid;
    let system = unsafe { IsWellKnownSid(sid, WinLocalSystemSid) }.as_bool();
    judge_token(elev.TokenIsElevated != 0, system)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn quoting_follows_argv_rules() {
        assert_eq!(quote_arg("abc"), "abc");
        assert_eq!(quote_arg(""), "\"\"");
        assert_eq!(quote_arg(r"C:\a b\c"), r#""C:\a b\c""#);
        // 끝 역슬래시는 닫는 따옴표 앞에서 두 배
        assert_eq!(quote_arg(r"C:\a b\"), r#""C:\a b\\""#);
        assert_eq!(quote_arg(r#"a"b"#), r#""a\"b""#);
        assert_eq!(quote_arg(r#"a\"b"#), r#""a\\\"b""#);
        assert_eq!(quote_arg(r"a\\b"), r"a\\b");
        let cmd = command_line(Path::new(r"C:\Users\A B\AppData\Local\Programs\pcdeck\pcdeck.exe"), &["--uninstall-cleanup".to_owned()]);
        assert_eq!(cmd, r#""C:\Users\A B\AppData\Local\Programs\pcdeck\pcdeck.exe" --uninstall-cleanup"#);
    }

    #[test]
    fn env_block_changes_and_terminates() {
        let b = env_block(&[("PCDECK_SETUP_UNIT_X".into(), Some("1".into())), ("PATH".into(), None)]);
        assert_eq!(&b[b.len() - 2..], &[0, 0]);
        let text = String::from_utf16_lossy(&b);
        assert!(text.contains("PCDECK_SETUP_UNIT_X=1\0"));
        assert!(!text.to_uppercase().split('\0').any(|kv| kv.starts_with("PATH=")));
    }

    #[test]
    fn token_judgement() {
        assert_eq!(judge_token(false, false), None);
        assert_eq!(judge_token(true, false), Some("elevated"));
        assert_eq!(judge_token(false, true), Some("system"));
        assert_eq!(judge_token(true, true), Some("system"));
        // 실제 토큰은 읽을 수 있어야 한다(값은 실행 환경에 따름 — 읽기 실패만 아니면 됨)
        assert_ne!(refused_token(), Some("token_unreadable"));
    }

    /// 시험용 자식: 약 `secs` 초 뒤 스스로 끝난다(`ping -n <secs+1>` — 끝내기 호출 없음). 이미 끝난 자식이 필요하면 `wait()` 로 기다린다.
    pub(crate) fn short_lived_child(secs: u32) -> std::process::Child {
        let sys = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Windows".into());
        std::process::Command::new(sys.join("System32").join("ping.exe"))
            .args(["-n", &(secs + 1).to_string(), "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("ping.exe 시작")
    }

    /// 자식 핸들의 복제본 값(`wait_parent_handle` 이 검증 통과 시 닫는다 — Child 자신의 핸들과 겹치지 않게).
    pub(crate) fn dup_of(child: &std::process::Child) -> usize {
        use std::os::windows::io::AsRawHandle;
        let mut h = HANDLE::default();
        unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                HANDLE(child.as_raw_handle()),
                GetCurrentProcess(),
                &mut h,
                0,
                false,
                windows::Win32::Foundation::DUPLICATE_SAME_ACCESS,
            )
        }
        .expect("DuplicateHandle");
        h.0 as usize
    }

    /// 발견 2: 의사 핸들(-1)·자기 자신 핸들(진짜 핸들·의사 핸들 모두)·프로세스 아닌 핸들·모양 이상은 거부, 끝난 자식만 `Ok(true)`,
    /// 시한 안에 안 끝난 자식은 `Ok(false)`.
    #[test]
    fn parent_handle_validation() {
        let short = Duration::from_millis(50);
        // 의사 핸들 — GetProcessId(-1) 은 자기 번호를 돌려주므로 "0 이 아님" 검사만으로는 통과했다
        assert_eq!(wait_parent_handle(usize::MAX, short), Err("parent_handle_pseudo"));
        assert_eq!(wait_parent_handle((-2isize) as usize, short), Err("parent_handle_pseudo"));
        assert_eq!(wait_parent_handle(0, short), Err("parent_handle_pseudo"));
        let pseudo_now = unsafe { GetCurrentProcess() }.0 as usize;
        assert_eq!(wait_parent_handle(pseudo_now, short), Err("parent_handle_pseudo"));
        // 자기 자신을 가리키는 진짜 핸들
        let me = Owned(unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, GetCurrentProcessId()) }.unwrap());
        assert_eq!(wait_parent_handle(me.0.0 as usize, short), Err("parent_handle_self"));
        // 프로세스가 아닌 핸들(뮤텍스)
        let name = wide_os(OsStr::new(&format!(r"Local\pcdeck-setup-unit-parent-{}", std::process::id())));
        let mtx = Owned(unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }.unwrap());
        assert_eq!(wait_parent_handle(mtx.0.0 as usize, short), Err("parent_handle_invalid"));
        // 시한 안에 안 끝남 → Ok(false)
        let mut child = short_lived_child(3);
        assert_eq!(wait_parent_handle(dup_of(&child), Duration::from_millis(100)), Ok(false));
        // 끝난 뒤 → Ok(true)
        child.wait().unwrap();
        assert_eq!(wait_parent_handle(dup_of(&child), Duration::from_secs(5)), Ok(true));
    }

    /// 환경 변수 쪽 모양: 없음·숫자 아님. (값은 이 시험 하나에서만 바꾼다 — 환경은 시험 프로세스 전체에 보인다.)
    #[test]
    fn parent_env_shapes() {
        unsafe { std::env::remove_var(ENV_PARENT) };
        assert_eq!(wait_parent(Duration::from_millis(10)), Err("parent_handle_missing"));
        unsafe { std::env::set_var(ENV_PARENT, "abc") };
        assert_eq!(wait_parent(Duration::from_millis(10)), Err("parent_handle_shape"));
        unsafe { std::env::set_var(ENV_PARENT, "-1") };
        assert_eq!(wait_parent(Duration::from_millis(10)), Err("parent_handle_shape"));
        unsafe { std::env::set_var(ENV_PARENT, usize::MAX.to_string()) };
        assert_eq!(wait_parent(Duration::from_millis(10)), Err("parent_handle_pseudo"));
        unsafe { std::env::remove_var(ENV_PARENT) };
    }

    /// 발견 3: 자식의 작업 폴더 = 지정한 폴더(지정 안 하면 우리 것을 물려줌), 상대 경로는 거부.
    #[test]
    fn spawn_sets_working_directory() {
        let sys = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Windows".into());
        let cmd = sys.join("System32").join("cmd.exe");
        let args = vec!["/d".to_owned(), "/c".to_owned(), "cd".to_owned()];
        let cwd = sys.join("System32");
        let mut c = spawn(&cmd, &args, SpawnOpts { capture_stdout: true, cwd: Some(cwd.clone()), ..Default::default() }).unwrap();
        assert_eq!(c.wait(Duration::from_secs(10)), Some(0));
        let out = c.take_stdout();
        assert!(out.trim().eq_ignore_ascii_case(&cwd.to_string_lossy()), "자식 작업 폴더 = {out:?}");
        let mut c = spawn(&cmd, &args, SpawnOpts { capture_stdout: true, ..Default::default() }).unwrap();
        assert_eq!(c.wait(Duration::from_secs(10)), Some(0));
        let inherited = std::env::current_dir().unwrap();
        assert!(c.take_stdout().trim().eq_ignore_ascii_case(&inherited.to_string_lossy()), "cwd 미지정 = 물려받음");
        assert_eq!(
            spawn(&cmd, &args, SpawnOpts { cwd: Some("relative".into()), ..Default::default() }).err(),
            Some(0xA0),
            "상대 작업 폴더 거부"
        );
    }

    #[test]
    fn missing_mutex_is_not_running() {
        assert!(!mutex_exists(&format!(r"Local\pcdeck-setup-unit-none-{}", std::process::id())));
        assert_eq!(
            close_running(&format!(r"Local\pcdeck-unit-none-{}", std::process::id()), "pcdeck-main-unit-none", Duration::from_millis(10)),
            Close::NotRunning
        );
        let key = format!("unit-{}", std::process::id());
        let a = setup_lock(&key);
        assert!(a.is_some());
        assert!(setup_lock(&key).is_none());
        drop(a);
        assert!(setup_lock(&key).is_some());
    }
}
