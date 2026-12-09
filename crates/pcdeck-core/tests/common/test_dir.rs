//! 시험 임시 폴더 가드 (R-018 ②③, `docs/dev/BUILD-TEST-HYGIENE.md` §2·§3).
//!
//! 이 파일 하나가 모든 시험 묶음의 임시 폴더 정리를 맡는다 — `crates/pcdeck-core/tests/common/mod.rs` 가 `pub mod test_dir` 로
//! 끌어 쓰고, 공통 모듈이 없는 묶음(`pcdeck-hook` 시험, `pcdeck-core`·`pcdeck` 의 `#[cfg(test)]` 단위 시험, hookcfg 도우미)은
//! `#[path]` 로 이 파일을 직접 끌어 쓴다. 정리 호출(`remove_dir_all`·`remove_dir`)은 이 파일에 각 한 곳뿐이다(`tools/check_cleanup_paths.py`).
//!
//! 규칙(근거: quarantine-doctrine §1 면제 "시험이 자기 세션에서 만든 임시 픽스처"):
//! - **자기가 만든 것만** 지운다. 만들기 전에 경로를 등록(`own`)하고, 등록된 경로만 지운다. 등록 안 된 경로·`%TEMP%` 밖·
//!   `%TEMP%` 바로 아래 첫 조각이 `pcdeck-` 로 시작하지 않는 경로는 거부한다. 실제 폴더·DB·보관함·`~/.claude` 는 등록될 길이 없다.
//!   지우기 직전에 한 번 더 정규화(`canonicalize`)해서 `%TEMP%\pcdeck-…` 안인지 확인하고, 재분석 지점(정션·심볼릭 링크)이면
//!   따라가지 않고 거부한다.
//! - 세 길로 지운다. ① `TestDir` 가드 — 시험 하나의 범위(값이 버려질 때·패닉으로 풀릴 때도). 대용량 시험 파일(희소 1 GiB)은
//!   그 시험의 가드 범위 안에 둔다. ② 프로세스 끝 청소(`atexit`) — 값을 돌려주는 도우미(`fresh_dir` 등)가 등록만 하고 가드를
//!   못 쥐는 폴더를 이 시험 묶음 프로세스가 끝날 때 한꺼번에 지운다. 둘 다 같은 등록 목록을 쓴다. ③ **시작 때 낡은 폴더 청소**
//!   (`startup_sweep`, 프로세스당 한 번 — 첫 `own` 에서) — 시간 초과·강제 종료로 ①②가 못 돈 실행이 남긴 폴더를 다음 실행이 치운다.
//! - 낡은 폴더 = `%TEMP%\pcdeck-<묶음>\<이름>-<pid>-<ms>-<n>` 모양이고, 이름의 pid 프로세스가 **지금 살아 있지 않고**, 마지막
//!   활동(폴더·바로 아래 항목의 수정 시각, 이름의 만든 시각 중 가장 늦은 것)이 30분보다 오래된 것. 살아 있는 다른 시험 프로세스의
//!   폴더·이 프로세스의 폴더·이름 모양이 다른 폴더(다른 도구의 결과 폴더 등)는 건드리지 않는다.
//! - 환경 변수 `PCDECK_KEEP_TEST_DIRS=1` 이면 지우지 않는다(실패 진단용). 시작 청소만 같은 묶음의 최근 5개를 빼고 낡은 것을 치운다.
//! - 정리 실패(파일 잠김 등)는 시험을 실패시키지 않는다 — stderr 한 줄(`pcdeck 시험 정리 실패(무시): …`).
//! - 이 프로세스가 만든 `%TEMP%\pcdeck-…` 첫 조각 폴더(묶음 폴더)는 프로세스 끝 청소 때 **비어 있으면** 함께 치운다(원래 있던
//!   빈 폴더 포함). 비어 있지 않으면 `remove_dir` 이 실패해 그대로 남는다. 시작 청소는 30분 넘게 빈 채로 있는 묶음 폴더도 치운다.

#![allow(dead_code)]

use std::collections::HashSet;
use std::ops::Deref;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, Once};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 이 변수가 `1` 이면 시험이 끝나도 임시 폴더를 남긴다.
pub const KEEP_ENV: &str = "PCDECK_KEEP_TEST_DIRS";
/// 낡았다고 보는 최소 나이(마지막 활동 이후).
pub const STALE_MIN_AGE: Duration = Duration::from_secs(30 * 60);
/// 남김 표시일 때 묶음마다 둘 최근 폴더 수.
pub const KEEP_RECENT: usize = 5;

const REPARSE_POINT: u32 = 0x400;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const STILL_ACTIVE: u32 = 259;
const ERROR_ACCESS_DENIED: i32 = 5;
/// 한 폴더의 "바로 아래 항목" 수정 시각을 볼 때 읽는 최대 개수(큰 폴더에서 오래 걸리지 않게).
const MAX_ENTRIES_PEEKED: usize = 256;

static SEQ: AtomicU32 = AtomicU32::new(0);
/// 이 프로세스가 만들 폴더(지울 권리가 있는 경로).
static OWNED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
/// 이 프로세스가 `own` 한 경로가 든 `%TEMP%` 바로 아래 묶음 폴더 — 끝 청소에서 비어 있으면 치운다.
static TOPS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static HOOK: Once = Once::new();
static STARTUP: Once = Once::new();

unsafe extern "C" {
    /// C 런타임 — 프로세스가 끝날 때 부를 함수 등록(MSVC CRT `atexit`).
    fn atexit(callback: extern "C" fn()) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> *mut core::ffi::c_void;
    fn GetExitCodeProcess(process: *mut core::ffi::c_void, exit_code: *mut u32) -> i32;
    fn CloseHandle(object: *mut core::ffi::c_void) -> i32;
}

extern "C" fn sweep_at_exit() {
    // 되감기가 `extern "C"` 밖으로 나가면 abort 되므로 어떤 경우에도 여기서 멈춘다.
    let _ = std::panic::catch_unwind(sweep);
}

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn install_hook() {
    HOOK.call_once(|| {
        // SAFETY: 인자 없는 `extern "C"` 함수 하나를 CRT 에 등록할 뿐이다(프로세스 수명 동안 유효한 함수).
        let _ = unsafe { atexit(sweep_at_exit) };
    });
}

/// `PCDECK_KEEP_TEST_DIRS=1` 인가.
pub fn keep() -> bool {
    std::env::var(KEEP_ENV).ok().as_deref() == Some("1")
}

fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

/// `%TEMP%\<group>\<name>-<pid>-<ms>-<n>` — 만들지도 등록하지도 않는다.
pub fn fresh_path(group: &str, name: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    std::env::temp_dir().join(group).join(format!("{name}-{}-{}-{n}", std::process::id(), now_ms()))
}

fn is_pcdeck_name(first: &std::ffi::OsStr) -> bool {
    first.to_string_lossy().to_lowercase().starts_with("pcdeck-")
}

/// 지워도 되는 모양의 경로인가(순수 판정): 절대 경로·`..` 없음·`%TEMP%` 아래·`%TEMP%` 바로 아래 첫 조각이 `pcdeck-` 로 시작.
pub fn is_removable_shape(path: &Path, temp: &Path) -> bool {
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return false;
    }
    let Ok(rest) = path.strip_prefix(temp) else { return false };
    match rest.components().next() {
        Some(Component::Normal(first)) => is_pcdeck_name(first),
        _ => false,
    }
}

/// 정규화(심볼릭 링크·정션을 풀어 실제 위치로)한 뒤에도 `temp` 아래 `pcdeck-…` 첫 조각 안인가. 없는 경로는 `false`.
pub fn is_canonically_inside_pcdeck_temp(path: &Path, temp: &Path) -> bool {
    let (Ok(real), Ok(real_temp)) = (std::fs::canonicalize(path), std::fs::canonicalize(temp)) else { return false };
    match real.strip_prefix(&real_temp).ok().and_then(|r| r.components().next()) {
        Some(Component::Normal(first)) => is_pcdeck_name(first),
        _ => false,
    }
}

fn is_reparse(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & REPARSE_POINT != 0
}

fn top_of(path: &Path, temp: &Path) -> Option<PathBuf> {
    match path.strip_prefix(temp).ok()?.components().next()? {
        Component::Normal(first) => Some(temp.join(first)),
        _ => None,
    }
}

/// 이 경로를 이 프로세스가 지울 목록에 올린다. **폴더를 만들기 전에** 부른다. 프로세스의 첫 호출은 낡은 폴더 청소도 한다.
pub fn own(path: &Path) {
    install_hook();
    STARTUP.call_once(startup_sweep);
    let temp = std::env::temp_dir();
    if let Some(top) = top_of(path, &temp) {
        let mut tops = lock(&TOPS);
        if !tops.contains(&top) {
            tops.push(top);
        }
    }
    let mut v = lock(&OWNED);
    if !v.iter().any(|p| p == path) {
        v.push(path.to_path_buf());
    }
}

/// 지우기 관문 — 모양(`%TEMP%\pcdeck-…`)·정규화 후 위치·재분석 지점 여부를 모두 통과해야 지운다. 이 파일의 유일한 트리 삭제 호출.
/// 반환 = 지웠거나 이미 없음. 거부·실패는 stderr 한 줄.
fn remove_checked(path: &Path) -> bool {
    let temp = std::env::temp_dir();
    if !is_removable_shape(path, &temp) {
        eprintln!("pcdeck 시험 정리 거부(경로 모양): {}", path.display());
        return false;
    }
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return true,
        Err(e) => {
            eprintln!("pcdeck 시험 정리 실패(무시): {} — {e}", path.display());
            return false;
        }
        Ok(m) if is_reparse(&m) => {
            eprintln!("pcdeck 시험 정리 거부(재분석 지점 — 따라가지 않음): {}", path.display());
            return false;
        }
        Ok(_) => {}
    }
    if !is_canonically_inside_pcdeck_temp(path, &temp) {
        eprintln!("pcdeck 시험 정리 거부(정규화한 위치가 임시 폴더의 pcdeck- 밖): {}", path.display());
        return false;
    }
    match std::fs::remove_dir_all(path) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(e) => {
            eprintln!("pcdeck 시험 정리 실패(무시): {} — {e}", path.display());
            false
        }
    }
}

/// 이 파일의 유일한 비재귀 폴더 삭제 호출 — 빈 폴더 또는 정션 자체(안을 따라가지 않는다). 호출하기 전에 모양을 확인한 경로만 넘긴다.
fn unlink_dir(path: &Path) -> bool {
    std::fs::remove_dir(path).is_ok()
}

/// 비어 있는 묶음 폴더 하나를 치운다(비어 있지 않으면 삭제가 실패해 그대로 남는다). 모양·재분석 지점 검사 포함.
fn remove_empty_top(top: &Path) -> bool {
    let temp = std::env::temp_dir();
    if !is_removable_shape(top, &temp) || top.components().count() != temp.components().count() + 1 {
        return false;
    }
    match std::fs::symlink_metadata(top) {
        Ok(m) if m.is_dir() && !is_reparse(&m) => unlink_dir(top),
        _ => false,
    }
}

/// `%TEMP%\pcdeck-…` 안의 정션(재분석 폴더) **그 자체**만 치운다 — 가리키는 곳은 따라가지 않는다. 재분석 지점이 아니면 아무것도 안 한다.
/// 시험이 일부러 만든 정션(재분석 지점 거부 시험)의 뒷정리용.
pub fn remove_link(link: &Path) -> bool {
    let temp = std::env::temp_dir();
    if !is_removable_shape(link, &temp) {
        return false;
    }
    match std::fs::symlink_metadata(link) {
        // 정션은 `is_dir()` 가 거짓·재분석 속성만 참으로 읽힌다(`is_symlink`) — 재분석 속성으로 판정한다.
        Ok(m) if is_reparse(&m) => unlink_dir(link),
        _ => false,
    }
}

/// 지운다(`keep` 이면 등록을 풀고 그대로 둠). 등록 안 된 경로는 아무것도 하지 않는다. 지운 뒤에도 등록은 프로세스 끝 청소까지
/// 남긴다 — 지우다 실패(잠김)했거나, 지운 뒤 늦게 도는 스레드·서비스가 같은 폴더에 파일을 다시 만든 경우를 끝에서 다시 치운다.
pub fn retire(path: &Path, keep: bool) {
    let owned = lock(&OWNED).iter().any(|p| p == path);
    if !owned {
        return;
    }
    if keep {
        lock(&OWNED).retain(|p| p != path);
    } else {
        remove_checked(path);
    }
}

/// 프로세스 끝 청소 — 남은 등록 경로를 모두 지우고, 이 프로세스가 건드린 묶음 폴더가 비었으면 치운다.
pub fn sweep() {
    let leftovers: Vec<PathBuf> = std::mem::take(&mut *lock(&OWNED));
    if keep() {
        return;
    }
    for p in &leftovers {
        remove_checked(p);
    }
    let tops: Vec<PathBuf> = std::mem::take(&mut *lock(&TOPS));
    for top in tops {
        remove_empty_top(&top);
    }
}

// ---------------------------------------------------------------- 시작 때 낡은 폴더 청소

/// 프로세스 `pid` 가 지금 살아 있는가. 열 수 없는데 이유가 접근 거부면 살아 있는 것으로 본다(지우지 않는 쪽이 안전).
pub fn pid_alive(pid: u32) -> bool {
    if pid == std::process::id() {
        return true;
    }
    if pid == 0 {
        return false;
    }
    // SAFETY: 값 인자 셋뿐인 조회 호출. 돌려받은 핸들은 아래에서 한 번 닫는다.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return std::io::Error::last_os_error().raw_os_error() == Some(ERROR_ACCESS_DENIED);
    }
    let mut code = 0u32;
    // SAFETY: 위에서 연 유효한 핸들과 이 스택의 변수 하나. 끝나면 핸들을 닫는다.
    let ok = unsafe { GetExitCodeProcess(handle, &mut code) };
    // SAFETY: 위에서 연 핸들을 한 번 닫는다.
    unsafe { CloseHandle(handle) };
    ok == 0 || code == STILL_ACTIVE
}

/// 이름 끝 `-<pid>-<ms>-<n>` 조각에서 `(pid, 만든 시각 ms)`. 앞에 이름 조각이 있어야 하고 `ms` 는 10자리 이상 숫자여야 한다.
pub fn parse_run_suffix(name: &str) -> Option<(u32, u128)> {
    let mut parts = name.rsplitn(4, '-');
    let n = parts.next()?;
    let ms = parts.next()?;
    let pid = parts.next()?;
    let head = parts.next()?;
    if head.is_empty() || n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if ms.len() < 10 || !ms.bytes().all(|b| b.is_ascii_digit()) || pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((pid.parse().ok()?, ms.parse().ok()?))
}

fn modified_ms(meta: &std::fs::Metadata) -> u128 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis()).unwrap_or(0)
}

/// 폴더의 마지막 활동 시각(ms) — 폴더 자신·바로 아래 항목의 수정 시각과 이름에 든 만든 시각 중 가장 늦은 것.
fn last_activity_ms(dir: &Path, meta: &std::fs::Metadata, made_ms: u128) -> u128 {
    let mut latest = modified_ms(meta).max(made_ms);
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten().take(MAX_ENTRIES_PEEKED) {
            if let Ok(m) = e.metadata() {
                latest = latest.max(modified_ms(&m));
            }
        }
    }
    latest
}

/// 묶음 폴더 `top`(`%TEMP%\pcdeck-…`) 아래의 낡은 시험 폴더를 지운다. 반환 = 지운 폴더 목록.
/// - 순수 판정은 인자로 받는다(`now_ms`·`min_age`·`alive`) — 시험이 시계와 프로세스 목록을 바꿔 끼운다.
/// - `keep_recent = Some(n)` 이면 마지막 활동이 가장 늦은 `n` 개(살아 있는 것 포함)는 낡았어도 남긴다.
/// - 묶음 폴더가 `temp` 아래 `pcdeck-…` 가 아니거나, 재분석 지점이거나, 정규화하면 밖이면 아무것도 하지 않는다.
///   아래 항목 중 재분석 지점·폴더가 아닌 것·이름 모양(`-<pid>-<ms>-<n>`)이 다른 것은 건드리지 않는다.
pub fn sweep_stale_top(
    top: &Path,
    temp: &Path,
    now_ms: u128,
    min_age: Duration,
    keep_recent: Option<usize>,
    alive: &dyn Fn(u32) -> bool,
) -> Vec<PathBuf> {
    let mut removed = Vec::new();
    if !is_removable_shape(top, temp) || top.components().count() != temp.components().count() + 1 {
        return removed;
    }
    match std::fs::symlink_metadata(top) {
        Ok(m) if m.is_dir() && !is_reparse(&m) => {}
        _ => return removed,
    }
    if !is_canonically_inside_pcdeck_temp(top, temp) {
        return removed;
    }
    let Ok(rd) = std::fs::read_dir(top) else { return removed };
    // (마지막 활동, 경로, 낡았나)
    let mut runs: Vec<(u128, PathBuf, bool)> = Vec::new();
    for e in rd.flatten() {
        let path = e.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if !meta.is_dir() || is_reparse(&meta) {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let Some((pid, made_ms)) = parse_run_suffix(&name) else { continue };
        let activity = last_activity_ms(&path, &meta, made_ms);
        let old_enough = now_ms.saturating_sub(activity) >= min_age.as_millis();
        let stale = old_enough && pid != std::process::id() && !alive(pid);
        runs.push((activity, path, stale));
    }
    runs.sort_by(|a, b| b.0.cmp(&a.0));
    let protected = keep_recent.unwrap_or(0);
    for (i, (_, path, stale)) in runs.into_iter().enumerate() {
        if stale && i >= protected && remove_checked(&path) {
            removed.push(path);
        }
    }
    removed
}

/// `%TEMP%` 바로 아래 `pcdeck-…` 묶음 폴더 전부에 `sweep_stale_top` 을 적용하고, 30분 넘게 빈 채인 묶음 폴더는 치운다.
fn startup_sweep() {
    let temp = std::env::temp_dir();
    let kept = keep();
    let keep_recent = if kept { Some(KEEP_RECENT) } else { None };
    let now = now_ms();
    let Ok(rd) = std::fs::read_dir(&temp) else { return };
    let mut seen = HashSet::new();
    for e in rd.flatten() {
        let top = e.path();
        if !seen.insert(top.clone()) || !is_pcdeck_name(&e.file_name()) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&top) else { continue };
        if !meta.is_dir() || is_reparse(&meta) {
            continue;
        }
        let removed = sweep_stale_top(&top, &temp, now, STALE_MIN_AGE, keep_recent, &pid_alive);
        // 방금 낡은 폴더를 치워서 비었거나, 30분 넘게 빈 채인 묶음 폴더는 함께 치운다(비어 있지 않으면 삭제가 실패해 남는다).
        if !kept && (!removed.is_empty() || now.saturating_sub(modified_ms(&meta)) >= STALE_MIN_AGE.as_millis()) {
            remove_empty_top(&top);
        }
    }
}

/// 시험 하나의 임시 폴더 가드. 값이 버려질 때(패닉으로 풀릴 때 포함) 폴더를 지운다.
pub struct TestDir {
    path: PathBuf,
}

impl TestDir {
    /// `%TEMP%\<group>\<name>-<pid>-<ms>-<n>` 를 등록하고 만든다.
    pub fn new(group: &str, name: &str) -> TestDir {
        let path = fresh_path(group, name);
        own(&path);
        std::fs::create_dir_all(&path).unwrap();
        TestDir { path }
    }

    /// 이 시험이 만들(또는 만든) 폴더를 가드에 넘긴다. 이미 `own` 으로 등록된 경로면 그대로, 아니면 여기서 등록한다.
    pub fn adopt(path: PathBuf) -> TestDir {
        own(&path);
        TestDir { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Deref for TestDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for TestDir {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        retire(&self.path, keep());
    }
}
