//! 되돌려짐 점검의 설정 손잡이 (F-37.2 — 03 §4.6 `settings_drift_watch`, 기본 1). 점검 본체는 [`super::Engine::check_drift`],
//! 행 읽기·쓰기는 [`super::store::drift`]. 예약(막대 첫 표시 60초 뒤 1회 + 24시간마다)은 앱이 쥔다 — 코어에는 상시 스레드가 없다.

use super::backend::RegValue;
use super::catalog::{self, Item, Op};
use super::engine::Selection;
use super::store::drift::DriftRow;
use super::types::Scope;
use super::value;
use crate::settings::defs::{CONSUMER_WINSET, SETTINGS_DRIFT_WATCH_KEY};
use crate::settings::store::{self, AckOutcome, SettingError};
use rusqlite::Connection;

pub use super::engine::{DRIFT_BUDGET_MS, DriftReport};

/// 로그인 뒤 첫 점검: 막대 첫 표시 뒤 이만큼(F-37.3 후보 60초 — 시작 시간 N-03 보호).
pub const FIRST_CHECK_DELAY_MS: i64 = 60_000;
/// 그 뒤 점검 간격(하루 1회).
pub const CHECK_EVERY_MS: i64 = 24 * 3_600_000;
/// `BUSY`(적용·되돌리기 중)로 못 한 점검을 다시 묻는 간격.
pub const BUSY_RETRY_MS: i64 = 60_000;

/// 점검이 켜져 있는가. 읽지 못하면 기본값(켬)이 아니라 **끔**으로 본다 — 모르는 상태에서 레지스트리를 읽지 않는다.
pub fn watch_enabled(conn: &Connection) -> bool {
    store::entry(conn, SETTINGS_DRIFT_WATCH_KEY).is_ok_and(|e| e.value == "1")
}

/// 예약에 반영한 뒤의 적용 확인(IF-08 #3 — 소비 모듈 `winset_engine`).
pub fn ack_watch(conn: &mut Connection, on: bool, now_ms: i64) -> Result<AckOutcome, SettingError> {
    store::ack(conn, SETTINGS_DRIFT_WATCH_KEY, if on { "1" } else { "0" }, CONSUMER_WINSET, now_ms)
}

/// 다음 점검 시각(순수). `first_shown_ms` = 막대를 처음 보인 시각(없으면 아직 예약 없음), `last_done_ms` = 마지막으로 끝낸 회차 시각.
pub fn next_due(first_shown_ms: Option<i64>, last_done_ms: Option<i64>) -> Option<i64> {
    match (first_shown_ms, last_done_ms) {
        (_, Some(done)) => Some(done.saturating_add(CHECK_EVERY_MS)),
        (Some(shown), None) => Some(shown.saturating_add(FIRST_CHECK_DELAY_MS)),
        (None, None) => None,
    }
}

/// 되돌려진 행 → [다시 적용] 의 선택(같은 항목·같은 방향, 숫자 항목이면 그때 바꾼 숫자). 사용자 몫 행만 — 카탈로그에 없거나 값 형식이
/// 맞지 않으면 `None`(다시 적용할 수 없음). 선택은 이 뒤에 일반 미리보기·적용 검사(`resolve`)를 그대로 지난다.
pub fn reapply_selection(cat: &'static [Item], row: &DriftRow) -> Option<Selection> {
    if row.scope != Scope::User {
        return None;
    }
    let item = catalog::find(cat, &row.catalog_key)?;
    let dir = item.direction(&row.direction)?;
    let actions = item.actions_of(Scope::User);
    let slots = value::decode(&actions, &row.after_json)?;
    let number = match actions.iter().position(|a| a.op_for(dir.name) == Some(Op::SetNumber)) {
        None => None,
        Some(i) => match slots.get(i)? {
            Some(RegValue::Dword(n)) => Some(i64::from(*n)),
            _ => return None,
        },
    };
    Some(Selection { key: item.key.to_owned(), direction: dir.name.to_owned(), number })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_is_sixty_seconds_after_first_show_then_daily() {
        assert_eq!(next_due(None, None), None, "막대를 보이기 전에는 점검 없음");
        assert_eq!(next_due(Some(1_000), None), Some(61_000));
        assert_eq!(next_due(Some(1_000), Some(61_000)), Some(61_000 + 86_400_000));
        assert_eq!(DRIFT_BUDGET_MS, 2_000);
    }
}
