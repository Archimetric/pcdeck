//! 요약 파일 저장 (F-17.1·F-17.4) — 사용자가 표준 저장 대화상자에서 고른 위치에 **미리본 바이트열 그대로** 한 파일을 쓰고, 끝나면
//! `event_log` 에 `summary_exported` 한 행을 남긴다. 코어는 고른 경로에 쓰기만 하고 네트워크 호출이 없다.
//!
//! - 저장 위치 판정은 나의 기록 CSV 와 같다(`history::export::check_target` — 절대 경로·파일 이름·부모 폴더 있음, **pcdeck 데이터 폴더 안
//!   거부**, 시험 모드 잠금). 쓰기도 같은 방식(`history::file::write_replacing` — 같은 폴더 임시 파일에 다 쓴 뒤 이름 바꾸기, 쓰다 만 파일 없음).
//! - 응답·기록에는 경로가 없다 — 파일 이름만([`Saved::file_name`]).
//! - 기본 파일 이름 `pcdeck-summary-<별칭>-<YYYYMMDD>.json`(날짜 = 이 PC 현지 날짜, 모르면 UTC).

use super::{REPORT_VERSION, WINDOW_DAYS};
use crate::event_log::{self, Actor, EventKind, EventLogError, EventRecord, Level};
use crate::history::export::{self, ExportError};
use crate::history::{csv, file};
use crate::home::DataHome;
use rusqlite::Connection;
use std::io::Write;
use std::path::Path;

/// 저장 결과(경로가 아니라 파일 이름과 크기).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub file_name: String,
    pub size_bytes: usize,
}

/// 기본 파일 이름 — `now_ms` 의 현지 날짜(`offset_min` = UTC 와의 차이 분, 모르면 UTC 날짜).
pub fn default_file_name(alias: &str, now_ms: i64, offset_min: Option<i32>) -> String {
    let t = csv::local_text(now_ms, Some(offset_min.unwrap_or(0))); // "YYYY-MM-DD HH:MM:SS"
    let ymd: String = t.chars().take(10).filter(char::is_ascii_digit).collect(); // "YYYYMMDD"
    format!("pcdeck-summary-{alias}-{ymd}.json")
}

/// 고른 위치(`target`)에 `bytes` 를 쓴다. 판정에 걸리면 아무것도 만들지 않는다.
pub fn write_file(home: &DataHome, target: &Path, bytes: &[u8]) -> Result<Saved, ExportError> {
    export::check_target(home, target)?;
    file::write_replacing(target, |out| out.write_all(bytes))?;
    let file_name = target.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
    Ok(Saved { file_name, size_bytes: bytes.len() })
}

/// `summary_exported`(`report_version`·`window_days`·`size_bytes`) 한 행 — 행위자 사용자. 파일 저장이 끝난 직후에 부른다.
pub fn log_exported(conn: &Connection, size_bytes: usize, now_ms: i64) -> Result<i64, EventLogError> {
    let rec = EventRecord::new(EventKind::SummaryExported, Level::Info, Actor::User, now_ms)
        .detail("report_version", REPORT_VERSION)
        .detail("window_days", WINDOW_DAYS)
        .detail("size_bytes", i64::try_from(size_bytes).unwrap_or(i64::MAX));
    event_log::write(conn, &rec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_name_uses_the_local_date() {
        // 2026-11-20 00:30 UTC, 한국(+9h) → 같은 날 09:30, 미국 서부(-8h) → 11월 19일
        let ms = 1_795_134_600_000;
        assert_eq!(default_file_name("pc1", ms, Some(540)), "pcdeck-summary-pc1-20261120.json");
        assert_eq!(default_file_name("내 PC", ms, Some(-480)), "pcdeck-summary-내 PC-20261119.json");
        assert_eq!(default_file_name("a-b_c", ms, None), "pcdeck-summary-a-b_c-20261120.json", "시차를 모르면 UTC 날짜");
    }
}
