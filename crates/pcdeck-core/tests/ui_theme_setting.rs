//! R13-T-A2a 설정 `ui_theme` — 03 §4.6 행(기본 `auto`·소비 모듈 "테마 표(막대·덱·대시보드)")·값 검사(SPEC-R13 D-8 — auto/dark/light,
//! 고대비는 고르는 값이 아님)·바뀌면 `ui_theme_changed`(03 §4.5 detail 키)·IF-08 ack(지금 테마로 — `auto`·고대비 우선은 불일치가 아님).
//! 실제 Windows 설정은 바꾸지 않는다 — Windows 상태는 `OsTheme` 값으로 넣는다.

mod common;

use pcdeck_core::db::Database;
use pcdeck_core::error::ErrorCode;
use pcdeck_core::json;
use pcdeck_core::settings::defs::{CONSUMER_THEME, UI_THEME_KEY, ack_matches};
use pcdeck_core::settings::{AckOutcome, ApplyState, SettingError, def, store};
use pcdeck_core::ui_theme::{self, OsTheme, Theme, UiTheme};

const DARK_OS: OsTheme = OsTheme { high_contrast: false, apps_light: false };
const LIGHT_OS: OsTheme = OsTheme { high_contrast: false, apps_light: true };
const HC_OS: OsTheme = OsTheme { high_contrast: true, apps_light: true };

fn theme_events(db: &Database) -> Vec<(String, String, json::Value)> {
    let mut st = db
        .conn()
        .prepare("SELECT level, actor, detail_json FROM event_log WHERE kind = 'ui_theme_changed' ORDER BY id")
        .unwrap();
    st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))
        .unwrap()
        .map(|r| {
            let (level, actor, detail) = r.unwrap();
            (level, actor, json::parse(&detail).unwrap())
        })
        .collect()
}

fn s(v: &json::Value, k: &str) -> String {
    v.get(k).and_then(json::Value::as_str).unwrap_or_else(|| panic!("detail 에 {k} 없음")).to_owned()
}

#[test]
fn definition_matches_03_row_and_spec_vocabulary() {
    let d = def(UI_THEME_KEY).expect("ui_theme 정의");
    assert_eq!((d.default, d.consumer, d.user_settable), ("dark", CONSUMER_THEME, true));
    for ok in ["auto", "dark", "light"] {
        assert!((d.validate)(ok).is_ok(), "{ok}");
    }
    for bad in ["", "high_contrast", "AUTO", "Dark", "system", " light", "light "] {
        assert!((d.validate)(bad).is_err(), "{bad:?}");
    }
    let db = common::open_test_db("theme-def");
    let e = store::entry(db.conn(), UI_THEME_KEY).unwrap();
    assert_eq!((e.value.as_str(), e.is_default, e.consumer.as_str()), ("dark", true, "theme_table"));
}

#[test]
fn set_rejects_values_outside_the_vocabulary_and_writes_no_event() {
    let db = common::open_test_db("theme-badset");
    for bad in ["high_contrast", "", "LIGHT"] {
        let err = store::set(db.conn(), UI_THEME_KEY, bad, 10).unwrap_err();
        assert!(matches!(err, SettingError::InvalidValue(_)), "{bad:?}");
        assert_eq!(err.to_core_error().code, ErrorCode::InvalidRequest);
    }
    assert!(theme_events(&db).is_empty());
    assert!(store::entry(db.conn(), UI_THEME_KEY).unwrap().is_default, "저장 0");
}

/// 바뀌면 1행(from·to·effective, actor=user·level=info). 같은 값 다시 저장·`auto`→`auto` 는 0행.
#[test]
fn changing_the_setting_records_ui_theme_changed() {
    let db = common::open_test_db("theme-event");
    store::set(db.conn(), UI_THEME_KEY, "light", 10).unwrap();
    store::set(db.conn(), UI_THEME_KEY, "light", 11).unwrap();
    store::set(db.conn(), UI_THEME_KEY, "dark", 12).unwrap();
    store::set(db.conn(), UI_THEME_KEY, "auto", 13).unwrap();
    let ev = theme_events(&db);
    assert_eq!(ev.len(), 3, "light(기본 dark→light), dark, auto 세 번만 바뀜: {ev:?}");
    for (level, actor, d) in &ev {
        assert_eq!((level.as_str(), actor.as_str()), ("info", "user"));
        assert_eq!(d.as_object().unwrap().len(), 3, "detail 은 from·to·effective 셋뿐");
    }
    // effective 는 지금 Windows 상태로 푼다 — 이 PC 에 따라 다르므로 같은 규칙으로 계산해 대조(고대비가 켜진 PC 면 셋 다 high_contrast)
    let os = ui_theme::read_os_theme();
    let triple = |i: usize| (s(&ev[i].2, "from"), s(&ev[i].2, "to"), s(&ev[i].2, "effective"));
    assert_eq!(triple(0), ("dark".into(), "light".into(), ui_theme::resolve(UiTheme::Light, os).as_str().into()));
    assert_eq!(triple(1), ("light".into(), "dark".into(), ui_theme::resolve(UiTheme::Dark, os).as_str().into()));
    assert_eq!(triple(2), ("dark".into(), "auto".into(), ui_theme::resolve(UiTheme::Auto, os).as_str().into()));

    let db2 = common::open_test_db("theme-event-auto");
    store::set(db2.conn(), UI_THEME_KEY, "dark", 10).unwrap();
    assert!(theme_events(&db2).is_empty(), "행이 없던 기본값(dark, 제품 결정 2026-12-07)을 dark 로 저장 = 바뀐 것이 아니다");
}

/// 주입한 Windows 상태로 `effective` 를 본다(고대비 우선 포함).
#[test]
fn effective_in_the_event_follows_the_injected_windows_state() {
    let db = common::open_test_db("theme-event-inject");
    ui_theme::setting::record_change_with(db.conn(), "dark", "auto", LIGHT_OS, 1).unwrap();
    ui_theme::setting::record_change_with(db.conn(), "auto", "light", HC_OS, 2).unwrap();
    ui_theme::setting::record_change_with(db.conn(), "light", "auto", DARK_OS, 3).unwrap();
    ui_theme::setting::record_change_with(db.conn(), "auto", "auto", DARK_OS, 4).unwrap(); // 같은 값 = 기록 없음
    ui_theme::setting::record_change_with(db.conn(), "auto", "high_contrast", DARK_OS, 5).unwrap(); // 어휘 밖 = 기록 없음
    let ev = theme_events(&db);
    assert_eq!(ev.len(), 3);
    assert_eq!(s(&ev[0].2, "effective"), "light");
    assert_eq!(s(&ev[1].2, "effective"), "high_contrast", "직접 고른 light 도 고대비가 이긴다(CQ-12)");
    assert_eq!(s(&ev[2].2, "effective"), "dark");
}

/// ack: 지금 테마로 확인하면 적용됨. `auto` 는 셋 중 무엇이든, 직접 고른 값은 그 값 또는 고대비. 다른 테마는 불일치.
#[test]
fn ack_with_the_effective_theme_marks_applied() {
    let mut db = common::open_test_db("theme-ack");
    // 기본(행 없음, dark — 제품 결정 2026-12-07) — 시작 때 한 번. 앱 모드가 밝아도 기본은 어둡다
    let (chosen, theme, out) = ui_theme::setting::refresh(db.conn_mut(), LIGHT_OS, 5).unwrap();
    assert_eq!((chosen, theme, out), (UiTheme::Dark, Theme::Dark, AckOutcome::Applied));
    store::set(db.conn(), UI_THEME_KEY, "light", 10).unwrap(); // 기본(dark)과 다른 값이라야 바뀐 것 — 대기
    assert_eq!(store::entry(db.conn(), UI_THEME_KEY).unwrap().state, Some(ApplyState::Pending));
    let (_, theme, out) = ui_theme::setting::refresh(db.conn_mut(), HC_OS, 11).unwrap();
    assert_eq!((theme, out), (Theme::HighContrast, AckOutcome::Applied), "고대비 우선은 불일치가 아니다");
    assert!(matches!(store::entry(db.conn(), UI_THEME_KEY).unwrap().state, Some(ApplyState::Applied { by, .. }) if by == CONSUMER_THEME));
    // 잘못된 ack(직접 고른 dark 에 light) 는 적용으로 치지 않는다
    store::set(db.conn(), UI_THEME_KEY, "dark", 12).unwrap();
    let wrong = store::ack(db.conn_mut(), UI_THEME_KEY, "light", CONSUMER_THEME, 13).unwrap();
    assert_eq!(wrong, AckOutcome::Mismatch);
    assert_eq!(store::entry(db.conn(), UI_THEME_KEY).unwrap().state, Some(ApplyState::Pending));
    assert_eq!(ui_theme::setting::effective(db.conn(), LIGHT_OS), Theme::Dark, "직접 고른 dark 는 앱 모드가 밝아도 어둡다");
}

#[test]
fn ack_match_rules_for_ui_theme() {
    for eff in ["dark", "light", "high_contrast"] {
        assert!(ack_matches(UI_THEME_KEY, "auto", eff), "auto → {eff}");
    }
    assert!(ack_matches(UI_THEME_KEY, "dark", "dark"));
    assert!(ack_matches(UI_THEME_KEY, "dark", "high_contrast"));
    assert!(ack_matches(UI_THEME_KEY, "light", "high_contrast"));
    assert!(!ack_matches(UI_THEME_KEY, "dark", "light"));
    assert!(!ack_matches(UI_THEME_KEY, "light", "dark"));
    assert!(!ack_matches(UI_THEME_KEY, "auto", "ko"));
    assert!(!ack_matches("ui_language", "auto", "dark"), "다른 키에 새지 않는다");
    assert!(!ack_matches("bar_shape", "pill", "high_contrast"));
}
