//! R6 S4 — 내려받은 설치 파일 (SPEC-R6 §4.6 `[M-6]` `[R-5]`): 정리 규칙(비재귀·이름 규칙·재분석 지점 제외)과 **쥔 핸들과 설치기 실행의
//! 공유 모드 실측**(`CreateProcessW` — 시스템의 무해한 실행 파일 `where.exe` 바이트를 내려받기 경로로 써서 `/?` 로 실행).
//! 시험 폴더만 쓴다(`%TEMP%\pcdeck-core-tests\…`, 끝나면 정리).

mod common;

use pcdeck_core::update::files::{self, FileError, PartFile};
use pcdeck_core::update::version::Version;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateProcessW, GetExitCodeProcess, PROCESS_INFORMATION, STARTUPINFOW, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

fn junction(link: &Path, target: &Path) {
    let status = std::process::Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "정션 만들기 실패");
}

fn touch(p: &Path) {
    std::fs::write(p, b"x").unwrap();
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

#[test]
fn cleanup_rule_non_recursive_names_versions_and_reparse_points() {
    let root = common::fresh_guard("update-files-cleanup");
    let dir = root.path().join("updates");
    let outside = root.path().join("outside");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(outside.join("pcdeck-setup-0.0.1.exe.part")).unwrap();
    touch(&outside.join("pcdeck-setup-0.0.1.exe"));
    for n in [
        "pcdeck-setup-1.1.0.exe",      // 현재 이하 → 지움
        "pcdeck-setup-1.2.0.exe",      // 현재 → 지움
        "pcdeck-setup-1.2.1.exe",      // 높음 → 남김
        "pcdeck-setup-9.0.0.exe.part", // .part → 지움
        "pcdeck-setup-1.2.exe",        // 이름 규칙 밖 → 남김
        "pcdeck-setup-1.0.0.exe.bak",  // 이름 규칙 밖 → 남김
        "PCDECK-SETUP-1.0.0.EXE",      // 대소문자 다름 → 남김
        "readme.txt",
    ] {
        touch(&dir.join(n));
    }
    std::fs::create_dir(dir.join("pcdeck-setup-0.0.9.exe")).unwrap(); // 폴더 → 남김
    std::fs::create_dir(dir.join("sub")).unwrap();
    touch(&dir.join("sub").join("pcdeck-setup-0.0.1.exe")); // 비재귀 → 남김
    junction(&dir.join("pcdeck-setup-0.0.2.exe"), &outside); // 재분석 지점 → 따라가지도 지우지도 않음
    let r = files::cleanup(&dir, Version(1, 2, 0));
    assert_eq!((r.removed, r.failed, r.dir_refused), (3, 0, false), "{r:?}");
    assert_eq!(r.skipped_reparse, 2, "폴더 1 + 정션 1");
    assert_eq!(
        names(&dir),
        vec![
            "PCDECK-SETUP-1.0.0.EXE",
            "pcdeck-setup-0.0.2.exe",
            "pcdeck-setup-0.0.9.exe",
            "pcdeck-setup-1.0.0.exe.bak",
            "pcdeck-setup-1.2.1.exe",
            "pcdeck-setup-1.2.exe",
            "readme.txt",
            "sub"
        ]
    );
    assert_eq!(names(&dir.join("sub")), vec!["pcdeck-setup-0.0.1.exe"]);
    assert_eq!(names(&outside), vec!["pcdeck-setup-0.0.1.exe", "pcdeck-setup-0.0.1.exe.part"], "정션 너머 무접촉");

    // updates 자체가 재분석 지점이면 정리·내려받기 모두 거부, 너머 무접촉
    let linked = root.path().join("linked-updates");
    junction(&linked, &outside);
    let r = files::cleanup(&linked, Version(9, 9, 9));
    assert!(r.dir_refused && r.removed == 0);
    assert_eq!(PartFile::create(&linked, Version(1, 3, 0), 10).err(), Some(FileError::Reparse));
    assert_eq!(names(&outside), vec!["pcdeck-setup-0.0.1.exe", "pcdeck-setup-0.0.1.exe.part"]);
    // 정션 링크만 남은 것은 시험 폴더 정리가 치운다(대상은 시험 폴더 안)
}

#[test]
fn part_file_limits_and_failed_finish_remove_the_part() {
    let root = common::fresh_guard("update-files-part");
    let dir = root.path().join("updates");
    let data = b"hello installer".to_vec();
    let sha = pcdeck_core::storage::fsops::hash::sha256(&data).unwrap();
    // 넘침 → 멈춤, drop 에서 .part 지움
    let mut p = PartFile::create(&dir, Version(1, 3, 0), 4).unwrap();
    assert!(!p.write(&data));
    assert_eq!(p.error(), Some(FileError::Size));
    drop(p);
    assert!(names(&dir).is_empty());
    // 해시 다름 → .part 지움
    let mut p = PartFile::create(&dir, Version(1, 3, 0), data.len() as u64).unwrap();
    assert!(p.write(&data));
    assert_eq!(p.finish(data.len() as u64, &[0u8; 32]).err(), Some(FileError::Hash));
    assert!(names(&dir).is_empty());
    // 정상 + 같은 이름의 지난 준비 파일은 바꿔 놓는다
    touch(&dir.join("pcdeck-setup-1.3.0.exe"));
    let mut p = PartFile::create(&dir, Version(1, 3, 0), data.len() as u64).unwrap();
    assert!(p.write(&data[..5]) && p.write(&data[5..]));
    let ready = p.finish(data.len() as u64, &sha).unwrap();
    assert_eq!(names(&dir), vec!["pcdeck-setup-1.3.0.exe"]);
    assert_eq!(std::fs::read(ready.path()).unwrap(), data);
    // 준비 파일을 쥔 동안 같은 버전 .part 를 다시 끝내면 지난 파일을 치울 수 없어 실패(덮어쓰지 않음)
    let mut p = PartFile::create(&dir, Version(1, 3, 0), data.len() as u64).unwrap();
    assert!(p.write(&data));
    assert!(matches!(p.finish(data.len() as u64, &sha), Err(FileError::Io(_))));
    assert_eq!(names(&dir), vec!["pcdeck-setup-1.3.0.exe"], ".part 남지 않음");
    drop(ready);
}

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// `CreateProcessW(절대 경로, "\"경로\" /?")` — 반환 = Ok(종료 코드) 또는 Err(Win32 오류 번호). §2.6 `[M-6]` 모양 그대로.
fn run_exe(path: &Path) -> Result<u32, u32> {
    let app = wide(&path.to_string_lossy());
    let mut cmd = wide(&format!("\"{}\" /?", path.display()));
    let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut pi = PROCESS_INFORMATION::default();
    // SAFETY: 시험 — NUL 끝 절대 경로, 쓰기 가능한 명령줄 버퍼, 상속 없음, 창 없음, 출력 구조체.
    let r = unsafe {
        CreateProcessW(PCWSTR(app.as_ptr()), Some(PWSTR(cmd.as_mut_ptr())), None, None, false, CREATE_NO_WINDOW, None, PCWSTR::null(), &si, &mut pi)
    };
    if let Err(e) = r {
        return Err(pcdeck_core::claude::receiver::sec::win32_of(&e));
    }
    // SAFETY: 방금 받은 프로세스·스레드 핸들, 10초 대기 후 닫는다.
    unsafe {
        let waited = WaitForSingleObject(pi.hProcess, 10_000);
        let mut code = 0u32;
        let _ = GetExitCodeProcess(pi.hProcess, &mut code);
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
        assert_eq!(waited, WAIT_OBJECT_0, "시험 실행 파일이 10초 안에 끝나야 함");
        Ok(code)
    }
}

/// 실측(§4.6 "공유 모드가 설치기 실행과 충돌하는지는 S4 실측으로 확정"): 준비 파일 핸들(읽기 + 삭제 권한, 공유 READ 만)을 쥔 채
/// `CreateProcessW` 가 되는가. 비교: 읽기 전용·공유 READ 만 핸들(삭제 권한 없음)을 쥔 채, 아무 핸들도 없을 때.
#[test]
fn measure_create_process_while_ready_handle_is_held() {
    let mut sys = vec![0u16; 260];
    // SAFETY: 버퍼 260 글자.
    let n = unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut sys)) } as usize;
    let exe = std::path::PathBuf::from(String::from_utf16(&sys[..n]).unwrap()).join("where.exe");
    let bytes = std::fs::read(&exe).expect("시스템 where.exe 읽기");
    let sha = pcdeck_core::storage::fsops::hash::sha256(&bytes).unwrap();
    let root = common::fresh_guard("update-files-exec");
    let dir = root.path().join("updates");

    let mut p = PartFile::create(&dir, Version(1, 3, 0), bytes.len() as u64).unwrap();
    assert!(p.write(&bytes));
    let ready = p.finish(bytes.len() as u64, &sha).unwrap();
    let held = run_exe(ready.path());
    eprintln!("실측 A — 준비 핸들(GENERIC_READ|DELETE, 공유 READ) 쥔 채 CreateProcessW: {held:?}");

    // B: 같은 파일을 읽기 전용·공유 READ 만 핸들로 쥔 채
    let path = ready.path().to_path_buf();
    drop(ready);
    let ro = std::fs::OpenOptions::new().access_mode(0x8000_0000).share_mode(1).open(&path).unwrap();
    let readonly = run_exe(&path);
    eprintln!("실측 B — 읽기 전용(GENERIC_READ, 공유 READ) 핸들 쥔 채 CreateProcessW: {readonly:?}");
    drop(ro);
    let free = run_exe(&path);
    eprintln!("실측 C — 핸들 없음: {free:?}");

    assert!(free.is_ok(), "대조: 핸들 없이는 실행돼야 함 {free:?}");
    assert!(held.is_ok(), "준비 핸들을 쥔 채 실행돼야 한다(§4.6 순서) — 실패면 S4-RESULT 명세 변경 제안: {held:?}");
    assert!(readonly.is_ok(), "{readonly:?}");
}
