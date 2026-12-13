//! 설치·업데이트 (SPEC-R6 §2.2 — 먼저 기록, 실패하면 원래대로).
//!
//! 0. 옛 설치 목록에 없는 문서 이름으로 사용자가 둔 파일이 있으면 그 이름은 이번 설치에서 건너뛴다(`user_documents` — R-045).
//! 1. 새 파일을 설치 폴더 안 `.<이름>.pcdeck-new` 로 쓰고 SHA-256 대조(같은 내용을 다시 읽어서).
//! 2. 기존 파일을 `.<이름>.pcdeck-old` 로 이름 바꾸기 → 새 파일을 제 이름으로. 하나라도 실패하면 전체를 되돌리고
//!    "Claude Code 를 닫은 뒤 다시" 안내(실행 중 exe 의 이름 바꾸기는 SP-4 실측 — S5-RESULT).
//! 3. 전부 성공하면 `install-manifest.json` 갱신(`pending_old` 에 남은 `.pcdeck-old`) → 제거 항목 갱신 → (처음 설치) 자동 시작 값·
//!    시작 메뉴 바로 가기 → `.pcdeck-old` 정리(못 지운 것은 `pending_old` 로 다음 설치·제거 때). 목록·제거 항목 단계에서 실패하면 역순 복구.
//!
//! 이 모듈은 실행 중 pcdeck 을 닫지 않는다(부르는 쪽이 먼저 `proc::close_running`).

use crate::fsops::{self, Kind, Removed};
use crate::log::line;
use crate::manifest::{self, Entry, MANIFEST_NAME, Manifest};
use crate::reg::{self, Val};
use crate::shortcut;
use crate::target::{APP_EXE, HOOK_EXE, SETUP_EXE, Target};
use crate::version::Version;
use std::path::Path;

/// 설치할 파일 하나(이름은 설치 목록 `manifest::FILE_NAMES` 중 하나).
#[derive(Clone, Debug)]
pub struct NewFile {
    pub name: &'static str,
    pub bytes: Vec<u8>,
    pub sha256: String,
}

/// 지금 설치 상태.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub version: Option<Version>,
    /// 목록 파일 원문(되돌리기용) — 없거나 읽지 못하면 `None`
    pub manifest_bytes: Option<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Fresh,
    Reinstall,
    Update,
    Downgrade,
}

pub fn mode_for(installed: Option<Version>, me: Version) -> Mode {
    match installed {
        None => Mode::Fresh,
        Some(v) if v == me => Mode::Reinstall,
        Some(v) if v < me => Mode::Update,
        Some(_) => Mode::Downgrade,
    }
}

/// 목록 파일(검사 통과)의 버전, 없으면 제거 항목 `DisplayVersion`, 둘 다 없으면 설치 안 됨.
pub fn detect(t: &Target) -> Installed {
    let bytes = read_manifest_bytes(&t.manifest_path()).ok().flatten();
    let from_manifest = bytes.as_deref().and_then(|b| manifest::parse(b).ok()).map(|m| m.version);
    let version = from_manifest
        .or_else(|| reg::get_sz(&t.uninstall_key, "DisplayVersion").ok().flatten().and_then(|s| Version::parse(&s)));
    Installed { version, manifest_bytes: bytes }
}

/// 목록 파일 바이트(재분석 지점이면 `Err`, 없으면 `Ok(None)`, 16 KiB 를 넘으면 그 앞 + 1바이트까지만 — 검사가 거부한다).
pub fn read_manifest_bytes(p: &Path) -> Result<Option<Vec<u8>>, u32> {
    match fsops::kind(p)? {
        Kind::Missing => return Ok(None),
        Kind::File => {}
        Kind::Dir | Kind::Reparse => return Err(fsops::NOT_PLAIN),
    }
    use std::io::Read;
    let f = std::fs::File::open(p).map_err(|e| e.raw_os_error().unwrap_or(0) as u32)?;
    let mut out = Vec::new();
    f.take(manifest::MAX_BYTES as u64 + 1).read_to_end(&mut out).map_err(|e| e.raw_os_error().unwrap_or(0) as u32)?;
    Ok(Some(out))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallError {
    InstallDirReparse,
    CreateDir(u32),
    /// 지난번 `.pcdeck-new`·`.pcdeck-old` 를 치우지 못함(사용 중)
    Stale(u32),
    Write(u32),
    Verify,
    /// 이름 바꾸기 실패 — 되돌림(Claude Code 가 훅 실행 파일을 쥐고 있을 때 등)
    Rename(u32),
    Manifest(u32),
    Registry(u32),
}

impl InstallError {
    pub fn code(self) -> String {
        match self {
            InstallError::InstallDirReparse => "install_dir_reparse".into(),
            InstallError::CreateDir(e) => format!("create_dir win32={e}"),
            InstallError::Stale(e) => format!("stale win32={e}"),
            InstallError::Write(e) => format!("write win32={e}"),
            InstallError::Verify => "verify_hash".into(),
            InstallError::Rename(e) => format!("rename win32={e}"),
            InstallError::Manifest(e) => format!("manifest win32={e}"),
            InstallError::Registry(e) => format!("registry win32={e}"),
        }
    }

    /// "Claude Code 를 닫은 뒤 다시" 안내 대상(사용 중 파일)
    pub fn is_in_use(self) -> bool {
        matches!(self, InstallError::Rename(_) | InstallError::Stale(_))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub shortcut_failed: bool,
    pub autostart_failed: bool,
    pub pending_old: usize,
}

pub struct Opts {
    pub mode: Mode,
    /// 처음 설치일 때만 본다(업데이트·다시 설치는 기존 자동 시작 값을 그대로 둔다 — SPEC-R6 §1 표)
    pub autostart: bool,
    pub version: Version,
    pub install_date: String,
}

struct Swap {
    name: &'static str,
    had_old: bool,
    placed: bool,
}

/// 설치·업데이트 전체(머리말 순서).
pub fn run(t: &Target, files: &[NewFile], opts: &Opts) -> Result<Report, InstallError> {
    let dir = &t.install_dir;
    match fsops::kind(dir) {
        Ok(Kind::Reparse) | Ok(Kind::File) => return Err(InstallError::InstallDirReparse),
        Ok(Kind::Dir) => {}
        Ok(Kind::Missing) => std::fs::create_dir_all(dir).map_err(|e| InstallError::CreateDir(e.raw_os_error().unwrap_or(0) as u32))?,
        Err(e) => return Err(InstallError::CreateDir(e)),
    }
    let before = detect(t);
    let kept = user_documents(dir, before.manifest_bytes.as_deref(), files);
    let files: Vec<&NewFile> = files.iter().filter(|f| !kept.contains(&f.name)).collect();
    let files = files.as_slice();

    // 0. 지난 실패·지난 업데이트가 남긴 같은 이름 치우기(.pcdeck-new 는 실패 정리, .pcdeck-old 는 지난번 pending_old)
    let all_names: Vec<&'static str> = files.iter().map(|f| f.name).chain(std::iter::once(MANIFEST_NAME)).collect();
    for name in &all_names {
        for stale in [manifest::new_name(name), manifest::old_name(name)] {
            match fsops::remove_file_checked(&dir.join(&stale), None) {
                Removed::Deleted => line(format!("install stale_removed name={stale}")),
                Removed::Missing => {}
                Removed::Kept(k) => {
                    line(format!("install stale_kept name={stale} why={}", k.code()));
                    return Err(InstallError::Stale(match k {
                        fsops::Keep::Failed(e) => e,
                        _ => fsops::NOT_PLAIN,
                    }));
                }
            }
        }
    }

    // 1. 새 파일 쓰기 + 다시 읽어 대조
    for f in files {
        let p = dir.join(manifest::new_name(f.name));
        if let Err(e) = fsops::write_new(&p, &f.bytes) {
            line(format!("install write_failed name={} win32={e}", f.name));
            cleanup_new(dir, files);
            return Err(InstallError::Write(e));
        }
        match fsops::hash_file(&p) {
            Ok(h) if h == f.sha256 => {}
            _ => {
                line(format!("install verify_failed name={}", f.name));
                cleanup_new(dir, files);
                return Err(InstallError::Verify);
            }
        }
    }
    line(format!("install written files={}", files.len()));

    // 2. 이름 바꾸기
    let mut swaps: Vec<Swap> = Vec::new();
    for f in files {
        let cur = dir.join(f.name);
        let had_old = matches!(fsops::kind(&cur), Ok(Kind::File));
        let mut s = Swap { name: f.name, had_old: false, placed: false };
        if had_old {
            if let Err(e) = fsops::rename(&cur, &dir.join(manifest::old_name(f.name))) {
                line(format!("install rename_old_failed name={} win32={e}", f.name));
                swaps.push(s);
                rollback(dir, &swaps, files);
                return Err(InstallError::Rename(e));
            }
            s.had_old = true;
        }
        if let Err(e) = fsops::rename(&dir.join(manifest::new_name(f.name)), &cur) {
            line(format!("install place_failed name={} win32={e}", f.name));
            swaps.push(s);
            rollback(dir, &swaps, files);
            return Err(InstallError::Rename(e));
        }
        s.placed = true;
        swaps.push(s);
    }
    line("install swapped");

    // 3. 목록 → 제거 항목
    let mut m = Manifest {
        version: opts.version,
        files: files.iter().map(|f| Entry { name: f.name, sha256: f.sha256.clone(), size: f.bytes.len() as u64 }).collect(),
        pending_old: swaps.iter().filter(|s| s.had_old).map(|s| manifest::old_name(s.name)).collect(),
    };
    #[cfg(all(test, feature = "test-root"))]
    let first_write = if take_fault(Fault::Manifest) { Err(FAULT_CODE) } else { write_manifest(dir, &m) };
    #[cfg(not(all(test, feature = "test-root")))]
    let first_write = write_manifest(dir, &m);
    if let Err(e) = first_write {
        line(format!("install manifest_failed win32={e}"));
        rollback(dir, &swaps, files);
        return Err(InstallError::Manifest(e));
    }
    let snap = reg::snapshot(&t.uninstall_key);
    let reg_result = snap.as_ref().map_err(|e| *e).and_then(|_| write_uninstall_entry(t, files, opts));
    if let Err(e) = reg_result {
        line(format!("install registry_failed win32={e}"));
        if let Ok(s) = &snap {
            let _ = reg::restore(&t.uninstall_key, s);
        }
        restore_manifest(dir, before.manifest_bytes.as_deref());
        rollback(dir, &swaps, files);
        return Err(InstallError::Registry(e));
    }
    line(format!("install registered version={}", opts.version));

    let mut report = Report::default();
    // 처음 설치: 자동 시작 값(체크 상자). 업데이트·다시 설치는 그대로 둔다.
    if opts.mode == Mode::Fresh && opts.autostart {
        if let Err(e) = reg::set_values(&t.run_key, &[(reg::RUN_VALUE, Val::Sz(t.run_value()))]) {
            line(format!("install autostart_failed win32={e}"));
            report.autostart_failed = true;
        }
    }
    // 바로 가기: 없거나 우리 것을 가리킬 때만 만든다(남의 같은 이름 바로 가기는 건드리지 않음).
    {
        let _com = shortcut::Com::init();
        let lnk = t.shortcut_path();
        let ours = matches!(fsops::kind(&lnk), Ok(Kind::Missing)) || shortcut::points_to(&lnk, &t.app_exe());
        let made = ours && std::fs::create_dir_all(&t.start_menu_dir).is_ok() && shortcut::create(&lnk, &t.app_exe()).is_ok();
        if !made {
            line(format!("install shortcut_skipped ours={ours}"));
            report.shortcut_failed = true;
        }
    }

    // 4. .pcdeck-old 정리 — 못 지운 것만 pending_old 에 남긴다
    let before_old = m.pending_old.len();
    m.pending_old.retain(|o| match fsops::remove_file_checked(&dir.join(o), None) {
        Removed::Deleted | Removed::Missing => false,
        Removed::Kept(k) => {
            line(format!("install old_kept name={o} why={}", k.code()));
            true
        }
    });
    if m.pending_old.len() != before_old {
        if let Err(e) = write_manifest(dir, &m) {
            // 목록에 없어진 파일 이름이 남을 뿐(제거 때 "없음" 으로 넘어간다) — 실패로 보지 않는다
            line(format!("install manifest_rewrite_failed win32={e}"));
        }
    }
    report.pending_old = m.pending_old.len();
    line(format!("install done pending_old={}", report.pending_old));
    Ok(report)
}

/// 이번 설치에서 건너뛸 문서 이름(R-045 CR1) — 옛 설치 목록에 없는 문서 이름인데 설치 폴더에 그 이름으로 이미 무엇이 있고, 그것이 새 파일과
/// 같은 내용의 보통 파일이 아니면 사용자가 둔 것으로 본다. 덮어쓰면 2단계가 `.pcdeck-old` 로 옮긴 뒤 4단계가 지워 되돌릴 수 없게 잃으므로,
/// 그 이름은 쓰지도 목록에 올리지도 않는다(목록 밖이라 제거도 건드리지 않음). 옮겨 두는 대신 건너뛰는 이유: 사용자 파일을 제자리에 그대로 두는
/// 쪽이 이름이 바뀌어 찾지 못하게 되는 쪽보다 안전하고, 문서는 없어도 앱 동작에 지장이 없다. 실행 파일 셋은 늘 바꾼다(앱 자체).
/// 목록이 없거나 읽지 못하면 어떤 문서 이름도 목록에 없는 것으로 본다(덮어쓰지 않는 쪽).
fn user_documents(dir: &Path, manifest_bytes: Option<&[u8]>, files: &[NewFile]) -> Vec<&'static str> {
    let listed: Vec<&str> = manifest_bytes.and_then(|b| manifest::parse(b).ok()).map(|m| m.files.iter().map(|e| e.name).collect()).unwrap_or_default();
    let mut kept = Vec::new();
    for f in files {
        if [APP_EXE, HOOK_EXE, SETUP_EXE].contains(&f.name) || listed.contains(&f.name) {
            continue;
        }
        let p = dir.join(f.name);
        let same = match fsops::kind(&p) {
            Ok(Kind::Missing) => continue,
            Ok(Kind::File) => fsops::hash_file(&p).is_ok_and(|h| h == f.sha256),
            _ => false,
        };
        if !same {
            line(format!("install user_file_kept name={}", f.name));
            kept.push(f.name);
        }
    }
    kept
}

fn write_uninstall_entry(t: &Target, files: &[&NewFile], opts: &Opts) -> Result<(), u32> {
    let dir = t.install_dir.display().to_string();
    let kib = files.iter().map(|f| f.bytes.len() as u64).sum::<u64>().div_ceil(1024);
    reg::set_values(
        &t.uninstall_key,
        &[
            ("DisplayName", Val::Sz("pcdeck".into())),
            ("DisplayVersion", Val::Sz(opts.version.to_string())),
            ("DisplayIcon", Val::Sz(format!("{dir}\\{APP_EXE},0"))),
            ("InstallLocation", Val::Sz(dir.clone())),
            ("UninstallString", Val::Sz(format!("\"{dir}\\{SETUP_EXE}\" /uninstall"))),
            ("EstimatedSize", Val::Dword(u32::try_from(kib).unwrap_or(u32::MAX))),
            ("NoModify", Val::Dword(1)),
            ("NoRepair", Val::Dword(1)),
            ("InstallDate", Val::Sz(opts.install_date.clone())),
        ],
    )?;
    // 시험 주입은 값을 다 쓴 **뒤에** 실패를 낸다 — 되돌림(`reg::restore`)이 실제로 바뀐 값을 되돌리는지 보게
    #[cfg(all(test, feature = "test-root"))]
    if take_fault(Fault::Registry) {
        return Err(FAULT_CODE);
    }
    Ok(())
}

/// 시험 전용 실패 주입(R-045 — 목록·제거 항목 단계의 되돌림 경로 시험). 시험 빌드에만 있다(운영·시험 기능 빌드 모두 없음).
/// 스레드마다 따로라 나란히 도는 다른 시험에 새지 않고, 한 번 쓰이면 꺼진다.
#[cfg(all(test, feature = "test-root"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    /// 3단계 첫 목록 쓰기가 아무것도 쓰지 못하고 실패
    Manifest,
    /// 제거 항목 값을 다 쓴 뒤 실패
    Registry,
}

#[cfg(all(test, feature = "test-root"))]
const FAULT_CODE: u32 = 5;

#[cfg(all(test, feature = "test-root"))]
thread_local! {
    pub(crate) static FAULT: std::cell::Cell<Option<Fault>> = const { std::cell::Cell::new(None) };
}

#[cfg(all(test, feature = "test-root"))]
fn take_fault(f: Fault) -> bool {
    FAULT.with(|c| {
        let hit = c.get() == Some(f);
        if hit {
            c.set(None);
        }
        hit
    })
}

/// 임시 파일에 쓴 뒤 원자 교체(`[R-11]`).
pub fn write_manifest(dir: &Path, m: &Manifest) -> Result<(), u32> {
    let tmp = dir.join(manifest::new_name(MANIFEST_NAME));
    let _ = fsops::remove_file_checked(&tmp, None);
    fsops::write_new(&tmp, manifest::to_json(m).as_bytes())?;
    fsops::replace_manifest(&tmp, &dir.join(MANIFEST_NAME)).inspect_err(|_| {
        let _ = fsops::remove_file_checked(&tmp, None);
    })
}

/// 실패 복구: 원래 목록 바이트로 되돌리거나(있었으면), 이번에 쓴 목록을 지운다(없었으면).
fn restore_manifest(dir: &Path, old: Option<&[u8]>) {
    let target = dir.join(MANIFEST_NAME);
    match old {
        Some(b) => {
            let tmp = dir.join(manifest::new_name(MANIFEST_NAME));
            let _ = fsops::remove_file_checked(&tmp, None);
            let ok = fsops::write_new(&tmp, b).and_then(|()| fsops::replace_manifest(&tmp, &target));
            line(format!("install manifest_restored ok={}", ok.is_ok()));
        }
        None => {
            let r = fsops::remove_file_checked(&target, None);
            line(format!("install manifest_removed result={r:?}"));
        }
    }
}

/// 이름 바꾸기 되돌리기(역순) + 남은 `.pcdeck-new` 정리.
fn rollback(dir: &Path, swaps: &[Swap], files: &[&NewFile]) {
    for s in swaps.iter().rev() {
        let cur = dir.join(s.name);
        if s.placed {
            let r = fsops::rename(&cur, &dir.join(manifest::new_name(s.name)));
            line(format!("rollback unplace name={} ok={}", s.name, r.is_ok()));
        }
        if s.had_old {
            let r = fsops::rename(&dir.join(manifest::old_name(s.name)), &cur);
            line(format!("rollback restore_old name={} ok={}", s.name, r.is_ok()));
        }
    }
    cleanup_new(dir, files);
}

fn cleanup_new(dir: &Path, files: &[&NewFile]) {
    for f in files {
        let r = fsops::remove_file_checked(&dir.join(manifest::new_name(f.name)), None);
        if r != Removed::Missing {
            line(format!("cleanup_new name={} result={r:?}", f.name));
        }
    }
}

/// 설치할 파일 셋: 담긴 앱 파일 둘 + 설치기 자신(제거용 사본 — 지금 실행 중인 파일 내용을 읽어 해시 계산) + 면책·개인정보·이용 조건
/// 문서 셋과 `LICENSE.txt`(R13 T-B5 · R-044 — **설치할 때의 언어** 판, `docs.rs`). 문서는 설치 목록에 올라가므로 제거 때 SHA-256 이 같을 때만 지운다.
pub fn payload_files(embedded: &[crate::payload::Embedded; 2], lang: crate::lang::Lang) -> Result<Vec<NewFile>, u32> {
    let mut v: Vec<NewFile> =
        embedded.iter().map(|e| NewFile { name: e.name, bytes: e.bytes.to_vec(), sha256: e.sha256.to_owned() }).collect();
    let me = std::env::current_exe().map_err(|e| e.raw_os_error().unwrap_or(0) as u32)?;
    let bytes = std::fs::read(&me).map_err(|e| e.raw_os_error().unwrap_or(0) as u32)?;
    let sha256 = crate::sha256::hex_of(&bytes);
    v.push(NewFile { name: SETUP_EXE, bytes, sha256 });
    for (name, bytes) in crate::docs::files(lang) {
        let sha256 = crate::sha256::hex_of(&bytes);
        v.push(NewFile { name, bytes, sha256 });
    }
    debug_assert!(v.iter().map(|f| f.name).eq([APP_EXE, HOOK_EXE, SETUP_EXE].into_iter().chain(crate::docs::NAMES).chain([crate::docs::LICENSE_NAME])));
    Ok(v)
}

#[cfg(all(test, feature = "test-root"))]
pub(crate) mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    pub(crate) fn file(name: &'static str, body: &[u8]) -> NewFile {
        NewFile { name, bytes: body.to_vec(), sha256: crate::sha256::hex_of(body) }
    }

    /// 시험 위치 가드 — 버려질 때(패닉 포함) 시험 HKCU 하위 키와 임시 폴더를 치운다(실제 위치는 만들지도 열지도 않음).
    pub(crate) struct Place {
        dir: TestDir,
        target: Target,
    }

    impl Place {
        pub(crate) fn path(&self) -> &Path {
            self.dir.path()
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            drop_reg(&self.target);
        }
    }

    pub(crate) fn place(tag: &str) -> (Place, Target) {
        let d = TestDir::adopt(std::env::temp_dir().join(format!("pcdeck-r6-unit-{}-{tag}", std::process::id())));
        std::fs::create_dir_all(d.path()).unwrap();
        let t = Target::test_place(d.path(), &format!(r"Software\pcdeck-test-unit-{}-{tag}", std::process::id())).unwrap();
        (Place { dir: d, target: t.clone() }, t)
    }

    pub(crate) fn drop_reg(t: &Target) {
        let reg_root = &t.test.as_ref().unwrap().reg;
        let _ = reg::delete_key(&t.uninstall_key);
        let _ = reg::delete_key(&format!(r"{reg_root}\Uninstall"));
        let _ = reg::delete_key(&t.run_key);
        let _ = reg::delete_key(reg_root);
    }

    fn opts(mode: Mode, v: Version) -> Opts {
        Opts { mode, autostart: true, version: v, install_date: "20261120".into() }
    }

    #[test]
    fn fresh_then_update_then_modes() {
        let (_d, t) = place("install");
        let v1 = Version(0, 1, 0);
        let files1 = vec![file(APP_EXE, b"app-1"), file(HOOK_EXE, b"hook-1"), file(SETUP_EXE, b"setup-1")];
        assert_eq!(detect(&t).version, None);
        let r = run(&t, &files1, &opts(Mode::Fresh, v1)).unwrap();
        assert_eq!(r.pending_old, 0);
        assert!(!r.autostart_failed && !r.shortcut_failed, "{r:?}");
        let m = manifest::parse(&std::fs::read(t.manifest_path()).unwrap()).unwrap();
        assert_eq!(m.version, v1);
        assert_eq!(m.files.len(), 3);
        assert_eq!(std::fs::read(t.install_dir.join(APP_EXE)).unwrap(), b"app-1");
        assert_eq!(reg::get_sz(&t.uninstall_key, "DisplayVersion").unwrap().as_deref(), Some("0.1.0"));
        assert_eq!(reg::get_sz(&t.uninstall_key, "DisplayName").unwrap().as_deref(), Some("pcdeck"));
        assert_eq!(reg::get_dword(&t.uninstall_key, "NoModify").unwrap(), Some(1));
        assert_eq!(reg::get_sz(&t.uninstall_key, "Publisher").unwrap(), None);
        assert_eq!(reg::get_sz(&t.run_key, reg::RUN_VALUE).unwrap(), Some(t.run_value()));
        assert!(t.shortcut_path().is_file());
        assert_eq!(detect(&t).version, Some(v1));
        assert_eq!(mode_for(Some(v1), v1), Mode::Reinstall);
        assert_eq!(mode_for(Some(v1), Version(0, 2, 0)), Mode::Update);
        assert_eq!(mode_for(Some(Version(0, 2, 0)), v1), Mode::Downgrade);

        // 업데이트: 자동 시작 값을 지운 상태에서 업데이트해도 다시 만들지 않는다(기존 유무 그대로)
        reg::delete_value(&t.run_key, reg::RUN_VALUE).unwrap();
        let v2 = Version(0, 2, 0);
        let files2 = vec![file(APP_EXE, b"app-2"), file(HOOK_EXE, b"hook-2"), file(SETUP_EXE, b"setup-2")];
        run(&t, &files2, &opts(Mode::Update, v2)).unwrap();
        assert_eq!(std::fs::read(t.install_dir.join(HOOK_EXE)).unwrap(), b"hook-2");
        assert_eq!(reg::get_sz(&t.run_key, reg::RUN_VALUE).unwrap(), None);
        assert_eq!(detect(&t).version, Some(v2));
        // .pcdeck-old·.pcdeck-new 가 남지 않음
        let names: Vec<String> = std::fs::read_dir(&t.install_dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| !n.ends_with(".pcdeck-old") && !n.ends_with(".pcdeck-new")), "{names:?}");
        // 실패 기록 줄에는 경로가 없다(SPEC-R6 §2.1)
        assert!(crate::log::tests::no_path_like_text(&crate::log::lines()), "{:?}", crate::log::lines());
        drop_reg(&t);
    }

    /// 사용 중인 파일(공유 삭제 없이 열린 .pcdeck-old 자리) → 업데이트 전체 거부, 기존 파일 그대로
    #[test]
    fn busy_stale_old_refuses_and_changes_nothing() {
        let (_d, t) = place("busy");
        let v1 = Version(0, 1, 0);
        run(&t, &[file(APP_EXE, b"a1"), file(HOOK_EXE, b"h1"), file(SETUP_EXE, b"s1")], &opts(Mode::Fresh, v1)).unwrap();
        let stale = t.install_dir.join(manifest::old_name(HOOK_EXE));
        std::fs::write(&stale, b"old hook still running").unwrap();
        // 공유 모드 READ 만으로 열어 둔다 = 지우기·이름 바꾸기 불가(실행 중 파일 흉내)
        use std::os::windows::fs::OpenOptionsExt;
        let _hold = std::fs::OpenOptions::new().read(true).share_mode(1).open(&stale).unwrap();
        let err = run(&t, &[file(APP_EXE, b"a2"), file(HOOK_EXE, b"h2"), file(SETUP_EXE, b"s2")], &opts(Mode::Update, Version(0, 2, 0)))
            .unwrap_err();
        assert!(err.is_in_use(), "{err:?}");
        assert_eq!(std::fs::read(t.install_dir.join(APP_EXE)).unwrap(), b"a1");
        assert_eq!(detect(&t).version, Some(v1));
        drop(_hold);
        drop_reg(&t);
    }

    /// 이름 바꾸기 중간 실패 → 되돌림(설치된 파일·목록 원래대로, .pcdeck-new 0)
    #[test]
    fn rename_failure_rolls_back() {
        let (_d, t) = place("rollback");
        run(&t, &[file(APP_EXE, b"a1"), file(HOOK_EXE, b"h1"), file(SETUP_EXE, b"s1")], &opts(Mode::Fresh, Version(0, 1, 0))).unwrap();
        // 훅 파일을 공유 삭제 없이 열어 두면 이름 바꾸기가 실패한다(앱 파일은 이미 바뀐 뒤 — 되돌려야 함)
        use std::os::windows::fs::OpenOptionsExt;
        let hold = std::fs::OpenOptions::new().read(true).share_mode(1).open(t.install_dir.join(HOOK_EXE)).unwrap();
        let err = run(&t, &[file(APP_EXE, b"a2"), file(HOOK_EXE, b"h2"), file(SETUP_EXE, b"s2")], &opts(Mode::Update, Version(0, 2, 0)))
            .unwrap_err();
        drop(hold);
        assert!(matches!(err, InstallError::Rename(_)), "{err:?}");
        assert_eq!(std::fs::read(t.install_dir.join(APP_EXE)).unwrap(), b"a1");
        assert_eq!(std::fs::read(t.install_dir.join(HOOK_EXE)).unwrap(), b"h1");
        let names: Vec<String> = std::fs::read_dir(&t.install_dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| !n.ends_with(".pcdeck-new") && !n.ends_with(".pcdeck-old")), "{names:?}");
        assert_eq!(detect(&t).version, Some(Version(0, 1, 0)));
        drop_reg(&t);
    }

    /// R13 T-B5 · R-044: 설치할 파일 셋 = 앱 둘 + 설치기 + 문서 셋 + `LICENSE.txt`(그 언어 판), 해시가 바이트와 맞다.
    #[test]
    fn payload_files_carry_the_documents_and_license_in_the_install_language() {
        use crate::lang::Lang;
        use crate::payload::Embedded;
        let h = |b: &[u8]| crate::sha256::hex_of(b);
        let pair = [
            Embedded { name: APP_EXE, bytes: b"app", sha256: Box::leak(h(b"app").into_boxed_str()) },
            Embedded { name: HOOK_EXE, bytes: b"hook", sha256: Box::leak(h(b"hook").into_boxed_str()) },
        ];
        for lang in [Lang::Ko, Lang::En] {
            let v = payload_files(&pair, lang).unwrap();
            let names: Vec<&str> = v.iter().map(|f| f.name).collect();
            assert_eq!(names, [APP_EXE, HOOK_EXE, SETUP_EXE, "DISCLAIMER.txt", "PRIVACY.txt", "TERMS.txt", "LICENSE.txt"]);
            for f in &v {
                assert_eq!(f.sha256, h(&f.bytes), "{}", f.name);
            }
            let disclaimer = &v[3];
            assert_eq!(disclaimer.bytes, crate::docs::file_bytes(lang, 0));
            let license = &v[6];
            assert_eq!(license.bytes, crate::docs::license_bytes(lang));
            assert!(license.bytes.starts_with(&[0xEF, 0xBB, 0xBF]), "LICENSE.txt 는 BOM 으로 시작");
        }
        // 두 언어 판은 내용이 다르다
        let ko = payload_files(&pair, Lang::Ko).unwrap();
        let en = payload_files(&pair, Lang::En).unwrap();
        assert_ne!(ko[3].bytes, en[3].bytes);
        assert_ne!(ko[6].bytes, en[6].bytes, "LICENSE.txt 머리 안내가 설치 언어 판");
    }

    /// 문서 셋과 `LICENSE.txt` 를 설치하면 설치 폴더에 풀리고 설치 목록에 오르며, 업데이트 때 다른 언어 판으로 바뀌어도 `.pcdeck-old`·`.pcdeck-new` 가 남지 않는다.
    #[test]
    fn documents_are_installed_listed_and_replaced_on_update() {
        use crate::lang::Lang;
        let (_d, t) = place("docs");
        let docs_of = |lang| crate::docs::files(lang).into_iter().map(|(n, b)| file(n, &b)).collect::<Vec<_>>();
        let mk = |tag: &[u8], lang| {
            let mut v = vec![file(APP_EXE, &[tag, b"-app"].concat()), file(HOOK_EXE, &[tag, b"-hook"].concat()), file(SETUP_EXE, &[tag, b"-setup"].concat())];
            v.extend(docs_of(lang));
            v
        };
        run(&t, &mk(b"1", Lang::Ko), &opts(Mode::Fresh, Version(0, 1, 0))).unwrap();
        let m = manifest::parse(&std::fs::read(t.manifest_path()).unwrap()).unwrap();
        let listed: Vec<&str> = m.files.iter().map(|e| e.name).collect();
        assert_eq!(listed, [APP_EXE, HOOK_EXE, SETUP_EXE, "DISCLAIMER.txt", "PRIVACY.txt", "TERMS.txt", "LICENSE.txt"]);
        for (n, b) in crate::docs::files(Lang::Ko) {
            assert_eq!(std::fs::read(t.install_dir.join(n)).unwrap(), b, "{n}");
        }
        // 영어 판으로 업데이트
        run(&t, &mk(b"2", Lang::En), &opts(Mode::Update, Version(0, 2, 0))).unwrap();
        for (n, b) in crate::docs::files(Lang::En) {
            assert_eq!(std::fs::read(t.install_dir.join(n)).unwrap(), b, "{n}");
        }
        let names: Vec<String> = std::fs::read_dir(&t.install_dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| !n.ends_with(".pcdeck-old") && !n.ends_with(".pcdeck-new")), "{names:?}");
        assert_eq!(names.len(), 8, "실행 파일 셋 + 문서 셋 + LICENSE.txt + 목록: {names:?}");
        drop_reg(&t);
    }

    /// R-044: 옛 설치(설치 폴더 파일 일곱 = 실행 파일 셋 + 문서 셋 + 목록, `LICENSE.txt` 없음)를 새 설치기가 읽어 업데이트하면 `LICENSE.txt` 가 새로
    /// 풀리고 목록에 오르며, 옛 파일은 그대로 새 판으로 바뀐다(`.pcdeck-old`·`.pcdeck-new` 0).
    #[test]
    fn update_from_an_old_seven_file_install_adds_the_license() {
        use crate::lang::Lang;
        let (_d, t) = place("old7");
        let mk = |tag: &[u8], with_license: bool| {
            let mut v = vec![file(APP_EXE, &[tag, b"-app"].concat()), file(HOOK_EXE, &[tag, b"-hook"].concat()), file(SETUP_EXE, &[tag, b"-setup"].concat())];
            v.extend(crate::docs::files(Lang::Ko).into_iter().filter(|(n, _)| with_license || *n != crate::docs::LICENSE_NAME).map(|(n, b)| file(n, &b)));
            v
        };
        let old = mk(b"1", false);
        assert_eq!(old.len(), 6, "옛 설치가 담는 파일 = 실행 파일 셋 + 문서 셋(설치 목록 자신은 따로 쓴다)");
        run(&t, &old, &opts(Mode::Fresh, Version(0, 1, 0))).unwrap();
        let m = manifest::parse(&std::fs::read(t.manifest_path()).unwrap()).unwrap();
        assert_eq!(m.files.len(), 6);
        assert!(!t.install_dir.join("LICENSE.txt").exists());

        run(&t, &mk(b"2", true), &opts(Mode::Update, Version(0, 2, 0))).unwrap();
        let m = manifest::parse(&std::fs::read(t.manifest_path()).unwrap()).unwrap();
        let listed: Vec<&str> = m.files.iter().map(|e| e.name).collect();
        assert_eq!(listed, [APP_EXE, HOOK_EXE, SETUP_EXE, "DISCLAIMER.txt", "PRIVACY.txt", "TERMS.txt", "LICENSE.txt"]);
        assert_eq!(std::fs::read(t.install_dir.join("LICENSE.txt")).unwrap(), crate::docs::license_bytes(Lang::Ko));
        assert_eq!(std::fs::read(t.install_dir.join(APP_EXE)).unwrap(), b"2-app");
        let names: Vec<String> = std::fs::read_dir(&t.install_dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| !n.ends_with(".pcdeck-old") && !n.ends_with(".pcdeck-new")), "{names:?}");
        assert_eq!(names.len(), 8, "{names:?}");
        assert_eq!(detect(&t).version, Some(Version(0, 2, 0)));
        drop_reg(&t);
    }

    fn listing(t: &Target) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(&t.install_dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    fn arm(f: Fault) {
        FAULT.with(|c| c.set(Some(f)));
    }

    fn fault_was_used() -> bool {
        FAULT.with(|c| c.get()).is_none()
    }

    /// R-045: 처음 설치에서 제거 항목 값을 다 쓴 뒤 실패 → 레지스트리(없던 키)·목록(없던 파일 — `restore_manifest` 의 '없었으면 지움')·
    /// 설치 파일이 모두 없던 상태로 돌아간다. 자동 시작 값도 만들지 않는다.
    #[test]
    fn registry_failure_on_fresh_install_leaves_nothing_behind() {
        let (_d, t) = place("regfail-fresh");
        arm(Fault::Registry);
        let err = run(&t, &[file(APP_EXE, b"a1"), file(HOOK_EXE, b"h1"), file(SETUP_EXE, b"s1")], &opts(Mode::Fresh, Version(0, 1, 0)))
            .unwrap_err();
        assert!(fault_was_used());
        assert!(matches!(err, InstallError::Registry(_)), "{err:?}");
        assert_eq!(listing(&t), Vec::<String>::new(), "설치 파일·목록·.pcdeck-new·.pcdeck-old 0");
        for name in ["DisplayName", "DisplayVersion", "UninstallString", "InstallLocation"] {
            assert_eq!(reg::get_sz(&t.uninstall_key, name).unwrap(), None, "{name} 가 남았다");
        }
        assert_eq!(reg::get_sz(&t.run_key, reg::RUN_VALUE).unwrap(), None, "자동 시작 값도 만들지 않는다");
        assert_eq!(detect(&t), Installed { version: None, manifest_bytes: None });
        drop_reg(&t);
    }

    /// 업데이트가 3단계에서 실패했을 때 옛 설치(v1)가 바이트 그대로인지 본다.
    fn v1_intact(t: &Target, manifest_before: &[u8]) {
        assert_eq!(std::fs::read(t.install_dir.join(APP_EXE)).unwrap(), b"a1");
        assert_eq!(std::fs::read(t.install_dir.join(HOOK_EXE)).unwrap(), b"h1");
        assert_eq!(std::fs::read(t.install_dir.join(SETUP_EXE)).unwrap(), b"s1");
        assert_eq!(std::fs::read(t.manifest_path()).unwrap(), manifest_before, "목록 바이트가 업데이트 전과 같다"); // text-exempt: 시험 단언 메시지(화면 문구 아님)
        assert_eq!(reg::get_sz(&t.uninstall_key, "DisplayVersion").unwrap().as_deref(), Some("0.1.0"));
        assert_eq!(detect(&t).version, Some(Version(0, 1, 0)));
        let names = listing(t);
        assert!(names.iter().all(|n| !n.ends_with(".pcdeck-old") && !n.ends_with(".pcdeck-new")), "{names:?}");
        assert_eq!(names.len(), 4, "실행 파일 셋 + 목록: {names:?}"); // text-exempt: 시험 단언 메시지(화면 문구 아님)
    }

    fn v1_installed(tag: &str) -> (Place, Target, Vec<u8>) {
        let (d, t) = place(tag);
        run(&t, &[file(APP_EXE, b"a1"), file(HOOK_EXE, b"h1"), file(SETUP_EXE, b"s1")], &opts(Mode::Fresh, Version(0, 1, 0))).unwrap();
        let before = std::fs::read(t.manifest_path()).unwrap();
        (d, t, before)
    }

    fn v2_files() -> Vec<NewFile> {
        vec![file(APP_EXE, b"a2"), file(HOOK_EXE, b"h2"), file(SETUP_EXE, b"s2")]
    }

    /// R-045: 업데이트 중 제거 항목 값을 다 쓴 뒤 실패 → 파일(이름 바꾸기 되돌림)·목록(옛 바이트 다시 씀)·레지스트리(사본대로) 세 겹이 모두
    /// 업데이트 전으로.
    #[test]
    fn registry_failure_on_update_restores_files_list_and_registry() {
        let (_d, t, before) = v1_installed("regfail-update");
        arm(Fault::Registry);
        let err = run(&t, &v2_files(), &opts(Mode::Update, Version(0, 2, 0))).unwrap_err();
        assert!(fault_was_used());
        assert!(matches!(err, InstallError::Registry(_)), "{err:?}");
        v1_intact(&t, &before);
        drop_reg(&t);
    }

    /// R-045: 업데이트 중 첫 목록 쓰기 실패 → 파일 되돌림, 목록·레지스트리는 손대지 않은 그대로.
    #[test]
    fn manifest_failure_on_update_rolls_back_files() {
        let (_d, t, before) = v1_installed("manfail-update");
        arm(Fault::Manifest);
        let err = run(&t, &v2_files(), &opts(Mode::Update, Version(0, 2, 0))).unwrap_err();
        assert!(fault_was_used());
        assert!(matches!(err, InstallError::Manifest(_)), "{err:?}");
        v1_intact(&t, &before);
        drop_reg(&t);
    }

    /// R-045 CR1: 옛 목록에 없는 문서 이름으로 사용자가 둔 파일(내용이 우리 파일과 다름)은 업데이트가 덮어쓰지도(`.pcdeck-old` 로 옮긴 뒤 지우게
    /// 됨) 목록에 올리지도 않는다 — 그 이름은 이번 설치에서 건너뛴다. 내용이 우리 파일과 같으면 그대로 받아 목록에 올린다.
    #[test]
    fn update_keeps_a_user_file_under_an_unlisted_document_name() {
        use crate::lang::Lang;
        let (_d, t) = place("userdoc");
        let exes = |tag: &[u8]| vec![file(APP_EXE, &[tag, b"-app"].concat()), file(HOOK_EXE, &[tag, b"-hook"].concat()), file(SETUP_EXE, &[tag, b"-setup"].concat())];
        // 옛 설치 = 실행 파일 셋뿐(문서를 담기 전 판)
        run(&t, &exes(b"1"), &opts(Mode::Fresh, Version(0, 1, 0))).unwrap();
        let mine = b"my own license notes - not from pcdeck".to_vec();
        std::fs::write(t.install_dir.join("LICENSE.txt"), &mine).unwrap();
        let docs = crate::docs::files(Lang::Ko);
        let terms = docs.iter().find(|(n, _)| *n == "TERMS.txt").unwrap().1.clone();
        std::fs::write(t.install_dir.join("TERMS.txt"), &terms).unwrap();

        let mut new = exes(b"2");
        new.extend(docs.iter().map(|(n, b)| file(n, b)));
        run(&t, &new, &opts(Mode::Update, Version(0, 2, 0))).unwrap();

        assert_eq!(std::fs::read(t.install_dir.join("LICENSE.txt")).unwrap(), mine, "사용자 파일 바이트가 그대로 남는다");
        assert_eq!(std::fs::read(t.install_dir.join("TERMS.txt")).unwrap(), terms);
        let m = manifest::parse(&std::fs::read(t.manifest_path()).unwrap()).unwrap();
        let listed: Vec<&str> = m.files.iter().map(|e| e.name).collect();
        assert_eq!(listed, [APP_EXE, HOOK_EXE, SETUP_EXE, "DISCLAIMER.txt", "PRIVACY.txt", "TERMS.txt"], "사용자 파일은 목록에 없다");
        assert_eq!(std::fs::read(t.install_dir.join(APP_EXE)).unwrap(), b"2-app");
        let names = listing(&t);
        assert!(names.iter().all(|n| !n.ends_with(".pcdeck-old") && !n.ends_with(".pcdeck-new")), "{names:?}");
        assert_eq!(names.len(), 8, "실행 파일 셋 + 문서 셋 + 사용자 LICENSE.txt + 목록: {names:?}");
        assert!(crate::log::lines().iter().any(|l| l == "install user_file_kept name=LICENSE.txt"));
        assert_eq!(detect(&t).version, Some(Version(0, 2, 0)));
        drop_reg(&t);
    }

    #[test]
    fn junction_install_dir_refused() {
        let (d, t) = place("junction");
        let real = d.path().join("elsewhere");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::create_dir_all(t.install_dir.parent().unwrap()).unwrap();
        let ok = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&t.install_dir)
            .arg(&real)
            .output()
            .is_ok_and(|o| o.status.success());
        if !ok {
            eprintln!("정션을 만들지 못해 이 시험은 건너뜀");
            return;
        }
        assert_eq!(run(&t, &[file(APP_EXE, b"a")], &opts(Mode::Fresh, Version(0, 1, 0))).unwrap_err(), InstallError::InstallDirReparse);
        assert_eq!(std::fs::read_dir(&real).unwrap().count(), 0);
        drop_reg(&t);
    }
}
