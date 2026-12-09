//! 시험 격리 (03 §8.2 #1~2, RG5) — 실제 운영 폴더는 경로 계산만 하고 만들지도 열지도 않는다.

mod common;

use pcdeck_core::db::{Database, DbError, isolation};
use pcdeck_core::home::{
    DataHome, HomeError, KnownFolder, MapEnv, ProtectedRoots, RunMode, known_folder_path,
};
use std::path::PathBuf;

fn resolve_test(home: impl Into<std::ffi::OsString>) -> Result<DataHome, HomeError> {
    let env = MapEnv::default().with("PCDECK_HOME", home);
    DataHome::resolve(RunMode::Test, &env, ProtectedRoots::from_os().unwrap())
}

fn local() -> PathBuf {
    known_folder_path(KnownFolder::LocalAppData).unwrap()
}

#[test]
fn test_mode_without_home_is_refused_with_way_out() {
    let err = DataHome::resolve(RunMode::Test, &MapEnv::default(), ProtectedRoots::from_os().unwrap())
        .unwrap_err();
    assert_eq!(err, HomeError::TestModeWithoutHome);
    let text = err.to_string();
    assert!(text.contains("PCDECK_HOME") && text.contains("To fix") && text.contains("$env:PCDECK_HOME"));
    assert_eq!(resolve_test("").unwrap_err(), HomeError::TestModeWithoutHome);
}

#[test]
fn relative_home_is_refused() {
    assert_eq!(resolve_test(r"pcdeck-test").unwrap_err(), HomeError::HomeNotAbsolute);
    assert_eq!(resolve_test(r"..\x").unwrap_err(), HomeError::HomeNotAbsolute);
}

#[test]
fn production_and_protected_paths_are_refused() {
    let local = local();
    let roaming = known_folder_path(KnownFolder::RoamingAppData).unwrap();
    let profile = known_folder_path(KnownFolder::Profile).unwrap();
    let cases: Vec<PathBuf> = vec![
        local.join("pcdeck"),                                     // 운영 폴더 그대로
        local.join("pcdeck").join("sub"),                         // 안쪽
        local.join("PCDECK"),                                     // 대소문자
        PathBuf::from(local.join("pcdeck").to_string_lossy().replace('\\', "/")), // 슬래시
        local.join("x").join("..").join("pcdeck"),                // .. 우회
        local.join("Temp").join("..").join("pcdeck"),             // Temp 에서 올라가기
        local.clone(),                                            // 조상(LocalAppData 전체)
        roaming.join("pcdeck"),
        profile.join(".claude"),
        profile.join(".claude").join("projects"),
        profile.clone(),                                          // 프로필 자체
        profile.parent().unwrap().to_path_buf(),                  // 프로필의 조상
    ];
    for case in cases {
        let got = resolve_test(case.as_os_str());
        assert!(
            matches!(got, Err(HomeError::HomeIsProtected)),
            "거부해야 함: {} → {:?}",
            case.display(),
            got.map(|h| h.root().to_path_buf())
        );
    }
}

#[test]
fn temp_home_is_accepted_and_not_created_by_resolve() {
    let dir = common::fresh_dir("accept");
    let home = resolve_test(dir.as_os_str()).unwrap();
    assert_eq!(home.root(), dir.as_path());
    assert_eq!(home.mode(), RunMode::Test);
    assert!(!dir.exists(), "resolve 는 폴더를 만들지 않는다");
}

#[test]
fn production_mode_with_home_set_is_refused() {
    let env = MapEnv::default().with("PCDECK_HOME", std::env::temp_dir().into_os_string());
    let err = DataHome::resolve(RunMode::Production, &env, ProtectedRoots::from_os().unwrap()).unwrap_err();
    assert_eq!(err, HomeError::HomeSetInProduction);
    assert!(err.to_string().contains("To fix"));
}

#[test]
fn production_path_is_computed_from_known_folder_without_creating_it() {
    let prod = local().join("pcdeck");
    let existed_before = prod.exists();
    let home = DataHome::resolve(RunMode::Production, &MapEnv::default(), ProtectedRoots::from_os().unwrap())
        .unwrap();
    assert_eq!(home.root(), prod.as_path());
    // 시험은 운영 DB 를 열지 않는다 — 경로만 확인
    assert_eq!(prod.exists(), existed_before, "경로 계산이 운영 폴더를 만들면 안 된다");
}

#[test]
fn guard_refuses_production_db_path_in_test_mode() {
    let home = common::test_home("guard");
    let prod_db = local().join("pcdeck").join("pcdeck.db");
    assert_eq!(home.guard_path(&prod_db).unwrap_err(), HomeError::ProductionPathInTestMode);
    assert!(home.guard_path(&home.db_path()).is_ok());
}

#[test]
fn run_mode_detection() {
    let none = MapEnv::default();
    assert_eq!(RunMode::detect(["pcdeck.exe"], &none), RunMode::Production);
    assert_eq!(RunMode::detect(["pcdeck.exe", "--test-mode"], &none), RunMode::Test);
    let env = MapEnv::default().with("PCDECK_TEST_MODE", "1");
    assert_eq!(RunMode::detect(["pcdeck.exe"], &env), RunMode::Test);
    let env0 = MapEnv::default().with("PCDECK_TEST_MODE", "0");
    assert_eq!(RunMode::detect(["pcdeck.exe"], &env0), RunMode::Production);
}

#[test]
fn new_test_db_carries_marker() {
    let db = common::open_test_db("marker");
    assert!(isolation::has_marker(db.conn()).unwrap());
    assert!(db.home().db_path().starts_with(std::env::temp_dir()));
}

#[test]
fn existing_db_without_marker_is_refused_in_test_mode() {
    let home = common::test_home("unmarked");
    {
        let db = Database::open(&home, "0.1.0-test", 1).unwrap();
        // 운영 DB 사본을 흉내: 표식 값을 지운다(행은 남김)
        db.conn()
            .execute("UPDATE settings SET value = '0' WHERE setting_key = ?1", [isolation::TEST_MARKER_KEY])
            .unwrap();
    }
    match Database::open(&home, "0.1.0-test", 2) {
        Err(DbError::UnmarkedDbInTestMode) => {}
        Err(other) => panic!("UnmarkedDbInTestMode 이어야 함: {other}"),
        Ok(_) => panic!("열리면 안 됨"),
    }
}
