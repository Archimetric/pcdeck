//! R3-D9 E3 ⓓ 재측정(관측 전용 — 판정·기록만, 분류 규칙 변경 없음). 04-metrics E3 ⓓ 정정(2026-11-16, 제품 결정 "펼치기 + 기준
//! 변경"):
//! - **ⓓ-1(합격 기준)**: 분모 = 정리 제안이 가능한 범위 = `rules` 훑기(고정 규칙 경로 + 등록된 클라우드 루트) 결과에서 시스템 폴더를
//!   뺀 것. 그 안에서 `unknown` 용량 ≤ 20%.
//! - **ⓓ-2(설명력, 기록만)**: `profile_large` 의 `unknown` 비율과, 앱 데이터 폴더 두 단계 펼치기로 보이는 상위 항목의 **종류**(이름·
//!   경로는 내지 않는다 — 일반 폴더 이름표로 종류만).
//!
//! **기본으로 돌지 않는다**(`#[ignore]` + `PCDECK_E3=1` 두 겹). CTO 가 제품 소유자에게 알린 뒤:
//!   PCDECK_E3=1 cargo test --release -p pcdeck-core --test storage_d9_e3 -j 2 -- --ignored --nocapture
//!
//! C-1 조건(MASTERPLAN-R3 D-12 · §8, `storage_d8_e3` 와 같다): ① 시험 DB 에만 기록(`PCDECK_HOME` 시험 폴더 — 끝나면 가드가 정리)
//! ② 루트 = `StorageRoots::resolve_os(Test, real_readonly=true)` — `allows_os_changes()==false`, 실행·격리 명령은 부르지 않는다
//! ③ 파일 내용 읽기 0(열거·속성만) ④ 소유자 알림 = CTO ⑤ 출력에 경로·이름 0(시험이 확인).

#[path = "common/mod.rs"]
mod common;

use pcdeck_core::cloud::registry::WinSyncRootSource;
use pcdeck_core::home::RunMode;
use pcdeck_core::ipc::storage::{StorageRequest, handler};
use pcdeck_core::json::Value;
use pcdeck_core::storage::job::{StorageConfig, StorageService};
use pcdeck_core::storage::roots::StorageRoots;
use pcdeck_core::storage::scan::finalize::{TEXT_APP_DATA_FOLDER, TEXT_APP_DATA_REST};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn call(svc: &StorageService, text: &str) -> Value {
    let r = StorageRequest::decode(text).unwrap().unwrap();
    handler::handle(svc, r.command, pcdeck_core::now_ms()).unwrap_or_else(|e| panic!("{e}"))
}

struct Row {
    path: String,
    category: String,
    size: i64,
    explanation: String,
    rule_id: Option<i64>,
}

/// 스캔 하나를 끝까지 돌리고 (걸린 초, 분류 합계, 행, truncated).
fn scan(svc: &StorageService, scope: &str) -> (f64, BTreeMap<String, i64>, Vec<Row>, bool) {
    let t = Instant::now();
    let v = call(svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.scan","args":{{"scope":"{scope}"}}}}"#));
    let sid = v.get("scan_id").and_then(Value::as_i64).unwrap();
    while svc.running_job().is_some() {
        assert!(t.elapsed() < Duration::from_secs(1800), "30분 안에 끝나지 않음 — 보고");
        std::thread::sleep(Duration::from_millis(200));
    }
    let secs = t.elapsed().as_secs_f64();
    let st = call(svc, r#"{"v":1,"id":1,"cmd":"storage.status"}"#);
    let outcome = st.get("last").and_then(|l| l.get("outcome")).and_then(Value::as_str).unwrap_or("?").to_owned();
    assert_eq!(outcome, "done", "{scope} 스캔이 끝까지 감");
    let mut totals = BTreeMap::new();
    let mut rows = Vec::new();
    let mut truncated = false;
    let mut off = 0;
    loop {
        let page = call(svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.items","args":{{"scan_id":{sid},"offset":{off},"limit":500}}}}"#));
        if off == 0 {
            truncated = page.get("truncated").and_then(Value::as_bool).unwrap_or(false);
            for c in page.get("category_totals").and_then(Value::as_array).cloned().unwrap_or_default() {
                let k = c.get("category").and_then(Value::as_str).unwrap_or("?").to_owned();
                totals.insert(k, c.get("size_bytes").and_then(Value::as_i64).unwrap_or(0));
            }
        }
        let its = page.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
        let n = its.len();
        for r in its {
            rows.push(Row {
                path: r.get("display_path").and_then(Value::as_str).unwrap_or("").to_owned(),
                category: r.get("category").and_then(Value::as_str).unwrap_or("?").to_owned(),
                size: r.get("size_bytes").and_then(Value::as_i64).unwrap_or(0),
                explanation: r.get("explanation_ko").and_then(Value::as_str).unwrap_or("").to_owned(),
                rule_id: r.get("rule_id").and_then(Value::as_i64),
            });
        }
        if n < 500 {
            break;
        }
        off += 500;
    }
    (secs, totals, rows, truncated)
}

fn lower_components(path: &str, base: &str) -> Option<Vec<String>> {
    let p = path.to_lowercase();
    let base = base.trim_end_matches('\\').to_lowercase();
    let rest = p.strip_prefix(&base)?.strip_prefix('\\')?;
    Some(rest.split('\\').filter(|c| !c.is_empty()).map(str::to_owned).collect())
}

/// 앱 데이터 폴더(`Local`·`Roaming`·`LocalLow`) 바로 아래 폴더 이름(소문자) → 일반 종류. Windows·흔한 앱의 일반 폴더 이름표 — 출력은
/// 종류 이름만(`storage_d8_e3::local_kind` 를 Roaming 이름표까지 넓힘).
fn app_kind(name: &str) -> &'static str {
    match name {
        "packages" => "스토어 앱 데이터(Packages)",
        "programs" => "사용자 설치 프로그램(Programs)",
        "microsoft" => "Microsoft 폴더(Edge 프로필·OneDrive·Windows 구성요소)",
        "google" | "bravesoftware" | "mozilla" | "naver" | "vivaldi" | "opera software" | "whale" => "브라우저 프로필(캐시 제외 나머지)",
        "docker" | "docker desktop" | "wsl" | "lxss" => "Docker·WSL 디스크",
        "nvidia" | "nvidia corporation" | "amd" | "intel" | "d3dscache" => "그래픽 드라이버 캐시",
        "temp" => "%TEMP% 중 규칙 밖 몫",
        "jetbrains" | "pnpm" | "pnpm-cache" | "yarn" | "npm-cache" | "npm" | "pip" | "uv" | "ms-playwright" | "electron" | "deno" | "node"
        | "go-build" | "nuget" | "conda" | "github" | "githubdesktop" | "cypress" | "code" | "cursor" | "programs-dev" | "python" => "개발 도구 데이터",
        "discord" | "slack" | "zoom" | "kakaotalk" | "kakao" | "telegram desktop" | "whatsapp" | "teams" => "메신저·회의 앱",
        "claude" | "anthropicclaude" | "chatgpt" | "openai" => "AI 도구 앱",
        "crashdumps" => "충돌 덤프",
        _ => "그 밖 앱 데이터",
    }
}

fn place(dir: &str) -> &'static str {
    match dir {
        "local" => "AppData\\Local",
        "roaming" => "AppData\\Roaming",
        "locallow" => "AppData\\LocalLow",
        _ => "AppData(그 밖)",
    }
}

#[test]
#[ignore = "E3 ⓓ 재측정 — PCDECK_E3=1 일 때만(개발자 PC 실제 경로 읽기 전용)"]
fn e3_d9_rules_denominator_and_app_data_expansion() {
    if std::env::var("PCDECK_E3").ok().as_deref() != Some("1") {
        eprintln!("PCDECK_E3=1 이 아니라 건너뜀");
        return;
    }
    let home = common::test_home("r3-d9-e3"); // 시험 묶음 끝에 정리(common::fresh_dir 등록)
    let roots = StorageRoots::resolve_os(RunMode::Test, true, home.root()).unwrap();
    assert!(!roots.allows_os_changes(), "C-1 ②: 읽기 전용 루트");
    let profile = roots.profile().as_str().to_owned();
    let temp = roots.temp().to_path_buf();
    let svc = StorageService::new(StorageConfig::new(home.clone(), roots, Arc::new(WinSyncRootSource)));
    let pct = |b: i64, d: i64| if d > 0 { b as f64 * 100.0 / d as f64 } else { 0.0 };
    let gib = |b: i64| b as f64 / (1u64 << 30) as f64;
    let mut out = String::new();

    // ---------------- ⓓ-1: rules 훑기, 시스템 폴더 제외 ----------------
    let (secs, totals, rows, truncated) = scan(&svc, "rules");
    let all: i64 = totals.values().sum();
    let system = totals.get("system_info").copied().unwrap_or(0);
    let unknown = totals.get("unknown").copied().unwrap_or(0);
    let denom = all - system;
    out.push_str(&format!(
        "E3D9 d1 rules secs={secs:.1} rows={} truncated={truncated} all_gib={:.2} system_info_gib={:.2} denominator(시스템 폴더 제외)_gib={:.2} unknown_gib={:.3} unknown_pct={:.2} verdict(<=20%)={}\n",
        rows.len(),
        gib(all),
        gib(system),
        gib(denom),
        gib(unknown),
        pct(unknown, denom),
        if pct(unknown, denom) <= 20.0 { "PASS" } else { "FAIL" }
    ));
    for (k, b) in &totals {
        out.push_str(&format!("E3D9 d1 category {k} gib={:.3} pct_of_denominator={:.2}\n", gib(*b), if k == "system_info" { 0.0 } else { pct(*b, denom) }));
    }
    // unknown 행이 있으면 그 종류(규칙 없는 묶음인가 · 클라우드 루트 안인가 — 경로 없이)
    let unk_rows: Vec<&Row> = rows.iter().filter(|r| r.category == "unknown").collect();
    out.push_str(&format!(
        "E3D9 d1 unknown_rows={} with_rule_id={} gib={:.3}\n",
        unk_rows.len(),
        unk_rows.iter().filter(|r| r.rule_id.is_some()).count(),
        gib(unk_rows.iter().map(|r| r.size).sum())
    ));

    // ---------------- ⓓ-2: profile_large unknown + 앱 데이터 펼침 상위 항목 종류 ----------------
    let (secs, totals, rows, truncated) = scan(&svc, "profile_large");
    let all: i64 = totals.values().sum();
    let unknown = totals.get("unknown").copied().unwrap_or(0);
    out.push_str(&format!(
        "E3D9 d2 profile_large secs={secs:.1} rows={} truncated={truncated} all_gib={:.2} unknown_gib={:.2} unknown_pct={:.1} (기록만 — 합격 기준 아님)\n",
        rows.len(),
        gib(all),
        gib(unknown),
        pct(unknown, all)
    ));
    for (k, b) in &totals {
        out.push_str(&format!("E3D9 d2 category {k} gib={:.2} pct_of_all={:.1}\n", gib(*b), pct(*b, all)));
    }
    // 시험 데이터(%TEMP% 바로 아래 pcdeck*) 몫 — d8 과 같은 방식
    let temp_comps = lower_components(&temp.to_string_lossy(), &profile).unwrap_or_default();
    let is_test = |c: &[String]| {
        !temp_comps.is_empty() && c.len() > temp_comps.len() && c[..temp_comps.len()] == temp_comps[..] && c[temp_comps.len()].starts_with("pcdeck")
    };
    let parsed: Vec<(Vec<String>, &Row)> = rows.iter().filter_map(|r| Some((lower_components(&r.path, &profile)?, r))).collect();
    let test_bytes: i64 = parsed.iter().filter(|(c, _)| is_test(c)).map(|(_, r)| r.size).sum();
    let test_unknown: i64 = parsed.iter().filter(|(c, r)| is_test(c) && r.category == "unknown").map(|(_, r)| r.size).sum();
    out.push_str(&format!(
        "E3D9 d2 test_data gib={:.3} | adjusted(시험 데이터 제외) unknown_pct={:.1}\n",
        gib(test_bytes),
        pct(unknown - test_unknown, all - test_bytes)
    ));
    // 앱 데이터 펼침 행: AppData\<Local|Roaming|LocalLow>\… 의 unknown 폴더 행(큰 파일 행 제외)
    let mut app_rows: Vec<(&'static str, usize, &'static str, bool, i64)> = Vec::new(); // (위치, 단계, 종류, 나머지 행, 크기)
    let mut biggest_unknown: Option<(i64, String)> = None;
    for (c, r) in &parsed {
        if r.category != "unknown" || r.explanation.starts_with("크기가 큰 파일") || is_test(c) {
            continue;
        }
        let desc = if c.first().map(String::as_str) == Some("appdata") && c.len() >= 2 {
            let level = c.len() - 2; // 0 = 앱 데이터 폴더 자신(나머지 행), 1 = <앱>, 2 = <앱>\<하위>
            let rest = r.explanation == TEXT_APP_DATA_REST || r.explanation.starts_with("크기가 큰 폴더에서");
            let kind = if level >= 1 { app_kind(&c[2]) } else { "앱 데이터 폴더 자신(바로 아래 파일·작은 폴더)" };
            let is_app = r.explanation == TEXT_APP_DATA_FOLDER || r.explanation == TEXT_APP_DATA_REST;
            if is_app {
                app_rows.push((place(&c[1]), level, kind, rest, r.size));
            }
            format!("{} 단계{}{} {}", place(&c[1]), level, if rest { " 나머지" } else { "" }, kind)
        } else if c.first().is_some_and(|f| f.starts_with('.')) {
            "점(.)으로 시작하는 폴더".into()
        } else {
            "그 밖 폴더".into()
        };
        if biggest_unknown.as_ref().is_none_or(|(b, _)| r.size > *b) {
            biggest_unknown = Some((r.size, desc));
        }
    }
    let app_total: i64 = app_rows.iter().map(|r| r.4).sum();
    out.push_str(&format!(
        "E3D9 d2 app_data_rows={} (단계1 {} · 단계2 {} · 나머지 {}) gib={:.2} pct_of_unknown={:.1}\n",
        app_rows.len(),
        app_rows.iter().filter(|r| r.1 == 1 && !r.3).count(),
        app_rows.iter().filter(|r| r.1 == 2 && !r.3).count(),
        app_rows.iter().filter(|r| r.3).count(),
        gib(app_total),
        pct(app_total, unknown - test_unknown)
    ));
    let mut by_kind: BTreeMap<&'static str, i64> = BTreeMap::new();
    for r in &app_rows {
        *by_kind.entry(r.2).or_default() += r.4;
    }
    let mut ks: Vec<_> = by_kind.into_iter().collect();
    ks.sort_by(|a, b| b.1.cmp(&a.1));
    for (k, b) in &ks {
        out.push_str(&format!("E3D9 d2 app_kind {k} gib={:.2} pct_of_unknown={:.1}\n", gib(*b), pct(*b, unknown - test_unknown)));
    }
    let mut top = app_rows.clone();
    top.sort_by(|a, b| b.4.cmp(&a.4));
    for (i, (pl, level, kind, rest, size)) in top.iter().take(15).enumerate() {
        out.push_str(&format!(
            "E3D9 d2 app_top {:>2} {pl} 단계{level}{} {kind} gib={:.2} pct_of_unknown={:.1}\n",
            i + 1,
            if *rest { " 나머지" } else { "" },
            gib(*size),
            pct(*size, unknown - test_unknown)
        ));
    }
    if let Some((size, desc)) = &biggest_unknown {
        out.push_str(&format!("E3D9 d2 biggest_unknown_row {desc} gib={:.2} pct_of_unknown={:.1}\n", gib(*size), pct(*size, unknown - test_unknown)));
    }
    // ⑤ 출력에 경로·사용자 값 0
    let user = std::env::var("USERNAME").unwrap_or_default().to_lowercase();
    assert!(!out.contains(":\\") && (user.len() < 2 || !out.to_lowercase().contains(&user)), "출력에 경로·사용자 값 없음");
    print!("{out}");
}
