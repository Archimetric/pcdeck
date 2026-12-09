//! 설정 `ui_theme` 의 소비 모듈 쪽 (03 §4.6 — 소비 모듈 "테마 표(막대·덱·대시보드)").
//!
//! 흐름(IF-08, `ui_language` 와 같은 방식 — `i18n::setting`): `config.set ui_theme` 가 값을 저장하면(저장 때 `ui_theme_changed` 가 같이
//! 남는다 — [`record_change`]) 앱이 [`refresh`] 로 지금 테마를 정하고 **실제 테마**(`dark`/`light`/`high_contrast`)로 ack 한다.
//! 저장 값이 `auto` 거나, 직접 고른 값을 Windows 고대비가 이겨도 불일치가 아니다(`settings::defs::ack_matches`). 시작 때도 한 번 부른다.
//! Windows 상태가 바뀌어 테마만 바뀔 때는 ack 하지 않는다(설정 값은 그대로 적용된 상태다).

use super::choice::{OsTheme, Theme, UiTheme, resolve};
use crate::event_log::{self, Actor, EventKind, EventLogError, EventRecord, Level};
use crate::settings::defs::{CONSUMER_THEME, UI_THEME_KEY};
use crate::settings::store::{self, AckOutcome, SettingError};
use rusqlite::Connection;

/// 저장된 설정 값(행이 없거나 알 수 없는 값이면 `auto`).
pub fn stored(conn: &Connection) -> UiTheme {
    store::entry(conn, UI_THEME_KEY).ok().and_then(|e| UiTheme::parse(&e.value)).unwrap_or(UiTheme::Auto)
}

/// 저장 값과 주어진 Windows 상태로 지금 테마.
pub fn effective(conn: &Connection, os: OsTheme) -> Theme {
    resolve(stored(conn), os)
}

/// 저장된 설정을 읽어 지금 테마를 정하고 그 값으로 ack 한다. 돌려주는 값 = (설정 값, 지금 테마, ack 결과).
pub fn refresh(conn: &mut Connection, os: OsTheme, now_ms: i64) -> Result<(UiTheme, Theme, AckOutcome), SettingError> {
    let chosen = stored(conn);
    let theme = resolve(chosen, os);
    let outcome = store::ack(conn, UI_THEME_KEY, theme.as_str(), CONSUMER_THEME, now_ms)?;
    Ok((chosen, theme, outcome))
}

/// `ui_theme_changed`(03 §4.5) — 설정 저장 때 값이 바뀌었으면 1행. `effective` 는 지금 Windows 상태로 푼다.
pub fn record_change(conn: &Connection, from: &str, to: &str, now_ms: i64) -> Result<(), EventLogError> {
    record_change_with(conn, from, to, super::os::read_os_theme(), now_ms)
}

/// [`record_change`] 에 Windows 상태를 주입하는 형(시험용 — 실제 Windows 설정을 바꾸지 않는다).
pub fn record_change_with(conn: &Connection, from: &str, to: &str, os: OsTheme, now_ms: i64) -> Result<(), EventLogError> {
    let from = UiTheme::parse(from).unwrap_or(UiTheme::Auto);
    let Some(to) = UiTheme::parse(to) else { return Ok(()) };
    if from == to {
        return Ok(());
    }
    let rec = EventRecord::new(EventKind::UiThemeChanged, Level::Info, Actor::User, now_ms)
        .detail("from", from.as_str())
        .detail("to", to.as_str())
        .detail("effective", resolve(to, os).as_str());
    event_log::write(conn, &rec).map(|_| ())
}
