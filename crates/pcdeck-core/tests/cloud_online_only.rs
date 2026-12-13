//! R3-T2 — 온라인 전용 미리보기·적용·재측정 (IF-05, F-03.14·15, MASTERPLAN-R3 D-11) — **주입 속성 계층**.
//!
//! 실제 OneDrive·실제 파일을 쓰지 않는다: 루트 원천도, 파일 시스템(열거·속성·`AllocationSize`·속성 쓰기)도, 동기화 앱
//! 실행 여부도 가짜다. 확인하는 것: PINNED 건너뜀·설정 가능 비트만 쓰기·폴더/루트 밖/링크 너머 쓰기 0·
//! `CLIENT_NOT_RUNNING`·실험적 2차 확인·기록 먼저·부분 실패·재측정(예약 전·효과·효과 없음·멱등·꺼진 제공자 미룸·7일 포기)·
//! 다음 시작 보충. 모든 DB 는 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더(시험 모드).

mod common;

use pcdeck_core::cloud::fs::{ClientProbe, CloudFs};
use pcdeck_core::cloud::online_only::{self, ApplyRequest, SETTABLE_MASK, VerifyOutcome, attributes_to_write};
use pcdeck_core::cloud::registry::{EnumError, RawSyncRoot, SyncRootRead, SyncRootSource};
use pcdeck_core::cloud::{CloudError, record, roots};
use pcdeck_core::db::Database;
use pcdeck_core::event_log::Actor;
use pcdeck_core::storage::fsops::read::{DirEntry, FileId, FileIdSource, HandleInfo, Visit, WalkEvent, WalkSummary};
use pcdeck_core::storage::fsops::{
    ATTR_ARCHIVE, ATTR_DIRECTORY, ATTR_HIDDEN, ATTR_OFFLINE, ATTR_PINNED, ATTR_READONLY, ATTR_RECALL_ON_DATA_ACCESS,
    ATTR_RECALL_ON_OPEN, ATTR_REPARSE_POINT, ATTR_SPARSE_FILE, ATTR_UNPINNED, FsError, IO_REPARSE_TAG_MOUNT_POINT,
};
use pcdeck_core::storage::types::CloudActionResult;
use rusqlite::{Connection, params};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

const MIB: u64 = 1024 * 1024;
const CLOUD_TAG: u32 = 0x9000_601A; // S-3 실측 태그(CLOUD_6)
const ROOT: &str = r"C:\FakeSync\OneDrive";

// ---------------- 주입 계층 ----------------

#[derive(Clone, Debug)]
struct Node {
    attrs: u32,
    tag: u32,
    alloc: u64,
    /// 이 경로를 stat 하면 돌려줄 Win32 오류(제공자 꺼짐 362 등).
    stat_error: Option<i64>,
}

/// 가짜 파일 시스템 — 키 = 대문자 경로.
#[derive(Default)]
struct FakeFs {
    nodes: RefCell<BTreeMap<String, (PathBuf, Node)>>,
    writes: RefCell<Vec<(PathBuf, u32)>>,
    stats: Cell<u64>,
    fail_write: RefCell<BTreeSet<String>>,
    on_first_write: RefCell<Option<Box<dyn Fn()>>>,
}

fn key(p: &Path) -> String {
    p.to_string_lossy().to_uppercase()
}

impl FakeFs {
    fn dir(&self, p: &str) -> &Self {
        self.put(p, Node { attrs: ATTR_DIRECTORY, tag: 0, alloc: 0, stat_error: None })
    }
    fn file(&self, p: &str, attrs: u32, alloc: u64) -> &Self {
        let tag = if attrs & ATTR_REPARSE_POINT != 0 { CLOUD_TAG } else { 0 };
        self.put(p, Node { attrs, tag, alloc, stat_error: None })
    }
    fn junction(&self, p: &str) -> &Self {
        self.put(p, Node { attrs: ATTR_DIRECTORY | ATTR_REPARSE_POINT, tag: IO_REPARSE_TAG_MOUNT_POINT, alloc: 0, stat_error: None })
    }
    fn put(&self, p: &str, n: Node) -> &Self {
        let path = PathBuf::from(p);
        self.nodes.borrow_mut().insert(key(&path), (path, n));
        self
    }
    fn node(&self, p: &str) -> Node {
        self.nodes.borrow()[&key(Path::new(p))].1.clone()
    }
    fn edit(&self, p: &str, f: impl FnOnce(&mut Node)) {
        f(&mut self.nodes.borrow_mut().get_mut(&key(Path::new(p))).unwrap().1);
    }
    /// 동기화 엔진이 하는 일 흉내 — UNPINNED 이고 PINNED 아닌 파일의 로컬 할당을 0 으로.
    fn provider_frees_space(&self) {
        for (_, (_, n)) in self.nodes.borrow_mut().iter_mut() {
            if n.attrs & ATTR_UNPINNED != 0 && n.attrs & ATTR_PINNED == 0 {
                n.alloc = 0;
                n.attrs |= ATTR_RECALL_ON_DATA_ACCESS | ATTR_OFFLINE;
            }
        }
    }
    fn writes(&self) -> Vec<(PathBuf, u32)> {
        self.writes.borrow().clone()
    }
    fn children(&self, dir: &Path) -> Vec<(PathBuf, Node)> {
        self.nodes.borrow().values().filter(|(p, _)| p.parent() == Some(dir)).cloned().collect()
    }
}

fn handle_info(n: &Node) -> HandleInfo {
    HandleInfo {
        attributes: n.attrs,
        reparse_tag: n.tag,
        allocation_size: n.alloc,
        end_of_file: n.alloc,
        is_directory: n.attrs & ATTR_DIRECTORY != 0,
        number_of_links: 1,
        last_write_ms: 0,
        change_ms: 0,
        creation_ms: 0,
        file_id: FileId { volume_serial: 1, id: [0; 16], source: FileIdSource::FileIdInfo },
    }
}

impl CloudFs for FakeFs {
    fn walk(&self, root: &Path, visit: &mut dyn FnMut(WalkEvent<'_>) -> Visit) -> Result<WalkSummary, FsError> {
        let info = self.stat(root)?;
        if info.is_name_surrogate() {
            return Err(FsError::Refused("root_is_name_surrogate"));
        }
        if !info.is_directory {
            return Err(FsError::Refused("root_not_directory"));
        }
        let mut summary = WalkSummary::default();
        let mut stack = vec![(root.to_path_buf(), 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            summary.dirs_listed += 1;
            for (path, n) in self.children(&dir) {
                summary.entries += 1;
                let entry = DirEntry {
                    name: OsString::from(path.file_name().unwrap()),
                    attributes: n.attrs,
                    reparse_tag: n.tag,
                    size: n.alloc,
                    last_write_ms: 0,
                };
                match visit(WalkEvent::Entry { path: &path, depth: depth + 1, entry: &entry }) {
                    Visit::Stop => {
                        summary.stopped = true;
                        return Ok(summary);
                    }
                    Visit::Descend if entry.is_dir() && !entry.is_name_surrogate() => stack.push((path, depth + 1)),
                    Visit::Descend if entry.is_name_surrogate() => summary.surrogates_not_followed += 1,
                    _ => {}
                }
            }
        }
        Ok(summary)
    }

    fn stat(&self, path: &Path) -> Result<HandleInfo, FsError> {
        self.stats.set(self.stats.get() + 1);
        let nodes = self.nodes.borrow();
        let (_, n) = nodes.get(&key(path)).ok_or(FsError::os("CreateFileW", 2))?;
        if let Some(code) = n.stat_error {
            return Err(FsError::os("CreateFileW", code));
        }
        Ok(handle_info(n))
    }

    fn set_attributes(&self, path: &Path, attributes: u32) -> Result<(), FsError> {
        if self.writes.borrow().is_empty()
            && let Some(f) = self.on_first_write.borrow().as_ref()
        {
            f();
        }
        self.writes.borrow_mut().push((path.to_path_buf(), attributes));
        if self.fail_write.borrow().contains(&key(path)) {
            return Err(FsError::os("set_attributes", 5));
        }
        let mut nodes = self.nodes.borrow_mut();
        let (_, n) = nodes.get_mut(&key(path)).ok_or(FsError::os("set_attributes", 2))?;
        n.attrs = (n.attrs & !(SETTABLE_MASK | ATTR_UNPINNED | ATTR_PINNED)) | attributes;
        Ok(())
    }
}

struct Probe(Result<bool, i64>);

impl ClientProbe for Probe {
    fn is_running(&self, exe_name: &str) -> Result<bool, i64> {
        assert!(exe_name.eq_ignore_ascii_case("OneDrive.exe"), "근거 있는 실행 파일 이름만 묻는다");
        self.0
    }
}

const RUNNING: Probe = Probe(Ok(true));

struct Source(SyncRootRead);

impl SyncRootSource for Source {
    fn read(&self) -> Result<SyncRootRead, EnumError> {
        Ok(self.0.clone())
    }
}

fn register(conn: &Connection, roots_: &[(&str, &str)], now: i64) -> Vec<i64> {
    let src = Source(SyncRootRead {
        roots: roots_.iter().map(|(id, p)| RawSyncRoot { sync_root_id: (*id).to_owned(), root_path: PathBuf::from(p) }).collect(),
        unreadable: vec![],
    });
    roots::refresh(conn, &src, now).unwrap().visible.iter().map(|r| r.id).collect()
}

/// 표준 가짜 트리. 루트 안: 내려받은 자리표시자 2개(하나는 읽기 전용·숨김), PINNED 1개, 이미 온라인 전용 1개,
/// RECALL_ON_OPEN 1개, 하위 폴더 파일 1개, 루트 밖을 가리키는 정션(그 아래 파일은 걷기에서 보이면 안 됨).
/// 루트 밖: 형제 폴더 `OneDrive2` 파일, 정션 대상 폴더 파일.
fn standard_tree() -> FakeFs {
    let fs = FakeFs::default();
    fs.dir(r"C:\FakeSync")
        .dir(ROOT)
        .file(r"C:\FakeSync\OneDrive\a.bin", ATTR_ARCHIVE | ATTR_REPARSE_POINT, 10 * MIB)
        .file(r"C:\FakeSync\OneDrive\보고서.docx", ATTR_ARCHIVE | ATTR_READONLY | ATTR_HIDDEN | ATTR_REPARSE_POINT | ATTR_SPARSE_FILE, 4 * MIB)
        .file(r"C:\FakeSync\OneDrive\keep.bin", ATTR_ARCHIVE | ATTR_REPARSE_POINT | ATTR_PINNED, 5 * MIB)
        .file(
            r"C:\FakeSync\OneDrive\done.bin",
            ATTR_ARCHIVE | ATTR_REPARSE_POINT | ATTR_SPARSE_FILE | ATTR_OFFLINE | ATTR_UNPINNED | ATTR_RECALL_ON_DATA_ACCESS,
            0,
        )
        .file(r"C:\FakeSync\OneDrive\virtual.bin", ATTR_RECALL_ON_OPEN | ATTR_REPARSE_POINT, 0)
        .dir(r"C:\FakeSync\OneDrive\sub")
        .file(r"C:\FakeSync\OneDrive\sub\b.bin", ATTR_ARCHIVE | ATTR_REPARSE_POINT, 3 * MIB)
        .junction(r"C:\FakeSync\OneDrive\link")
        // 정션 "아래" 로 보이는 가짜 항목 — 걷기가 정션에 들어가면 보인다(들어가면 안 됨)
        .file(r"C:\FakeSync\OneDrive\link\outside.bin", ATTR_ARCHIVE, 7 * MIB)
        .dir(r"C:\FakeSync\OneDrive2")
        .file(r"C:\FakeSync\OneDrive2\x.bin", ATTR_ARCHIVE, 9 * MIB);
    fs
}

const PERSONAL: &str = "OneDrive!S-1-5-21-1-2-3-1001!Personal";
const BUSINESS: &str = "OneDrive!S-1-5-21-1-2-3-1001!Business1";

fn never() -> bool {
    false
}

fn count(c: &Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn events(c: &Connection) -> Vec<(String, String, String)> {
    let mut s = c.prepare("SELECT level, actor, detail_json FROM event_log WHERE kind = 'cloud_event' ORDER BY id").unwrap();
    s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().collect::<Result<_, _>>().unwrap()
}

// ---------------- 시험 ----------------

/// 미리보기: 쓰기 0(파일·DB), PINNED·RECALL_ON_OPEN·정션 너머 제외, 크기 = AllocationSize 합.
#[test]
fn preview_counts_without_writing_anything() {
    let db = common::open_test_db("cloud-preview");
    let ids = register(db.conn(), &[(PERSONAL, ROOT)], 1);
    let fs = standard_tree();
    let p = online_only::preview(db.conn(), &fs, &RUNNING, ids[0], Path::new(ROOT), &never, 10).unwrap();
    assert_eq!(p.files_matched, 4, "a·보고서·done·sub\\b (keep=PINNED, virtual=RECALL_ON_OPEN, 정션 너머 제외)");
    assert_eq!(p.bytes_local, 17 * MIB);
    assert_eq!((p.skipped_pinned, p.already_unpinned, p.not_local, p.unreadable), (1, 1, 1, 0));
    assert_eq!(p.client_running, Some(true));
    assert!(!p.experimental);
    assert!(fs.writes().is_empty(), "미리보기는 속성을 쓰지 않는다");
    assert_eq!(count(db.conn(), "SELECT count(*) FROM cloud_actions"), 0);
    assert_eq!(count(db.conn(), "SELECT count(*) FROM event_log WHERE kind = 'cloud_event'"), 0);

    // 하위 폴더만
    let sub = online_only::preview(db.conn(), &fs, &RUNNING, ids[0], Path::new(r"C:\FakeSync\OneDrive\sub"), &never, 11).unwrap();
    assert_eq!((sub.files_matched, sub.bytes_local), (1, 3 * MIB));
}

/// 경로·루트 오류: 루트 밖·형제 이름·`..`·정션·파일·숨은 루트·없는 루트 — 모두 쓰기 0, 행 0.
#[test]
fn path_and_root_errors() {
    let db = common::open_test_db("cloud-paths");
    let ids = register(db.conn(), &[(PERSONAL, ROOT)], 1);
    let fs = standard_tree();
    let pv = |id: i64, p: &str| online_only::preview(db.conn(), &fs, &RUNNING, id, Path::new(p), &never, 5).map(|_| ());
    assert_eq!(pv(ids[0], r"C:\FakeSync\OneDrive2").unwrap_err(), CloudError::NotUnderRoot);
    assert_eq!(pv(ids[0], r"C:\FakeSync").unwrap_err(), CloudError::NotUnderRoot);
    assert_eq!(pv(ids[0], r"C:\FakeSync\OneDrive\link").unwrap_err(), CloudError::NotUnderRoot, "정션은 루트 밖을 가리킬 수 있다");
    assert_eq!(pv(ids[0], r"C:\FakeSync\OneDrive\..\OneDrive2").unwrap_err().code(), "INVALID_REQUEST");
    assert_eq!(pv(ids[0], r"C:\FakeSync\OneDrive\a.bin").unwrap_err(), CloudError::InvalidPath("not_a_folder"));
    assert_eq!(pv(ids[0], r"C:\FakeSync\OneDrive\없음").unwrap_err(), CloudError::InvalidPath("not_found"));
    assert_eq!(pv(9_999, ROOT).unwrap_err().code(), "ROOT_NOT_FOUND");
    let req = |p: &'static str| ApplyRequest { root_id: ids[0], path: Path::new(p), confirm_experimental: true };
    assert_eq!(
        online_only::apply(db.conn(), &fs, &RUNNING, req(r"C:\FakeSync\OneDrive2"), Actor::User, &never, 6).unwrap_err().code(),
        "NOT_UNDER_ROOT"
    );
    // 루트가 사라지면(visible=0) ROOT_NOT_FOUND
    register(db.conn(), &[], 7);
    assert_eq!(pv(ids[0], ROOT).unwrap_err(), CloudError::RootNotFound);
    assert!(fs.writes().is_empty());
    assert_eq!(count(db.conn(), "SELECT count(*) FROM cloud_actions"), 0);
}

/// 적용: 쓴 파일 = PINNED·이미 온라인 전용·RECALL_ON_OPEN·폴더·정션 너머·루트 밖을 뺀 것, 값 = 설정 가능 비트 + UNPINNED.
/// `cloud_actions` 행(requested, 5분 뒤 예약)·`cloud_event`(user, info).
#[test]
fn apply_writes_only_settable_bits_on_eligible_files() {
    let db = common::open_test_db("cloud-apply");
    let ids = register(db.conn(), &[(PERSONAL, ROOT)], 1);
    let fs = standard_tree();
    let before_keep = fs.node(r"C:\FakeSync\OneDrive\keep.bin").attrs;
    let out = online_only::apply(
        db.conn(),
        &fs,
        &RUNNING,
        ApplyRequest { root_id: ids[0], path: Path::new(ROOT), confirm_experimental: false },
        Actor::User,
        &never,
        1_000,
    )
    .unwrap();
    let mut written: Vec<(String, u32)> = fs.writes().into_iter().map(|(p, a)| (p.to_string_lossy().into_owned(), a)).collect();
    written.sort();
    assert_eq!(
        written,
        vec![
            (r"C:\FakeSync\OneDrive\a.bin".to_owned(), ATTR_ARCHIVE | ATTR_UNPINNED),
            (r"C:\FakeSync\OneDrive\sub\b.bin".to_owned(), ATTR_ARCHIVE | ATTR_UNPINNED),
            (r"C:\FakeSync\OneDrive\보고서.docx".to_owned(), ATTR_ARCHIVE | ATTR_READONLY | ATTR_HIDDEN | ATTR_UNPINNED),
        ],
        "PINNED·이미 온라인 전용·RECALL_ON_OPEN·폴더·정션 너머·루트 밖에는 쓰지 않는다"
    );
    for (_, a) in fs.writes() {
        assert_eq!(a & !(SETTABLE_MASK | ATTR_UNPINNED), 0, "재분석·희소·오프라인·회수·PINNED 비트를 넘기지 않음");
    }
    assert_eq!(fs.node(r"C:\FakeSync\OneDrive\keep.bin").attrs, before_keep, "항상 유지 파일은 그대로");
    assert_eq!(
        (out.files_matched, out.files_requested, out.files_failed, out.skipped_pinned, out.already_unpinned, out.not_local),
        (4, 4, 0, 1, 1, 1)
    );
    assert_eq!((out.bytes_before, out.bytes_estimated_freed, out.result), (17 * MIB, 17 * MIB, CloudActionResult::Requested));

    let row = record::get_action(db.conn(), out.action_id).unwrap().unwrap();
    assert_eq!(row.cloud_root_id, ids[0]);
    assert_eq!(row.target_path.as_deref(), Some(Path::new(ROOT)));
    assert_eq!((row.files_matched, row.bytes_before), (Some(4), Some((17 * MIB) as i64)));
    assert_eq!((row.requested_at_ms, row.verify_due_at_ms, row.verified_at_ms), (1_000, Some(1_000 + 300_000), None));
    assert_eq!(row.result, Some(CloudActionResult::Requested));
    let note = row.note.unwrap();
    assert!(note.starts_with("set=3;already=1;failed=0;denied=0;pinned=1;not_local=1"), "{note}");
    assert!(!note.contains('\\') && !note.contains("OneDrive"), "note 에 경로 없음");
    let run_id: Option<i64> =
        db.conn().query_row("SELECT run_id FROM cloud_actions WHERE id = ?1", params![out.action_id], |r| r.get(0)).unwrap();
    assert_eq!(run_id, None);
    let ev = events(db.conn());
    assert_eq!(ev.len(), 1);
    assert_eq!((ev[0].0.as_str(), ev[0].1.as_str()), ("info", "user"));
    assert!(ev[0].2.contains("\"event\":\"online_only\"") && ev[0].2.contains("\"result\":\"requested\""), "{}", ev[0].2);
}

/// 동기화 앱이 꺼져 있으면 CLIENT_NOT_RUNNING — 쓰기 0, `cloud_actions` 0행, `cloud_event`(warn) 1행.
/// 프로세스 목록을 못 읽으면(모름) 막지 않는다 — 효과는 재측정이 말한다.
#[test]
fn client_not_running_refuses_before_any_write() {
    let db = common::open_test_db("cloud-client-off");
    let ids = register(db.conn(), &[(PERSONAL, ROOT)], 1);
    let fs = standard_tree();
    let req = ApplyRequest { root_id: ids[0], path: Path::new(ROOT), confirm_experimental: false };
    let err = online_only::apply(db.conn(), &fs, &Probe(Ok(false)), req, Actor::User, &never, 5).unwrap_err();
    assert_eq!(err, CloudError::ClientNotRunning);
    assert_eq!(err.code(), "CLIENT_NOT_RUNNING");
    assert!(fs.writes().is_empty());
    assert_eq!(count(db.conn(), "SELECT count(*) FROM cloud_actions"), 0);
    let ev = events(db.conn());
    assert_eq!(ev.len(), 1);
    assert!(ev[0].0 == "warn" && ev[0].2.contains("client_not_running"));
    assert_eq!(
        online_only::preview(db.conn(), &fs, &Probe(Ok(false)), ids[0], Path::new(ROOT), &never, 6).unwrap().client_running,
        Some(false),
        "미리보기는 거부하지 않고 상태만 알린다(화면 문구)"
    );
    let unknown = online_only::apply(db.conn(), &fs, &Probe(Err(5)), req, Actor::User, &never, 7).unwrap();
    assert_eq!(unknown.result, CloudActionResult::Requested);
}

/// 실험적 클라이언트(OneDrive 업무 계정): 두 번째 확인 없으면 거부(쓰기 0), 있으면 진행.
#[test]
fn experimental_requires_second_confirmation() {
    let db = common::open_test_db("cloud-experimental");
    let ids = register(db.conn(), &[(BUSINESS, ROOT)], 1);
    let fs = standard_tree();
    let p = online_only::preview(db.conn(), &fs, &RUNNING, ids[0], Path::new(ROOT), &never, 2).unwrap();
    assert!(p.experimental);
    let req = |confirm| ApplyRequest { root_id: ids[0], path: Path::new(ROOT), confirm_experimental: confirm };
    let err = online_only::apply(db.conn(), &fs, &RUNNING, req(false), Actor::User, &never, 3).unwrap_err();
    assert_eq!(err, CloudError::ExperimentalNotConfirmed);
    assert!(fs.writes().is_empty());
    assert_eq!(count(db.conn(), "SELECT count(*) FROM cloud_actions"), 0);
    let ok = online_only::apply(db.conn(), &fs, &RUNNING, req(true), Actor::User, &never, 4).unwrap();
    assert_eq!(ok.files_requested, 4);
}

/// 기록 먼저: 첫 속성 쓰기 순간에 `cloud_actions` 행(requested, 재측정 예약)이 이미 커밋돼 있다(다른 연결에서 보임).
#[test]
fn action_row_is_committed_before_first_attribute_write() {
    let home = common::test_home("cloud-record-first");
    let db = Database::open(&home, "0.1.0-test", 1).unwrap();
    let ids = register(db.conn(), &[(PERSONAL, ROOT)], 1);
    let fs = standard_tree();
    let seen = std::rc::Rc::new(Cell::new(-1i64));
    let seen2 = seen.clone();
    let path = home.db_path();
    *fs.on_first_write.borrow_mut() = Some(Box::new(move || {
        let other = Connection::open(&path).unwrap();
        seen2.set(count(&other, "SELECT count(*) FROM cloud_actions WHERE result = 'requested' AND verify_due_at_ms IS NOT NULL"));
    }));
    online_only::apply(
        db.conn(),
        &fs,
        &RUNNING,
        ApplyRequest { root_id: ids[0], path: Path::new(ROOT), confirm_experimental: false },
        Actor::User,
        &never,
        10,
    )
    .unwrap();
    assert_eq!(seen.get(), 1, "속성을 쓰기 전에 행이 디스크에 있다 — 도중에 끝나도 다음 시작의 재측정이 효과를 잰다");
}

/// 일부 쓰기 실패(접근 거부) → `partial`, 건수·note 에 반영, 재측정은 예약된다. 전부 실패 → `failed`, 재측정 없음.
#[test]
fn partial_and_total_failure() {
    let db = common::open_test_db("cloud-partial");
    let ids = register(db.conn(), &[(PERSONAL, ROOT)], 1);
    let fs = standard_tree();
    fs.fail_write.borrow_mut().insert(key(Path::new(r"C:\FakeSync\OneDrive\a.bin")));
    let req = ApplyRequest { root_id: ids[0], path: Path::new(ROOT), confirm_experimental: false };
    let out = online_only::apply(db.conn(), &fs, &RUNNING, req, Actor::User, &never, 100).unwrap();
    assert_eq!((out.result, out.files_failed, out.files_requested), (CloudActionResult::Partial, 1, 3));
    assert_eq!(out.bytes_estimated_freed, 7 * MIB, "실패한 a.bin(10 MiB)은 예상에서 뺀다");
    let row = record::get_action(db.conn(), out.action_id).unwrap().unwrap();
    assert!(row.note.unwrap().contains("failed=1;denied=1"));
    assert!(row.verify_due_at_ms.is_some());

    let fs2 = FakeFs::default();
    fs2.dir(r"C:\FakeSync").dir(ROOT).file(r"C:\FakeSync\OneDrive\only.bin", ATTR_ARCHIVE, MIB);
    fs2.fail_write.borrow_mut().insert(key(Path::new(r"C:\FakeSync\OneDrive\only.bin")));
    let all = online_only::apply(db.conn(), &fs2, &RUNNING, req, Actor::User, &never, 200).unwrap();
    assert_eq!(all.result, CloudActionResult::Failed);
    assert_eq!(record::get_action(db.conn(), all.action_id).unwrap().unwrap().verify_due_at_ms, None);
    // 대상 파일 0개 → no_effect, 재측정 없음
    let fs3 = FakeFs::default();
    fs3.dir(r"C:\FakeSync").dir(ROOT).file(r"C:\FakeSync\OneDrive\pinned.bin", ATTR_PINNED, MIB);
    let none = online_only::apply(db.conn(), &fs3, &RUNNING, req, Actor::User, &never, 300).unwrap();
    assert_eq!((none.result, none.files_matched, none.skipped_pinned), (CloudActionResult::NoEffect, 0, 1));
    assert!(fs3.writes().is_empty());
}

/// 취소: 걷기를 멈추고 쓴 만큼만 기록(`partial` + `cancelled`).
#[test]
fn cancel_stops_and_records_partial() {
    let db = common::open_test_db("cloud-cancel");
    let ids = register(db.conn(), &[(PERSONAL, ROOT)], 1);
    let fs = standard_tree();
    let calls = Cell::new(0u32);
    let cancel = || {
        calls.set(calls.get() + 1);
        calls.get() > 2
    };
    let req = ApplyRequest { root_id: ids[0], path: Path::new(ROOT), confirm_experimental: false };
    let out = online_only::apply(db.conn(), &fs, &RUNNING, req, Actor::User, &cancel, 5).unwrap();
    assert!(out.cancelled);
    assert!(fs.writes().len() < 3);
    let row = record::get_action(db.conn(), out.action_id).unwrap().unwrap();
    assert!(row.note.unwrap().ends_with(";cancelled"));
    assert!(matches!(row.result, Some(CloudActionResult::Partial | CloudActionResult::Requested | CloudActionResult::NoEffect)));
    assert_eq!(
        online_only::preview(db.conn(), &fs, &RUNNING, ids[0], Path::new(ROOT), &|| true, 6).unwrap_err(),
        CloudError::Cancelled
    );
}

/// 재측정: 예약 전 = Pending(쓰기 0) → 제공자가 내리면 verified + 줄어든 바이트 → 다시 불러도 같은 값(멱등).
#[test]
fn verify_measures_allocation_after_delay() {
    let db = common::open_test_db("cloud-verify");
    let ids = register(db.conn(), &[(PERSONAL, ROOT)], 1);
    let fs = standard_tree();
    let req = ApplyRequest { root_id: ids[0], path: Path::new(ROOT), confirm_experimental: false };
    let out = online_only::apply(db.conn(), &fs, &RUNNING, req, Actor::User, &never, 1_000).unwrap();
    let due = 1_000 + record::VERIFY_DELAY_MS;
    assert_eq!(record::next_verify_due(db.conn()).unwrap(), Some(due));
    assert!(record::due_actions(db.conn(), due - 1).unwrap().is_empty());
    assert_eq!(
        online_only::verify(db.conn(), &fs, out.action_id, Actor::User, due - 1).unwrap(),
        VerifyOutcome::Pending { due_at_ms: due }
    );
    assert_eq!(record::get_action(db.conn(), out.action_id).unwrap().unwrap().verified_at_ms, None);

    fs.provider_frees_space();
    assert_eq!(record::due_actions(db.conn(), due).unwrap(), vec![out.action_id]);
    let done = online_only::verify(db.conn(), &fs, out.action_id, Actor::Auto, due).unwrap();
    assert_eq!(done, VerifyOutcome::Done { verified_freed_bytes: 17 * MIB, result: CloudActionResult::Verified });
    let row = record::get_action(db.conn(), out.action_id).unwrap().unwrap();
    assert_eq!((row.verified_freed_bytes, row.verified_at_ms), (Some((17 * MIB) as i64), Some(due)));
    assert!(record::due_actions(db.conn(), due + 1).unwrap().is_empty());
    assert_eq!(record::next_verify_due(db.conn()).unwrap(), None);
    // 멱등 — 값이 바뀌어도 다시 재지 않는다
    fs.edit(r"C:\FakeSync\OneDrive\a.bin", |n| n.alloc = 10 * MIB);
    assert_eq!(online_only::verify(db.conn(), &fs, out.action_id, Actor::User, due + 10).unwrap(), done);
    let ev = events(db.conn());
    assert_eq!(ev.len(), 2);
    assert_eq!(ev[1].1, "auto");
    assert!(ev[1].2.contains("\"result\":\"verified\""));
    assert_eq!(online_only::verify(db.conn(), &fs, 424_242, Actor::User, due).unwrap_err().code(), "INVALID_REQUEST");
}

/// 효과 없음: 할당이 그대로면 `no_effect`(화면 "효과 없음").
#[test]
fn verify_no_effect() {
    let db = common::open_test_db("cloud-noeffect");
    let ids = register(db.conn(), &[(PERSONAL, ROOT)], 1);
    let fs = standard_tree();
    let req = ApplyRequest { root_id: ids[0], path: Path::new(ROOT), confirm_experimental: false };
    let out = online_only::apply(db.conn(), &fs, &RUNNING, req, Actor::User, &never, 0).unwrap();
    let done = online_only::verify(db.conn(), &fs, out.action_id, Actor::Auto, record::VERIFY_DELAY_MS).unwrap();
    assert_eq!(done, VerifyOutcome::Done { verified_freed_bytes: 0, result: CloudActionResult::NoEffect });
    let ev = events(db.conn());
    assert!(ev[1].0 == "warn" && ev[1].2.contains("no_effect"));
    assert_eq!(pcdeck_core::cloud::text::NO_EFFECT, "효과 없음");
}

/// 부분 적용 뒤 재측정: 효과가 있으면 `partial` 유지 + 바이트 기록.
#[test]
fn verify_keeps_partial() {
    let db = common::open_test_db("cloud-verify-partial");
    let ids = register(db.conn(), &[(PERSONAL, ROOT)], 1);
    let fs = standard_tree();
    fs.fail_write.borrow_mut().insert(key(Path::new(r"C:\FakeSync\OneDrive\a.bin")));
    let req = ApplyRequest { root_id: ids[0], path: Path::new(ROOT), confirm_experimental: false };
    let out = online_only::apply(db.conn(), &fs, &RUNNING, req, Actor::User, &never, 0).unwrap();
    fs.provider_frees_space();
    let done = online_only::verify(db.conn(), &fs, out.action_id, Actor::Auto, record::VERIFY_DELAY_MS).unwrap();
    assert_eq!(done, VerifyOutcome::Done { verified_freed_bytes: 7 * MIB, result: CloudActionResult::Partial });
}

/// 제공자 꺼짐(오류 362)으로 못 재면 5분 미룸(값 쓰지 않음). 7일이 지나면 `failed` 로 마감(끝없는 재시도 없음).
/// 대상 폴더가 사라지면 `failed`.
#[test]
fn verify_postpones_when_provider_is_off_and_gives_up_after_a_week() {
    let db = common::open_test_db("cloud-verify-off");
    let ids = register(db.conn(), &[(PERSONAL, ROOT)], 1);
    let fs = standard_tree();
    let req = ApplyRequest { root_id: ids[0], path: Path::new(ROOT), confirm_experimental: false };
    let out = online_only::apply(db.conn(), &fs, &RUNNING, req, Actor::User, &never, 0).unwrap();
    fs.edit(r"C:\FakeSync\OneDrive\sub\b.bin", |n| n.stat_error = Some(362));
    let t = record::VERIFY_DELAY_MS;
    assert_eq!(
        online_only::verify(db.conn(), &fs, out.action_id, Actor::Auto, t).unwrap(),
        VerifyOutcome::Postponed { due_at_ms: t + record::VERIFY_RETRY_MS }
    );
    let row = record::get_action(db.conn(), out.action_id).unwrap().unwrap();
    assert_eq!((row.verified_at_ms, row.verified_freed_bytes, row.result), (None, None, Some(CloudActionResult::Requested)));
    let late = record::VERIFY_GIVE_UP_MS + 1;
    assert_eq!(
        online_only::verify(db.conn(), &fs, out.action_id, Actor::Auto, late).unwrap(),
        VerifyOutcome::Done { verified_freed_bytes: 0, result: CloudActionResult::Failed }
    );
    assert_eq!(record::get_action(db.conn(), out.action_id).unwrap().unwrap().note.as_deref(), Some("verify_provider_off"));

    // 대상 폴더가 사라짐
    let out2 = online_only::apply(db.conn(), &standard_tree(), &RUNNING, req, Actor::User, &never, 0).unwrap();
    let empty = FakeFs::default();
    assert_eq!(
        online_only::verify(db.conn(), &empty, out2.action_id, Actor::Auto, t).unwrap(),
        VerifyOutcome::Done { verified_freed_bytes: 0, result: CloudActionResult::Failed }
    );
}

/// pcdeck 이 5분 전에 꺼졌다 다시 켜진 경우: 새로 연 DB 에서 `due_actions` 가 그 행을 돌려주고 `run_due` 가 잰다.
#[test]
fn verification_due_survives_restart() {
    let home = common::test_home("cloud-restart");
    // 파일 시스템(디스크)은 프로세스보다 오래 산다 — DB 연결만 닫았다 다시 연다
    let fs = standard_tree();
    let action_id = {
        let db = Database::open(&home, "0.1.0-test", 1).unwrap();
        let ids = register(db.conn(), &[(PERSONAL, ROOT)], 1);
        let req = ApplyRequest { root_id: ids[0], path: Path::new(ROOT), confirm_experimental: false };
        online_only::apply(db.conn(), &fs, &RUNNING, req, Actor::User, &never, 1_000).unwrap().action_id
    }; // 여기서 DB 연결이 닫힌다(프로세스 끝 흉내)
    let db = Database::open(&home, "0.1.0-test", 2).unwrap();
    let much_later = 1_000 + 60 * 60 * 1000;
    assert_eq!(record::due_actions(db.conn(), much_later).unwrap(), vec![action_id]);
    fs.provider_frees_space();
    let results = online_only::run_due(db.conn(), &fs, much_later).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(
        results[0].1.as_ref().unwrap(),
        &VerifyOutcome::Done { verified_freed_bytes: 17 * MIB, result: CloudActionResult::Verified }
    );
}

/// 쓰는 값 함수는 S-3 관측값으로 고정.
#[test]
fn attribute_value_examples() {
    assert_eq!(attributes_to_write(0x0050_1620), ATTR_ARCHIVE | ATTR_UNPINNED);
    assert_eq!(attributes_to_write(ATTR_ARCHIVE | ATTR_REPARSE_POINT), 0x0010_0020);
}
