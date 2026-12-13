//! 대시보드 작업 모듈들이 같이 쓰는 작은 도우미 — 여러 파일에 같은 글자로 들어 있던 것을 한 곳에 둔다(한쪽만 고쳐 어긋나지 않게).
//!
//! - [`log_short`]: 기록(events.log)에 남기는 오류 글자를 한 줄·짧게(앞 60자, 제어 문자 없이). `apps_job`·`history_job`·`startup_job`·
//!   `summary_job`·`tasks_job`·`winset_job` 이 쓴다.
//! - [`open_job_db`]: 도구 작업(시작 프로그램·기본 앱·예약 작업)이 작업마다 자기 DB 연결을 연다. 실패하면 `<tag> db-open-failed <짧은 오류>`
//!   를 남기고 `Internal` — 세 도구가 같은 처리를 한다. 서비스 자리·뒷단·시작 복구는 도구마다 타입이 달라 각 파일에 둔다.

use crate::app;
use pcdeck_core::db::Database;
use pcdeck_core::error::{CoreError, ErrorCode};
use pcdeck_core::home::DataHome;

/// 오류 글자는 기록에 한 줄·짧게(앞 60자, 제어 문자 없이).
pub(super) fn log_short(s: &str) -> String {
    s.chars().take(60).filter(|c| !c.is_control()).collect()
}

/// 작업 스레드: 그 작업의 DB 연결을 연다. 실패하면 기록 한 줄(`<tag> db-open-failed …`)을 남기고 `Internal`.
pub(super) fn open_job_db(home: &DataHome, tag: &str, now: i64) -> Result<Database, CoreError> {
    Database::open(home, pcdeck_core::APP_VERSION, now).map_err(|e| {
        app::log(&format!("{tag} db-open-failed {}", log_short(&e.to_string())));
        CoreError::new(ErrorCode::Internal)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_short_keeps_the_first_60_chars_without_control_characters() {
        assert_eq!(log_short("a\r\nb\tc"), "abc");
        let long: String = "가".repeat(80);
        assert_eq!(log_short(&long).chars().count(), 60, "글자 수로 자른다(바이트가 아니라)");
        // 앞 60자 안의 제어 문자는 빠지고, 그 뒤 글자는 들어오지 않는다(자른 다음 거른다 — 예전과 같은 순서)
        let mixed = format!("{}{}", "\n".repeat(10), "x".repeat(70));
        assert_eq!(log_short(&mixed), "x".repeat(50));
    }
}
