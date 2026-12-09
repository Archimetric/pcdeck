//! 수집 결과 타입 — 자원 수집기(R1-T2)가 채우고 막대·패널(R1-T3)·DB 가 읽는다.
//!
//! 필드 이름·단위는 03 §4.3 DDL 컬럼과 같다(바이트 = i64, 비율 0~1, `_percent` = 0~100).
//! 측정하지 못한 값은 `None`(DB NULL) — 0 으로 채우지 않는다(03 §4.1 "측정 실패").

/// `resource_samples` 한 행.
#[derive(Clone, Debug, PartialEq)]
pub struct ResourceSample {
    pub ts_ms: i64,
    pub commit_used_bytes: i64,
    pub commit_limit_bytes: i64,
    pub avail_phys_bytes: i64,
    pub total_phys_bytes: i64,
    pub pagefile_used_bytes: Option<i64>,
    pub cpu_percent: Option<f64>,
    pub disk_free_bytes: Option<i64>,
    pub disk_total_bytes: Option<i64>,
    pub on_battery: Option<bool>,
    pub active_run_id: Option<i64>,
    pub page_input_per_sec: Option<f64>,
    pub disk_queue_length: Option<f64>,
    pub gpu_util_percent: Option<f64>,
    pub net_recv_bytes_per_sec: Option<i64>,
    pub net_sent_bytes_per_sec: Option<i64>,
}

impl ResourceSample {
    /// 커밋 차지 비율 = `commit_used_bytes * 1.0 / commit_limit_bytes` (03 §4.1 파생 값).
    /// 상한이 0 이하면 `None`.
    pub fn commit_ratio(&self) -> Option<f64> {
        commit_ratio(self.commit_used_bytes, self.commit_limit_bytes)
    }
}

pub fn commit_ratio(used: i64, limit: i64) -> Option<f64> {
    if limit > 0 { Some(used as f64 / limit as f64) } else { None }
}

/// 읽을 수 없는 프로세스 묶음의 `exe_name` (03 §4.3 `process_snapshots.exe_name` 주석).
pub const UNREADABLE_EXE: &str = "(unreadable)";

/// DB 에 쓰는 상위 묶음 수 (R1-T2 CTO 결정 ① — 14일 보존 동안 행 수 폭증 방지).
pub const SNAPSHOT_DB_TOP: usize = 20;

/// 상위 [`SNAPSHOT_DB_TOP`] 밖 묶음을 합친 1행의 `exe_name`. 03 DDL 의 `exe_name` 은 `TEXT NOT NULL`
/// (CHECK 없음)이라 이 값을 받는다 — 03 주석에는 `'(unreadable)'` 만 적혀 있어 `'(others)'` 를 주석에
/// 더하는 문서 정정이 필요하다(R1-T4 보고). 실제 실행 파일 이름은 `.exe` 등 확장자를 가지므로 겹치지 않는다.
pub const OTHERS_EXE: &str = "(others)";

fn is_special_exe(name: &str) -> bool {
    name == UNREADABLE_EXE || name == OTHERS_EXE
}

fn add_opt_i64(acc: Option<i64>, v: Option<i64>) -> Option<i64> {
    match (acc, v) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(0).saturating_add(b.unwrap_or(0))),
    }
}

fn add_opt_f64(acc: Option<f64>, v: Option<f64>) -> Option<f64> {
    match (acc, v) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
    }
}

/// 실행 파일 이름별 묶음 1개 (`process_snapshots` 한 행에서 시각·표본 id 를 뺀 것).
#[derive(Clone, Debug, PartialEq)]
pub struct ProcessGroup {
    pub exe_name: String,
    pub process_count: i64,
    pub commit_bytes: Option<i64>,
    pub working_set_bytes: Option<i64>,
    pub cpu_percent_avg: Option<f64>,
}

/// 한 시점의 프로세스 묶음 전체 (F-01.6).
#[derive(Clone, Debug, PartialEq)]
pub struct ProcessSnapshot {
    pub ts_ms: i64,
    /// 읽을 수 있었던 프로세스의 묶음. `UNREADABLE_EXE` 를 넣지 않는다.
    pub groups: Vec<ProcessGroup>,
    /// 접근 거부 등으로 읽지 못한 프로세스 수 ("읽을 수 없음 N개").
    pub unreadable_count: i64,
}

impl ProcessSnapshot {
    /// 커밋 합계 큰 순 상위 `n` 개. 커밋을 못 읽은 묶음은 뒤로, 같으면 이름 순.
    pub fn top_by_commit(&self, n: usize) -> Vec<&ProcessGroup> {
        let mut sorted = self.sorted_by_commit();
        sorted.truncate(n);
        sorted
    }

    fn sorted_by_commit(&self) -> Vec<&ProcessGroup> {
        let mut sorted: Vec<&ProcessGroup> = self.groups.iter().filter(|g| !is_special_exe(&g.exe_name)).collect();
        sorted.sort_by(|a, b| {
            b.commit_bytes
                .unwrap_or(-1)
                .cmp(&a.commit_bytes.unwrap_or(-1))
                .then_with(|| a.exe_name.cmp(&b.exe_name))
        });
        sorted
    }

    /// DB 에 쓸 행 목록 (표본 1회당 최대 `SNAPSHOT_DB_TOP + 2` 행):
    /// 커밋 상위 [`SNAPSHOT_DB_TOP`] 묶음 + 나머지가 있으면 합친 [`OTHERS_EXE`] 1행 + 읽을 수 없는
    /// 프로세스가 있으면 [`UNREADABLE_EXE`] 1행. 나머지 행은 개수·커밋·작업 집합·CPU 를 **합한다** —
    /// 표본 전체의 합계(`process_count`, `commit_bytes`)가 줄이기 전과 같다. 값이 모두 `None` 인 칸만 `None`.
    pub fn db_rows(&self) -> Vec<ProcessGroup> {
        let sorted = self.sorted_by_commit();
        let mut rows: Vec<ProcessGroup> = sorted.iter().take(SNAPSHOT_DB_TOP).map(|g| (*g).clone()).collect();
        let rest = &sorted[sorted.len().min(SNAPSHOT_DB_TOP)..];
        if !rest.is_empty() {
            let mut others = ProcessGroup {
                exe_name: OTHERS_EXE.to_owned(),
                process_count: 0,
                commit_bytes: None,
                working_set_bytes: None,
                cpu_percent_avg: None,
            };
            for g in rest {
                others.process_count = others.process_count.saturating_add(g.process_count);
                others.commit_bytes = add_opt_i64(others.commit_bytes, g.commit_bytes);
                others.working_set_bytes = add_opt_i64(others.working_set_bytes, g.working_set_bytes);
                others.cpu_percent_avg = add_opt_f64(others.cpu_percent_avg, g.cpu_percent_avg);
            }
            rows.push(others);
        }
        if self.unreadable_count > 0 {
            rows.push(ProcessGroup {
                exe_name: UNREADABLE_EXE.to_owned(),
                process_count: self.unreadable_count,
                commit_bytes: None,
                working_set_bytes: None,
                cpu_percent_avg: None,
            });
        }
        rows
    }
}

/// `app_self_samples` 한 행 (F-00.9 — 60초마다, 자식 합산).
#[derive(Clone, Debug, PartialEq)]
pub struct AppSelfSample {
    pub ts_ms: i64,
    pub core_private_bytes: i64,
    pub child_private_bytes: i64,
    pub total_private_bytes: i64,
    pub private_working_set_bytes: Option<i64>,
    pub cpu_percent: Option<f64>,
    pub handle_count: Option<i64>,
    pub uptime_ms: i64,
    pub dashboard_open: bool,
    pub app_version: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(name: &str, count: i64, commit: Option<i64>, ws: Option<i64>, cpu: Option<f64>) -> ProcessGroup {
        ProcessGroup { exe_name: name.into(), process_count: count, commit_bytes: commit, working_set_bytes: ws, cpu_percent_avg: cpu }
    }

    /// 50 묶음 + 읽을 수 없음 -> 22 행, 합계 보존, 상위 20 은 커밋 큰 순, 나머지 1 행이 나머지 합.
    #[test]
    fn db_rows_cap_top20_others_unreadable() {
        let mut groups: Vec<ProcessGroup> =
            (0..50).map(|i| g(&format!("p{i:02}.exe"), 1 + i % 3, Some(1_000 * (i + 1)), Some(10 * i), Some(0.5))).collect();
        groups.push(g("nocommit.exe", 2, None, None, None));
        let snap = ProcessSnapshot { ts_ms: 1, groups: groups.clone(), unreadable_count: 7 };
        let rows = snap.db_rows();
        assert_eq!(rows.len(), SNAPSHOT_DB_TOP + 2);
        assert_eq!(rows[0].exe_name, "p49.exe");
        assert_eq!(rows[19].exe_name, "p30.exe");
        let others = &rows[20];
        assert_eq!(others.exe_name, OTHERS_EXE);
        assert_eq!(rows[21].exe_name, UNREADABLE_EXE);
        assert_eq!(rows[21].process_count, 7);
        let total_count: i64 = groups.iter().map(|x| x.process_count).sum::<i64>() + 7;
        assert_eq!(rows.iter().map(|x| x.process_count).sum::<i64>(), total_count);
        let total_commit: i64 = groups.iter().filter_map(|x| x.commit_bytes).sum();
        assert_eq!(rows.iter().filter_map(|x| x.commit_bytes).sum::<i64>(), total_commit);
        let rest_commit: i64 = (1..=30).map(|i| 1_000 * i).sum();
        assert_eq!(others.commit_bytes, Some(rest_commit));
        assert_eq!(others.working_set_bytes, Some((0..30).map(|i| 10 * i).sum()));
        assert!((others.cpu_percent_avg.unwrap() - 15.0).abs() < 1e-9, "30 묶음 x 0.5");
    }

    #[test]
    fn db_rows_small_snapshot_unchanged_and_none_sums_stay_none() {
        let snap = ProcessSnapshot { ts_ms: 1, groups: vec![g("a.exe", 1, Some(5), None, None)], unreadable_count: 0 };
        assert_eq!(snap.db_rows(), vec![g("a.exe", 1, Some(5), None, None)], "20 이하는 그대로, 나머지·읽을 수 없음 행 없음");
        let groups: Vec<ProcessGroup> = (0..21).map(|i| g(&format!("q{i:02}.exe"), 1, if i == 0 { None } else { Some(100 + i) }, None, None)).collect();
        let rows = ProcessSnapshot { ts_ms: 1, groups, unreadable_count: 0 }.db_rows();
        assert_eq!(rows.len(), 21);
        let others = rows.last().unwrap();
        assert_eq!((others.exe_name.as_str(), others.process_count, others.commit_bytes), (OTHERS_EXE, 1, None), "커밋 모름만 남으면 합도 모름");
        assert_eq!(others.cpu_percent_avg, None);
    }

    #[test]
    fn special_rows_in_input_are_not_double_counted() {
        let snap = ProcessSnapshot {
            ts_ms: 1,
            groups: vec![g(OTHERS_EXE, 9, Some(9), None, None), g(UNREADABLE_EXE, 9, None, None, None), g("a.exe", 1, Some(1), None, None)],
            unreadable_count: 2,
        };
        let rows = snap.db_rows();
        assert_eq!(rows.iter().map(|r| r.exe_name.as_str()).collect::<Vec<_>>(), ["a.exe", UNREADABLE_EXE]);
        assert_eq!(snap.top_by_commit(5).len(), 1);
    }
}
