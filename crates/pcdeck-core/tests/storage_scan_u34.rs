//! U-34 실측 — 개발자 PC 실제 경로의 **읽기 전용** 규칙 조사 (MASTERPLAN-R3 D-12, C-1 = 허용 2026-11-11).
//!
//! **기본으로 돌지 않는다**(`#[ignore]` + 환경 변수 `PCDECK_U34=1` 두 겹). CTO 가 제품 소유자에게 한 줄 알린 뒤 직접 돌린다:
//!
//! ```text
//! PowerShell (저장소 루트):
//!   $env:PCDECK_U34 = "1"
//!   cargo test -p pcdeck-core --test storage_scan_u34 -j 2 -- --ignored --nocapture
//!   $env:PCDECK_U34 = $null
//! ```
//!
//! C-1 조건과 이 시험이 지키는 방법:
//! ① 시험 DB 에만 기록 — `PCDECK_HOME` 시험 폴더(`%TEMP%\pcdeck-core-tests\r3-u34-…`)의 DB 만 연다(운영 DB 무접촉 —
//!   `DataHome` 시험 모드 + 표식 DB).
//! ② 실행 경로 차단 — 루트는 `StorageRoots::resolve_os(Test, real_readonly=true)` → `allows_os_changes()==false`, 직접 삭제
//!   증서는 OS 호출 전에 `ReadOnlyRoots` 로 거부(시험이 확인). T1 코드에는 파일을 바꾸는 호출이 없다 — OS 변경 계수기
//!   (T3 `fsops/{remove,move,attrs}`)는 아직 없으므로 `os_change_calls=0 (구조상)` 으로 적는다.
//! ③ 파일 내용 읽기 0 — 열거(`FindFirstFileExW`)·속성 읽기·압축 크기만. 회수 속성 폴더는 열거하지 않는다(클라우드 내려받기 0).
//! ④ 실행 전 소유자 알림 — CTO 몫.
//! ⑤ 요약에 경로 0 — 출력·요약 파일에는 `rule_key`·있음/없음·크기 등급·구조 일치·분류별 크기 등급만. 경로가 들어간
//!   스캔 행은 시험 DB 안에만 있다. 시험이 요약에 `:\`·사용자 이름이 없음을 확인한다.

#[path = "common/mod.rs"]
mod common;

use pcdeck_core::db::Database;
use pcdeck_core::home::RunMode;
use pcdeck_core::storage::fsops::read::DirEntry;
use pcdeck_core::storage::pathguard::NormPath;
use pcdeck_core::storage::roots::StorageRoots;
use pcdeck_core::storage::rules::{BUILTIN_RULES, BuiltinRule, ProofRefusal, RuleContext, prove_regenerable};
use pcdeck_core::storage::scan::{self, CancelToken, Lister, OsLister, Progress, ScanRequest};
use pcdeck_core::storage::types::{Category, ScanScope};

fn size_class(b: u64) -> &'static str {
    const MIB: u64 = 1 << 20;
    const GIB: u64 = 1 << 30;
    match b {
        0 => "0",
        x if x < 100 * MIB => "<100MiB",
        x if x < GIB => "<1GiB",
        x if x < 10 * GIB => "<10GiB",
        _ => ">=10GiB",
    }
}

fn names(dir: &NormPath) -> Option<Vec<String>> {
    let mut v: Vec<DirEntry> = Vec::new();
    OsLister.list(dir.as_path(), &mut v).ok()?;
    Some(v.iter().map(|e| e.name.to_string_lossy().to_lowercase()).collect())
}

/// 규칙별 대조할 경로들(운영 루트 기준)과 "구조 일치" 판정.
fn rule_paths(roots: &StorageRoots, rule: BuiltinRule) -> Vec<NormPath> {
    let l = roots.local_app_data();
    let p = roots.profile();
    let j = |base: &NormPath, rel: &[&str]| rel.iter().try_fold(base.clone(), |acc, s| acc.join(s)).ok();
    let v: Vec<Option<NormPath>> = match rule {
        BuiltinRule::UserTemp => vec![Some(roots.temp().clone())],
        BuiltinRule::NpmCache => vec![j(l, &["npm-cache"])],
        BuiltinRule::PipCache => vec![j(l, &["pip", "Cache"])],
        BuiltinRule::YarnCache => vec![j(l, &["Yarn", "Cache"])],
        BuiltinRule::NugetHttpCache => vec![j(l, &["NuGet", "v3-cache"])],
        BuiltinRule::ChromiumCache => vec![j(l, &["Google", "Chrome", "User Data"]), j(l, &["Microsoft", "Edge", "User Data"])],
        BuiltinRule::ReacquirableModels => {
            vec![j(p, &[".ollama", "models"]), j(p, &[".cache", "huggingface"]), j(p, &[".lmstudio", "models"])]
        }
        BuiltinRule::PagefileFamily | BuiltinRule::RecycleBinEmpty => roots.system().system_drive.iter().cloned().map(Some).collect(),
        BuiltinRule::Thumbcache => vec![j(l, &["Microsoft", "Windows", "Explorer"])],
        BuiltinRule::CrashdumpsUser => vec![j(l, &["CrashDumps"])],
        BuiltinRule::WindowsSystemDirs => {
            let s = roots.system();
            s.windows_dir.iter().chain(s.program_files.iter()).cloned().map(Some).collect()
        }
        BuiltinRule::DevBuildOutputs | BuiltinRule::GitWorkFolder | BuiltinRule::LargeFilesProfile => vec![Some(p.clone())],
    };
    v.into_iter().flatten().collect()
}

/// 최상위 이름 1단계로 "외부 도구 캐시 구조가 §3.4.1 이 가정한 모양인가" 를 본다(U-34). 이름은 기록하지 않는다.
fn structure(rule: BuiltinRule, path: &NormPath) -> &'static str {
    let Some(n) = names(path) else { return "unreadable" };
    let has = |x: &str| n.iter().any(|s| s == x);
    let ok = match rule {
        BuiltinRule::NpmCache => has("_cacache"),
        BuiltinRule::PipCache => has("http") || has("http-v2") || has("wheels"),
        BuiltinRule::YarnCache => n.iter().any(|s| s.len() >= 2 && s.starts_with('v') && s[1..].chars().all(|c| c.is_ascii_digit())),
        BuiltinRule::NugetHttpCache => n.iter().any(|s| s.contains('$')),
        BuiltinRule::ChromiumCache => {
            // User Data\<프로필>\{Cache,Code Cache,GPUCache} 가 하나라도
            n.iter().any(|prof| {
                path.join(prof).ok().and_then(|pp| names(&pp)).is_some_and(|inner| {
                    inner.iter().any(|s| s == "cache" || s == "code cache" || s == "gpucache")
                })
            })
        }
        BuiltinRule::ReacquirableModels => has("blobs") || has("manifests") || has("hub") || !n.is_empty(),
        BuiltinRule::PagefileFamily => has("pagefile.sys") || has("hiberfil.sys") || has("swapfile.sys"),
        BuiltinRule::RecycleBinEmpty => has("$recycle.bin"),
        _ => return "n/a",
    };
    if ok { "match" } else { "mismatch" }
}

#[test]
#[ignore = "U-34 실측 — 소유자 알림 뒤 CTO 가 PCDECK_U34=1 + --ignored 로만 돌린다"]
fn u34_real_roots_readonly_rule_survey() {
    if std::env::var("PCDECK_U34").ok().as_deref() != Some("1") {
        println!("[U-34] PCDECK_U34=1 이 없어 건너뜀");
        return;
    }
    let home = common::test_home("r3-u34");
    let db = Database::open(&home, "0.1.0-r3-u34", pcdeck_core::now_ms()).unwrap();
    assert_eq!(home.mode(), RunMode::Test);
    let roots = StorageRoots::resolve_os(RunMode::Test, true, home.root()).unwrap();
    assert!(!roots.allows_os_changes(), "C-1 ②");
    let ctx = RuleContext::load(db.conn(), roots.clone(), pcdeck_core::now_ms()).unwrap();
    // C-1 ②: 실제 루트로는 증서가 나오지 않는다(OS 를 건드리기 전 거부)
    assert_eq!(prove_regenerable(&ctx, &roots.temp().as_path().join("x")).unwrap_err(), ProofRefusal::ReadOnlyRoots);

    let mut lines: Vec<String> = Vec::new();
    lines.push("R3-T1 U-34 실측 요약 (경로 없음 — rule_key·있음·크기 등급·구조 일치만)".to_owned());
    lines.push(format!("user_temp_valid={}", roots.user_temp_valid()));
    for rule in BUILTIN_RULES {
        let paths = rule_paths(&roots, rule);
        let mut exists = 0usize;
        let mut bytes = 0u64;
        let mut structs: Vec<&str> = Vec::new();
        for p in &paths {
            if !OsLister.exists_no_follow(p.as_path()) {
                continue;
            }
            exists += 1;
            structs.push(structure(rule, p));
            let measurable = matches!(
                rule,
                BuiltinRule::NpmCache | BuiltinRule::PipCache | BuiltinRule::YarnCache | BuiltinRule::NugetHttpCache | BuiltinRule::ReacquirableModels
            );
            if measurable && let Ok(m) = scan::measure_existing(&ctx, p, pcdeck_core::storage::rules::ItemKind::Builtin(rule), None) {
                bytes += m.bytes;
            }
        }
        lines.push(format!(
            "{}: exists={}/{} size={} structure={}",
            rule.key(),
            exists,
            paths.len(),
            if bytes > 0 { size_class(bytes) } else { "-" },
            if structs.is_empty() { "-".to_owned() } else { structs.join(",") }
        ));
    }

    // 규칙 범위 스캔(시험 DB 에만 기록) — 분류 분포·시간. R3-D8: 같은 시험 DB 로 두 번 — 1회 = 시스템 폴더 합계 저장값 없음(걷고
    // 저장), 2회 = 저장값 있음(시스템 폴더를 걷지 않음). 예산 판정은 2회(R3-D2 결정 뒤 사용자가 보는 평소 시간).
    let mut runs: Vec<(f64, scan::ScanOutcome)> = Vec::new();
    for _ in 0..2 {
        let ctx = RuleContext::load(db.conn(), roots.clone(), pcdeck_core::now_ms()).unwrap();
        let started = std::time::Instant::now();
        let out =
            scan::run(db.conn(), &ctx, &ScanRequest { scope: ScanScope::Rules, root_path: None }, &CancelToken::new(), &Progress::new())
                .unwrap();
        runs.push((started.elapsed().as_secs_f64(), out));
    }
    for (n, (secs, o)) in runs.iter().enumerate() {
        lines.push(format!(
            "rules_scan#{}: status={} elapsed_s={:.1} system_sizes={} entries={} rows={} truncated={} dir_errors={} links_not_followed={} exposure={:?} background={:?}",
            n + 1,
            o.status.as_str(),
            secs,
            match o.system_sizes {
                scan::system::SystemSizesUse::NotApplicable => "n/a",
                scan::system::SystemSizesUse::Measured { saved: true } => "measured+saved",
                scan::system::SystemSizesUse::Measured { saved: false } => "measured(not saved)",
                scan::system::SystemSizesUse::Stored { .. } => "stored",
            },
            o.entries_seen,
            o.rows_written,
            o.truncated,
            o.dir_errors,
            o.surrogates_not_followed,
            o.exposure.map(|e| match e {
                scan::thread::ExposureReport::Thread => "thread",
                scan::thread::ExposureReport::ProcessFallback(_) => "process_fallback",
                scan::thread::ExposureReport::Failed(_) => "failed",
            }),
            o.background.map(|b| match b {
                scan::thread::Background::Entered => "entered",
                scan::thread::Background::AlreadyBackground => "already",
                scan::thread::Background::Failed(_) => "failed",
            }),
        ));
    }
    let second = runs[1].0;
    lines.push(format!("u34_budget: second_run_s={second:.1} budget_s=120 verdict={}", if second <= 120.0 { "PASS" } else { "FAIL" }));
    let out = runs.pop().map(|(_, o)| o).unwrap();
    let total: u64 = out.category_bytes.iter().sum();
    for (i, c) in Category::ALL.iter().enumerate() {
        let b = out.category_bytes[i];
        let pct = if total > 0 { b as f64 * 100.0 / total as f64 } else { 0.0 };
        lines.push(format!("category {}: size={} share={:.0}%", c.as_str(), size_class(b), pct));
    }
    let by_rule: Vec<(String, i64)> = {
        let mut st = db
            .conn()
            .prepare(
                "SELECT COALESCE(r.rule_key, CASE WHEN i.category = 'cloud_local_copy' THEN '(cloud_root)' ELSE '(none)' END), count(*)
                 FROM cleanup_items i LEFT JOIN cleanup_rules r ON r.id = i.rule_id WHERE i.scan_id = ?1 GROUP BY 1 ORDER BY 1",
            )
            .unwrap();
        st.query_map([out.scan_id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
    };
    for (k, n) in by_rule {
        lines.push(format!("items {k}: {n}"));
    }
    lines.push("os_change_calls=0 (구조상 — T1 코드에 파일·속성 변경 호출 없음, 계수기는 T3 fsops 에서 연결)".to_owned());
    lines.push("file_content_reads=0 (열거·속성·압축 크기만)".to_owned());

    let summary = lines.join("\n");
    // ⑤ 누출 확인 — 드라이브 경로·사용자 프로필 이름이 없어야 한다
    assert!(!summary.contains(":\\"), "요약에 경로");
    let user = roots.profile().file_name().to_lowercase();
    assert!(user.len() < 2 || !summary.to_lowercase().contains(&user), "요약에 사용자 이름");
    println!("{summary}");
    let file = home.root().join("u34-summary.txt");
    std::fs::write(&file, summary.as_bytes()).unwrap();
    println!("[U-34] 요약 파일 = PCDECK_HOME\\u34-summary.txt (시험 폴더 안), 스캔 행 = 시험 DB cleanup_scans.id={}", out.scan_id);
}
