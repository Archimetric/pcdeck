//! R3-D8 E3 ⓐ 재측정(관측 전용 — 판정만, 분류 규칙 변경 없음). 개발자 PC 실제 프로필을 **읽기 전용**으로 `profile_large` 를 다시 재고
//! `unknown` 비율을 낸다(안 B 앞부분 + 안 A + O-5 반영 뒤). 폴더·파일 이름과 경로는 기록·출력하지 않는다(종류 이름·바이트·비율만).
//!
//! **기본으로 돌지 않는다**(`#[ignore]` + `PCDECK_E3=1` 두 겹). CTO 가 제품 소유자에게 알린 뒤:
//!   PCDECK_E3=1 cargo test --release -p pcdeck-core --test storage_d8_e3 -j 2 -- --ignored --nocapture
//!
//! C-1 조건(MASTERPLAN-R3 D-12 · §8): ① 시험 DB 에만 기록(`PCDECK_HOME` 시험 폴더) ② 루트 = `StorageRoots::resolve_os(Test,
//! real_readonly=true)` — `allows_os_changes()==false`(앱의 `--storage-real-roots-readonly` 와 같은 루트·같은 엔진; 이 시험은
//! 앱 대신 엔진을 IF-09 계층으로 직접 부른다), 실행·격리 명령은 부르지 않는다 ③ 파일 내용 읽기 0 — 스캔(열거·속성)과 가장 큰
//! "알 수 없음" 행의 하위 폴더 크기 합(같은 열거 함수 `read::walk` + `read::local_size`, 메타데이터만) ④ 소유자 알림 = CTO ⑤ 출력에
//! 경로·이름 0(시험이 확인).
//!
//! 시험 데이터: `%TEMP%` 바로 아래 `pcdeck-*`(이 회차들의 시험 트리·홈) 행은 이제 `user_temp` 항목(재생성물)으로 잡힌다 — 그
//! 몫을 따로 빼서도 비율을 낸다. 남은 `unknown` 은 행 종류(프로필 바로 아래 폴더 / 한 단계 더 내린 폴더 / 나머지 행 / 큰 파일)와
//! 위치 종류(알려진 폴더·점 폴더·AppData 하위)로만 나눈다. 가장 큰 `unknown` 행이 `AppData\Local` 이면 그 아래를 일반 종류
//! (스토어 앱 데이터·사용자 설치 프로그램·개발 도구 등 — Windows·도구의 일반 폴더 이름표로만 판정, 이름은 출력하지 않음)로 더 나눈다.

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

const KNOWN: [(&str, &str); 6] =
    [("documents", "Documents"), ("desktop", "Desktop"), ("downloads", "Downloads"), ("pictures", "Pictures"), ("videos", "Videos"), ("music", "Music")];

fn call(svc: &StorageService, text: &str) -> Value {
    let r = StorageRequest::decode(text).unwrap().unwrap();
    handler::handle(svc, r.command, pcdeck_core::now_ms()).unwrap_or_else(|e| panic!("{e}"))
}

fn lower_components(path: &str, base: &str) -> Option<Vec<String>> {
    let p = path.to_lowercase();
    let base = base.trim_end_matches('\\').to_lowercase();
    let rest = p.strip_prefix(&base)?.strip_prefix('\\')?;
    Some(rest.split('\\').filter(|c| !c.is_empty()).map(str::to_owned).collect())
}

/// 프로필 기준 조각 → 위치 종류(경로·이름을 밖으로 내지 않는다).
fn place_of(comps: &[String]) -> String {
    let Some(first) = comps.first() else { return "프로필 자신".into() };
    if let Some((_, k)) = KNOWN.iter().find(|(n, _)| n == first) {
        return (*k).into();
    }
    if first == "appdata" {
        return match comps.get(1).map(String::as_str) {
            Some("local") => "AppData\\Local".into(),
            Some("roaming") => "AppData\\Roaming".into(),
            Some("locallow") => "AppData\\LocalLow".into(),
            Some(_) => "AppData(그 밖 하위)".into(),
            None => "AppData".into(),
        };
    }
    if first.starts_with('.') {
        return "점(.)으로 시작하는 폴더".into();
    }
    "그 밖 폴더".into()
}

/// 행 종류(본체 문구의 머리로 — 경로를 보지 않는다).
fn row_kind(explanation: &str, depth: usize) -> &'static str {
    if explanation.starts_with("크기가 큰 파일") {
        "큰 파일 행"
    } else if explanation.starts_with("크기가 큰 폴더에서") {
        "나머지 행(바로 아래 파일·상위 N 밖 폴더)"
    } else if depth >= 2 {
        "한 단계 더 내린 폴더 행"
    } else {
        "바로 아래 폴더 행"
    }
}

/// `AppData\Local` 바로 아래 폴더 이름(소문자) → 일반 종류. Windows·흔한 도구의 일반 폴더 이름표 — 출력은 종류 이름만.
fn local_kind(name: &str) -> &'static str {
    match name {
        "packages" => "스토어 앱 데이터(Packages)",
        "programs" => "사용자 설치 프로그램(Programs)",
        "microsoft" => "Microsoft 폴더(Edge 프로필·OneDrive·Windows 구성요소)",
        "google" | "bravesoftware" | "mozilla" | "naver" | "vivaldi" | "opera software" => "브라우저 프로필(캐시 제외 나머지)",
        "docker" | "wsl" | "lxss" => "Docker·WSL 디스크",
        "nvidia" | "nvidia corporation" | "amd" | "intel" | "d3dscache" => "그래픽 드라이버 캐시",
        "temp" => "%TEMP% 중 규칙 밖 몫",
        "jetbrains" | "pnpm" | "pnpm-cache" | "yarn" | "npm-cache" | "pip" | "uv" | "ms-playwright" | "electron" | "deno" | "node"
        | "go-build" | "nuget" | "conda" | "github" | "githubdesktop" | "cypress" => "개발 도구 데이터",
        "crashdumps" => "충돌 덤프",
        _ => "그 밖 앱 데이터",
    }
}

/// 폴더 아래 파일의 로컬 차지 합(스캔과 같은 `local_size` — 희소·압축은 할당 크기, 자리표시자 0). 이름 대리는 따라가지 않는다.
/// 스캔이 세지 않는 항상 제외 폴더(`excluded` — 소문자 경로 열쇠: `%TEMP%\claude`·pcdeck 데이터 폴더 등)도 들어가지 않는다.
fn walk_local(p: &Path, excluded: &[String]) -> u64 {
    let mut total = 0u64;
    let _ = read::walk(p, &mut |ev| {
        if let WalkEvent::Entry { path, entry, .. } = ev {
            if entry.is_name_surrogate() || (entry.has_recall_attrs() && entry.is_dir()) {
                return Visit::Skip;
            }
            if entry.is_dir() {
                let key = path.to_string_lossy().to_lowercase();
                if excluded.iter().any(|x| *x == key) {
                    return Visit::Skip;
                }
            }
            if !entry.is_dir() {
                total += read::local_size(path, entry).unwrap_or(0);
            }
        }
        Visit::Descend
    });
    total
}

#[test]
#[ignore = "E3 ⓐ 재측정 — PCDECK_E3=1 일 때만(개발자 PC 실제 프로필 읽기 전용)"]
fn e3_d8_unknown_ratio_after_split() {
    if std::env::var("PCDECK_E3").ok().as_deref() != Some("1") {
        eprintln!("PCDECK_E3=1 이 아니라 건너뜀");
        return;
    }
    let home = common::test_home("r3-d8-e3");
    let roots = StorageRoots::resolve_os(RunMode::Test, true, home.root()).unwrap();
    assert!(!roots.allows_os_changes(), "C-1 ②: 읽기 전용 루트");
    let profile = roots.profile().as_str().to_owned();
    let temp = roots.temp().to_path_buf();
    let local_app = roots.local_app_data().to_path_buf();
    let excluded: Vec<String> = roots.excluded().iter().map(|e| e.key().to_owned()).collect();
    let svc = StorageService::new(StorageConfig::new(home.clone(), roots, Arc::new(WinSyncRootSource)));
    let t = Instant::now();
    let v = call(&svc, r#"{"v":1,"id":1,"cmd":"storage.scan","args":{"scope":"profile_large"}}"#);
    let sid = v.get("scan_id").and_then(Value::as_i64).unwrap();
    while svc.running_job().is_some() {
        assert!(t.elapsed() < Duration::from_secs(1800), "30분 안에 끝나지 않음 — 보고");
        std::thread::sleep(Duration::from_millis(200));
    }
    let secs = t.elapsed().as_secs_f64();
    let mut rows: Vec<Value> = Vec::new();
    let mut totals: BTreeMap<String, i64> = BTreeMap::new();
    let mut truncated = false;
    let mut off = 0;
    loop {
        let page = call(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.items","args":{{"scan_id":{sid},"offset":{off},"limit":500}}}}"#));
        if off == 0 {
            truncated = page.get("truncated").and_then(Value::as_bool).unwrap_or(false);
            for c in page.get("category_totals").and_then(Value::as_array).cloned().unwrap_or_default() {
                let k = c.get("category").and_then(Value::as_str).unwrap_or("?").to_owned();
                totals.insert(k, c.get("size_bytes").and_then(Value::as_i64).unwrap_or(0));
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
    // (조각, 분류, 크기, 문구)
    let parsed: Vec<(Vec<String>, String, i64, String)> = rows
        .iter()
        .filter_map(|r| {
            let p = r.get("display_path").and_then(Value::as_str)?;
            Some((
                lower_components(p, &profile)?,
                r.get("category").and_then(Value::as_str)?.to_owned(),
                r.get("size_bytes").and_then(Value::as_i64)?,
                r.get("explanation_ko").and_then(Value::as_str).unwrap_or("").to_owned(),
            ))
        })
        .collect();
    // 시험 데이터 = %TEMP% 바로 아래 `pcdeck*` 행(이름은 내지 않는다)
    let temp_comps = lower_components(&temp.to_string_lossy(), &profile).unwrap_or_default();
    let is_test = |c: &[String]| {
        !temp_comps.is_empty() && c.len() > temp_comps.len() && c[..temp_comps.len()] == temp_comps[..] && c[temp_comps.len()].starts_with("pcdeck")
    };
    let test_rows: Vec<&(Vec<String>, String, i64, String)> = parsed.iter().filter(|(c, _, _, _)| is_test(c)).collect();
    let test_bytes: i64 = test_rows.iter().map(|r| r.2).sum();
    let test_unknown: i64 = test_rows.iter().filter(|r| r.1 == "unknown").map(|r| r.2).sum();
    let mut test_by_cat: BTreeMap<&str, i64> = BTreeMap::new();
    for r in &test_rows {
        *test_by_cat.entry(r.1.as_str()).or_default() += r.2;
    }
    // 남은 unknown 구성
    let mut by_place: BTreeMap<String, i64> = BTreeMap::new();
    let mut by_kind: BTreeMap<&'static str, i64> = BTreeMap::new();
    let mut biggest: Option<(i64, Vec<String>)> = None;
    let mut rows_unknown = 0i64;
    for (comps, cat, size, ex) in &parsed {
        if cat != "unknown" || is_test(comps) {
            continue;
        }
        rows_unknown += size;
        *by_place.entry(place_of(comps)).or_default() += size;
        *by_kind.entry(row_kind(ex, comps.len())).or_default() += size;
        if !ex.starts_with("크기가 큰 파일") && biggest.as_ref().is_none_or(|(b, _)| size > b) {
            biggest = Some((*size, comps.clone()));
        }
    }
    let pct = |b: i64, d: i64| if d > 0 { b as f64 * 100.0 / d as f64 } else { 0.0 };
    let gib = |b: i64| b as f64 / (1u64 << 30) as f64;
    let mut out = String::new();
    out.push_str(&format!(
        "E3D8 profile_large secs={secs:.1} rows={} truncated={truncated} all_gib={:.2} unknown_gib={:.2} unknown_pct={:.1} verdict(<=20%)={}\n",
        rows.len(),
        gib(all_bytes),
        gib(unknown_total),
        pct(unknown_total, all_bytes),
        if pct(unknown_total, all_bytes) <= 20.0 { "PASS" } else { "FAIL" }
    ));
    for (k, b) in &totals {
        out.push_str(&format!("E3D8 category {k} gib={:.2} pct_of_all={:.1}\n", gib(*b), pct(*b, all_bytes)));
    }
    let adj_all = all_bytes - test_bytes;
    let adj_unknown = unknown_total - test_unknown;
    out.push_str(&format!(
        "E3D8 test_data rows={} gib={:.3} by_category={:?} | adjusted(시험 데이터 제외) all_gib={:.2} unknown_gib={:.2} unknown_pct={:.1} verdict(<=20%)={}\n",
        test_rows.len(),
        gib(test_bytes),
        test_by_cat.iter().map(|(k, v)| format!("{k}:{:.3}", gib(*v))).collect::<Vec<_>>(),
        gib(adj_all),
        gib(adj_unknown),
        pct(adj_unknown, adj_all),
        if pct(adj_unknown, adj_all) <= 20.0 { "PASS" } else { "FAIL" }
    ));
    let mut places: Vec<_> = by_place.iter().collect();
    places.sort_by(|a, b| b.1.cmp(a.1));
    for (k, b) in places {
        out.push_str(&format!("E3D8 unknown_place {k} gib={:.2} pct_of_unknown={:.1} pct_of_all={:.1}\n", gib(*b), pct(*b, adj_unknown), pct(*b, adj_all)));
    }
    for (k, b) in &by_kind {
        out.push_str(&format!("E3D8 unknown_rowkind {k} gib={:.2} pct_of_unknown={:.1}\n", gib(*b), pct(*b, adj_unknown)));
    }
    out.push_str(&format!(
        "E3D8 unknown 상위N밖(행 없음) gib={:.2}\n",
        gib(unknown_total - test_unknown - rows_unknown)
    ));
    // 가장 큰 unknown 행이 AppData\Local 이면 그 아래를 일반 종류로(같은 열거 — 메타데이터만). 그 안의 다른 행 몫(떼어 낸 규칙 항목·
    // 큰 파일)은 빼고 센다.
    if let Some((size, comps)) = &biggest {
        out.push_str(&format!("E3D8 biggest_unknown_row place={} gib={:.2} pct_of_unknown={:.1}\n", place_of(comps), gib(*size), pct(*size, adj_unknown)));
        if comps.len() == 2 && comps[0] == "appdata" && comps[1] == "local" {
            let mut kinds: BTreeMap<&'static str, i64> = BTreeMap::new();
            let mut names: Vec<String> = Vec::new();
            let _ = read::list_dir(&local_app, &mut |e| {
                if e.is_dir() && !e.is_name_surrogate() && !e.has_recall_attrs() {
                    names.push(e.name.to_string_lossy().into_owned());
                }
                std::ops::ControlFlow::Continue(())
            });
            let mut assigned = 0i64;
            for n in &names {
                let lower = n.to_lowercase();
                let child = local_app.join(n);
                if excluded.iter().any(|x| *x == child.to_string_lossy().to_lowercase()) {
                    continue;
                }
                let walked = i64::try_from(walk_local(&child, &excluded)).unwrap_or(i64::MAX);
                let carved: i64 = parsed
                    .iter()
                    .filter(|(c, k, _, ex)| {
                        c.len() >= 3 && c[0] == "appdata" && c[1] == "local" && c[2] == lower && !(k == "unknown" && !ex.starts_with("크기가 큰 파일"))
                    })
                    .map(|r| r.2)
                    .sum();
                let un = (walked - carved).max(0);
                *kinds.entry(local_kind(&lower)).or_default() += un;
                assigned += un;
            }
            let mut ks: Vec<_> = kinds.iter().collect();
            ks.sort_by(|a, b| b.1.cmp(a.1));
            for (k, b) in ks {
                out.push_str(&format!(
                    "E3D8 appdata_local_kind {k} gib={:.2} pct_of_row={:.1} pct_of_unknown={:.1}\n",
                    gib(*b),
                    pct(*b, *size),
                    pct(*b, adj_unknown)
                ));
            }
            out.push_str(&format!("E3D8 appdata_local (행 − 하위 합: 바로 아래 파일·열거 차) gib={:.2}\n", gib(size - assigned)));
        }
    }
    // ⑤ 출력에 경로·사용자 값 0
    let user = std::env::var("USERNAME").unwrap_or_default().to_lowercase();
    assert!(!out.contains(":\\") && (user.len() < 2 || !out.to_lowercase().contains(&user)), "출력에 경로·사용자 값 없음");
    print!("{out}");
}
