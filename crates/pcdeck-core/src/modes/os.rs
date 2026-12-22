//! 엔진이 Windows 에 바라는 것 — [`ModeOs`] 한 trait 로 모았다. 운영 구현은 [`super::win::WinOs`],
//! 시험은 가짜 세계(`tests/modes_*.rs`)를 넣는다.
//!
//! 약속 (모든 구현):
//! - **강제 종료 없음**(F-00.16·I5·I8). 닫기는 정상 종료 요청뿐이고 시간이 넘으면 `Err(timeout)` 로 끝난다.
//! - 프로세스는 번호 + 생성 시각([`Instance`])으로 가리킨다. 번호가 같아도 생성 시각이 다르면 다른 프로세스다
//!   (번호 재사용 오판 방지 — U-41). 생성 시각을 확인하지 못하면 동작하지 않는다.
//! - 실패는 [`ActFail`] 의 이유 코드(`types::reason`)로 돌려준다. 메시지에 경로·이름을 넣지 않는다.
//!
//! # 증서가 있어야 하는 동작 (R2c-T1·T2)
//!
//! 프로세스를 바꾸는 동작 함수 [`ModeOs::close_cleared`]·[`ModeOs::throttle_apply`]·[`ModeOs::cloud_stop_cleared`]·
//! [`ModeOs::trim_cleared`] 는 실행 직전 판정의 증서가 묶인 [`ClearedInstance`] 만 받는다. 엔진은 이것만 부른다.
//! 구현은 대상을 [`ClearedInstance::instance_for`] 로만 꺼낸다(증서의 동작 종류가 다르면 `PROTECTED_TARGET`).
//! 증서 없이 프로세스를 바꾸는 trait 함수는 없다 — R2c-T1 이 남긴 원시 접점(닫기·효율 모드 쓰기·동기화 앱 끄기의
//! 증서 없는 판)은 R2c-T2 에서 trait 에서 뺐다. 가짜 세계(시험)도 같은 서명을 구현한다.
//! - 되돌리기의 효율 모드 복원 [`ModeOs::throttle_restore`] 는 증서가 없다(기록된 이전 상태로 되돌리는 것 — 실행 때
//!   판정과 무관하게 되돌릴 수 있어야 한다, I3. R2c-T1 CTO 수용).
//!
//! # 일괄 최적화 ① 이 읽는 것 (R2c-T2, F-18.3)
//!
//! [`ModeOs::same_user`]·[`ModeOs::front_window_pids`]·[`ModeOs::working_set`] 은 읽기만 한다. 기본 구현은
//! `not_supported` 오류다 — ① 의 대상 고르기는 읽지 못한 것을 **대상에서 빼는 쪽**(fail-closed)으로 다룬다. 그래서 이
//! 함수들을 구현하지 않은 가짜 OS 에서 ① 은 아무것도 줄이지 않는다.

use super::clearance::ClearedInstance;
use super::types::reason;

/// 계획에 쓰는 프로세스 한 개.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcInfo {
    pub pid: u32,
    pub ppid: u32,
    /// 실행 파일 이름(경로 아님)
    pub exe_name: String,
    /// 생성 시각(FILETIME 100ns). 읽지 못하면 `None` — 이런 프로세스는 동작 대상이 되지 않는다.
    pub created: Option<u64>,
    /// 커밋 차지(`PrivateUsage`). 읽지 못하면 `None`.
    pub commit_bytes: Option<i64>,
    /// `OpenProcess` 가 접근 거부로 실패했다(관리자·다른 사용자 프로세스).
    pub access_denied: bool,
}

/// 동작 대상 프로세스 (번호 + 생성 시각 + 아는 경우 실행 파일 경로).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    pub pid: u32,
    pub created: u64,
    pub path: Option<String>,
}

/// 효율 모드 상태 — 우선순위 클래스 + `PROCESS_POWER_THROTTLING_STATE` 의 두 마스크.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThrottleState {
    /// `GetPriorityClass` 값 (예: 0x20 NORMAL, 0x40 IDLE)
    pub priority: u32,
    pub eco_control: u32,
    pub eco_state: u32,
}

/// `PROCESS_POWER_THROTTLING_EXECUTION_SPEED` (공식 문서: SetProcessInformation 예제 "EcoQoS").
pub const POWER_THROTTLING_EXECUTION_SPEED: u32 = 1;
/// `IDLE_PRIORITY_CLASS` — 작업 관리자 "효율 모드" 와 같은 낮은 우선순위.
pub const IDLE_PRIORITY_CLASS: u32 = 0x40;

impl ThrottleState {
    /// `throttle_app` 이 지정하는 상태: 낮은 우선순위 + EcoQoS (F-02.7).
    pub const EFFICIENT: ThrottleState = ThrottleState {
        priority: IDLE_PRIORITY_CLASS,
        eco_control: POWER_THROTTLING_EXECUTION_SPEED,
        eco_state: POWER_THROTTLING_EXECUTION_SPEED,
    };
}

/// 전원 계획 한 개 (편집 화면 선택칸 — `modes.power_plans`, R2-T3c).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PowerPlan {
    /// 소문자 GUID 문자열(`power_schemes` 와 같은 모양)
    pub guid: String,
    /// 사용자에게 보이는 이름(읽지 못하면 `None` — 화면은 식별자를 보인다)
    pub name: Option<String>,
    /// 지금 활성인 계획인가
    pub active: bool,
}

/// 실패 = 이유 코드 + (있으면) OS 오류 번호.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActFail {
    pub reason: &'static str,
    pub code: Option<i64>,
}

impl ActFail {
    pub const fn new(reason: &'static str) -> ActFail {
        ActFail { reason, code: None }
    }

    pub const fn os(code: i64) -> ActFail {
        ActFail { reason: reason::OS_ERROR, code: Some(code) }
    }
}

/// 엔진이 쓰는 Windows 기능.
pub trait ModeOs: Send + Sync {
    /// pcdeck 자신의 프로세스 번호(F-02.2 — 자신은 어떤 동작의 대상도 아니다).
    fn self_pid(&self) -> u32;

    /// 지금의 프로세스 목록.
    fn processes(&self) -> Result<Vec<ProcInfo>, ActFail>;

    /// 그 프로세스(번호 + 생성 시각)의 실행 파일 전체 경로. 모르면 `None`.
    fn exe_path(&self, pid: u32, created: u64) -> Option<String>;

    /// 지금의 (커밋 차지, 가용 물리 메모리) 바이트 — 수집기와 같은 `GetPerformanceInfo`.
    fn memory(&self) -> Option<(i64, i64)>;

    /// 그 프로세스(번호 + 생성 시각)가 아직 살아 있는가.
    fn is_alive(&self, pid: u32, created: u64) -> bool;

    /// 이 경로의 실행 파일로 도는 프로세스가 있는가(다시 실행 중복 방지).
    fn running_with_path(&self, path: &str) -> bool;

    /// 동작 함수: 닫기 증서가 묶인 대상에 정상 종료 요청(`WM_CLOSE`)을 보내고 `timeout_ms` 동안 기다린다. 창 있는
    /// 인스턴스가 모두 끝나면 `Ok`. 대상은 `ClearedInstance::instances_for(targets, ProtectAction::Close)` 로만 꺼낸다.
    /// 실패: `no_window`·`timeout`·`dialog_suspected`·`elevated_process`·`target_gone`·`os_error`·`PROTECTED_TARGET`.
    fn close_cleared(&self, targets: &[ClearedInstance], timeout_ms: u32) -> Result<(), ActFail>;

    /// 효율 모드 상태 읽기. 실패: `access_denied`·`target_gone`·`os_error`.
    fn throttle_read(&self, inst: &Instance) -> Result<ThrottleState, ActFail>;

    /// 동작 함수: 효율 모드 증서가 묶인 대상을 [`ThrottleState::EFFICIENT`] 로 지정한다(F-02.7). 대상은
    /// `target.instance_for(ProtectAction::Throttle)` 로만 꺼낸다.
    fn throttle_apply(&self, target: &ClearedInstance) -> Result<(), ActFail>;

    /// 되돌리기: 기록된 이전 효율 모드 상태로 복원한다(증서 없음 — 모듈 설명).
    fn throttle_restore(&self, inst: &Instance, prior: &ThrottleState) -> Result<(), ActFail>;

    /// 이 PC 의 전원 구성표 식별자 목록(소문자 GUID 문자열).
    fn power_schemes(&self) -> Result<Vec<String>, ActFail>;

    /// 지금 활성인 전원 구성표.
    fn active_scheme(&self) -> Result<String, ActFail>;

    /// 전원 계획 목록(식별자·이름·현재 여부) — 읽기만 한다(관리자 불필요). 기본 구현은 이름 없이
    /// [`ModeOs::power_schemes`] + [`ModeOs::active_scheme`] 로 만든다(활성 계획을 못 읽으면 모두 `active=false`).
    fn power_plans(&self) -> Result<Vec<PowerPlan>, ActFail> {
        let active = self.active_scheme().ok();
        Ok(self
            .power_schemes()?
            .into_iter()
            .map(|guid| PowerPlan {
                active: active.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(&guid)),
                guid,
                name: None,
            })
            .collect())
    }

    /// 전원 구성표 전환(문서화된 `PowerSetActiveScheme` 만 — 오버레이 함수 금지, S-10).
    fn set_scheme(&self, guid: &str) -> Result<(), ActFail>;

    /// 절전 방지를 이 실행(`run_id`)의 이름으로 켜거나 끈다. 켜진 동안 코어 안의 스레드가 상태를 쥔다.
    fn keep_awake(&self, run_id: i64, on: bool) -> Result<(), ActFail>;

    /// 프로그램 다시 실행(경로 + 사용자가 직접 입력한 인자만 — F-02.12).
    fn launch(&self, path: &str, user_args: Option<&str>) -> Result<(), ActFail>;

    /// 동작 함수: 닫기 증서가 묶인 동기화 앱에 정상 종료 요청 후 `timeout_ms` 동안 기다린다(OneDrive = `/shutdown`,
    /// R0 S-4 관측 근거). 동기화 앱 끄기의 보호 판정은 닫기와 같다(`plan::protect_action`) — 대상은
    /// `client.instance_for(ProtectAction::Close)` 로만 꺼낸다.
    fn cloud_stop_cleared(&self, client: &ClearedInstance, timeout_ms: u32) -> Result<(), ActFail>;

    /// 동기화 앱 다시 실행(OneDrive = `/background`, R0 S-4 관측 근거).
    fn cloud_start(&self, path: &str) -> Result<(), ActFail>;

    // ---------------- 일괄 최적화 ① (R2c-T2) ----------------

    /// 물리 메모리 전체 바이트(화면의 "사용 중 메모리" = 전체 − 가용). 모르면 `None`.
    fn phys_total(&self) -> Option<i64> {
        None
    }

    /// 그 프로세스(번호 + 생성 시각)가 pcdeck 과 **같은 사용자** 소유인가(F-18.3 "현재 사용자 소유"). 읽기만 한다.
    /// `Ok(false)` = 다른 사용자(대상 아님), `Err` = 확인 못 함(권한 — ① 은 빼고 "권한" 으로 센다).
    fn same_user(&self, _pid: u32, _created: u64) -> Result<bool, ActFail> {
        Err(ActFail::new(reason::NOT_SUPPORTED))
    }

    /// 앞 창부터 Z 순서로 화면에 보이는 최상위 창들의 프로세스 번호(중복 없이, 앞에서부터 몇 개). 앞 창이 없으면
    /// (`GetForegroundWindow` 가 NULL — 창이 활성을 잃는 순간 등) `Err` — ① 은 판정 실패로 보고 모든 대상을 뺀다.
    /// 첫 번호가 pcdeck 자신(버튼을 누른 창)이면 ① 은 그다음 창을 사용자의 앞 창으로 본다(`optimize::target`).
    fn front_window_pids(&self) -> Result<Vec<u32>, ActFail> {
        Err(ActFail::new(reason::NOT_SUPPORTED))
    }

    /// 그 프로세스의 작업 집합 바이트(`PROCESS_MEMORY_COUNTERS.WorkingSetSize`). **작업 집합 줄이기와 같은 권한**으로
    /// 열어 읽는다 — 줄일 수 없는 대상(관리자 프로세스 등)은 계획 때 `access_denied` 로 드러난다.
    fn working_set(&self, _pid: u32, _created: u64) -> Result<i64, ActFail> {
        Err(ActFail::new(reason::NOT_SUPPORTED))
    }

    /// 화면에 실제로 보이는 최상위 창(소유자 없음 — 닫기 요청을 받을 창)을 가진 프로세스 번호들(R-048, F-18.12). 읽기만 한다.
    /// 기본 구현은 `not_supported` — 기준 상태 미리보기는 읽지 못하면 어떤 프로그램도 닫을 수 있다고 보이지 않는다.
    fn windowed_pids(&self) -> Result<Vec<u32>, ActFail> {
        Err(ActFail::new(reason::NOT_SUPPORTED))
    }

    /// 동작 함수: 작업 집합 줄이기 증서가 묶인 대상의 작업 집합을 가능한 만큼 내보낸다(F-18.3 — 닫지 않음, 대기 목록을
    /// 비우지 않음, 관리자 권한을 요청하지 않음). 대상은 `target.instance_for(ProtectAction::TrimWorkingSet)` 로만
    /// 꺼낸다. 실패: `access_denied`·`target_gone`·`os_error`·`PROTECTED_TARGET`. 기본 구현은 `not_supported`(거부).
    fn trim_cleared(&self, _target: &ClearedInstance) -> Result<(), ActFail> {
        Err(ActFail::new(reason::NOT_SUPPORTED))
    }
}

/// 동기화 앱 정보. **OneDrive 하나만** — 종료·재실행 인자는 공식 문서에 없고 R0 S-4 의 관측 근거만
/// 있다(`/shutdown` 0.6초 종료, `/background` = 로그인 자동 실행 값과 같은 명령). 버전이 바뀌면 깨질 수
/// 있어 `pause_cloud` 는 기본 꺼짐·"실험적" 이다(F-02.9).
pub const CLOUD_CLIENTS: &[CloudClientSpec] =
    &[CloudClientSpec { exe_name: "OneDrive.exe", stop_arg: "/shutdown", start_arg: "/background" }];

#[derive(Clone, Copy, Debug)]
pub struct CloudClientSpec {
    pub exe_name: &'static str,
    pub stop_arg: &'static str,
    pub start_arg: &'static str,
}

pub fn cloud_spec(exe_name: &str) -> Option<&'static CloudClientSpec> {
    CLOUD_CLIENTS.iter().find(|c| c.exe_name.eq_ignore_ascii_case(exe_name))
}

/// 동기화 앱이 멈추기를 기다리는 상한 (S-4 §3-4 "90초 안에 안 꺼지면 강제하지 않고 실패").
pub const CLOUD_STOP_TIMEOUT_MS: u32 = 90_000;
