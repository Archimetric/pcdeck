//! 예약 작업 실제 뒷단 — 작업 스케줄러 2.0 COM(`ITaskService`)을 **전용 작업 스레드(MTA) 하나**에서만 부른다(SPEC-R12 §2 "COM 작업 스레드 —
//! MTA 전용 스레드 하나"). 다른 스레드(대시보드 작업 스레드가 띄운 일 스레드)는 닫힌 일(closure)을 통로로 보내고 결과를 기다린다. COM 객체는 그
//! 스레드 밖으로 나가지 않는다. 연결은 처음 쓸 때 맺고(`CoCreateInstance(TaskScheduler)` + `Connect(빈 인자 넷)` = 이 PC·지금 토큰), 서비스가
//! 끊기면(RPC 오류) 다음 일에서 다시 맺는다.
//!
//! ## 공식 문서 대조 (learn.microsoft.com, 2026-11-30 R12-T2 직접 열람 — evidence 는 회차 보고)
//! - `ITaskService::Connect`: "If the serverName parameter is empty, then this method will execute on the local computer. If the user is not specified,
//!   then the current token is used." · 접근 거부 `E_ACCESS_DENIED`. `NewTask(flags)`: "reserved for future use and must be set to 0".
//! - `ITaskFolder::GetTasks(flags)`: "Pass in TASK_ENUM_HIDDEN to retrieve all tasks in the folder including hidden tasks" — 숨김 작업까지(L-6).
//!   `GetFolders(flags)`: "reserved … must be set to 0". `GetTask(path)` · `DeleteTask(name, flags)` — flags "Not supported"(0).
//! - 컬렉션 `get_Item`: "Collections are 1-based."
//! - `IRegisteredTask::Run`: "If IRegisteredTask::Run is invoked from a disabled task, it will return SCHED_E_TASK_DISABLED" — `RunEx` 는 쓰지 않는다(D-5).
//!   `Stop(0)`: `S_FALSE` "The user cannot successfully stop instances of the task" — windows-rs 의 감싼 함수는 `S_FALSE` 를 성공으로 접어 버리므로
//!   함수표(vtable)를 직접 불러 HRESULT 를 본다(L-2). `put_Enabled`: VARIANT_BOOL "-1 … true … 0 … false", 다른 값도 오류 없이 받음 → -1/0 만.
//! - `RegisterTask`·`RegisterTaskDefinition`: `TASK_VALIDATE_ONLY`(0x1) "verifies the syntax of the XML … but does not register the task. This constant
//!   cannot be combined with the TASK_CREATE …"(그래서 단독 플래그) · `TASK_CREATE`(0x2) · "Only a member of the Administrators group can create a task
//!   with a boot trigger" · userId/password 는 빈 VARIANT(`VT_EMPTY`). 검증만 성공하면 돌려주는 작업 포인터가 없을 수 있어 함수표를 직접 부른다.
//! - `ITaskDefinition::put_XmlText` — Task Scheduler Schema 의 XML → 정의(제품은 XML 을 해석하지 않는다, L-7). `IPrincipal`: `UserId`(GroupId 와 함께
//!   두지 않음)·`GroupId`·`LogonType`("valid only when a user identifier is specified")·`RunLevel`. `IRegistrationInfo::Author`·`URI`.
//!   `ITaskSettings::Hidden`. `IAction::Type`·`IExecAction::Path`·`Arguments`. `ITrigger::Type`.
//! - `ConvertStringSidToSidW`: 결과 SID 는 `LocalFree`. `EqualSid`: 같으면 0 이 아님. `GetUserNameExW(NameSamCompatible)`: "Engineering\JSmith" 꼴,
//!   "If the user account is not in a domain, only NameSamCompatible is supported", 버퍼가 작으면 `ERROR_MORE_DATA` + 필요한 크기.
//!   `LookupAccountNameW` 는 쓰지 않는다(M-2 · M-9 — 도메인 질의 = 네트워크). 컴퓨터 이름은 하드웨어 식별 조회 API 대신 환경 변수
//!   `COMPUTERNAME` 과 대조만 한다(로컬 계정이면 이름만 형식도 인정 — 없으면 인정하지 않음, fail-closed).

use super::backend::{BackendError, Enumerated, RegisterOutcome, StopOutcome, TasksBackend};
use super::model::{Action, Principal, RawTask, TaskDef, TaskState, Trigger, my_name_forms, ole_date_to_unix_ms};
use crate::media::gsmtc::ComMta;
use crate::tools::startup::backend::StartupBackend;
use crate::tools::startup::backend_win::WinStartupBackend;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use windows::Win32::Foundation::{HLOCAL, LocalFree, VARIANT_BOOL};
use windows::Win32::Security::Authentication::Identity::{GetUserNameExW, NameSamCompatible};
use windows::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows::Win32::Security::{EqualSid, PSID};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::TaskScheduler::{
    IExecAction, IRegisteredTask, ITaskDefinition, ITaskFolder, ITaskService, TASK_ACTION_EXEC, TASK_ACTION_TYPE, TASK_CREATE, TASK_ENUM_HIDDEN,
    TASK_LOGON_TYPE, TASK_RUNLEVEL_TYPE, TASK_TRIGGER_TYPE2, TASK_VALIDATE_ONLY, TaskScheduler,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, HSTRING, Interface, PCWSTR, PWSTR};

/// 일 하나를 기다리는 상한(열거·등록) — 화면 응답 제한과 별개(M-10, 넘으면 결과 모름 = [`BackendError::Timeout`]).
pub const CALL_WAIT: Duration = Duration::from_secs(5 * 60);
/// 열거 상한 — 작업 수.
pub const MAX_TASKS: usize = 5_000;
/// 열거 상한 — 폴더 깊이.
pub const MAX_DEPTH: usize = 32;
/// 연결 실패를 나타내는 HRESULT 자리(`SCHED_E_SERVICE_NOT_RUNNING`).
const NOT_CONNECTED: u32 = 0x8004_1315;
/// 일 안 패닉(`E_UNEXPECTED`).
const E_UNEXPECTED: u32 = 0x8000_FFFF;
/// `S_FALSE`.
const S_FALSE: i32 = 1;

type Job = Box<dyn FnOnce(Option<&ITaskService>) -> bool + Send>;

/// 실제 뒷단 — COM 작업 스레드로 가는 통로 하나.
#[derive(Default)]
pub struct WinTasksBackend {
    tx: Mutex<Option<mpsc::Sender<Job>>>,
}

fn hr_of(e: &windows::core::Error) -> u32 {
    e.code().0 as u32
}

fn os(e: windows::core::Error) -> BackendError {
    BackendError::Os(hr_of(&e))
}

/// 서비스가 끊겼다고 볼 오류(RPC 끊김·서버 없음·서비스 안 돎) — 다음 일에서 다시 연결.
fn is_disconnect(hr: u32) -> bool {
    matches!(hr, 0x8001_0108 | 0x8007_06BA | 0x8007_06BF | NOT_CONNECTED)
}

fn connect() -> windows::core::Result<ITaskService> {
    // SAFETY: 작업 스케줄러 COM 클래스를 이 프로세스 안에서 만든다(MTA 스레드 — 스레드 시작 때 초기화).
    let svc: ITaskService = unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)? };
    let empty = VARIANT::default();
    // SAFETY: 빈 VARIANT 넷 = 이 PC·지금 토큰(문서).
    unsafe { svc.Connect(&empty, &empty, &empty, &empty)? };
    Ok(svc)
}

fn spawn_worker() -> Option<mpsc::Sender<Job>> {
    let (tx, rx) = mpsc::channel::<Job>();
    std::thread::Builder::new()
        .name("pcdeck-tasks-com".into())
        .spawn(move || {
            let _com = ComMta::init();
            let mut svc: Option<ITaskService> = None;
            while let Ok(job) = rx.recv() {
                if svc.is_none() {
                    svc = connect().ok();
                }
                if job(svc.as_ref()) {
                    svc = None;
                }
            }
        })
        .ok()?;
    Some(tx)
}

fn bstr_out(f: impl FnOnce(*mut BSTR) -> windows::core::Result<()>) -> String {
    let mut b = BSTR::new();
    match f(&mut b) {
        Ok(()) => b.to_string(),
        Err(_) => String::new(),
    }
}

/// 정의 요약 읽기(Windows 가 해석한 값).
fn read_def(def: &ITaskDefinition) -> windows::core::Result<TaskDef> {
    // SAFETY: 아래 호출은 모두 유효한 COM 객체의 읽기 속성이고 출력 자리는 이 함수의 지역 변수다.
    unsafe {
        let ri = def.RegistrationInfo()?;
        let uri = bstr_out(|p| ri.URI(p));
        let author = bstr_out(|p| ri.Author(p));
        let description = bstr_out(|p| ri.Description(p));
        let pr = def.Principal()?;
        let user_id = bstr_out(|p| pr.UserId(p));
        let group_id = bstr_out(|p| pr.GroupId(p));
        let mut lt = TASK_LOGON_TYPE::default();
        let logon_type = pr.LogonType(&mut lt).ok().map(|()| lt.0);
        let mut rl = TASK_RUNLEVEL_TYPE::default();
        let run_level = pr.RunLevel(&mut rl).ok().map(|()| rl.0);
        let ac = def.Actions()?;
        let mut n = 0i32;
        ac.Count(&mut n)?;
        let mut actions = Vec::new();
        for i in 1..=n.clamp(0, 64) {
            let a = ac.get_Item(i)?;
            let mut ty = TASK_ACTION_TYPE::default();
            a.Type(&mut ty)?;
            if ty == TASK_ACTION_EXEC {
                let e: IExecAction = a.cast()?;
                actions.push(Action::Exec {
                    path: bstr_out(|p| e.Path(p)),
                    arguments: bstr_out(|p| e.Arguments(p)),
                    working_dir: bstr_out(|p| e.WorkingDirectory(p)),
                });
            } else {
                actions.push(Action::Other(ty.0));
            }
        }
        let tc = def.Triggers()?;
        let mut m = 0i32;
        tc.Count(&mut m)?;
        let mut triggers = Vec::new();
        for i in 1..=m.clamp(0, 64) {
            let t = tc.get_Item(i)?;
            let mut ty = TASK_TRIGGER_TYPE2::default();
            t.Type(&mut ty)?;
            let mut en = VARIANT_BOOL::default();
            let enabled = t.Enabled(&mut en).is_ok() && en.as_bool();
            triggers.push(Trigger { kind: ty.0, enabled, start: bstr_out(|p| t.StartBoundary(p)), end: bstr_out(|p| t.EndBoundary(p)) });
        }
        let mut hidden = VARIANT_BOOL::default();
        let hidden = def.Settings().and_then(|s| s.Hidden(&mut hidden)).is_ok() && hidden.as_bool();
        Ok(TaskDef { uri, author, description, principal: Principal { user_id, group_id, logon_type, run_level }, actions, triggers, hidden })
    }
}

fn read_task(t: &IRegisteredTask) -> RawTask {
    // SAFETY: 유효한 IRegisteredTask 의 읽기 속성들.
    unsafe {
        RawTask {
            path: t.Path().map(|b| b.to_string()).unwrap_or_default(),
            name: t.Name().map(|b| b.to_string()).unwrap_or_default(),
            state: t.State().map_or(TaskState::Unknown, |s| TaskState::from_raw(s.0)),
            enabled: t.Enabled().is_ok_and(|b| b.as_bool()),
            last_run_ms: t.LastRunTime().ok().and_then(ole_date_to_unix_ms),
            next_run_ms: t.NextRunTime().ok().and_then(ole_date_to_unix_ms),
            last_result: t.LastTaskResult().ok(),
            def: t.Definition().ok().and_then(|d| read_def(&d).ok()),
        }
    }
}

fn walk(folder: &ITaskFolder, depth: usize, out: &mut Enumerated) {
    if depth > MAX_DEPTH {
        out.truncated = true;
        return;
    }
    // SAFETY: 유효한 폴더의 열거 — 숨김 포함(L-6). 컬렉션은 1부터(문서).
    unsafe {
        match folder.GetTasks(TASK_ENUM_HIDDEN.0) {
            Ok(coll) => {
                let n = coll.Count().unwrap_or(0);
                for i in 1..=n {
                    if out.tasks.len() >= MAX_TASKS {
                        out.truncated = true;
                        return;
                    }
                    if let Ok(t) = coll.get_Item(&VARIANT::from(i)) {
                        out.tasks.push(read_task(&t));
                    }
                }
            }
            Err(_) => out.folders_failed += 1,
        }
        match folder.GetFolders(0) {
            Ok(subs) => {
                let n = subs.Count().unwrap_or(0);
                for i in 1..=n {
                    if let Ok(f) = subs.get_Item(&VARIANT::from(i)) {
                        walk(&f, depth + 1, out);
                    }
                }
            }
            Err(_) => out.folders_failed += 1,
        }
    }
}

fn root(svc: &ITaskService) -> windows::core::Result<ITaskFolder> {
    // SAFETY: 연결된 서비스, 루트 경로 `\`(문서).
    unsafe { svc.GetFolder(&BSTR::from("\\")) }
}

/// `GetTask(경로)` — 없으면 `Ok(None)`(파일 없음·경로 없음 HRESULT).
fn get_task(svc: &ITaskService, path: &str) -> Result<Option<IRegisteredTask>, BackendError> {
    let r = root(svc).map_err(os)?;
    // SAFETY: 루트 폴더에서 열거가 돌려준 작업 경로로 찾는다.
    match unsafe { r.GetTask(&BSTR::from(path)) } {
        Ok(t) => Ok(Some(t)),
        Err(e) if matches!(hr_of(&e), 0x8007_0002 | 0x8007_0003) => Ok(None),
        Err(e) => Err(os(e)),
    }
}

fn required(svc: &ITaskService, path: &str) -> Result<IRegisteredTask, BackendError> {
    get_task(svc, path)?.ok_or(BackendError::Os(0x8007_0002))
}

fn bad(s: &str) -> bool {
    s.is_empty() || s.contains('\0')
}

/// `RegisterTask`(빈 사용자·빈 암호·빈 sddl) — 함수표를 직접 불러 HRESULT 만 본다(검증만이면 작업 포인터가 없을 수 있다). 돌려받은 포인터는 바로 푼다.
fn register_raw(folder: &ITaskFolder, path: &str, xml: &str, flags: i32, logon: i32) -> windows::core::HRESULT {
    let p = BSTR::from(path);
    let x = BSTR::from(xml);
    let mut out: *mut core::ffi::c_void = core::ptr::null_mut();
    // SAFETY: 유효한 폴더의 함수표, 인자는 이 함수가 가진 BSTR 둘·VT_EMPTY 셋(복사본 — 함수는 [in] 으로만 읽는다)·출력 자리.
    let hr = unsafe {
        (Interface::vtable(folder).RegisterTask)(
            Interface::as_raw(folder),
            core::mem::transmute_copy(&p),
            core::mem::transmute_copy(&x),
            flags,
            VARIANT::default(),
            VARIANT::default(),
            TASK_LOGON_TYPE(logon),
            VARIANT::default(),
            &mut out,
        )
    };
    if !out.is_null() {
        // SAFETY: 함수가 준 참조 하나를 소유로 받아 버린다(Release 한 번).
        drop(unsafe { IRegisteredTask::from_raw(out) });
    }
    hr
}

impl WinTasksBackend {
    pub fn new() -> WinTasksBackend {
        WinTasksBackend::default()
    }

    /// 일을 COM 작업 스레드에서 돌리고 결과를 기다린다. 스레드가 없거나 죽었으면 한 번 새로 띄운다.
    fn call<T, F>(&self, f: F) -> Result<T, BackendError>
    where
        T: Send + 'static,
        F: FnOnce(&ITaskService) -> Result<T, BackendError> + Send + 'static,
    {
        let (rtx, rrx) = mpsc::sync_channel::<Result<T, BackendError>>(1);
        let job: Job = Box::new(move |svc| {
            let r = match svc {
                Some(s) => catch_unwind(AssertUnwindSafe(|| f(s))).unwrap_or(Err(BackendError::Os(E_UNEXPECTED))),
                None => Err(BackendError::Os(NOT_CONNECTED)),
            };
            let reset = matches!(r, Err(BackendError::Os(hr)) if is_disconnect(hr));
            let _ = rtx.send(r);
            reset
        });
        {
            let mut tx = self.tx.lock().unwrap_or_else(PoisonError::into_inner);
            if tx.is_none() {
                *tx = spawn_worker();
            }
            let Some(sender) = tx.as_ref() else { return Err(BackendError::Os(E_UNEXPECTED)) };
            if let Err(mpsc::SendError(job)) = sender.send(job) {
                *tx = spawn_worker();
                let Some(sender) = tx.as_ref() else { return Err(BackendError::Os(E_UNEXPECTED)) };
                sender.send(job).map_err(|_| BackendError::Os(E_UNEXPECTED))?;
            }
        }
        // R12-T8 (구현 검토 R12I-M1): 기다림이 끝나도 일은 COM 작업 스레드에서 계속 돈다 — Windows 의 거부(HRESULT)와 섞지 않고
        // `Timeout`(결과 모름)으로 돌려준다. 같은 스레드가 일을 하나씩 처리하므로 다음 열거(재확정)는 이 일이 끝난 뒤에 돈다.
        // 통로가 끊긴 경우(작업 스레드가 죽음)도 일이 어디까지 했는지 모르므로 같은 갈래다.
        rrx.recv_timeout(CALL_WAIT).unwrap_or(Err(BackendError::Timeout))
    }
}

impl TasksBackend for WinTasksBackend {
    fn enumerate(&self) -> Result<Enumerated, BackendError> {
        self.call(|svc| {
            let r = root(svc).map_err(os)?;
            let mut out = Enumerated::default();
            walk(&r, 0, &mut out);
            Ok(out)
        })
    }

    fn task(&self, path: &str) -> Result<Option<RawTask>, BackendError> {
        if bad(path) {
            return Err(BackendError::BadArgument);
        }
        let path = path.to_owned();
        self.call(move |svc| Ok(get_task(svc, &path)?.map(|t| read_task(&t))))
    }

    fn run(&self, path: &str) -> Result<(), BackendError> {
        if bad(path) {
            return Err(BackendError::BadArgument);
        }
        let path = path.to_owned();
        self.call(move |svc| {
            let t = required(svc, &path)?;
            // SAFETY: 유효한 작업, 인자 없음(VT_EMPTY). `Run` 만 — 비활성이면 SCHED_E_TASK_DISABLED(D-5).
            unsafe { t.Run(&VARIANT::default()) }.map(drop).map_err(os)
        })
    }

    fn stop(&self, path: &str) -> Result<StopOutcome, BackendError> {
        if bad(path) {
            return Err(BackendError::BadArgument);
        }
        let path = path.to_owned();
        self.call(move |svc| {
            let t = required(svc, &path)?;
            // SAFETY: 유효한 작업의 함수표 `Stop(flags=0)` — 감싼 함수는 S_FALSE 를 성공으로 접으므로 HRESULT 를 직접 본다(L-2).
            let hr = unsafe { (Interface::vtable(&t).Stop)(Interface::as_raw(&t), 0) };
            match hr.0 {
                0 => Ok(StopOutcome::Stopped),
                S_FALSE => Ok(StopOutcome::NotPermitted),
                n => Err(BackendError::Os(n as u32)),
            }
        })
    }

    fn set_enabled(&self, path: &str, enabled: bool) -> Result<(), BackendError> {
        if bad(path) {
            return Err(BackendError::BadArgument);
        }
        let path = path.to_owned();
        self.call(move |svc| {
            let t = required(svc, &path)?;
            // SAFETY: 유효한 작업, VARIANT_TRUE(-1)/VARIANT_FALSE(0) 만(L-2).
            unsafe { t.SetEnabled(VARIANT_BOOL(if enabled { -1 } else { 0 })) }.map_err(os)
        })
    }

    fn xml(&self, path: &str) -> Result<String, BackendError> {
        if bad(path) {
            return Err(BackendError::BadArgument);
        }
        let path = path.to_owned();
        self.call(move |svc| {
            let t = required(svc, &path)?;
            // SAFETY: 유효한 작업의 읽기 속성.
            unsafe { t.Xml() }.map(|b| b.to_string()).map_err(os)
        })
    }

    fn validate_only(&self, path: &str, xml: &str, logon: i32) -> Result<(), BackendError> {
        if bad(path) || bad(xml) {
            return Err(BackendError::BadArgument);
        }
        let (path, xml) = (path.to_owned(), xml.to_owned());
        self.call(move |svc| {
            let r = root(svc).map_err(os)?;
            let hr = register_raw(&r, &path, &xml, TASK_VALIDATE_ONLY.0, logon);
            if hr.is_ok() { Ok(()) } else { Err(BackendError::Os(hr.0 as u32)) }
        })
    }

    fn delete(&self, path: &str) -> Result<(), BackendError> {
        if bad(path) {
            return Err(BackendError::BadArgument);
        }
        let path = path.to_owned();
        self.call(move |svc| {
            let r = root(svc).map_err(os)?;
            // SAFETY: 루트 폴더에서 열거가 돌려준 작업 경로, flags 0("Not supported").
            unsafe { r.DeleteTask(&BSTR::from(path.as_str()), 0) }.map_err(os)
        })
    }

    fn parse_definition(&self, xml: &str) -> Result<TaskDef, BackendError> {
        if bad(xml) {
            return Err(BackendError::BadArgument);
        }
        let xml = xml.to_owned();
        self.call(move |svc| {
            // SAFETY: flags 0(문서), 새 정의에 XML 을 넣어 Windows 가 해석하게 한다 — 등록하지 않는다.
            let def = unsafe { svc.NewTask(0) }.map_err(os)?;
            unsafe { def.SetXmlText(&BSTR::from(xml.as_str())) }.map_err(os)?;
            read_def(&def).map_err(os)
        })
    }

    fn register_checked(&self, path: &str, xml: &str, logon: i32, expected: &TaskDef) -> Result<RegisterOutcome, BackendError> {
        if bad(path) || bad(xml) {
            return Err(BackendError::BadArgument);
        }
        let (path, xml, expected) = (path.to_owned(), xml.to_owned(), expected.clone());
        self.call(move |svc| {
            // SAFETY: 위 parse_definition 과 같은 해석 — 같은 글자(파일을 다시 읽지 않음, M-1)
            let def = unsafe { svc.NewTask(0) }.map_err(os)?;
            unsafe { def.SetXmlText(&BSTR::from(xml.as_str())) }.map_err(os)?;
            if read_def(&def).map_err(os)? != expected {
                return Ok(RegisterOutcome::DefinitionChanged);
            }
            let r = root(svc).map_err(os)?;
            let empty = VARIANT::default();
            // SAFETY: 루트 폴더, 검사한 그 정의, TASK_CREATE, 빈 사용자·빈 암호·빈 sddl(관리자 권한 요청 없음 — 불변식 1), 원래 로그온 형식.
            unsafe { r.RegisterTaskDefinition(&BSTR::from(path.as_str()), &def, TASK_CREATE.0, &empty, &empty, TASK_LOGON_TYPE(logon), &empty) }
                .map(|_| RegisterOutcome::Registered)
                .map_err(os)
        })
    }

    fn sid_matches_me(&self, sid: &str) -> Option<bool> {
        if bad(sid) {
            return None;
        }
        let me = crate::claude::receiver::sec::current_user().ok()?;
        let wide = HSTRING::from(sid);
        let mut psid = PSID::default();
        // SAFETY: NUL 로 끝나는 SID 문자열, 출력 자리(성공 시 LocalFree 로 푼다 — 문서).
        unsafe { ConvertStringSidToSidW(PCWSTR(wide.as_ptr()), &mut psid) }.ok()?;
        // SAFETY: 두 SID 모두 유효(하나는 방금 변환, 하나는 토큰 버퍼 안).
        let same = unsafe { EqualSid(psid, me.sid()) }.is_ok();
        // SAFETY: ConvertStringSidToSidW 가 LocalAlloc 으로 준 SID 를 한 번 푼다.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(psid.0)));
        }
        Some(same)
    }

    fn my_names(&self) -> Vec<String> {
        let mut size: u32 = 0;
        // SAFETY: 크기만 묻는다(버퍼 없음) — ERROR_MORE_DATA 와 필요한 크기(NUL 포함)가 정상.
        let _ = unsafe { GetUserNameExW(NameSamCompatible, None, &mut size) };
        if size == 0 || size > 1024 {
            return Vec::new();
        }
        let mut buf = vec![0u16; size as usize];
        let mut n = size;
        // SAFETY: 버퍼는 n 글자, 성공 시 n = NUL 제외 글자 수.
        let ok = unsafe { GetUserNameExW(NameSamCompatible, Some(PWSTR(buf.as_mut_ptr())), &mut n) };
        if !ok {
            return Vec::new();
        }
        let sam = String::from_utf16_lossy(&buf[..(n as usize).min(buf.len())]);
        let computer = std::env::var("COMPUTERNAME").ok();
        my_name_forms(Some(&sam), computer.as_deref())
    }

    fn expand(&self, text: &str) -> Option<String> {
        WinStartupBackend.expand(text)
    }

    fn self_exe(&self) -> Option<String> {
        std::env::current_exe().ok().map(|p| p.to_string_lossy().into_owned())
    }

    fn user_terms(&self) -> Vec<String> {
        WinStartupBackend.user_terms()
    }

    fn long_path(&self, path: &str) -> Option<String> {
        // 고정 드라이브만(GetDriveTypeW) — 네트워크·이동식 경로는 묻지도 않는다(M-9)
        match crate::tools::startup::model::locality(path, |r| WinStartupBackend.drive_kind(r)) {
            crate::tools::startup::model::Locality::Fixed(p) => crate::protect::static_judge::long_path_name(&p),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_arguments_never_reach_the_os() {
        let b = WinTasksBackend::new();
        assert_eq!(b.run(""), Err(BackendError::BadArgument));
        assert_eq!(b.delete("a\0b"), Err(BackendError::BadArgument));
        assert_eq!(b.validate_only(r"\x", "", 3), Err(BackendError::BadArgument));
        assert_eq!(b.sid_matches_me(""), None);
    }

    #[test]
    fn disconnect_codes() {
        assert!(is_disconnect(0x8001_0108) && is_disconnect(NOT_CONNECTED) && !is_disconnect(0x8007_0005));
    }
}
