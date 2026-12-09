//! R3-T2 — 온라인 전용 경로를 **실제 Windows 파일 API** 로 한 번 돈다. 단 대상은 OneDrive 가 아니라
//! `%TEMP%\pcdeck-r3\<실행ID>\` 시험 트리(MASTERPLAN-R3 §0 시험 안전)이고, 루트는 주입 원천으로 그 트리를 가리킨다.
//! 실제 동기화 엔진이 없으므로 "공간이 준다" 는 확인할 수 없다 — 확인하는 것은 ① 실제 속성 쓰기 호출이 설정 가능
//! 비트 + UNPINNED 만 남기고 다른 비트를 보존하는지 ② 루트 밖·폴더·정션 너머가 그대로인지 ③ 실제 열거·속성 읽기로
//! 미리보기 수와 크기가 맞는지 ④ 동기화 엔진이 없으면 재측정이 `no_effect` 라고 정직하게 말하는지.
//! 이 시험은 시험 트리 밖을 지우거나 옮기지 않는다(시험 트리는 실행마다 새로 만들고, 이 시험 묶음이 끝날 때 가드가 정리한다).
//! 실제 OneDrive 적용(AC-18)은 R3-T7 몫이다.

mod common;

use pcdeck_core::cloud::fs::{ClientProbe, WinCloudFs};
use pcdeck_core::cloud::online_only::{self, ApplyRequest, VerifyOutcome};
use pcdeck_core::cloud::registry::{EnumError, RawSyncRoot, SyncRootRead, SyncRootSource};
use pcdeck_core::cloud::{CloudError, record, roots};
use pcdeck_core::event_log::Actor;
use pcdeck_core::storage::fsops::read::stat_no_follow;
use pcdeck_core::storage::fsops::{ATTR_ARCHIVE, ATTR_PINNED, ATTR_READONLY, ATTR_UNPINNED};
use pcdeck_core::storage::types::CloudActionResult;
use std::path::{Path, PathBuf};

/// `%TEMP%\pcdeck-r3\t2-<실행ID>\<이름>` — 실행ID 폴더는 이 시험 묶음이 끝날 때 정리된다(R-018).
fn tree(name: &str) -> PathBuf {
    let run = common::test_dir::fresh_path("pcdeck-r3", "t2");
    common::test_dir::own(&run);
    let dir = run.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(path: &Path, bytes: &[u8]) {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).unwrap();
    }
    std::fs::write(path, bytes).unwrap();
}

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

struct Running;

impl ClientProbe for Running {
    fn is_running(&self, _exe_name: &str) -> Result<bool, i64> {
        Ok(true)
    }
}

struct Source(PathBuf);

impl SyncRootSource for Source {
    fn read(&self) -> Result<SyncRootRead, EnumError> {
        Ok(SyncRootRead {
            roots: vec![RawSyncRoot { sync_root_id: "OneDrive!S-1-5-21-0-0-0-1001!Personal".to_owned(), root_path: self.0.clone() }],
            unreadable: vec![],
        })
    }
}

fn attrs(p: &Path) -> u32 {
    stat_no_follow(p).unwrap().attributes
}

#[test]
fn real_attribute_write_in_test_tree() {
    let base = tree("cloud");
    let root = base.join("sync");
    let a = root.join("a.txt");
    let ko = root.join("한글 폴더").join("문서 파일.txt");
    let ro = root.join("readonly.txt");
    write(&a, &[1u8; 5000]);
    write(&ko, &[2u8; 9000]);
    write(&ro, b"ro");
    let mut perm = std::fs::metadata(&ro).unwrap().permissions();
    perm.set_readonly(true);
    std::fs::set_permissions(&ro, perm).unwrap();
    let outside = base.join("outside");
    let secret = outside.join("secret.txt");
    write(&secret, &[3u8; 4096]);
    junction(&root.join("link-out"), &outside);
    let sibling = base.join("sync2").join("s.txt");
    write(&sibling, b"sibling");

    let before_secret = attrs(&secret);
    let before_sibling = attrs(&sibling);
    let before_dir = attrs(&root.join("한글 폴더"));
    let before_ro = attrs(&ro);
    assert_ne!(before_ro & ATTR_READONLY, 0);

    let db = common::open_test_db("cloud-real-fs");
    let ids: Vec<i64> = roots::refresh(db.conn(), &Source(root.clone()), 1).unwrap().visible.iter().map(|r| r.id).collect();
    let fs = WinCloudFs;

    let p = online_only::preview(db.conn(), &fs, &Running, ids[0], &root, &|| false, 2).unwrap();
    assert_eq!(p.files_matched, 3, "a·한글·readonly (정션 너머 secret 제외)");
    assert_eq!((p.skipped_pinned, p.not_local, p.unreadable), (0, 0, 0));
    assert!(p.bytes_local >= 5000 + 9000 + 2, "AllocationSize 합(클러스터 반올림)");

    // 정션을 대상으로 주면 거부
    assert_eq!(
        online_only::preview(db.conn(), &fs, &Running, ids[0], &root.join("link-out"), &|| false, 3).unwrap_err(),
        CloudError::NotUnderRoot
    );

    let out = online_only::apply(
        db.conn(),
        &fs,
        &Running,
        ApplyRequest { root_id: ids[0], path: &root, confirm_experimental: false },
        Actor::User,
        &|| false,
        1_000,
    )
    .unwrap();
    println!(
        "[실측] 시험 트리(동기화 엔진 없음) 적용: matched={} requested={} failed={} result={}",
        out.files_matched,
        out.files_requested,
        out.files_failed,
        out.result.as_str()
    );
    assert_eq!(out.files_matched, 3);
    assert_eq!(out.files_failed, 0, "일반 NTFS 파일도 UNPINNED 속성 쓰기를 받는다(실측)");
    for f in [&a, &ko] {
        let v = attrs(f);
        assert_ne!(v & ATTR_UNPINNED, 0, "UNPINNED 가 붙음");
        assert_ne!(v & ATTR_ARCHIVE, 0, "ARCHIVE 보존");
        assert_eq!(v & ATTR_PINNED, 0);
    }
    let after_ro = attrs(&ro);
    assert_eq!(after_ro, before_ro | ATTR_UNPINNED, "읽기 전용 등 설정 가능 비트는 그대로 + UNPINNED 만");
    assert_eq!(attrs(&secret), before_secret, "정션 너머(루트 밖) 파일은 그대로");
    assert_eq!(attrs(&sibling), before_sibling, "이름 앞부분만 같은 형제 폴더는 그대로");
    assert_eq!(attrs(&root.join("한글 폴더")), before_dir, "폴더에는 쓰지 않는다");
    assert_eq!(std::fs::read(&a).unwrap().len(), 5000, "내용·크기 그대로(삭제·이동 0)");
    assert_eq!(std::fs::read(&secret).unwrap().len(), 4096);

    // 동기화 엔진이 없으니 할당은 그대로 — 재측정은 "효과 없음" 이라고 말해야 한다
    let v = online_only::verify(db.conn(), &fs, out.action_id, Actor::Auto, 1_000 + record::VERIFY_DELAY_MS).unwrap();
    assert_eq!(v, VerifyOutcome::Done { verified_freed_bytes: 0, result: CloudActionResult::NoEffect });

    // 두 번째 적용: 이미 UNPINNED → 다시 쓰지 않고 already 로 센다
    let again = online_only::apply(
        db.conn(),
        &fs,
        &Running,
        ApplyRequest { root_id: ids[0], path: &root, confirm_experimental: false },
        Actor::User,
        &|| false,
        2_000,
    )
    .unwrap();
    assert_eq!((again.already_unpinned, again.files_requested), (3, 3));
}
