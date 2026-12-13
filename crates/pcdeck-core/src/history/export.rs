//! CSV 내보내기 (F-11.2 — 03 `[R7 S7]`): 기간의 `resource_samples` 와 `event_log`(어휘 안의 kind 만)를 시각 순으로 한 파일에.
//!
//! - 읽기만 한다. `event_log` 에 내보내기 기록을 남기지 않는다(새 kind 는 §4.5 결정 대상).
//! - 저장 위치 판정([`check_target`]): 절대 경로·파일 이름 있음·부모 폴더 있음, **pcdeck 데이터 폴더 안이면 거부**(DB·WAL·열쇠 옆에
//!   사본을 만들지 않는다), 시험 모드면 데이터 폴더 잠금(`DataHome::guard_path`)도 통과해야 한다.
//! - 상한: 표본 [`MAX_SAMPLE_ROWS`]·이벤트 [`MAX_EVENT_ROWS`] — 넘으면 **오래된 쪽**을 자르고 `truncated`. 표본은 한 줄씩 흘려 쓰고
//!   (E1 10초 간격 30일 ≈ 26만 행이어도 메모리에 쌓지 않는다) 이벤트(≤ 5만)는 먼저 읽어 시각 순으로 끼워 넣는다.
//! - 이벤트 질의는 `kind IN (EventKind::ALL 전부)` 로 `idx_event_log_kind (kind, ts_ms)` 를 탄다(시각만 보는 색인이 없어서 — DDL 은 바꾸지 않는다).
//!   표본 질의는 `idx_resource_samples_ts`.

use super::csv::{self, EventRow, SampleRow};
use super::{Range, Window, file};
use crate::event_log::EventKind;
use crate::home::DataHome;
use rusqlite::{Connection, params};
use std::fmt;
use std::io::{self, Write};
use std::path::Path;

pub const MAX_SAMPLE_ROWS: i64 = 300_000;
pub const MAX_EVENT_ROWS: i64 = 50_000;

/// 화면 문구 (03 `[R7 S7]` 원문과 같다 — 시험이 대조한다). 원본 = 문구 표 `resp_history.rs`, 여기는 그 한국어(앱 크레이트 호환).
pub mod text {
    use crate::i18n::table::resp_history as t;

    pub const INSIDE_DATA_FOLDER: &str = t::INSIDE_DATA_FOLDER.ko;
    pub const WRITE_FAILED: &str = t::WRITE_FAILED.ko;
    pub const READ_FAILED: &str = t::READ_FAILED.ko;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportOutcome {
    /// 경로가 아니라 파일 이름만(화면 결과 줄 "저장했습니다: <파일 이름>")
    pub file_name: String,
    pub sample_rows: i64,
    pub event_rows: i64,
    pub truncated: bool,
}

#[derive(Debug)]
pub enum ExportError {
    /// 데이터 폴더 안·시험 모드 잠금에 걸림
    InsideDataFolder,
    /// 절대 경로가 아님·파일 이름 없음·부모 폴더 없음
    BadTarget,
    Io(io::ErrorKind),
    Db(rusqlite::Error),
}

impl ExportError {
    /// 화면에 보일 문구(경로 없음).
    pub fn message_ko(&self) -> &'static str {
        self.text().ko
    }

    /// 화면에 보일 문구의 표 줄.
    pub fn text(&self) -> crate::i18n::Text {
        use crate::i18n::table::resp_history as t;
        match self {
            ExportError::InsideDataFolder => t::INSIDE_DATA_FOLDER,
            ExportError::BadTarget | ExportError::Io(_) => t::WRITE_FAILED,
            ExportError::Db(_) => t::READ_FAILED,
        }
    }

    /// 기록용 짧은 이름(경로·값 없음).
    pub fn code(&self) -> String {
        match self {
            ExportError::InsideDataFolder => "inside_data_folder".into(),
            ExportError::BadTarget => "bad_target".into(),
            ExportError::Io(k) => format!("io_{k:?}"),
            ExportError::Db(_) => "db".into(),
        }
    }
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message_ko())
    }
}

impl std::error::Error for ExportError {}

impl From<rusqlite::Error> for ExportError {
    fn from(e: rusqlite::Error) -> Self {
        ExportError::Db(e)
    }
}

impl From<io::Error> for ExportError {
    fn from(e: io::Error) -> Self {
        ExportError::Io(e.kind())
    }
}

/// 기본 파일 이름 `pcdeck-기록-<YYYYMMDD>-<기간>.csv` (날짜 = 이 PC 현지 날짜, 이름 = 지금 언어 — 영어면 `pcdeck-history-…`).
pub fn default_file_name(range: Range, year: i32, month: u32, day: u32) -> String {
    let date = format!("{year:04}{month:02}{day:02}");
    crate::i18n::table::resp_history::FILE_NAME.now_with(&[("date", &date), ("range", range.as_str())])
}

/// [`default_file_name`] 의 날짜를 `now_ms` 와 현지 차이(분)로 정한다(모르면 UTC 날짜).
pub fn default_file_name_at(range: Range, now_ms: i64, offset_min: Option<i32>) -> String {
    let t = csv::local_text(now_ms, Some(offset_min.unwrap_or(0))); // "YYYY-MM-DD HH:MM:SS"
    let num = |a: usize, b: usize| t.get(a..b).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    default_file_name(range, num(0, 4) as i32, num(5, 7), num(8, 10))
}

/// 저장 위치 판정. 통과하면 `Ok`.
///
/// 데이터 폴더 안인지는 `home::path_norm::within` 하나로 본다 — 글자 정규화(`/`·`.`·`..`·`\\?\`·대소문자)와 실제 위치
/// (정션·심볼릭 링크 해석) 두 단계 중 어느 쪽이라도 안이면 안이다(실패 시 안전한 쪽, `guard_path` 와 같은 판정).
pub fn check_target(home: &DataHome, target: &Path) -> Result<(), ExportError> {
    if !target.is_absolute() || target.file_name().is_none() {
        return Err(ExportError::BadTarget);
    }
    let parent = target.parent().ok_or(ExportError::BadTarget)?;
    // 부모 폴더가 없으면 BadTarget(판정 전에 — 없는 폴더에는 쓸 수 없다).
    std::fs::canonicalize(parent).map_err(|_| ExportError::BadTarget)?;
    if crate::home::path_norm::within(parent, home.root()) {
        return Err(ExportError::InsideDataFolder);
    }
    home.guard_path(target).map_err(|_| ExportError::InsideDataFolder)?;
    Ok(())
}

const SAMPLE_COLUMNS: &str = "ts_ms, commit_used_bytes, commit_limit_bytes, avail_phys_bytes, total_phys_bytes, pagefile_used_bytes, \
     cpu_percent, disk_free_bytes, disk_total_bytes, on_battery, page_input_per_sec, disk_queue_length, gpu_util_percent, \
     net_recv_bytes_per_sec, net_sent_bytes_per_sec, active_run_id";

/// 이벤트 질의 원문(`EventKind::ALL` 전부를 `IN` 으로 — 색인을 타게).
pub fn events_sql() -> String {
    let kinds: Vec<String> = EventKind::ALL.iter().map(|k| format!("'{}'", k.as_str())).collect();
    format!(
        "SELECT ts_ms, kind, level, actor, detail_json FROM event_log WHERE kind IN ({}) AND ts_ms >= ?1 AND ts_ms < ?2 \
         ORDER BY ts_ms DESC, id DESC LIMIT ?3",
        kinds.join(", ")
    )
}

/// 표본 질의 원문(`?3`·`?4` = 잘라 낸 뒤의 첫 행 (ts_ms, id) — 자르지 않으면 (from, 0)).
pub fn samples_sql() -> String {
    format!(
        "SELECT {SAMPLE_COLUMNS} FROM resource_samples WHERE ts_ms >= ?1 AND ts_ms < ?2 AND (ts_ms > ?3 OR (ts_ms = ?3 AND id >= ?4)) \
         ORDER BY ts_ms, id"
    )
}

/// 기간의 이벤트(오래된 것부터, 상한을 넘으면 최근 것만). 반환: (행, 잘렸나).
pub fn read_events(conn: &Connection, w: &Window) -> rusqlite::Result<(Vec<EventRow>, bool)> {
    let mut stmt = conn.prepare(&events_sql())?;
    let mut rows: Vec<EventRow> = Vec::new();
    let mut seen = 0i64;
    let mut it = stmt.query(params![w.from_ms, w.to_ms, MAX_EVENT_ROWS + 1])?;
    while let Some(r) = it.next()? {
        seen += 1;
        if seen > MAX_EVENT_ROWS {
            break;
        }
        let kind_text: String = r.get(1)?;
        let Some(kind) = EventKind::parse(&kind_text) else { continue };
        let detail: Option<String> = r.get(4)?;
        rows.push(EventRow {
            ts_ms: r.get(0)?,
            kind,
            level: r.get(2)?,
            actor: r.get(3)?,
            detail: csv::clean_detail(kind, detail.as_deref()),
        });
    }
    rows.reverse();
    Ok((rows, seen > MAX_EVENT_ROWS))
}

/// 표본 시작점 — 상한을 넘으면 최근 [`MAX_SAMPLE_ROWS`] 행의 첫 (ts_ms, id). 반환: (시작점, 잘렸나).
fn sample_cutoff(conn: &Connection, w: &Window) -> rusqlite::Result<((i64, i64), bool)> {
    let count: i64 = conn.query_row(
        "SELECT count(*) FROM resource_samples WHERE ts_ms >= ?1 AND ts_ms < ?2",
        params![w.from_ms, w.to_ms],
        |r| r.get(0),
    )?;
    if count <= MAX_SAMPLE_ROWS {
        return Ok(((w.from_ms, 0), false));
    }
    let cut = conn.query_row(
        "SELECT ts_ms, id FROM resource_samples WHERE ts_ms >= ?1 AND ts_ms < ?2 ORDER BY ts_ms DESC, id DESC LIMIT 1 OFFSET ?3",
        params![w.from_ms, w.to_ms, MAX_SAMPLE_ROWS - 1],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok((cut, true))
}

fn sample_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<SampleRow> {
    Ok(SampleRow {
        ts_ms: r.get(0)?,
        commit_used_bytes: r.get(1)?,
        commit_limit_bytes: r.get(2)?,
        avail_phys_bytes: r.get(3)?,
        total_phys_bytes: r.get(4)?,
        pagefile_used_bytes: r.get(5)?,
        cpu_percent: r.get(6)?,
        disk_free_bytes: r.get(7)?,
        disk_total_bytes: r.get(8)?,
        on_battery: r.get(9)?,
        page_input_per_sec: r.get(10)?,
        disk_queue_length: r.get(11)?,
        gpu_util_percent: r.get(12)?,
        net_recv_bytes_per_sec: r.get(13)?,
        net_sent_bytes_per_sec: r.get(14)?,
        active_run_id: r.get(15)?,
    })
}

/// 창의 CSV 를 `out` 에 쓴다(BOM·머리 줄 포함). `offset_min` = 그 UTC 시각의 현지 차이(분). 반환: (표본 행, 이벤트 행, 잘렸나).
pub fn write_csv(
    conn: &Connection,
    w: &Window,
    offset_min: &dyn Fn(i64) -> Option<i32>,
    out: &mut dyn Write,
) -> Result<(i64, i64, bool), ExportError> {
    let (events, events_cut) = read_events(conn, w)?;
    let ((cut_ts, cut_id), samples_cut) = sample_cutoff(conn, w)?;
    out.write_all(csv::BOM.as_bytes())?;
    out.write_all(csv::header().as_bytes())?;
    let mut ev = events.iter().peekable();
    let mut samples = 0i64;
    let mut stmt = conn.prepare(&samples_sql())?;
    let mut rows = stmt.query(params![w.from_ms, w.to_ms, cut_ts, cut_id])?;
    while let Some(r) = rows.next()? {
        let s = sample_row(r)?;
        while let Some(e) = ev.next_if(|e| e.ts_ms < s.ts_ms) {
            out.write_all(csv::event_line(e, offset_min(e.ts_ms)).as_bytes())?;
        }
        out.write_all(csv::sample_line(&s, offset_min(s.ts_ms)).as_bytes())?;
        samples += 1;
    }
    for e in ev {
        out.write_all(csv::event_line(e, offset_min(e.ts_ms)).as_bytes())?;
    }
    Ok((samples, events.len() as i64, events_cut || samples_cut))
}

/// 내보내기 한 번: 위치 판정 → 임시 파일에 쓰기 → 이름 바꾸기.
pub fn export(
    conn: &Connection,
    home: &DataHome,
    range: Range,
    now_ms: i64,
    target: &Path,
    offset_min: &dyn Fn(i64) -> Option<i32>,
) -> Result<ExportOutcome, ExportError> {
    check_target(home, target)?;
    let w = Window::ending_at(range, now_ms);
    let mut counts: Result<(i64, i64, bool), ExportError> = Ok((0, 0, false));
    let wrote = file::write_replacing(target, |out| {
        counts = write_csv(conn, &w, offset_min, out);
        match &counts {
            Ok(_) => Ok(()),
            // 쓰다 실패하면 이름을 바꾸지 않는다(대상은 그대로)
            Err(e) => Err(io::Error::other(e.code())),
        }
    });
    let (sample_rows, event_rows, truncated) = counts?;
    wrote?;
    let file_name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(ExportOutcome { file_name, sample_rows, event_rows, truncated })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_name_uses_local_date_and_range() {
        assert_eq!(default_file_name(Range::Week, 2026, 11, 9), "pcdeck-기록-20261109-7d.csv");
        assert_eq!(default_file_name(Range::Day, 2026, 1, 1), "pcdeck-기록-20260101-24h.csv");
        // 2025-11-18 20:00 UTC = 한국 2025-11-19 05:00 — 현지 날짜
        let t = 1_763_496_000_000;
        assert_eq!(default_file_name_at(Range::Month, t, Some(540)), "pcdeck-기록-20251119-30d.csv");
        assert_eq!(default_file_name_at(Range::Month, t, None), "pcdeck-기록-20251118-30d.csv");
    }

    fn temp_root(name: &str) -> std::path::PathBuf {
        // 이 시험 묶음이 끝날 때 정리된다(R-018) — 만들기 전에 등록한다
        let dir = crate::test_dir::fresh_path("pcdeck-core-unit", name);
        crate::test_dir::own(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 데이터 폴더 안 판정이 어떤 철자로 적어도 같다(대소문자·`/`·`..`·`\\?\`·조각 경계·조상).
    /// 운영 모드 객체라 `guard_path` 는 아무것도 막지 않는다 — 이 판정 하나만 본다.
    #[test]
    fn check_target_refuses_the_data_folder_in_any_spelling() {
        let base = temp_root("export-target");
        let root = base.join("PcDeck");
        let sibling = base.join("PcDeck2");
        let outside = base.join("other");
        for d in [root.join("sub"), sibling.clone(), outside.clone()] {
            std::fs::create_dir_all(&d).unwrap();
        }
        let home = DataHome::production_at_for_unit_test(root.clone());
        let inside = |p: std::path::PathBuf| matches!(check_target(&home, &p), Err(ExportError::InsideDataFolder));
        let s = root.to_string_lossy().into_owned();
        assert!(inside(root.join("x.csv")));
        assert!(inside(std::path::PathBuf::from(s.to_uppercase()).join("SUB").join("x.csv")), "대소문자");
        assert!(inside(std::path::PathBuf::from(s.replace('\\', "/")).join("sub/x.csv")), "슬래시");
        assert!(inside(outside.join("..").join("PcDeck").join("x.csv")), "`..` 로 돌아 들어옴");
        assert!(inside(root.join("sub").join(".").join("x.csv")), "`.`");
        assert!(inside(std::path::PathBuf::from(format!(r"\\?\{s}")).join("x.csv")), "verbatim 접두");
        // 바깥: 이름이 이어진 형제·조상·다른 폴더
        assert!(check_target(&home, &sibling.join("x.csv")).is_ok(), "PcDeck2 는 PcDeck 안이 아니다");
        assert!(check_target(&home, &base.join("x.csv")).is_ok(), "조상 폴더는 안이 아니다");
        assert!(check_target(&home, &outside.join("x.csv")).is_ok());
        // 부모 폴더 없음·상대 경로는 판정 전에 BadTarget
        assert!(matches!(check_target(&home, &root.join("missing").join("x.csv")), Err(ExportError::BadTarget)));
        assert!(matches!(check_target(&home, Path::new("x.csv")), Err(ExportError::BadTarget)));
    }
}
