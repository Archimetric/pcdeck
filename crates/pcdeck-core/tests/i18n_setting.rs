//! R9-T2 설정 `ui_language` — 03 §4.6 행(기본 `auto`·소비 모듈 "문구 표")·값 검사·바뀌면 `ui_language_changed`(03 §4.5 detail 키)·
//! IF-08 ack("`auto` 와 실제 언어가 다른 것은 불일치가 아니다"). 실제 OS 언어는 바꾸지 않는다 — 언어 번호는 함수 입력으로 준다.

mod common;

use pcdeck_core::db::Database;
use pcdeck_core::error::ErrorCode;
use pcdeck_core::i18n::{self, Lang, UiLanguage};
use pcdeck_core::json;
use pcdeck_core::settings::defs::{CONSUMER_I18N, UI_LANGUAGE_KEY};
use pcdeck_core::settings::{AckOutcome, ApplyState, SettingError, def, store};

const KO_KR: u16 = 0x0412;
const EN_US: u16 = 0x0409;

fn language_events(db: &Database) -> Vec<(String, String, json::Value)> {
    let mut st = db
        .conn()
        .prepare("SELECT level, actor, detail_json FROM event_log WHERE kind = 'ui_language_changed' ORDER BY id")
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
fn definition_matches_03_row() {
    let d = def(UI_LANGUAGE_KEY).expect("ui_language 정의");
    assert_eq!((d.default, d.consumer, d.user_settable), ("auto", CONSUMER_I18N, true));
    for ok in ["auto", "ko", "en"] {
        assert!((d.validate)(ok).is_ok(), "{ok}");
    }
    for bad in ["", "AUTO", "Ko", "fr", "ko-KR", " en", "en "] {
        assert!((d.validate)(bad).is_err(), "{bad:?}");
    }
    let db = common::open_test_db("i18n-def");
    let e = store::entry(db.conn(), UI_LANGUAGE_KEY).unwrap();
    assert_eq!((e.value.as_str(), e.is_default, e.consumer.as_str()), ("auto", true, "text_table"));
}

#[test]
fn set_rejects_values_outside_the_vocabulary_and_writes_no_event() {
    let db = common::open_test_db("i18n-badset");
    for bad in ["fr", "", "KO"] {
        let err = store::set(db.conn(), UI_LANGUAGE_KEY, bad, 10).unwrap_err();
        assert!(matches!(err, SettingError::InvalidValue(_)), "{bad:?}");
        assert_eq!(err.to_core_error().code, ErrorCode::InvalidRequest);
    }
    assert!(language_events(&db).is_empty());
    assert!(store::entry(db.conn(), UI_LANGUAGE_KEY).unwrap().is_default, "저장 0");
}

/// 바뀌면 1행(from·to·effective, actor=user·level=info). 같은 값 다시 저장·`auto`→`auto` 는 0행.
#[test]
fn changing_the_setting_records_ui_language_changed() {
    let db = common::open_test_db("i18n-event");
    store::set(db.conn(), UI_LANGUAGE_KEY, "en", 10).unwrap();
    store::set(db.conn(), UI_LANGUAGE_KEY, "en", 11).unwrap();
    store::set(db.conn(), UI_LANGUAGE_KEY, "ko", 12).unwrap();
    store::set(db.conn(), UI_LANGUAGE_KEY, "auto", 13).unwrap();
    let ev = language_events(&db);
    assert_eq!(ev.len(), 3, "en(이전 기본 auto→en), ko, auto 세 번만 바뀜: {ev:?}");
    for (level, actor, _) in &ev {
        assert_eq!((level.as_str(), actor.as_str()), ("info", "user"));
    }
    let triple = |i: usize| (s(&ev[i].2, "from"), s(&ev[i].2, "to"), s(&ev[i].2, "effective"));
    assert_eq!(triple(0), ("auto".into(), "en".into(), "en".into()));
    assert_eq!(triple(1), ("en".into(), "ko".into(), "ko".into()));
    // `auto` 의 실제 언어는 지금 OS 표시 언어로 푼다 — 값은 이 PC 에 따라 다르므로 같은 규칙으로 계산해 대조
    let want = i18n::resolve(UiLanguage::Auto, i18n::os_ui_language_id()).as_str();
    assert_eq!(triple(2), ("ko".into(), "auto".into(), want.into()));
    assert!(ev.iter().all(|(_, _, d)| d.as_object().unwrap().len() == 3), "detail 은 from·to·effective 셋뿐");

    // 행이 없던 기본값(auto)을 auto 로 저장 = 바뀐 것이 아니다
    let db2 = common::open_test_db("i18n-event-auto");
    store::set(db2.conn(), UI_LANGUAGE_KEY, "auto", 10).unwrap();
    assert!(language_events(&db2).is_empty());
}

/// 주입한 OS 언어로 `record_change_with` 의 `effective` 를 본다(`auto` → 한국어/영어 환경).
#[test]
fn effective_in_the_event_follows_the_injected_os_language() {
    let db = common::open_test_db("i18n-event-inject");
    i18n::setting::record_change_with(db.conn(), "en", "auto", KO_KR, 1).unwrap();
    i18n::setting::record_change_with(db.conn(), "ko", "auto", EN_US, 2).unwrap();
    i18n::setting::record_change_with(db.conn(), "auto", "auto", EN_US, 3).unwrap(); // 같은 값 = 기록 없음
    i18n::setting::record_change_with(db.conn(), "auto", "fr", EN_US, 4).unwrap(); // 어휘 밖 = 기록 없음
    let ev = language_events(&db);
    assert_eq!(ev.len(), 2);
    assert_eq!(s(&ev[0].2, "effective"), "ko");
    assert_eq!(s(&ev[1].2, "effective"), "en");
}

/// IF-08: 저장 `auto` + 실제 언어 `ko`/`en` ack = 적용됨, 저장 `en` + `ko` ack = 불일치.
#[test]
fn ack_with_the_resolved_language_is_not_a_mismatch() {
    let mut db = common::open_test_db("i18n-ack");
    store::set(db.conn(), UI_LANGUAGE_KEY, "auto", 10).unwrap();
    assert_eq!(store::ack(db.conn_mut(), UI_LANGUAGE_KEY, "ko", CONSUMER_I18N, 11).unwrap(), AckOutcome::Applied);
    let e = store::entry(db.conn(), UI_LANGUAGE_KEY).unwrap();
    assert_eq!(e.value, "auto", "저장 값은 auto 그대로");
    assert_eq!(e.state, Some(ApplyState::Applied { at_ms: 11, by: "text_table".into() }));

    store::set(db.conn(), UI_LANGUAGE_KEY, "en", 12).unwrap();
    assert_eq!(store::ack(db.conn_mut(), UI_LANGUAGE_KEY, "ko", CONSUMER_I18N, 13).unwrap(), AckOutcome::Mismatch);
    assert_eq!(store::entry(db.conn(), UI_LANGUAGE_KEY).unwrap().state, Some(ApplyState::Pending));
    assert_eq!(store::ack(db.conn_mut(), UI_LANGUAGE_KEY, "en", CONSUMER_I18N, 14).unwrap(), AckOutcome::Applied);
    // 명시 값에는 다른 글자 ack 가 통하지 않고, 엉뚱한 소비 모듈도 거부
    assert!(matches!(store::ack(db.conn_mut(), UI_LANGUAGE_KEY, "en", "bar_window", 15), Err(SettingError::WrongConsumer)));
    // `auto` 가 아닌 키에는 이 예외가 없다
    store::set(db.conn(), "bar_shape", "pill", 16).unwrap();
    assert_eq!(store::ack(db.conn_mut(), "bar_shape", "ko", "bar_window", 17).unwrap(), AckOutcome::Mismatch);
}

/// 소비 모듈 흐름 전체(프로세스 전역 언어를 바꾸는 시험은 이 하나뿐이다): 저장 → `refresh_current`(OS 언어 주입) → 지금 언어·ack.
#[test]
fn refresh_current_sets_the_process_language_and_acks_the_resolved_value() {
    let mut db = common::open_test_db("i18n-refresh");
    assert_eq!(i18n::current(), Lang::Ko, "시작 값은 한국어");
    // 행이 없는 기본 auto + 영어 Windows
    let (lang, out) = i18n::setting::refresh_current(db.conn_mut(), EN_US, 10).unwrap();
    assert_eq!((lang, out, i18n::current()), (Lang::En, AckOutcome::Applied, Lang::En));
    // auto + 한국어 Windows
    let (lang, _) = i18n::setting::refresh_current(db.conn_mut(), KO_KR, 11).unwrap();
    assert_eq!((lang, i18n::current()), (Lang::Ko, Lang::Ko));
    // 명시 en 은 한국어 Windows 에서도 영어
    store::set(db.conn(), UI_LANGUAGE_KEY, "en", 12).unwrap();
    assert_eq!(store::entry(db.conn(), UI_LANGUAGE_KEY).unwrap().state, Some(ApplyState::Pending), "ack 전 = 적용 대기");
    let (lang, out) = i18n::setting::refresh_current(db.conn_mut(), KO_KR, 13).unwrap();
    assert_eq!((lang, out, i18n::current()), (Lang::En, AckOutcome::Applied, Lang::En));
    assert_eq!(store::entry(db.conn(), UI_LANGUAGE_KEY).unwrap().state, Some(ApplyState::Applied { at_ms: 13, by: "text_table".into() }));
    assert_eq!(i18n::setting::stored(db.conn()), UiLanguage::En);
    i18n::set_current(Lang::Ko); // 다른 시험이 한국어를 기대하지 않도록(같은 실행 파일에는 없지만 습관)
}
