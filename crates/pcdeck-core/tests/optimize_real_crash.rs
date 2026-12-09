//! §8.4 "① 강제 중단 매트릭스" 의 **실제 프로세스 판**(R2c-T4, R2 `crash_matrix.py` 방식) — 실제 Windows(`WinOs`)로 ① 을
//! 실행하는 자식 프로세스(이 시험 실행 파일)가 각 동작 경계에서 **스스로 종료(코드 87)** 하고, 부모가 같은 DB 로 새 엔진을
//! 만들어 `recover` 한다. 기대: 모든 경계에서 실행은 `completed`(+`recovered_at_ms`)로 마감, 대기(`pending`) 행 0 —
//! "반쯤 상태" 0, 되돌리기 없음, 시험 프로그램 생존.
//! 수동 실행: `cargo test -p pcdeck-core --test optimize_real_crash -- --ignored --nocapture --test-threads=1 trim_real_`.
//!
//! 앱에서 ① 을 누르면 개발자 PC 의 실제 프로세스를 줄이므로(MASTERPLAN T4 지시) 실앱 판 대신 이 판을 쓴다. 대상은 이 시험이
//! 띄운 시험 프로그램 2개뿐: 판정자 [`OnlyHogs`] 가 그 번호만 통과시키고, 자식은 미리보기 대상이 정확히 그 둘이 아니면
//! 실행하지 않고 코드 98 로 끝난다. 시험 프로그램은 정지 파일이나 300초로 스스로 끝난다(강제 종료 없음).

mod common;

use pcdeck_core::db::Database;
use pcdeck_core::home::{DataHome, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::modes::fault::FaultPoint;
use pcdeck_core::modes::judge::{JudgeInput, JudgeOutcome, JudgeSnapshot, TargetJudge};
use pcdeck_core::modes::os::{ModeOs, ProcInfo};
use pcdeck_core::modes::win::WinOs;
use pcdeck_core::modes::{Engine, Requester};
use pcdeck_core::protect::ProtectAction;
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

const HOG_PREFIX: &str = "pcdeck-hogc-";
const HOG_BYTES: usize = 64 * 1024 * 1024;
const POINT_ENV: &str = "PCDECK_R2C_CRASH_POINT";
const HOME_ENV: &str = "PCDECK_R2C_CRASH_HOME";
const PIDS_ENV: &str = "PCDECK_R2C_CRASH_PIDS";

fn points() -> Vec<FaultPoint> {
    let mut v = vec![FaultPoint::AfterPlanRecorded];
    for s in 1..=2 {
        v.extend([
            FaultPoint::BeforeAction(s),
            FaultPoint::AfterActionStarted(s),
            FaultPoint::AfterActionOs(s),
            FaultPoint::AfterActionRecorded(s),
        ]);
    }
    v.push(FaultPoint::BeforeFinalize);
    v
}

fn home_at(dir: &Path) -> DataHome {
    let env = MapEnv::default().with("PCDECK_HOME", dir.as_os_str());
    DataHome::resolve(RunMode::Test, &env, ProtectedRoots::from_os().unwrap()).unwrap()
}

struct OnlyHogs(BTreeSet<u32>);
struct Snap(BTreeSet<u32>);

impl JudgeSnapshot for Snap {
    fn judge(&self, t: &ProcInfo, _: ProtectAction) -> JudgeOutcome {
        if self.0.contains(&t.pid) && t.exe_name.to_lowercase().starts_with(HOG_PREFIX) {
            JudgeOutcome::Cleared
        } else {
            JudgeOutcome::Protected("test_not_the_hog")
        }
    }
}

impl TargetJudge for OnlyHogs {
    fn snapshot(&self, _: &JudgeInput) -> Box<dyn JudgeSnapshot> {
        Box::new(Snap(self.0.clone()))
    }
    fn name_protected(&self, n: &str, _: &JudgeInput) -> Option<&'static str> {
        (!n.to_lowercase().starts_with(HOG_PREFIX)).then_some("test_not_the_hog")
    }
}

#[test]
#[ignore = "시험 프로그램 진입점"]
fn hogc_entry() {
    let exe = std::env::current_exe().unwrap();
    if !exe.file_name().unwrap().to_string_lossy().to_lowercase().starts_with(HOG_PREFIX) {
        return;
    }
    let stop = exe.with_extension("stop");
    let start = Instant::now();
    let mut buf = vec![0u8; HOG_BYTES];
    for i in (0..buf.len()).step_by(4096) {
        buf[i] = 1;
    }
    std::hint::black_box(&buf);
    while !stop.exists() && start.elapsed() < Duration::from_secs(300) {
        std::thread::sleep(Duration::from_millis(100));
    }
    std::hint::black_box(&buf);
    std::process::exit(0);
}

/// 자식 진입점 — 환경 변수가 있을 때만: ① 을 실행하다 지정 경계에서 스스로 종료(87).
#[test]
#[ignore = "중단 시험의 자식 프로세스 전용"]
fn crash_child_entry() {
    let Ok(idx) = std::env::var(POINT_ENV) else { return };
    let point = points()[idx.parse::<usize>().unwrap()];
    let dir = PathBuf::from(std::env::var(HOME_ENV).unwrap());
    let pids: BTreeSet<u32> = std::env::var(PIDS_ENV).unwrap().split(',').map(|p| p.parse().unwrap()).collect();
    let db = Database::open(&home_at(&dir), "0.2.0-test", pcdeck_core::now_ms()).unwrap();
    let e = Engine::new(db, Arc::new(WinOs::new()), Arc::new(OnlyHogs(pids.clone())))
        .with_optimize_settle(Duration::ZERO)
        .with_fault_hook(Box::new(move |p| {
            if p == point {
                std::process::exit(87); // 시험 바이너리 자신의 종료 — 그 경계에서 프로세스가 죽은 것과 같다
            }
            false
        }));
    let p = e.optimize_preview_trim().unwrap();
    let targets: BTreeSet<u32> = p.plan.targets.iter().map(|t| t.pid).collect();
    if targets != pids {
        std::process::exit(98); // 이중 확인 실패 — 실행하지 않는다
    }
    let _ = e.optimize_apply_trim(&Requester::user(), p.token.as_deref(), true);
    std::process::exit(0); // 중단 지점을 지나쳤다(시험 실패로 본다)
}

struct Hog {
    child: Child,
    exe: PathBuf,
}

impl Hog {
    fn spawn(k: usize) -> Hog {
        let dir = common::fresh_dir("r2c-crash-hog");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(format!("{HOG_PREFIX}{}-{k}.exe", std::process::id()));
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        let child = Command::new(&exe)
            .args("hogc_entry --exact --ignored --test-threads=1 -q".split(' '))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Hog { child, exe }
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

#[test]
#[ignore = "실제 프로세스 종료 매트릭스 — 수동 실행"]
fn trim_real_process_exit_at_every_boundary_leaves_no_half_state() {
    let mut hogs = vec![Hog::spawn(1), Hog::spawn(2)];
    let os = WinOs::new();
    let deadline = Instant::now() + Duration::from_secs(30);
    let pids: Vec<u32> = hogs.iter().map(|h| h.child.id()).collect();
    loop {
        let procs = os.processes().unwrap();
        let ready = pids.iter().all(|pid| {
            procs.iter().find(|p| p.pid == *pid).and_then(|p| p.created).is_some_and(|c| os.working_set(*pid, c).unwrap_or(0) > (HOG_BYTES as i64) * 9 / 10)
        });
        if ready {
            break;
        }
        assert!(Instant::now() < deadline, "시험 프로그램 준비 실패");
        std::thread::sleep(Duration::from_millis(100));
    }
    let pid_list = pids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    let mut table = Vec::new();
    for (i, point) in points().into_iter().enumerate() {
        let dir = common::fresh_dir("r2c-crash-home");
        let status = Command::new(std::env::current_exe().unwrap())
            .args("crash_child_entry --exact --ignored --test-threads=1 -q".split(' '))
            .env(POINT_ENV, i.to_string())
            .env(HOME_ENV, &dir)
            .env(PIDS_ENV, &pid_list)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(87), "{point:?}: 자식이 그 경계에서 스스로 끝나야 함(98 = 대상 이중 확인 실패)");
        let home = home_at(&dir);
        let c = Connection::open(home.db_path()).unwrap();
        let (run_id, state0): (i64, String) = c.query_row("SELECT id, state FROM mode_runs", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        let pending0: i64 = c.query_row("SELECT count(*) FROM mode_run_actions WHERE status='pending'", [], |r| r.get(0)).unwrap();
        // 재시작: 같은 DB 로 새 엔진 → 복구
        let db = Database::open(&home, "0.2.0-test", pcdeck_core::now_ms()).unwrap();
        let e = Engine::new(db, Arc::new(WinOs::new()), Arc::new(OnlyHogs(pids.iter().copied().collect())));
        let items = e.recover().unwrap();
        let (state, recovered): (String, Option<i64>) =
            c.query_row("SELECT state, recovered_at_ms FROM mode_runs WHERE id=?1", [run_id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        let rows: Vec<(String, Option<String>)> = c
            .prepare("SELECT status, reason FROM mode_run_actions WHERE run_id=?1 ORDER BY seq")
            .unwrap()
            .query_map([run_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let alive = hogs.iter_mut().all(Hog::alive);
        println!("[① 중단] {point:?}: 종료 87 · 중단 직후 {state0}/pending {pending0} → 복구 뒤 {state} recovered={} 행 {rows:?} · 안내 {} · 시험 프로그램 생존 {alive}", recovered.is_some(), items.len());
        table.push(format!("{point:?}"));
        assert_eq!(state0, "applying", "{point:?}");
        assert!(items.is_empty(), "{point:?}: ① 은 복구 안내 없음");
        assert_eq!(state, "completed", "{point:?}");
        assert!(recovered.is_some(), "{point:?}");
        assert_eq!(rows.len(), 2);
        for (st, why) in &rows {
            match st.as_str() {
                "done" => assert!(why.is_none()),
                "skipped" => assert_eq!(why.as_deref(), Some("interrupted"), "{point:?}"),
                "failed" => assert_eq!(why.as_deref(), Some("interrupted_midway"), "{point:?}"),
                other => panic!("{point:?}: 반쯤 상태 {other}"),
            }
        }
        assert!(e.pending_recovery().unwrap().is_empty(), "{point:?}");
        assert!(matches!(e.revert(run_id, &Requester::user()), Err(_)), "{point:?}: 되돌리기 없음");
        assert!(alive, "{point:?}: 시험 프로그램은 닫히지 않음");
    }
    println!("[① 중단] 경계 {}곳 전부 반쯤 상태 0: {table:?}", table.len());
}
