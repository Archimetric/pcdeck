//! AC-57 실동작 — 일괄 최적화 ① 을 **실제 Windows(`WinOs`)** 로 실행하고 **실제로 5분(설정 `optimize_trim_recheck_sec`
//! 기본 300초)을 기다린 뒤** `avail_phys_recheck_bytes` 가 채워지는지 본다(R2c-T4). 5분이 넘게 걸리므로 `#[ignore]` —
//! 수동 실행: `cargo test -p pcdeck-core --test optimize_real_recheck -- --ignored --nocapture ac57_`.
//!
//! 대상은 **이 시험이 띄운 시험 프로그램 하나뿐**(사용자의 프로그램을 줄이지 않는다, `optimize_real.rs` 와 같은 이중 확인):
//! 1. 판정자 [`HogAndSelf`] 는 시험 프로그램과 **이 시험 프로세스 자신**만 통과시키고 나머지는 모두 보호다. 자신을 통과시키는
//!    것은 "pcdeck(이 시험 프로세스) 자신은 대상 아님" 을 판정자가 아니라 ① 의 대상 고르기 규칙이 막는지 보려는 것이다.
//! 2. 미리보기 대상이 정확히 시험 프로그램 하나인지 확인하고, 아니면 실행하지 않고 실패한다.
//! 3. 시험 프로그램은 정지 파일(`<exe>.stop`)을 보거나 420초가 지나면 스스로 끝난다 — 강제 종료하지 않는다.
//!
//! "기록 후 실행"(I1) 의 증거: 실행 직전 판정(`clear` → `judge`)이 불릴 때 판정자가 **별도 DB 연결로** 그 행을 읽어 둔다.
//! 그 순간 `trim_working_set` 행은 이미 있어야 하고(`before_state_json` 포함, 상태 `pending`, 시작 표시 `executed_at_ms`
//! 있음), OS 호출은 그 뒤다.

mod common;

use pcdeck_core::db::Database;
use pcdeck_core::json::{self, Value};
use pcdeck_core::modes::engine::TrimRecheck;
use pcdeck_core::modes::judge::{JudgeInput, JudgeOutcome, JudgeSnapshot, TargetJudge};
use pcdeck_core::modes::os::{ModeOs, ProcInfo};
use pcdeck_core::modes::win::WinOs;
use pcdeck_core::modes::{Engine, Requester};
use pcdeck_core::protect::ProtectAction;
use rusqlite::{Connection, OptionalExtension};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const HOG_PREFIX: &str = "pcdeck-hog5-";
const HOG_ARGS: &str = "hog5_entry --exact --ignored --test-threads=1 -q";
const HOG_BYTES: usize = 500 * 1024 * 1024;
const HOG_LIFE: Duration = Duration::from_secs(420);
const MIB: f64 = 1024.0 * 1024.0;

#[test]
#[ignore = "시험 프로그램 진입점 — 사본 이름이 pcdeck-hog5- 로 시작할 때만 동작"]
fn hog5_entry() {
    let exe = std::env::current_exe().unwrap();
    let name = exe.file_name().unwrap().to_string_lossy().to_lowercase();
    if !name.starts_with(HOG_PREFIX) {
        return;
    }
    let stop = exe.with_extension("stop");
    let start = Instant::now();
    let mut buf = vec![0u8; HOG_BYTES];
    for i in (0..buf.len()).step_by(4096) {
        buf[i] = 1;
    }
    std::hint::black_box(&buf);
    while !stop.exists() && start.elapsed() < HOG_LIFE {
        std::thread::sleep(Duration::from_millis(100));
    }
    std::hint::black_box(&buf);
    std::process::exit(0); // 시험 프로그램 자신의 정상 종료
}

struct Hog {
    child: Child,
    exe: PathBuf,
}

impl Hog {
    fn spawn() -> Hog {
        let dir = common::fresh_dir("opt-real-recheck-hog");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(format!("{HOG_PREFIX}{}.exe", std::process::id()));
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        let child = Command::new(&exe)
            .args(HOG_ARGS.split(' '))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Hog { child, exe }
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    fn alive(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }
}

impl Drop for Hog {
    fn drop(&mut self) {
        let _ = std::fs::write(self.exe.with_extension("stop"), b"stop");
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.alive() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// 판정 때 본 DB 의 `trim_working_set` 행 (상태, before_state_json, executed_at_ms). 행이 없으면 `None`.
type Seen = Option<(String, Option<String>, Option<i64>)>;

/// 시험 프로그램과 이 시험 프로세스만 통과 — 그 밖은 전부 보호. 시험 프로그램을 판정할 때마다 DB 행을 읽어 둔다.
struct HogAndSelf {
    hog: u32,
    db: PathBuf,
    seen: Arc<Mutex<Vec<Seen>>>,
}

struct Snap {
    hog: u32,
    db: PathBuf,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl JudgeSnapshot for Snap {
    fn judge(&self, t: &ProcInfo, _: ProtectAction) -> JudgeOutcome {
        if t.pid == std::process::id() {
            return JudgeOutcome::Cleared; // 자신 — 대상 고르기 규칙이 막아야 한다
        }
        if t.pid != self.hog || t.created.is_none() || !t.exe_name.to_lowercase().starts_with(HOG_PREFIX) {
            return JudgeOutcome::Protected("test_not_the_hog");
        }
        let row = Connection::open(&self.db).ok().and_then(|c| {
            c.query_row(
                "SELECT status, before_state_json, executed_at_ms FROM mode_run_actions \
                 WHERE action_type = 'trim_working_set' ORDER BY id DESC LIMIT 1",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<i64>>(2)?)),
            )
            .optional()
            .ok()
            .flatten()
        });
        self.seen.lock().unwrap().push(row);
        JudgeOutcome::Cleared
    }
}

impl TargetJudge for HogAndSelf {
    fn snapshot(&self, _: &JudgeInput) -> Box<dyn JudgeSnapshot> {
        Box::new(Snap { hog: self.hog, db: self.db.clone(), seen: self.seen.clone() })
    }
    fn name_protected(&self, n: &str, _: &JudgeInput) -> Option<&'static str> {
        (!n.to_lowercase().starts_with(HOG_PREFIX)).then_some("test_not_the_hog")
    }
}

fn now_iso() -> String {
    format!("{}", pcdeck_core::now_ms())
}

/// AC-57 전체(코어): 500 MiB 시험 프로그램 → ① → 생존·작업 집합 감소·기록 후 실행·`completed`·10초 뒤 값 →
/// **실제 300초 대기** → `optimize_trim_recheck` 가 `avail_phys_recheck_bytes` 를 채움. 이 시험 프로세스 자신은 대상 아님.
#[test]
#[ignore = "실제 5분 대기 — 수동 실행"]
fn ac57_trim_then_real_five_minute_recheck_fills_avail() {
    let mut hog = Hog::spawn();
    let os = WinOs::new();
    let deadline = Instant::now() + Duration::from_secs(30);
    let created = loop {
        if let Some(c) = os.processes().unwrap().into_iter().find(|p| p.pid == hog.pid()).and_then(|p| p.created)
            && os.working_set(hog.pid(), c).unwrap_or(0) > (HOG_BYTES as i64) * 9 / 10
        {
            break c;
        }
        assert!(Instant::now() < deadline, "시험 프로그램이 500 MiB 를 잡지 못함");
        std::thread::sleep(Duration::from_millis(100));
    };
    println!("[AC-57] {} 시험 프로그램 pid={} 작업 집합 {:.1} MiB", now_iso(), hog.pid(), os.working_set(hog.pid(), created).unwrap() as f64 / MIB);

    let home = common::test_home("opt-real-recheck");
    let db_path = home.db_path();
    let db = Database::open(&home, "0.2.0-test", pcdeck_core::now_ms()).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let judge = HogAndSelf { hog: hog.pid(), db: db_path.clone(), seen: seen.clone() };
    let e = Engine::new(db, Arc::new(WinOs::new()), Arc::new(judge));

    let p = e.optimize_preview_trim().unwrap();
    let targets: Vec<u32> = p.plan.targets.iter().map(|t| t.pid).collect();
    println!("[AC-57] 미리보기 대상 {targets:?} · 제외 {:?} · 이 시험 프로세스 pid={}", p.plan.excluded, std::process::id());
    assert_eq!(targets, vec![hog.pid()], "이중 확인: 대상은 시험 프로그램 하나뿐 — 아니면 실행하지 않는다");
    assert!(!targets.contains(&std::process::id()), "판정자가 통과시켜도 pcdeck(이 시험 프로세스) 자신은 대상 아님");
    let before = p.plan.targets[0].working_set_bytes;
    seen.lock().unwrap().clear(); // 계획 때 판정은 빼고 실행 쪽만 본다

    let t0 = Instant::now();
    let out = e.optimize_apply_trim(&Requester::user(), p.token.as_deref(), true).unwrap();
    let took = t0.elapsed();
    let after10 = os.working_set(hog.pid(), created).unwrap();
    println!(
        "[AC-57] {} 적용 run={} state={} 걸린 시간 {:.1}초 · 작업 집합 {:.1} → (10초 뒤) {:.1} MiB · 생존 {}",
        now_iso(),
        out.outcome.run_id,
        out.outcome.state.as_str(),
        took.as_secs_f64(),
        before as f64 / MIB,
        after10 as f64 / MIB,
        hog.alive()
    );
    assert_eq!(out.outcome.state.as_str(), "completed");
    assert!(took >= Duration::from_secs(10), "10초 뒤 값을 기다렸다: {took:?}");
    assert!(hog.alive(), "시험 프로그램은 살아 있다(닫지 않음)");
    assert!(after10 < before / 4, "작업 집합이 크게 줄어야 함: {before} → {after10}");

    // 기록 후 실행: 판정(계획 + 실행 직전) 중 마지막 = 실행 직전. 그때 행이 이미 pending + before_state_json + 시작 표시.
    let seen = seen.lock().unwrap().clone();
    println!("[AC-57] 실행 쪽 판정 때 본 DB 행 {seen:?}");
    let last = seen.last().cloned().flatten().expect("실행 직전 판정 때 trim_working_set 행이 이미 있어야 한다(기록 후 실행)");
    assert_eq!(last.0, "pending", "OS 호출 전이므로 아직 pending");
    let ws_of = |s: &str| json::parse(s).unwrap().get("working_set_bytes").and_then(Value::as_i64);
    assert_eq!(last.1.as_deref().and_then(ws_of), Some(before), "before_state_json 에 실행 전 작업 집합");
    assert!(last.2.is_some(), "실행 시작 표시(executed_at_ms)가 OS 호출 전에 찍혔다");

    let c = Connection::open(&db_path).unwrap();
    let (state, applied_at, commit_b, commit_a, avail_b, avail_a, recheck0): (String, i64, Option<i64>, Option<i64>, Option<i64>, Option<i64>, Option<i64>) = c
        .query_row(
            "SELECT state, applied_at_ms, commit_before_bytes, commit_after_bytes, avail_phys_before_bytes, avail_phys_after_bytes, avail_phys_recheck_bytes FROM mode_runs WHERE id = ?1",
            [out.outcome.run_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .unwrap();
    println!("[AC-57] mode_runs state={state} 커밋 {commit_b:?} → {commit_a:?} · 가용 {avail_b:?} → {avail_a:?} · 5분 뒤 {recheck0:?}");
    assert_eq!(state, "completed");
    assert!(recheck0.is_none(), "5분 전에는 비어 있다");
    let (status, ts): (String, Option<i64>) = c
        .query_row("SELECT status, executed_at_ms FROM mode_run_actions WHERE run_id = ?1", [out.outcome.run_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!(status, "done");
    assert!(ts.is_some_and(|t| t <= applied_at), "실행 시작 표시 ≤ 마감 시각");

    // 때가 되기 전에는 채우지 않는다
    let early = e.optimize_trim_recheck(out.outcome.run_id, pcdeck_core::now_ms()).unwrap();
    println!("[AC-57] 즉시 다시 재기 → {early:?}");
    let TrimRecheck::NotDue { due_at_ms } = early else { panic!("5분 전에는 NotDue: {early:?}") };
    assert_eq!(due_at_ms, applied_at + 300_000, "기본 300초(optimize_trim_recheck_sec)");

    // 실제로 5분 기다린다(1초 단위로 깨어 시험 프로그램 생존도 본다)
    while pcdeck_core::now_ms() < due_at_ms + 1_000 {
        std::thread::sleep(Duration::from_secs(1));
    }
    let waited = Duration::from_millis((pcdeck_core::now_ms() - applied_at) as u64);
    let r = e.optimize_trim_recheck(out.outcome.run_id, pcdeck_core::now_ms()).unwrap();
    let alive5 = hog.alive();
    let ws5 = os.working_set(hog.pid(), created).ok();
    println!(
        "[AC-57] {} 실제 대기 {:.1}초 뒤 다시 재기 → {r:?} · 시험 프로그램 생존 {alive5} · 작업 집합 {:?} MiB",
        now_iso(),
        waited.as_secs_f64(),
        ws5.map(|w| (w as f64 / MIB * 10.0).round() / 10.0)
    );
    let TrimRecheck::Filled(avail5) = r else { panic!("5분 뒤 값이 채워져야 함: {r:?}") };
    let stored: Option<i64> = c
        .query_row("SELECT avail_phys_recheck_bytes FROM mode_runs WHERE id = ?1", [out.outcome.run_id], |r| r.get(0))
        .unwrap();
    println!("[AC-57] mode_runs.avail_phys_recheck_bytes = {stored:?}");
    assert_eq!(stored, Some(avail5));
    assert!(alive5, "5분 뒤에도 시험 프로그램은 살아 있다");
    assert_eq!(e.optimize_trim_recheck(out.outcome.run_id, pcdeck_core::now_ms()).unwrap(), TrimRecheck::Already(avail5), "한 번만 쓴다");
    let runs = e.optimize_runs(5).unwrap();
    assert_eq!(runs[0].avail_phys_recheck_bytes, Some(avail5), "optimize.runs 가 5분 뒤 값을 싣는다");
    println!("[AC-57] {} 끝 — 시험 프로그램은 정지 파일로 스스로 끝난다(강제 종료 없음)", now_iso());
}
