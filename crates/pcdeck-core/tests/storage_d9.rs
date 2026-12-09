//! R3-D9 회귀 시험 — E3 ⓓ-2 앱 데이터 두 단계 펼치기(`profile_large`) · 화면용 짧은 경로(`short_path`·`root_label`·
//! `short_original_path`).
//!
//! 파일 작업은 전부 `%TEMP%\pcdeck-r3\<실행ID>\` 시험 트리 안(주입 루트 — 보관함도 트리 안 `vault`)이고, 시험이 끝나면 `Env`
//! 가드가 트리·데이터 폴더를 정리한다(R-018). 펼치기 시험은 아무것도 지우거나 옮기지 않는다(스캔만 — 시험 DB). 짧은 경로 시험의
//! 격리 이동·복원은 시험 대상인 제품 기능(토큰 → 실행)만 한다.

#[path = "storage_scan_support.rs"]
mod support;

use pcdeck_core::cloud::registry::{EnumError, SyncRootRead, SyncRootSource};
use pcdeck_core::error::CoreError;
use pcdeck_core::ipc::storage::payload::{LABEL_PROFILE, LABEL_TEMP};
use pcdeck_core::ipc::storage::{StorageRequest, handler};
use pcdeck_core::json::Value;
use pcdeck_core::storage::job::{StorageConfig, StorageService};
use pcdeck_core::storage::scan::finalize::{TEXT_APP_DATA_FOLDER, TEXT_APP_DATA_REST};
use pcdeck_core::storage::scan::{self, CancelToken, OsLister, Progress, ScanLimits, ScanOutcome, ScanRequest};
use pcdeck_core::storage::types::{Category, ScanScope};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use support::*;

fn run_limits(env: &Env, limits: ScanLimits) -> (ScanOutcome, Vec<Row>) {
    let ctx = env.ctx();
    let ticket = scan::begin(env.db.conn(), &ctx, &ScanRequest { scope: ScanScope::ProfileLarge, root_path: None }).unwrap();
    let out = scan::execute_with(env.db.conn(), &ctx, &OsLister, &ticket, limits, &CancelToken::new(), &Progress::new()).unwrap();
    let r = rows(&env.db, out.scan_id);
    (out, r)
}

fn run_large(env: &Env) -> (ScanOutcome, Vec<Row>) {
    run_limits(env, ScanLimits::default())
}

/// 트리 안 모든 파일 바이트 합(열거 크기 — 이 시험의 파일은 희소·압축이 아니다).
fn tree_bytes(root: &Path) -> u64 {
    let mut total = 0u64;
    for e in std::fs::read_dir(root).unwrap() {
        let e = e.unwrap();
        let m = std::fs::symlink_metadata(e.path()).unwrap();
        total += if m.is_dir() { tree_bytes(&e.path()) } else { m.len() };
    }
    total
}

/// `profile_large` 의 "큰 파일 상위 N(=30)" 자리를 채울 미끼(각 10,000 B — 아래 어떤 파일보다 크다). 그래야 작은 파일들이 큰 파일
/// 행으로 빠지지 않고 폴더 행에 남는다. 미끼는 `<프로필>\Z` 바로 아래.
fn decoys(profile: &Path) {
    for i in 0..30 {
        write(&profile.join("Z").join(format!("decoy{i:02}.bin")), &[9u8; 10_000]);
    }
}

/// 앱 데이터 시험 트리. 반환 = (Local, Roaming, LocalLow).
fn build_app_tree(env: &Env) -> (PathBuf, PathBuf, PathBuf) {
    let p = env.profile().to_path_buf();
    let local = env.local().to_path_buf();
    let roaming = p.join("AppData").join("Roaming");
    let low = p.join("AppData").join("LocalLow");
    write(&local.join("AppA").join("x").join("deep").join("f.bin"), &[1u8; 3000]);
    write(&local.join("AppA").join("y").join("f.bin"), &[1u8; 1000]);
    write(&local.join("AppA").join("direct.bin"), &[1u8; 200]);
    // 펼침 둘째 단계 자리의 git 작업 폴더(항목 행) — 그 몫은 그 행으로만
    write(&local.join("AppA").join("proj").join(".git").join("HEAD"), b"ref: x\n");
    write(&local.join("AppA").join("proj").join("src.rs"), &[1u8; 40]);
    write(&local.join("AppB").join("z").join("f.bin"), &[1u8; 700]);
    write(&local.join("loose.dat"), &[1u8; 50]);
    write(&roaming.join("R1").join("r1a").join("f.bin"), &[1u8; 30]);
    write(&low.join("L1").join("f.bin"), &[1u8; 5]);
    // 프로필의 다른 큰 "알 수 없음" 폴더 셋 — AppData 는 이들보다 작지만(크기 순위 밖이어도) 펼쳐야 한다
    // (파일 하나는 미끼보다 작게 — 큰 파일 행으로 빠지지 않게)
    for (name, files) in [("Big1", 10usize), ("Big2", 9), ("Big3", 8)] {
        for i in 0..files {
            write(&p.join(name).join("sub").join(format!("f{i}.bin")), &[2u8; 9_000]);
        }
    }
    decoys(&p);
    age_tree(&p, days_ago(40));
    (local, roaming, low)
}

#[test]
fn d9_app_data_two_levels_without_double_count() {
    let env = Env::new("d9-appdata");
    let p = env.profile().to_path_buf();
    let (local, roaming, low) = build_app_tree(&env);
    let (out, rows) = run_large(&env);
    let row = |path: PathBuf| row_at(&rows, &path).clone();
    // 단계 1·2: AppA 는 아래 폴더가 있어 x 3000 · y 1000 + 나머지 200(바로 아래 파일). x 는 둘째 단계라 더 내려가지 않는다.
    assert_eq!(row(local.join("AppA").join("x")).size, 3000);
    assert!(!has_row(&rows, &local.join("AppA").join("x").join("deep")), "둘째 단계까지만");
    assert_eq!(row(local.join("AppA").join("y")).size, 1000);
    let rest_a = row(local.join("AppA"));
    assert_eq!((rest_a.size, rest_a.explanation.as_str()), (200, TEXT_APP_DATA_REST), "AppA 나머지 = 바로 아래 파일");
    let git = row(local.join("AppA").join("proj"));
    assert_eq!((git.category.as_str(), git.size), ("work_folder", 47), "git 작업 폴더는 항목 행으로만");
    assert_eq!(row(local.join("AppB").join("z")).size, 700);
    assert!(!has_row(&rows, &local.join("AppB")), "AppB 나머지 0 이면 행 없음");
    let rest_local = row(local.clone());
    assert_eq!((rest_local.size, rest_local.explanation.as_str()), (50, TEXT_APP_DATA_REST), "Local 나머지 = 바로 아래 파일");
    // Roaming·LocalLow 는 작아도(크기와 관계없이) 펼친다
    assert_eq!(row(roaming.join("R1").join("r1a")).size, 30);
    assert!(!has_row(&rows, &roaming.join("R1")) && !has_row(&rows, &roaming), "나머지 0");
    let l1 = row(low.join("L1"));
    assert_eq!((l1.size, l1.explanation.as_str()), (5, TEXT_APP_DATA_FOLDER), "아래 폴더 없는 단계 1 은 한 행");
    // 분류는 그대로 — 앱 데이터 행은 전부 알 수 없음 · 표시만
    for r in rows_under(&rows, &p.join("AppData")) {
        if r.category == "work_folder" {
            continue;
        }
        assert_eq!((r.category.as_str(), r.action.as_str(), r.recommended), ("unknown", "info_only", false), "{r:?}");
    }
    // 큰 "알 수 없음" 폴더 상위 3개 펼치기(R3-D8 안 A)는 그대로 — AppData 는 그 셋에 더해 펼친다
    for b in ["Big1", "Big2", "Big3"] {
        assert!(has_row(&rows, &p.join(b).join("sub")), "{b} 는 상위 3 이라 한 단계 더");
    }
    assert!(!has_row(&rows, &p.join("AppData")), "AppData 바로 아래 파일 없음 → 나머지 행 없음");
    // 중복 합산 0: 행 합 = 분류 합계 = 프로필 안 파일 바이트
    let row_sum: i64 = rows.iter().map(|r| r.size).sum();
    let walked = tree_bytes(&p);
    assert_eq!((row_sum as u64, out.category_bytes.iter().sum::<u64>()), (walked, walked), "{rows:#?}");
    let mut paths: Vec<String> = rows.iter().map(|r| r.path.to_lowercase()).collect();
    paths.sort();
    let n = paths.len();
    paths.dedup();
    assert_eq!(paths.len(), n, "같은 경로 행 두 번 없음");
    assert!(!out.truncated);
}

/// 상위 N = 1: 프로필 바로 아래 폴더 1개만이어도 AppData 는 싣고, Local·Roaming·LocalLow 는 상위 N 과 관계없이 남는다. 펼침 각
/// 단계는 상위 1 + 나머지.
#[test]
fn d9_app_data_kept_regardless_of_rank_and_top_n() {
    let env = Env::new("d9-appdata-n1");
    let p = env.profile().to_path_buf();
    let local = env.local().to_path_buf();
    let roaming = p.join("AppData").join("Roaming");
    write(&p.join("Huge").join("h.bin"), &[3u8; 50_000]);
    write(&p.join("Huge2").join("h.bin"), &[3u8; 40_000]);
    write(&local.join("A1").join("s1").join("f"), &[1u8; 600]);
    write(&local.join("A1").join("s2").join("f"), &[1u8; 400]);
    write(&local.join("A2").join("f"), &[1u8; 300]);
    write(&roaming.join("R").join("f"), &[1u8; 10]);
    // 큰 파일 상위 1 자리를 Huge 가 차지하게
    age_tree(&p, days_ago(40));
    let (out, rows) = run_limits(&env, ScanLimits { item_cap: 50_000, top_n: 1 });
    // Huge\h.bin(큰 파일 행) → Huge 0 → 상위 1 폴더는 Huge2(40,000). AppData 는 순위 밖이지만 실린다.
    assert!(has_row(&rows, &p.join("Huge").join("h.bin")));
    assert_eq!(row_at(&rows, &p.join("Huge2")).size, 40_000);
    // Local: 상위 1 = A1(1000) → A1 아래 상위 1 = s1 600 + A1 나머지 400(s2 는 상위 1 밖) / Local 나머지 300(A2)
    assert_eq!(row_at(&rows, &local.join("A1").join("s1")).size, 600);
    assert!(!has_row(&rows, &local.join("A1").join("s2")));
    assert_eq!(row_at(&rows, &local.join("A1")).size, 400);
    assert!(!has_row(&rows, &local.join("A2")));
    assert_eq!(row_at(&rows, &local).size, 300);
    assert_eq!(row_at(&rows, &roaming.join("R")).size, 10, "Roaming 도 상위 N 과 관계없이");
    // 상위 N 밖으로 빠진 폴더(없음) 외에는 행 합 = 바이트 합
    let row_sum: i64 = rows.iter().map(|r| r.size).sum();
    assert_eq!((row_sum as u64, out.category_bytes.iter().sum::<u64>()), (tree_bytes(&p), tree_bytes(&p)), "{rows:#?}");
}

/// 행 상한: 앱 데이터 펼치기로 요약 행이 상한보다 많아져도 행 수 ≤ 상한 · `truncated` · 분류 합계 = 프로필 안 바이트.
#[test]
fn d9_app_data_rows_respect_row_cap() {
    let env = Env::new("d9-appdata-cap");
    let p = env.profile().to_path_buf();
    let local = env.local().to_path_buf();
    for i in 0..6 {
        for j in 0..3 {
            write(&local.join(format!("App{i}")).join(format!("s{j}")).join("f"), &vec![1u8; 100 + i * 10 + j]);
        }
    }
    write(&env.temp().join("t.tmp"), &[1u8; 77]);
    decoys(&p);
    age_tree(&p, days_ago(40));
    let cap = 5;
    let (out, rows) = run_limits(&env, ScanLimits { item_cap: cap, top_n: 30 });
    assert!(out.truncated, "상한을 넘었다");
    assert!(rows.len() <= cap, "{} 행: {rows:#?}", rows.len());
    assert_eq!(out.rows_written, rows.len());
    assert_eq!(out.category_bytes.iter().sum::<u64>(), tree_bytes(&p), "두 번 세지도 잃지도 않는다");
    let regen = out.category_bytes[Category::ALL.iter().position(|c| *c == Category::Regenerable).unwrap()];
    assert_eq!(regen, 77, "넘친 임시 항목은 분류 합계에만");
}

// =====================================================================================================================
// 화면용 짧은 경로(R3-D9) — IF-09 응답
// =====================================================================================================================

struct NoRoots;

impl SyncRootSource for NoRoots {
    fn read(&self) -> Result<SyncRootRead, EnumError> {
        Ok(SyncRootRead::default())
    }
}

fn call(svc: &StorageService, text: &str) -> Result<Value, CoreError> {
    let req = StorageRequest::decode(text).unwrap().unwrap();
    handler::handle(svc, req.command, now())
}

fn ok(svc: &StorageService, text: &str) -> Value {
    call(svc, text).unwrap_or_else(|e| panic!("{text} -> {e}"))
}

fn wait_idle(svc: &StorageService) {
    let t = Instant::now();
    while svc.running_job().is_some() {
        assert!(t.elapsed() < Duration::from_secs(60), "작업이 끝나지 않음");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

fn by_full<'a>(items: &'a [Value], key: &str, p: &Path) -> &'a Value {
    let want = p.to_str().unwrap().to_lowercase();
    items.iter().find(|x| s(x, key).is_some_and(|v| v.to_lowercase() == want)).unwrap_or_else(|| panic!("없음 {want}: {items:#?}"))
}

#[test]
fn d9_short_paths_in_items_and_quarantine_list() {
    let env = Env::new("d9-short");
    let p = env.profile().to_path_buf();
    let t = env.temp().to_path_buf();
    write(&t.join("old.tmp"), &[1u8; 700]);
    let proj = p.join("프로젝트");
    write(&proj.join("package.json"), b"{}");
    write(&proj.join("node_modules").join("m.js"), &[3u8; 300]);
    age_tree(&p, days_ago(40));
    let svc = StorageService::new(StorageConfig::new(env.home.clone(), env.roots(), Arc::new(NoRoots)));
    let v = ok(&svc, r#"{"v":1,"id":1,"cmd":"storage.scan","args":{"scope":"profile_large"}}"#);
    let sid = v.get("scan_id").and_then(Value::as_i64).unwrap();
    wait_idle(&svc);
    let page = ok(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.items","args":{{"scan_id":{sid},"limit":500}}}}"#));
    let items = page.get("items").and_then(Value::as_array).cloned().unwrap();
    let nm = by_full(&items, "display_path", &proj.join("node_modules"));
    assert_eq!((s(nm, "short_path"), s(nm, "root_label")), (Some(r"프로필\프로젝트\node_modules"), Some(LABEL_PROFILE)), "{nm:?}");
    let tmp = by_full(&items, "display_path", &t.join("old.tmp"));
    assert_eq!((s(tmp, "short_path"), s(tmp, "root_label")), (Some(r"%TEMP%\old.tmp"), Some(LABEL_TEMP)), "임시 폴더는 프로필보다 안쪽 루트");
    for it in &items {
        let (full, short) = (s(it, "display_path").unwrap(), s(it, "short_path").unwrap());
        assert!(short.starts_with(LABEL_PROFILE) || short.starts_with(LABEL_TEMP) || short == full, "{it:?}");
        assert!(full.to_lowercase().ends_with(&short.rsplit('\\').next().unwrap().to_lowercase()), "끝 이름은 같다: {it:?}");
    }
    // 격리 이동 → 원장 목록의 짧은 원래 경로 → 복원 뒤 짧은 복원 위치
    let vault = env.tree.join("vault");
    svc.set_quarantine_root(vault.to_str().unwrap(), true, now()).unwrap();
    let nm_id = nm.get("id").and_then(Value::as_i64).unwrap();
    let pv = ok(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.preview","args":{{"scan_id":{sid},"item_ids":[{nm_id}]}}}}"#));
    let tok = s(&pv, "token").unwrap().to_owned();
    ok(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.execute","args":{{"token":"{tok}"}}}}"#));
    wait_idle(&svc);
    assert!(!proj.join("node_modules").exists(), "격리 이동(제품 기능)");
    let list = ok(&svc, r#"{"v":1,"id":1,"cmd":"quarantine.list"}"#);
    let rows = list.get("rows").and_then(Value::as_array).cloned().unwrap();
    let r = by_full(&rows, "original_path", &proj.join("node_modules"));
    assert_eq!((s(r, "short_original_path"), s(r, "root_label")), (Some(r"프로필\프로젝트\node_modules"), Some(LABEL_PROFILE)), "{r:?}");
    assert!(r.get("short_restore_path").is_some_and(Value::is_null), "복원 전 = null");
    // 원래 자리에 새 폴더가 생겨 있으면 다른 이름으로 복원한다(restore_path 가 생김) — 그 위치도 짧게
    write(&proj.join("node_modules").join("new.js"), b"x");
    let lid = r.get("ledger_id").and_then(Value::as_i64).unwrap();
    let rs = ok(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"quarantine.restore","args":{{"ledger_id":{lid}}}}}"#));
    let restored_at = s(&rs, "restore_path").unwrap().to_owned();
    assert!(Path::new(&restored_at).join("m.js").exists(), "다른 이름으로 복원: {rs:?}");
    let list = ok(&svc, r#"{"v":1,"id":1,"cmd":"quarantine.list"}"#);
    let rows = list.get("rows").and_then(Value::as_array).cloned().unwrap();
    let r = by_full(&rows, "original_path", &proj.join("node_modules"));
    let short = s(r, "short_restore_path").unwrap_or_else(|| panic!("{r:?}"));
    let name = Path::new(&restored_at).file_name().unwrap().to_str().unwrap();
    assert_eq!(short, format!(r"프로필\프로젝트\{name}"), "{r:?}");
}
