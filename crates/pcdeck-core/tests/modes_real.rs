//! 모드 엔진 실동작 시험 — 실제 Windows(`WinOs`)로, **이 시험이 띄운 시험 프로그램만** 대상으로 한다.
//!
//! 안전 장치(사용자의 프로그램을 건드리지 않게, 이중 확인):
//! 1. 대상 실행 파일 이름은 이 시험이 만든 사본 이름(`pcdeck-fixture-<모드>-<번호>-<pid>.exe`)뿐이다.
//! 2. 판정자 [`OnlyFixtures`] 는 시험 프로그램의 번호만 통과시키고 나머지는 모두 보호로 돌려준다.
//! 3. 적용 전 미리보기의 대상 번호가 전부 시험 프로그램인지 확인하고, 아니면 적용하지 않고 실패한다.
//! 4. 시험 프로그램은 정지 파일(`<exe>.stop`)을 보면 스스로 끝나고, 60초가 지나도 스스로 끝난다 — 시험은
//!    프로세스를 강제로 끝내지 않는다.
//!
//! 시험 프로그램 = 이 시험 바이너리의 사본을 `fixture_entry` 하나만 돌게 실행한 것. 이름의 `<모드>` 로 동작을 고른다:
//! `obey`(WM_CLOSE 에 닫힘) · `dialog`("저장할까요?" 대화상자를 띄우고 기다림) · `ignore`(무시) · `nowindow`(창 없음).

mod common;

use pcdeck_core::db::Database;
use pcdeck_core::home::{DataHome, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::json::Value;
use pcdeck_core::modes::fault::FaultPoint;
use pcdeck_core::modes::judge::{
    CAMERA_REUSE_MAX, JudgeInput, JudgeOutcome, JudgeSession, JudgeSnapshot, ProtectJudge, TargetJudge,
};
use pcdeck_core::modes::os::{IDLE_PRIORITY_CLASS, Instance, ModeOs, ProcInfo};
use pcdeck_core::modes::store::{ItemInput, PresetInput};
use pcdeck_core::modes::types::*;
use pcdeck_core::modes::win::{WinOs, close, throttle};
use pcdeck_core::modes::{Engine, Preview, Requester};
use pcdeck_core::protect::ProtectAction;
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

const FIXTURE_PREFIX: &str = "pcdeck-fixture-";
const FIXTURE_ARGS: &str = "fixture_entry --exact --ignored --test-threads=1 -q";

// ------------------------------------------------------------------ 시험 프로그램 본체

#[test]
#[ignore = "시험 프로그램 진입점 — 사본 이름이 pcdeck-fixture- 로 시작할 때만 동작"]
fn fixture_entry() {
    fixture::main_if_fixture();
}

mod fixture {
    use super::FIXTURE_PREFIX;
    use std::path::PathBuf;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::w;

    const LIFETIME: Duration = Duration::from_secs(60);
    static MODE: AtomicU8 = AtomicU8::new(0); // 0 obey 1 dialog 2 ignore
    static STOP: OnceLock<PathBuf> = OnceLock::new();
    static START: OnceLock<Instant> = OnceLock::new();

    fn should_stop() -> bool {
        STOP.get().is_some_and(|p| p.exists()) || START.get().is_some_and(|s| s.elapsed() > LIFETIME)
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_TIMER => {
                if should_stop() {
                    std::process::exit(0); // 시험 프로그램 자신의 정상 종료
                }
                LRESULT(0)
            }
            WM_CLOSE => match MODE.load(Ordering::SeqCst) {
                1 => {
                    let r = unsafe {
                        MessageBoxW(
                            Some(hwnd),
                            w!("저장하지 않은 변경 내용이 있습니다. 저장할까요?"),
                            w!("pcdeck 시험 창"),
                            MB_YESNOCANCEL,
                        )
                    };
                    if r == IDNO {
                        let _ = unsafe { DestroyWindow(hwnd) };
                    }
                    LRESULT(0)
                }
                2 => LRESULT(0),
                _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
            },
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    pub fn main_if_fixture() {
        let exe = std::env::current_exe().unwrap();
        let name = exe.file_name().unwrap().to_string_lossy().to_lowercase();
        if !name.starts_with(FIXTURE_PREFIX) {
            return;
        }
        let _ = STOP.set(exe.with_extension("stop"));
        let _ = START.set(Instant::now());
        if name.contains("-nowindow-") {
            while !should_stop() {
                std::thread::sleep(Duration::from_millis(100));
            }
            std::process::exit(0);
        }
        MODE.store(
            if name.contains("-dialog-") {
                1
            } else if name.contains("-ignore-") {
                2
            } else {
                0
            },
            Ordering::SeqCst,
        );
        unsafe {
            // 시스템 STATIC 클래스로 만들고 창 프로시저를 바꾼다(클래스 등록에 필요한 GDI feature 를 제품 크레이트에
            // 더하지 않으려고). 기본 처리는 DefWindowProcW — WM_CLOSE 의 기본 동작은 DestroyWindow 다.
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("pcdeck 시험 창 (자동으로 닫힘)"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                20,
                20,
                320,
                120,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            SetWindowLongPtrW(hwnd, GWLP_WNDPROC, wndproc as *const () as usize as isize);
            SetTimer(Some(hwnd), 1, 100, None);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::process::exit(0);
    }
}

// ------------------------------------------------------------------ 시험 쪽 도우미

/// 시험 프로그램 번호만 통과시키는 판정자 — 그 밖은 전부 보호(사용자의 프로그램이 대상이 될 수 없다).
struct OnlyFixtures(BTreeSet<u32>);

struct OnlySnap(BTreeSet<u32>);

impl JudgeSnapshot for OnlySnap {
    fn judge(&self, t: &ProcInfo, _a: ProtectAction) -> JudgeOutcome {
        if self.0.contains(&t.pid) && t.created.is_some() && t.exe_name.to_lowercase().starts_with(FIXTURE_PREFIX) {
            JudgeOutcome::Cleared
        } else {
            JudgeOutcome::Protected("test_not_a_fixture")
        }
    }
}

impl TargetJudge for OnlyFixtures {
    fn snapshot(&self, _input: &JudgeInput) -> Box<dyn JudgeSnapshot> {
        Box::new(OnlySnap(self.0.clone()))
    }
    fn name_protected(&self, exe_name: &str, _input: &JudgeInput) -> Option<&'static str> {
        (!exe_name.to_lowercase().starts_with(FIXTURE_PREFIX)).then_some("test_not_a_fixture")
    }
}

struct Fixture {
    child: Child,
    exe: PathBuf,
    name: String,
}

impl Fixture {
    fn spawn(dir: &Path, mode: &str, n: u32) -> Fixture {
        std::fs::create_dir_all(dir).unwrap();
        // 이름은 시험마다 유일해야 한다 — 병렬 시험이 같은 이름을 쓰면 남의 시험 프로그램이 "같은 이름의 다른 인스턴스" 가 되어
        // 보호(판정자 밖)로 거부된다(2026-11-09 첫 실행에서 실제로 걸림 — 안전 장치는 동작했다).
        static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let k = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let name = format!("{FIXTURE_PREFIX}{mode}-{n}-{}-{k}.exe", std::process::id());
        let exe = dir.join(&name);
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        let child = Command::new(&exe)
            .args(FIXTURE_ARGS.split(' '))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let f = Fixture { child, exe, name };
        if mode != "nowindow" {
            let deadline = Instant::now() + Duration::from_secs(15);
            while close::top_windows(&[f.pid()]).is_empty() {
                assert!(Instant::now() < deadline, "시험 창이 뜨지 않음");
                std::thread::sleep(Duration::from_millis(50));
            }
        } else {
            std::thread::sleep(Duration::from_millis(300));
        }
        f
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    fn path(&self) -> String {
        self.exe.to_string_lossy().into_owned()
    }

    fn alive(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    fn wait_exit(&mut self, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            if !self.alive() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    /// 정지 파일을 놓아 스스로 끝나게 한다(같은 실행 파일로 다시 실행된 것도 함께 끝난다).
    fn stop(&mut self) {
        let _ = std::fs::write(self.exe.with_extension("stop"), b"stop");
        let _ = self.wait_exit(Duration::from_secs(10));
        let deadline = Instant::now() + Duration::from_secs(10);
        while WinOs::new().running_with_path(&self.path()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop();
    }
}

fn close_item(f: &Fixture, policy: RestorePolicy, timeout_ms: u32) -> ItemInput {
    ItemInput {
        item_type: ItemType::CloseApp,
        exe_name: f.name.clone(),
        display_name: None,
        exe_path: None,
        custom_args: (policy == RestorePolicy::Relaunch).then(|| FIXTURE_ARGS.to_owned()),
        restore_policy: policy,
        close_timeout_ms: timeout_ms,
        enabled: true,
    }
}

fn preset(name: &str, items: Vec<ItemInput>) -> PresetInput {
    PresetInput {
        id: None,
        name: name.into(),
        kind: PresetKind::Custom,
        enabled: true,
        triggers: Vec::new(),
        auto_apply: false,
        countdown_sec: 10,
        power_plan_guid: None,
        keep_awake: false,
        pause_cloud: false,
        items,
    }
}

fn engine(home: &DataHome, pids: &[u32]) -> Engine {
    let db = Database::open(home, "0.2.0-test", pcdeck_core::now_ms()).unwrap();
    Engine::new(db, Arc::new(WinOs::new()), Arc::new(OnlyFixtures(pids.iter().copied().collect())))
}

/// 이중 확인: 미리보기에서 실행될(pending) 동작의 대상 번호가 전부 시험 프로그램인가.
fn targets_are_fixtures(p: &Preview, pids: &[u32]) -> Result<(), String> {
    for a in p.plan.actions.iter().filter(|a| a.status == ActionStatus::Pending) {
        if !a.target.to_lowercase().starts_with(FIXTURE_PREFIX) {
            return Err(format!("대상 이름이 시험 프로그램이 아님: {}", a.target));
        }
        let Some(Value::Array(list)) = a.before.get("instances") else { return Err("instances 없음".into()) };
        if list.is_empty() {
            return Err("대상 인스턴스 없음".into());
        }
        for v in list {
            let pid = v.get("pid").and_then(Value::as_i64).unwrap_or(-1);
            if !pids.iter().any(|p| i64::from(*p) == pid) {
                return Err(format!("시험 프로그램이 아닌 번호 {pid} 가 대상에 있음 — 적용하지 않음"));
            }
        }
    }
    Ok(())
}

fn assert_targets_are_fixtures(p: &Preview, pids: &[u32]) {
    if let Err(why) = targets_are_fixtures(p, pids) {
        panic!("{why}");
    }
}

fn statuses(home: &DataHome, run_id: i64) -> Vec<(i64, String, Option<String>)> {
    let c = Connection::open(home.db_path()).unwrap();
    let mut s = c.prepare("SELECT seq, status, reason FROM mode_run_actions WHERE run_id=?1 ORDER BY seq").unwrap();
    s.query_map([run_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect()
}

fn instance_of(pid: u32) -> Instance {
    let created = WinOs::new().processes().unwrap().into_iter().find(|p| p.pid == pid).unwrap().created.unwrap();
    Instance { pid, created, path: None }
}

fn count_running(name: &str) -> usize {
    WinOs::new().processes().unwrap().iter().filter(|p| p.exe_name.eq_ignore_ascii_case(name)).count()
}

fn wait_until(within: Duration, mut f: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    f()
}

// ------------------------------------------------------------------ 시험

/// AC-06: "저장할까요?" 를 띄우는 프로그램은 실제 `WM_CLOSE` 를 받아도 살아 있고 `refused`(dialog_suspected),
/// 나머지 항목은 계속 진행. 되돌리기는 닫힌 프로그램을 다시 실행한다(사용자 인자만).
#[test]
fn ac06_real_dialog_program_survives_refused_and_rest_continue_then_revert_relaunches() {
    let dir = common::fresh_dir("modes-real-ac06");
    let mut d = Fixture::spawn(&dir, "dialog", 1);
    let mut o = Fixture::spawn(&dir, "obey", 2);
    let pids = [d.pid(), o.pid()];
    let home = common::test_home("modes-real-ac06-db");
    let e = engine(&home, &pids);
    let id = e
        .save_preset(&preset("실제", vec![close_item(&d, RestorePolicy::None, 3000), close_item(&o, RestorePolicy::Relaunch, 8000)]))
        .unwrap();
    let p = e.preview(id).unwrap();
    assert_targets_are_fixtures(&p, &pids);
    assert_eq!(p.plan.close_count(), 2);

    let out = e.apply(id, &Requester::user(), Some(&p.token)).unwrap();
    let st = statuses(&home, out.run_id);
    assert_eq!(st[0], (1, "refused".into(), Some("dialog_suspected".into())), "{st:?}");
    assert_eq!(st[1], (2, "done".into(), None), "{st:?}");
    assert!(d.alive(), "AC-06: 확인 창을 띄운 프로그램은 살아 있다 — 강제 종료 없음");
    assert!(o.wait_exit(Duration::from_secs(3)), "순순히 닫히는 프로그램은 닫혔다");
    assert_eq!(out.summary.needs_attention, vec![d.name.clone()], "막대 '직접 확인'");
    assert_eq!(out.state, RunState::Active);

    let r = e.revert(out.run_id, &Requester::user()).unwrap();
    assert_eq!(r.state, RunState::Reverted);
    assert!(wait_until(Duration::from_secs(10), || WinOs::new().running_with_path(&o.path())), "다시 실행됨");
    assert_eq!(count_running(&o.name), 1);
    assert!(d.alive());
    let again = e.revert(out.run_id, &Requester::user()).unwrap();
    assert!(again.already);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(count_running(&o.name), 1, "두 번째 되돌리기는 다시 실행하지 않는다");
    d.stop();
    o.stop();
    assert!(!d.alive());
}

#[test]
fn real_ignoring_program_times_out_and_windowless_process_is_refused() {
    let dir = common::fresh_dir("modes-real-refuse");
    let mut i = Fixture::spawn(&dir, "ignore", 1);
    let mut n = Fixture::spawn(&dir, "nowindow", 2);
    let pids = [i.pid(), n.pid()];
    let home = common::test_home("modes-real-refuse-db");
    let e = engine(&home, &pids);
    let id = e
        .save_preset(&preset("거부", vec![close_item(&i, RestorePolicy::None, 1500), close_item(&n, RestorePolicy::None, 1500)]))
        .unwrap();
    let p = e.preview(id).unwrap();
    assert_targets_are_fixtures(&p, &pids);
    let started = Instant::now();
    let out = e.apply(id, &Requester::user(), Some(&p.token)).unwrap();
    let st = statuses(&home, out.run_id);
    assert_eq!(st[0], (1, "refused".into(), Some("timeout".into())), "{st:?}");
    assert_eq!(st[1], (2, "refused".into(), Some("no_window".into())), "{st:?}");
    assert!(started.elapsed() < Duration::from_secs(10), "제한 시간에서 멈춘다");
    assert!(i.alive() && n.alive(), "둘 다 살아 있다 — 강제 종료 없음");
    i.stop();
    n.stop();
}

/// R-048 (F-18.11~F-18.13): 진짜 창 목록으로 — 기준 저장 뒤 켠 시험 창만 닫을 수 있다고 나오고, 고른 것만 닫힌다. 체크를 끈 앱·기준
/// 앱·창 없는 앱은 살아 있고, "저장할까요?" 를 띄운 앱은 강제 종료 없이 남는다. 이 판정자는 회의 여부를 모르므로 ① 은 건너뛴다
/// (= 다른 프로세스의 작업 집합을 건드리지 않는다). 되돌리기는 하지 않는다: 이 길은 실행 인자 없이 다시 여는데, 시험 프로그램을 인자
/// 없이 열면 시험 전체가 돈다 — 가짜 세계 시험(`optimize_baseline.rs`)과 ② 의 실동작 시험이 본다.
#[test]
fn real_baseline_run_closes_only_the_picked_new_windows() {
    let home = common::test_home("modes-real-baseline");
    let dir = common::fresh_dir("modes-real-baseline-fx");
    let mut base = Fixture::spawn(&dir, "obey", 1);
    let e = engine(&home, &[base.pid()]);
    e.optimize_baseline_save(&Requester::user(), false).unwrap();
    drop(e); // 다시 시작한 것과 같다 — 기준은 남는다

    let mut picked = Fixture::spawn(&dir, "obey", 2);
    let mut unchecked = Fixture::spawn(&dir, "obey", 3);
    let mut dialog = Fixture::spawn(&dir, "dialog", 4);
    let mut hidden = Fixture::spawn(&dir, "nowindow", 5);
    let windowed = WinOs::new().windowed_pids().unwrap();
    for f in [&base, &picked, &unchecked, &dialog] {
        assert!(windowed.contains(&f.pid()), "보이는 시험 창: {}", f.name);
    }
    assert!(!windowed.contains(&hidden.pid()) && !windowed.contains(&std::process::id()));

    let e = engine(&home, &[base.pid(), picked.pid(), unchecked.pid(), dialog.pid(), hidden.pid()])
        .with_optimize_settle(Duration::ZERO);
    let p = e.optimize_preview_baseline().unwrap();
    let offered: BTreeSet<&str> = p.lines.iter().map(|l| l.exe_name.as_str()).collect();
    assert_eq!(offered, BTreeSet::from([picked.name.as_str(), unchecked.name.as_str(), dialog.name.as_str()]), "이중 확인: 시험 창뿐");
    assert_eq!(p.skipped.no_window, 1);

    let r = e.optimize_apply_baseline(&Requester::user(), p.token.as_deref(), &[picked.name.clone(), dialog.name.clone()]).unwrap();
    assert!(picked.wait_exit(Duration::from_secs(5)), "고른 창은 닫힌다");
    assert!(base.alive() && unchecked.alive() && hidden.alive(), "기준 앱·체크를 끈 앱·창 없는 앱은 그대로");
    assert!(dialog.alive(), "저장 확인을 띄운 앱은 강제로 닫지 않는다");
    assert_eq!((r.close.summary.success, r.close.summary.refused), (1, 1));
    assert_eq!(r.close.summary.needs_attention, [dialog.name.clone()]);
    assert_eq!(r.trim, pcdeck_core::modes::optimize::TrimPart::Skipped(pcdeck_core::modes::optimize::TrimSkip::Meeting));
}

#[test]
fn real_throttle_sets_idle_plus_ecoqos_and_revert_restores_exact_prior_values() {
    let dir = common::fresh_dir("modes-real-throttle");
    let t = Fixture::spawn(&dir, "obey", 1);
    let pids = [t.pid()];
    let inst = instance_of(t.pid());
    let before = throttle::read(&inst).unwrap();
    let home = common::test_home("modes-real-throttle-db");
    let e = engine(&home, &pids);
    let mut it = close_item(&t, RestorePolicy::None, 8000);
    it.item_type = ItemType::ThrottleApp;
    it.custom_args = None;
    let id = e.save_preset(&preset("효율", vec![it])).unwrap();
    let p = e.preview(id).unwrap();
    assert_targets_are_fixtures(&p, &pids);
    let out = e.apply(id, &Requester::user(), Some(&p.token)).unwrap();
    assert_eq!(statuses(&home, out.run_id)[0].1, "done");
    let now = throttle::read(&inst).unwrap();
    assert_eq!((now.priority, now.eco_control, now.eco_state), (IDLE_PRIORITY_CLASS, 1, 1), "F-02.7 효율 모드");
    e.revert(out.run_id, &Requester::user()).unwrap();
    assert_eq!(throttle::read(&inst).unwrap(), before, "이전 값 그대로 복원");
}

/// 권한 높은 프로세스: 열기부터 막혀 아무것도 바꾸지 못하고 거부 이유가 나온다(읽기 시도만 — 변경 호출 없음).
#[test]
fn elevated_process_cannot_be_opened_for_throttle_and_is_classified_refused() {
    let procs = WinOs::new().processes().unwrap();
    let Some(svc) = procs.iter().find(|p| p.exe_name.eq_ignore_ascii_case("services.exe")) else { return };
    assert!(svc.access_denied || svc.created.is_none(), "일반 사용자에게 services.exe 는 읽히지 않는다");
    let err = throttle::read(&Instance { pid: svc.pid, created: 0, path: None }).unwrap_err();
    assert!(matches!(err.reason, "access_denied" | "target_gone"), "{err:?}");
}

// ------------------------------------------------------------------ 실제 프로세스 종료로 하는 중단 시험 (AC-05·AC-08)

#[test]
#[ignore = "중단 시험의 자식 진입점 — 환경 변수가 있을 때만 동작"]
fn crash_child_entry() {
    let Ok(dir) = std::env::var("PCDECK_MODES_CRASH_HOME") else { return };
    let point = match std::env::var("PCDECK_MODES_CRASH_POINT").unwrap().as_str() {
        "before_first" => FaultPoint::BeforeAction(1),
        _ => FaultPoint::AfterActionRecorded(1),
    };
    let pids: Vec<u32> =
        std::env::var("PCDECK_MODES_CRASH_PIDS").unwrap().split(',').map(|s| s.parse().unwrap()).collect();
    let preset_id: i64 = std::env::var("PCDECK_MODES_CRASH_PRESET").unwrap().parse().unwrap();
    let env = MapEnv::default().with("PCDECK_HOME", std::ffi::OsStr::new(&dir));
    let home = DataHome::resolve(RunMode::Test, &env, ProtectedRoots::from_os().unwrap()).unwrap();
    let e = engine(&home, &pids).with_fault_hook(Box::new(move |p| {
        if p == point {
            std::process::exit(77); // 시험 바이너리가 그 경계에서 죽는다(제품 코드에는 이 호출이 없다)
        }
        false
    }));
    let pv = e.preview(preset_id).unwrap();
    if let Err(why) = targets_are_fixtures(&pv, &pids) {
        eprintln!("{why}");
        std::process::exit(98);
    }
    let _ = e.apply(preset_id, &Requester::auto(), None);
    std::process::exit(0);
}

fn crash_scenario(tag: &str, point: &str) -> (DataHome, Vec<Fixture>, i64) {
    let dir = common::fresh_dir(&format!("modes-real-{tag}"));
    let fx: Vec<Fixture> = (1..=3).map(|n| Fixture::spawn(&dir, "obey", n)).collect();
    let pids: Vec<u32> = fx.iter().map(Fixture::pid).collect();
    let home = common::test_home(&format!("modes-real-{tag}-db"));
    let id = {
        let e = engine(&home, &pids);
        e.save_preset(&preset("셋", fx.iter().map(|f| close_item(f, RestorePolicy::Relaunch, 8000)).collect())).unwrap()
    };
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["crash_child_entry", "--exact", "--ignored", "--test-threads=1", "-q"])
        .env("PCDECK_MODES_CRASH_HOME", home.root())
        .env("PCDECK_MODES_CRASH_POINT", point)
        .env("PCDECK_MODES_CRASH_PIDS", pids.iter().map(u32::to_string).collect::<Vec<_>>().join(","))
        .env("PCDECK_MODES_CRASH_PRESET", id.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(77), "자식이 그 경계에서 죽어야 함(98 = 대상 이중 확인 실패)");
    (home, fx, id)
}

#[test]
fn ac05_real_process_exit_before_first_action_then_restart_recovers() {
    let (home, mut fx, _id) = crash_scenario("ac05", "before_first");
    {
        let c = Connection::open(home.db_path()).unwrap();
        let (runs, state): (i64, String) =
            c.query_row("SELECT count(*), max(state) FROM mode_runs", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        let pending: i64 =
            c.query_row("SELECT count(*) FROM mode_run_actions WHERE status='pending'", [], |r| r.get(0)).unwrap();
        assert_eq!((runs, state.as_str(), pending), (1, "applying", 3), "AC-05: 재시작 후 실행 1 + pending 3");
    }
    assert!(fx.iter_mut().all(Fixture::alive), "첫 동작 전이라 아무것도 닫히지 않음");
    let pids: Vec<u32> = fx.iter().map(Fixture::pid).collect();
    let e = engine(&home, &pids);
    let items = e.recover().unwrap();
    assert_eq!((items.len(), items[0].interrupted_count), (1, 3));
    let r = e.revert(items[0].run_id, &Requester::user()).unwrap();
    assert_eq!(r.state, RunState::Reverted);
    for f in &fx {
        assert_eq!(count_running(&f.name), 1, "다시 실행하지 않음(닫힌 적 없음)");
    }
    for f in &mut fx {
        f.stop();
    }
}

#[test]
fn ac08_real_process_exit_mid_applying_then_restart_reverts_with_recovered_at() {
    let (home, mut fx, _id) = crash_scenario("ac08", "after_first");
    assert!(fx[0].wait_exit(Duration::from_secs(3)), "첫 프로그램은 닫힌 뒤 죽었다");
    assert!(fx[1].alive() && fx[2].alive());
    let pids: Vec<u32> = fx.iter().map(Fixture::pid).collect();
    let e = engine(&home, &pids);
    let items = e.recover().unwrap();
    assert_eq!((items[0].found_state, items[0].done_count, items[0].interrupted_count), (RunState::Applying, 1, 2));
    let r = e.revert(items[0].run_id, &Requester::user()).unwrap();
    assert_eq!(r.state, RunState::Reverted);
    let first_path = fx[0].path();
    assert!(wait_until(Duration::from_secs(10), || WinOs::new().running_with_path(&first_path)), "완료된 동작이 복원됨");
    let rec: Option<i64> = Connection::open(home.db_path())
        .unwrap()
        .query_row("SELECT recovered_at_ms FROM mode_runs WHERE id=?1", [items[0].run_id], |r| r.get(0))
        .unwrap();
    assert!(rec.is_some(), "AC-08 recovered_at_ms");
    for f in &mut fx {
        f.stop();
    }
}

// ------------------------------------------------------------------ 판정 비용 실측 (R2-T2b)

/// 운영 판정자([`ProtectJudge`])로 **실제 판정 재료**(프로세스 트리·WASAPI·카메라 모니터)를 모으고, 결과는 시험
/// 프로그램만 통과시킨다 — 비용은 운영과 같고 대상은 시험 창뿐이다. (시험 프로그램은 터미널의 자손이라 실제 판정은
/// `protected_child` 가 되므로, 실제 판정도 돌리되 통과 여부는 시험 프로그램 번호로 정한다.)
///
/// `reuse = false` 는 R2-T2 의 방식(판정마다 전부 새로 — 기본 세션), `true` 는 운영 세션(카메라만 짧게 다시 씀).
struct RealCostOnlyFixtures {
    inner: ProtectJudge,
    pids: BTreeSet<u32>,
    reuse: bool,
    snapshots: std::sync::atomic::AtomicUsize,
}

struct RealCostSnap {
    inner: Box<dyn JudgeSnapshot>,
    pids: BTreeSet<u32>,
}

impl JudgeSnapshot for RealCostSnap {
    fn judge(&self, t: &ProcInfo, a: ProtectAction) -> JudgeOutcome {
        let _real = self.inner.judge(t, a); // 실제 판정도 돌린다(비용 동일)
        OnlySnap(self.pids.clone()).judge(t, a)
    }
}

struct RealCostSession<'a> {
    owner: &'a RealCostOnlyFixtures,
    inner: Box<dyn JudgeSession + 'a>,
}

impl JudgeSession for RealCostSession<'_> {
    fn snapshot(&mut self, input: &JudgeInput) -> Box<dyn JudgeSnapshot> {
        self.owner.snapshots.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Box::new(RealCostSnap { inner: self.inner.snapshot(input), pids: self.owner.pids.clone() })
    }
}

/// 기본 세션처럼 매번 `snapshot` 을 부르는 내부 세션(= R2-T2 방식).
struct EveryTimeFresh(ProtectJudge);

impl JudgeSession for EveryTimeFresh {
    fn snapshot(&mut self, input: &JudgeInput) -> Box<dyn JudgeSnapshot> {
        self.0.snapshot(input)
    }
}

impl TargetJudge for RealCostOnlyFixtures {
    fn snapshot(&self, input: &JudgeInput) -> Box<dyn JudgeSnapshot> {
        self.snapshots.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Box::new(RealCostSnap { inner: self.inner.snapshot(input), pids: self.pids.clone() })
    }
    fn session(&self) -> Box<dyn JudgeSession + '_> {
        let inner: Box<dyn JudgeSession> =
            if self.reuse { self.inner.session() } else { Box::new(EveryTimeFresh(self.inner)) };
        Box::new(RealCostSession { owner: self, inner })
    }
    fn name_protected(&self, exe_name: &str, _input: &JudgeInput) -> Option<&'static str> {
        (!exe_name.to_lowercase().starts_with(FIXTURE_PREFIX)).then_some("test_not_a_fixture")
    }
}

/// 동작 3개(효율 모드 3 — OS 동작이 짧아 시간 대부분이 판정) 모드 적용 전체 시간을 두 방식으로 잰다. 같은 시험 창,
/// 같은 실제 판정 재료. 방식마다 3번씩 적용·되돌리기를 번갈아 하고 가운데 값을 출력한다.
#[test]
fn real_judge_cost_three_action_apply_fresh_vs_session() {
    let dir = common::fresh_dir("modes-real-cost");
    let fx: Vec<Fixture> = (1..=3).map(|n| Fixture::spawn(&dir, "obey", n)).collect();
    let pids: Vec<u32> = fx.iter().map(Fixture::pid).collect();
    let items: Vec<ItemInput> = fx
        .iter()
        .map(|f| {
            let mut it = close_item(f, RestorePolicy::None, 8000);
            it.item_type = ItemType::ThrottleApp;
            it.custom_args = None;
            it
        })
        .collect();

    let mut results = Vec::new();
    for reuse in [false, true, false, true, false, true] {
        let home = common::test_home("modes-real-cost-db");
        let judge = Arc::new(RealCostOnlyFixtures {
            inner: ProtectJudge,
            pids: pids.iter().copied().collect(),
            reuse,
            snapshots: Default::default(),
        });
        let db = Database::open(&home, "0.2.0-test", pcdeck_core::now_ms()).unwrap();
        let e = Engine::new(db, Arc::new(WinOs::new()), judge.clone());
        let id = e.save_preset(&preset("비용", items.clone())).unwrap();
        let p = e.preview(id).unwrap();
        assert_targets_are_fixtures(&p, &pids);
        let before = judge.snapshots.load(std::sync::atomic::Ordering::SeqCst);
        let started = Instant::now();
        let out = e.apply(id, &Requester::user(), Some(&p.token)).unwrap();
        let took = started.elapsed();
        let snaps = judge.snapshots.load(std::sync::atomic::Ordering::SeqCst) - before;
        let st = statuses(&home, out.run_id);
        assert!(st.iter().all(|(_, s, _)| s == "done"), "{st:?}");
        assert_eq!(snaps, 4, "계획 1 + 실행 직전 3 — 재판정 횟수는 방식과 무관하게 같다(I7)");
        e.revert(out.run_id, &Requester::user()).unwrap();
        results.push((reuse, took));
    }
    let median = |reuse: bool| {
        let mut v: Vec<Duration> = results.iter().filter(|(r, _)| *r == reuse).map(|(_, d)| *d).collect();
        v.sort();
        v[v.len() / 2]
    };
    let (fresh, session) = (median(false), median(true));
    println!(
        "R2-T2b judge cost: apply(3 throttle) fresh-every-time = {} ms, run session (camera reuse) = {} ms; all = {:?}",
        fresh.as_millis(),
        session.as_millis(),
        results.iter().map(|(r, d)| (if *r { "session" } else { "fresh" }, d.as_millis())).collect::<Vec<_>>()
    );
    assert!(session < Duration::from_secs(30) && fresh < Duration::from_secs(30));
}


/// 운영 세션이 카메라 결과를 다시 쓰는 동안에도 **프로세스 트리는 매번 새로 읽는다**: 첫 판정 뒤에 뜬 프로세스는
/// 첫 스냅샷에는 없고(판정 실패 = 보호) 두 번째 스냅샷에는 있다(다른 근거로 판정됨). 시험 프로그램은 판정만 하고
/// 건드리지 않는다.
#[test]
fn real_session_reuses_camera_but_rereads_the_process_tree() {
    let judge = ProtectJudge;
    let input = JudgeInput::default();
    // 시험 전제: 두 번째 판정이 카메라 재사용 시간 안이어야 "재사용 중에도 트리는 새로" 를 확인한다. 바쁜 PC 에서
    // 전제가 깨지면 다시 해 본다(3번).
    for attempt in 1..=3 {
        // 사본 복사는 병렬 시험 중 몇 초 걸릴 수 있어 판정 전에 끝낸다. 판정 사이에는 같은 사본을 한 번 더 실행만
        // 한다 — 그 두 번째 인스턴스가 "첫 판정 뒤에 뜬 프로세스" 다. `f` 가 끝날 때 쓰는 정지 파일로 둘 다 끝난다.
        let dir = common::fresh_dir("modes-real-session-tree");
        let f = Fixture::spawn(&dir, "nowindow", attempt);
        let mut session = judge.session();
        let session_start = Instant::now();
        let first = session.snapshot(&input);
        let first_took = session_start.elapsed();

        let mut late = Command::new(&f.exe)
            .args(FIXTURE_ARGS.split(' '))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let late_pid = late.id();
        let mut info = None;
        let seen = wait_until(Duration::from_secs(5), || {
            info = WinOs::new().processes().unwrap().into_iter().find(|p| p.pid == late_pid && p.created.is_some());
            info.is_some()
        });

        let in_window = session_start.elapsed() < CAMERA_REUSE_MAX;
        let t = Instant::now();
        let second = session.snapshot(&input);
        let second_took = t.elapsed();
        let verdicts = info.as_ref().map(|i| (first.judge(i, ProtectAction::Close), second.judge(i, ProtectAction::Close)));

        // 늦게 띄운 인스턴스도 정지 파일을 보면 스스로 끝난다 — 여기서 정지 파일을 놓고 끝나기를 기다린다
        drop(f);
        let deadline = Instant::now() + Duration::from_secs(10);
        while late.try_wait().unwrap().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }

        assert!(seen, "늦게 띄운 시험 프로그램이 보여야 함");
        if !in_window {
            println!("R2-T2b session: attempt {attempt} 전제 깨짐(재사용 시간 넘김) — 다시");
            continue;
        }
        let (first_verdict, again) = verdicts.unwrap();
        assert_eq!(
            first_verdict,
            JudgeOutcome::Protected("protected_judgement_failed"),
            "첫 스냅샷 뒤에 뜬 프로세스는 첫 스냅샷에 없다 → 보호"
        );
        assert_ne!(
            again,
            JudgeOutcome::Protected("protected_judgement_failed"),
            "두 번째 스냅샷은 트리를 새로 읽어 그 프로세스를 안다(카메라 판정도 성공한 결과를 다시 씀 — 실패였다면 여기서 보호 실패)"
        );
        println!(
            "R2-T2b session: first snapshot {} ms, second (camera reused) {} ms, second verdict {again:?}",
            first_took.as_millis(),
            second_took.as_millis()
        );
        return;
    }
    panic!("3번 모두 재사용 시간 안에 두 번째 판정을 하지 못함 — PC 가 너무 바쁨");
}
