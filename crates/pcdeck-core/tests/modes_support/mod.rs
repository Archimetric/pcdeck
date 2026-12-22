//! 모드 엔진 시험 도우미 — 가짜 Windows 세계([`World`])와 주입 판정자([`FakeJudge`]).
//!
//! 가짜 세계는 프로세스·창 동작·효율 모드·전원 구성표·절전 방지·동기화 앱을 메모리에서 흉내 낸다. 모든 상태
//! 변경은 `calls` 에 남는다. **강제 종료 함수는 가짜에도 없다** — 닫기는 프로그램의 반응(`CloseBehavior`)대로만.
//!
//! 동작 함수는 운영과 같은 서명(증서가 묶인 `ClearedInstance`)만 구현한다 — 대상은 `instance_for` 로만 꺼낸다(R2c-T2).
//! 일괄 최적화 ① 용: 프로세스마다 작업 집합(`ws`)·소유자(`other_user`·`owner_unknown`)·줄이기 거부(`trim_denied`),
//! 세계의 앞 창 목록(`front`, `None` = 앞 창 판정 실패).
//! 기준 상태(R-048) 용: 보이는 창이 있는 프로세스 = 닫기 반응이 창을 전제하는 것, `windows_unknown` = 창 목록을 읽지 못함.

#![allow(dead_code)]

use pcdeck_core::modes::clearance::ClearedInstance;
use pcdeck_core::modes::judge::{JudgeInput, JudgeOutcome, JudgeSnapshot, TargetJudge};
use pcdeck_core::modes::os::{ActFail, Instance, ModeOs, ProcInfo, ThrottleState};
use pcdeck_core::modes::types::reason;
use pcdeck_core::protect::{ProtectAction, ProtectionSummary};
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseBehavior {
    /// `WM_CLOSE` 를 받으면 끝난다
    Obey,
    /// "저장할까요?" 창을 띄우고 기다린다
    Dialog,
    /// 무시한다
    Ignore,
    /// 창이 없다
    NoWindow,
    /// 관리자 프로세스(UIPI 로 막힘)
    Elevated,
    /// 창 없는 같은 이름의 보조 프로세스 — 같은 이름에 창 있는 인스턴스가 있으면 닫기는 성공하지만 이것은 남는다
    /// (실제 `close` 는 창 있는 인스턴스만 끝나기를 기다린다). 모두 이것뿐이면 `no_window`.
    Background,
}

#[derive(Clone, Debug)]
pub struct FakeProc {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub created: u64,
    pub path: String,
    pub commit: i64,
    pub close: CloseBehavior,
    pub throttle: ThrottleState,
    pub throttle_denied: bool,
    /// 작업 집합 바이트(① 이 줄이면 [`TRIMMED_WS`] 가 된다)
    pub ws: i64,
    /// 다른 사용자 소유(① 대상 아님)
    pub other_user: bool,
    /// 소유자 확인 실패(① 은 "권한" 으로 셈)
    pub owner_unknown: bool,
    /// 줄이기 권한으로 열 수 없음(관리자 프로세스 흉내)
    pub trim_denied: bool,
}

/// ① 뒤 가짜 작업 집합.
pub const TRIMMED_WS: i64 = 4 * 1024 * 1024;

pub const NORMAL: ThrottleState = ThrottleState { priority: 0x20, eco_control: 0, eco_state: 0 };
pub const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
pub const HIGH_PERF: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";

pub struct World {
    pub procs: Mutex<Vec<FakeProc>>,
    pub schemes: Mutex<Vec<String>>,
    pub active: Mutex<String>,
    pub awake: Mutex<BTreeSet<i64>>,
    pub calls: Mutex<Vec<String>>,
    next_pid: AtomicUsize,
    pub self_pid: u32,
    /// 켜면 프로세스 목록 읽기가 실패한다(계획 실패 주입)
    pub fail_processes: AtomicBool,
    /// 앞 창부터 Z 순서의 창 프로세스 번호. `None` = 앞 창 판정 실패
    pub front: Mutex<Option<Vec<u32>>>,
    /// 켜면 창 목록 읽기가 실패한다
    pub windows_unknown: AtomicBool,
}

impl World {
    pub fn new() -> World {
        World {
            procs: Mutex::new(Vec::new()),
            schemes: Mutex::new(vec![BALANCED.into(), HIGH_PERF.into()]),
            active: Mutex::new(BALANCED.into()),
            awake: Mutex::new(BTreeSet::new()),
            calls: Mutex::new(Vec::new()),
            next_pid: AtomicUsize::new(1000),
            self_pid: 999,
            fail_processes: AtomicBool::new(false),
            front: Mutex::new(Some(Vec::new())),
            windows_unknown: AtomicBool::new(false),
        }
    }

    /// 그 프로세스의 값을 바꾼다(① 관련 칸 등).
    pub fn edit(&self, pid: u32, f: impl FnOnce(&mut FakeProc)) {
        if let Some(p) = self.procs.lock().unwrap().iter_mut().find(|p| p.pid == pid) {
            f(p);
        }
    }

    pub fn spawn(&self, name: &str, close: CloseBehavior) -> u32 {
        self.spawn_child(name, close, 1)
    }

    pub fn spawn_child(&self, name: &str, close: CloseBehavior, ppid: u32) -> u32 {
        let pid = self.next_pid.fetch_add(4, Ordering::SeqCst) as u32;
        self.procs.lock().unwrap().push(FakeProc {
            pid,
            ppid,
            name: name.into(),
            created: 130_000_000_000_000_000 + u64::from(pid),
            path: format!("C:\\Apps\\{name}"),
            commit: 100 * 1024 * 1024,
            close,
            throttle: NORMAL,
            throttle_denied: false,
            ws: 300 * 1024 * 1024,
            other_user: false,
            owner_unknown: false,
            trim_denied: false,
        });
        pid
    }

    /// 그 프로세스의 커밋 차지를 바꾼다(계획과 실행 사이에 메모리가 변한 상황).
    pub fn set_commit(&self, pid: u32, commit: i64) {
        if let Some(p) = self.procs.lock().unwrap().iter_mut().find(|p| p.pid == pid) {
            p.commit = commit;
        }
    }

    pub fn proc(&self, pid: u32) -> Option<FakeProc> {
        self.procs.lock().unwrap().iter().find(|p| p.pid == pid).cloned()
    }

    pub fn count(&self, name: &str) -> usize {
        self.procs.lock().unwrap().iter().filter(|p| p.name.eq_ignore_ascii_case(name)).count()
    }

    pub fn by_name(&self, name: &str) -> Vec<FakeProc> {
        self.procs.lock().unwrap().iter().filter(|p| p.name.eq_ignore_ascii_case(name)).cloned().collect()
    }

    pub fn vanish_for_test(&self, pid: u32) {
        // 세계에서 프로세스를 없앤다(사용자가 직접 닫은 상황) — 엔진 경로가 아니다
        self.procs.lock().unwrap().retain(|p| p.pid != pid);
    }

    /// 프로세스(pcdeck)가 죽은 것과 같은 효과: 스레드가 쥐던 절전 방지가 풀린다.
    pub fn core_died(&self) {
        self.awake.lock().unwrap().clear();
    }

    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn log(&self, s: String) {
        self.calls.lock().unwrap().push(s);
    }

    fn find(&self, pid: u32, created: u64) -> Option<FakeProc> {
        self.procs.lock().unwrap().iter().find(|p| p.pid == pid && p.created == created).cloned()
    }

    /// 비교용 세계 상태(번호 무관): 이름별 개수·효율 모드, 전원, 절전 방지.
    pub fn fingerprint(&self) -> String {
        let procs = self.procs.lock().unwrap();
        let mut rows: Vec<String> =
            procs.iter().map(|p| format!("{}:{:x}/{}/{}", p.name, p.throttle.priority, p.throttle.eco_control, p.throttle.eco_state)).collect();
        rows.sort();
        format!("{rows:?} power={} awake={:?}", self.active.lock().unwrap(), self.awake.lock().unwrap())
    }
}

impl ModeOs for World {
    fn self_pid(&self) -> u32 {
        self.self_pid
    }

    fn processes(&self) -> Result<Vec<ProcInfo>, ActFail> {
        if self.fail_processes.load(Ordering::SeqCst) {
            return Err(ActFail::os(31));
        }
        Ok(self
            .procs
            .lock()
            .unwrap()
            .iter()
            .map(|p| ProcInfo {
                pid: p.pid,
                ppid: p.ppid,
                exe_name: p.name.clone(),
                created: (p.close != CloseBehavior::Elevated).then_some(p.created),
                commit_bytes: (p.close != CloseBehavior::Elevated).then_some(p.commit),
                access_denied: p.close == CloseBehavior::Elevated,
            })
            .collect())
    }

    fn exe_path(&self, pid: u32, created: u64) -> Option<String> {
        self.find(pid, created).map(|p| p.path)
    }

    fn memory(&self) -> Option<(i64, i64)> {
        let commit: i64 = self.procs.lock().unwrap().iter().map(|p| p.commit).sum();
        Some((commit, 8 << 30))
    }

    fn is_alive(&self, pid: u32, created: u64) -> bool {
        self.find(pid, created).is_some()
    }

    fn running_with_path(&self, path: &str) -> bool {
        self.procs.lock().unwrap().iter().any(|p| p.path.eq_ignore_ascii_case(path))
    }

    fn close_cleared(&self, targets: &[ClearedInstance], _timeout_ms: u32) -> Result<(), ActFail> {
        let instances = ClearedInstance::instances_for(targets, ProtectAction::Close)?;
        let procs = self.procs.lock().unwrap();
        let live: Vec<FakeProc> = instances
            .iter()
            .filter_map(|i| procs.iter().find(|p| p.pid == i.pid && p.created == i.created).cloned())
            .collect();
        if live.is_empty() {
            return Err(ActFail::new(reason::TARGET_GONE));
        }
        let name = live[0].name.clone();
        if live.iter().all(|p| p.close == CloseBehavior::Background) {
            return Err(ActFail::new(reason::NO_WINDOW));
        }
        for p in &live {
            match p.close {
                CloseBehavior::Elevated => return Err(ActFail { reason: reason::ELEVATED_PROCESS, code: Some(5) }),
                CloseBehavior::NoWindow => return Err(ActFail::new(reason::NO_WINDOW)),
                _ => {}
            }
        }
        drop(procs);
        self.log(format!("wm_close:{name}"));
        let mut procs = self.procs.lock().unwrap();
        for p in &live {
            match p.close {
                CloseBehavior::Dialog => return Err(ActFail::new(reason::DIALOG_SUSPECTED)),
                CloseBehavior::Ignore => return Err(ActFail::new(reason::TIMEOUT)),
                _ => {}
            }
        }
        procs.retain(|p| !live.iter().any(|l| l.pid == p.pid && l.close != CloseBehavior::Background));
        Ok(())
    }

    fn throttle_read(&self, inst: &Instance) -> Result<ThrottleState, ActFail> {
        let p = self.find(inst.pid, inst.created).ok_or(ActFail::new(reason::TARGET_GONE))?;
        if p.throttle_denied {
            return Err(ActFail { reason: reason::ACCESS_DENIED, code: Some(5) });
        }
        Ok(p.throttle)
    }

    fn throttle_apply(&self, target: &ClearedInstance) -> Result<(), ActFail> {
        self.throttle_set(target.instance_for(ProtectAction::Throttle)?, &ThrottleState::EFFICIENT)
    }

    fn throttle_restore(&self, inst: &Instance, prior: &ThrottleState) -> Result<(), ActFail> {
        self.throttle_set(inst, prior)
    }

    fn power_schemes(&self) -> Result<Vec<String>, ActFail> {
        Ok(self.schemes.lock().unwrap().clone())
    }

    fn active_scheme(&self) -> Result<String, ActFail> {
        Ok(self.active.lock().unwrap().clone())
    }

    fn set_scheme(&self, guid: &str) -> Result<(), ActFail> {
        *self.active.lock().unwrap() = guid.to_owned();
        self.log(format!("power:{guid}"));
        Ok(())
    }

    fn keep_awake(&self, run_id: i64, on: bool) -> Result<(), ActFail> {
        let mut a = self.awake.lock().unwrap();
        if on {
            a.insert(run_id);
        } else {
            a.remove(&run_id);
        }
        drop(a);
        self.log(format!("awake:{run_id}:{on}"));
        Ok(())
    }

    fn launch(&self, path: &str, user_args: Option<&str>) -> Result<(), ActFail> {
        let name = path.rsplit('\\').next().unwrap_or(path).to_owned();
        let pid = self.spawn(&name, CloseBehavior::Obey);
        if let Some(p) = self.procs.lock().unwrap().iter_mut().find(|p| p.pid == pid) {
            p.path = path.to_owned();
        }
        self.log(format!("launch:{name}:{}", user_args.unwrap_or("")));
        Ok(())
    }

    fn cloud_stop_cleared(&self, client: &ClearedInstance, _timeout_ms: u32) -> Result<(), ActFail> {
        let client = client.instance_for(ProtectAction::Close)?;
        let p = self.find(client.pid, client.created).ok_or(ActFail::new(reason::TARGET_GONE))?;
        self.procs.lock().unwrap().retain(|x| x.pid != p.pid);
        self.log(format!("cloud_stop:{}", p.name));
        Ok(())
    }

    fn cloud_start(&self, path: &str) -> Result<(), ActFail> {
        let name = path.rsplit('\\').next().unwrap_or(path).to_owned();
        self.spawn(&name, CloseBehavior::Obey);
        self.log(format!("cloud_start:{name}"));
        Ok(())
    }

    fn phys_total(&self) -> Option<i64> {
        Some(16 << 30)
    }

    fn same_user(&self, pid: u32, created: u64) -> Result<bool, ActFail> {
        let p = self.find(pid, created).ok_or(ActFail::new(reason::TARGET_GONE))?;
        if p.owner_unknown {
            return Err(ActFail { reason: reason::ACCESS_DENIED, code: Some(5) });
        }
        Ok(!p.other_user)
    }

    fn front_window_pids(&self) -> Result<Vec<u32>, ActFail> {
        self.front.lock().unwrap().clone().ok_or(ActFail::new(reason::FOREGROUND_WINDOW))
    }

    fn windowed_pids(&self) -> Result<Vec<u32>, ActFail> {
        if self.windows_unknown.load(Ordering::SeqCst) {
            return Err(ActFail::os(31));
        }
        let procs = self.procs.lock().unwrap();
        let has = |p: &&FakeProc| !matches!(p.close, CloseBehavior::NoWindow | CloseBehavior::Background);
        Ok(procs.iter().filter(has).map(|p| p.pid).collect())
    }

    fn working_set(&self, pid: u32, created: u64) -> Result<i64, ActFail> {
        let p = self.find(pid, created).ok_or(ActFail::new(reason::TARGET_GONE))?;
        if p.trim_denied {
            return Err(ActFail { reason: reason::ACCESS_DENIED, code: Some(5) });
        }
        Ok(p.ws)
    }

    fn trim_cleared(&self, target: &ClearedInstance) -> Result<(), ActFail> {
        let inst = target.instance_for(ProtectAction::TrimWorkingSet)?;
        let mut procs = self.procs.lock().unwrap();
        let p = procs
            .iter_mut()
            .find(|p| p.pid == inst.pid && p.created == inst.created)
            .ok_or(ActFail::new(reason::TARGET_GONE))?;
        if p.trim_denied {
            return Err(ActFail { reason: reason::ACCESS_DENIED, code: Some(5) });
        }
        p.ws = TRIMMED_WS;
        let name = p.name.clone();
        drop(procs);
        self.log(format!("trim:{name}"));
        Ok(())
    }
}

impl World {
    fn throttle_set(&self, inst: &Instance, state: &ThrottleState) -> Result<(), ActFail> {
        let mut procs = self.procs.lock().unwrap();
        let p = procs
            .iter_mut()
            .find(|p| p.pid == inst.pid && p.created == inst.created)
            .ok_or(ActFail::new(reason::TARGET_GONE))?;
        if p.throttle_denied {
            return Err(ActFail { reason: reason::ACCESS_DENIED, code: Some(5) });
        }
        p.throttle = *state;
        let name = p.name.clone();
        drop(procs);
        self.log(format!("throttle:{name}:{:x}", state.priority));
        Ok(())
    }
}

/// 주입 판정자: 보호 이름 + 보호 번호(시험 중 바꿀 수 있음). 보호 대상의 자식도 보호(관계 흉내).
/// ① 용: `playback` 번호는 작업 집합 줄이기에서만 보호(03 §3.3.1 "소리를 내는 중"), `meeting` = F-18.10 요약의 회의·녹화
/// 실행 중, `no_summary` = 요약을 모름(판정 실패).
#[derive(Default)]
pub struct FakeJudge {
    pub names: Mutex<Vec<String>>,
    pub pids: Mutex<BTreeSet<u32>>,
    pub playback: Mutex<BTreeSet<u32>>,
    pub meeting: AtomicBool,
    pub no_summary: AtomicBool,
    pub snapshots: AtomicUsize,
}

struct Snap {
    names: Vec<String>,
    pids: BTreeSet<u32>,
    playback: BTreeSet<u32>,
    triggers: Vec<String>,
    summary: Option<ProtectionSummary>,
}

impl JudgeSnapshot for Snap {
    fn summary(&self) -> Option<ProtectionSummary> {
        self.summary.clone()
    }

    fn judge(&self, t: &ProcInfo, action: ProtectAction) -> JudgeOutcome {
        if action == ProtectAction::TrimWorkingSet && self.playback.contains(&t.pid) {
            return JudgeOutcome::Protected("protected_audio_playback");
        }
        if t.created.is_none() {
            return JudgeOutcome::Protected("protected_judgement_failed");
        }
        if self.names.iter().chain(self.triggers.iter()).any(|n| n.eq_ignore_ascii_case(&t.exe_name)) {
            return JudgeOutcome::Protected("protected_builtin_name");
        }
        if self.pids.contains(&t.pid) {
            return JudgeOutcome::Protected("protected_audio_capture");
        }
        if self.pids.contains(&t.ppid) {
            return JudgeOutcome::Protected("protected_child");
        }
        JudgeOutcome::Cleared
    }
}

impl FakeJudge {
    pub fn with_names(names: &[&str]) -> FakeJudge {
        let j = FakeJudge::default();
        *j.names.lock().unwrap() = names.iter().map(|s| s.to_string()).collect();
        j
    }
}

impl TargetJudge for FakeJudge {
    fn snapshot(&self, input: &JudgeInput) -> Box<dyn JudgeSnapshot> {
        self.snapshots.fetch_add(1, Ordering::SeqCst);
        let summary = (!self.no_summary.load(Ordering::SeqCst)).then(|| ProtectionSummary {
            meeting_or_recording_running: self.meeting.load(Ordering::SeqCst),
            ..ProtectionSummary::default()
        });
        Box::new(Snap {
            names: self.names.lock().unwrap().clone(),
            pids: self.pids.lock().unwrap().clone(),
            playback: self.playback.lock().unwrap().clone(),
            triggers: input.trigger_names.clone(),
            summary,
        })
    }

    fn name_protected(&self, exe_name: &str, input: &JudgeInput) -> Option<&'static str> {
        let names = self.names.lock().unwrap();
        if names.iter().chain(input.trigger_names.iter()).any(|n| n.eq_ignore_ascii_case(exe_name)) {
            Some("protected_builtin_name")
        } else {
            None
        }
    }
}
