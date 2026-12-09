//! IF-09 나의 기록 명령 (03 §5.10 "나의 기록" 행, `[R7 S7]`) — 대시보드 홈 "나의 기록" 카드만 쓴다. 처리 대상은 [`crate::history`].
//! 이 파일은 파일·DB 에 직접 닿지 않는다(해석과 응답 모양만) — 읽기·쓰기는 앱의 대시보드 작업 스레드가 자기 DB 연결로 한다.
//!
//! | 명령 | 인자 | 응답 `ok` | 오류 |
//! |---|---|---|---|
//! | `history.series` | `range`(`24h`/`7d`/`30d`), `metric?`(`commit`/`avail_phys`/`disk_free`/`cpu` — 없으면 넷 다) | [`series_value`] | `INVALID_REQUEST`·`LOCAL_REFUSED`·`INTERNAL` |
//! | `history.export_csv` | `range` | [`export_value`] `{saved, canceled, file_name, sample_rows, event_rows, truncated}` — **경로 없음, 파일 이름만** | `INVALID_REQUEST`(데이터 폴더 안)·`BUSY`(대화상자가 이미 열림)·`INTERNAL`·`LOCAL_REFUSED` |
//!
//! **이 명령들은 화면에서만 들어온다** — 기기 간 메시지 처리기·패널에는 대응 경로가 없다.

use super::modes::only_keys;
use super::request::{Args, RequestError, envelope};
use crate::error::{CoreError, ErrorCode};
use crate::history::export::{ExportError, ExportOutcome};
use crate::history::series::Series;
use crate::history::{Metric, Range};
use crate::json::{Number, Object, Value};

/// 화면 문구 (03 `[R7 S7]` 원문) — 원본 = 문구 표 `resp_history.rs`, 여기는 그 한국어(앱 크레이트 호환 — T-B4b 에서 키로).
pub mod text {
    use crate::i18n::table::resp_history as t;

    /// 앱이 기록을 읽을 수 없는 실행(안전 모드·시작 전)
    pub const UNAVAILABLE: &str = t::UNAVAILABLE.ko;
    /// 저장 대화상자가 이미 열려 있음
    pub const DIALOG_BUSY: &str = t::DIALOG_BUSY.ko;
    pub use crate::history::export::text::{INSIDE_DATA_FOLDER, READ_FAILED, WRITE_FAILED};
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryCommand {
    Series { range: Range, metric: Option<Metric> },
    ExportCsv { range: Range },
}

impl HistoryCommand {
    pub const NAMES: [&'static str; 2] = ["history.series", "history.export_csv"];

    pub fn name(&self) -> &'static str {
        match self {
            HistoryCommand::Series { .. } => "history.series",
            HistoryCommand::ExportCsv { .. } => "history.export_csv",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryRequest {
    pub id: i64,
    pub command: HistoryCommand,
}

/// 이 묶음의 명령 이름인가(`history.` 로 시작).
pub fn is_history_family(cmd: &str) -> bool {
    cmd.starts_with("history.")
}

impl HistoryRequest {
    /// 다른 묶음이면 `Ok(None)`, 이 묶음인데 모르는 명령·인자 오류면 `UNSUPPORTED_TYPE`·`INVALID_REQUEST`.
    pub fn decode(text: &str) -> Result<Option<HistoryRequest>, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        Self::from_args(id, &cmd, &args)
    }

    /// 다리가 봉투를 한 번만 풀고 명령 이름으로 묶음을 고른 뒤 넘기는 길(`cd0f00f` 의 방식 — 인자는 버릴 때 지운다).
    pub fn from_parts(id: i64, cmd: &str, args: Object) -> Result<Option<HistoryRequest>, RequestError> {
        let args = Args(args);
        Self::from_args(id, cmd, &args)
    }

    fn from_args(id: i64, cmd: &str, args: &Object) -> Result<Option<HistoryRequest>, RequestError> {
        if !is_history_family(cmd) {
            return Ok(None);
        }
        let command = parse(cmd, args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(Some(HistoryRequest { id, command }))
    }
}

fn range_arg(args: &Object) -> Result<Range, CoreError> {
    match args.get("range") {
        Some(Value::String(s)) => Range::parse(s).ok_or_else(|| CoreError::invalid_text("request.range_values")),
        Some(_) => Err(CoreError::invalid_text("request.range_string")),
        None => Err(CoreError::invalid_text("request.range_required")),
    }
}

fn parse(cmd: &str, args: &Object) -> Result<HistoryCommand, CoreError> {
    match cmd {
        "history.series" => {
            only_keys(args, &["range", "metric"])?;
            let range = range_arg(args)?;
            let metric = match args.get("metric") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => Some(
                    Metric::parse(s).ok_or_else(|| CoreError::invalid_text("request.metric_values"))?,
                ),
                Some(_) => return Err(CoreError::invalid_text("request.metric_string")),
            };
            Ok(HistoryCommand::Series { range, metric })
        }
        "history.export_csv" => {
            only_keys(args, &["range"])?;
            Ok(HistoryCommand::ExportCsv { range: range_arg(args)? })
        }
        _ => Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    }
}

/// 유한한 값만 수로(아니면 null). `digits` 자리에서 반올림.
fn num(v: f64, digits: i32) -> Value {
    let p = 10f64.powi(digits);
    Number::from_f64((v * p).round() / p).map_or(Value::Null, Value::Number)
}

fn digits_for(m: Metric) -> i32 {
    match m {
        Metric::Commit => 4,
        Metric::Cpu => 2,
        Metric::AvailPhys | Metric::DiskFree => 0,
    }
}

/// `history.series` 응답 (03 §5.10). 발표 모드면 `runs[].name` 이 이미 가려져 있다(코어 `history::series::run_spans`).
pub fn series_value(s: &Series) -> Value {
    let mut series = Object::new();
    for m in &s.metrics {
        let d = digits_for(m.metric);
        let points: Vec<Value> = m
            .points
            .iter()
            .map(|p| {
                Value::object([
                    ("t_ms", Value::from(p.t_ms)),
                    ("n", Value::from(p.n)),
                    ("min", num(p.min, d)),
                    ("avg", num(p.avg, d)),
                    ("max", num(p.max, d)),
                ])
            })
            .collect();
        series.insert(
            m.metric.as_str().to_owned(),
            Value::object([("unit", Value::from(m.metric.unit())), ("points", Value::Array(points))]),
        );
    }
    let gaps = s.gaps.iter().map(|g| Value::object([("from_ms", Value::from(g.from_ms)), ("to_ms", Value::from(g.to_ms))])).collect();
    let runs = s
        .runs
        .iter()
        .map(|r| {
            Value::object([
                ("run_id", Value::from(r.run_id)),
                ("start_ms", Value::from(r.start_ms)),
                ("end_ms", Value::from(r.end_ms)),
                ("name", Value::from(r.name.as_str())),
                ("state", Value::from(r.state.as_str())),
            ])
        })
        .collect();
    let glitches =
        s.glitches.iter().map(|g| Value::object([("t_ms", Value::from(g.t_ms)), ("symptom", Value::from(g.symptom.as_str()))])).collect();
    Value::object([
        ("range", Value::from(s.window.range.as_str())),
        ("from_ms", Value::from(s.window.from_ms)),
        ("to_ms", Value::from(s.window.to_ms)),
        ("now_ms", Value::from(s.window.now_ms)),
        ("bucket_ms", Value::from(s.window.bucket_ms)),
        ("sample_count", Value::from(s.sample_count)),
        ("series", Value::Object(series)),
        ("total_phys_bytes", Value::from(s.total_phys_bytes)),
        ("disk_total_bytes", Value::from(s.disk_total_bytes)),
        ("gaps", Value::Array(gaps)),
        ("runs", Value::Array(runs)),
        ("runs_truncated", Value::from(s.runs_truncated)),
        ("glitches", Value::Array(glitches)),
        ("glitches_truncated", Value::from(s.glitches_truncated)),
        ("presentation", Value::from(s.presentation)),
    ])
}

/// `history.export_csv` 응답. `None` = 사용자가 대화상자를 취소함.
pub fn export_value(outcome: Option<&ExportOutcome>) -> Value {
    match outcome {
        Some(o) => Value::object([
            ("saved", Value::from(true)),
            ("canceled", Value::from(false)),
            ("file_name", Value::from(o.file_name.as_str())),
            ("sample_rows", Value::from(o.sample_rows)),
            ("event_rows", Value::from(o.event_rows)),
            ("truncated", Value::from(o.truncated)),
        ]),
        None => Value::object([
            ("saved", Value::from(false)),
            ("canceled", Value::from(true)),
            ("file_name", Value::Null),
            ("sample_rows", Value::from(0i64)),
            ("event_rows", Value::from(0i64)),
            ("truncated", Value::from(false)),
        ]),
    }
}

/// 내보내기 오류 → IF-09 오류(경로 없음).
pub fn export_error(e: &ExportError) -> CoreError {
    match e {
        ExportError::InsideDataFolder => CoreError::invalid_text(e.text().key),
        _ => CoreError::text(ErrorCode::Internal, e.text().key),
    }
}

/// 읽기 실패(DB) → IF-09 오류.
pub fn read_error() -> CoreError {
    CoreError::text(ErrorCode::Internal, crate::i18n::table::resp_history::READ_FAILED.key)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn dec(t: &str) -> Result<Option<HistoryRequest>, RequestError> {
        HistoryRequest::decode(t)
    }

    #[test]
    fn parses_commands_and_rejects_bad_args() {
        assert_eq!(dec(r#"{"v":1,"id":1,"cmd":"overview.get"}"#).unwrap(), None);
        let ok = |t: &str| dec(t).unwrap().unwrap().command;
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"history.series","args":{"range":"7d"}}"#), HistoryCommand::Series {
            range: Range::Week,
            metric: None
        });
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"history.series","args":{"range":"24h","metric":"cpu"}}"#), HistoryCommand::Series {
            range: Range::Day,
            metric: Some(Metric::Cpu)
        });
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"history.export_csv","args":{"range":"30d"}}"#), HistoryCommand::ExportCsv {
            range: Range::Month
        });
        for t in [
            r#"{"v":1,"id":1,"cmd":"history.series"}"#,
            r#"{"v":1,"id":1,"cmd":"history.series","args":{"range":"1y"}}"#,
            r#"{"v":1,"id":1,"cmd":"history.series","args":{"range":7}}"#,
            r#"{"v":1,"id":1,"cmd":"history.series","args":{"range":"7d","metric":"gpu"}}"#,
            r#"{"v":1,"id":1,"cmd":"history.series","args":{"range":"7d","x":1}}"#,
            r#"{"v":1,"id":1,"cmd":"history.export_csv","args":{"range":"7d","path":"C:\\x.csv"}}"#,
            r#"{"v":1,"id":1,"cmd":"history.export_csv"}"#,
        ] {
            let e = dec(t).unwrap_err();
            assert_eq!((e.id, e.error.code), (Some(1), ErrorCode::InvalidRequest), "{t}");
        }
        assert_eq!(dec(r#"{"v":1,"id":1,"cmd":"history.delete"}"#).unwrap_err().error.code, ErrorCode::UnsupportedType);
    }

    #[test]
    fn page_cannot_choose_the_export_path() {
        // 경로 인자는 계약에 없다 — 저장 위치는 사용자가 대화상자에서만 고른다
        let e = dec(r#"{"v":1,"id":3,"cmd":"history.export_csv","args":{"range":"24h","file":"x"}}"#).unwrap_err();
        assert_eq!(e.error.code, ErrorCode::InvalidRequest);
    }
}
