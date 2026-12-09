//! R3-T2 — 동기화 루트 열거 → `cloud_roots` (IF-05 `list_roots`, F-03.13·15, MASTERPLAN-R3 D-11).
//!
//! 원천은 **주입**한다(루트 0·1·사라짐·다시 나타남·못 읽음·목록 실패). 실제 HKLM SyncRootManager 를 읽는 시험은
//! `#[ignore]` 하나뿐이고(읽기 전용, 결과는 건수만 출력) CTO 가 제품 소유자에게 알린 뒤 돌린다:
//! `cargo test -j 2 -p pcdeck-core --test cloud_roots -- --ignored --nocapture`
//! 모든 DB 는 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더(시험 모드).

mod common;

use pcdeck_core::cloud::registry::{EnumError, RawSyncRoot, SyncRootRead, SyncRootSource, WinSyncRootSource};
use pcdeck_core::cloud::roots::{self, RootRow};
use pcdeck_core::cloud::{CloudError, record};
use pcdeck_core::storage::types::CloudTrust;
use rusqlite::{Connection, params};
use std::cell::RefCell;
use std::path::PathBuf;

/// 주입 원천 — 다음 `read` 가 돌려줄 값을 시험이 바꾼다.
struct FakeSource(RefCell<Result<SyncRootRead, EnumError>>);

impl FakeSource {
    fn new(roots: &[(&str, &str)]) -> FakeSource {
        FakeSource(RefCell::new(Ok(read_of(roots, &[]))))
    }
    fn set(&self, roots: &[(&str, &str)], unreadable: &[&str]) {
        *self.0.borrow_mut() = Ok(read_of(roots, unreadable));
    }
    fn fail(&self, code: i64) {
        *self.0.borrow_mut() = Err(EnumError { api: "RegOpenKeyExW", code });
    }
}

impl SyncRootSource for FakeSource {
    fn read(&self) -> Result<SyncRootRead, EnumError> {
        self.0.borrow().clone()
    }
}

fn read_of(roots: &[(&str, &str)], unreadable: &[&str]) -> SyncRootRead {
    SyncRootRead {
        roots: roots.iter().map(|(id, p)| RawSyncRoot { sync_root_id: (*id).to_owned(), root_path: PathBuf::from(p) }).collect(),
        unreadable: unreadable.iter().map(|s| (*s).to_owned()).collect(),
    }
}

const PERSONAL: &str = "OneDrive!S-1-5-21-111-222-333-1001!Personal";
const PERSONAL_PATH: &str = r"C:\FakeUsers\u\OneDrive";
const BUSINESS: &str = "OneDrive!S-1-5-21-111-222-333-1001!Business1";
const BUSINESS_PATH: &str = r"C:\FakeUsers\u\OneDrive - 회사";

fn all_rows(c: &Connection) -> Vec<(i64, String, i64)> {
    let mut s = c.prepare("SELECT id, root_path, visible FROM cloud_roots ORDER BY id").unwrap();
    s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().collect::<Result<_, _>>().unwrap()
}

fn count(c: &Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// 루트 0개 → 행 0, 보이는 목록 비어 있음(화면은 클라우드 카드를 만들지 않는다 — AC-17 의 코어 쪽).
#[test]
fn zero_roots_means_empty_list() {
    let db = common::open_test_db("cloud-roots-zero");
    let src = FakeSource::new(&[]);
    let out = roots::refresh(db.conn(), &src, 10).unwrap();
    assert!(out.visible.is_empty());
    assert_eq!((out.hidden_now, out.unreadable, out.ignored), (0, 0, 0));
    assert_eq!(count(db.conn(), "SELECT count(*) FROM cloud_roots"), 0);
    assert!(roots::list_visible(db.conn()).unwrap().is_empty());
}

/// 루트 1개(OneDrive 개인) → verified·onedrive·OneDrive.exe·폴더 이름 표시, 시각 두 칸.
#[test]
fn one_personal_onedrive_root_is_verified() {
    let db = common::open_test_db("cloud-roots-one");
    let src = FakeSource::new(&[(PERSONAL, PERSONAL_PATH)]);
    let out = roots::refresh(db.conn(), &src, 100).unwrap();
    assert_eq!(out.visible.len(), 1);
    let r: &RootRow = &out.visible[0];
    assert_eq!(r.provider_key, "onedrive");
    assert_eq!(r.display_name, "OneDrive");
    assert_eq!(r.root_path, PathBuf::from(PERSONAL_PATH));
    assert_eq!(r.sync_root_id, PERSONAL);
    assert_eq!(r.client_exe_name.as_deref(), Some("OneDrive.exe"));
    assert_eq!(r.trust_level, CloudTrust::Verified);
    assert!(r.visible);
    assert_eq!((r.detected_at_ms, r.last_seen_at_ms), (100, 100));
    let stored: String =
        db.conn().query_row("SELECT trust_level FROM cloud_roots WHERE id = ?1", params![r.id], |x| x.get(0)).unwrap();
    assert_eq!(stored, "verified", "신뢰 표시는 DB 값으로 확인(03 §8 원칙 1)");
}

/// 사라짐 → 지우지 않고 visible=0, 다시 나타나면 같은 행·감지 시각 유지·visible=1.
#[test]
fn vanished_root_is_hidden_not_deleted_and_comes_back() {
    let db = common::open_test_db("cloud-roots-vanish");
    let src = FakeSource::new(&[(PERSONAL, PERSONAL_PATH)]);
    let first = roots::refresh(db.conn(), &src, 100).unwrap();
    let id = first.visible[0].id;

    src.set(&[], &[]);
    let gone = roots::refresh(db.conn(), &src, 200).unwrap();
    assert!(gone.visible.is_empty());
    assert_eq!(gone.hidden_now, 1);
    assert_eq!(all_rows(db.conn()), vec![(id, PERSONAL_PATH.to_owned(), 0)], "행은 남는다(보존 규칙)");
    assert!(matches!(roots::get_visible(db.conn(), id), Err(CloudError::RootNotFound)));

    src.set(&[(PERSONAL, PERSONAL_PATH)], &[]);
    let back = roots::refresh(db.conn(), &src, 300).unwrap();
    assert_eq!(back.visible.len(), 1);
    assert_eq!(back.visible[0].id, id, "같은 경로는 같은 행");
    assert_eq!((back.visible[0].detected_at_ms, back.visible[0].last_seen_at_ms), (100, 300));
    assert_eq!(count(db.conn(), "SELECT count(*) FROM cloud_roots"), 1);
}

/// 업무 계정·다른 제공자 = experimental, 근거 없는 실행 파일 이름은 NULL.
#[test]
fn business_and_other_providers_are_experimental() {
    let db = common::open_test_db("cloud-roots-kinds");
    let src = FakeSource::new(&[
        (PERSONAL, PERSONAL_PATH),
        (BUSINESS, BUSINESS_PATH),
        ("Dropbox!S-1-5-21-111-222-333-1001!77", r"C:\FakeUsers\u\Dropbox"),
        ("ContosoSync!S-1-5-21-111-222-333-1001", r"D:\Contoso"),
    ]);
    let out = roots::refresh(db.conn(), &src, 5).unwrap();
    let by_path = |p: &str| out.visible.iter().find(|r| r.root_path == PathBuf::from(p)).unwrap().clone();
    assert_eq!(by_path(PERSONAL_PATH).trust_level, CloudTrust::Verified);
    let biz = by_path(BUSINESS_PATH);
    assert_eq!((biz.trust_level, biz.provider_key.as_str(), biz.display_name.as_str()), (CloudTrust::Experimental, "onedrive", "OneDrive - 회사"));
    assert_eq!(biz.client_exe_name.as_deref(), Some("OneDrive.exe"));
    let dbx = by_path(r"C:\FakeUsers\u\Dropbox");
    assert_eq!((dbx.trust_level, dbx.provider_key.as_str(), dbx.client_exe_name.clone()), (CloudTrust::Experimental, "dropbox", None));
    let other = by_path(r"D:\Contoso");
    assert_eq!((other.trust_level, other.provider_key.as_str()), (CloudTrust::Experimental, "other"));
    assert_eq!(count(db.conn(), "SELECT count(*) FROM cloud_roots WHERE trust_level = 'verified'"), 1);
}

/// 경로 값을 못 읽은 루트는 "사라짐" 으로 보지 않는다.
#[test]
fn unreadable_root_stays_visible() {
    let db = common::open_test_db("cloud-roots-unreadable");
    let src = FakeSource::new(&[(PERSONAL, PERSONAL_PATH), (BUSINESS, BUSINESS_PATH)]);
    roots::refresh(db.conn(), &src, 1).unwrap();
    src.set(&[(PERSONAL, PERSONAL_PATH)], &[BUSINESS]);
    let out = roots::refresh(db.conn(), &src, 2).unwrap();
    assert_eq!(out.visible.len(), 2);
    assert_eq!((out.hidden_now, out.unreadable), (0, 1));
}

/// 목록 자체를 못 읽으면 ENUM_FAILED — DB 는 그대로(숨김은 호출자가 화면에서), capability_probe(warn) 1행.
/// 다음 읽기가 성공하면 그대로 돌아온다(고정 상태 없음).
#[test]
fn enumeration_failure_is_enum_failed_and_leaves_db_alone() {
    let db = common::open_test_db("cloud-roots-fail");
    let src = FakeSource::new(&[(PERSONAL, PERSONAL_PATH)]);
    roots::refresh(db.conn(), &src, 1).unwrap();
    src.fail(5);
    let err = roots::refresh(db.conn(), &src, 2).unwrap_err();
    assert_eq!(err, CloudError::EnumFailed(5));
    assert_eq!(err.code(), "ENUM_FAILED");
    assert_eq!(count(db.conn(), "SELECT count(*) FROM cloud_roots WHERE visible = 1"), 1, "읽기 실패를 사라짐으로 오인하지 않음");
    let (level, detail): (String, String) = db
        .conn()
        .query_row("SELECT level, detail_json FROM event_log WHERE kind = 'capability_probe'", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!(level, "warn");
    assert!(detail.contains("\"capability\":\"cloud_enum\"") && detail.contains("\"result\":\"error\"") && detail.contains("\"code\":5"), "{detail}");
    src.set(&[(PERSONAL, PERSONAL_PATH)], &[]);
    assert_eq!(roots::refresh(db.conn(), &src, 3).unwrap().visible.len(), 1);
}

/// UNC·상대·`..` 경로의 등록은 무시(온라인 전용 대상이 아님 — 로컬 디스크만).
#[test]
fn unusable_root_paths_are_ignored() {
    let db = common::open_test_db("cloud-roots-bad");
    let src = FakeSource::new(&[
        ("OneDrive!S-1!Personal", r"\\server\share\OneDrive"),
        ("OneDrive!S-2!Personal", r"relative\OneDrive"),
        ("OneDrive!S-3!Personal", r"C:\a\..\OneDrive"),
        (PERSONAL, PERSONAL_PATH),
    ]);
    let out = roots::refresh(db.conn(), &src, 1).unwrap();
    assert_eq!(out.ignored, 3);
    assert_eq!(out.visible.len(), 1);
}

/// `capability` 기록 도우미가 03 §4.5 어휘(`unavailable`)를 받는다.
#[test]
fn capability_helper_writes_vocabulary_values() {
    let db = common::open_test_db("cloud-cap");
    record::capability(db.conn(), "online_only_expose_thread", "unavailable", None, 9);
    let detail: String =
        db.conn().query_row("SELECT detail_json FROM event_log WHERE kind = 'capability_probe'", [], |r| r.get(0)).unwrap();
    assert!(detail.contains("\"result\":\"unavailable\"") && !detail.contains("code"), "{detail}");
}

/// **실제** HKLM SyncRootManager 읽기(쓰기 없음). 경로·ID 는 출력하지 않는다 — 건수와 제공자·신뢰만.
/// 시험 DB(시험 모드 폴더)에만 기록한다. CTO 가 제품 소유자에게 알린 뒤 실행:
/// `cargo test -j 2 -p pcdeck-core --test cloud_roots -- --ignored --nocapture`
#[test]
#[ignore = "개발자 PC 레지스트리 읽기(읽기 전용) — CTO 가 제품 소유자에게 알린 뒤 실행"]
fn real_sync_root_manager_read_only() {
    let raw = WinSyncRootSource.read();
    match &raw {
        Ok(r) => println!("[실측] 현재 사용자 루트 {}개, 경로 못 읽음 {}개", r.roots.len(), r.unreadable.len()),
        Err(e) => println!("[실측] 목록 읽기 실패 {} 오류 {}", e.api, e.code),
    }
    let db = common::open_test_db("cloud-roots-real");
    let out = roots::refresh(db.conn(), &WinSyncRootSource, pcdeck_core::now_ms()).expect("읽기 실패 = ENUM_FAILED");
    for r in &out.visible {
        let account_kind = r.sync_root_id.splitn(3, '!').nth(2).map(|a| a.split('|').next().unwrap_or("")).unwrap_or("");
        // 계정 칸의 종류 글자(Personal/Business1 등)만 — `|` 뒤 식별자와 SID 는 출력하지 않는다
        let kind = if account_kind.chars().all(|c| c.is_ascii_alphanumeric()) && account_kind.len() <= 16 { account_kind } else { "?" };
        println!(
            "[실측] provider={} trust={} client_exe={} account_kind={} root_exists={}",
            r.provider_key,
            r.trust_level.as_str(),
            r.client_exe_name.as_deref().unwrap_or("-"),
            kind,
            r.root_path.is_dir()
        );
    }
    println!("[실측] ignored={} unreadable={}", out.ignored, out.unreadable);
}
