//! R3-D7 회귀 시험 — T7B-D1(AC-18 시험 폴더 한정) · O-1(시작 점검 = 존재·크기만, 돌아가며 해시 커서 영속).
//!
//! 진입점은 IF-09 계층(화면 문자열 → `handler` → `StorageService`)과 `StorageService` 의 시작·예약 함수. 파일 작업은 전부
//! `%TEMP%\pcdeck-r3\<실행ID>\` 시험 트리 안. "실제 OneDrive" 는 트리 안의 시험 트리 **밖 자리**(`<트리>\realsync` — 주입
//! 프로필 밖이라 제품이 보기에 시험 트리 밖)로 대신하고, 동기화 루트 원천은 그 폴더 하나를 돌려주는 가짜 레지스트리다. 속성 쓰기는
//! 가짜 파일 시스템(덮어쓰기 표 — 실제 속성은 바꾸지 않음)이 받는다. 이 시험은 아무것도 지우거나 옮기지 않는다(격리는 제품 기능).

#[path = "storage_ac_support.rs"]
mod ac;

use ac::*;
use pcdeck_core::cloud::fs::{ClientProbe, CloudFs, WinCloudFs};
use pcdeck_core::error::ErrorCode;
use pcdeck_core::json::Value;
use pcdeck_core::settings::defs::{QUARANTINE_CHECK_STATE_KEY, def};
use pcdeck_core::storage::fsops::FsError;
use pcdeck_core::storage::fsops::read::{HandleInfo, Visit, WalkEvent, WalkSummary};
use pcdeck_core::storage::job::{CHECK_INTERVAL_MS, CHECK_RETRY_MS, StorageConfig, StorageService, persisted_check_state};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const PERSONAL: &str = "OneDrive!S-1-5-21-1-2-3-1001!Personal";

/// 실제 파일 시스템으로 걷고 읽되 속성 쓰기는 표에만 남긴다.
#[derive(Default)]
struct OverlayCloud {
    writes: Mutex<BTreeMap<String, u32>>,
}

impl CloudFs for OverlayCloud {
    fn walk(&self, root: &Path, visit: &mut dyn FnMut(WalkEvent<'_>) -> Visit) -> Result<WalkSummary, FsError> {
        WinCloudFs.walk(root, visit)
    }
    fn stat(&self, path: &Path) -> Result<HandleInfo, FsError> {
        WinCloudFs.stat(path)
    }
    fn set_attributes(&self, path: &Path, attributes: u32) -> Result<(), FsError> {
        self.writes.lock().unwrap().insert(path.to_string_lossy().into_owned(), attributes);
        Ok(())
    }
}

struct Running;

impl ClientProbe for Running {
    fn is_running(&self, _exe: &str) -> Result<bool, i64> {
        Ok(true)
    }
}

struct Rig {
    env: Env,
    sync_root: PathBuf,
    folder: PathBuf,
    other: PathBuf,
    cloud: Arc<OverlayCloud>,
}

fn rig(name: &str) -> Rig {
    let env = Env::new(name);
    let sync_root = env.tree.join("realsync");
    let folder = sync_root.join("pcdeck-ac18-test-x");
    let other = sync_root.join("다른 문서");
    for k in 0..3 {
        write(&folder.join(format!("a{k}.bin")), &vec![b'a'; 4096]);
        write(&other.join(format!("b{k}.bin")), &vec![b'b'; 4096]);
    }
    Rig { env, sync_root, folder, other, cloud: Arc::new(OverlayCloud::default()) }
}

fn config(r: &Rig) -> StorageConfig {
    let mut c = StorageConfig::new(r.env.home.clone(), r.env.roots(), Arc::new(FixedRoots(vec![(PERSONAL.into(), r.sync_root.clone())])));
    c.cloud_fs = r.cloud.clone();
    c.client_probe = Arc::new(Running);
    c
}

fn under(p: &str, root: &Path) -> bool {
    p.to_uppercase().starts_with(&root.to_string_lossy().to_uppercase())
}

// =====================================================================================================================
// T7B-D1
// =====================================================================================================================

/// 시험 폴더는 등록 동기화 루트 안이어야 하고(루트 자신·루트 밖·없는 원천이면 거부) 주입 모드에서만 받는다.
#[test]
fn d1_test_folder_must_be_inside_a_sync_root_and_injected_mode_only() {
    let r = rig("d7-d1-start");
    let mut ok_cfg = config(&r);
    assert!(ok_cfg.limit_cloud_to_test_folder(&r.folder).is_ok());
    assert!(ok_cfg.cloud_target_limit.is_some());
    for bad in [r.sync_root.clone(), r.env.tree.join("밖"), r.env.profile().join("x")] {
        let mut c = config(&r);
        let e = c.limit_cloud_to_test_folder(&bad).unwrap_err();
        assert!(e.contains("sync root"), "{e}");
        assert!(c.cloud_target_limit.is_none(), "거부면 한정도 없음(앱은 시작 거부)");
    }
    // 원천이 비어 있으면(OneDrive 없음) 거부
    let mut c = StorageConfig::new(r.env.home.clone(), r.env.roots(), Arc::new(FixedRoots(Vec::new())));
    assert!(c.limit_cloud_to_test_folder(&r.folder).is_err());
    // 주입 모드가 아니면 거부(C-1 실제 읽기 전용 루트)
    let real = pcdeck_core::storage::roots::StorageRoots::resolve_os(pcdeck_core::home::RunMode::Test, true, r.env.home.root()).unwrap();
    let mut c = StorageConfig::new(r.env.home.clone(), real, Arc::new(FixedRoots(vec![(PERSONAL.into(), r.sync_root.clone())])));
    assert!(c.limit_cloud_to_test_folder(&r.folder).unwrap_err().contains("injection mode"));
}

/// 한정이 있으면 `cloud.roots` 는 실제 원천의 루트를 보여 주고, `cloud.preview` 는 시험 폴더 안만 받으며(그 밖 = `NOT_UNDER_ROOT`,
/// 루트 자신 포함), `cloud.apply` 는 시험 폴더 파일에만 쓴다. 대조: 한정이 없으면 같은 루트의 다른 폴더 미리보기가 된다.
#[test]
fn d1_preview_and_apply_are_confined_to_the_test_folder() {
    let r = rig("d7-d1-confine");
    let mut cfg = config(&r);
    cfg.limit_cloud_to_test_folder(&r.folder).unwrap();
    let svc = StorageService::new(cfg);
    let roots = ok(&svc, &req0("cloud.roots"));
    let list = roots.get("roots").and_then(Value::as_array).cloned().unwrap_or_else(|| roots.as_array().cloned().unwrap_or_default());
    assert_eq!(list.len(), 1, "{roots:?}");
    let rid = i(&list[0], "id");
    let pv = |p: &Path| call(&svc, &req("cloud.preview", &format!(r#"{{"root_id":{rid},"path":{}}}"#, jp(p))));
    for outside in [&r.other, &r.sync_root, &r.env.tree.join("밖")] {
        assert_eq!(pv(outside).unwrap_err().code, ErrorCode::NotUnderRoot, "{outside:?}");
    }
    let inside = pv(&r.folder).unwrap();
    assert_eq!(i(&inside, "files_matched"), 3, "{inside:?}");
    let token = s(&inside, "token").unwrap().to_owned();
    let applied = ok(&svc, &req("cloud.apply", &format!(r#"{{"token":{}}}"#, js(&token))));
    assert!(i(&applied, "action_id") > 0, "{applied:?}");
    let writes = r.cloud.writes.lock().unwrap().clone();
    assert_eq!(writes.len(), 3, "{writes:?}");
    assert!(writes.keys().all(|p| under(p, &r.folder)), "시험 폴더 밖 쓰기 0: {writes:?}");

    // 대조군 — 같은 구성에서 한정만 없으면 같은 루트의 다른 폴더도 미리보기가 된다(위 거부가 한정 때문임을 보인다)
    let r2 = rig("d7-d1-control");
    let svc2 = StorageService::new(config(&r2));
    let rl2 = ok(&svc2, &req0("cloud.roots"));
    let l2 = rl2.get("roots").and_then(Value::as_array).cloned().unwrap_or_else(|| rl2.as_array().cloned().unwrap_or_default());
    let rid2 = i(&l2[0], "id");
    let v = ok(&svc2, &req("cloud.preview", &format!(r#"{{"root_id":{rid2},"path":{}}}"#, jp(&r2.other))));
    assert_eq!(i(&v, "files_matched"), 3);
}

/// 주입 모드의 `rules` 스캔은 시험 트리 밖 동기화 루트를 걷지 않는다(실제 OneDrive 전체 열거 금지). 대조: 시험 트리(주입 프로필)
/// 안 동기화 루트는 그대로 `cloud_local_copy` 항목으로 나온다.
#[test]
fn d1_rules_scan_never_walks_a_sync_root_outside_the_test_tree() {
    let r = rig("d7-d1-scan");
    let mut cfg = config(&r);
    cfg.limit_cloud_to_test_folder(&r.folder).unwrap();
    let svc = StorageService::new(cfg);
    let _ = ok(&svc, &req0("cloud.roots"));
    let sid = scan(&svc, "rules");
    let its = items(&svc, sid);
    assert!(
        its.iter().all(|it| s(it, "display_path").is_none_or(|p| !under(p, &r.sync_root))),
        "시험 트리 밖 동기화 루트 항목 0: {its:?}"
    );

    // 대조군: 주입 프로필 안 동기화 루트
    let env = Env::new("d7-d1-scan-control");
    let inside = env.profile().join("OneDrive");
    write(&inside.join("사진.bin"), &vec![b'c'; 8192]);
    let mut c = StorageConfig::new(env.home.clone(), env.roots(), Arc::new(FixedRoots(vec![(PERSONAL.into(), inside.clone())])));
    c.client_probe = Arc::new(Running);
    let svc = StorageService::new(c);
    let _ = ok(&svc, &req0("cloud.roots"));
    let sid = scan(&svc, "rules");
    let its = items(&svc, sid);
    let it = at(&its, &inside);
    assert_eq!(s(it, "category"), Some("cloud_local_copy"), "{it:?}");
}

// =====================================================================================================================
// O-1
// =====================================================================================================================

/// 빌드 산출물 폴더(오래된 — `profile_large` 격리 제안 항목). storage_ac_vault 의 것과 같은 모양.
fn build_dir(env: &Env, proj: &str, files: usize) -> PathBuf {
    let p = env.profile().join(proj);
    write(&p.join("package.json"), b"{}");
    let d = p.join("dist");
    fill(&d.join("하위"), files);
    write(&d.join("루트 파일.txt"), "한글 내용".repeat(30).as_bytes());
    age_tree(&p, days_ago(40));
    d
}

/// 시작 점검은 해시를 하지 않는다: 같은 크기 내용 변조는 시작에서 0, 크기가 바뀐 변조·없어진 격리본은 시작에서 바로 잡힌다.
/// 같은 크기 변조는 화면 [점검](돌아가며 해시)이 잡는다(AC-16 경로 그대로).
#[test]
fn o1_startup_check_is_existence_and_size_only() {
    let env = Env::new("d7-o1-size");
    let svc = service(&env);
    set_vault(&svc, &env);
    let dirs: Vec<PathBuf> = (1..=3).map(|k| build_dir(&env, &format!("p{k}"), 2 + k)).collect();
    let lids: Vec<i64> = dirs.iter().map(|d| quarantine_one(&svc, &env, d)).collect();
    let payload = |lid: i64| ledger_row(&env, lid).payload_path();
    // (a) 같은 크기 변조 — 수정 시각까지 되돌림
    let same = payload(lids[0]).join("루트 파일.txt");
    let mt = std::fs::metadata(&same).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let len = std::fs::metadata(&same).unwrap().len() as usize;
    std::fs::write(&same, vec![b'X'; len]).unwrap();
    set_mtime(&same, mt);
    // (b) 크기 변조 — 1바이트 덧붙임
    let grown = payload(lids[1]).join("루트 파일.txt");
    let mut body = std::fs::read(&grown).unwrap();
    body.push(b'!');
    std::fs::write(&grown, body).unwrap();

    let fresh = service(&env);
    let rep = fresh.startup(now());
    let c = rep.check.expect("시작 점검");
    assert_eq!(c.hashed_bytes, 0, "시작 점검은 해시 0: {c:?}");
    assert_eq!((c.hash_mismatch, c.missing_file), (1, 0), "크기 변조만 시작에서 잡힘: {c:?}");
    assert_eq!(c.details.iter().map(|d| d.ledger_id).collect::<Vec<_>>(), vec![lids[1]]);
    // 화면 [점검] = 돌아가며 해시 1회 → 같은 크기 변조도 잡힌다
    let chk = ok(&fresh, &req0("quarantine.check"));
    assert_eq!(i(&chk, "hash_mismatch"), 2, "{chk:?}");
}

/// 돌아가며 해시 커서·마지막 순환 시각은 DB 에 영속한다: 다음 실행(새 서비스)의 점검이 저장된 커서에서 이어 가고, 24시간 시계도
/// 재시작을 넘어 이어진다(첫 시작 = 지금부터 24시간, 순환이 24시간 넘게 밀렸으면 시작 10분 뒤).
#[test]
fn o1_rotation_cursor_and_clock_survive_restarts() {
    let env = Env::new("d7-o1-cursor");
    let svc = service(&env);
    set_vault(&svc, &env);
    let dirs: Vec<PathBuf> = (1..=2).map(|k| build_dir(&env, &format!("q{k}"), 2)).collect();
    let lids: Vec<i64> = dirs.iter().map(|d| quarantine_one(&svc, &env, d)).collect();
    assert_eq!(persisted_check_state(env.db.conn()), (0, None), "아직 상태 없음");

    // 첫 시작: 해시 0, 시계 시작(= 지금), 다음 순환 = 24시간 뒤
    let t0 = now();
    let s1 = service(&env);
    let rep = s1.startup(t0);
    assert_eq!(rep.check.unwrap().hashed_bytes, 0);
    assert_eq!(persisted_check_state(env.db.conn()), (0, Some(t0)));
    assert_eq!(s1.schedule().0, Some(t0 + CHECK_INTERVAL_MS));

    // 저장된 커서 = 첫 행 → 새 서비스의 화면 점검은 둘째 행만 해시하고 한 바퀴를 마쳐 커서 0
    env.db
        .conn()
        .execute("UPDATE settings SET value = ?2 WHERE setting_key = ?1", rusqlite::params![QUARANTINE_CHECK_STATE_KEY, format!("{}:{t0}", lids[0])])
        .unwrap();
    let second_size = ledger_row(&env, lids[1]).size_bytes;
    let s2 = service(&env);
    let chk = ok(&s2, &req0("quarantine.check"));
    assert_eq!(i(&chk, "hashed_bytes"), second_size, "저장된 커서 다음 행부터: {chk:?}");
    assert_eq!(persisted_check_state(env.db.conn()), (0, Some(t0)), "화면 점검은 커서만 — 24시간 시계는 그대로");

    // 예약 순환은 커서와 시계를 함께 쓴다
    let t1 = t0 + 3_600_000;
    s2.force_check_due(t1);
    let due = s2.run_due(t1);
    assert!(due.check.is_some_and(|c| c.hashed_bytes > 0));
    assert_eq!(persisted_check_state(env.db.conn()).1, Some(t1));

    // 재시작: 마지막 순환 + 24시간에 다음 예약(재시작이 시계를 되돌리지 않는다)
    let s3 = service(&env);
    s3.startup(t1 + 60_000);
    assert_eq!(s3.schedule().0, Some(t1 + CHECK_INTERVAL_MS));
    // 24시간 넘게 지나 시작: 바로가 아니라 시작 10분 뒤
    let late = t1 + 2 * CHECK_INTERVAL_MS;
    let s4 = service(&env);
    s4.startup(late);
    assert_eq!(s4.schedule().0, Some(late + CHECK_RETRY_MS));
}

/// 내부 키는 설정 목록·`config.set` 에 나오지 않고(사용자 설정이 아님), 깨진 값은 처음 상태로 읽는다(건너뛰지 않는 쪽).
#[test]
fn o1_internal_key_is_not_a_user_setting_and_bad_values_reset_to_start() {
    let d = def(QUARANTINE_CHECK_STATE_KEY).expect("def() 는 찾는다");
    assert!(!d.user_settable);
    assert!(!pcdeck_core::settings::DEFS.iter().any(|x| x.key == QUARANTINE_CHECK_STATE_KEY), "설정 목록 밖");
    assert!((d.validate)("12:1700000000000").is_ok() && (d.validate)("").is_ok());
    for bad in ["x", "1:", ":2", "-1:2", "1:2:3", "1;2"] {
        assert!((d.validate)(bad).is_err(), "{bad}");
    }
    let env = Env::new("d7-o1-bad");
    assert!(pcdeck_core::settings::store::set(env.db.conn(), QUARANTINE_CHECK_STATE_KEY, "1:2", now()).is_err(), "config.set 거부");
    env.db
        .conn()
        .execute(
            "INSERT INTO settings (setting_key, value, updated_at_ms, consumer) VALUES (?1, 'garbage', 1, 'storage_engine')",
            [QUARANTINE_CHECK_STATE_KEY],
        )
        .unwrap();
    assert_eq!(persisted_check_state(env.db.conn()), (0, None));
    let (_, issues) = pcdeck_core::settings::store::load(env.db.conn()).unwrap();
    assert!(issues.iter().all(|x| !format!("{x:?}").contains(QUARANTINE_CHECK_STATE_KEY)), "모르는 키로 보고하지 않음: {issues:?}");
}
