//! 설정 — 기본값·검사·알 수 없는 키·IF-08 ack.

mod common;

use pcdeck_core::db::isolation::TEST_MARKER_KEY;
use pcdeck_core::error::ErrorCode;
use pcdeck_core::settings::{
    AckOutcome, ApplyState, PresentationMode, SettingError, SettingIssue, Settings, store,
};

#[test]
fn defaults_match_r1_decisions() {
    let s = Settings::default();
    assert!(s.capture_exclude, "F-D13: 캡처 제외 기본 켜짐");
    assert_eq!(s.presentation_mode, PresentationMode::Off);
    assert!(!s.bar_show_disk, "F-D17: 디스크 칩 기본 꺼짐");
    assert_eq!(s.sample_interval_sec, 60);
    assert_eq!(s.self_memory_limit_mib, 100, "F-D2");
    assert!(!s.telemetry_enabled);
    assert!(s.presentation_apps.is_empty());
}

#[test]
fn empty_db_shows_defaults_without_state() {
    let db = common::open_test_db("set-defaults");
    let entries = store::entries(db.conn()).unwrap();
    assert_eq!(entries.len(), pcdeck_core::settings::DEFS.len());
    assert!(entries.iter().all(|e| e.is_default && e.state.is_none()));
    assert!(entries.iter().all(|e| e.key != TEST_MARKER_KEY), "시험 표식은 설정 목록에 안 보인다");
    let (s, issues) = store::load(db.conn()).unwrap();
    assert_eq!(s, Settings::default());
    assert!(issues.is_empty(), "시험 표식은 '모르는 키' 로 보고하지 않는다: {issues:?}");
}

#[test]
fn set_then_ack_flow() {
    let mut db = common::open_test_db("set-ack");
    let e = store::set(db.conn(), "capture_exclude", "0", 10).unwrap();
    assert_eq!(e.state, Some(ApplyState::Pending), "ack 전 = 저장됨, 적용 대기 (F-00.12)");
    assert_eq!(e.consumer, "bar_window");
    assert!(!store::load(db.conn()).unwrap().0.capture_exclude);

    assert!(matches!(
        store::ack(db.conn_mut(), "capture_exclude", "0", "resource_collector", 11),
        Err(SettingError::WrongConsumer)
    ));
    assert_eq!(store::ack(db.conn_mut(), "capture_exclude", "1", "bar_window", 12).unwrap(), AckOutcome::Mismatch);
    assert_eq!(store::entry(db.conn(), "capture_exclude").unwrap().state, Some(ApplyState::Pending));

    assert_eq!(store::ack(db.conn_mut(), "capture_exclude", "0", "bar_window", 13).unwrap(), AckOutcome::Applied);
    let e = store::entry(db.conn(), "capture_exclude").unwrap();
    assert_eq!(e.state, Some(ApplyState::Applied { at_ms: 13, by: "bar_window".into() }));

    let (kind, actor, detail): (String, String, String) = db
        .conn()
        .query_row("SELECT kind, actor, detail_json FROM event_log ORDER BY id DESC LIMIT 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!((kind.as_str(), actor.as_str()), ("setting_effective", "system"));
    assert_eq!(detail, r#"{"applied_by":"bar_window","setting_key":"capture_exclude"}"#, "값 자체는 담지 않는다");

    // 같은 값 다시 저장 → 적용 상태 유지
    let again = store::set(db.conn(), "capture_exclude", "0", 20).unwrap();
    assert!(matches!(again.state, Some(ApplyState::Applied { .. })));
    // 다른 값 저장 → 다시 대기
    let changed = store::set(db.conn(), "capture_exclude", "1", 21).unwrap();
    assert_eq!(changed.state, Some(ApplyState::Pending));
}

#[test]
fn ack_of_default_creates_applied_row() {
    let mut db = common::open_test_db("ack-default");
    assert_eq!(store::ack(db.conn_mut(), "sample_interval_sec", "60", "resource_collector", 5).unwrap(), AckOutcome::Applied);
    let e = store::entry(db.conn(), "sample_interval_sec").unwrap();
    assert!(!e.is_default);
    assert!(matches!(e.state, Some(ApplyState::Applied { at_ms: 5, .. })));
}

#[test]
fn unknown_readonly_and_invalid_values_are_rejected() {
    let db = common::open_test_db("set-reject");
    let c = db.conn();
    assert!(matches!(store::set(c, "no_such_key", "1", 1), Err(SettingError::UnknownKey)));
    assert!(matches!(store::set(c, TEST_MARKER_KEY, "1", 1), Err(SettingError::UnknownKey)));
    // R6 S4: `update_check_enabled` 는 이제 등록된 키(0/1 만), 내부 키 `update_highest_verified` 는 고정 키로 거부
    assert!(matches!(store::set(c, "update_check_enabled", "2", 1), Err(SettingError::InvalidValue(_))));
    assert!(matches!(store::set(c, "update_highest_verified", "9.9.9", 1), Err(SettingError::ReadOnlyKey)));
    assert!(matches!(store::set(c, "telemetry_enabled", "1", 1), Err(SettingError::ReadOnlyKey)));
    assert!(matches!(store::set(c, "telemetry_enabled", "0", 1), Err(SettingError::ReadOnlyKey)));
    assert!(matches!(store::set(c, "self_memory_limit_mib", "200", 1), Err(SettingError::ReadOnlyKey)));
    let bad: &[(&str, &str)] = &[
        ("bar_show_disk", "2"),
        ("bar_show_disk", "true"),
        ("bar_show_disk", ""),
        ("capture_exclude", " 1"),
        ("presentation_mode", "ON"),
        ("presentation_mode", "auto"),
        ("bar_shape", "square"), // R7 S6: "strip" 은 이제 받는다(F-14.1)
        // R-047 알약 크기·가로 위치
        ("bar_width_dip", "79"),
        ("bar_width_dip", "901"),
        ("bar_width_dip", "0360"),
        ("bar_width_dip", ""),
        ("bar_height_dip", "17"),
        ("bar_height_dip", "41"),
        ("bar_height_dip", "28.0"),
        ("bar_center_permille", "1001"),
        ("bar_center_permille", "-1"),
        ("bar_center_permille", "050"),
        ("sample_interval_sec", "5"),
        ("sample_interval_sec", "3601"),
        ("sample_interval_sec", "060"),
        ("sample_interval_sec", "+60"),
        ("sample_interval_sec", "60.0"),
        ("sample_interval_sec", "99999999999999999999"),
        ("sample_interval_sec", ""),
        ("presentation_apps", "not json"),
        ("presentation_apps", "{}"),
        ("presentation_apps", "[1]"),
        ("presentation_apps", r#"["C:\\Program Files\\Zoom\\Zoom.exe"]"#),
        ("presentation_apps", r#"["a/b.exe"]"#),
        ("presentation_apps", r#"[""]"#),
        ("presentation_apps", r#"["a\u0000.exe"]"#),
        ("presentation_apps", r#"[["nested"]]"#),
    ];
    for (key, value) in bad {
        match store::set(c, key, value, 1) {
            Err(SettingError::InvalidValue(_)) => {}
            other => panic!("{key}={value:?} 는 거부해야 함: {other:?}"),
        }
    }
    let many: Vec<String> = (0..65).map(|i| format!("\"app{i}.exe\"")).collect();
    assert!(matches!(
        store::set(c, "presentation_apps", &format!("[{}]", many.join(",")), 1),
        Err(SettingError::InvalidValue(_))
    ));
    // 아무것도 쓰이지 않았다
    let rows: i64 = c.query_row("SELECT count(*) FROM settings WHERE setting_key <> ?1", [TEST_MARKER_KEY], |r| r.get(0)).unwrap();
    assert_eq!(rows, 0);
    assert_eq!(SettingError::UnknownKey.to_core_error().code, ErrorCode::InvalidRequest);
    assert_eq!(SettingError::ReadOnlyKey.to_core_error().code, ErrorCode::InvalidRequest);
}

#[test]
fn accepted_values() {
    let db = common::open_test_db("set-accept");
    let c = db.conn();
    for (key, value) in [
        ("presentation_mode", "auto_apps"),
        ("sample_interval_sec", "10"),
        ("sample_interval_sec", "3600"),
        ("bar_show_disk", "1"),
        ("presentation_apps", r#"["Zoom.exe","카카오톡.exe"]"#),
        ("bar_width_dip", "80"),
        ("bar_width_dip", "900"),
        ("bar_width_dip", "240"),
        ("bar_height_dip", "18"),
        ("bar_height_dip", "40"),
        ("bar_height_dip", "20"),
        ("bar_center_permille", "0"),
        ("bar_center_permille", "1000"),
        ("bar_center_permille", "731"),
    ] {
        store::set(c, key, value, 1).unwrap_or_else(|e| panic!("{key}={value} 를 받아야 함: {e}"));
    }
    let (s, _) = store::load(c).unwrap();
    assert_eq!(s.bar_size, pcdeck_core::settings::BarSize { width_dip: 240, height_dip: 20, center_permille: 731 }, "R-047 마지막 값");
    let e = store::entry(c, "bar_height_dip").unwrap();
    assert_eq!((e.consumer.as_str(), e.state), ("bar_window", Some(ApplyState::Pending)), "막대가 다시 배치한 뒤 ack");
    assert_eq!(s.presentation_mode, PresentationMode::AutoApps);
    assert_eq!(s.sample_interval_sec, 3600);
    assert!(s.bar_show_disk);
    assert_eq!(s.presentation_apps, vec!["Zoom.exe".to_owned(), "카카오톡.exe".to_owned()]);
}

#[test]
fn bad_stored_rows_fall_back_to_default_and_are_reported() {
    let db = common::open_test_db("set-stored");
    let c = db.conn();
    c.execute_batch(
        "INSERT INTO settings (setting_key, value, updated_at_ms, consumer) VALUES ('sample_interval_sec','1',1,'resource_collector');
         INSERT INTO settings (setting_key, value, updated_at_ms, consumer) VALUES ('future_key','x',1,'someone');
         INSERT INTO settings (setting_key, value, updated_at_ms, consumer) VALUES ('self_memory_limit_mib','500',1,'resource_collector');",
    )
    .unwrap();
    let (s, issues) = store::load(c).unwrap();
    assert_eq!(s.sample_interval_sec, 60);
    assert_eq!(s.self_memory_limit_mib, 100, "DB 를 고쳐도 상한은 100 MiB 고정");
    assert!(issues.contains(&SettingIssue::InvalidStoredValue("sample_interval_sec".into())));
    assert!(issues.contains(&SettingIssue::InvalidStoredValue("self_memory_limit_mib".into())));
    assert!(issues.contains(&SettingIssue::UnknownKey("future_key".into())));
    let still: String = c.query_row("SELECT value FROM settings WHERE setting_key='future_key'", [], |r| r.get(0)).unwrap();
    assert_eq!(still, "x", "모르는 키는 건드리지 않는다");
}

/// R2-T2b: `protected_extra_json` (03 §4.6 — 기본 `[]`, 소비 모듈 작업 모드 엔진). 검사는 판정이 읽는 함수
/// (`protect::user_list::parse`)와 같다 — 저장을 통과한 값은 판정에서 깨지지 않는다.
#[test]
fn protected_extra_json_is_registered_and_validated_like_the_judge() {
    let db = common::open_test_db("set-protected-extra");
    let e = store::entry(db.conn(), "protected_extra_json").unwrap();
    assert_eq!((e.value.as_str(), e.consumer.as_str(), e.is_default), ("[]", "mode_engine", true));
    for good in ["[]", r#"["Code"]"#, r#"[" cursor.exe ","한글앱"]"#] {
        assert!(store::set(db.conn(), "protected_extra_json", good, 1).is_ok(), "{good}");
        assert!(pcdeck_core::protect::user_list::parse(good).is_ok());
    }
    for bad in ["", "{}", "[1]", r#"[""]"#, r#"["C:\a.exe"]"#, r#"["a/b.exe"]"#, "not json"] {
        let err = store::set(db.conn(), "protected_extra_json", bad, 2).unwrap_err();
        assert_eq!(err.to_core_error().code, ErrorCode::InvalidRequest, "{bad}");
        assert!(pcdeck_core::protect::user_list::parse(bad).is_err());
    }
    let many = format!("[{}]", vec!["\"a.exe\""; pcdeck_core::protect::user_list::MAX_ENTRIES + 1].join(","));
    assert!(store::set(db.conn(), "protected_extra_json", &many, 3).is_err());
    let (_, issues) = store::load(db.conn()).unwrap();
    assert!(issues.is_empty(), "이제 아는 키 — '모르는 키' 로 보고하지 않는다: {issues:?}");
}

/// R3-T0: `quarantine_root` (03 §4.6 — 소비 모듈 저장공간 엔진, F-03.12). 기본 = 빈 값(미설정 — 사용자가 고른다, F-D5).
/// 여기 검사는 글자 모양만 — 금지 위치(드라이브 루트·`%TEMP%`·클라우드·네트워크)·이동식 확인은 저장공간 엔진의 ack 단계(R3-T3).
#[test]
fn quarantine_root_is_registered_shape_checked_and_pending_until_storage_acks() {
    let mut db = common::open_test_db("set-quarantine-root");
    let e = store::entry(db.conn(), "quarantine_root").unwrap();
    assert_eq!((e.value.as_str(), e.consumer.as_str(), e.is_default), ("", "storage_engine", true));
    assert!(e.state.is_none());
    let good = [
        r"D:\pcdeck-quarantine",
        r"D:\pcdeck-quarantine\",
        r"e:\보관함\pcdeck-quarantine",
        r"D:\",
        r"\\?\Volume{0a1b2c3d-0000-1111-2222-333344445555}\pcdeck-quarantine",
        r"\\?\Volume{0A1B2C3D-0000-1111-2222-333344445555}\",
        "",
    ];
    for v in good {
        assert!(store::set(db.conn(), "quarantine_root", v, 1).is_ok(), "{v:?} 는 받아야 함");
    }
    let bad = [
        r"relative-folder",
        r"D:folder",
        r"\folder",
        r"\\server\share\q",
        r"\\.\D:\q",
        r"\\?\UNC\server\share",
        r"\\?\Volume{xyz}\q",
        r"D:/pcdeck",
        r"D:\a\..\b",
        r"D:\a\.\b",
        r"D:\a\\b",
        r"D:\a:stream",
        r"D:\a*b",
        r"D:\a?",
        r"D:\끝이점.",
        r"D:\끝이공백 ",
        "D:\\a\u{0007}b",
    ];
    for v in bad {
        let err = store::set(db.conn(), "quarantine_root", v, 2).unwrap_err();
        assert_eq!(err.to_core_error().code, ErrorCode::InvalidRequest, "{v:?} 는 거부해야 함");
        assert!(!err.to_core_error().message_ko.contains(v), "사유 문구에 값을 넣지 않는다: {v:?}");
    }
    let too_long = format!(r"D:\{}", "가".repeat(32_767));
    assert!(store::set(db.conn(), "quarantine_root", &too_long, 3).is_err());

    // 저장 → 적용 대기(소비 모듈 ack 전) → 다른 모듈 ack 거부 → 저장공간 엔진 ack 로 적용
    let saved = store::set(db.conn(), "quarantine_root", r"D:\pcdeck-quarantine", 10).unwrap();
    assert_eq!(saved.state, Some(ApplyState::Pending));
    assert!(matches!(
        store::ack(db.conn_mut(), "quarantine_root", r"D:\pcdeck-quarantine", "mode_engine", 11),
        Err(SettingError::WrongConsumer)
    ));
    assert_eq!(
        store::ack(db.conn_mut(), "quarantine_root", r"D:\pcdeck-quarantine", "storage_engine", 12).unwrap(),
        AckOutcome::Applied
    );
    let (_, issues) = store::load(db.conn()).unwrap();
    assert!(issues.is_empty(), "이제 아는 키: {issues:?}");
    let detail: String = db
        .conn()
        .query_row("SELECT detail_json FROM event_log WHERE kind='setting_effective' ORDER BY id DESC LIMIT 1", [], |r| r.get(0))
        .unwrap();
    assert!(!detail.contains("pcdeck-quarantine"), "event_log 에 경로를 넣지 않는다: {detail}");
}
