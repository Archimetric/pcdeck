//! 일괄 최적화 ① 실동작 시험 (AC-57 의 코어 쪽 절반, R2c-T2) — 실제 Windows(`WinOs`)로, **이 시험이 띄운 시험 프로그램만**
//! 대상으로 한다.
//!
//! 안전 장치(사용자의 프로그램을 건드리지 않게, 이중 확인):
//! 1. 판정자 [`OnlyHog`] 는 시험 프로그램의 번호(+ 이름 접두사)만 통과시키고 나머지는 모두 보호로 돌려준다. ① 의 대상 고르기는
//!    판정을 줄이기 권한으로 여는 것(작업 집합 읽기)보다 **먼저** 하므로 다른 프로세스는 읽기 전용 조회(소유자·목록)만 받는다.
//! 2. 미리보기의 대상 번호가 전부 시험 프로그램인지 확인하고, 아니면 실행하지 않고 실패한다.
//! 3. 시험 프로그램은 정지 파일(`<exe>.stop`)을 보면 스스로 끝나고, 120초가 지나도 스스로 끝난다 — 강제 종료하지 않는다.
//!
//! 시험 프로그램 = 이 시험 바이너리의 사본(`pcdeck-hog-<pid>-<n>.exe`)을 `hog_entry` 하나만 돌게 실행한 것. 약 500 MiB 를
//! 잡고 모든 페이지를 한 번 써서 작업 집합에 올린 뒤 창 없이 기다린다(백그라운드).

mod common;

use pcdeck_core::db::Database;
use pcdeck_core::json::{self, Value};
use pcdeck_core::modes::judge::{JudgeInput, JudgeOutcome, JudgeSnapshot, TargetJudge};
use pcdeck_core::modes::os::{ModeOs, ProcInfo};
use pcdeck_core::modes::win::WinOs;
use pcdeck_core::modes::{Engine, Requester};
use pcdeck_core::protect::ProtectAction;
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

const HOG_PREFIX: &str = "pcdeck-hog-";
const HOG_ARGS: &str = "hog_entry --exact --ignored --test-threads=1 -q";
const HOG_BYTES: usize = 500 * 1024 * 1024;
const MIB: f64 = 1024.0 * 1024.0;

#[test]
#[ignore = "시험 프로그램 진입점 — 사본 이름이 pcdeck-hog- 로 시작할 때만 동작"]
fn hog_entry() {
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
    while !stop.exists() && start.elapsed() < Duration::from_secs(120) {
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
        let dir = common::fresh_dir("opt-real-hog");
        std::fs::create_dir_all(&dir).unwrap();
        static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let k = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let exe = dir.join(format!("{HOG_PREFIX}{}-{k}.exe", std::process::id()));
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

/// 시험 프로그램 번호만 통과 — 그 밖은 전부 보호.
struct OnlyHog(BTreeSet<u32>);
struct OnlySnap(BTreeSet<u32>);

impl JudgeSnapshot for OnlySnap {
    fn judge(&self, t: &ProcInfo, _: ProtectAction) -> JudgeOutcome {
        if self.0.contains(&t.pid) && t.created.is_some() && t.exe_name.to_lowercase().starts_with(HOG_PREFIX) {
            JudgeOutcome::Cleared
        } else {
            JudgeOutcome::Protected("test_not_the_hog")
        }
    }
}

impl TargetJudge for OnlyHog {
    fn snapshot(&self, _: &JudgeInput) -> Box<dyn JudgeSnapshot> {
        Box::new(OnlySnap(self.0.clone()))
    }
    fn name_protected(&self, n: &str, _: &JudgeInput) -> Option<&'static str> {
        (!n.to_lowercase().starts_with(HOG_PREFIX)).then_some("test_not_the_hog")
    }
}

/// 이 PC 의 ① 후보 분포 — **읽기 전용** 진단(수동 실행: `--ignored --nocapture`). 아무 프로세스도 줄이지 않고, 줄이기
/// 권한으로 열지도 않는다(작업 집합 읽기를 하지 않음). 운영 판정자(`ProtectJudge`)·소유자·앞 창 판정이 이 PC 에서 어떻게
/// 나오는지 수치로 본다(MASTERPLAN §5 "판정이 불안정하면 수치로").
#[test]
#[ignore = "읽기 전용 진단 — 수동 실행"]
fn diagnose_trim_candidates_on_this_pc_read_only() {
    use pcdeck_core::modes::judge::ProtectJudge;
    let os = WinOs::new();
    let procs = os.processes().unwrap();
    let snap = ProtectJudge.snapshot(&JudgeInput::default());
    let summary = snap.summary().unwrap();
    let front = os.front_window_pids();
    let (mut unreadable, mut other, mut owner_unknown, mut protected, mut playback, mut fg, mut candidates) = (0, 0, 0, 0, 0, 0, 0);
    let fg_set = front.as_ref().ok().map(|f| pcdeck_core::modes::optimize::target::foreground_set(&procs, os.self_pid(), f));
    let mut labels = std::collections::BTreeMap::<&str, u32>::new();
    for p in &procs {
        let Some(c) = p.created.filter(|_| !p.access_denied) else {
            unreadable += 1;
            continue;
        };
        match os.same_user(p.pid, c) {
            Ok(true) => {}
            Ok(false) => {
                other += 1;
                continue;
            }
            Err(_) => {
                owner_unknown += 1;
                continue;
            }
        }
        if let JudgeOutcome::Protected(l) = snap.judge(p, ProtectAction::TrimWorkingSet) {
            *labels.entry(l).or_default() += 1;
            if l == "protected_audio_playback" {
                playback += 1;
            } else {
                protected += 1;
            }
            continue;
        }
        if fg_set.as_ref().is_none_or(|s| s.contains(&p.pid)) {
            fg += 1;
            continue;
        }
        candidates += 1;
    }
    println!("[진단] 프로세스 {} · 열 수 없음(범위 밖) {unreadable} · 다른 사용자 {other} · 소유자 확인 못 함 {owner_unknown}", procs.len());
    println!("[진단] 보호 {protected} · 소리 {playback} · 앞 창(+자손) {fg} · 후보 {candidates}");
    println!("[진단] 보호 근거별 {labels:?}");
    println!("[진단] 앞 창 목록 {:?} · F-18.10 경고 {} ({summary:?})", front.map(|f| f.len()), summary.trim_needs_warning());
}

fn created_of(pid: u32) -> u64 {
    WinOs::new().processes().unwrap().into_iter().find(|p| p.pid == pid).and_then(|p| p.created).unwrap()
}

/// AC-57(코어): 약 500 MiB 를 잡은 비보호 시험 프로그램에 ① → 프로그램은 살아 있고 작업 집합이 줄었다. `trim_working_set`
/// 행이 실행 전 작업 집합과 함께 기록됐고 실행은 `completed`, "10초 뒤" 값이 있다. pcdeck(이 시험 프로세스) 자신은 대상 아님.
#[test]
fn trim_shrinks_a_500_mib_test_process_and_it_stays_alive() {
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
    assert_eq!(created, created_of(hog.pid()));
    assert_eq!(os.same_user(hog.pid(), created), Ok(true), "시험 프로그램은 같은 사용자 소유");
    assert!(os.front_window_pids().is_ok_and(|f| !f.contains(&hog.pid())), "창 없는 시험 프로그램은 앞 창이 아니다");

    let home = common::test_home("opt-real-trim");
    let db = Database::open(&home, "0.2.0-test", pcdeck_core::now_ms()).unwrap();
    // 운영 기본 10초 뒤 값 그대로(OPTIMIZE_SETTLE)
    let e = Engine::new(db, Arc::new(WinOs::new()), Arc::new(OnlyHog(BTreeSet::from([hog.pid()]))));
    let p = e.optimize_preview_trim().unwrap();
    let targets: Vec<u32> = p.plan.targets.iter().map(|t| t.pid).collect();
    assert_eq!(targets, vec![hog.pid()], "이중 확인: 대상은 시험 프로그램 하나뿐 — 아니면 실행하지 않는다");
    assert!(!targets.contains(&std::process::id()), "pcdeck(이 시험 프로세스) 자신은 대상 아님");
    assert!(p.meeting_warning, "이 판정자는 요약을 모른다 → 판정 실패 = 경고");
    let before = p.plan.targets[0].working_set_bytes;

    let t0 = Instant::now();
    let out = e.optimize_apply_trim(&Requester::user(), p.token.as_deref(), true).unwrap();
    let took = t0.elapsed();
    assert_eq!(out.outcome.state.as_str(), "completed");
    assert!(took >= Duration::from_secs(10), "10초 뒤 값을 기다렸다: {took:?}");
    assert!(hog.alive(), "시험 프로그램은 살아 있다(닫지 않음)");
    let now_ws = os.working_set(hog.pid(), created).unwrap();

    let c = Connection::open(home.db_path()).unwrap();
    let (target, status, before_json, after_json): (String, String, String, Option<String>) = c
        .query_row(
            "SELECT target, status, before_state_json, after_state_json FROM mode_run_actions WHERE run_id = ?1",
            [out.outcome.run_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert!(target.to_lowercase().starts_with(HOG_PREFIX));
    assert_eq!(status, "done");
    let ws_of = |s: &str| json::parse(s).unwrap().get("working_set_bytes").and_then(Value::as_i64);
    assert_eq!(ws_of(&before_json), Some(before));
    let after = ws_of(after_json.as_deref().unwrap()).unwrap();
    println!(
        "[① 실측] 시험 프로그램 작업 집합: 실행 전 {:.1} MiB → 직후 {:.1} MiB → 10초 뒤 {:.1} MiB (생존)",
        before as f64 / MIB,
        after as f64 / MIB,
        now_ws as f64 / MIB
    );
    println!(
        "[① 실측] 커밋 차지 {:?} → {:?} · 가용 {:?} → {:?} (바이트, 10초 뒤)",
        out.outcome.commit_before, out.outcome.commit_after, out.outcome.avail_before, out.outcome.avail_after
    );
    assert!(after < before / 4, "작업 집합이 크게 줄어야 함: {before} → {after}");
    assert!(out.outcome.commit_after.is_some() && out.outcome.avail_after.is_some());
}
