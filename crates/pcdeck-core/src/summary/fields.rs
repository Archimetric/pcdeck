//! **허용 목록 — 코드 상수 표 하나** (03 F-17.2, 04 §8.2 가 이름의 원본, SPEC-R6 §6).
//!
//! 파일에는 이 표에 이름이 있는 필드만 들어간다. 한 묶음(`Group`)은 같은 질의에서 나오는 이름들과 그 값을 계산하는 함수다 —
//! 함수가 낸 값의 개수가 이름의 개수와 다르면 파일을 만들지 않는다(이름 없는 값이 끼어들 길이 없다).
//! 표의 이름이 04 §8.2 의 필드 이름과 같은지는 `tests/summary_doc.rs` 가, 값의 모양은 [`super::vocab::SHAPES`] 와 [`super::vocab::audit`] 가 본다.

use super::query::{self, Ctx};
use crate::json::Value;
use rusqlite::Result;

/// 이름 묶음과 그 값 계산 함수(값은 이름과 같은 순서).
pub struct Group {
    pub names: &'static [&'static str],
    pub compute: fn(&Ctx) -> Result<Vec<Value>>,
}

/// 04 §8.2 허용 목록 전부(44개 필드).
pub const FIELDS: &[Group] = &[
    Group { names: &["report_version", "exported_at_ms", "window_from_ms", "window_to_ms"], compute: query::meta },
    Group { names: &["alias"], compute: query::alias },
    Group { names: &["app_version", "schema_version"], compute: query::versions },
    Group { names: &["os_build"], compute: query::os_build },
    Group { names: &["first_run_ms", "first_sample_ms", "observed_days_7"], compute: query::install },
    Group { names: &["vsr_mode", "vsr_cleanup", "vsr_cloud"], compute: query::vsr },
    Group { names: &["im1_alerts", "im1_acted"], compute: query::im1 },
    Group { names: &["im2_runs", "im2_clean", "im2_median_freed_bytes"], compute: query::im2 },
    Group { names: &["im3_scans_done", "im3_scans_executed"], compute: query::im3 },
    Group { names: &["im4_trusted_devices"], compute: query::im4 },
    Group { names: &["alerts_by_day"], compute: query::alerts_by_day },
    Group { names: &["glitch_count", "glitch_by_symptom"], compute: query::glitches },
    Group { names: &["use_days_14"], compute: query::use_days },
    Group { names: &["self_cost_by_day"], compute: query::self_cost },
    Group { names: &["commit_ratio_p90_calm", "commit_limit_distinct"], compute: query::commit },
    Group { names: &["disk_free_first_bytes", "disk_free_last_bytes"], compute: query::disk_free },
    Group { names: &["guardrails"], compute: query::guardrails },
    Group { names: &["optimize_trim_runs", "optimize_close_runs"], compute: query::optimize },
    Group { names: &["remote_actions_received"], compute: query::remote_actions },
    Group { names: &["startup_median_ms"], compute: query::startup },
    Group {
        names: &["im5_wake_connected", "im5_wake_powered_no_session", "im5_wake_no_signal", "im5_wake_unknown"],
        compute: query::wake,
    },
    Group { names: &["countdown_cancelled_count", "auto_applied_runs"], compute: query::countdown },
    Group { names: &["quarantine_detached_alerts"], compute: query::detached },
    Group { names: &["sensor_nonnull_ratio"], compute: query::sensors },
];

/// 표의 이름 전부(묶음 순서대로).
pub fn names(groups: &[Group]) -> Vec<&'static str> {
    groups.iter().flat_map(|g| g.names.iter().copied()).collect()
}
