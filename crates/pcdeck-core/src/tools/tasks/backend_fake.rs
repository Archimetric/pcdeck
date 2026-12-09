//! 예약 작업 가짜 뒷단(시험 빌드·`test-winset` 기능에만) — 메모리 작업 목록·결과 주입, 그리고 **모든 바꾸는 호출을 기록**한다(시험이 "변경 0" 을
//! 확인한다). 실제 작업 스케줄러는 건드리지 않는다(RG5 — 개발자 계정의 예약 작업 무접촉).
//!
//! 가짜 XML: 실제 XML 해석기를 넣지 않으려고(제품·시험 모두 XML 파서 0) 정의를 JSON 으로 담은 꼴 `<?xml version="1.0" encoding="UTF-16"?><Task fake="1">{…}</Task>`
//! 을 쓴다. [`fake_xml`] 로 만들고 이 뒷단의 `parse_definition` 이 되읽는다 — 시험은 정의를 바꾼 가짜 XML 을 보관 파일에 넣어 변조를 흉내 낸다.

use super::backend::{BackendError, Enumerated, RegisterOutcome, StopOutcome, TasksBackend};
use super::model::{
    Action, E_ACCESSDENIED, LOGON_INTERACTIVE_TOKEN, Principal, RUNLEVEL_LUA, RawTask, SCHED_E_TASK_DISABLED, TaskDef, TaskState, Trigger,
};
use crate::json::{self, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// 가짜의 지금 사용자 SID·이름.
pub const ME_SID: &str = "S-1-5-21-1-2-3-1001";
pub const ME_SAM: &str = r"PC1\tester";
/// pcdeck 자신(가짜).
pub const SELF_EXE: &str = r"C:\Users\tester\AppData\Local\Programs\pcdeck\pcdeck.exe";
/// 가짜 XML 해석 실패 번호(`SCHED_E_MALFORMEDXML`).
pub const MALFORMED_XML: u32 = 0x8004_1319;
const XML_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-16\"?><Task fake=\"1\">";
const XML_TAIL: &str = "</Task>";

#[derive(Default)]
struct State {
    tasks: BTreeMap<String, (RawTask, bool)>,
    enumerate_fails: bool,
    run_errors: BTreeMap<String, u32>,
    stop_denied: BTreeSet<String>,
    enable_sticky: BTreeSet<String>,
    write_denied: BTreeSet<String>,
    xml_denied: BTreeSet<String>,
    validate_fails: BTreeSet<String>,
    delete_sticky: BTreeSet<String>,
    register_error: Option<u32>,
    /// 등록 때 Windows 가 UserId 를 호출자 SID 로 다시 쓰는 것을 흉내(정상 — 비교가 견뎌야 한다)
    register_rewrites_user: bool,
    /// 등록 뒤 다시 읽은 정의의 첫 동작 인자를 바꾼다(`readback_mismatch` 시험)
    register_mutates: bool,
    /// 등록 직전 다시 해석한 정의가 다르게 나온다(`DefinitionChanged` 시험)
    reparse_differs: bool,
    action_delay: Option<Duration>,
    calls: Vec<String>,
    /// R12-T8 (R12I-M1): 이 경로의 바꾸는 호출은 기록만 하고 `Timeout` — 실제 변경은 [`FakeTasksBackend::finish_late`] 때(늦게 끝난 Windows 일)
    timeout_paths: BTreeSet<String>,
    late: Vec<Late>,
    /// R12-T8 (R12I-M2): `get_Xml` 이 열거 정의 대신 돌려줄 정의(URI 없음·다른 사용자 표기 흉내)
    xml_override: BTreeMap<String, TaskDef>,
    /// R12-T8 (R12I-M3): 짧은 이름 → 긴 이름
    long_paths: BTreeMap<String, String>,
}

/// 시간 초과 뒤 늦게 끝나는 변경.
enum Late {
    Delete(String),
    Enable(String, bool),
    Register(String, TaskDef),
}

/// 가짜 뒷단(복제본끼리 상태를 나눈다).
#[derive(Clone, Default)]
pub struct FakeTasksBackend {
    s: Arc<Mutex<State>>,
}

fn guard(m: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn key(path: &str) -> String {
    path.to_lowercase()
}

/// 내 작업 정의(지금 사용자 SID·LUA·대화형 토큰·Exec 하나).
pub fn my_def(uri: &str, exe: &str, args: &str) -> TaskDef {
    TaskDef {
        uri: uri.to_owned(),
        author: ME_SAM.to_owned(),
        description: String::new(),
        principal: Principal { user_id: ME_SID.to_owned(), group_id: String::new(), logon_type: Some(LOGON_INTERACTIVE_TOKEN), run_level: Some(RUNLEVEL_LUA) },
        actions: vec![Action::Exec { path: exe.to_owned(), arguments: args.to_owned(), working_dir: String::new() }],
        triggers: vec![Trigger { kind: 9, enabled: true, start: String::new(), end: String::new() }],
        hidden: false,
    }
}

/// 작업 하나(켜짐·준비).
pub fn task_of(path: &str, def: Option<TaskDef>) -> RawTask {
    RawTask {
        path: path.to_owned(),
        name: path.rsplit('\\').next().unwrap_or(path).to_owned(),
        state: TaskState::Ready,
        enabled: true,
        last_run_ms: None,
        next_run_ms: None,
        last_result: Some(0x41303),
        def,
    }
}

fn principal_json(p: &Principal) -> Value {
    Value::object([
        ("user_id", Value::from(p.user_id.as_str())),
        ("group_id", Value::from(p.group_id.as_str())),
        ("logon_type", p.logon_type.map_or(Value::Null, Value::from)),
        ("run_level", p.run_level.map_or(Value::Null, Value::from)),
    ])
}

fn def_json(d: &TaskDef) -> Value {
    let actions = d
        .actions
        .iter()
        .map(|a| match a {
            Action::Exec { path, arguments, working_dir } => Value::object([
                ("path", Value::from(path.as_str())),
                ("arguments", Value::from(arguments.as_str())),
                ("working_dir", Value::from(working_dir.as_str())),
            ]),
            Action::Other(n) => Value::object([("other", Value::from(*n))]),
        })
        .collect::<Vec<_>>();
    let triggers = d
        .triggers
        .iter()
        .map(|t| {
            Value::object([
                ("kind", Value::from(t.kind)),
                ("enabled", Value::from(t.enabled)),
                ("start", Value::from(t.start.as_str())),
                ("end", Value::from(t.end.as_str())),
            ])
        })
        .collect::<Vec<_>>();
    Value::object([
        ("uri", Value::from(d.uri.as_str())),
        ("author", Value::from(d.author.as_str())),
        ("description", Value::from(d.description.as_str())),
        ("hidden", Value::from(d.hidden)),
        ("principal", principal_json(&d.principal)),
        ("actions", Value::Array(actions)),
        ("triggers", Value::Array(triggers)),
    ])
}

fn s_of(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_owned)
}

fn def_from_json(v: &Value) -> Option<TaskDef> {
    let p = v.get("principal")?;
    let int = |x: &Value, k: &str| x.get(k).and_then(Value::as_i64).and_then(|n| i32::try_from(n).ok());
    let actions = v
        .get("actions")?
        .as_array()?
        .iter()
        .map(|a| match int(a, "other") {
            Some(n) => Some(Action::Other(n)),
            None => Some(Action::Exec { path: s_of(a, "path")?, arguments: s_of(a, "arguments")?, working_dir: s_of(a, "working_dir")? }),
        })
        .collect::<Option<Vec<_>>>()?;
    let triggers = v
        .get("triggers")?
        .as_array()?
        .iter()
        .map(|t| Some(Trigger { kind: int(t, "kind")?, enabled: t.get("enabled")?.as_bool()?, start: s_of(t, "start")?, end: s_of(t, "end")? }))
        .collect::<Option<Vec<_>>>()?;
    Some(TaskDef {
        uri: s_of(v, "uri")?,
        author: s_of(v, "author")?,
        description: s_of(v, "description")?,
        hidden: v.get("hidden")?.as_bool()?,
        principal: Principal { user_id: s_of(p, "user_id")?, group_id: s_of(p, "group_id")?, logon_type: int(p, "logon_type"), run_level: int(p, "run_level") },
        actions,
        triggers,
    })
}

/// 가짜 XML(머리말).
pub fn fake_xml(d: &TaskDef) -> String {
    format!("{XML_HEAD}{}{XML_TAIL}", json::to_string(&def_json(d)))
}

fn parse_fake(xml: &str) -> Option<TaskDef> {
    let body = xml.strip_prefix(XML_HEAD)?.strip_suffix(XML_TAIL)?;
    def_from_json(&json::parse(body).ok()?)
}

impl FakeTasksBackend {
    pub fn new() -> FakeTasksBackend {
        FakeTasksBackend::default()
    }

    /// 작업을 넣는다(같은 경로면 바꾼다).
    pub fn add(&self, t: RawTask) {
        guard(&self.s).tasks.insert(key(&t.path), (t, false));
    }

    pub fn get(&self, path: &str) -> Option<RawTask> {
        guard(&self.s).tasks.get(&key(path)).map(|(t, running)| Self::view(t, *running))
    }

    pub fn exists(&self, path: &str) -> bool {
        guard(&self.s).tasks.contains_key(&key(path))
    }

    pub fn set_enumerate_fails(&self, v: bool) {
        guard(&self.s).enumerate_fails = v;
    }

    pub fn set_run_error(&self, path: &str, hr: u32) {
        guard(&self.s).run_errors.insert(key(path), hr);
    }

    pub fn set_stop_denied(&self, path: &str) {
        guard(&self.s).stop_denied.insert(key(path));
    }

    pub fn set_enable_sticky(&self, path: &str) {
        guard(&self.s).enable_sticky.insert(key(path));
    }

    /// 바꾸는 호출(실행 외)에 Windows 접근 거부.
    pub fn set_write_denied(&self, path: &str) {
        guard(&self.s).write_denied.insert(key(path));
    }

    pub fn set_xml_denied(&self, path: &str) {
        guard(&self.s).xml_denied.insert(key(path));
    }

    pub fn set_validate_fails(&self, path: &str) {
        guard(&self.s).validate_fails.insert(key(path));
    }

    pub fn set_delete_sticky(&self, path: &str) {
        guard(&self.s).delete_sticky.insert(key(path));
    }

    pub fn set_register_error(&self, hr: Option<u32>) {
        guard(&self.s).register_error = hr;
    }

    pub fn set_register_rewrites_user(&self, v: bool) {
        guard(&self.s).register_rewrites_user = v;
    }

    pub fn set_register_mutates(&self, v: bool) {
        guard(&self.s).register_mutates = v;
    }

    pub fn set_reparse_differs(&self, v: bool) {
        guard(&self.s).reparse_differs = v;
    }

    pub fn set_action_delay(&self, d: Option<Duration>) {
        guard(&self.s).action_delay = d;
    }

    /// R12-T8 (R12I-M1): 이 경로의 바꾸는 호출(실행·중지·켜기·끄기·삭제·되돌리기 등록)은 뒷단 기다림 상한을 넘긴 것처럼 `Timeout` 을 돌려주고,
    /// 실제 변경은 [`Self::finish_late`] 때 일어난다(실제 뒷단: 5분 `CALL_WAIT` 뒤에도 COM 작업 스레드의 일은 계속 돈다).
    pub fn set_times_out(&self, path: &str) {
        guard(&self.s).timeout_paths.insert(key(path));
    }

    /// 시간 초과로 남은 일을 끝낸다 — `apply` = 참이면 그 변경이 늦게 이뤄졌고, 거짓이면 Windows 가 결국 거부했다(변경 없음). 시간 초과
    /// 경로 목록도 비운다.
    pub fn finish_late(&self, apply: bool) {
        let mut s = guard(&self.s);
        s.timeout_paths.clear();
        let late = std::mem::take(&mut s.late);
        if !apply {
            return;
        }
        for l in late {
            match l {
                Late::Delete(k) => {
                    s.tasks.remove(&k);
                }
                Late::Enable(k, on) => {
                    if let Some((t, _)) = s.tasks.get_mut(&k) {
                        t.enabled = on;
                    }
                }
                Late::Register(path, def) => {
                    s.tasks.insert(key(&path), (task_of(&path, Some(def)), false));
                }
            }
        }
    }

    /// R12-T8 (R12I-M2): `get_Xml` 이 이 정의의 가짜 XML 을 돌려준다(열거 정의는 그대로 — 두 입력이 갈리는 상황).
    pub fn set_xml_def(&self, path: &str, def: TaskDef) {
        guard(&self.s).xml_override.insert(key(path), def);
    }

    /// R12-T8 (R12I-M3): 짧은 이름 경로를 긴 이름으로 펼치는 결과를 둔다(두지 않은 경로는 펼치기 실패).
    pub fn put_long_path(&self, short: &str, long: &str) {
        guard(&self.s).long_paths.insert(key(short), long.to_owned());
    }

    fn times_out(s: &State, path: &str) -> bool {
        s.timeout_paths.contains(&key(path))
    }

    /// 바꾸는 호출 기록(`run \x`·`stop \x`·`enable \x true`·`validate \x`·`delete \x`·`register \x`).
    pub fn calls(&self) -> Vec<String> {
        guard(&self.s).calls.clone()
    }

    /// 바꾸는 호출만(검증 `validate` 는 등록하지 않으므로 뺀다).
    pub fn changes(&self) -> Vec<String> {
        self.calls().into_iter().filter(|c| !c.starts_with("validate ")).collect()
    }

    fn view(t: &RawTask, running: bool) -> RawTask {
        let mut t = t.clone();
        t.state = if !t.enabled {
            TaskState::Disabled
        } else if running {
            TaskState::Running
        } else {
            TaskState::Ready
        };
        t
    }

    fn delay(&self) {
        let d = guard(&self.s).action_delay;
        if let Some(d) = d {
            std::thread::sleep(d);
        }
    }
}

impl TasksBackend for FakeTasksBackend {
    fn enumerate(&self) -> Result<Enumerated, BackendError> {
        let s = guard(&self.s);
        if s.enumerate_fails {
            return Err(BackendError::Os(0x8004_1315));
        }
        Ok(Enumerated { tasks: s.tasks.values().map(|(t, r)| Self::view(t, *r)).collect(), truncated: false, folders_failed: 0 })
    }

    fn task(&self, path: &str) -> Result<Option<RawTask>, BackendError> {
        let s = guard(&self.s);
        if s.enumerate_fails {
            return Err(BackendError::Os(0x8004_1315));
        }
        Ok(s.tasks.get(&key(path)).map(|(t, r)| Self::view(t, *r)))
    }

    fn run(&self, path: &str) -> Result<(), BackendError> {
        self.delay();
        let mut s = guard(&self.s);
        s.calls.push(format!("run {path}"));
        if Self::times_out(&s, path) {
            return Err(BackendError::Timeout);
        }
        if let Some(hr) = s.run_errors.get(&key(path)).copied() {
            return Err(BackendError::Os(hr));
        }
        let (t, running) = s.tasks.get_mut(&key(path)).ok_or(BackendError::Os(0x8007_0002))?;
        if !t.enabled {
            return Err(BackendError::Os(SCHED_E_TASK_DISABLED));
        }
        *running = true;
        Ok(())
    }

    fn stop(&self, path: &str) -> Result<StopOutcome, BackendError> {
        self.delay();
        let mut s = guard(&self.s);
        s.calls.push(format!("stop {path}"));
        if Self::times_out(&s, path) {
            return Err(BackendError::Timeout);
        }
        if s.stop_denied.contains(&key(path)) {
            return Ok(StopOutcome::NotPermitted);
        }
        let (_, running) = s.tasks.get_mut(&key(path)).ok_or(BackendError::Os(0x8007_0002))?;
        *running = false;
        Ok(StopOutcome::Stopped)
    }

    fn set_enabled(&self, path: &str, enabled: bool) -> Result<(), BackendError> {
        self.delay();
        let mut s = guard(&self.s);
        s.calls.push(format!("enable {path} {enabled}"));
        if s.write_denied.contains(&key(path)) {
            return Err(BackendError::Os(E_ACCESSDENIED));
        }
        if Self::times_out(&s, path) {
            s.late.push(Late::Enable(key(path), enabled));
            return Err(BackendError::Timeout);
        }
        let sticky = s.enable_sticky.contains(&key(path));
        let (t, _) = s.tasks.get_mut(&key(path)).ok_or(BackendError::Os(0x8007_0002))?;
        if !sticky {
            t.enabled = enabled;
        }
        Ok(())
    }

    fn xml(&self, path: &str) -> Result<String, BackendError> {
        let s = guard(&self.s);
        if s.xml_denied.contains(&key(path)) {
            return Err(BackendError::Os(E_ACCESSDENIED));
        }
        let (t, _) = s.tasks.get(&key(path)).ok_or(BackendError::Os(0x8007_0002))?;
        if let Some(d) = s.xml_override.get(&key(path)) {
            return Ok(fake_xml(d));
        }
        t.def.as_ref().map(fake_xml).ok_or(BackendError::Os(E_ACCESSDENIED))
    }

    fn validate_only(&self, path: &str, xml: &str, _logon: i32) -> Result<(), BackendError> {
        let mut s = guard(&self.s);
        s.calls.push(format!("validate {path}"));
        if s.validate_fails.contains(&key(path)) || parse_fake(xml).is_none() {
            return Err(BackendError::Os(MALFORMED_XML));
        }
        Ok(())
    }

    fn delete(&self, path: &str) -> Result<(), BackendError> {
        self.delay();
        let mut s = guard(&self.s);
        s.calls.push(format!("delete {path}"));
        if s.write_denied.contains(&key(path)) {
            return Err(BackendError::Os(E_ACCESSDENIED));
        }
        if Self::times_out(&s, path) {
            s.late.push(Late::Delete(key(path)));
            return Err(BackendError::Timeout);
        }
        if !s.delete_sticky.contains(&key(path)) {
            s.tasks.remove(&key(path));
        }
        Ok(())
    }

    fn parse_definition(&self, xml: &str) -> Result<TaskDef, BackendError> {
        parse_fake(xml).ok_or(BackendError::Os(MALFORMED_XML))
    }

    fn register_checked(&self, path: &str, xml: &str, _logon: i32, expected: &TaskDef) -> Result<RegisterOutcome, BackendError> {
        self.delay();
        let mut s = guard(&self.s);
        let mut def = parse_fake(xml).ok_or(BackendError::Os(MALFORMED_XML))?;
        if s.reparse_differs {
            def.description.push_str(" (changed)");
        }
        if def != *expected {
            return Ok(RegisterOutcome::DefinitionChanged);
        }
        s.calls.push(format!("register {path}"));
        if let Some(hr) = s.register_error {
            return Err(BackendError::Os(hr));
        }
        if Self::times_out(&s, path) {
            s.late.push(Late::Register(path.to_owned(), def));
            return Err(BackendError::Timeout);
        }
        if s.tasks.contains_key(&key(path)) {
            return Err(BackendError::Os(0x8007_00B7));
        }
        if s.register_rewrites_user {
            def.principal.user_id = ME_SAM.to_owned();
        }
        if s.register_mutates
            && let Some(Action::Exec { arguments, .. }) = def.actions.first_mut()
        {
            arguments.push_str(" --changed");
        }
        s.tasks.insert(key(path), (task_of(path, Some(def)), false));
        Ok(RegisterOutcome::Registered)
    }

    fn sid_matches_me(&self, sid: &str) -> Option<bool> {
        if sid.eq_ignore_ascii_case(ME_SID) {
            return Some(true);
        }
        let well_formed = sid.get(4..).is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit() || b == b'-'));
        well_formed.then_some(false)
    }

    fn my_names(&self) -> Vec<String> {
        super::model::my_name_forms(Some(ME_SAM), Some("PC1"))
    }

    fn expand(&self, text: &str) -> Option<String> {
        Some(text.replace("%LOCALAPPDATA%", r"C:\Users\tester\AppData\Local").replace("%windir%", r"C:\Windows"))
    }

    fn self_exe(&self) -> Option<String> {
        Some(SELF_EXE.to_owned())
    }

    fn user_terms(&self) -> Vec<String> {
        vec!["tester".to_owned()]
    }

    fn long_path(&self, path: &str) -> Option<String> {
        guard(&self.s).long_paths.get(&key(path)).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_xml_round_trips() {
        let mut d = my_def(r"\Mine", r"C:\Tools\a.exe", "-x \"y\"");
        d.actions.push(Action::Other(5));
        d.principal.logon_type = None;
        let x = fake_xml(&d);
        assert_eq!(parse_fake(&x), Some(d));
        assert_eq!(parse_fake("<Task/>"), None);
    }
}
