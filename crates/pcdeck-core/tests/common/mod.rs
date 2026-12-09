//! 시험 공통 도우미 — 모든 DB 시험은 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더에서만 돈다
//! (03 §8.2 #1, RG5). 폴더는 이 시험 묶음이 **자기 세션에서 만든 것만** 시험이 끝날 때 정리한다
//! (R-018, `test_dir.rs` — quarantine-doctrine §1 면제 "시험이 만든 임시 픽스처". `PCDECK_KEEP_TEST_DIRS=1` 이면 남김).

#![allow(dead_code)]

pub mod test_dir;

use pcdeck_core::db::Database;
use pcdeck_core::home::{DataHome, MapEnv, ProtectedRoots, RunMode};
use std::path::{Path, PathBuf};

pub use test_dir::TestDir;

/// 시험 묶음 공통 하한 — C:(임시 폴더가 있는 드라이브) 여유가 이보다 적으면 무거운 시험을 거부한다(R-018 ④).
pub const MIN_FREE_GIB: u64 = 20;
const GIB: u64 = 1 << 30;

/// 시험마다 다른 새 폴더 경로 (만들지는 않는다 — DB 열기가 만든다). 이 시험 묶음이 끝날 때 지울 목록에 올라간다.
pub fn fresh_dir(name: &str) -> PathBuf {
    let dir = test_dir::fresh_path("pcdeck-core-tests", name);
    test_dir::own(&dir);
    dir
}

/// `fresh_dir` + 시험 범위 가드 — 값이 버려질 때(패닉 포함) 폴더가 바로 지워진다. 경로는 `guard.path()`.
pub fn fresh_guard(name: &str) -> TestDir {
    TestDir::adopt(fresh_dir(name))
}

/// 실제 알려진 폴더를 보호 목록으로 쓰는 시험 모드 데이터 폴더.
pub fn test_home(name: &str) -> DataHome {
    let dir = fresh_dir(name);
    let env = MapEnv::default().with("PCDECK_HOME", dir.as_os_str());
    DataHome::resolve(RunMode::Test, &env, ProtectedRoots::from_os().unwrap()).unwrap()
}

pub fn open_test_db(name: &str) -> Database {
    Database::open(&test_home(name), "0.1.0-test", 1_000).unwrap()
}

/// `path` 가 있는 드라이브의 사용자에게 열린 여유 바이트(`GetDiskFreeSpaceExW`).
pub fn free_bytes(path: &Path) -> u64 {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::PCWSTR;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut avail = 0u64;
    // SAFETY: NUL 로 끝나는 UTF-16 경로와 유효한 출력 변수 하나(나머지 둘은 선택 인자 None).
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut avail), None, None) }.unwrap();
    avail
}

/// 무거운 시험(희소 1 GiB·대량 합성) 앞의 디스크 여유 하한: 여유가 `MIN_FREE_GIB` + `extra_bytes` 미만이면 이유를 출력하고
/// 시험을 거부(패닉)한다. 시작 전 확인이라 아직 아무것도 만들지 않은 상태다.
pub fn require_free_disk(extra_bytes: u64, what: &str) {
    let free = free_bytes(&std::env::temp_dir());
    let need = MIN_FREE_GIB * GIB + extra_bytes;
    if free < need {
        let msg = format!(
            "디스크 여유 부족으로 시험을 거부합니다({what}): 여유 {:.1} GiB < 필요 {:.1} GiB(하한 {MIN_FREE_GIB} GiB + 예상 {:.1} GiB). 먼저 공간을 확보하세요.",
            free as f64 / GIB as f64,
            need as f64 / GIB as f64,
            extra_bytes as f64 / GIB as f64
        );
        eprintln!("{msg}");
        panic!("{msg}");
    }
}
