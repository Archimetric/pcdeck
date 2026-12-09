//! 예약 작업의 Windows 접근 경계(trait) — 실제 뒷단([`super::backend_win::WinTasksBackend`] — `ITaskService` 전용 MTA 작업 스레드)과 가짜 뒷단
//! (시험 빌드 전용 `backend_fake`).
//!
//! **바꾸는 함수는 넷**: [`TasksBackend::run`](`IRegisteredTask::Run` 만 — D-5), [`TasksBackend::stop`], [`TasksBackend::set_enabled`],
//! [`TasksBackend::delete`], 그리고 되돌리기의 [`TasksBackend::register_checked`]. 모두 인자는 열거가 돌려준 작업 경로(밖에서 받은 경로가 아니다 —
//! 서비스가 직전 목록의 불투명 ID 로만 찾는다, 불변식 3). 관리자 권한을 요청하는 길은 trait 에 없다(불변식 1 — 등록은 빈 사용자·빈 암호뿐).
//!
//! 오류는 HRESULT(u32)만 — 경로·메시지 원문 없음.

pub use crate::tools::startup::backend::BackendError;
use super::model::{RawTask, TaskDef};

/// 열거 결과.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Enumerated {
    pub tasks: Vec<RawTask>,
    /// 상한(작업 수·폴더 깊이)에 걸려 일부만 읽었다
    pub truncated: bool,
    /// 열지 못한 폴더 수(권한 등 — 그 폴더의 작업은 목록에 없다)
    pub folders_failed: usize,
}

/// [중지] 결과(#2e — `S_FALSE` 를 성공으로 오인하지 않는다, L-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopOutcome {
    /// `S_OK` — 이 사용자가 멈출 수 있는 인스턴스를 모두 멈춤
    Stopped,
    /// `S_FALSE` — 이 사용자는 인스턴스를 멈출 수 없다
    NotPermitted,
}

/// 되돌리기 등록 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisterOutcome {
    /// 같은 바이트를 Windows 가 다시 해석한 정의가 검사한 정의와 같아 등록했다
    Registered,
    /// 등록 직전 다시 해석한 정의가 검사한 정의와 달라 등록하지 않았다(변경 0)
    DefinitionChanged,
}

/// 예약 작업 뒷단.
pub trait TasksBackend {
    /// 루트부터 폴더를 재귀로 열거(`GetFolders(0)`·`GetTasks(TASK_ENUM_HIDDEN)` — 숨김 작업 포함, L-6). 연결 자체가 실패하면 `Err`.
    fn enumerate(&self) -> Result<Enumerated, BackendError>;

    /// 작업 하나를 다시 읽는다(`GetTask(경로)`). 없으면 `Ok(None)`.
    fn task(&self, path: &str) -> Result<Option<RawTask>, BackendError>;

    /// `IRegisteredTask::Run(VT_EMPTY)` — 비활성이면 `Err(SCHED_E_TASK_DISABLED)`(D-5). `RunEx` 는 쓰지 않는다.
    fn run(&self, path: &str) -> Result<(), BackendError>;

    /// `IRegisteredTask::Stop(0)` — `S_FALSE` 는 [`StopOutcome::NotPermitted`].
    fn stop(&self, path: &str) -> Result<StopOutcome, BackendError>;

    /// `put_Enabled(VARIANT_TRUE(-1) / VARIANT_FALSE(0))` — 그 밖 값은 쓰지 않는다(L-2).
    fn set_enabled(&self, path: &str, enabled: bool) -> Result<(), BackendError>;

    /// `get_Xml` — 등록 정보 XML 원문(보관 파일에 그대로 쓴다).
    fn xml(&self, path: &str) -> Result<String, BackendError>;

    /// M-3 ⓓ: `RegisterTask(같은 경로, xml, TASK_VALIDATE_ONLY, 빈 사용자, 빈 암호, logon)` — 등록하지 않고 검증만(#3b — 단독 플래그).
    fn validate_only(&self, path: &str, xml: &str, logon: i32) -> Result<(), BackendError>;

    /// 루트 폴더에서 `DeleteTask(경로, 0)`.
    fn delete(&self, path: &str) -> Result<(), BackendError>;

    /// `NewTask(0)` + `put_XmlText(xml)` — Windows 가 해석한 정의(제품은 XML 을 직접 해석하지 않는다, L-7). 등록하지 않는다.
    fn parse_definition(&self, xml: &str) -> Result<TaskDef, BackendError>;

    /// 되돌리기 등록: 같은 `xml` 을 다시 `put_XmlText` 로 해석해 `expected` 와 같을 때만 `RegisterTaskDefinition(path, 그 정의, TASK_CREATE,
    /// 빈 사용자, 빈 암호, logon)`. 다르면 등록하지 않고 [`RegisterOutcome::DefinitionChanged`].
    fn register_checked(&self, path: &str, xml: &str, logon: i32, expected: &TaskDef) -> Result<RegisterOutcome, BackendError>;

    /// SID 문자열이 지금 사용자 SID 와 같은가(`ConvertStringSidToSidW` → `EqualSid(토큰 사용자)`). 변환 실패 `None`.
    fn sid_matches_me(&self, sid: &str) -> Option<bool>;

    /// 지금 사용자 이름 형식들(`GetUserNameExW(NameSamCompatible)` + 로컬 계정이면 이름만 — 네트워크 없음, M-2 ①).
    fn my_names(&self) -> Vec<String>;

    /// 환경 변수 펼치기(`ExpandEnvironmentStringsW`). 실패면 `None`.
    fn expand(&self, text: &str) -> Option<String>;

    /// pcdeck 자신의 실행 파일 경로(보호 판정).
    fn self_exe(&self) -> Option<String>;

    /// `target_ref` 가림에 쓰는 사용자 이름 조각들(F-24.18 — 로컬 값만).
    fn user_terms(&self) -> Vec<String>;

    /// 짧은 이름(8.3)이 든 경로를 긴 이름으로(R12-T8 · 구현 검토 R12I-M3 — `GetLongPathNameW`). 실제 뒷단은 **고정 드라이브 경로만** 묻고
    /// 그 밖(네트워크·이동식·드라이브 문자 없음)은 `None`(M-9 — 네트워크 시도 0). `None` → 보호.
    fn long_path(&self, path: &str) -> Option<String>;
}
