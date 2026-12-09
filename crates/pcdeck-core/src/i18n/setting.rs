//! 설정 `ui_language` 의 소비 모듈 쪽 (03 §4.6 — 소비 모듈 "문구 표").
//!
//! 흐름(IF-08): `config.set ui_language` 가 값을 저장하면(저장 때 `ui_language_changed` 가 같이 남는다 — [`record_change`]) 화면이 새
//! 언어로 다시 그린 뒤 앱이 [`refresh_current`] 를 부른다. 이 함수가 프로세스의 지금 언어([`super::current`])를 바꾸고 **실제로 쓰는
//! 언어**(`ko`/`en`)로 ack 한다 — 저장 값이 `auto` 여도 불일치가 아니다(`settings::defs::ack_matches`). 시작 때도 같은 함수를 한 번 부른다.

use super::lang::{Lang, UiLanguage, resolve, set_current};
use crate::event_log::{self, Actor, EventKind, EventLogError, EventRecord, Level};
use crate::settings::defs::{CONSUMER_I18N, UI_LANGUAGE_KEY};
use crate::settings::store::{self, AckOutcome, SettingError};
use rusqlite::Connection;

/// 저장된 설정 값(행이 없거나 알 수 없는 값이면 `auto`).
pub fn stored(conn: &Connection) -> UiLanguage {
    store::entry(conn, UI_LANGUAGE_KEY).ok().and_then(|e| UiLanguage::parse(&e.value)).unwrap_or(UiLanguage::Auto)
}

/// 지금 OS 언어 번호 기준으로 실제 쓸 언어.
pub fn effective(conn: &Connection, os_langid: u16) -> Lang {
    resolve(stored(conn), os_langid)
}

/// 저장된 설정을 읽어 프로세스의 지금 언어를 바꾸고 실제 언어로 ack 한다. 돌려주는 값 = 지금 언어.
pub fn refresh_current(conn: &mut Connection, os_langid: u16, now_ms: i64) -> Result<(Lang, AckOutcome), SettingError> {
    let lang = effective(conn, os_langid);
    set_current(lang);
    let outcome = store::ack(conn, UI_LANGUAGE_KEY, lang.as_str(), CONSUMER_I18N, now_ms)?;
    Ok((lang, outcome))
}

/// `ui_language_changed`(03 §4.5) — 설정 저장 때 값이 바뀌었으면 1행. `auto` 의 실제 언어는 지금 OS 표시 언어로 푼다.
pub fn record_change(conn: &Connection, from: &str, to: &str, now_ms: i64) -> Result<(), EventLogError> {
    record_change_with(conn, from, to, super::os::os_ui_language_id(), now_ms)
}

/// [`record_change`] 에 OS 언어 번호를 주입하는 형(시험용 — 실제 OS 언어를 바꾸지 않는다).
pub fn record_change_with(conn: &Connection, from: &str, to: &str, os_langid: u16, now_ms: i64) -> Result<(), EventLogError> {
    let from = UiLanguage::parse(from).unwrap_or(UiLanguage::Auto);
    let Some(to) = UiLanguage::parse(to) else { return Ok(()) };
    if from == to {
        return Ok(());
    }
    let rec = EventRecord::new(EventKind::UiLanguageChanged, Level::Info, Actor::User, now_ms)
        .detail("from", from.as_str())
        .detail("to", to.as_str())
        .detail("effective", resolve(to, os_langid).as_str());
    event_log::write(conn, &rec).map(|_| ())
}
