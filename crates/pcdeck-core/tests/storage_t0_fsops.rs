//! R3-T0 — 저장공간 OS 읽기 접점(`storage::fsops`) 실측. 모든 파일 작업은 `%TEMP%\pcdeck-r3\<실행ID>\` 시험 트리
//! 안에서만 한다(MASTERPLAN-R3 §0 시험 안전). 이 시험은 시험 트리 밖을 지우거나 옮기지 않는다 — 시험 트리는 실행마다 새로
//! 만들고, 이 시험 묶음이 끝날 때 가드(`common/test_dir.rs`)가 그 실행ID 폴더를 정리한다(`PCDECK_KEEP_TEST_DIRS=1` 이면 남김).
//!
//! 정션은 `cmd /c mklink /J` 로 시험 트리 안의 다른 폴더를 가리키게 만든다(관리자 불필요). 심볼릭 링크는 권한
//! (개발자 모드·관리자)이 필요해 여기서 만들지 않는다 — 태그 판정은 단위 시험(`fsops::tests`)이 값으로 확인한다.

use pcdeck_core::storage::fsops::hash::{self, DirManifest, SHA256_LEN};
use pcdeck_core::storage::fsops::placeholder;
use pcdeck_core::storage::fsops::read::{self, Visit, WalkEvent};
use pcdeck_core::storage::fsops::volume::{self, VolumeId, VolumeKind};
use pcdeck_core::storage::fsops::{self, FsError, IO_REPARSE_TAG_MOUNT_POINT};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[path = "common/test_dir.rs"]
mod test_dir;

/// `%TEMP%\pcdeck-r3\<실행ID>\<이름>` — 실행ID = 프로세스·시각·순번. 실행ID 폴더는 이 시험 묶음이 끝날 때 정리된다(R-018).
fn tree(name: &str) -> PathBuf {
    let run = test_dir::fresh_path("pcdeck-r3", "t0");
    test_dir::own(&run);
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

/// 시험 트리 안에 정션을 만든다(대상도 시험 트리 안). 실패하면 시험 실패 — 정션은 일반 사용자도 만들 수 있다.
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

/// 300자 넘는 경로(한글 포함)를 만든다. 반환 = 가장 깊은 파일 경로.
fn long_path_file(root: &Path) -> PathBuf {
    let mut p = root.to_path_buf();
    for i in 0..8 {
        p = p.join(format!("긴경로-폴더-{i}-abcdefghijklmnopqrstuvwxyz0123456789"));
    }
    let file = p.join("마지막 파일.txt");
    assert!(file.as_os_str().len() > 300, "긴 경로 시험은 260 자를 넘어야 함");
    write(&file, b"long");
    file
}

#[test]
fn walk_lists_everything_never_follows_junctions_and_reads_long_paths() {
    let root = tree("walk");
    write(&root.join("a.txt"), b"hello");
    write(&root.join("한글 폴더").join("문서.txt"), &[7u8; 1234]);
    std::fs::create_dir_all(root.join("빈 폴더")).unwrap();
    let outside = root.parent().unwrap().join("walk-outside");
    write(&outside.join("secret.bin"), &[1u8; 4096]);
    junction(&root.join("link-out"), &outside);
    let deep = long_path_file(&root);

    let mut seen: BTreeMap<String, (bool, bool, u64, u32)> = BTreeMap::new();
    let summary = read::walk(&root, &mut |ev| match ev {
        WalkEvent::Entry { path, entry, .. } => {
            let rel = path.strip_prefix(&root).unwrap().to_string_lossy().into_owned();
            seen.insert(rel, (entry.is_dir(), entry.is_name_surrogate(), entry.size, entry.reparse_tag));
            Visit::Descend
        }
        WalkEvent::DirError { error, .. } => panic!("열거 오류 {error}"),
    })
    .unwrap();

    assert_eq!(seen["a.txt"], (false, false, 5, 0));
    assert_eq!(seen[r"한글 폴더\문서.txt"], (false, false, 1234, 0));
    assert_eq!(seen["빈 폴더"], (true, false, 0, 0));
    let link = seen["link-out"];
    assert!(link.0 && link.1, "정션 = 폴더 + 이름 대리: {link:?}");
    assert_eq!(link.3, IO_REPARSE_TAG_MOUNT_POINT, "정션 태그(dwReserved0)");
    assert!(!seen.keys().any(|k| k.contains("secret.bin")), "정션 너머를 열거하지 않는다");
    let deep_rel = deep.strip_prefix(&root).unwrap().to_string_lossy().into_owned();
    assert_eq!(seen[&deep_rel], (false, false, 4, 0), "300자 넘는 한글 경로도 읽는다");
    assert_eq!(summary.surrogates_not_followed, 1);
    assert_eq!(summary.dir_errors, 0);
    assert!(!summary.stopped);
    println!("walk summary: {summary:?}, entries={}", seen.len());

    // 루트가 정션이면 걷지 않는다
    assert_eq!(read::walk(&root.join("link-out"), &mut |_| Visit::Descend), Err(FsError::Refused("root_is_name_surrogate")));
    // 멈춤
    let mut n = 0;
    let s = read::walk(&root, &mut |_| {
        n += 1;
        if n == 2 { Visit::Stop } else { Visit::Descend }
    })
    .unwrap();
    assert!(s.stopped);
    assert_eq!(n, 2);
}

#[test]
fn stat_no_follow_reads_link_itself_ids_and_allocation() {
    let root = tree("stat");
    let f = root.join("data.bin");
    write(&f, &vec![0x5Au8; 64 * 1024]);
    write(&root.join("other.bin"), b"x");
    let target = root.join("target");
    write(&target.join("t.txt"), b"t");
    junction(&root.join("j"), &target);

    let a = read::stat_no_follow(&f).unwrap();
    let b = read::stat_no_follow(&f).unwrap();
    let o = read::stat_no_follow(&root.join("other.bin")).unwrap();
    assert_eq!(a.file_id, b.file_id, "같은 파일 = 같은 ID");
    assert_ne!(a.file_id, o.file_id, "다른 파일 = 다른 ID");
    assert_eq!(a.end_of_file, 64 * 1024);
    assert!(a.allocation_size >= 64 * 1024, "AllocationSize = 할당 공간: {}", a.allocation_size);
    assert!(!a.is_directory && !a.is_reparse_point() && !a.is_cloud_placeholder());
    assert!((a.last_write_ms - pcdeck_core::now_ms()).abs() < 120_000, "수정 시각 = 방금");
    println!("file_id source = {:?}", a.file_id.source);

    let j = read::stat_no_follow(&root.join("j")).unwrap();
    let t = read::stat_no_follow(&target).unwrap();
    assert!(j.is_directory && j.is_name_surrogate(), "링크 자신을 연다");
    assert_eq!(j.reparse_tag, IO_REPARSE_TAG_MOUNT_POINT);
    assert_ne!(j.file_id, t.file_id, "정션과 대상은 다른 파일 ID — 증서 돌려쓰기 판정 근거(D-7)");

    // 로컬 크기: 보통 파일은 열거 크기, 정션은 거부
    let mut entries = BTreeMap::new();
    read::list_dir(&root, &mut |e| {
        entries.insert(e.name.to_string_lossy().into_owned(), e);
        std::ops::ControlFlow::Continue(())
    })
    .unwrap();
    assert_eq!(read::local_size(&f, &entries["data.bin"]), Ok(64 * 1024));
    assert_eq!(read::local_size(&root.join("j"), &entries["j"]), Err(FsError::Refused("name_surrogate")));

    // 없는 경로 = 찾을 수 없음
    let missing = read::stat_no_follow(&root.join("없음.txt")).unwrap_err();
    assert!(missing.is_not_found(), "{missing:?}");
    // 정규화 안 된 경로는 OS 에 넘기지 않는다
    assert_eq!(read::stat_no_follow(&root.join("..").join("x")), Err(FsError::BadPath("dot_segment")));
}

#[test]
fn file_hash_matches_vectors_and_refuses_links() {
    let root = tree("hash-file");
    let abc = root.join("abc.txt");
    write(&abc, b"abc");
    let d = hash::hash_file(&abc, &mut |_| true).unwrap();
    assert_eq!(d.size, 3);
    assert_eq!(hash::hex(&d.sha256), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");

    // 3 MiB + 7 바이트(읽기 단위 1 MiB 를 여러 번 넘김) — 메모리 안 해시와 같다
    let big: Vec<u8> = (0..(3 * 1024 * 1024 + 7)).map(|i| (i * 31 % 251) as u8).collect();
    let bigf = root.join("큰 파일.bin");
    write(&bigf, &big);
    let mut calls = 0;
    let d = hash::hash_file(&bigf, &mut |_| {
        calls += 1;
        true
    })
    .unwrap();
    assert_eq!((d.size, d.sha256), (big.len() as u64, hash::sha256(&big).unwrap()));
    assert_eq!(calls, 4, "1 MiB 마다 진행 콜백");
    assert_eq!(hash::hash_file(&bigf, &mut |done| done < 2 * 1024 * 1024), Err(FsError::Cancelled));

    assert_eq!(hash::hash_file(&root, &mut |_| true), Err(FsError::Refused("directory")));
    std::fs::create_dir_all(root.join("sub")).unwrap();
    junction(&root.join("j"), &root.join("sub"));
    assert_eq!(hash::hash_file(&root.join("j"), &mut |_| true), Err(FsError::Refused("name_surrogate")));
}

/// 같은 내용으로 따로 만든 두 트리 → 같은 목록 해시. 형식(모듈 머리말)을 손으로 이은 글의 해시와도 같다.
#[test]
fn dir_manifest_is_deterministic_and_format_is_pinned() {
    let make = |name: &str| -> PathBuf {
        let r = tree(name);
        write(&r.join("b.txt"), b"B");
        write(&r.join("A.txt"), b"a");
        write(&r.join("하위").join("c.txt"), b"ccc");
        std::fs::create_dir_all(r.join("빈")).unwrap();
        r
    };
    let one = make("mf-one");
    let two = make("mf-two");
    let m1 = hash::dir_manifest(&one, &mut |_| true).unwrap();
    let m2 = hash::dir_manifest(&two, &mut |_| true).unwrap();
    assert_eq!(m1, m2);
    assert_eq!((m1.files, m1.dirs, m1.bytes), (3, 2, 5));

    // UTF-16 서수 순서: "A.txt"(0x41) < "b.txt"(0x62) < "빈"(0xBE48) < "하위"(0xD558)
    let h = |b: &[u8]| hash::hex(&hash::sha256(b).unwrap());
    let text = format!(
        "F\tA.txt\t1\t{}\nF\tb.txt\t1\t{}\nD\t빈\nD\t하위\nF\t하위\\c.txt\t3\t{}\n",
        h(b"a"),
        h(b"B"),
        h(b"ccc")
    );
    assert_eq!(m1.sha256, hash::sha256(text.as_bytes()).unwrap(), "형식이 바뀌면 원장의 기존 해시와 어긋난다 — 고정");

    // 바이트 하나·빈 폴더 하나·이름 하나만 달라도 다르다
    write(&two.join("하위").join("c.txt"), b"ccd");
    assert_ne!(hash::dir_manifest(&two, &mut |_| true).unwrap().sha256, m1.sha256);
    let three = make("mf-three");
    std::fs::create_dir_all(three.join("빈").join("더 빈")).unwrap();
    assert_ne!(hash::dir_manifest(&three, &mut |_| true).unwrap().sha256, m1.sha256);

    // 빈 폴더 = 빈 글의 해시
    let empty = tree("mf-empty");
    let me: DirManifest = hash::dir_manifest(&empty, &mut |_| true).unwrap();
    assert_eq!(hash::hex(&me.sha256), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(me.sha256.len(), SHA256_LEN);

    // 안에 정션이 있으면 거부(따라가지 않는다), 긴 경로는 해시된다
    let withlink = make("mf-link");
    let deep = long_path_file(&withlink);
    let ok = hash::dir_manifest(&withlink, &mut |_| true).unwrap();
    assert_eq!(ok.files, 4, "긴 경로 파일 포함");
    assert!(deep.exists());
    junction(&withlink.join("하위").join("j"), &one);
    assert_eq!(hash::dir_manifest(&withlink, &mut |_| true), Err(FsError::Refused("reparse_inside")));
    assert_eq!(hash::dir_manifest(&withlink.join("A.txt"), &mut |_| true), Err(FsError::Refused("not_directory")));
}

#[test]
fn volume_guid_paths_round_trip_and_classify_the_test_volume() {
    let root = tree("volume");
    let f = root.join("한글 파일.txt");
    write(&f, b"v");

    let id = volume::volume_id_of_path(&root).unwrap();
    assert!(id.as_str().starts_with(r"\\?\Volume{") && id.as_str().ends_with(r"}\"), "{id}");
    assert_eq!(volume::canonical_volume_id(&id), Some(id.clone()));
    assert!(volume::is_attached(&id));
    let fake = VolumeId::parse(r"\\?\Volume{00000000-0000-0000-0000-000000000001}\").unwrap();
    assert!(!volume::is_attached(&fake), "없는 볼륨 = 분리됨(F-03.20)");
    assert_eq!(volume::from_volume_path(Path::new(r"\\?\Volume{00000000-0000-0000-0000-000000000001}\x")), None);

    // 보통 경로 → 볼륨 GUID 경로 → 같은 파일(파일 ID) → 다시 보통 경로
    let stored = volume::to_volume_path(&f).unwrap();
    assert!(stored.to_string_lossy().starts_with(id.as_str()), "{}", stored.display());
    assert!(stored.to_string_lossy().ends_with(r"\한글 파일.txt"));
    let via_guid = read::stat_no_follow(&stored).unwrap();
    assert_eq!(via_guid.file_id, read::stat_no_follow(&f).unwrap().file_id, "GUID 경로로도 같은 파일");
    let back = volume::from_volume_path(&stored).unwrap();
    assert_eq!(back.to_string_lossy().to_lowercase(), f.to_string_lossy().to_lowercase());
    // 마운트 지점 자신
    let mount = volume::volume_mount_of(&root).unwrap();
    assert_eq!(volume::to_volume_path(&mount).unwrap().to_string_lossy(), id.as_str());

    // 연결된 볼륨 목록에 이 볼륨이 있고, 종류는 고정 계열(원격·기타 아님)
    let vols = volume::mounted_volumes().unwrap();
    let me = vols.iter().find(|v| v.id == id).expect("시험 볼륨이 목록에 있다");
    assert!(me.mount_paths.iter().any(|m| m.to_string_lossy().eq_ignore_ascii_case(&mount.to_string_lossy())));
    assert!(matches!(me.kind, VolumeKind::Fixed | VolumeKind::UsbFixed | VolumeKind::FixedBusUnknown), "{:?}", me.kind);
    let bus = volume::bus_info(&id).expect("접근 0 으로 버스 종류 조회(관리자 불필요 — S-10 25행)");
    println!(
        "volumes={} test_volume kind={} bus_type={} removable_media={}",
        vols.len(),
        me.kind.as_str(),
        bus.bus_type,
        bus.removable_media
    );
    assert!(volume::free_bytes(&mount).unwrap() > 0);
}

#[test]
fn thread_exposure_is_scoped_to_the_thread_and_restored() {
    let before = placeholder::query_thread_mode().expect("Win10 1709+ 에는 스레드 조회 함수가 있다");
    {
        let guard = placeholder::expose_thread().expect("스레드 노출 모드");
        assert_eq!(guard.previous(), before);
        assert_eq!(placeholder::query_thread_mode(), Some(placeholder::PHCM_EXPOSE_PLACEHOLDERS));
        // 다른 스레드에는 영향 없음
        let other = std::thread::spawn(placeholder::query_thread_mode).join().unwrap();
        assert_eq!(other, Some(before), "스레드 단위");
    }
    assert_eq!(placeholder::query_thread_mode(), Some(before), "가드가 사라지면 이전 모드");
    match placeholder::expose_thread_or_process().unwrap() {
        placeholder::Exposure::Thread(g) => assert_eq!(g.previous(), before),
        placeholder::Exposure::ProcessFallback { .. } => panic!("이 PC 에서는 스레드 단위가 된다"),
    }
    println!("thread mode before={before}");
}

#[test]
fn process_exposure_sets_and_can_be_restored() {
    let before = placeholder::query_process_mode().expect("프로세스 조회 함수");
    let prev = placeholder::expose_process().unwrap();
    assert_eq!(prev, before);
    assert_eq!(placeholder::query_process_mode(), Some(placeholder::PHCM_EXPOSE_PLACEHOLDERS));
    assert_eq!(placeholder::set_process_mode(before), Ok(placeholder::PHCM_EXPOSE_PLACEHOLDERS));
    assert_eq!(placeholder::query_process_mode(), Some(before));
    assert!(placeholder::set_process_mode(9).is_err(), "범위 밖 모드 = 음수 반환 → 오류");
    println!("process mode before={before}");
}

#[test]
fn verbatim_paths_are_only_built_from_normalized_absolute_paths() {
    let root = tree("verbatim");
    let w = fsops::verbatim_wide(&root).unwrap();
    assert!(String::from_utf16_lossy(&w).starts_with(r"\\?\"));
    assert_eq!(fsops::verbatim_wide(Path::new(r"relative\x")), Err(FsError::BadPath("not_absolute")));
    assert_eq!(fsops::verbatim_wide(Path::new(r"\\server\share")), Err(FsError::BadPath("unc_or_device")));
}
