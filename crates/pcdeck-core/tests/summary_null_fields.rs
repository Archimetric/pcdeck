//! R6 S2 — "근거 데이터가 없는 필드는 `null`" 의 낡음 방지(03 `[R6 S2]` 줄, SPEC-R6 §6).
//!
//! 요약의 몇몇 필드는 그 값을 **기록하는 기능이 아직 없어서** 0 이 아니라 `null` 이다. 그 기능이 나중에 생기면 요약도 값을 내야 하므로, 이 시험이 제품 소스(`crates/*/src`)에서
//! 그 칸·종류를 **쓰는 곳**이 생겼는지 훑는다 — 생기면 이 시험이 실패하며 "요약의 상수를 바꾸라" 고 알려 준다(상수가 거짓인 채 쓰는 곳이 있으면 요약이 거짓 null 을 낸다).
//!
//! | 필드 | 없는 기록 | 확인 방법 |
//! |---|---|---|
//! | `im1_acted` | `alerts.acted_run_id` | 소스에 `acted_run_id` 가 (요약·스키마 밖에) 없다 — 상수 `ACTED_RUN_ID_RECORDED` |
//! | `alerts_by_day[…].muted` | `alerts.muted_until_ms` | 코드 줄에 `muted_until_ms` 가 없다(주석 줄 제외) — 상수 `MUTE_RECORDED` |
//! | `first_run_ms` | `event_log` `first_run` | **R6 S6 부터 기록한다**(앱 시작 때 1회 — `event_log::record_first_run`) — 이 줄은 이제 "쓰는 곳이 `event_log/mod.rs` 한 곳뿐" 을 본다 |
//! | `startup_median_ms` | `event_log` `startup_timing` | `EventKind::StartupTiming` 을 쓰는 코드가 없다 |
//! | `os_build` | `devices.os_build`(이 PC 행) | 앱에 원천이 없다 — `app/startup/peer_info.rs` 머리말 표(`os_build` … 원천이 없다 — null) |
//!
//! 이 시험은 소스를 **읽기만** 한다.

use pcdeck_core::summary::query::{ACTED_RUN_ID_RECORDED, MUTE_RECORDED};
use std::path::{Path, PathBuf};

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{dir:?}: {e}")).map(|e| e.unwrap().path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            collect_rs(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// `crates/*/src/**/*.rs` 의 코드 줄(주석 줄 제외) — (경로 라벨, 줄). 이 기능의 파일(`summary/`·`ipc/summary.rs`)과 스키마 정의(`db/`)·문서 대조 도우미는 뺀다.
fn code_lines() -> Vec<(String, String)> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for c in std::fs::read_dir(&crates).unwrap() {
        let src = c.unwrap().path().join("src");
        if src.is_dir() {
            collect_rs(&src, &mut files);
        }
    }
    let mut out = Vec::new();
    for p in files {
        let label = p.canonicalize().unwrap().strip_prefix(crates.canonicalize().unwrap()).unwrap().to_string_lossy().replace('\\', "/");
        if label.contains("/summary/") || label.ends_with("/ipc/summary.rs") || label.contains("/src/db/") {
            continue;
        }
        let text = std::fs::read_to_string(&p).unwrap();
        for line in text.lines() {
            let t = line.trim_start();
            if !(t.starts_with("//") || t.starts_with("///") || t.starts_with("//!")) {
                out.push((label.clone(), line.to_owned()));
            }
        }
    }
    out
}

fn uses(lines: &[(String, String)], needle: &str, skip_file: Option<&str>) -> Vec<String> {
    lines
        .iter()
        .filter(|(f, l)| l.contains(needle) && skip_file.is_none_or(|s| !f.ends_with(s)))
        .map(|(f, l)| format!("{f}: {}", l.trim()))
        .collect()
}

#[test]
fn fields_without_a_recorder_stay_null_until_a_recorder_exists() {
    let lines = code_lines();
    assert!(lines.len() > 20_000, "스캔 대상이 비었다({}줄)", lines.len());
    // 스캐너가 비어 있지 않다는 증거: 쓰는 곳이 분명히 있는 이름은 찾는다
    assert!(!uses(&lines, "suppressed_count", None).is_empty(), "스캐너가 알려진 쓰기 칸을 못 찾는다");
    assert!(!uses(&lines, "EventKind::GlitchMarker", Some("kinds.rs")).is_empty(), "스캐너가 알려진 kind 사용을 못 찾는다");

    let acted = uses(&lines, "acted_run_id", None);
    assert_eq!(!acted.is_empty(), ACTED_RUN_ID_RECORDED, "alerts.acted_run_id 를 쓰는 곳 {acted:?} — summary::query::ACTED_RUN_ID_RECORDED 를 맞춰라");
    let mute = uses(&lines, "muted_until_ms", None);
    assert_eq!(!mute.is_empty(), MUTE_RECORDED, "alerts.muted_until_ms 를 쓰는 곳 {mute:?} — summary::query::MUTE_RECORDED 를 맞춰라");

    // first_run(R6 S6 에서 기록 시작 — 앱 시작 때 `event_log::record_first_run` 이 1회): 값을 행에서 읽으므로(행이 없으면 null) 상수는 없고, 쓰는 곳은
    // 코어 `event_log/mod.rs` 한 곳뿐이어야 한다 — 다른 곳에서 쓰기 시작하면(2번 기록 위험) 이 시험이 알린다.
    let first_run = uses(&lines, "EventKind::FirstRun", Some("kinds.rs"));
    assert!(!first_run.is_empty(), "first_run 을 쓰는 곳이 없다 — 앱 시작이 `event_log::record_first_run` 을 부르지 않게 됐나(03 §4.5)");
    assert!(first_run.iter().all(|l| l.starts_with("pcdeck-core/src/event_log/mod.rs:")), "first_run 쓰기는 event_log/mod.rs 한 곳 — {first_run:?}");
    let caller = uses(&lines, "record_first_run", Some("event_log/mod.rs"));
    assert!(caller.iter().any(|l| l.starts_with("pcdeck/src/")), "앱이 record_first_run 을 부르지 않는다 — {caller:?}");

    // startup_timing 은 값을 행에서 읽으므로(행이 없으면 null) 상수가 없다 — 쓰는 곳이 생기면 요약이 값을 내기 시작한다는 사실만 알린다(이 목록을 지워라)
    for (kind, field) in [("EventKind::StartupTiming", "startup_median_ms")] {
        let w = uses(&lines, kind, Some("kinds.rs"));
        assert!(w.is_empty(), "{kind} 를 쓰는 곳이 생겼다 {w:?} — {field} 가 이제 값을 낸다. 03 [R6 S2] 줄·S2-RESULT 의 null 목록과 이 시험의 표를 고쳐라");
    }
}
