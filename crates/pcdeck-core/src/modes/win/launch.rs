//! 다시 실행(F-02.12)과 동기화 앱 끄기·켜기(F-02.9).
//!
//! - 다시 실행: 실행 파일 경로 + **사용자가 직접 입력한 인자만**. 원래 명령줄은 읽지도 기록하지도 않는다.
//!   작업 폴더는 실행 파일이 있는 폴더(탐색기에서 실행할 때와 같게). 띄운 프로세스는 놓아 준다 — 기다리지도
//!   끝내지도 않는다.
//! - 동기화 앱: OneDrive 의 `/shutdown`·`/background` — **공식 문서 근거 없음, R0 S-4 관측 근거만**(0.6초 종료,
//!   0.8초 재실행, 변경 3건 누락 0). 버전이 바뀌면 깨질 수 있어 `pause_cloud` 는 기본 꺼짐·실험적.
//!   끄기 요청 뒤 원래 인스턴스가 끝나기를 기다리고, 시간이 넘으면 거부로 끝낸다(강제 종료 없음).

use super::procs::open_checked;
use crate::collector::os::win32_code;
use crate::modes::os::{ActFail, Instance, cloud_spec};
use crate::modes::types::reason;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use windows::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{PROCESS_SYNCHRONIZE, WaitForSingleObject};

fn spawn_detached(path: &str, configure: impl FnOnce(&mut Command)) -> Result<(), ActFail> {
    let p = std::path::Path::new(path);
    if !p.is_absolute() {
        return Err(ActFail::new(reason::NO_EXE_PATH));
    }
    let mut cmd = Command::new(p);
    if let Some(dir) = p.parent() {
        cmd.current_dir(dir);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    configure(&mut cmd);
    match cmd.spawn() {
        Ok(child) => {
            drop(child); // 놓아 준다(끝내지 않는다)
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(ActFail::new(reason::NO_EXE_PATH)),
        Err(e) => Err(ActFail::os(i64::from(e.raw_os_error().unwrap_or(0)))),
    }
}

pub fn launch(path: &str, user_args: Option<&str>) -> Result<(), ActFail> {
    spawn_detached(path, |cmd| {
        if let Some(a) = user_args.filter(|a| !a.trim().is_empty()) {
            cmd.raw_arg(a);
        }
    })
}

fn spec_for(path: &str) -> Result<&'static crate::modes::os::CloudClientSpec, ActFail> {
    let file = std::path::Path::new(path).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    cloud_spec(&file).ok_or(ActFail::new(reason::NOT_SUPPORTED))
}

pub(super) fn cloud_stop(client: &Instance, timeout_ms: u32) -> Result<(), ActFail> {
    let path = client.path.as_deref().ok_or(ActFail::new(reason::NO_EXE_PATH))?;
    let spec = spec_for(path)?;
    // 원래 인스턴스를 먼저 열어 둔다(끝나기를 기다리려고)
    let h = open_checked(client.pid, client.created, PROCESS_SYNCHRONIZE)?;
    spawn_detached(path, |cmd| {
        cmd.arg(spec.stop_arg);
    })?;
    // SAFETY: SYNCHRONIZE 권한 핸들, 대기 시간은 값.
    let w = unsafe { WaitForSingleObject(h.0, timeout_ms) };
    if w == WAIT_OBJECT_0 {
        Ok(())
    } else if w == WAIT_TIMEOUT {
        Err(ActFail::new(reason::TIMEOUT))
    } else {
        Err(ActFail::os(win32_code(w.0)))
    }
}

pub fn cloud_start(path: &str) -> Result<(), ActFail> {
    let spec = spec_for(path)?;
    spawn_detached(path, |cmd| {
        cmd.arg(spec.start_arg);
    })
}
