//! 구글 캘린더 읽기 (R-021, SPEC-R7 S4) — 사용자가 붙여 넣은 **비공개 iCal 주소**에서 일정을 읽어 오늘 일정에 합친다.
//! 기본 꺼짐(설정 `calendar_google_enabled`), 주소를 지우면 요청 0. 읽기(GET)뿐이고 pcdeck 의 어떤 정보도 싣지 않는다(03 F-00.6 ③).
//!
//! | 모듈 | 내용 |
//! |---|---|
//! | [`url`] | 주소 검사 표(§4.3) — 저장할 때와 요청할 때 둘 다. 비밀 글자 [`url::SecretText`] |
//! | [`secret`] | 주소 보관 — `keys\calendar.url`, DPAPI(현재 사용자) + 열쇠 파일과 같은 보호 ACL, 지우기 = 0 바이트 |
//! | [`fetch`] | **밖으로 나가는 HTTPS 의 유일한 파일**(WinHTTP) — GET 한 번, 넘김 거부, 15초·8 MiB 상한 |
//! | [`ics`] | iCal(RFC 5545 부분집합) 해석 + "오늘" 판정 |
//! | [`tz`] | 시간대 변환 — Windows 의 ICU(`icu.dll` `ucal_*`, 동적 적재) |
//! | [`service`] | 작업 스레드(30초 뒤 첫 요청·15분 주기·실패 15→30→60분·탈출구)·스냅숏·변경 알림 |
//!
//! 앱 연결(다음 회차, security-head 검토 뒤 — SPEC §4.8): 시작 때 [`service::CalendarHandle::start_system`]`(home, read_enabled(conn),
//! notify)` → 그림 [`service::CalendarHandle::snapshot`]`().agenda_events()` 를 `agenda::today` 의 `calendar` 인자로, 설정이 바뀌면
//! `set_enabled` + [`ack_enabled`], 대시보드 설정 탭은 IF-09 `calendar.*`([`crate::ipc::calendar`]).

pub mod fetch;
pub mod ics;
pub mod secret;
pub mod service;
pub mod tz;
pub mod url;

use crate::settings::defs::CONSUMER_CALENDAR;
use crate::settings::store::{self, AckOutcome, SettingError};
use rusqlite::Connection;

/// 설정 키(03 §4.6).
pub const ENABLED_KEY: &str = "calendar_google_enabled";

/// 덱 오늘 일정 칸 [Google 캘린더 열기] 의 고정 주소(R-023). 코어는 열지 않는다 — 앱이 `links.rs` 의 링크 규칙으로 **누를 때만** 기본
/// 브라우저에 넘긴다(음악의 `media::YOUTUBE_MUSIC_URL` 과 같은 방식). 일정 비공개 주소·계정 정보·경로·쿼리를 붙이지 않는다 — 읽어 오는
/// 주소(`url`·`fetch`)와는 아무 관계가 없는, 첫 화면 하나뿐인 공개 주소.
pub const GOOGLE_CALENDAR_URL: &str = "https://calendar.google.com";

/// 시험 전용 기능 빌드 표시(`test-calendar`) — `tools/check_forbidden_calls.py` 가 release 결과물에서 이 문자열을 찾는다. 늘 링크되는
/// 자리 = `settings/defs.rs` 의 이 키 검사 함수(앱이 아직 이 모듈을 부르지 않아 여기 두면 LTO 가 지운다).
#[cfg(feature = "test-calendar")]
pub const TEST_CALENDAR_BUILD_MARKER: &str = "PCDECK_TEST_CALENDAR_BUILD";

/// 저장된 켬·끔(행이 없거나 값이 잘못되면 기본 끔).
pub fn read_enabled(conn: &Connection) -> bool {
    store::entry(conn, ENABLED_KEY).is_ok_and(|e| e.value == "1")
}

/// 작업 스레드에 반영한 뒤의 적용 확인(IF-08 #3 — 소비 모듈 `calendar_reader`).
pub fn ack_enabled(conn: &mut Connection, on: bool, now_ms: i64) -> Result<AckOutcome, SettingError> {
    store::ack(conn, ENABLED_KEY, if on { "1" } else { "0" }, CONSUMER_CALENDAR, now_ms)
}
