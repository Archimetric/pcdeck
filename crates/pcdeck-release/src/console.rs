//! 콘솔 입력 — 서명 암호(화면에 안 보이게)·확인 질문. **파이프·리디렉션 입력은 거부한다**(암호가 파일·다른 프로그램을 거쳐 들어오지
//! 않게 — 개발 규칙 §16 "값은 대화·로그에 0").
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-20 — `docs/r6/S7-RESULT.md` §5):
//! - `GetConsoleMode`: 핸들이 콘솔 입력 버퍼가 아니면 실패한다 → 파이프·파일 판정.
//! - `SetConsoleMode` 입력 모드: "ENABLE_ECHO_INPUT 0x0004 Characters read by the ReadFile or ReadConsole function are written to the
//!   active screen buffer as they are typed in. This mode can be used only if the ENABLE_LINE_INPUT mode is also enabled." ·
//!   "ENABLE_PROCESSED_INPUT … CTRL+C is processed by the system" → 끄면 Ctrl+C 가 글자(0x03)로 들어온다 = 취소로 다룬다.
//! - `ReadConsoleW`: 줄 입력 모드에서 Enter 까지 읽고 끝에 CR LF 가 붙는다. 버퍼보다 긴 줄은 남은 글자가 다음 읽기로 넘어간다.
//! 바꾼 모드는 읽기가 끝나면(오류·취소 포함) 원래대로 되돌린다(drop 가드).
//!
//! 시험 기능 `test-pass` 에서만: 환경 변수 [`TEST_PASS_ENV`]·[`TEST_PASS_CONFIRM_ENV`]·[`TEST_CONFIRM_ENV`] 로 받는다. 기본 빌드에는
//! 이 길이 없다(코드 자체가 컴파일되지 않는다).

use crate::Fail;
use pcdeck_core::peers::crypto::{SecretBytes, wipe};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Console::{
    CONSOLE_MODE, ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT, GetConsoleMode, GetStdHandle, ReadConsoleW,
    STD_INPUT_HANDLE, SetConsoleMode,
};

/// 새 암호 최소 길이(글자 수).
pub const MIN_NEW_PASSWORD_CHARS: usize = 12;
/// 한 줄 최대 길이(UTF-16 단위).
const MAX_LINE_UNITS: usize = 512;

/// 시험 기능: 암호 환경 변수.
#[cfg(feature = "test-pass")]
pub const TEST_PASS_ENV: &str = "PCDECK_RELEASE_TEST_PASS";
/// 시험 기능: 새 암호 두 번째 입력(없으면 첫 번째와 같음).
#[cfg(feature = "test-pass")]
pub const TEST_PASS_CONFIRM_ENV: &str = "PCDECK_RELEASE_TEST_PASS_CONFIRM";
/// 시험 기능: 확인 질문 답(`yes` 면 예).
#[cfg(feature = "test-pass")]
pub const TEST_CONFIRM_ENV: &str = "PCDECK_RELEASE_TEST_CONFIRM";

#[cfg(feature = "test-pass")]
fn test_env(name: &str) -> Option<SecretBytes> {
    std::env::var_os(name).map(|v| {
        let mut s = v.to_string_lossy().into_owned().into_bytes();
        let out = SecretBytes::new(s.clone());
        wipe(&mut s);
        out
    })
}

struct ModeGuard {
    h: HANDLE,
    old: CONSOLE_MODE,
}

impl Drop for ModeGuard {
    fn drop(&mut self) {
        // SAFETY: h 는 콘솔 입력 핸들(GetConsoleMode 가 성공한 것), old 는 그때 읽은 모드.
        unsafe {
            let _ = SetConsoleMode(self.h, self.old);
        }
    }
}

fn wipe16(buf: &mut [u16]) {
    for u in buf.iter_mut() {
        // SAFETY: u 는 유효한 &mut u16.
        unsafe { std::ptr::write_volatile(u, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// 콘솔에서 한 줄(끝 CR LF 뺌)을 읽어 UTF-8 지우는 버퍼로. `echo` = 화면에 보일지.
fn read_console_line(prompt: &str, echo: bool) -> Result<SecretBytes, Fail> {
    // SAFETY: 표준 입력 핸들 조회만.
    let h = unsafe { GetStdHandle(STD_INPUT_HANDLE) }.map_err(|_| Fail::refused("표준 입력이 없습니다 — 콘솔 창에서 실행하세요"))?;
    if h.is_invalid() || h.0.is_null() {
        return Err(Fail::refused("표준 입력이 없습니다 — 콘솔 창에서 실행하세요"));
    }
    let mut old = CONSOLE_MODE(0);
    // SAFETY: h 는 표준 입력 핸들, old 는 출력 자리. 콘솔이 아니면(파이프·파일) 실패한다.
    if unsafe { GetConsoleMode(h, &mut old) }.is_err() {
        return Err(Fail::refused("입력이 콘솔이 아닙니다(파이프·리디렉션) — 암호는 콘솔 창에서 직접 입력해야 합니다"));
    }
    let mut mode = CONSOLE_MODE((old.0 | ENABLE_LINE_INPUT.0) & !ENABLE_PROCESSED_INPUT.0);
    if echo {
        mode.0 |= ENABLE_ECHO_INPUT.0;
    } else {
        mode.0 &= !ENABLE_ECHO_INPUT.0;
    }
    eprint!("{prompt}");
    // SAFETY: h 는 콘솔 입력 핸들.
    unsafe { SetConsoleMode(h, mode) }.map_err(|e| Fail::os(format!("SetConsoleMode 실패 ({e})")))?;
    let guard = ModeGuard { h, old };
    let mut buf = vec![0u16; MAX_LINE_UNITS];
    let mut got = 0u32;
    // SAFETY: buf 는 MAX_LINE_UNITS 개의 u16 쓰기 자리, got 은 출력 자리, 입력 제어 없음.
    let read = unsafe { ReadConsoleW(h, buf.as_mut_ptr().cast(), MAX_LINE_UNITS as u32, &mut got, None) };
    drop(guard);
    if !echo {
        eprintln!(); // 에코를 껐으므로 Enter 의 줄바꿈도 화면에 없다
    }
    let result = (|| {
        read.map_err(|e| Fail::os(format!("ReadConsoleW 실패 ({e})")))?;
        let line = &buf[..(got as usize).min(MAX_LINE_UNITS)];
        let Some(end) = line.iter().position(|&u| u == u16::from(b'\r') || u == u16::from(b'\n')) else {
            return Err(Fail::refused(format!("입력이 너무 깁니다(최대 {} 글자)", MAX_LINE_UNITS / 2)));
        };
        let line = &line[..end];
        if line.contains(&0x0003) {
            return Err(Fail::refused("취소했습니다(Ctrl+C)"));
        }
        let mut out = SecretBytes::with_capacity(line.len() * 3);
        for c in char::decode_utf16(line.iter().copied()) {
            let c = c.map_err(|_| Fail::refused("입력에 잘못된 글자가 있습니다"))?;
            let mut tmp = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut tmp).as_bytes());
            wipe(&mut tmp);
        }
        Ok(out)
    })();
    wipe16(&mut buf);
    result
}

/// 서명 암호 한 번(화면에 안 보임).
pub fn read_password(prompt: &str) -> Result<SecretBytes, Fail> {
    #[cfg(feature = "test-pass")]
    if let Some(p) = test_env(TEST_PASS_ENV) {
        return Ok(p);
    }
    read_console_line(prompt, false)
}

/// 새 암호(두 번 입력 — 같아야 하고 [`MIN_NEW_PASSWORD_CHARS`] 글자 이상).
pub fn read_new_password() -> Result<SecretBytes, Fail> {
    let first = read_password("새 서명 암호(화면에 보이지 않음, 12자 이상): ")?;
    #[cfg(feature = "test-pass")]
    let second = match test_env(TEST_PASS_CONFIRM_ENV) {
        Some(p) => p,
        None => read_password("한 번 더: ")?,
    };
    #[cfg(not(feature = "test-pass"))]
    let second = read_password("한 번 더: ")?;
    if !pcdeck_core::peers::crypto::constant_time_eq(first.expose(), second.expose()) {
        return Err(Fail::refused("두 번 입력한 암호가 다릅니다 — 아무 파일도 만들지 않았습니다"));
    }
    let chars = std::str::from_utf8(first.expose()).map(|s| s.chars().count()).unwrap_or(0);
    if chars < MIN_NEW_PASSWORD_CHARS {
        return Err(Fail::refused(format!("암호가 너무 짧습니다({MIN_NEW_PASSWORD_CHARS}자 이상) — 아무 파일도 만들지 않았습니다")));
    }
    Ok(first)
}

/// 확인 질문 — `yes` 를 입력해야 예.
pub fn confirm(question: &str) -> Result<bool, Fail> {
    #[cfg(feature = "test-pass")]
    if let Some(a) = test_env(TEST_CONFIRM_ENV) {
        return Ok(a.expose() == b"yes");
    }
    let answer = read_console_line(&format!("{question} 계속하려면 yes 를 입력하세요: "), true)?;
    Ok(answer.expose() == b"yes")
}
