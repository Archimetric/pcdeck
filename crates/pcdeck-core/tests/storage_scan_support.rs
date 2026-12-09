//! R3-T1 시험 공통 도우미 — `storage_scan.rs`·`storage_rules.rs` 가 `#[path]` 로 끌어 쓴다(이 파일 자체도 시험 묶음으로
//! 빌드되지만 시험은 0개).
//!
//! 모든 파일 작업은 `%TEMP%\pcdeck-r3\<실행ID>\` 시험 트리 안에서만 한다(MASTERPLAN-R3 §0 시험 안전). 이 도우미는
//! 시험 트리 밖을 지우거나 옮기지 않는다 — 트리는 실행마다 새로 만들고, **그 시험이 끝나면(`Env` 가 버려질 때) 가드가 그 실행ID
//! 폴더를 정리한다**(R-018, `common/test_dir.rs`. `PCDECK_KEEP_TEST_DIRS=1` 이면 남김). `Env` 없이 `tree()` 만 쓰는 시험의 폴더는
//! 이 시험 묶음 프로세스가 끝날 때 정리된다. 수정 시각은 `File::set_modified`(속성 쓰기가 아니라 시각 쓰기 — 시험 트리
//! 안에서만), 큰 파일은 희소 파일(디스크를 쓰지 않음 — 그래도 시험 끝에 정리된다).

#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use pcdeck_core::db::Database;
use pcdeck_core::home::{DataHome, RunMode};
use pcdeck_core::storage::roots::{InjectedLayout, StorageRoots};
use pcdeck_core::storage::rules::{DAY_MS, RuleContext};
use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// `%TEMP%\pcdeck-r3\t1-<pid>-<ms>-<n>\<이름>` 을 만들고(실행ID 폴더는 지울 목록에 먼저 올린다) (실행ID 폴더, 그 안 `<이름>`) 를 돌려준다.
fn tree_run(name: &str) -> (PathBuf, PathBuf) {
    let run = common::test_dir::fresh_path("pcdeck-r3", "t1");
    common::test_dir::own(&run);
    let dir = run.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    (run, dir)
}

/// `%TEMP%\pcdeck-r3\t1-<pid>-<ms>-<n>\<이름>` 을 만들어 돌려준다(이 시험 묶음이 끝날 때 정리됨).
pub fn tree(name: &str) -> PathBuf {
    tree_run(name).1
}

/// 무거운 시험 앞의 디스크 여유 하한(R-018 ④) — C: 여유가 20 GiB + `extra_bytes` 미만이면 이유를 출력하고 거부한다.
pub fn require_free_disk(extra_bytes: u64, what: &str) {
    common::require_free_disk(extra_bytes, what);
}

pub fn write(path: &Path, bytes: &[u8]) {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).unwrap();
    }
    std::fs::write(path, bytes).unwrap();
}

pub fn mkdir(path: &Path) {
    std::fs::create_dir_all(path).unwrap();
}

/// 파일·폴더의 수정 시각을 `ms`(Unix 밀리초)로. 폴더는 `FILE_FLAG_BACKUP_SEMANTICS` 로 연다.
pub fn set_mtime(path: &Path, ms: i64) {
    const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let f = OpenOptions::new().access_mode(FILE_WRITE_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path).unwrap();
    f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_millis(ms as u64)).unwrap();
}

/// 트리 안 모든 파일·폴더의 수정 시각을 `ms` 로(깊은 것부터 — 자식을 고치면 부모 시각이 바뀌므로). 정션은 건드리지 않는다.
pub fn age_tree(root: &Path, ms: i64) {
    fn walk(p: &Path, ms: i64) {
        let meta = std::fs::symlink_metadata(p).unwrap();
        if meta.file_type().is_symlink() {
            return;
        }
        if meta.is_dir() {
            for e in std::fs::read_dir(p).unwrap() {
                walk(&e.unwrap().path(), ms);
            }
        }
        set_mtime(p, ms);
    }
    walk(root, ms);
}

pub fn now() -> i64 {
    pcdeck_core::now_ms()
}

pub fn days_ago(d: i64) -> i64 {
    now() - d * DAY_MS
}

/// 시험 트리 안에 정션(대상도 시험 트리 안). 일반 사용자도 만들 수 있다.
pub fn junction(link: &Path, target: &Path) {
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

/// 큰 파일(논리 크기 = 로컬 차지 = `len`) — `large_files_profile`(≥ 1 GiB) 시험용. 희소가 아닌 파일에 끝 위치만 정한다
/// (`SetEndOfFile` — NTFS 는 클러스터를 할당하지만 유효 데이터 길이는 0 이라 0 을 써 넣지 않는다: 만드는 데 시간이 거의 안 들고
/// 디스크는 `len` 만큼 잠깐 차지한다). R3-D8 O-5 부터 스캔은 희소 파일을 로컬 차지(`GetCompressedFileSizeW`)로 세므로, "1 GiB
/// 이상 파일" 시험은 희소 파일이 아니라 이 파일을 쓴다. 시험 끝에 가드가 정리한다(R-018 ③).
pub fn big_file(path: &Path, len: u64) {
    common::require_free_disk(len, "대용량 시험 파일(미리 할당)");
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).unwrap();
    }
    let f = std::fs::File::create(path).unwrap();
    f.set_len(len).unwrap();
}

/// 희소 파일(논리 크기 `len`, 디스크 할당 거의 0) — 로컬 차지 시험용(R3-D8 O-5: 스캔은 논리 크기가 아니라 할당 크기로 센다).
pub fn sparse_file(path: &Path, len: u64) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::FSCTL_SET_SPARSE;
    // R-018 ④: 희소 파일을 지원하지 않는 곳으로 복사·이동되면 논리 크기만큼 차지한다 — 여유 하한(20 GiB) + 그 크기가 없으면 거부
    common::require_free_disk(len, "희소 대용량 시험 파일");
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).unwrap();
    }
    let f = std::fs::File::create(path).unwrap();
    let mut ret = 0u32;
    // SAFETY: 이 시험이 막 만든 파일의 유효한 핸들, 입력·출력 버퍼 없음(FSCTL_SET_SPARSE 기본 = 희소 켬).
    unsafe { DeviceIoControl(HANDLE(f.as_raw_handle()), FSCTL_SET_SPARSE, None, 0, None, 0, Some(&mut ret), None) }.unwrap();
    f.set_len(len).unwrap();
}

/// 시험 모드 데이터 폴더 + DB + 주입 루트. 버려질 때(패닉 포함) 시험 트리·데이터 폴더(희소 대용량 파일 포함)를 지운다 —
/// 가드 필드는 DB 뒤에 둔다(필드는 선언 순서로 버려지므로 DB 가 먼저 닫힌다).
pub struct Env {
    pub tree: PathBuf,
    pub layout: InjectedLayout,
    pub home: DataHome,
    pub db: Database,
    _tree_guard: common::TestDir,
    _home_guard: common::TestDir,
}

impl Env {
    pub fn new(name: &str) -> Env {
        let (run, tree) = tree_run(name);
        let tree_guard = common::TestDir::adopt(run);
        let layout = InjectedLayout::standard(&tree);
        for p in [&layout.profile, &layout.local_app_data, &layout.temp, &layout.system_drive] {
            mkdir(p);
        }
        let home = common::test_home(&format!("r3t1-{name}"));
        let home_guard = common::TestDir::adopt(home.root().to_path_buf());
        let db = Database::open(&home, "0.1.0-r3t1", 1_000).unwrap();
        Env { tree, layout, home, db, _tree_guard: tree_guard, _home_guard: home_guard }
    }

    pub fn roots(&self) -> StorageRoots {
        StorageRoots::injected(RunMode::Test, &self.layout, self.home.root()).unwrap()
    }

    pub fn ctx(&self) -> RuleContext {
        RuleContext::load(self.db.conn(), self.roots(), now()).unwrap()
    }

    pub fn ctx_with(&self, roots: StorageRoots) -> RuleContext {
        RuleContext::load(self.db.conn(), roots, now()).unwrap()
    }

    pub fn profile(&self) -> &Path {
        &self.layout.profile
    }

    pub fn temp(&self) -> &Path {
        &self.layout.temp
    }

    pub fn local(&self) -> &Path {
        &self.layout.local_app_data
    }

    /// `cloud_roots` 행 하나(T2 가 쓸 표 — 시험은 직접 넣는다).
    pub fn register_cloud_root(&self, path: &Path, trust: &str) -> i64 {
        self.db
            .conn()
            .execute(
                "INSERT INTO cloud_roots (provider_key, display_name, root_path, sync_root_id, client_exe_name, trust_level, visible,
                 detected_at_ms, last_seen_at_ms) VALUES ('onedrive', '시험 클라우드', ?1, 'OneDrive!시험', 'OneDrive.exe', ?2, 1, 1, 1)",
                rusqlite::params![path.to_str().unwrap(), trust],
            )
            .unwrap();
        self.db.conn().last_insert_rowid()
    }

    /// 사용자 규칙(`quarantine_move`) 행 하나.
    pub fn add_user_rule(&self, key: &str, path: &Path, category: &str) -> i64 {
        self.db
            .conn()
            .execute(
                "INSERT INTO cleanup_rules (rule_key, category, label_ko, explanation_ko, path_pattern, kind, min_age_days, builtin, enabled)
                 VALUES (?1, ?2, '사용자 규칙', '시험', ?3, 'quarantine_move', 0, 0, 1)",
                rusqlite::params![key, category, path.to_str().unwrap()],
            )
            .unwrap();
        self.db.conn().last_insert_rowid()
    }
}

/// `cleanup_items` 한 행(시험이 읽는 칸).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub path: String,
    pub rule_id: Option<i64>,
    pub category: String,
    pub size: i64,
    pub last_modified: Option<i64>,
    pub action: String,
    pub recommended: bool,
    pub explanation: String,
    pub error_detail: Option<String>,
}

pub fn rows(db: &Database, scan_id: i64) -> Vec<Row> {
    let mut st = db
        .conn()
        .prepare(
            "SELECT path, rule_id, category, size_bytes, last_modified_at_ms, proposed_action, recommended, explanation_ko, error_detail
             FROM cleanup_items WHERE scan_id = ?1 ORDER BY id",
        )
        .unwrap();
    st.query_map([scan_id], |r| {
        Ok(Row {
            path: r.get(0)?,
            rule_id: r.get(1)?,
            category: r.get(2)?,
            size: r.get(3)?,
            last_modified: r.get(4)?,
            action: r.get(5)?,
            recommended: r.get::<_, i64>(6)? == 1,
            // R13 T-B4a: 칸은 문구 키 모양으로 저장된다 — 시험은 한국어로 풀어 본다
            explanation: pcdeck_core::storage::explain::render(&r.get::<_, Option<String>>(7)?.unwrap_or_default(), pcdeck_core::i18n::Lang::Ko),
            error_detail: r.get(8)?,
        })
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

/// 경로가 정확히 `p` 인 행.
pub fn row_at<'a>(rows: &'a [Row], p: &Path) -> &'a Row {
    let want = p.to_str().unwrap().to_lowercase();
    rows.iter().find(|r| r.path.to_lowercase() == want).unwrap_or_else(|| panic!("행 없음: {want}\n{rows:#?}"))
}

pub fn has_row(rows: &[Row], p: &Path) -> bool {
    let want = p.to_str().unwrap().to_lowercase();
    rows.iter().any(|r| r.path.to_lowercase() == want)
}

/// `p` 안(같음 제외)에 있는 행들.
pub fn rows_under<'a>(rows: &'a [Row], p: &Path) -> Vec<&'a Row> {
    let base = format!("{}\\", p.to_str().unwrap().to_lowercase());
    rows.iter().filter(|r| r.path.to_lowercase().starts_with(&base)).collect()
}

pub fn rule_id(db: &Database, key: &str) -> i64 {
    db.conn().query_row("SELECT id FROM cleanup_rules WHERE rule_key = ?1", [key], |r| r.get(0)).unwrap()
}
