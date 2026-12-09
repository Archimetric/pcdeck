//! 예약 작업의 순수 판정 — 내 작업 판정(D-4 = §10 M-2), [삭제] 조건(M-3 ⓐ~ⓒ), 보호 후보(M-5 ④ — 모든 Exec 동작), 정의 비교(L-7 — Windows 가
//! 해석한 정의끼리), 변경 값 JSON(03 §4.1). OS 를 부르지 않는다(SID 비교·환경 변수 펼치기는 부르는 쪽이 함수로 넘긴다).
//!
//! ## D-4 판정 (SPEC-R12 §10 M-2 문안)
//! ① `GroupId` 가 비어 있지 않으면 보기만. `UserId` 가 `S-1-` 로 시작하면 `ConvertStringSidToSidW` → `EqualSid(현재 토큰 사용자 SID)`(뒷단).
//!   그 밖의 형식은 **네트워크 조회 없이** 현재 사용자 이름 형식(`GetUserNameExW(NameSamCompatible)` = `도메인\이름`, 로컬 계정이면 `이름` 도)과
//!   대소문자 무시 완전 일치만 인정한다. `LookupAccountNameW` 는 쓰지 않는다. 빈 값·변환 실패·형식 불명은 보기만(fail-closed).
//! ② `RunLevel == TASK_RUNLEVEL_LUA`. ③ 작업 경로(`get_Path`)를 대소문자 무시로 보아 `\Microsoft\` 아래면 보기만(`\MicrosoftEdge…` 같은 루트
//!   작업 이름은 ③ 에 걸리지 않음 — 의도). 판정에 쓰는 값은 열거 때 읽어 불투명 ID 에 묶고(지문), 동작 직전 다시 읽어 다르면 `PREVIEW_EXPIRED`.
//! `Author` 는 표시만 — 판정에 쓰지 않는다(#4a). `$(@` 로 시작하면 풀지 않고 '(리소스 문자열)'(H-1 ②).
//!
//! ## [삭제] 조건 (M-3 문안)
//! D-4 통과 + ⓐ `LogonType` ∈ {`InteractiveToken`, 비어 있음(0)} (S4U 는 S-15 실측으로 뺌 — 보통 사용자 재등록 거부) ⓑ 부팅 트리거 없음 ⓒ 루트 `\` 바로 아래 작업(하위 폴더는 S-15 가 재등록을
//! 실측해 통과하면 — 그 전에는 [`SUBFOLDER_REREGISTER_VERIFIED`] = 거짓) ⓓ 삭제 직전 `RegisterTask(…, TASK_VALIDATE_ONLY, …)` 검증 성공(서비스).
//! 하나라도 어기면 '이 작업은 지우면 다시 등록할 수 없습니다 — 끄기를 쓰세요'.
//!
//! ## 보호 (불변식 2 · M-5 ④)
//! **모든** `Exec` 동작의 `Path`·`Arguments` 를 펼쳐 후보로 만들어 `protect::judge_static` 에 넣는다. `ComHandler` 등 Exec 아닌 동작이 하나라도
//! 있거나 동작이 없거나 나눌 수 없으면 보호(§3.3.1 '판정 실패 = 보호').

use crate::json::{self, Value};
use crate::protect::static_judge::{StaticReason, StaticVerdict, command_line_candidates, judge_static_resolving};

/// 변경 기록의 `catalog_key`(도구 동작 키 — winset 은 `tools.%` 행을 보지 않는다). 03 §4.1 허용 키에 같은 글자.
pub const CATALOG_KEY_RUN: &str = "tools.tasks.run";
pub const CATALOG_KEY_STOP: &str = "tools.tasks.stop";
pub const CATALOG_KEY_ENABLED: &str = "tools.tasks.enabled";
pub const CATALOG_KEY_DELETE: &str = "tools.tasks.delete";
/// 이 도구의 모든 키.
pub const ALL_KEYS: [&str; 4] = [CATALOG_KEY_RUN, CATALOG_KEY_STOP, CATALOG_KEY_ENABLED, CATALOG_KEY_DELETE];
/// 변경 기록의 `catalog_version`(이 도구 동작 정의의 판).
pub const CATALOG_VERSION: i64 = 1;

pub const DIRECTION_RUN: &str = "run";
pub const DIRECTION_STOP: &str = "stop";
pub const DIRECTION_ON: &str = "on";
pub const DIRECTION_OFF: &str = "off";
pub const DIRECTION_DELETE: &str = "delete";
pub const DIRECTION_RESTORE: &str = "restore";

/// 표시 상한(H-1 ①): 이름·폴더·만든 이 128바이트, 설명·명령줄 512바이트.
pub const NAME_MAX_BYTES: usize = 128;
pub const TEXT_MAX_BYTES: usize = 512;
/// 리소스 문자열 참조형(#4a) — 풀지 않는다.
pub const RESOURCE_PREFIX: &str = "$(@";

/// M-3 ⓒ: 하위 폴더 작업의 재등록을 S-15 가 실측해 통과했는가. **참** — S-15(2026-11-30, 노트북 시험 계정 `tasks_roundtrip`)에서 보통 사용자가
/// 하위 폴더에 등록·삭제·다시 등록까지 성공했다(`subfolder: register·reregister ok`).
pub const SUBFOLDER_REREGISTER_VERIFIED: bool = true;

// TASK_LOGON_TYPE (taskschd.h — TS ne-taskschd-task_logon_type)
pub const LOGON_NONE: i32 = 0;
pub const LOGON_PASSWORD: i32 = 1;
pub const LOGON_S4U: i32 = 2;
pub const LOGON_INTERACTIVE_TOKEN: i32 = 3;
// TASK_RUNLEVEL_TYPE
pub const RUNLEVEL_LUA: i32 = 0;
pub const RUNLEVEL_HIGHEST: i32 = 1;
// TASK_ACTION_TYPE / TASK_TRIGGER_TYPE2
pub const ACTION_EXEC: i32 = 0;
pub const TRIGGER_BOOT: i32 = 8;

/// `SCHED_E_TASK_DISABLED`(비활성 작업에 `Run` — #2c, D-5).
pub const SCHED_E_TASK_DISABLED: u32 = 0x8004_1326;
/// `E_ACCESSDENIED` — Windows 가 막음(`ELEVATION_REQUIRED` 로 바꿔 기록, D-4 마지막 방어).
pub const E_ACCESSDENIED: u32 = 0x8007_0005;

/// 보안 주체(`IPrincipal` — Windows 가 해석한 값).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Principal {
    pub user_id: String,
    pub group_id: String,
    /// `TASK_LOGON_TYPE`(못 읽으면 `None`)
    pub logon_type: Option<i32>,
    /// `TASK_RUNLEVEL_TYPE`(못 읽으면 `None`)
    pub run_level: Option<i32>,
}

/// 동작 하나(`IAction`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// `TASK_ACTION_EXEC` — 펼치지 않은 경로·인자·작업 폴더
    Exec { path: String, arguments: String, working_dir: String },
    /// 그 밖(`ComHandler`·메일·메시지 — 숫자 = `TASK_ACTION_TYPE`). 판정 = 보호
    Other(i32),
}

/// 트리거 하나(`ITrigger`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trigger {
    /// `TASK_TRIGGER_TYPE2`
    pub kind: i32,
    pub enabled: bool,
    pub start: String,
    pub end: String,
}

/// Windows 가 해석한 작업 정의의 요약(`ITaskDefinition` — 제품은 XML 을 직접 해석하지 않는다, L-7).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TaskDef {
    /// `RegistrationInfo/URI`(등록 자리 — 비교에서 뺀다, #5)
    pub uri: String,
    pub author: String,
    pub description: String,
    pub principal: Principal,
    pub actions: Vec<Action>,
    pub triggers: Vec<Trigger>,
    /// `Settings/Hidden`(L-6 꼬리표)
    pub hidden: bool,
}

/// `TASK_STATE`(#2f).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskState {
    Unknown,
    Disabled,
    Queued,
    Ready,
    Running,
}

impl TaskState {
    pub fn from_raw(v: i32) -> TaskState {
        match v {
            1 => TaskState::Disabled,
            2 => TaskState::Queued,
            3 => TaskState::Ready,
            4 => TaskState::Running,
            _ => TaskState::Unknown,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            TaskState::Unknown => "unknown",
            TaskState::Disabled => "disabled",
            TaskState::Queued => "queued",
            TaskState::Ready => "ready",
            TaskState::Running => "running",
        }
    }

    pub fn parse(s: &str) -> Option<TaskState> {
        [TaskState::Unknown, TaskState::Disabled, TaskState::Queued, TaskState::Ready, TaskState::Running].into_iter().find(|t| t.code() == s)
    }
}

/// 뒷단이 읽은 작업 하나.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawTask {
    /// `IRegisteredTask::get_Path`(예 `\폴더\이름`) — 응답·DB 에 싣지 않는다(이름·폴더만 정규화해 싣고, DB 에는 가린 경로)
    pub path: String,
    pub name: String,
    pub state: TaskState,
    pub enabled: bool,
    /// 마지막 실행(유닉스 ms — 표시만). 못 읽음·실행 안 됨 = `None`
    pub last_run_ms: Option<i64>,
    pub next_run_ms: Option<i64>,
    pub last_result: Option<i32>,
    /// 정의(읽지 못하면 `None` — 보기만·보호)
    pub def: Option<TaskDef>,
}

impl RawTask {
    /// 폴더(`\` = 루트).
    pub fn folder(&self) -> &str {
        folder_of(&self.path)
    }
}

/// 경로의 폴더 부분(`\a\b` → `\a`, `\x` → `\`).
pub fn folder_of(path: &str) -> &str {
    match path.rfind('\\') {
        Some(0) | None => "\\",
        Some(i) => &path[..i],
    }
}

/// 루트 바로 아래 작업인가(M-3 ⓒ).
pub fn is_root_task(path: &str) -> bool {
    path.starts_with('\\') && path.len() > 1 && !path[1..].contains('\\')
}

/// D-4 ③: `\Microsoft\` 아래인가(대소문자 무시). `\MicrosoftEdgeUpdate…` 루트 작업은 아니다.
pub fn is_microsoft_path(path: &str) -> bool {
    path.to_lowercase().starts_with("\\microsoft\\")
}

/// D-4 ① 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// 지금 사용자
    Mine,
    /// 다른 계정(SID 불일치·이름 불일치 — H-1 ⑤ '다른 계정이 만든 작업' 꼬리표)
    OtherAccount,
    /// 그룹 주체(`GroupId`) — 보기만
    Group,
    /// 빈 값·SID 변환 실패·형식 불명 — 보기만(fail-closed)
    Unknown,
}

/// UserId 로 받아들이지 않는 글자 길이 상한(형식 불명).
const USER_ID_MAX_CHARS: usize = 512;

/// D-4 ①(M-2). `sid_matches` = SID 문자열이 지금 사용자 SID 와 같은가(`ConvertStringSidToSidW` + `EqualSid` — 변환 실패 `None`).
/// `my_names` = 지금 사용자 이름 형식(네트워크 없는 로컬 값 — 뒷단 [`super::backend::TasksBackend::my_names`]).
pub fn judge_owner(p: &Principal, my_names: &[String], sid_matches: &dyn Fn(&str) -> Option<bool>) -> Owner {
    if !p.group_id.trim().is_empty() {
        return Owner::Group;
    }
    let u = p.user_id.trim();
    if u.is_empty() || u.contains('\0') || u.chars().count() > USER_ID_MAX_CHARS {
        return Owner::Unknown;
    }
    if u.len() >= 4 && u.is_char_boundary(4) && u[..4].eq_ignore_ascii_case("S-1-") {
        return match sid_matches(u) {
            Some(true) => Owner::Mine,
            Some(false) => Owner::OtherAccount,
            None => Owner::Unknown,
        };
    }
    let lower = u.to_lowercase();
    if my_names.iter().any(|n| !n.trim().is_empty() && n.trim().to_lowercase() == lower) { Owner::Mine } else { Owner::OtherAccount }
}

/// 이름 형식 목록(M-2 ①): `NameSamCompatible`(`도메인\이름`) 은 늘, 도메인 부분이 이 컴퓨터 이름이면(로컬 계정) `이름` 도.
pub fn my_name_forms(sam_compatible: Option<&str>, computer_name: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    let Some(sam) = sam_compatible.map(str::trim).filter(|s| !s.is_empty()) else { return out };
    out.push(sam.to_owned());
    if let Some((domain, name)) = sam.split_once('\\')
        && !name.is_empty()
        && computer_name.is_some_and(|c| !c.trim().is_empty() && c.trim().eq_ignore_ascii_case(domain))
    {
        out.push(name.to_owned());
    }
    out
}

/// [삭제] 가 없는 이유(M-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteBlock {
    /// 버튼이 없는 작업(D-4·보호)
    NoButtons,
    /// ⓐ `LogonType` 이 `InteractiveToken`·`S4U`·비어 있음 밖(예 `Password`)
    LogonType,
    /// ⓑ 부팅 트리거
    BootTrigger,
    /// ⓒ 하위 폴더(S-15 실측 전)
    Subfolder,
}

impl DeleteBlock {
    pub fn code(self) -> &'static str {
        match self {
            DeleteBlock::NoButtons => "no_buttons",
            DeleteBlock::LogonType => "logon_type",
            DeleteBlock::BootTrigger => "boot_trigger",
            DeleteBlock::Subfolder => "subfolder",
        }
    }
}

/// 버튼 없는 이유(D-4·보호).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewOnly {
    /// 정의를 읽지 못함
    Unreadable,
    /// D-4 ① — 다른 계정·그룹·형식 불명
    NotMine,
    /// D-4 ② — `RunLevel` 이 LUA 가 아님(가장 높은 권한)
    HighestRunLevel,
    /// D-4 ③ — `\Microsoft\` 아래
    MicrosoftFolder,
}

impl ViewOnly {
    pub fn code(self) -> &'static str {
        match self {
            ViewOnly::Unreadable => "unreadable",
            ViewOnly::NotMine => "not_mine",
            ViewOnly::HighestRunLevel => "highest_run_level",
            ViewOnly::MicrosoftFolder => "microsoft_folder",
        }
    }
}

/// 작업 하나의 판정 묶음.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub owner: Owner,
    /// 보호(불변식 2) — `Protected` 면 모든 버튼 없음 + 자물쇠
    pub protect: StaticVerdict,
    /// 보기만 이유(없으면 D-4 통과)
    pub view_only: Option<ViewOnly>,
    /// [삭제] 가 없는 이유(없으면 [삭제] 있음 — ⓓ 는 삭제 직전에 본다)
    pub delete_block: Option<DeleteBlock>,
}

impl Verdict {
    /// 버튼([실행]·[중지]·[켜기]·[끄기])이 있는가.
    pub fn actionable(&self) -> bool {
        self.view_only.is_none() && !self.protect.is_protected()
    }

    pub fn delete_allowed(&self) -> bool {
        self.actionable() && self.delete_block.is_none()
    }

    pub fn locked(&self) -> Option<StaticReason> {
        self.protect.reason()
    }
}

/// 동작 하나의 명령줄 → 보호 후보. Exec 경로는 명령줄이 아니라 경로 하나라 따옴표로 감싸 나누고(경로 안 공백 그대로), 감싸지 않은 꼴의
/// `CreateProcess` 접두 후보도 더한다(과잉 보호 쪽). 나눌 수 없으면 `None`.
fn exec_candidates(path: &str, arguments: &str) -> Option<Vec<String>> {
    let p = path.trim();
    if p.is_empty() {
        return None;
    }
    let quoted = if p.starts_with('"') { p.to_owned() } else { format!("\"{p}\"") };
    let line = if arguments.trim().is_empty() { quoted } else { format!("{quoted} {}", arguments.trim()) };
    let mut out = command_line_candidates(&line)?;
    if !p.starts_with('"')
        && let Some(more) = command_line_candidates(p)
    {
        out.extend(more);
    }
    Some(out)
}

/// 보호 판정(불변식 2 · M-5 ④). `expand` = 환경 변수 펼치기(실패면 `None` → 보호), `self_exe` = pcdeck 자신의 경로. 짧은 이름(8.3)은
/// 펼치지 않고 보호 — 펼치려면 [`judge_protection_with`].
pub fn judge_protection(def: &TaskDef, expand: &dyn Fn(&str) -> Option<String>, self_exe: Option<&str>) -> StaticVerdict {
    judge_protection_with(def, expand, &|_| None, self_exe)
}

/// [`judge_protection`] + 짧은 이름 펼치기(R12-T8 · 구현 검토 R12I-M3 — `long_path` = 뒷단 `GetLongPathNameW`, 고정 드라이브만).
pub fn judge_protection_with(
    def: &TaskDef,
    expand: &dyn Fn(&str) -> Option<String>,
    long_path: &dyn Fn(&str) -> Option<String>,
    self_exe: Option<&str>,
) -> StaticVerdict {
    let failed = StaticVerdict::Protected(StaticReason::JudgementFailed);
    if def.actions.is_empty() {
        return failed;
    }
    let mut all = Vec::new();
    for a in &def.actions {
        let Action::Exec { path, arguments, .. } = a else { return failed };
        let (Some(p), Some(args)) = (expand(path), expand(arguments)) else { return failed };
        let Some(c) = exec_candidates(&p, &args) else { return failed };
        all.extend(c);
    }
    judge_static_resolving(&all, self_exe, long_path)
}

/// 판정 묶음(D-4 ①②③ · 보호 · M-3 ⓐⓑⓒ). `long_path` = 짧은 이름 펼치기(R12-T8).
pub fn judge(
    task: &RawTask,
    my_names: &[String],
    sid_matches: &dyn Fn(&str) -> Option<bool>,
    expand: &dyn Fn(&str) -> Option<String>,
    long_path: &dyn Fn(&str) -> Option<String>,
    self_exe: Option<&str>,
) -> Verdict {
    let Some(def) = task.def.as_ref() else {
        return Verdict {
            owner: Owner::Unknown,
            protect: StaticVerdict::Protected(StaticReason::JudgementFailed),
            view_only: Some(ViewOnly::Unreadable),
            delete_block: Some(DeleteBlock::NoButtons),
        };
    };
    let owner = judge_owner(&def.principal, my_names, sid_matches);
    let protect = judge_protection_with(def, expand, long_path, self_exe);
    let view_only = if owner != Owner::Mine {
        Some(ViewOnly::NotMine)
    } else if def.principal.run_level != Some(RUNLEVEL_LUA) {
        Some(ViewOnly::HighestRunLevel)
    } else if is_microsoft_path(&task.path) {
        Some(ViewOnly::MicrosoftFolder)
    } else {
        None
    };
    let delete_block = if view_only.is_some() || protect.is_protected() {
        Some(DeleteBlock::NoButtons)
    } else {
        delete_block_of(def, &task.path)
    };
    Verdict { owner, protect, view_only, delete_block }
}

/// M-3 ⓐⓑⓒ(정의·경로만 — ⓓ 는 삭제 직전).
pub fn delete_block_of(def: &TaskDef, path: &str) -> Option<DeleteBlock> {
    // S4U 는 뺀다 — S-15 실측(2026-11-30): 보통 사용자의 S4U 등록은 0x80070005(접근 거부)라 지우면 다시 등록할 수 없다.
    if !matches!(def.principal.logon_type, Some(LOGON_INTERACTIVE_TOKEN | LOGON_NONE)) {
        return Some(DeleteBlock::LogonType);
    }
    if def.triggers.iter().any(|t| t.kind == TRIGGER_BOOT) {
        return Some(DeleteBlock::BootTrigger);
    }
    if !is_root_task(path) && !SUBFOLDER_REREGISTER_VERIFIED {
        return Some(DeleteBlock::Subfolder);
    }
    None
}

/// 다시 등록할 때 넘기는 로그온 형식(불변식 4: 비어 있으면 `InteractiveToken`, 그 밖은 원래 값 그대로).
pub fn register_logon(def: &TaskDef) -> i32 {
    match def.principal.logon_type {
        Some(LOGON_NONE) | None => LOGON_INTERACTIVE_TOKEN,
        Some(v) => v,
    }
}

/// 다시 읽은 정의가 등록하려던 정의와 같은가(L-7 — Windows 가 해석한 정의끼리, 정규화 = `RegistrationInfo/Date`·`URI`·`SecurityDescriptor` 를
/// 보지 않음). 주체는 글자 대신 판정으로 본다 — 빈 사용자로 등록하면 Windows 가 `UserId` 를 호출자 형식(SID·`도메인\이름`)으로 다시 쓸 수 있다(#3c).
pub fn same_definition(want: &TaskDef, got: &TaskDef, want_mine: bool, got_mine: bool) -> bool {
    let logon = |p: &Principal| match p.logon_type {
        Some(LOGON_NONE) | None => LOGON_INTERACTIVE_TOKEN,
        Some(v) => v,
    };
    want.actions == got.actions
        && want.triggers == got.triggers
        && want.author == got.author
        && want.description == got.description
        && want.hidden == got.hidden
        && want.principal.run_level == got.principal.run_level
        && want.principal.group_id == got.principal.group_id
        && logon(&want.principal) == logon(&got.principal)
        && want_mine
        && got_mine
}

/// 표시용 만든 이: `$(@` 로 시작하면 풀지 않는다(`None` + 리소스 표시).
pub fn author_display(author: &str) -> (Option<&str>, bool) {
    if author.trim_start().starts_with(RESOURCE_PREFIX) { (None, true) } else { (Some(author), false) }
}

/// OLE 자동화 DATE(1899-12-30 부터 날 수) → 유닉스 ms. 2000-01-01 앞(미실행 값으로 관측되는 옛 날짜 — #2g 미실행 값은 문서 없음) 또는 0 이하·
/// 유한하지 않음 = `None`(표시만 — 판정에 쓰지 않는다).
pub fn ole_date_to_unix_ms(d: f64) -> Option<i64> {
    const UNIX_EPOCH_OLE: f64 = 25_569.0;
    const Y2000_OLE: f64 = 36_526.0;
    if !d.is_finite() || d < Y2000_OLE || d > 2_958_465.0 {
        return None;
    }
    Some(((d - UNIX_EPOCH_OLE) * 86_400_000.0).round() as i64)
}

/// 지문(M-2 끝 문장 · 불변식 3): 경로 + 정의 전체. 상태·켜짐은 넣지 않는다(실행 중으로 바뀌는 것만으로 미리보기가 낡지 않게 — 켜기/끄기는
/// 이미 그 상태면 쓰지 않는다).
pub fn fingerprint(task: &RawTask) -> String {
    format!("{}\u{1}{:?}", task.path, task.def)
}

// ---- 변경 값 JSON (03 §4.1 — 경로·명령줄·XML 없음) ----

pub fn encode_state(state: TaskState) -> String {
    json::to_string(&Value::object([("state", Value::from(state.code()))]))
}

pub fn encode_requested(what: &str) -> String {
    json::to_string(&Value::object([("requested", Value::from(what))]))
}

pub fn encode_enabled(enabled: bool) -> String {
    json::to_string(&Value::object([("enabled", Value::from(enabled))]))
}

pub fn decode_enabled(s: &str) -> Option<bool> {
    json::parse(s).ok()?.get("enabled").and_then(Value::as_bool)
}

pub fn encode_task_state(enabled: bool, state: TaskState) -> String {
    json::to_string(&Value::object([("enabled", Value::from(enabled)), ("state", Value::from(state.code()))]))
}

pub fn encode_absent() -> String {
    json::to_string(&Value::object([("absent", Value::from(true))]))
}

pub fn encode_present() -> String {
    json::to_string(&Value::object([("present", Value::from(true))]))
}

/// SHA-256 16진 64소문자인가(`artifact_ref` · 보관 파일 이름).
pub fn valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// HRESULT → 기록 칸 글자(`0x%08X`).
pub fn hresult_text(hr: u32) -> String {
    format!("0x{hr:08X}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn me() -> Vec<String> {
        my_name_forms(Some(r"PC1\tester"), Some("PC1"))
    }

    fn sid(s: &str) -> Option<bool> {
        match s {
            "S-1-5-21-1-2-3-1001" => Some(true),
            "S-1-bad" => None,
            _ => Some(false),
        }
    }

    fn p(user: &str, group: &str) -> Principal {
        Principal { user_id: user.into(), group_id: group.into(), logon_type: Some(LOGON_INTERACTIVE_TOKEN), run_level: Some(RUNLEVEL_LUA) }
    }

    #[test]
    fn m2_owner_rules() {
        let names = me();
        assert_eq!(names, vec![r"PC1\tester".to_owned(), "tester".to_owned()]);
        assert_eq!(judge_owner(&p("S-1-5-21-1-2-3-1001", ""), &names, &sid), Owner::Mine);
        assert_eq!(judge_owner(&p("s-1-5-21-1-2-3-1001", ""), &names, &|_| Some(true)), Owner::Mine, "S-1- 접두는 대소문자 무시");
        assert_eq!(judge_owner(&p("S-1-5-21-9-9-9-1002", ""), &names, &sid), Owner::OtherAccount);
        assert_eq!(judge_owner(&p("S-1-bad", ""), &names, &sid), Owner::Unknown, "변환 실패 = 보기만");
        assert_eq!(judge_owner(&p(r"pc1\TESTER", ""), &names, &sid), Owner::Mine);
        assert_eq!(judge_owner(&p("Tester", ""), &names, &sid), Owner::Mine);
        assert_eq!(judge_owner(&p(r"BUILTIN\Users", ""), &names, &sid), Owner::OtherAccount);
        assert_eq!(judge_owner(&p("SYSTEM", ""), &names, &sid), Owner::OtherAccount);
        assert_eq!(judge_owner(&p("", ""), &names, &sid), Owner::Unknown, "빈 값 = 보기만");
        assert_eq!(judge_owner(&p("  ", ""), &names, &sid), Owner::Unknown);
        assert_eq!(judge_owner(&p("", "S-1-5-32-545"), &names, &sid), Owner::Group, "GroupId 만");
        assert_eq!(judge_owner(&p("S-1-5-21-1-2-3-1001", "Users"), &names, &sid), Owner::Group, "GroupId 가 있으면 보기만");
        assert_eq!(judge_owner(&p("tester@example.com", ""), &names, &sid), Owner::OtherAccount, "UPN 은 로컬 비교 형식이 아니다");
    }

    #[test]
    fn name_forms_only_add_the_bare_name_for_local_accounts() {
        assert_eq!(my_name_forms(Some(r"CORP\tester"), Some("PC1")), vec![r"CORP\tester".to_owned()]);
        assert!(my_name_forms(None, Some("PC1")).is_empty());
        assert!(my_name_forms(Some(""), Some("PC1")).is_empty());
    }

    #[test]
    fn paths() {
        assert!(is_microsoft_path(r"\Microsoft\Windows\X"));
        assert!(is_microsoft_path(r"\microsoft\x\y"), "소문자 폴더");
        assert!(!is_microsoft_path(r"\MicrosoftEdgeUpdateTaskUser"), "루트 작업 이름은 ③ 밖 — 의도");
        assert!(!is_microsoft_path(r"\Microsoft"), "루트의 `Microsoft` 라는 작업");
        assert!(is_root_task(r"\Mine") && !is_root_task(r"\Sub\Mine") && !is_root_task("\\") && !is_root_task("Mine"));
        assert_eq!((folder_of(r"\a\b\c"), folder_of(r"\x"), folder_of("")), (r"\a\b", "\\", "\\"));
    }

    fn exec(path: &str, args: &str) -> Action {
        Action::Exec { path: path.into(), arguments: args.into(), working_dir: String::new() }
    }

    fn def_with(actions: Vec<Action>) -> TaskDef {
        TaskDef { principal: p("S-1-5-21-1-2-3-1001", ""), actions, ..TaskDef::default() }
    }

    fn id(s: &str) -> Option<String> {
        Some(s.replace("%LOCALAPPDATA%", r"C:\Users\tester\AppData\Local"))
    }

    #[test]
    fn protection_sees_every_exec_and_locks_non_exec() {
        let ok = def_with(vec![exec(r"C:\Tools\backup.exe", "--quiet")]);
        assert_eq!(judge_protection(&ok, &id, None), StaticVerdict::Cleared);
        let second = def_with(vec![exec(r"C:\Tools\backup.exe", ""), exec(r"%LOCALAPPDATA%\AnthropicClaude\claude.exe", "")]);
        assert!(judge_protection(&second, &id, None).is_protected(), "두 번째 Exec 가 claude.exe");
        let com = def_with(vec![exec(r"C:\Tools\backup.exe", ""), Action::Other(5)]);
        assert_eq!(judge_protection(&com, &id, None), StaticVerdict::Protected(StaticReason::JudgementFailed), "ComHandler = 보호");
        assert_eq!(judge_protection(&def_with(vec![]), &id, None), StaticVerdict::Protected(StaticReason::JudgementFailed));
        let spaced = def_with(vec![exec(r"C:\Program Files\Zoom\bin\Zoom.exe", "")]);
        assert!(judge_protection(&spaced, &id, None).is_protected());
        let arg = def_with(vec![exec(r"C:\x\launcher.exe", r#"--run "C:\a b\node.exe""#)]);
        assert!(judge_protection(&arg, &id, None).is_protected(), "인자 속 node.exe");
        let shell = def_with(vec![exec("cmd", "/c x")]);
        assert!(judge_protection(&shell, &id, None).is_protected(), "셸 실행기");
        let failing_expand = def_with(vec![exec(r"C:\Tools\backup.exe", "")]);
        assert!(judge_protection(&failing_expand, &|_| None, None).is_protected(), "펼치기 실패 = 보호");
    }

    #[test]
    fn m3_delete_conditions() {
        let mut d = def_with(vec![exec(r"C:\Tools\a.exe", "")]);
        assert_eq!(delete_block_of(&d, r"\Mine"), None);
        // S-15 실측(2026-11-30, 시험 계정): 하위 폴더 작업은 보통 사용자가 다시 등록할 수 있다 → 삭제 허용
        assert_eq!(delete_block_of(&d, r"\Sub\Mine"), None);
        d.principal.logon_type = Some(LOGON_NONE);
        assert_eq!(delete_block_of(&d, r"\Mine"), None, "비어 있음");
        // S-15 실측: S4U 작업은 보통 사용자가 다시 등록할 수 없다(0x80070005) → 지우면 되돌릴 수 없으니 삭제 없음
        d.principal.logon_type = Some(LOGON_S4U);
        assert_eq!(delete_block_of(&d, r"\Mine"), Some(DeleteBlock::LogonType), "S4U");
        d.principal.logon_type = Some(LOGON_PASSWORD);
        assert_eq!(delete_block_of(&d, r"\Mine"), Some(DeleteBlock::LogonType));
        d.principal.logon_type = None;
        assert_eq!(delete_block_of(&d, r"\Mine"), Some(DeleteBlock::LogonType), "못 읽음 = 삭제 없음");
        d.principal.logon_type = Some(LOGON_INTERACTIVE_TOKEN);
        d.triggers.push(Trigger { kind: TRIGGER_BOOT, enabled: true, start: String::new(), end: String::new() });
        assert_eq!(delete_block_of(&d, r"\Mine"), Some(DeleteBlock::BootTrigger));
    }

    #[test]
    fn same_definition_ignores_uri_and_principal_spelling() {
        let mut a = def_with(vec![exec(r"C:\Tools\a.exe", "-x")]);
        a.uri = r"\Mine".into();
        let mut b = a.clone();
        b.uri = String::new();
        b.principal.user_id = r"PC1\tester".into();
        assert!(same_definition(&a, &b, true, true));
        assert!(!same_definition(&a, &b, true, false), "다시 읽은 주체가 내가 아니면 다르다");
        b.actions = vec![exec(r"C:\Tools\evil.exe", "-x")];
        assert!(!same_definition(&a, &b, true, true));
        let mut c = a.clone();
        c.principal.logon_type = Some(LOGON_NONE);
        assert!(same_definition(&a, &c, true, true), "비어 있음 = InteractiveToken 으로 등록");
        assert_eq!(register_logon(&c), LOGON_INTERACTIVE_TOKEN);
        c.principal.logon_type = Some(LOGON_S4U);
        assert_eq!(register_logon(&c), LOGON_S4U);
    }

    #[test]
    fn small_helpers() {
        assert_eq!(author_display("$(@%SystemRoot%\\x.dll,-1)"), (None, true));
        assert_eq!(author_display(r"PC1\tester"), (Some(r"PC1\tester"), false));
        assert_eq!(ole_date_to_unix_ms(25_569.0), None, "2000 앞 = 표시 안 함");
        assert_eq!(ole_date_to_unix_ms(36_526.0), Some(946_684_800_000));
        assert_eq!(ole_date_to_unix_ms(f64::NAN), None);
        assert!(valid_sha256_hex(&"a".repeat(64)) && !valid_sha256_hex(&"A".repeat(64)) && !valid_sha256_hex("ab"));
        assert_eq!(hresult_text(SCHED_E_TASK_DISABLED), "0x80041326");
        assert_eq!(TaskState::parse("running"), Some(TaskState::Running));
        assert_eq!(decode_enabled(&encode_enabled(false)), Some(false));
    }
}
