//! 세션 묶음의 OS 읽기 — 한 핸들로 생성 시각 확인 → 커밋 차지 → (요청 때만) 명령줄 이름 조각.
//!
//! # 공식 문서 대조 (개발 규칙 §5, 2026-12-01 — learn.microsoft.com 원문)
//! | # | 항목 | 확인한 내용 |
//! |---|---|---|
//! | 1 | `NtQueryInformationProcess` (winternl.h) | 시그니처 `(HANDLE, PROCESSINFOCLASS, PVOID, ULONG, PULONG) -> NTSTATUS`. "This function has no associated import library. You must use the LoadLibrary and GetProcAddress functions to dynamically link to Ntdll.dll" → 실행 중에 찾는다(`update/osbuild.rs` 와 같은 방식). "may be altered or unavailable in future versions of Windows" → 못 찾거나 실패하면 이름 조각 없음(`None`, 화면은 실행 파일 이름) |
//! | 2 | 같은 문서의 `ProcessInformationClass` 값 표 | 0·7·26·27·29·31 등만 실려 있고 **명령줄 값(60)은 이 문서에 없다**. 값 60 = `ProcessCommandLineInformation` 은 Microsoft 의 Windows 메타데이터(windows 크레이트 0.62.2 `Wdk::System::Threading::ProcessCommandLineInformation = PROCESSINFOCLASS(60)`, WDK ntddk.h 에서 생성)로 대조 — 출력 = `UNICODE_STRING` 머리 + 같은 버퍼 안의 글자 |
//! | 3 | 필요한 접근 권한 | 공식 문서에 값 60 의 권한 요구가 없다. **실측**: `PROCESS_QUERY_LIMITED_INFORMATION` 핸들로 자기 사용자의 다른 프로세스 명령줄이 읽힌다(시험 `reads_a_child_command_line_with_limited_access`). 관리자·다른 사용자 프로세스는 `OpenProcess` 가 거부 → 읽을 수 없음 |
//! | 4 | 버퍼가 작을 때 | `STATUS_INFO_LENGTH_MISMATCH`(0xC0000004) + `ReturnLength` = 필요한 크기 → 그 크기로 한 번 더(상한 72 KiB — 명령줄 최대 32767 글자). 0 이외의 상태는 실패로 본다 |
//! | 5 | `GetProcessTimes`·`GetProcessMemoryInfo` | `collector/processes.rs` 머리말 대조(S-10 행 2·12a) 그대로 — LIMITED 핸들로 충분, `PrivateUsage` = 커밋 차지 |
//!
//! # 명령줄 위생 (원장 R-042 ③)
//! 명령줄 글자는 이 파일의 [`with_command_line`] 한 함수 안에서만 산다: 버퍼(UTF-16)와 바꾼 문자열(UTF-8, 처음부터 최대 크기로 잡아
//! 자라며 옛 버퍼를 남기지 않는다)을 이름 조각을 뽑은 직후 0 으로 덮는다. 오류·로그·`Debug` 출력에도 싣지 않는다 — 오류는 `None` 하나.
//! 해제된 힙의 잔여(할당자가 이미 가져간 것)는 보장 밖이다(내 기기 코드 I-P1 과 같은 한계).

use super::label::label_from_command_line;
use super::{Inspected, SessionProbe};
use crate::collector::os::{OwnedHandle, filetime_u64, win32_code};
use crate::collector::processes::{ProcState, classify_open_error};
use crate::protect::tree::ProcNode;
use std::sync::OnceLock;
use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

/// `ProcessCommandLineInformation` (위 표 2).
const CLASS_COMMAND_LINE: i32 = 60;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;
const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023_u32 as i32;
const STATUS_BUFFER_OVERFLOW: i32 = 0x8000_0005_u32 as i32;
const FIRST_BYTES: u32 = 4096;
const MAX_BYTES: u32 = 72 * 1024;

type QueryFn = unsafe extern "system" fn(HANDLE, i32, *mut core::ffi::c_void, u32, *mut u32) -> i32;

/// 출력 머리 (`UNICODE_STRING` — 길이는 바이트).
#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
}

fn query_fn() -> Option<QueryFn> {
    static F: OnceLock<Option<usize>> = OnceLock::new();
    let addr = *F.get_or_init(|| {
        // SAFETY: ntdll.dll 은 모든 프로세스에 올라와 있다(참조 수를 늘리지 않는 GetModuleHandleW). 이름은 상수 ANSI 문자열.
        unsafe {
            let module = GetModuleHandleW(windows::core::w!("ntdll.dll")).ok()?;
            GetProcAddress(module, windows::core::s!("NtQueryInformationProcess")).map(|p| p as usize)
        }
    });
    // SAFETY: 위에서 찾은 내보내기 주소를 문서 시그니처(위 표 1)의 함수 포인터로 바꾼다.
    addr.map(|a| unsafe { std::mem::transmute::<usize, QueryFn>(a) })
}

/// 할당 전체를 0 으로 덮는다.
fn wipe_words(v: &mut [u64]) {
    for w in v.iter_mut() {
        // SAFETY: 이 슬라이스가 가리키는 유효한 u64 자리.
        unsafe { std::ptr::write_volatile(w, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

fn wipe_string(s: &mut String) {
    // SAFETY: 0(올바른 UTF-8)만 쓴다. 용량 전체는 이 String 의 할당이다.
    let bytes = unsafe { s.as_mut_vec() };
    let (p, cap) = (bytes.as_mut_ptr(), bytes.capacity());
    for i in 0..cap {
        // SAFETY: p..p+cap 은 이 Vec 의 할당.
        unsafe { std::ptr::write_volatile(p.add(i), 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    s.clear();
}

/// 버퍼를 drop 때 지우는 자리.
struct Scratch(Vec<u64>);

impl Drop for Scratch {
    fn drop(&mut self) {
        wipe_words(&mut self.0);
    }
}

/// `handle` 프로세스의 명령줄을 빌려 `f` 에 한 번 넘기고 결과만 돌려준다. 명령줄 글자는 돌아오기 전에 지운다. 실패 = `None`.
pub(super) fn with_command_line<R>(handle: HANDLE, f: impl FnOnce(&str) -> R) -> Option<R> {
    let query = query_fn()?;
    let mut size = FIRST_BYTES;
    for _ in 0..2 {
        let mut buf = Scratch(vec![0u64; (size as usize).div_ceil(8)]);
        let bytes = buf.0.len() * 8;
        let mut needed = 0u32;
        // SAFETY: buf 는 `bytes` 바이트(8 정렬) 쓰기 가능 자리, needed 는 유효한 출력 자리, handle 은 호출자가 연 프로세스 핸들.
        let st = unsafe { query(handle, CLASS_COMMAND_LINE, buf.0.as_mut_ptr().cast(), bytes as u32, &mut needed) };
        if matches!(st, STATUS_INFO_LENGTH_MISMATCH | STATUS_BUFFER_TOO_SMALL | STATUS_BUFFER_OVERFLOW) {
            if needed as usize > bytes && needed <= MAX_BYTES {
                size = needed;
                continue;
            }
            return None;
        }
        if st != 0 || bytes < std::mem::size_of::<UnicodeString>() {
            return None;
        }
        // SAFETY: 성공한 호출이 버퍼 앞에 UNICODE_STRING 을 썼다(8 정렬, 크기 확인함).
        let head = unsafe { &*(buf.0.as_ptr() as *const UnicodeString) };
        let units = usize::from(head.length) / 2;
        let base = buf.0.as_ptr() as usize;
        let start = head.buffer as usize;
        // 글자가 같은 버퍼 안(머리 뒤)에 있는지 확인한다 — 아니면 읽지 않는다
        let inside = start >= base + std::mem::size_of::<UnicodeString>()
            && start % 2 == 0
            && start.checked_add(units * 2).is_some_and(|end| end <= base + bytes);
        if units == 0 || !inside {
            return None;
        }
        // SAFETY: 위에서 [start, start+units*2) 가 buf 안임을 확인했다.
        let wide = unsafe { std::slice::from_raw_parts(head.buffer, units) };
        // 최대 크기(한 UTF-16 단위 ≤ 3 바이트)로 한 번에 잡아 자라며 옛 버퍼를 남기지 않는다
        let mut text = String::with_capacity(units * 3);
        for c in char::decode_utf16(wide.iter().copied()) {
            text.push(c.unwrap_or(char::REPLACEMENT_CHARACTER));
        }
        let out = f(&text);
        wipe_string(&mut text);
        return Some(out); // buf 는 여기서 지워진다(Scratch)
    }
    None
}

/// 운영 읽기.
pub struct SystemProbe;

impl SessionProbe for SystemProbe {
    fn inspect(&self, node: &ProcNode, want_label: bool) -> Inspected {
        if node.pid == 0 {
            return Inspected::Unreadable;
        }
        // SAFETY: 인자는 상수·번호, 반환 핸들은 OwnedHandle 이 닫는다.
        let handle = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, node.pid) } {
            Ok(h) => OwnedHandle(h),
            Err(e) => {
                return match classify_open_error(win32_code(e.code().0 as u32)) {
                    ProcState::Gone => Inspected::Gone,
                    _ => Inspected::Unreadable,
                };
            }
        };
        let (mut created, mut exited, mut kernel, mut user) =
            (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        // SAFETY: 네 FILETIME 은 유효한 출력 자리, 핸들은 유효.
        let now_created = unsafe { GetProcessTimes(handle.0, &mut created, &mut exited, &mut kernel, &mut user) }
            .ok()
            .map(|()| filetime_u64(created));
        // 트리를 찍은 뒤 번호가 다른 프로세스에 다시 쓰였으면 그 프로세스를 이 세션에 세지 않는다
        match (node.created, now_created) {
            (Some(a), Some(b)) if a == b => {}
            (Some(_), Some(_)) => return Inspected::Gone,
            _ => return Inspected::Unreadable,
        }
        let mut counters = PROCESS_MEMORY_COUNTERS_EX { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
        // SAFETY: EX 구조체는 PROCESS_MEMORY_COUNTERS 로 시작하고 cb 에 EX 크기를 넣었다(processes.rs 와 같은 사용법).
        let got = unsafe {
            GetProcessMemoryInfo(handle.0, (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(), counters.cb)
        };
        if got.is_err() {
            return Inspected::Unreadable;
        }
        let label = if want_label { with_command_line(handle.0, label_from_command_line).flatten() } else { None };
        Inspected::Read { commit_bytes: i64::try_from(counters.PrivateUsage).unwrap_or(i64::MAX), label }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own_handle(pid: u32) -> OwnedHandle {
        // SAFETY: 시험 — 번호로 LIMITED 핸들을 연다.
        OwnedHandle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.expect("열기"))
    }

    #[test]
    fn reads_own_command_line_without_returning_it() {
        let me = std::env::current_exe().unwrap();
        let stem = me.file_stem().unwrap().to_string_lossy().to_lowercase();
        let h = own_handle(std::process::id());
        // 글자는 닫힘 안에서만 본다 — 결과는 참/거짓 하나
        let saw = with_command_line(h.0, |cmd| cmd.to_lowercase().contains(&stem));
        assert_eq!(saw, Some(true));
    }

    /// 위 표 3 의 실측: 자기 사용자의 **다른** 프로세스를 LIMITED 핸들로 읽는다. 자식은 스스로 끝난다(강제 종료 없음).
    #[test]
    fn reads_a_child_command_line_with_limited_access() {
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "ping -n 3 127.0.0.1 >nul"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("cmd 시작");
        let h = own_handle(child.id());
        let saw = with_command_line(h.0, |cmd| cmd.contains("ping -n 3 127.0.0.1"));
        drop(h);
        let status = child.wait().expect("자식 끝");
        assert!(status.success());
        assert_eq!(saw, Some(true));
    }

    #[test]
    fn probe_reads_commit_and_rejects_a_reused_number() {
        let pid = std::process::id();
        let created = crate::protect::tree::creation_time(pid);
        assert!(created.is_some());
        let me = ProcNode { pid, ppid: 0, exe_name: "x.exe".into(), created };
        match SystemProbe.inspect(&me, false) {
            Inspected::Read { commit_bytes, label } => {
                assert!(commit_bytes > 0);
                assert_eq!(label, None, "요청하지 않으면 명령줄을 읽지 않는다");
            }
            other => panic!("{other:?}"),
        }
        // 생성 시각이 다르면 번호가 다시 쓰인 것으로 본다
        let reused = ProcNode { created: created.map(|c| c - 1), ..me.clone() };
        assert_eq!(SystemProbe.inspect(&reused, true), Inspected::Gone);
        // 생성 시각을 몰랐던 프로세스는 확인할 수 없으니 읽지 않는다
        let unknown = ProcNode { created: None, ..me };
        assert_eq!(SystemProbe.inspect(&unknown, true), Inspected::Unreadable);
        // 0 번(유휴)은 열 수 없다
        assert_eq!(SystemProbe.inspect(&ProcNode { pid: 0, ppid: 0, exe_name: "Idle".into(), created: Some(1) }, false), Inspected::Unreadable);
    }
}
