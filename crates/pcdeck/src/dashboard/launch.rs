//! 자식 프로세스 시작 (SPEC-R6 §2.6 `[M-6]`) — 설치기(`/update <버전>`)와 다시 시작(`pcdeck.exe`)이 쓴다.
//!
//! `CreateProcessW` 의 `lpApplicationName` 에 **절대 경로**를 주고 명령줄 첫 토큰도 따옴표로 감싼다(공백이 든 사용자 폴더 — 경로 검색·"공백에서
//! 끊긴 첫 토큰" 에 기대지 않는다). `lpApplicationName` 이 있으면 함수는 경로 검색을 쓰지 않는다(learn.microsoft.com `CreateProcessW`:
//! "The function will not use the search path"; 공백 있는 경로는 "use quoted strings to indicate where the file name ends"). 환경은 물려받고
//! (널), 핸들은 상속하지 않으며, 시작한 프로세스의 핸들은 곧바로 닫는다 — 기다리지도 끝내지도 않는다(앱이 먼저 정상 종료하고 새 프로세스가
//! 이어 간다). 이 파일은 네트워크·삭제·종료 호출이 없다.

use std::path::Path;
use windows::Win32::Foundation::{CloseHandle, ERROR_BAD_PATHNAME};
use windows::Win32::System::Threading::{CreateProcessW, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOW};
use windows::core::{PCWSTR, PWSTR};

/// `CommandLineToArgvW`·MSVC 규칙에 맞게 인자 하나를 따옴표 처리한다(공백·탭·따옴표가 있거나 비었으면 감싸고, 따옴표 앞 역슬래시는 두 배).
pub fn quote_arg(a: &str) -> String {
    if !a.is_empty() && !a.contains([' ', '\t', '"']) {
        return a.to_owned();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for c in a.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

/// 명령줄: 따옴표 친 절대 경로 + 인자들.
pub fn command_line(app: &Path, args: &[String]) -> String {
    let mut s = format!("\"{}\"", app.display());
    for a in args {
        s.push(' ');
        s.push_str(&quote_arg(a));
    }
    s
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 프로세스를 시작한다. 반환 = 프로세스 번호, 실패는 Win32 오류 번호(경로가 절대 경로가 아니면 `ERROR_BAD_PATHNAME`).
pub fn spawn(app: &Path, args: &[String]) -> Result<u32, u32> {
    if !app.is_absolute() || app.to_string_lossy().contains('\0') {
        return Err(ERROR_BAD_PATHNAME.0);
    }
    let app_w = wide(&app.to_string_lossy());
    let mut cmd_w = wide(&command_line(app, args));
    let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut pi = PROCESS_INFORMATION::default();
    // SAFETY: `app_w`·`cmd_w` 는 NUL 로 끝나는 UTF-16 버퍼(호출 동안 살아 있고, 명령줄 버퍼는 쓰기 가능), 나머지 포인터는 널·지역 변수.
    let r = unsafe {
        CreateProcessW(PCWSTR(app_w.as_ptr()), Some(PWSTR(cmd_w.as_mut_ptr())), None, None, false, PROCESS_CREATION_FLAGS(0), None, None, &si, &mut pi)
    };
    match r {
        Ok(()) => {
            let pid = pi.dwProcessId;
            // SAFETY: `CreateProcessW` 가 준 핸들 둘 — 쓰지 않으므로 닫는다.
            unsafe {
                let _ = CloseHandle(pi.hThread);
                let _ = CloseHandle(pi.hProcess);
            }
            Ok(pid)
        }
        Err(e) => Err((e.code().0 as u32) & 0xFFFF),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_follows_the_msvc_rules() {
        assert_eq!(quote_arg("/update"), "/update");
        assert_eq!(quote_arg("0.2.0"), "0.2.0");
        assert_eq!(quote_arg(""), "\"\"");
        assert_eq!(quote_arg(r"C:\a b\c"), r#""C:\a b\c""#);
        assert_eq!(quote_arg(r"C:\a b\"), r#""C:\a b\\""#); // 끝 역슬래시는 닫는 따옴표 앞이라 두 배
        assert_eq!(quote_arg(r#"a"b"#), r#""a\"b""#);
        assert_eq!(quote_arg(r#"a\"b c"#), r#""a\\\"b c""#);
        // 경로에 공백이 든 사용자 폴더: 첫 토큰이 따옴표로 감싸진다
        let line = command_line(Path::new(r"C:\Users\내 이름\AppData\Local\pcdeck\updates\pcdeck-setup-0.2.0.exe"), &["/update".to_owned(), "0.2.0".to_owned()]);
        assert_eq!(line, r#""C:\Users\내 이름\AppData\Local\pcdeck\updates\pcdeck-setup-0.2.0.exe" /update 0.2.0"#);
        let line = command_line(Path::new(r"C:\x\pcdeck.exe"), &[]);
        assert_eq!(line, r#""C:\x\pcdeck.exe""#);
    }

    #[test]
    fn relative_or_missing_paths_are_refused_or_fail_without_a_process() {
        assert_eq!(spawn(Path::new("pcdeck-setup.exe"), &[]), Err(ERROR_BAD_PATHNAME.0));
        assert_eq!(spawn(Path::new(r"setup\x.exe"), &[]), Err(ERROR_BAD_PATHNAME.0));
        // 절대 경로인데 없는 파일 — 경로 검색으로 다른 파일을 찾지 않는다
        let missing = std::env::temp_dir().join(format!("pcdeck-no-such-{}.exe", std::process::id()));
        assert!(spawn(&missing, &["/update".to_owned(), "0.2.0".to_owned()]).is_err());
    }
}
