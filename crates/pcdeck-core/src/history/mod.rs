//! 나의 기록 (F-11.1 추이 그래프 · F-11.2 CSV 내보내기, R7 S7 — 03 `[R7 S7]` 줄이 원본).
//!
//! | 파일 | 내용 |
//! |---|---|
//! | `mod.rs` | 기간([`Range`])·항목([`Metric`])·창([`Window`]) — 칸 나누기의 순수 규칙 |
//! | [`series`] | `resource_samples` 칸별 최저·평균·최고(SQL 묶음 한 번) + 기록 없음 구간 + `mode_runs` 구간 + `glitch_marker` |
//! | [`csv`] | CSV 한 칸·한 줄 만들기(RFC 4180 따옴표·수식 주입 방지·BOM·CRLF), `detail_json` 다시 만들기, UTC 시각 글자 |
//! | [`export`] | 기간의 표본·이벤트를 시각 순으로 이어 CSV 로 쓰기 + 저장 위치 판정(데이터 폴더 안 거부) |
//! | [`file`] | 같은 폴더 임시 파일에 다 쓴 뒤 이름 바꾸기(쓰다 만 파일 없음) — 이동 호출이 있는 유일한 파일 |
//!
//! 규칙:
//! - 데이터는 UTC 밀리초 그대로, 칸도 UTC 로 자른다(`bucket_ms` 의 배수). 날짜·시각 **글자**만 현지 시각(화면은 JS `Date`,
//!   CSV `time_local` 은 호출자가 준 현지 변환).
//! - 표본이 없는 칸은 0 이 아니라 **기록 없음**(점이 없다). 그 사이 값을 지어내지 않는다(보간 없음). 측정 실패(`NULL`)는 그 항목에서만
//!   빠진다(03 §4.1 "측정 실패").
//! - 결과 크기는 늘 상한이 있다: 칸 288·168·120, 모드 구간 [`MAX_RUNS`], 끊김 표시 [`MAX_GLITCHES`], CSV 표본·이벤트 행 상한.
//! - 이 모듈은 DB 를 읽기만 한다(내보내기도 `event_log` 에 쓰지 않는다 — 03 `[R7 S7]`).

pub mod csv;
pub mod export;
pub mod file;
pub mod series;

/// 한 응답에 싣는 모드 실행 구간 상한(최근 것부터).
pub const MAX_RUNS: usize = 200;
/// 한 응답에 싣는 끊김 표시 상한(오래된 것부터).
pub const MAX_GLITCHES: usize = 500;

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const DAY_MS: i64 = 24 * HOUR_MS;

/// 그래프 기간.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    Day,
    Week,
    Month,
}

impl Range {
    pub const ALL: [Range; 3] = [Range::Day, Range::Week, Range::Month];

    /// IF-09 인자 값 (`24h`·`7d`·`30d`) — 파일 이름에도 쓴다.
    pub fn as_str(self) -> &'static str {
        match self {
            Range::Day => "24h",
            Range::Week => "7d",
            Range::Month => "30d",
        }
    }

    pub fn parse(s: &str) -> Option<Range> {
        Range::ALL.into_iter().find(|r| r.as_str() == s)
    }

    pub fn span_ms(self) -> i64 {
        match self {
            Range::Day => DAY_MS,
            Range::Week => 7 * DAY_MS,
            Range::Month => 30 * DAY_MS,
        }
    }

    /// 칸 하나의 길이: 24시간 = 5분, 7일 = 1시간, 30일 = 6시간.
    pub fn bucket_ms(self) -> i64 {
        match self {
            Range::Day => 5 * MINUTE_MS,
            Range::Week => HOUR_MS,
            Range::Month => 6 * HOUR_MS,
        }
    }

    /// 칸 수 (288 · 168 · 120).
    pub fn buckets(self) -> i64 {
        self.span_ms() / self.bucket_ms()
    }
}

/// 그래프 항목.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    /// 커밋 차지 비율 0~1 (`commit_used_bytes * 1.0 / commit_limit_bytes` — 03 §4.1 파생 값)
    Commit,
    /// 여유(가용) 물리 메모리 바이트
    AvailPhys,
    /// 시스템 드라이브 여유 바이트
    DiskFree,
    /// CPU 사용률 0~100
    Cpu,
}

impl Metric {
    pub const ALL: [Metric; 4] = [Metric::Commit, Metric::AvailPhys, Metric::DiskFree, Metric::Cpu];

    pub fn as_str(self) -> &'static str {
        match self {
            Metric::Commit => "commit",
            Metric::AvailPhys => "avail_phys",
            Metric::DiskFree => "disk_free",
            Metric::Cpu => "cpu",
        }
    }

    pub fn parse(s: &str) -> Option<Metric> {
        Metric::ALL.into_iter().find(|m| m.as_str() == s)
    }

    /// 값의 단위 (`ratio` 0~1 · `bytes` · `percent` 0~100).
    pub fn unit(self) -> &'static str {
        match self {
            Metric::Commit => "ratio",
            Metric::AvailPhys | Metric::DiskFree => "bytes",
            Metric::Cpu => "percent",
        }
    }

    /// 묶음 질의 안에서 이 항목 값을 만드는 SQL 식(열 이름은 고정 — 사용자 입력이 들어가지 않는다). 커밋 상한이 0 이하이면 `NULL`
    /// (나눌 수 없다 = 측정하지 못한 값).
    pub(crate) fn sql_expr(self) -> &'static str {
        match self {
            Metric::Commit => "CASE WHEN commit_limit_bytes > 0 THEN commit_used_bytes * 1.0 / commit_limit_bytes END",
            Metric::AvailPhys => "avail_phys_bytes",
            Metric::DiskFree => "disk_free_bytes",
            Metric::Cpu => "cpu_percent",
        }
    }
}

/// 그래프 창: `[from_ms, to_ms)` 을 `bucket_ms` 칸으로 나눈다. `to_ms` = 지금이 든 칸의 끝(칸 경계에 맞춤).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub range: Range,
    pub from_ms: i64,
    pub to_ms: i64,
    pub bucket_ms: i64,
    /// 창을 만든 시각 — 지금 이후는 "기록 없음" 이 아니라 아직 오지 않은 시간이다
    pub now_ms: i64,
}

impl Window {
    /// 지금(`now_ms`)이 마지막 칸 안에 들게 창을 정한다. 칸은 UTC epoch 기준 배수(현지 시간대와 무관 — 글자만 현지).
    pub fn ending_at(range: Range, now_ms: i64) -> Window {
        let bucket_ms = range.bucket_ms();
        let to_ms = (now_ms.div_euclid(bucket_ms) + 1).saturating_mul(bucket_ms);
        Window { range, from_ms: to_ms - range.span_ms(), to_ms, bucket_ms, now_ms }
    }

    /// 칸 번호의 시작 시각.
    pub fn bucket_start(&self, index: i64) -> i64 {
        self.from_ms + index * self.bucket_ms
    }

    /// 칸 수.
    pub fn buckets(&self) -> i64 {
        (self.to_ms - self.from_ms) / self.bucket_ms
    }

    /// 지금이 든 칸의 번호(이 칸 뒤는 미래).
    pub fn now_bucket(&self) -> i64 {
        ((self.now_ms - self.from_ms).div_euclid(self.bucket_ms)).clamp(0, self.buckets() - 1)
    }
}

/// 발표 모드에서 모드 이름 대신 보이는 글자(03 `[R7 S7]` — 이 카드에만 더한 규칙).
/// 한국어 글자(시험 호환) — 응답에는 [`masked_mode_name`](지금 언어)을 싣는다.
pub const MASKED_MODE_NAME: &str = crate::i18n::table::resp_history::MASKED_MODE_NAME.ko;

/// 발표 모드 가림 글자 — 지금 언어.
pub fn masked_mode_name() -> &'static str {
    crate::i18n::table::resp_history::MASKED_MODE_NAME.now()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_have_fixed_bucket_counts() {
        assert_eq!(Range::ALL.map(Range::buckets), [288, 168, 120]);
        for r in Range::ALL {
            assert_eq!(Range::parse(r.as_str()), Some(r));
            assert_eq!(r.span_ms() % r.bucket_ms(), 0);
        }
        assert_eq!(Range::parse("1y"), None);
        assert_eq!(Metric::parse("commit"), Some(Metric::Commit));
        assert_eq!(Metric::parse("COMMIT"), None);
    }

    #[test]
    fn window_ends_at_the_bucket_holding_now() {
        let now = 1_763_510_123_456; // 임의 시각
        let w = Window::ending_at(Range::Day, now);
        assert_eq!(w.to_ms % (5 * MINUTE_MS), 0);
        assert!(w.to_ms > now && w.to_ms - now <= 5 * MINUTE_MS);
        assert_eq!(w.to_ms - w.from_ms, DAY_MS);
        assert_eq!(w.buckets(), 288);
        assert_eq!(w.now_bucket(), 287);
        // 칸 경계에 딱 맞은 지금도 마지막 칸 안(빈 창 끝이 아니다)
        let edge = Window::ending_at(Range::Week, 1_763_510_400_000);
        assert_eq!(edge.to_ms, 1_763_510_400_000 + HOUR_MS);
        assert_eq!(edge.now_bucket(), 167);
        assert_eq!(edge.bucket_start(0), edge.from_ms);
    }
}
