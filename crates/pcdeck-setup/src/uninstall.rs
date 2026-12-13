//! 제거 (SPEC-R6 §2.4). 확인 화면 ①·마지막 화면 ⑦ 은 `ui`, 순서 ②~⑥ 은 여기.
//!
//! - **원본**(`/uninstall`): ② 실행 중 pcdeck 닫기(§2.3) → ③ `pcdeck.exe --uninstall-cleanup`(최대 30초, 실패면 ④~⑥ 없이 멈춤
//!   `[M-5]`) → ④ 시작 메뉴 바로 가기(우리 `pcdeck.exe` 를 가리킬 때만 `[R-4]`) → ⑤ `%TEMP%\pcdeck-uninstall-<임의>\` **새 폴더**에
//!   설치기를 복사하고 `/uninstall-continue` 로 띄움(원본 프로세스 핸들을 상속으로 넘김) → 원본은 끝난다.
//! - **임시 사본**(`/uninstall-continue`): ⑥ 원본 핸들이 신호될 때까지(최대 30초) 기다린 뒤 설치 폴더(§1 규칙으로 다시 구함)의
//!   목록 파일을 검사하고 **목록에 있는 이름이면서 SHA-256 이 같은 파일만** 지운다. `pending_old`·목록 파일 자신·빈 폴더도. 재분석
//!   지점은 지우지도 따라가지도 않는다. 그다음 제거 항목 삭제 `[M-4]`.
//!
//! 목록이 하나라도 규칙을 어기면 아무것도 지우지 않는다(제거 항목도 남긴다 — 다시 시도할 수 있게).

use crate::fsops::{self, Kind, Removed};
use crate::install::read_manifest_bytes;
use crate::log::line;
use crate::manifest::{self, MANIFEST_NAME, Manifest, ManifestError};
use crate::proc::{self, Close, SpawnOpts};
use crate::reg;
use crate::shortcut;
use crate::target::{APP_EXE, SETUP_EXE, Target};
use std::hash::{BuildHasher, Hasher};
use std::time::Duration;

pub const CLEANUP_WAIT: Duration = Duration::from_secs(30);
pub const PARENT_WAIT: Duration = Duration::from_secs(30);
/// 앱 `--uninstall-cleanup` 표준 출력의 격리 보관함 줄 머리(앱 `uninstall_cleanup.rs` 와 같은 값)
pub const QROOT_PREFIX: &str = "quarantine_root=";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    NotInstalled,
    InstallDirReparse,
    Manifest(ManifestError),
    ManifestIo(u32),
    /// 설치 폴더의 `pcdeck.exe` 가 목록의 해시와 다름 — 모르는 실행 파일을 실행하지 않는다
    AppMismatch,
    CloseFailed,
    /// ③ 실패(종료 코드 — 시간 넘김은 `None`)
    Cleanup(Option<u32>),
    Spawn(u32),
    Copy(u32),
}

impl Stop {
    pub fn code(&self) -> String {
        match self {
            Stop::NotInstalled => "not_installed".into(),
            Stop::InstallDirReparse => "install_dir_reparse".into(),
            Stop::Manifest(e) => format!("manifest {}", e.code()),
            Stop::ManifestIo(e) => format!("manifest_io win32={e}"),
            Stop::AppMismatch => "app_hash_mismatch".into(),
            Stop::CloseFailed => "close_failed".into(),
            Stop::Cleanup(Some(c)) => format!("cleanup exit={c}"),
            Stop::Cleanup(None) => "cleanup timeout".into(),
            Stop::Spawn(e) => format!("spawn win32={e}"),
            Stop::Copy(e) => format!("copy win32={e}"),
        }
    }
}

/// 설치 폴더 + 목록 검사(①·⑥ 공통). 폴더가 재분석 지점이면 멈춤.
pub fn read_manifest(t: &Target) -> Result<Manifest, Stop> {
    match fsops::kind(&t.install_dir) {
        Ok(Kind::Dir) => {}
        Ok(Kind::Missing) => return Err(Stop::NotInstalled),
        Ok(_) => return Err(Stop::InstallDirReparse),
        Err(e) => return Err(Stop::ManifestIo(e)),
    }
    let bytes = match read_manifest_bytes(&t.manifest_path()) {
        Ok(Some(b)) => b,
        Ok(None) => return Err(Stop::NotInstalled),
        Err(e) => return Err(Stop::ManifestIo(e)),
    };
    manifest::parse(&bytes).map_err(Stop::Manifest)
}

/// ②·③: 실행 중 pcdeck 닫기 → 앱 정리. 성공하면 격리 보관함 위치 줄(없으면 빈 문자열 — 화면이 "모름" 으로 보인다).
pub fn close_and_cleanup(t: &Target, m: &Manifest) -> Result<Option<String>, Stop> {
    let app = t.app_exe();
    let want = m.files.iter().find(|e| e.name == APP_EXE).map(|e| e.sha256.clone());
    match (want, fsops::hash_file(&app)) {
        (Some(w), Ok(h)) if w == h => {}
        _ => {
            line("uninstall app_hash_mismatch");
            return Err(Stop::AppMismatch);
        }
    }
    match proc::close_running(&t.mutex_name(), &t.main_title(), proc::CLOSE_WAIT) {
        Close::NotRunning => line("uninstall app_not_running"),
        Close::Closed(n) => line(format!("uninstall app_closed windows={n}")),
        Close::StillRunning(n) => {
            line(format!("uninstall app_still_running windows={n}"));
            return Err(Stop::CloseFailed);
        }
    }
    let mut child = proc::spawn(&app, &t.cleanup_args(), SpawnOpts { env: t.app_env(), capture_stdout: true, ..Default::default() })
        .map_err(Stop::Spawn)?;
    let code = child.wait(CLEANUP_WAIT);
    line(format!("uninstall cleanup exit={code:?}"));
    match code {
        Some(0) => {}
        other => return Err(Stop::Cleanup(other)),
    }
    let out = child.take_stdout();
    Ok(out.lines().find_map(|l| l.strip_prefix(QROOT_PREFIX)).map(|s| s.trim_end_matches('\r').to_owned()))
}

/// ④ 바로 가기 — 우리 `pcdeck.exe` 를 가리킬 때만 지운다.
pub fn remove_shortcut(t: &Target) {
    let _com = shortcut::Com::init();
    let lnk = t.shortcut_path();
    if matches!(fsops::kind(&lnk), Ok(Kind::Missing)) {
        line("uninstall shortcut missing");
        return;
    }
    if shortcut::points_to(&lnk, &t.app_exe()) {
        let r = fsops::remove_file_checked(&lnk, None);
        line(format!("uninstall shortcut {r:?}"));
    } else {
        line("uninstall shortcut foreign_kept");
    }
}

fn random_hex() -> String {
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u32(std::process::id());
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    format!("{:016x}", h.finish())
}

/// ⑤ 임시 사본 시작. `extra` = 시험 기능 자동 진행 인자(운영 = 빈 목록).
pub fn spawn_continue(t: &Target, qroot: Option<&str>, extra: &[String]) -> Result<(), Stop> {
    let _ = std::fs::create_dir_all(&t.temp_base);
    let mut dir = None;
    for _ in 0..8 {
        let d = t.temp_base.join(format!("pcdeck-uninstall-{}", random_hex()));
        if fsops::create_dir_new(&d).is_ok() {
            dir = Some(d);
            break;
        }
    }
    let dir = dir.ok_or(Stop::Copy(183))?;
    let me = std::env::current_exe().map_err(|e| Stop::Copy(e.raw_os_error().unwrap_or(0) as u32))?;
    let copy = dir.join(SETUP_EXE);
    fsops::copy_new(&me, &copy).map_err(Stop::Copy)?;
    let mut args = vec!["/uninstall-continue".to_owned()];
    args.extend(t.setup_test_args());
    args.extend(extra.iter().cloned());
    let env = vec![(proc::ENV_QROOT.to_owned(), Some(qroot.unwrap_or("\u{1}").to_owned()))];
    proc::spawn(&copy, &args, SpawnOpts { env, pass_self_handle: true, ..Default::default() }).map_err(Stop::Spawn)?;
    line("uninstall continue_spawned");
    Ok(())
}

/// 임시 사본이 받은 격리 보관함 값: `Some(Some(위치))` 설정됨, `Some(None)` 정하지 않음(빈 값), `None` 모름.
pub fn qroot_from_env() -> Option<Option<String>> {
    let v = std::env::var(proc::ENV_QROOT).ok()?;
    if v == "\u{1}" {
        return None;
    }
    let clean: String = v.chars().filter(|c| !c.is_control()).take(260).collect();
    Some(if clean.is_empty() { None } else { Some(clean) })
}

/// ⑥ 결과.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Finished {
    /// 남긴 파일(이름, 이유)
    pub left: Vec<(String, String)>,
    pub dir_removed: bool,
    pub registry_removed: bool,
}

/// ⑥ 목록 대조 삭제 + 제거 항목 삭제.
pub fn finish(t: &Target) -> Result<Finished, Stop> {
    let m = match read_manifest(t) {
        Ok(m) => m,
        Err(Stop::NotInstalled) if matches!(fsops::kind(&t.install_dir), Ok(Kind::Missing)) => {
            // 폴더가 통째로 없음 — 지울 파일 없음. 남은 제거 항목만 지운다.
            let ok = reg::delete_key(&t.uninstall_key).is_ok();
            line(format!("uninstall finish no_dir registry_removed={ok}"));
            return Ok(Finished { left: Vec::new(), dir_removed: true, registry_removed: ok });
        }
        Err(e) => {
            line(format!("uninstall finish refused {}", e.code()));
            return Err(e);
        }
    };
    let dir = &t.install_dir;
    let mut out = Finished::default();
    for e in &m.files {
        match fsops::remove_file_checked(&dir.join(e.name), Some(&e.sha256)) {
            Removed::Deleted | Removed::Missing => {}
            Removed::Kept(k) => out.left.push((e.name.to_owned(), k.code())),
        }
    }
    for o in &m.pending_old {
        match fsops::remove_file_checked(&dir.join(o), None) {
            Removed::Deleted | Removed::Missing => {}
            Removed::Kept(k) => out.left.push((o.clone(), k.code())),
        }
    }
    match fsops::remove_file_checked(&dir.join(MANIFEST_NAME), None) {
        Removed::Deleted | Removed::Missing => {}
        Removed::Kept(k) => out.left.push((MANIFEST_NAME.to_owned(), k.code())),
    }
    out.dir_removed = fsops::remove_empty_dir(dir).is_ok();
    out.registry_removed = reg::delete_key(&t.uninstall_key).is_ok();
    for (n, why) in &out.left {
        line(format!("uninstall left name={n} why={why}"));
    }
    line(format!("uninstall finish left={} dir_removed={} registry_removed={}", out.left.len(), out.dir_removed, out.registry_removed));
    Ok(out)
}

#[cfg(all(test, feature = "test-root"))]
mod tests {
    use super::*;
    use crate::install::tests::{Place, drop_reg, file, place};
    use crate::install::{self, Mode, Opts};
    use crate::target::HOOK_EXE;
    use crate::version::Version;

    fn installed(tag: &str) -> (Place, Target) {
        let (d, t) = place(tag);
        let o = Opts { mode: Mode::Fresh, autostart: false, version: Version(0, 1, 0), install_date: "20261120".into() };
        install::run(&t, &[file(APP_EXE, b"a1"), file(HOOK_EXE, b"h1"), file(SETUP_EXE, b"s1")], &o).unwrap();
        (d, t)
    }

    #[test]
    fn finish_deletes_only_listed_matching_files() {
        let (_d, t) = installed("u-finish");
        let dir = t.install_dir.clone();
        std::fs::write(dir.join("user-notes.txt"), b"mine").unwrap(); // 목록 밖
        std::fs::write(dir.join(HOOK_EXE), b"changed after install").unwrap(); // 해시 다름
        let f = finish(&t).unwrap();
        assert!(!dir.join(APP_EXE).exists());
        assert!(!dir.join(SETUP_EXE).exists());
        assert!(!dir.join(MANIFEST_NAME).exists());
        assert_eq!(std::fs::read(dir.join("user-notes.txt")).unwrap(), b"mine");
        assert_eq!(std::fs::read(dir.join(HOOK_EXE)).unwrap(), b"changed after install");
        assert_eq!(f.left, vec![(HOOK_EXE.to_owned(), "hash_mismatch".to_owned())]);
        assert!(!f.dir_removed);
        assert!(f.registry_removed);
        assert_eq!(reg::get_sz(&t.uninstall_key, "DisplayName").unwrap(), None);
        drop_reg(&t);
    }

    /// R13 T-B5 · R-044: 설치기가 푼 문서 셋과 `LICENSE.txt` 는 제거 때 같이 정리된다 — 사용자가 고친 문서·목록 밖 문서(`README.txt` 등)는 그대로 남는다.
    #[test]
    fn finish_removes_installed_documents_but_keeps_edited_ones() {
        use crate::lang::Lang;
        let (_d, t) = place("u-docs");
        let o = Opts { mode: Mode::Fresh, autostart: false, version: Version(0, 1, 0), install_date: "20261120".into() };
        let mut files = vec![file(APP_EXE, b"a1"), file(HOOK_EXE, b"h1"), file(SETUP_EXE, b"s1")];
        files.extend(crate::docs::files(Lang::En).into_iter().map(|(n, b)| file(n, &b)));
        install::run(&t, &files, &o).unwrap();
        let dir = t.install_dir.clone();
        for n in crate::docs::NAMES.iter().copied().chain([crate::docs::LICENSE_NAME]) {
            assert!(dir.join(n).is_file(), "{n} 가 풀려 있어야 한다");
        }
        std::fs::write(dir.join("PRIVACY.txt"), b"my own notes").unwrap(); // 설치 뒤 바뀜
        std::fs::write(dir.join("README.txt"), b"mine").unwrap(); // 목록 밖
        let f = finish(&t).unwrap();
        assert!(!dir.join("DISCLAIMER.txt").exists() && !dir.join("TERMS.txt").exists());
        assert!(!dir.join("LICENSE.txt").exists(), "바뀌지 않은 LICENSE.txt 는 지워진다");
        assert_eq!(std::fs::read(dir.join("PRIVACY.txt")).unwrap(), b"my own notes");
        assert_eq!(std::fs::read(dir.join("README.txt")).unwrap(), b"mine");
        assert_eq!(f.left, vec![("PRIVACY.txt".to_owned(), "hash_mismatch".to_owned())]);
        assert!(f.registry_removed && !f.dir_removed);
        drop_reg(&t);
    }

    /// R-044: 사용자가 고친 `LICENSE.txt` 는 해시가 달라 남기고(지우지 않은 파일로 보고), 나머지는 지운다.
    #[test]
    fn finish_keeps_an_edited_license_file() {
        use crate::lang::Lang;
        let (_d, t) = place("u-license");
        let o = Opts { mode: Mode::Fresh, autostart: false, version: Version(0, 1, 0), install_date: "20261120".into() };
        let mut files = vec![file(APP_EXE, b"a1"), file(HOOK_EXE, b"h1"), file(SETUP_EXE, b"s1")];
        files.extend(crate::docs::files(Lang::Ko).into_iter().map(|(n, b)| file(n, &b)));
        install::run(&t, &files, &o).unwrap();
        let dir = t.install_dir.clone();
        std::fs::write(dir.join("LICENSE.txt"), b"edited").unwrap();
        let f = finish(&t).unwrap();
        assert_eq!(std::fs::read(dir.join("LICENSE.txt")).unwrap(), b"edited");
        assert_eq!(f.left, vec![("LICENSE.txt".to_owned(), "hash_mismatch".to_owned())]);
        assert!(!dir.join("DISCLAIMER.txt").exists() && !dir.join(APP_EXE).exists());
        drop_reg(&t);
    }

    /// R-044: 옛 설치(설치 폴더 파일 일곱 — `LICENSE.txt` 없음)의 목록을 새 설치기의 제거가 그대로 읽어 지운다 — 목록에 없는 `LICENSE.txt`(사용자가 둔 것)는 건드리지 않는다.
    #[test]
    fn finish_reads_an_old_seven_file_list_and_leaves_an_unlisted_license_alone() {
        use crate::lang::Lang;
        let (_d, t) = place("u-old7");
        let o = Opts { mode: Mode::Fresh, autostart: false, version: Version(0, 1, 0), install_date: "20261120".into() };
        let mut files = vec![file(APP_EXE, b"a1"), file(HOOK_EXE, b"h1"), file(SETUP_EXE, b"s1")];
        files.extend(crate::docs::files(Lang::En).into_iter().filter(|(n, _)| *n != crate::docs::LICENSE_NAME).map(|(n, b)| file(n, &b)));
        install::run(&t, &files, &o).unwrap();
        let dir = t.install_dir.clone();
        std::fs::write(dir.join("LICENSE.txt"), b"placed by the user, not in the list").unwrap();
        let f = finish(&t).unwrap();
        assert!(f.left.is_empty(), "{:?}", f.left);
        for n in ["DISCLAIMER.txt", "PRIVACY.txt", "TERMS.txt", APP_EXE, HOOK_EXE, SETUP_EXE, MANIFEST_NAME] {
            assert!(!dir.join(n).exists(), "{n} 가 지워져야 한다");
        }
        assert_eq!(std::fs::read(dir.join("LICENSE.txt")).unwrap(), b"placed by the user, not in the list");
        assert!(f.registry_removed && !f.dir_removed, "목록 밖 파일이 남아 있으니 폴더는 남는다");
        drop_reg(&t);
    }

    /// M-4: 목록 `name` 에 `..\x`·절대 경로·ADS → 아무것도 지우지 않음(제거 항목도 남김)
    #[test]
    fn hostile_manifest_deletes_nothing() {
        for (i, bad) in [r#"..\\victim.txt"#, r#"C:\\Windows\\win.ini"#, "pcdeck.exe:ads"].iter().enumerate() {
            let (d, t) = installed(&format!("u-hostile{i}"));
            let victim = d.path().join("Programs").join("victim.txt");
            std::fs::write(&victim, b"x").unwrap();
            let h = crate::sha256::hex_of(b"x");
            let text = format!(
                r#"{{"format":1,"version":"0.1.0","files":[{{"name":"pcdeck.exe","sha256":"{}","size":2}},{{"name":"{bad}","sha256":"{h}","size":1}}],"pending_old":[]}}"#,
                crate::sha256::hex_of(b"a1")
            );
            std::fs::write(t.manifest_path(), text).unwrap();
            assert_eq!(finish(&t), Err(Stop::Manifest(ManifestError::BadName)), "{bad}");
            assert!(victim.exists());
            assert!(t.install_dir.join(APP_EXE).exists(), "목록 거부면 우리 파일도 그대로");
            assert_eq!(reg::get_sz(&t.uninstall_key, "DisplayName").unwrap().as_deref(), Some("pcdeck"));
            drop_reg(&t);
        }
    }

    /// 재분석 지점(정션) 폴더: 목록 이름 자리에 정션이 있으면 따라가지 않고 남긴다
    #[test]
    fn junction_in_place_of_listed_name_is_kept() {
        let (d, t) = installed("u-junction");
        let outside = d.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("keep.txt"), b"k").unwrap();
        let app = t.install_dir.join(APP_EXE);
        // pcdeck.exe 를 지우고 그 이름으로 정션을 만든다
        assert_eq!(fsops::remove_file_checked(&app, None), Removed::Deleted);
        let ok = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&app).arg(&outside).output().is_ok_and(|o| o.status.success());
        if !ok {
            eprintln!("정션을 만들지 못해 이 시험은 건너뜀");
            drop_reg(&t);
            return;
        }
        let f = finish(&t).unwrap();
        assert!(f.left.iter().any(|(n, why)| n == APP_EXE && why == "reparse"), "{f:?}");
        assert_eq!(std::fs::read(outside.join("keep.txt")).unwrap(), b"k");
        assert!(matches!(fsops::kind(&app), Ok(Kind::Reparse)));
        drop_reg(&t);
    }

    #[test]
    fn junction_install_dir_stops() {
        let (d, t) = installed("u-dirjunction");
        // 설치 폴더를 비우고 정션으로 바꾼다
        let _ = finish(&t);
        let _ = fsops::remove_empty_dir(&t.install_dir);
        let outside = d.path().join("outside2");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join(MANIFEST_NAME), b"{}").unwrap();
        let ok = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&t.install_dir).arg(&outside).output().is_ok_and(|o| o.status.success());
        if !ok {
            drop_reg(&t);
            return;
        }
        assert_eq!(finish(&t), Err(Stop::InstallDirReparse));
        assert!(outside.join(MANIFEST_NAME).exists());
        drop_reg(&t);
    }

    #[test]
    fn qroot_env_shapes() {
        // 환경 변수는 시험 프로세스 전체에 보이므로 이 시험 하나에서만 바꾼다
        unsafe { std::env::set_var(proc::ENV_QROOT, "\u{1}") };
        assert_eq!(qroot_from_env(), None);
        unsafe { std::env::set_var(proc::ENV_QROOT, "") };
        assert_eq!(qroot_from_env(), Some(None));
        unsafe { std::env::set_var(proc::ENV_QROOT, "D:\\pcdeck-q\u{7}") };
        assert_eq!(qroot_from_env(), Some(Some("D:\\pcdeck-q".into())));
        unsafe { std::env::remove_var(proc::ENV_QROOT) };
        assert_eq!(qroot_from_env(), None);
    }
}
