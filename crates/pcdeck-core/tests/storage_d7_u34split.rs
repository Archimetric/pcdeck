//! R3-D7 U-34 보강 — `rules` 가 120초를 넘을 때 시스템 폴더(`%WINDIR%`·Program Files) 보행 몫을 따로 잰다(관측 전용, 판정 없음).
//! R3-D2(시스템 폴더 합계는 24시간 느린 큐 + 마지막 값) 필요 여부를 수치로 보기 위한 것.
//!
//!   PCDECK_U34SPLIT=1 cargo test --release -p pcdeck-core --test storage_d7_u34split -j 2 -- --ignored --nocapture
//!
//! C-1 조건 그대로(storage_scan_u34 와 같은 루트·같은 엔진): 시험 DB 만, 읽기 전용 루트(`allows_os_changes()==false`), 열거·속성만
//! (내용 읽기 0), 출력에 경로 0. 방법: 같은 프로세스에서 ① `rules` 전체 한 번(앞 측정이 데운 캐시 상태 — "데운 값" 으로 적음)
//! ② 대상별로 같은 엔진(`scan::measure_existing`, 스캔 스레드와 같은 배경 모드·노출 모드)으로 하나씩. 비율은 같은 데운 상태끼리
//! 비교한다. 차가운 캐시 값은 이 시험으로 만들 수 없다(관리자 권한 없이 캐시를 비울 수 없음) — 차가운 `rules` 전체 값은
//! storage_scan_u34 의 첫 실행 값을 쓴다.

#[path = "common/mod.rs"]
mod common;

use pcdeck_core::db::Database;
use pcdeck_core::home::RunMode;
use pcdeck_core::storage::pathguard::NormPath;
use pcdeck_core::storage::roots::StorageRoots;
use pcdeck_core::storage::rules::{BuiltinRule, ItemKind, RuleContext};
use pcdeck_core::storage::scan::{self, CancelToken, Progress, ScanRequest};
use pcdeck_core::storage::types::ScanScope;
use std::time::Instant;

fn timed(ctx: &RuleContext, p: &NormPath, kind: ItemKind) -> (f64, u64, u64) {
    let (ctx, p) = (ctx.clone(), p.clone());
    std::thread::spawn(move || {
        let _setup = scan::thread::ThreadSetup::enter();
        let t = Instant::now();
        let m = scan::measure_existing(&ctx, &p, kind, None);
        let s = t.elapsed().as_secs_f64();
        match m {
            Ok(m) => (s, m.files + m.dirs, m.bytes),
            Err(_) => (s, 0, 0),
        }
    })
    .join()
    .unwrap()
}

#[test]
#[ignore = "U-34 보강 — PCDECK_U34SPLIT=1 일 때만(개발자 PC 실제 경로 읽기 전용)"]
fn u34_rules_time_split_by_target() {
    if std::env::var("PCDECK_U34SPLIT").ok().as_deref() != Some("1") {
        eprintln!("PCDECK_U34SPLIT=1 이 아니라 건너뜀");
        return;
    }
    let home = common::test_home("r3-d7-u34split");
    let db = Database::open(&home, "0.1.0-r3-d7", pcdeck_core::now_ms()).unwrap();
    let roots = StorageRoots::resolve_os(RunMode::Test, true, home.root()).unwrap();
    assert!(!roots.allows_os_changes(), "C-1 ②");
    let ctx = RuleContext::load(db.conn(), roots.clone(), pcdeck_core::now_ms()).unwrap();

    let t = Instant::now();
    let out = scan::run(db.conn(), &ctx, &ScanRequest { scope: ScanScope::Rules, root_path: None }, &CancelToken::new(), &Progress::new()).unwrap();
    let full = t.elapsed().as_secs_f64();
    println!("U34SPLIT rules_full_warm secs={full:.1} entries={} rows={}", out.entries_seen, out.rows_written);

    let sys = roots.system();
    let mut parts: Vec<(String, f64, u64)> = Vec::new();
    let mut sys_secs = 0.0;
    if let Some(w) = &sys.windows_dir {
        let (s, n, _) = timed(&ctx, w, ItemKind::Builtin(BuiltinRule::WindowsSystemDirs));
        sys_secs += s;
        parts.push(("windows_dir".into(), s, n));
    }
    for (i, pf) in sys.program_files.iter().enumerate() {
        let (s, n, _) = timed(&ctx, pf, ItemKind::Builtin(BuiltinRule::WindowsSystemDirs));
        sys_secs += s;
        parts.push((format!("program_files_{i}"), s, n));
    }
    let (s, n, _) = timed(&ctx, roots.temp(), ItemKind::Builtin(BuiltinRule::UserTemp));
    parts.push(("user_temp(통째)".into(), s, n));
    let local = roots.local_app_data();
    for (name, rel, rule) in [("npm_cache", "npm-cache", BuiltinRule::NpmCache), ("pip_cache", "pip\\cache", BuiltinRule::PipCache)] {
        if let Ok(p) = rel.split('\\').try_fold(local.clone(), |a, s| a.join(s))
            && p.as_path().exists()
        {
            let (s, n, _) = timed(&ctx, &p, ItemKind::Builtin(rule));
            parts.push((name.into(), s, n));
        }
    }
    let prof = roots.profile();
    let mut models = (0.0, 0u64);
    for rel in [".ollama\\models", ".cache\\huggingface", ".lmstudio\\models"] {
        if let Ok(p) = rel.split('\\').try_fold(prof.clone(), |a, s| a.join(s))
            && p.as_path().exists()
        {
            let (s, n, _) = timed(&ctx, &p, ItemKind::Builtin(BuiltinRule::ReacquirableModels));
            models.0 += s;
            models.1 += n;
        }
    }
    parts.push(("reacquirable_models".into(), models.0, models.1));
    let summed: f64 = parts.iter().map(|p| p.1).sum();
    for (k, s, n) in &parts {
        println!("U34SPLIT part {k} secs={s:.1} entries={n} pct_of_full={:.0}", s * 100.0 / full);
    }
    println!(
        "U34SPLIT system_dirs secs={sys_secs:.1} pct_of_full={:.0} | rest_measured={:.1} | unmeasured(chromium·시스템 드라이브 루트·기타)={:.1}",
        sys_secs * 100.0 / full,
        summed - sys_secs,
        (full - summed).max(0.0)
    );
}
