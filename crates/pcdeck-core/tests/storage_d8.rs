//! R3-D8 회귀 시험 — R3-D2 시스템 폴더 합계 저장값(값 없음·있음·24시간 지남 + 느린 큐) · O-5 희소·압축 파일 로컬 차지 ·
//! E3 ⓐ 안 B 앞부분(`profile_large` 의 고정 규칙 경로 떼기, 중복 합산 0) · 안 A(큰 "알 수 없음" 폴더 상위 3개 한 단계 더).
//!
//! 파일 작업은 전부 `%TEMP%\pcdeck-r3\<실행ID>\` 시험 트리 안(주입 루트)이고, 시험이 끝나면 `Env` 가드가 트리·데이터 폴더를
//! 정리한다(R-018 — 희소 1 GiB 파일 포함). 이 시험은 아무것도 지우거나 옮기지 않는다(스캔·저장값 쓰기만 — 시험 DB).

#[path = "storage_ac_support.rs"]
mod ac;

use ac::xs::support::{self as sup, Row};
use ac::*;
use pcdeck_core::storage::fsops::read::{self, ATTR_COMPRESSED};
use pcdeck_core::storage::fsops::ATTR_SPARSE_FILE;
use pcdeck_core::storage::job::{CHECK_RETRY_MS, JobKind};
use pcdeck_core::storage::scan::system::{self, RefreshOutcome, SystemSizes, SystemSizesUse};
use pcdeck_core::storage::scan::{self, CancelToken, OsLister, Progress, ScanLimits, ScanOutcome, ScanRequest};
use pcdeck_core::storage::types::{Category, ScanScope};
use std::path::{Path, PathBuf};

const HOUR: i64 = 3_600_000;

fn run_scope(env: &Env, scope: ScanScope) -> (ScanOutcome, Vec<Row>) {
    let ctx = env.ctx();
    let out = scan::run(env.db.conn(), &ctx, &ScanRequest { scope, root_path: None }, &CancelToken::new(), &Progress::new()).unwrap();
    let rows = sup::rows(&env.db, out.scan_id);
    (out, rows)
}

fn run_limits(env: &Env, scope: ScanScope, limits: ScanLimits) -> (ScanOutcome, Vec<Row>) {
    let ctx = env.ctx();
    let ticket = scan::begin(env.db.conn(), &ctx, &ScanRequest { scope, root_path: None }).unwrap();
    let out = scan::execute_with(env.db.conn(), &ctx, &OsLister, &ticket, limits, &CancelToken::new(), &Progress::new()).unwrap();
    let rows = sup::rows(&env.db, out.scan_id);
    (out, rows)
}

fn sys_dirs(env: &Env) -> (PathBuf, PathBuf, PathBuf) {
    let s = &env.layout.system_drive;
    (s.join("Windows"), s.join("Program Files"), s.join("Program Files (x86)"))
}

/// `profile_large` 의 "큰 파일 상위 N(=30)" 자리를 채울 미끼 파일 30개(각 10,000 B — 시험의 다른 어떤 파일보다 크다). 그래야 다른
/// 작은 파일들이 큰 파일 행으로 빠지지 않고 폴더 행에 남는다. 미끼는 `<프로필>\Z` 바로 아래(그 폴더 행은 0 이 된다).
const DECOY_BYTES: u64 = 30 * 10_000;

fn decoys(profile: &Path) {
    for i in 0..30 {
        write(&profile.join("Z").join(format!("decoy{i:02}.bin")), &[9u8; 10_000]);
    }
}

/// 트리 안 모든 파일 바이트 합(열거 크기 — 이 시험의 파일은 희소·압축이 아니다).
fn tree_bytes(root: &Path) -> u64 {
    let mut total = 0u64;
    for e in std::fs::read_dir(root).unwrap() {
        let e = e.unwrap();
        let m = std::fs::symlink_metadata(e.path()).unwrap();
        if m.is_dir() {
            total += tree_bytes(&e.path());
        } else {
            total += m.len();
        }
    }
    total
}

// =====================================================================================================================
// R3-D2 시스템 폴더 합계 저장값
// =====================================================================================================================

/// 값 없음 → 첫 `rules` 스캔이 걷고 저장 / 값 있음 → 걷지 않고 저장값(+ "n시간 전에 잰 값") / 24시간 지남 → 스캔은 여전히
/// 저장값(시간 무관), 느린 큐가 시작 10분 뒤 다시 재 저장 → 다음 `rules` 스캔이 새 값.
#[test]
fn d8_system_sizes_absent_stored_and_stale() {
    let env = Env::new("d8-sys");
    let (win, pf, pf86) = sys_dirs(&env);
    write(&win.join("a.dll"), &[1u8; 1000]);
    write(&win.join("sub").join("b.dat"), &[2u8; 2000]);
    write(&pf.join("app").join("x.exe"), &[3u8; 500]);
    assert!(!pf86.exists(), "Program Files (x86) 없음 = 저장값에 '없음' 칸");
    write(&env.temp().join("t.tmp"), &[4u8; 10]);

    // ① 값 없음: 걷고 저장
    assert_eq!(system::load(env.db.conn()), None);
    let (o1, r1) = run_scope(&env, ScanScope::Rules);
    assert_eq!(o1.system_sizes, SystemSizesUse::Measured { saved: true });
    let w1 = sup::row_at(&r1, &win);
    assert_eq!((w1.size, w1.category.as_str(), w1.action.as_str()), (3000, "system_info", "info_only"));
    assert!(!w1.explanation.contains("잰 값"), "새로 잰 값에는 저장값 문구 없음: {}", w1.explanation);
    assert_eq!(sup::row_at(&r1, &pf).size, 500);
    assert!(!sup::has_row(&r1, &pf86));
    let stored = system::load(env.db.conn()).expect("첫 rules 스캔이 저장");
    assert_eq!(stored.entries.len(), 3);
    assert_eq!(stored.entries.iter().filter(|e| e.present).count(), 2);
    assert_eq!(stored.entries.iter().map(|e| e.bytes).sum::<u64>(), 3500);
    let raw: String = env
        .db
        .conn()
        .query_row("SELECT value FROM settings WHERE setting_key = 'storage_system_sizes'", [], |r| r.get(0))
        .unwrap();
    assert!(!raw.contains('\\') && !raw.contains(':') && !raw.to_lowercase().contains("windows"), "저장값에 경로 글자 없음: {raw}");

    // ② 값 있음: 시스템 폴더가 바뀌어도 rules 스캔은 걷지 않는다(저장값 그대로 — 대조: 걸었으면 3000 + 7000)
    write(&win.join("new.bin"), &[5u8; 7000]);
    let (o2, r2) = run_scope(&env, ScanScope::Rules);
    assert_eq!(o2.system_sizes, SystemSizesUse::Stored { measured_at_ms: stored.measured_at_ms });
    let w2 = sup::row_at(&r2, &win);
    assert_eq!(w2.size, 3000, "저장값");
    assert!(w2.explanation.contains("1시간 안에 잰 값"), "{}", w2.explanation);
    assert!(sup::row_at(&r2, &pf).explanation.contains("잰 값"));
    assert!(!sup::has_row(&r2, &pf86), "'없음' 칸은 행을 만들지 않는다(걸었을 때와 같게)");
    assert!(o2.entries_seen + 4 <= o1.entries_seen, "시스템 폴더 열거 0: {} vs {}", o2.entries_seen, o1.entries_seen);
    assert!(sup::has_row(&r2, &env.temp().join("t.tmp")), "다른 대상은 그대로 걷는다");

    // ③ 24시간 지남(30시간 전 값): rules 스캔은 여전히 저장값 + "30시간 전"
    let old = SystemSizes { measured_at_ms: now() - 30 * HOUR, ..stored.clone() };
    assert!(system::save(env.db.conn(), &old, now()));
    let (o3, r3) = run_scope(&env, ScanScope::Rules);
    assert_eq!(o3.system_sizes, SystemSizesUse::Stored { measured_at_ms: old.measured_at_ms });
    let w3 = sup::row_at(&r3, &win);
    assert_eq!(w3.size, 3000);
    assert!(w3.explanation.contains("30시간 전에 잰 값"), "{}", w3.explanation);

    // 느린 큐: 시작 때 다음 시각 = max(측정 + 24시간, 시작 + 10분) = 시작 + 10분(이미 지났으므로)
    let svc = service(&env);
    let t0 = now();
    svc.startup(t0);
    let due_at = svc.system_refresh_due_at().expect("저장값이 있으면 예약");
    assert_eq!(due_at, t0 + CHECK_RETRY_MS);
    assert!(svc.due(due_at));
    // 잠금이 잡혀 있으면 10분 뒤로(래치 아님)
    let held = svc.try_begin(JobKind::Execute, due_at).unwrap();
    let rep = svc.run_due(due_at);
    assert!(rep.system_deferred && rep.system.is_none());
    assert_eq!(svc.system_refresh_due_at(), Some(due_at + CHECK_RETRY_MS));
    assert_eq!(system::load(env.db.conn()), Some(old.clone()), "미룬 동안 저장값 그대로");
    drop(held);
    let t1 = due_at + CHECK_RETRY_MS;
    let rep = svc.run_due(t1);
    assert!(matches!(rep.system, Some(RefreshOutcome::Saved { targets: 3, .. })), "{rep:?}");
    assert!(svc.running_job().is_none(), "느린 큐가 끝나면 잠금 풀림");
    let fresh = system::load(env.db.conn()).unwrap();
    assert!(fresh.measured_at_ms >= t1);
    assert_eq!(fresh.entries.iter().map(|e| e.bytes).sum::<u64>(), 3500 + 7000, "느린 큐가 다시 걸었다");
    assert_eq!(svc.system_refresh_due_at(), Some(fresh.measured_at_ms + system::REFRESH_INTERVAL_MS));
    let (o4, r4) = run_scope(&env, ScanScope::Rules);
    assert!(matches!(o4.system_sizes, SystemSizesUse::Stored { .. }));
    assert_eq!(sup::row_at(&r4, &win).size, 10_000);
}

/// 저장값이 지금 시스템 대상과 다르면(해시 불일치·개수 다름·깨진 값) 걷는다 — 틀린 값을 싣지 않는다. 저장값이 없으면 느린 큐를
/// 예약하지 않는다. 취소된 rules 스캔은 저장하지 않는다.
#[test]
fn d8_system_sizes_mismatch_corrupt_and_cancel() {
    let env = Env::new("d8-sys-mis");
    let (win, pf, _) = sys_dirs(&env);
    write(&win.join("a.dll"), &[1u8; 1000]);
    write(&pf.join("x.exe"), &[3u8; 500]);
    let svc = service(&env);
    svc.startup(now());
    assert_eq!(svc.system_refresh_due_at(), None, "값이 없으면 느린 큐 없음(첫 rules 스캔이 잰다)");

    // 취소된 스캔: 저장 0
    let ctx = env.ctx();
    let cancel = CancelToken::new();
    cancel.cancel();
    let out =
        scan::run(env.db.conn(), &ctx, &ScanRequest { scope: ScanScope::Rules, root_path: None }, &cancel, &Progress::new()).unwrap();
    assert_eq!(out.status.as_str(), "cancelled");
    assert_eq!(system::load(env.db.conn()), None);

    // 다른 대상의 값(해시가 다름) → 걷고 새로 저장
    let bogus = SystemSizes {
        measured_at_ms: now(),
        entries: vec![
            system::SystemSize { path_hash: 1, bytes: 99, newest_ms: 0, present: true },
            system::SystemSize { path_hash: 2, bytes: 99, newest_ms: 0, present: true },
            system::SystemSize { path_hash: 3, bytes: 99, newest_ms: 0, present: false },
        ],
    };
    assert!(system::save(env.db.conn(), &bogus, now()));
    let (o, r) = run_scope(&env, ScanScope::Rules);
    assert_eq!(o.system_sizes, SystemSizesUse::Measured { saved: true });
    assert_eq!(sup::row_at(&r, &win).size, 1000);
    // 개수가 다름(대상 하나 빠진 값) → 걷는다
    let mut fewer = system::load(env.db.conn()).unwrap();
    fewer.entries.pop();
    assert!(system::save(env.db.conn(), &fewer, now()));
    let (o, _) = run_scope(&env, ScanScope::Rules);
    assert_eq!(o.system_sizes, SystemSizesUse::Measured { saved: true });
    // 깨진 값 → 값 없음 → 걷는다
    env.db.conn().execute("UPDATE settings SET value = 'v1;zz' WHERE setting_key = 'storage_system_sizes'", []).unwrap();
    assert_eq!(system::load(env.db.conn()), None);
    let (o, _) = run_scope(&env, ScanScope::Rules);
    assert_eq!(o.system_sizes, SystemSizesUse::Measured { saved: true });
    // 내부 키는 설정 목록 밖·config.set 거부
    let def = pcdeck_core::settings::defs::def("storage_system_sizes").unwrap();
    assert!(!def.user_settable);
    assert!(!pcdeck_core::settings::defs::DEFS.iter().any(|d| d.key == "storage_system_sizes"));
    // 느린 큐를 당겨 돌리면(시험 제어와 같은 길) 저장값을 다시 쓰고 다음 시각 = 측정 + 24시간
    svc.force_system_due(now());
    let rep = svc.run_due(now());
    assert!(matches!(rep.system, Some(RefreshOutcome::Saved { .. })), "{rep:?}");
    let s = system::load(env.db.conn()).unwrap();
    assert_eq!(svc.system_refresh_due_at(), Some(s.measured_at_ms + system::REFRESH_INTERVAL_MS));
}

// =====================================================================================================================
// O-5 희소·압축 파일 = 로컬 차지
// =====================================================================================================================

fn entry_of(dir: &Path, name: &str) -> read::DirEntry {
    let mut found = None;
    read::list_dir(dir, &mut |e| {
        if e.name.to_string_lossy() == name {
            found = Some(e);
        }
        std::ops::ControlFlow::Continue(())
    })
    .unwrap();
    found.unwrap()
}

/// 희소 파일(논리 1 GiB, 실제 할당 0): `local_size` = 할당(작음), 열거 크기는 1 GiB. `profile_large` 에서 큰 파일 행이 아니고
/// 폴더 크기에도 논리 크기가 들어가지 않는다. 대조군: 같은 크기의 미리 할당 파일은 큰 파일 행.
#[test]
fn d8_sparse_file_counts_local_allocation_not_logical_size() {
    const GIB: u64 = 1 << 30;
    let env = Env::new("d8-sparse");
    let dl = env.profile().join("Downloads");
    let sparse = dl.join("sparse.img");
    sparse_file(&sparse, GIB);
    let e = entry_of(&dl, "sparse.img");
    assert_eq!(e.size, GIB, "열거 = 논리 크기");
    assert_ne!(e.attributes & ATTR_SPARSE_FILE, 0);
    let local = read::local_size(&sparse, &e).unwrap();
    assert!(local < (1 << 20), "로컬 차지는 할당 크기(희소): {local}");
    age_tree(&dl, days_ago(40));
    let (out, rows) = run_scope(&env, ScanScope::ProfileLarge);
    assert!(!rows.iter().any(|r| r.category == "large_file"), "희소 파일은 큰 파일이 아니다: {rows:#?}");
    let total: u64 = out.category_bytes.iter().sum();
    assert!(total < (1 << 20), "합계에 논리 1 GiB 가 들어가지 않는다: {total}");

    // 대조군: 미리 할당한 같은 크기 파일 → 큰 파일 행
    let real = dl.join("real.img");
    big_file(&real, GIB);
    sup::set_mtime(&real, days_ago(40));
    let (_, rows) = run_scope(&env, ScanScope::ProfileLarge);
    let r = sup::row_at(&rows, &real);
    assert_eq!((r.category.as_str(), r.size), ("large_file", GIB as i64));
    if sup::has_row(&rows, &sparse) {
        let s = sup::row_at(&rows, &sparse);
        assert!(s.category != "large_file" && s.size < (1 << 20), "{s:?}");
    }
}

/// NTFS 압축 파일: `local_size` = 압축된 크기(0 으로 채운 4 MiB → 훨씬 작음). 이 볼륨이 압축을 못 하면 이유를 출력하고 넘어간다.
#[test]
fn d8_compressed_file_counts_compressed_size() {
    use std::io::Write;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::FSCTL_SET_COMPRESSION;
    let env = Env::new("d8-compress");
    let dir = env.profile().join("Documents");
    mkdir(&dir);
    let p = dir.join("zeros.bin");
    {
        // FSCTL_SET_COMPRESSION 은 읽기·쓰기 접근 핸들이 필요하다(File::create 는 쓰기만 — 액세스 거부)
        let mut f = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&p).unwrap();
        // COMPRESSION_FORMAT_DEFAULT = 1(공식 문서 FSCTL_SET_COMPRESSION 입력 USHORT)
        let fmt: u16 = 1;
        let mut ret = 0u32;
        // SAFETY: 이 시험이 막 만든 파일의 유효한 핸들, 입력 = u16 하나, 출력 없음.
        let r = unsafe {
            DeviceIoControl(
                HANDLE(f.as_raw_handle()),
                FSCTL_SET_COMPRESSION,
                Some(std::ptr::from_ref(&fmt).cast()),
                2,
                None,
                0,
                Some(&mut ret),
                None,
            )
        };
        if let Err(e) = r {
            eprintln!("이 볼륨에서 NTFS 압축을 켤 수 없어 건너뜀(실제 미시험): {e}");
            return;
        }
        f.write_all(&vec![0u8; 4 << 20]).unwrap();
        f.sync_all().unwrap();
    }
    let e = entry_of(&dir, "zeros.bin");
    assert_ne!(e.attributes & ATTR_COMPRESSED, 0, "압축 속성");
    assert_eq!(e.size, 4 << 20);
    let local = read::local_size(&p, &e).unwrap();
    assert!(local < (4 << 20), "압축된 크기: {local}");
}

// =====================================================================================================================
// E3 ⓐ 안 B 앞부분 — profile_large 의 고정 규칙 경로 떼기(중복 합산 0)
// =====================================================================================================================

/// `%TEMP%` 바로 아래·npm 캐시·브라우저 캐시·모델 폴더가 `profile_large` 에서 그 규칙의 분류 행이 되고, 그것을 품은 폴더 행에서는
/// 그 행 크기만큼 빠진다 — 모든 행 합 = 프로필 안 파일 바이트 합(두 번 세지도, 잃지도 않는다). 캐시의 아직 새 파일은 폴더 행에 남는다.
#[test]
fn d8_profile_large_splits_fixed_rule_paths_without_double_count() {
    let env = Env::new("d8-split");
    let p = env.profile().to_path_buf();
    let local = env.local().to_path_buf();
    let temp = env.temp().to_path_buf();
    write(&temp.join("old-a").join("f.bin"), &[1u8; 1000]);
    write(&temp.join("new-b.tmp"), &[1u8; 500]);
    let npm = local.join("npm-cache");
    write(&npm.join("_cacache").join("old.bin"), &[2u8; 2000]);
    write(&npm.join("_cacache").join("young.bin"), &[2u8; 300]);
    let chrome = local.join("Google").join("Chrome").join("User Data").join("Default");
    write(&chrome.join("Cache").join("c.bin"), &[3u8; 700]);
    write(&chrome.join("History"), &[3u8; 50]);
    let models = p.join(".ollama").join("models");
    write(&models.join("blob"), &[4u8; 900]);
    write(&local.join("SomeApp").join("data.bin"), &[5u8; 4000]);
    write(&p.join("Documents").join("report.docx"), &[6u8; 321]);
    decoys(&p);
    age_tree(&p, days_ago(10));
    sup::set_mtime(&temp.join("new-b.tmp"), now());
    sup::set_mtime(&npm.join("_cacache").join("young.bin"), now());

    let (out, rows) = run_scope(&env, ScanScope::ProfileLarge);
    let get = |path: &Path| sup::row_at(&rows, path).clone();
    let a = get(&temp.join("old-a"));
    assert_eq!((a.category.as_str(), a.action.as_str(), a.size), ("regenerable", "delete_regenerable", 1000));
    let b = get(&temp.join("new-b.tmp"));
    assert_eq!((b.category.as_str(), b.action.as_str(), b.size), ("regenerable", "info_only", 500), "3일 안 = 표시만(rules 와 같은 처분)");
    let n = get(&npm);
    assert_eq!((n.category.as_str(), n.size), ("regenerable", 2000), "캐시 행 = 경과일 넘은 파일 합");
    assert_eq!(get(&chrome.join("Cache")).size, 700);
    let m = get(&models);
    assert_eq!((m.category.as_str(), m.action.as_str(), m.size), ("reacquirable", "quarantine", 900));
    // 폴더 행에는 남은 몫만: AppData 는 늘 펼친다(R3-D9 E3 ⓓ-2 — 앱 데이터 두 단계). Local 남은 몫 4350 = SomeApp 4000 +
    // Google\Chrome(History 50 — 캐시 행 700 은 빠짐) + 나머지 300(행이 된 npm 캐시 폴더의 아직 새 파일 — 그 폴더는 항목 행이라
    // 펼침 행에서 빠지고 남은 몫은 부모의 나머지 행으로)
    let appdata = p.join("AppData");
    let loc = get(&local);
    assert_eq!((loc.category.as_str(), loc.size), ("unknown", 300), "Local 나머지 행");
    assert!(loc.explanation.contains("나머지"), "{}", loc.explanation);
    assert_eq!(get(&local.join("SomeApp")).size, 4000);
    assert_eq!(get(&local.join("Google").join("Chrome")).size, 50, "둘째 단계까지");
    assert!(!sup::has_row(&rows, &local.join("Google")), "Google 나머지 0 이면 행 없음");
    assert!(!sup::has_row(&rows, &local.join("Temp")), "임시 폴더는 전부 항목 행으로 빠져 0");
    assert!(!sup::has_row(&rows, &appdata), "AppData 바로 아래 파일이 없으면 나머지 행 없음");
    assert_eq!(get(&p.join(".ollama")).size, 0, "모델 폴더를 뗀 .ollama 는 0");
    assert_eq!(get(&p.join("Documents")).size, 321);
    // 중복 합산 0: 분류 합계 = 행 합 = 프로필 안 파일 바이트 합
    let row_sum: i64 = rows.iter().map(|r| r.size).sum();
    let cat_sum: u64 = out.category_bytes.iter().sum();
    let walked = tree_bytes(&p);
    assert_eq!(walked, 1000 + 500 + 2000 + 300 + 700 + 50 + 900 + 4000 + 321 + DECOY_BYTES);
    assert_eq!((row_sum as u64, cat_sum), (walked, walked), "{rows:#?}");
    let unknown = out.category_bytes[Category::ALL.iter().position(|c| *c == Category::Unknown).unwrap()];
    assert_eq!(unknown, 4350 + 321 + DECOY_BYTES, "미끼는 큰 파일 행(알 수 없음)");
    // 대조: rules 범위의 같은 항목과 처분·크기가 같다
    let (_, rr) = run_scope(&env, ScanScope::Rules);
    for path in [temp.join("old-a"), temp.join("new-b.tmp"), npm.clone(), chrome.join("Cache"), models.clone()] {
        let (x, y) = (sup::row_at(&rr, &path), get(&path));
        assert_eq!((x.category.as_str(), x.action.as_str(), x.size), (y.category.as_str(), y.action.as_str(), y.size), "{path:?}");
    }
}

// =====================================================================================================================
// E3 ⓐ 안 A — 큰 "알 수 없음" 폴더 상위 3개를 한 단계 더
// =====================================================================================================================

fn build_unknown_tree(env: &Env) -> PathBuf {
    let p = env.profile().to_path_buf();
    write(&p.join("A").join("a1").join("f"), &[1u8; 5000]);
    write(&p.join("A").join("a2").join("f"), &[1u8; 3000]);
    write(&p.join("A").join("direct.bin"), &[1u8; 100]);
    write(&p.join("B").join("b1").join("f"), &[1u8; 2000]);
    write(&p.join("C").join("c1").join("f"), &[1u8; 1500]);
    write(&p.join("C").join("c2").join("f"), &[1u8; 500]);
    write(&p.join("D").join("d1").join("f"), &[1u8; 800]);
    write(&p.join("E").join("e.bin"), &[1u8; 100]);
    // 규칙 항목(git 작업 폴더)이 바로 아래 폴더의 바로 아래에 있으면 그 몫은 그 행으로만
    write(&p.join("A").join("proj").join(".git").join("HEAD"), b"ref: x\n");
    write(&p.join("A").join("proj").join("src.rs"), &[1u8; 40]);
    decoys(&p);
    age_tree(&p, days_ago(40));
    p
}

#[test]
fn d8_profile_large_expands_top3_unknown_folders_one_level() {
    let env = Env::new("d8-expand");
    let p = build_unknown_tree(&env);
    let (out, rows) = run_scope(&env, ScanScope::ProfileLarge);
    let size = |path: PathBuf| sup::row_at(&rows, &path).size;
    // A·B·C(크기 상위 3개 unknown) → 바로 아래 폴더 행 + 나머지 행
    assert_eq!(size(p.join("A").join("a1")), 5000);
    assert_eq!(size(p.join("A").join("a2")), 3000);
    let rest = sup::row_at(&rows, &p.join("A"));
    assert_eq!(rest.size, 100, "A 나머지 = 바로 아래 파일");
    assert!(rest.explanation.contains("나머지"), "{}", rest.explanation);
    let git = sup::row_at(&rows, &p.join("A").join("proj"));
    assert_eq!((git.category.as_str(), git.size), ("work_folder", 47));
    assert_eq!(size(p.join("B").join("b1")), 2000);
    assert!(!sup::has_row(&rows, &p.join("B")), "나머지 0 이면 행 없음");
    assert_eq!(size(p.join("C").join("c1")), 1500);
    assert_eq!(size(p.join("C").join("c2")), 500);
    // D·E 는 그대로 한 행
    assert_eq!(size(p.join("D")), 800);
    assert!(!sup::has_row(&rows, &p.join("D").join("d1")));
    assert_eq!(size(p.join("E")), 100);
    for r in rows.iter().filter(|r| r.category == "unknown") {
        assert_eq!(r.action, "info_only");
    }
    assert_eq!(size(p.join("Z")), 0, "미끼 폴더는 큰 파일 행으로 다 빠짐 — 0 이라 펼치지 않는다");
    let row_sum: i64 = rows.iter().map(|r| r.size).sum();
    assert_eq!((row_sum as u64, out.category_bytes.iter().sum::<u64>()), (tree_bytes(&p), tree_bytes(&p)), "중복 합산 0");
}

/// 상위 N = 1: 바로 아래 폴더 1개만, 그 아래도 1행 + 나머지. 큰 파일 행(상위 1)으로 빠진 몫은 아래 폴더에서도 빠진다.
#[test]
fn d8_profile_large_expand_respects_top_n() {
    let env = Env::new("d8-expand-n1");
    let p = env.profile().to_path_buf();
    write(&p.join("A").join("a1").join("f"), &[1u8; 5000]);
    write(&p.join("A").join("a2").join("f"), &[1u8; 3000]);
    write(&p.join("A").join("direct.bin"), &[1u8; 100]);
    write(&p.join("B").join("b1").join("f"), &[1u8; 2000]);
    age_tree(&p, days_ago(40));
    let (_, rows) = run_limits(&env, ScanScope::ProfileLarge, ScanLimits { item_cap: 50_000, top_n: 1 });
    // 큰 파일 행 a1\f(5000) → A = 8100 − 5000 = 3100 → 펼침: a1 은 0(빠짐), a2 3000 + 나머지 100. B 는 상위 1 밖.
    assert_eq!(sup::row_at(&rows, &p.join("A").join("a1").join("f")).size, 5000);
    assert!(!sup::has_row(&rows, &p.join("A").join("a1")), "0 인 아래 폴더는 행 없음");
    assert_eq!(sup::row_at(&rows, &p.join("A").join("a2")).size, 3000);
    assert_eq!(sup::row_at(&rows, &p.join("A")).size, 100);
    assert!(!sup::has_row(&rows, &p.join("B")) && !sup::has_row(&rows, &p.join("B").join("b1")));
    assert_eq!(rows.len(), 3, "{rows:#?}");
}

/// 행 상한: 요약 행(폴더·큰 파일)을 먼저 두고 남는 자리에 항목 행 — 넘친 항목·상한을 넘어 경로를 버린 항목의 바이트는 분류 합계에만
/// (행 수 ≤ 상한, `truncated`, 분류 합계 = 프로필 안 바이트 합 — 중복·누락 0).
#[test]
fn d8_profile_large_row_cap_keeps_totals_without_double_count() {
    let env = Env::new("d8-cap");
    let p = env.profile().to_path_buf();
    for i in 0..8 {
        write(&env.temp().join(format!("t{i}.tmp")), &[1u8; 100]);
    }
    write(&p.join("Documents").join("r.docx"), &[2u8; 321]);
    age_tree(&p, days_ago(10));
    let cap = 6;
    let (out, rows) = run_limits(&env, ScanScope::ProfileLarge, ScanLimits { item_cap: cap, top_n: 30 });
    assert!(out.truncated);
    assert!(rows.len() <= cap, "{} 행: {rows:#?}", rows.len());
    assert_eq!(out.rows_written, rows.len());
    let total: u64 = out.category_bytes.iter().sum();
    assert_eq!(total, 800 + 321, "분류 합계 = 프로필 안 바이트(두 번 세지도 잃지도 않는다)");
    let regen = out.category_bytes[Category::ALL.iter().position(|c| *c == Category::Regenerable).unwrap()];
    assert_eq!(regen, 800);
}
