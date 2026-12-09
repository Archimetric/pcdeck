//! 추이 그래프 자료 (F-11.1) — `resource_samples` 칸별 묶음, 기록 없음 구간, 모드 실행 구간, 끊김 표시.
//!
//! 질의는 셋(모두 상한이 있다):
//! 1. 표본 묶음 — `idx_resource_samples_ts` 범위 검색 한 번으로 칸마다 표본 수 + 항목 넷의 (값 수·최저·평균·최고). 결과 ≤ 칸 수.
//!    E1 기간(10초 간격)이면 30일 ≈ 26만 행이지만 SQLite 가 묶어서 돌려주므로 메모리에 행을 쌓지 않는다.
//! 2. 모드 실행 — `mode_runs` 에는 시각 색인이 없다(03 §4.3 DDL 을 바꾸지 않는다 — 보고 대상). 90일 보존이라 표가 작아 끝까지 읽되
//!    `LIMIT` 으로 [`MAX_RUNS`]+1 에서 멈춘다(최근 것부터).
//! 3. 끊김 표시 — `idx_event_log_kind (kind, ts_ms)` 로 `glitch_marker` 의 범위만, [`MAX_GLITCHES`]+1 에서 멈춘다.
//!
//! 칸 묶음 → 점·기록 없음 구간 만들기는 순수 함수([`assemble`])라 합성 표본으로 시험한다.

use super::{MAX_GLITCHES, MAX_RUNS, Metric, Range, Window, masked_mode_name};
use crate::event_log::is_identifier;
use crate::json::{self, Value};
use rusqlite::{Connection, OptionalExtension, params};

/// 칸 하나의 한 항목 요약 (그 칸에 그 항목 값이 하나 이상 있을 때만 만든다).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    /// 칸 시작 시각(UTC ms)
    pub t_ms: i64,
    /// 이 항목 값이 있던 표본 수
    pub n: i64,
    pub min: f64,
    pub avg: f64,
    pub max: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MetricSeries {
    pub metric: Metric,
    pub points: Vec<Point>,
}

/// 표본이 하나도 없던 구간 `[from_ms, to_ms)` (지금 이후는 넣지 않는다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    pub from_ms: i64,
    pub to_ms: i64,
}

/// 모드 실행 구간 하나.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunSpan {
    pub run_id: i64,
    pub start_ms: i64,
    /// `None` = 진행 중
    pub end_ms: Option<i64>,
    /// 발표 모드면 [`masked_mode_name`]
    pub name: String,
    /// `mode_runs.state` (DDL CHECK 값)
    pub state: String,
}

/// 끊김 표시 하나 (`glitch_marker`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Glitch {
    pub t_ms: i64,
    /// §4.5 `symptom` 값(식별자 모양이 아니거나 없으면 `unspecified`)
    pub symptom: String,
}

/// `history.series` 의 내용.
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub window: Window,
    /// 창 안 표본 행 수
    pub sample_count: i64,
    pub metrics: Vec<MetricSeries>,
    /// 창 끝 이전 마지막 표본의 전체 물리 메모리·디스크 크기(그래프 축 — 없으면 `None`)
    pub total_phys_bytes: Option<i64>,
    pub disk_total_bytes: Option<i64>,
    pub gaps: Vec<Gap>,
    pub runs: Vec<RunSpan>,
    pub runs_truncated: bool,
    pub glitches: Vec<Glitch>,
    pub glitches_truncated: bool,
    pub presentation: bool,
}

/// SQL 이 돌려준 칸 하나: (칸 번호, 표본 수, 항목별 (값 수, 최저, 평균, 최고) — [`Metric::ALL`] 순서).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BucketRow {
    pub index: i64,
    pub samples: i64,
    pub values: [(i64, Option<f64>, Option<f64>, Option<f64>); 4],
}

/// 칸 묶음 → 항목별 점 + 기록 없음 구간 (순수). `rows` 는 칸 번호 순이 아니어도 된다. 창 밖 칸 번호·표본 0 인 칸은 무시한다.
/// 반환: (요청한 항목 순서의 점들, 기록 없음 구간, 창 안 표본 수).
pub fn assemble(window: &Window, metrics: &[Metric], rows: &[BucketRow]) -> (Vec<MetricSeries>, Vec<Gap>, i64) {
    let n = window.buckets();
    let mut present = vec![false; usize::try_from(n).unwrap_or(0)];
    let mut sorted: Vec<&BucketRow> = rows.iter().filter(|r| r.index >= 0 && r.index < n && r.samples > 0).collect();
    sorted.sort_by_key(|r| r.index);
    let mut sample_count = 0i64;
    for r in &sorted {
        present[r.index as usize] = true;
        sample_count += r.samples;
    }
    let series = metrics
        .iter()
        .map(|&m| {
            let slot = Metric::ALL.iter().position(|x| *x == m).unwrap_or(0);
            let points = sorted
                .iter()
                .filter_map(|r| {
                    let (count, min, avg, max) = r.values[slot];
                    match (count > 0, min, avg, max) {
                        (true, Some(min), Some(avg), Some(max)) if min.is_finite() && avg.is_finite() && max.is_finite() => {
                            Some(Point { t_ms: window.bucket_start(r.index), n: count, min, avg, max })
                        }
                        _ => None,
                    }
                })
                .collect();
            MetricSeries { metric: m, points }
        })
        .collect();
    // 기록 없음: 지금이 든 칸까지만(그 뒤는 아직 오지 않은 시간)
    let last = window.now_bucket();
    let mut gaps = Vec::new();
    let mut open: Option<i64> = None;
    for i in 0..=last {
        let missing = !present[i as usize];
        match (missing, open) {
            (true, None) => open = Some(i),
            (false, Some(s)) => {
                gaps.push(Gap { from_ms: window.bucket_start(s), to_ms: window.bucket_start(i) });
                open = None;
            }
            _ => {}
        }
    }
    if let Some(s) = open {
        let end = window.bucket_start(last + 1).min(window.now_ms.max(window.bucket_start(s)));
        if end > window.bucket_start(s) {
            gaps.push(Gap { from_ms: window.bucket_start(s), to_ms: end });
        }
    }
    (series, gaps, sample_count)
}

/// 표본 묶음 SQL — 칸 번호 = (ts_ms - from) / bucket. 항목 식은 [`Metric::sql_expr`](고정 글자).
fn bucket_sql() -> String {
    let inner: Vec<String> = Metric::ALL.iter().enumerate().map(|(i, m)| format!("{} AS v{i}", m.sql_expr())).collect();
    let aggs: Vec<String> = (0..Metric::ALL.len()).map(|i| format!("count(v{i}), min(v{i}), avg(v{i}), max(v{i})")).collect();
    format!(
        "SELECT (ts_ms - ?1) / ?3 AS b, count(*), {} FROM (SELECT ts_ms, {} FROM resource_samples WHERE ts_ms >= ?1 AND ts_ms < ?2) \
         GROUP BY b ORDER BY b",
        aggs.join(", "),
        inner.join(", ")
    )
}

/// 모드 실행 구간 질의 — 끝 = 되돌린 시각 → 복구 시각 → 끝난 상태면 적용 시각(없으면 시작) → 아직이면 `NULL`(진행 중). 시각 색인이
/// 없어 표를 읽되 `LIMIT` 으로 멈춘다(시험이 질의 계획을 본다).
pub const RUNS_SQL: &str = "SELECT id, preset_name, state, started_at_ms, \
     CASE WHEN reverted_at_ms IS NOT NULL THEN reverted_at_ms \
          WHEN recovered_at_ms IS NOT NULL THEN recovered_at_ms \
          WHEN state IN ('reverted', 'revert_failed', 'completed') THEN coalesce(applied_at_ms, started_at_ms) \
          ELSE NULL END AS end_ms \
     FROM mode_runs WHERE started_at_ms < ?2 AND (end_ms IS NULL OR end_ms >= ?1) \
     ORDER BY started_at_ms DESC, id DESC LIMIT ?3";

pub const GLITCH_SQL: &str = "SELECT ts_ms, detail_json FROM event_log WHERE kind = 'glitch_marker' AND ts_ms >= ?1 AND ts_ms < ?2 \
     ORDER BY ts_ms, id LIMIT ?3";

/// 질의 계획 시험용 — 표본 묶음 SQL 원문.
pub fn bucket_sql_text() -> String {
    bucket_sql()
}

/// 칸 묶음 행을 읽는다.
pub fn bucket_rows(conn: &Connection, window: &Window) -> rusqlite::Result<Vec<BucketRow>> {
    let mut stmt = conn.prepare(&bucket_sql())?;
    let rows = stmt.query_map(params![window.from_ms, window.to_ms, window.bucket_ms], |r| {
        let mut values = [(0i64, None, None, None); 4];
        for (i, v) in values.iter_mut().enumerate() {
            let base = 2 + i * 4;
            *v = (r.get(base)?, r.get(base + 1)?, r.get(base + 2)?, r.get(base + 3)?);
        }
        Ok(BucketRow { index: r.get(0)?, samples: r.get(1)?, values })
    })?;
    rows.collect()
}

/// 모드 실행 구간(창과 겹치는 것, 최근 [`MAX_RUNS`]개 — 시작 시각 순으로 돌려준다). 반환: (구간, 잘렸나).
pub fn run_spans(conn: &Connection, window: &Window, presentation: bool) -> rusqlite::Result<(Vec<RunSpan>, bool)> {
    let mut stmt = conn.prepare(RUNS_SQL)?;
    let mut spans: Vec<RunSpan> = stmt
        .query_map(params![window.from_ms, window.to_ms, (MAX_RUNS + 1) as i64], |r| {
            let name: String = r.get(1)?;
            Ok(RunSpan {
                run_id: r.get(0)?,
                state: r.get(2)?,
                start_ms: r.get(3)?,
                end_ms: r.get(4)?,
                name: if presentation { masked_mode_name().to_owned() } else { name },
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let truncated = spans.len() > MAX_RUNS;
    spans.truncate(MAX_RUNS);
    spans.reverse();
    Ok((spans, truncated))
}

/// 끊김 표시(창 안, 오래된 것부터 [`MAX_GLITCHES`]개). 반환: (표시, 잘렸나).
pub fn glitches(conn: &Connection, window: &Window) -> rusqlite::Result<(Vec<Glitch>, bool)> {
    let mut stmt = conn.prepare(GLITCH_SQL)?;
    let mut out: Vec<Glitch> = stmt
        .query_map(params![window.from_ms, window.to_ms, (MAX_GLITCHES + 1) as i64], |r| {
            let detail: Option<String> = r.get(1)?;
            Ok(Glitch { t_ms: r.get(0)?, symptom: symptom_of(detail.as_deref()) })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let truncated = out.len() > MAX_GLITCHES;
    out.truncate(MAX_GLITCHES);
    Ok((out, truncated))
}

/// `detail_json` 의 `symptom`(식별자 모양만) — 없거나 모양이 틀리면 `unspecified`.
pub fn symptom_of(detail: Option<&str>) -> String {
    detail
        .and_then(|d| json::parse(d).ok())
        .and_then(|v| v.get("symptom").and_then(Value::as_str).map(str::to_owned))
        .filter(|s| is_identifier(s, 64))
        .unwrap_or_else(|| "unspecified".to_owned())
}

/// 창 끝 이전 마지막 표본의 (전체 물리 메모리, 디스크 전체) — 축의 위쪽 끝.
fn totals(conn: &Connection, window: &Window) -> rusqlite::Result<(Option<i64>, Option<i64>)> {
    conn.query_row(
        "SELECT total_phys_bytes, disk_total_bytes FROM resource_samples WHERE ts_ms < ?1 ORDER BY ts_ms DESC LIMIT 1",
        params![window.to_ms],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .map(|o| o.unwrap_or((None, None)))
}

/// `history.series` 한 번. `metrics` 가 비면 넷 다.
pub fn query(conn: &Connection, range: Range, metrics: &[Metric], now_ms: i64, presentation: bool) -> rusqlite::Result<Series> {
    let window = Window::ending_at(range, now_ms);
    let wanted: Vec<Metric> = if metrics.is_empty() { Metric::ALL.to_vec() } else { metrics.to_vec() };
    let rows = bucket_rows(conn, &window)?;
    let (metrics, gaps, sample_count) = assemble(&window, &wanted, &rows);
    let (total_phys_bytes, disk_total_bytes) = totals(conn, &window)?;
    let (runs, runs_truncated) = run_spans(conn, &window, presentation)?;
    let (glitches, glitches_truncated) = glitches(conn, &window)?;
    Ok(Series {
        window,
        sample_count,
        metrics,
        total_phys_bytes,
        disk_total_bytes,
        gaps,
        runs,
        runs_truncated,
        glitches,
        glitches_truncated,
        presentation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(index: i64, samples: i64, commit: Option<(f64, f64, f64)>) -> BucketRow {
        let mut values = [(0, None, None, None); 4];
        if let Some((a, b, c)) = commit {
            values[0] = (samples, Some(a), Some(b), Some(c));
        }
        BucketRow { index, samples, values }
    }

    #[test]
    fn gaps_are_runs_of_empty_buckets_up_to_now() {
        let w = Window::ending_at(Range::Day, 1_000 * 300_000 + 10_000); // 지금 = 마지막 칸 시작 + 10초
        let last = w.now_bucket();
        assert_eq!(last, 287);
        let rows = [row(0, 5, Some((0.1, 0.2, 0.3))), row(1, 5, Some((0.2, 0.2, 0.2))), row(4, 3, None), row(287, 1, Some((0.5, 0.5, 0.5)))];
        let (s, gaps, n) = assemble(&w, &[Metric::Commit], &rows);
        assert_eq!(n, 14);
        assert_eq!(s[0].points.len(), 3, "표본은 있지만 커밋 값이 NULL 인 칸 4 는 점이 없다(0 이 아니다)");
        assert_eq!(s[0].points[1].t_ms, w.bucket_start(1));
        assert_eq!(gaps, vec![
            Gap { from_ms: w.bucket_start(2), to_ms: w.bucket_start(4) },
            Gap { from_ms: w.bucket_start(5), to_ms: w.bucket_start(287) },
        ]);
    }

    #[test]
    fn trailing_gap_stops_at_now_and_out_of_window_rows_are_ignored() {
        let w = Window::ending_at(Range::Week, 50 * 3_600_000 + 1_800_000); // 마지막 칸 30분째
        let rows = [row(-1, 9, Some((1.0, 1.0, 1.0))), row(0, 2, Some((0.4, 0.5, 0.6))), row(999, 9, None)];
        let (s, gaps, n) = assemble(&w, &[Metric::Commit, Metric::Cpu], &rows);
        assert_eq!(n, 2);
        assert_eq!(s[1].points, Vec::new(), "CPU 값 없음");
        assert_eq!(gaps, vec![Gap { from_ms: w.bucket_start(1), to_ms: w.now_ms }]);
        // 표본이 전혀 없으면 창 처음부터 지금까지 한 구간
        let (_, gaps, n) = assemble(&w, &[Metric::Commit], &[]);
        assert_eq!((n, gaps), (0, vec![Gap { from_ms: w.from_ms, to_ms: w.now_ms }]));
    }

    #[test]
    fn non_finite_values_never_become_points() {
        let w = Window::ending_at(Range::Month, 7 * 21_600_000);
        let rows = [row(3, 1, Some((f64::NAN, 1.0, 1.0)))];
        let (s, _, _) = assemble(&w, &[Metric::Commit], &rows);
        assert!(s[0].points.is_empty());
    }

    #[test]
    fn symptom_is_identifier_or_unspecified() {
        assert_eq!(symptom_of(Some(r#"{"symptom":"audio","source":"button"}"#)), "audio");
        assert_eq!(symptom_of(Some(r#"{"symptom":"C:\\Users\\x"}"#)), "unspecified");
        assert_eq!(symptom_of(Some("not json")), "unspecified");
        assert_eq!(symptom_of(None), "unspecified");
    }
}
