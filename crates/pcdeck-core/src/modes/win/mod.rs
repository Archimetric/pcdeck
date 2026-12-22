//! [`ModeOs`] 의 Windows 구현. 파일마다 한 기능이고 각 파일 머리말에 공식 문서 대조를 적었다.
//!
//! | 파일 | 기능 | API |
//! |---|---|---|
//! | [`procs`] | 프로세스 목록·번호+생성 시각 확인·경로·생존 | Toolhelp(수집기 재사용), `OpenProcess`, `GetProcessTimes`, `QueryFullProcessImageNameW`, `WaitForSingleObject` |
//! | [`close`] | 정상 종료 요청·대기·확인 창 추정 | `EnumWindows`, `GetWindowThreadProcessId`, `IsWindowVisible`, `GetWindow(GW_OWNER)`, `PostMessageW(WM_CLOSE)`, `DwmGetWindowAttribute(DWMWA_CLOAKED)`(R-048 읽기) |
//! | [`throttle`] | 효율 모드 지정·복원 | `Get/SetProcessInformation(ProcessPowerThrottling)`, `Get/SetPriorityClass` |
//! | [`power`] | 전원 구성표 | `PowerEnumerate`, `PowerGetActiveScheme`, `PowerSetActiveScheme` |
//! | [`awake`] | 절전 방지 | `SetThreadExecutionState` |
//! | [`launch`] | 다시 실행·동기화 앱 | `std::process::Command`(띄우기만), `WaitForSingleObject` |
//! | [`trim`] | 일괄 최적화 ① 작업 집합 줄이기·작업 집합 읽기 (R2c-T2) | 작업 집합 줄이기 호출 1개, `GetProcessMemoryInfo` |
//! | [`owner`] | ① 대상 조건: 같은 사용자·앞 창 (R2c-T2) | `OpenProcessToken`·`GetTokenInformation`·`EqualSid`, `GetForegroundWindow`·`GetWindow` |
//!
//! 이 모듈 어디에도 프로세스를 강제로 끝내는 호출이 없다(`tools/check_forbidden_calls.py` 강제 종료 허용 위치 0곳).
//! 메모리 쪽 금지 호출 중 일괄 최적화 ① 의 호출 1개만 [`trim`] 한 파일에 있다(03 F-00.1 이 정한 허용 위치).
//!
//! 프로세스를 바꾸는 함수(`close::close`·`throttle::write`·`launch::cloud_stop`·`trim::trim`)는 이 모듈 안에서만
//! 보이고(`pub(super)`), [`WinOs`] 의 증서 동작 함수(`close_cleared`·`throttle_apply`·`throttle_restore`·
//! `cloud_stop_cleared`·`trim_cleared`)만 부른다. 증서 없이 프로세스를 바꾸는 trait 함수는 없다(R2c-T2).

pub mod awake;
pub mod close;
pub mod launch;
pub mod power;
pub mod procs;
pub mod throttle;
pub mod owner;
pub mod trim;

use super::clearance::ClearedInstance;
use super::os::{ActFail, Instance, ModeOs, PowerPlan, ProcInfo, ThrottleState};
use crate::protect::ProtectAction;

#[derive(Default)]
pub struct WinOs {
    awake: awake::Awake,
}

impl WinOs {
    pub fn new() -> WinOs {
        WinOs::default()
    }
}

impl ModeOs for WinOs {
    fn self_pid(&self) -> u32 {
        std::process::id()
    }

    fn processes(&self) -> Result<Vec<ProcInfo>, ActFail> {
        procs::processes()
    }

    fn exe_path(&self, pid: u32, created: u64) -> Option<String> {
        procs::exe_path(pid, created)
    }

    fn memory(&self) -> Option<(i64, i64)> {
        crate::collector::memory::read_memory().ok().map(|m| (m.commit_used_bytes, m.avail_phys_bytes))
    }

    fn is_alive(&self, pid: u32, created: u64) -> bool {
        procs::is_alive(pid, created)
    }

    fn running_with_path(&self, path: &str) -> bool {
        procs::running_with_path(path)
    }

    fn close_cleared(&self, targets: &[ClearedInstance], timeout_ms: u32) -> Result<(), ActFail> {
        close::close(&ClearedInstance::instances_for(targets, ProtectAction::Close)?, timeout_ms)
    }

    fn throttle_read(&self, inst: &Instance) -> Result<ThrottleState, ActFail> {
        throttle::read(inst)
    }

    fn throttle_apply(&self, target: &ClearedInstance) -> Result<(), ActFail> {
        throttle::write(target.instance_for(ProtectAction::Throttle)?, &ThrottleState::EFFICIENT)
    }

    fn throttle_restore(&self, inst: &Instance, prior: &ThrottleState) -> Result<(), ActFail> {
        throttle::write(inst, prior)
    }

    fn power_schemes(&self) -> Result<Vec<String>, ActFail> {
        power::schemes()
    }

    fn active_scheme(&self) -> Result<String, ActFail> {
        power::active()
    }

    fn power_plans(&self) -> Result<Vec<PowerPlan>, ActFail> {
        let active = power::active().ok();
        Ok(power::schemes()?
            .into_iter()
            .map(|guid| PowerPlan {
                active: active.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(&guid)),
                name: power::friendly_name(&guid),
                guid,
            })
            .collect())
    }

    fn set_scheme(&self, guid: &str) -> Result<(), ActFail> {
        power::set(guid)
    }

    fn keep_awake(&self, run_id: i64, on: bool) -> Result<(), ActFail> {
        if on {
            self.awake.acquire(run_id)
        } else {
            self.awake.release(run_id);
            Ok(())
        }
    }

    fn launch(&self, path: &str, user_args: Option<&str>) -> Result<(), ActFail> {
        launch::launch(path, user_args)
    }

    fn cloud_stop_cleared(&self, client: &ClearedInstance, timeout_ms: u32) -> Result<(), ActFail> {
        launch::cloud_stop(client.instance_for(ProtectAction::Close)?, timeout_ms)
    }

    fn cloud_start(&self, path: &str) -> Result<(), ActFail> {
        launch::cloud_start(path)
    }

    fn phys_total(&self) -> Option<i64> {
        crate::collector::memory::read_memory().ok().map(|m| m.total_phys_bytes)
    }

    fn same_user(&self, pid: u32, created: u64) -> Result<bool, ActFail> {
        owner::same_user(pid, created)
    }

    fn front_window_pids(&self) -> Result<Vec<u32>, ActFail> {
        owner::front_window_pids()
    }

    fn working_set(&self, pid: u32, created: u64) -> Result<i64, ActFail> {
        trim::working_set(pid, created)
    }

    fn windowed_pids(&self) -> Result<Vec<u32>, ActFail> {
        close::windowed_pids()
    }

    fn trim_cleared(&self, target: &ClearedInstance) -> Result<(), ActFail> {
        trim::trim(target.instance_for(ProtectAction::TrimWorkingSet)?)
    }
}
