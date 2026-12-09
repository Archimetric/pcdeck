//! 안전 모드 파일(`run-state.txt`) — 시험 홈에서만 (RG5). 판정 규칙 자체는 `safemode::state` 단위 시험.

mod common;

use pcdeck_core::home::{DataHome, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::safemode::{FILE_NAME, SAFE_MODE_EXPIRY_MS, SafeModeFile};

fn home() -> DataHome {
    common::test_home("safemode")
}

/// AC-04 판정 경로를 파일로: 3번 비정상(표식 남김) -> 4번째 시작이 안전 모드 -> 해제 -> 다음 시작 보통.
#[test]
fn ac04_file_roundtrip_enter_clear_normal() {
    let h = home();
    let f = SafeModeFile::for_home(&h).unwrap();
    assert!(!f.path().exists());
    let t0 = 5_000_000;
    for (i, pid) in [100u32, 101, 102].into_iter().enumerate() {
        let (o, w) = f.start(t0 + i as i64 * 20_000, pid);
        w.unwrap();
        assert!(!o.safe_mode, "{i}");
        // 정상 종료 경로를 타지 않음 = 비정상 종료
    }
    let (o, w) = f.start(t0 + 60_000, 103);
    w.unwrap();
    assert!(o.safe_mode && o.entered_now && o.crashes_in_window == 3, "{o:?}");
    let st = f.status();
    assert!(st.active);
    assert_eq!(st.expires_at_ms, Some(t0 + 60_000 + SAFE_MODE_EXPIRY_MS));

    // 안전 모드 실행을 정상 종료 -> 다음 시작도 안전 모드(사용자가 풀어야 함)
    f.clean_exit(103).unwrap();
    let (o, _) = f.start(t0 + 70_000, 104);
    assert!(o.safe_mode && !o.entered_now && !o.previous_crashed);

    // 해제 (트레이·safemode.clear 공통 경로) -> 이번 실행은 그대로, 정상 종료 뒤 다음 시작에 막대
    assert!(f.clear().unwrap());
    assert!(!f.status().active);
    assert!(!f.clear().unwrap(), "두 번째 해제는 was_active=false");
    f.clean_exit(104).unwrap();
    let (o, _) = f.start(t0 + 80_000, 105);
    assert!(!o.safe_mode && !o.previous_crashed);
    let text = std::fs::read_to_string(f.path()).unwrap();
    assert!(text.contains("running=105:"), "{text}");
    assert!(!h.root().join(format!("{FILE_NAME}.tmp")).exists(), "임시 파일은 이름 바꾸기로 사라진다");
}

#[test]
fn corrupt_or_unreadable_file_starts_normally() {
    let h = home();
    let f = SafeModeFile::for_home(&h).unwrap();
    std::fs::create_dir_all(h.root()).unwrap();
    std::fs::write(f.path(), [0xff, 0xfe, 0x00, b'\n', b'x']).unwrap();
    let (o, w) = f.start(1, 1);
    w.unwrap();
    assert!(!o.safe_mode && !o.previous_crashed);
}

/// 시험 모드에서 운영 폴더 경로는 거부 (03 §8.2) — PCDECK_HOME 이 프로필 폴더면 home 단계에서 이미 거부된다.
#[test]
fn test_mode_never_touches_production_folder() {
    let profile = std::env::var_os("USERPROFILE").unwrap();
    let env = MapEnv::default().with("PCDECK_HOME", profile);
    assert!(DataHome::resolve(RunMode::Test, &env, ProtectedRoots::from_os().unwrap()).is_err());
}
