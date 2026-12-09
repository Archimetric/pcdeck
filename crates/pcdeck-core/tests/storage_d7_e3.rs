//! R3-D7 E3 ⓐ unknown 분석(관측 전용 — 판정·분류 규칙 변경 없음). 개발자 PC 실제 프로필을 **읽기 전용**으로 `profile_large` 재측정하고,
//! `unknown` 바이트를 거친 종류로만 나눈다. 폴더·파일 이름과 경로는 기록·출력하지 않는다(종류 이름·바이트·비율만).
//!
//! **기본으로 돌지 않는다**(`#[ignore]` + `PCDECK_E3=1` 두 겹). CTO 가 제품 소유자에게 알린 뒤:
//!   PCDECK_E3=1 cargo test --release -p pcdeck-core --test storage_d7_e3 -j 2 -- --ignored --nocapture
//!
//! C-1 조건(MASTERPLAN-R3 D-12 · §8): ① 시험 DB 에만 기록(`PCDECK_HOME` 시험 폴더) ② 루트 = `StorageRoots::resolve_os(Test,
//! real_readonly=true)` — `allows_os_changes()==false`(앱의 `--storage-real-roots-readonly` 와 같은 루트·같은 엔진; 이 시험은
//! 앱 대신 엔진을 IF-09 계층으로 직접 부른다), 실행·격리 명령은 부르지 않는다 ③ 파일 내용 읽기 0 — 스캔(열거·속성)과
//! `AppData` 하위 폴더 크기 합(같은 열거 함수 `read::walk`, 메타데이터만) ④ 소유자 알림 = CTO ⑤ 출력에 경로 0(시험이 확인).
//!
//! 나누는 법: `profile_large` 의 `unknown` 행은 (가) 프로필 바로 아래 폴더(크기 = 그 폴더 합 − 그 안 격리 제안 항목 − 그 안 큰
//! 파일 몫) (나) 큰 파일. 행의 위치(프로필 기준 첫 조각, `AppData` 면 둘째 조각)로 종류를 정한다. `AppData` 폴더 행 하나는
//! `Local`·`Roaming`·`LocalLow`·그 밖으로 다시 나눈다 — 각 하위 폴더 합(열거) − 그 안 격리 제안 항목·큰 파일 행 몫. 나머지(열거
//! 차이)는 `AppData(나머지)` 로 숨기지 않고 적는다. 상위 30 밖으로 잘린 바로 아래 폴더 몫은 행이 없어 `상위 N 밖` 으로 적는다
//! (= 분류 합계 − 행 합계).

#[path = "common/mod.rs"]
mod common;

use pcdeck_core::cloud::registry::WinSyncRootSource;
use pcdeck_core::home::RunMode;
use pcdeck_core::ipc::storage::{StorageRequest, handler};
use pcdeck_core::json::Value;
use pcdeck_core::storage::fsops::read::{self, Visit, WalkEvent};
use pcdeck_core::storage::job::{StorageConfig, StorageService};
use pcdeck_core::storage::roots::StorageRoots;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

const TEST_KIND: &str = "pcdeck 시험 데이터(%TEMP%)";

const KNOWN: [(&str, &str); 6] =
    [("documents", "Documents"), ("desktop", "Desktop"), ("downloads", "Downloads"), ("pictures", "Pictures"), ("videos", "Videos"), ("music", "Music")];

fn call(svc: &StorageService, text: &str) -> Value {
    let r = StorageRequest::decode(text).unwrap().unwrap();
    handler::handle(svc, r.command, pcdeck_core::now_ms()).unwrap_or_else(|e| panic!("{e}"))
}

fn lower_components(path: &str, profile: &str) -> Option<Vec<String>> {
    let p = path.to_lowercase();
    let base = profile.trim_end_matches('\\').to_lowercase();
    let rest = p.strip_prefix(&base)?.strip_prefix('\\')?;
    Some(rest.split('\\').filter(|c| !c.is_empty()).map(str::to_owned).collect())
}

/// 프로필 기준 조각 → 종류 이름(경로·이름을 밖으로 내지 않는다).
fn kind_of(comps: &[String], is_file_row: bool) -> &'static str {
    let Some(first) = comps.first() else { return "그 밖" };
    if comps.len() == 1 && is_file_row {
        return "프로필 바로 아래 파일";
    }
    if let Some((_, k)) = KNOWN.iter().find(|(n, _)| n == first) {
        return k;
    }
    if first == "appdata" {
        return match comps.get(1).map(String::as_str) {
            Some("local") => "AppData\\Local",
            Some("roaming") => "AppData\\Roaming",
            Some("locallow") => "AppData\\LocalLow",
            Some(_) => "AppData(그 밖 하위)",
            None => "AppData(나머지)",
        };
    }
    if first.starts_with('.') {
        return "점(.)으로 시작하는 폴더";
    }
    "그 밖"
}

fn walk_bytes(p: &Path) -> u64 {
    let mut total = 0u64;
    let _ = read::walk(p, &mut |ev| {
        if let WalkEvent::Entry { entry, .. } = ev
            && !entry.is_dir()
        {
            total += entry.size;
        }
        Visit::Descend
    });
    total
}

#[test]
#[ignore = "E3 ⓐ 분석 — PCDECK_E3=1 일 때만(개발자 PC 실제 프로필 읽기 전용)"]
fn e3_unknown_bytes_by_folder_kind() {
    if std::env::var("PCDECK_E3").ok().as_deref() != Some("1") {
        eprintln!("PCDECK_E3=1 이 아니라 건너뜀");
        return;
    }
    let home = common::test_home("r3-d7-e3");
    let roots = StorageRoots::resolve_os(RunMode::Test, true, home.root()).unwrap();
    assert!(!roots.allows_os_changes(), "C-1 ②: 읽기 전용 루트");
    let profile = roots.profile().as_str().to_owned();
    let temp = roots.temp().to_path_buf();
    let svc = StorageService::new(StorageConfig::new(home.clone(), roots, Arc::new(WinSyncRootSource)));
    let t = Instant::now();
    let v = call(&svc, r#"{"v":1,"id":1,"cmd":"storage.scan","args":{"scope":"profile_large"}}"#);
    let sid = v.get("scan_id").and_then(Value::as_i64).unwrap();
    while svc.running_job().is_some() {
        assert!(t.elapsed() < Duration::from_secs(1200), "20분 안에 끝나지 않음 — 보고");
        std::thread::sleep(Duration::from_millis(200));
    }
    let secs = t.elapsed().as_secs_f64();
    let mut rows: Vec<Value> = Vec::new();
    let mut totals: BTreeMap<String, i64> = BTreeMap::new();
    let mut off = 0;
    loop {
        let page = call(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.items","args":{{"scan_id":{sid},"offset":{off},"limit":500}}}}"#));
        if off == 0 {
            for c in page.get("category_totals").and_then(Value::as_array).cloned().unwrap_or_default() {
                let k = c.get("category").and_then(Value::as_str).unwrap_or("?").to_owned();
                totals.insert(k, c.get("bytes").and_then(Value::as_i64).or_else(|| c.get("size_bytes").and_then(Value::as_i64)).unwrap_or(0));
            }
        }
        let its = page.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
        let n = its.len();
        rows.extend(its);
        if n < 500 {
            break;
        }
        off += 500;
    }
    let all_bytes: i64 = totals.values().sum();
    let unknown_total = totals.get("unknown").copied().unwrap_or(0);
    // 행 정리: (조각, 분류, 크기, 파일 행인가)
    let parsed: Vec<(Vec<String>, String, i64, bool)> = rows
        .iter()
        .filter_map(|r| {
            let p = r.get("display_path").and_then(Value::as_str)?;
            let comps = lower_components(p, &profile)?;
            let cat = r.get("category").and_then(Value::as_str)?.to_owned();
            let size = r.get("size_bytes").and_then(Value::as_i64)?;
            // 큰 파일 행(`TEXT_LARGE_FILE_INSIDE`)인가 — 그 밖 unknown 행은 바로 아래 폴더 행
            let is_file = r.get("explanation_ko").and_then(Value::as_str).is_some_and(|e| e.starts_with("크기가 큰 파일"));
            Some((comps, cat, size, is_file))
        })
        .collect();
    // pcdeck 시험 데이터(%TEMP% 바로 아래 `pcdeck-*` — 이 회차들의 시험 트리·홈. 희소 파일은 논리 크기로 잡힌다): 따로 떼어
    // 보정 값도 낸다(이름은 내지 않는다 — 종류 이름만)
    let temp_comps = lower_components(&temp.to_string_lossy(), &profile).unwrap_or_default();
    let mut test_names: Vec<String> = Vec::new();
    let _ = read::list_dir(&temp, &mut |e| {
        let n = e.name.to_string_lossy().to_lowercase();
        if e.is_dir() && !e.is_name_surrogate() && n.starts_with("pcdeck-") {
            test_names.push(n);
        }
        std::ops::ControlFlow::Continue(())
    });
    let test_walk: i64 = test_names.iter().map(|n| i64::try_from(walk_bytes(&temp.join(n))).unwrap_or(i64::MAX)).sum();
    let is_test = |c: &[String]| {
        !temp_comps.is_empty() && c.len() > temp_comps.len() && c[..temp_comps.len()] == temp_comps[..] && test_names.contains(&c[temp_comps.len()])
    };
    let test_rows: i64 = parsed.iter().filter(|(c, _, _, _)| is_test(c)).map(|(_, _, s, _)| *s).sum();
    let test_rows_unknown: i64 = parsed.iter().filter(|(c, k, _, _)| is_test(c) && k == "unknown").map(|(_, _, s, _)| *s).sum();
    let mut by_kind: BTreeMap<&'static str, i64> = BTreeMap::new();
    let mut rows_unknown = 0i64;
    for (comps, cat, size, is_file) in &parsed {
        if cat != "unknown" {
            continue;
        }
        rows_unknown += size;
        if is_test(comps) {
            *by_kind.entry(TEST_KIND).or_default() += size;
            continue;
        }
        let is_appdata_row = comps.len() == 1 && comps[0] == "appdata";
        if !is_appdata_row {
            *by_kind.entry(kind_of(comps, *is_file)).or_default() += size;
            continue;
        }
        // AppData 폴더 행 하나 → 하위 폴더별(열거 합 − 그 안의 다른 행 몫)
        let ad = Path::new(&profile).join("AppData");
        let mut subs: Vec<(String, u64)> = Vec::new();
        let _ = read::list_dir(&ad, &mut |e| {
            if e.is_dir() && !e.is_name_surrogate() {
                subs.push((e.name.to_string_lossy().to_lowercase(), 0));
            }
            std::ops::ControlFlow::Continue(())
        });
        let mut assigned = 0i64;
        for (name, bytes) in subs.iter_mut() {
            *bytes = walk_bytes(&ad.join(&*name));
            let carved: i64 = parsed
                .iter()
                .filter(|(c, k, _, _)| !(c.len() == 1 && k == "unknown") && c.len() >= 2 && c[0] == "appdata" && &c[1] == name && !is_test(c))
                .map(|(_, _, s, _)| *s)
                .sum();
            // 시험 데이터는 %TEMP%(= AppData 의 한 하위 폴더 안) — 그 하위 폴더 몫에서 빼고 따로 센다
            let in_child_test = if temp_comps.len() >= 2 && temp_comps[0] == "appdata" && &temp_comps[1] == name {
                let t = test_walk - (test_rows - test_rows_unknown);
                *by_kind.entry(TEST_KIND).or_default() += t;
                assigned += t;
                test_walk
            } else {
                0
            };
            let un = (i64::try_from(*bytes).unwrap_or(i64::MAX) - in_child_test - carved).max(0);
            let k = kind_of(&["appdata".to_owned(), name.clone()], false);
            *by_kind.entry(k).or_default() += un;
            assigned += un;
        }
        *by_kind.entry("AppData(나머지)").or_default() += size - assigned;
    }
    let beyond = unknown_total - rows_unknown;
    let pct = |b: i64, d: i64| if d > 0 { b as f64 * 100.0 / d as f64 } else { 0.0 };
    let gib = |b: i64| b as f64 / (1u64 << 30) as f64;
    let mut out = String::new();
    out.push_str(&format!(
        "E3 profile_large secs={secs:.1} rows={} all_bytes_gib={:.2} unknown_gib={:.2} unknown_pct={:.1}\n",
        rows.len(),
        gib(all_bytes),
        gib(unknown_total),
        pct(unknown_total, all_bytes)
    ));
    for (k, b) in &totals {
        out.push_str(&format!("E3 category {k} pct_of_all={:.1}\n", pct(*b, all_bytes)));
    }
    let test_unknown = by_kind.get(TEST_KIND).copied().unwrap_or(0);
    out.push_str(&format!(
        "E3 test_data dirs={} walk_gib={:.2} rows_gib={:.2} | adjusted(시험 데이터 제외) all_gib={:.2} unknown_gib={:.2} unknown_pct={:.1}\n",
        test_names.len(),
        gib(test_walk),
        gib(test_rows),
        gib(all_bytes - test_walk),
        gib(unknown_total - test_unknown),
        pct(unknown_total - test_unknown, all_bytes - test_walk)
    ));
    let mut kinds: Vec<(&&str, &i64)> = by_kind.iter().collect();
    kinds.sort_by(|a, b| b.1.cmp(a.1));
    for (k, b) in kinds {
        let adj = if *k == TEST_KIND { "-".to_owned() } else { format!("{:.1}", pct(*b, unknown_total - test_unknown)) };
        out.push_str(&format!(
            "E3 unknown_kind {k} gib={:.2} pct_of_unknown={:.1} pct_of_all={:.1} pct_of_unknown_adj={adj}\n",
            gib(*b),
            pct(*b, unknown_total),
            pct(*b, all_bytes)
        ));
    }
    out.push_str(&format!(
        "E3 unknown_kind 상위N밖(행 없음) gib={:.2} pct_of_unknown={:.1} pct_of_all={:.1}\n",
        gib(beyond),
        pct(beyond, unknown_total),
        pct(beyond, all_bytes)
    ));
    // ⑤ 출력에 경로 0
    let user = std::env::var("USERNAME").unwrap_or_default().to_lowercase();
    assert!(!out.contains(":\\") && (user.is_empty() || !out.to_lowercase().contains(&user)), "출력에 경로·사용자 값 없음");
    print!("{out}");
}
