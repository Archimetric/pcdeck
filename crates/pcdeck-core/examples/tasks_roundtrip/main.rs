//! R12 실측용 시험 실행 파일 (SPEC-R12 §5 S-15 · AC-96·97 · §10 M-3 — 예약 작업 왕복) — **시험 전용 계정에서만** 돈다.
//!
//! 시험 기능 `test-real-hkcu` 로만 빌드된다(`Cargo.toml` `[[example]] required-features` — release 산출물에 없음, 기능 표식은
//! `tools/build_release.py` 의 `TEST_MARKERS` 의 `PCDECK_TEST_REAL_HKCU_BUILD` 그대로 — 새 기능 없음). **실행한 계정의 예약 작업을 실제로
//! 만들고 끄고 지우고 다시 등록한다** — 개발자 본인 계정으로 실행하지 않는다(RG5). 실행 장소는 R9 `winset_roundtrip`·R12 `startup_roundtrip`·
//! `apps_roundtrip` 과 같다(개발 노트북의 별도 표준 계정, 계정 확인 래퍼를 거쳐서만). 이 회차(R12-T2)에서는 **실행하지 않았다**.
//!
//! 순서(S-15 문안): ① 시험 계정이 자기 작업을 루트 `\` 에 등록(이 실행 파일이 XML 을 직접 만들어 `RegisterTask(TASK_CREATE, 빈 사용자·암호,
//! InteractiveToken)` — 제품에는 작업 만들기가 없다) ② 제품과 같은 길(`TasksService` + `WinTasksBackend`)로 끄기 → 켜기 → 삭제(보관) →
//! 되돌리기 미리보기 → 되돌리기 → 제품 비교(`same_definition`) ③ 실측 항목: 하위 폴더 등록·왕복(M-3 ⓒ), S4U 등록·왕복(M-3 ⓐ),
//! `TASK_VALIDATE_ONLY` 가 권한까지 보는지(부팅 트리거 XML — 관리자만 등록 가능 #3b — 을 검증만 했을 때 거부되는가, M-3 ⓓ).
//! 정규화 XML 바이트 비교는 시험 하네스(Python `xml.etree`, AC-97 — L-7)가 한다: 이 실행 파일은 원래·되돌린 `get_Xml` 을 인자 폴더에
//! `before-<단계>.xml`·`after-<단계>.xml`(UTF-16LE+BOM)로 남긴다.
//!
//! **만든 작업만 정리한다**: 이 실행이 만든 작업 경로를 기억해 두고, 끝날 때(실패·패닉 포함 — `Drop`) 남아 있는 것만 `DeleteTask`. 하위 폴더는
//! 이 실행이 만든 경우에만(처음에 없었고 비어 있을 때) 지운다. 다른 작업·폴더는 건드리지 않는다.
//!
//! 사용:
//!   tasks_roundtrip <빈 임시 폴더(절대 경로)>
//! 출력 = 단계마다 JSON 한 줄(`{step, ok, …}` — 다른 작업의 이름·경로는 넣지 않는다). 주 왕복이 실패하면 종료 코드 1, 인자가 틀리면 2.
//! DB·보관 폴더는 인자로 받은 임시 폴더에만 만든다(운영 DB 를 열지 않는다). 그 폴더는 실행한 쪽이 정리한다.

use pcdeck_core::db::Database;
use pcdeck_core::home::{DataHome, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::json::{self, Value};
use pcdeck_core::tools::tasks::backend::TasksBackend;
use pcdeck_core::tools::tasks::backend_win::WinTasksBackend;
use pcdeck_core::tools::tasks::model::same_definition;
use pcdeck_core::tools::tasks::{PreviewResult, TaskAction, TasksService};
use pcdeck_core::tools::tasks::vault;
use std::path::{Path, PathBuf};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::TaskScheduler::{
    ITaskFolder, ITaskService, TASK_CREATE, TASK_LOGON_INTERACTIVE_TOKEN, TASK_LOGON_S4U, TASK_LOGON_TYPE, TASK_VALIDATE_ONLY, TaskScheduler,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::BSTR;

const APP_VERSION: &str = "0.0.0-tasks-roundtrip";
const SUBFOLDER: &str = "pcdeck-s15";

fn line(pairs: Vec<(&str, Value)>) {
    println!("{}", json::to_string(&Value::object(pairs)));
}

fn fail(step: &str, why: &str, code: i32) -> ! {
    line(vec![("step", Value::from(step)), ("ok", Value::from(false)), ("why", Value::from(why))]);
    std::process::exit(code);
}

fn task_xml(logon: &str, boot: bool) -> String {
    let trigger = if boot {
        "<BootTrigger><Enabled>true</Enabled></BootTrigger>".to_owned()
    } else {
        "<TimeTrigger><StartBoundary>2099-01-01T00:00:00</StartBoundary><Enabled>true</Enabled></TimeTrigger>".to_owned()
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\
<RegistrationInfo><Author>pcdeck S-15</Author><Description>pcdeck S-15 roundtrip</Description></RegistrationInfo>\
<Triggers>{trigger}</Triggers>\
<Principals><Principal id=\"Author\"><LogonType>{logon}</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>\
<Settings><Enabled>true</Enabled><AllowStartOnDemand>true</AllowStartOnDemand><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy></Settings>\
<Actions Context=\"Author\"><Exec><Command>%windir%\\System32\\whoami.exe</Command></Exec></Actions>\
</Task>"
    )
}

/// 이 실행 파일만의 COM 손잡이(제품 뒷단과 별개 — 작업 만들기·정리·검증만 실측용으로).
struct Raw {
    svc: ITaskService,
}

impl Raw {
    fn open() -> windows::core::Result<Raw> {
        // SAFETY: 이 스레드의 MTA 초기화(끝에 CoUninitialize — main 끝), 작업 스케줄러 클래스, 빈 인자 넷 = 이 PC·지금 토큰.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let svc: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            let e = VARIANT::default();
            svc.Connect(&e, &e, &e, &e)?;
            Ok(Raw { svc })
        }
    }

    fn root(&self) -> windows::core::Result<ITaskFolder> {
        // SAFETY: 연결된 서비스의 루트 폴더.
        unsafe { self.svc.GetFolder(&BSTR::from("\\")) }
    }

    fn register(&self, path: &str, xml: &str, flags: i32, logon: TASK_LOGON_TYPE) -> Result<(), String> {
        let e = VARIANT::default();
        // SAFETY: 루트 폴더, 이 실행 파일이 만든 XML, 빈 사용자·암호·sddl.
        unsafe { self.root().and_then(|r| r.RegisterTask(&BSTR::from(path), &BSTR::from(xml), flags, &e, &e, logon, &e)) }
            .map(drop)
            .map_err(|err| format!("0x{:08X}", err.code().0 as u32))
    }

    fn exists(&self, path: &str) -> bool {
        // SAFETY: 루트 폴더에서 경로로 찾기(읽기).
        unsafe { self.root().and_then(|r| r.GetTask(&BSTR::from(path))) }.is_ok()
    }

    fn folder_exists(&self, name: &str) -> bool {
        // SAFETY: 루트 폴더에서 하위 폴더 찾기(읽기).
        unsafe { self.svc.GetFolder(&BSTR::from(format!("\\{name}").as_str())) }.is_ok()
    }

    fn delete_task(&self, path: &str) {
        // SAFETY: 이 실행이 만든 작업 경로만(정리 목록), flags 0.
        let _ = unsafe { self.root().and_then(|r| r.DeleteTask(&BSTR::from(path), 0)) };
    }

    fn delete_folder(&self, name: &str) {
        // SAFETY: 이 실행이 만든 빈 하위 폴더만(정리 목록), flags 0.
        let _ = unsafe { self.root().and_then(|r| r.DeleteFolder(&BSTR::from(name), 0)) };
    }
}

/// 만든 것만 정리(끝날 때·패닉 포함).
struct Cleanup<'a> {
    raw: &'a Raw,
    tasks: Vec<String>,
    folder_created: bool,
}

impl Drop for Cleanup<'_> {
    fn drop(&mut self) {
        for t in &self.tasks {
            if self.raw.exists(t) {
                self.raw.delete_task(t);
            }
        }
        if self.folder_created {
            self.raw.delete_folder(SUBFOLDER);
        }
        line(vec![("step", Value::from("cleanup")), ("tasks", Value::from(i64::try_from(self.tasks.len()).unwrap_or(0))), ("folder", Value::from(self.folder_created))]);
    }
}

fn write_xml(dir: &Path, name: &str, xml: &str) {
    let _ = std::fs::write(dir.join(name), vault::encode(xml));
}

/// 제품 길 왕복: 끄기 → 켜기 → 삭제(보관) → 미리보기 → 되돌리기 → 비교. 돌려주는 값 = 성공했나.
fn product_round_trip(step: &str, dir: &Path, path: &str) -> bool {
    let env = MapEnv::default().with("PCDECK_HOME", dir.as_os_str());
    let Ok(roots) = ProtectedRoots::from_os() else { fail(step, "보호 폴더를 못 구함", 1) };
    let Ok(home) = DataHome::resolve(RunMode::Test, &env, roots) else { fail(step, "임시 폴더 검사 실패", 1) };
    let Ok(db) = Database::open(&home, APP_VERSION, pcdeck_core::now_ms()) else { fail(step, "DB 열기 실패", 1) };
    let backend = WinTasksBackend::new();
    let before = backend.xml(path).unwrap_or_default();
    write_xml(dir, &format!("before-{step}.xml"), &before);
    let svc = TasksService::new(backend, home.tasks_vault_dir());
    let now = pcdeck_core::now_ms;
    let Ok(v) = svc.list(db.conn(), now()) else { fail(step, "목록 실패", 1) };
    let Some((id, entry)) = v.tasks.iter().find(|(_, e)| e.task.path.eq_ignore_ascii_case(path)) else { fail(step, "만든 작업이 목록에 없음", 1) };
    let mut out = vec![
        ("step", Value::from(step)),
        ("mine", Value::from(entry.verdict.owner == pcdeck_core::tools::tasks::model::Owner::Mine)),
        ("actionable", Value::from(entry.verdict.actionable())),
        ("delete_allowed", Value::from(entry.verdict.delete_allowed())),
        ("delete_block", entry.verdict.delete_block.map_or(Value::Null, |b| Value::from(b.code()))),
    ];
    let res = |r: &Result<pcdeck_core::tools::tasks::ActionOutcome, pcdeck_core::error::CoreError>| match r {
        Ok(o) => Value::from(o.result.map_or("unchanged", |x| x.as_str())),
        Err(e) => Value::from(e.code.as_str()),
    };
    let off = svc.action(db.conn(), id, TaskAction::Disable, &v.preview_token, now());
    out.push(("disable", res(&off)));
    let on = svc.action(db.conn(), id, TaskAction::Enable, &v.preview_token, now());
    out.push(("enable", res(&on)));
    let del = svc.action(db.conn(), id, TaskAction::Delete, &v.preview_token, now());
    out.push(("delete", res(&del)));
    let mut ok = matches!(&del, Ok(o) if o.result.map(|r| r.as_str()) == Some("ok"));
    if let Ok(o) = &del
        && let Some(change) = o.change_id
    {
        match svc.revert_preview(db.conn(), change, now()) {
            Ok(PreviewResult::Ready(p)) => {
                out.push(("preview_actions", Value::from(i64::try_from(p.actions.len()).unwrap_or(0))));
                let r = svc.revert(db.conn(), change, Some(&p.preview_token), now());
                out.push(("revert", res(&r)));
                out.push(("revert_reason", r.as_ref().ok().and_then(|o| o.reason).map_or(Value::Null, Value::from)));
                ok = ok && matches!(&r, Ok(o) if o.result.map(|x| x.as_str()) == Some("ok"));
            }
            Ok(PreviewResult::Refused(o)) => {
                out.push(("revert", Value::from("refused")));
                out.push(("revert_reason", o.reason.map_or(Value::Null, Value::from)));
                ok = false;
            }
            Err(e) => {
                out.push(("revert", Value::from(e.code.as_str())));
                ok = false;
            }
        }
    }
    let backend = svc.backend();
    let after = backend.xml(path).unwrap_or_default();
    write_xml(dir, &format!("after-{step}.xml"), &after);
    let same = match (backend.parse_definition(&before), backend.parse_definition(&after)) {
        (Ok(a), Ok(b)) => {
            let mine = |d: &pcdeck_core::tools::tasks::model::TaskDef| {
                pcdeck_core::tools::tasks::model::judge_owner(&d.principal, &backend.my_names(), &|s| backend.sid_matches_me(s))
                    == pcdeck_core::tools::tasks::model::Owner::Mine
            };
            Some(same_definition(&a, &b, mine(&a), mine(&b)))
        }
        _ => None,
    };
    out.push(("same_definition", same.map_or(Value::Null, Value::from)));
    out.push(("ok", Value::from(ok && same == Some(true))));
    line(out);
    ok && same == Some(true)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(dir), None) = (args.first(), args.get(1)) else { fail("args", "사용: tasks_roundtrip <빈 임시 폴더>", 2) };
    let dir = PathBuf::from(dir);
    if !dir.is_absolute() {
        fail("args", "임시 폴더는 절대 경로", 2);
    }
    let raw = match Raw::open() {
        Ok(r) => r,
        Err(e) => fail("connect", &format!("0x{:08X}", e.code().0 as u32), 1),
    };
    let pid = std::process::id();
    let main_path = format!("\\pcdeck-s15-main-{pid}");
    let s4u_path = format!("\\pcdeck-s15-s4u-{pid}");
    let sub_path = format!("\\{SUBFOLDER}\\pcdeck-s15-sub-{pid}");
    let validate_path = format!("\\pcdeck-s15-validate-{pid}");
    let had_folder = raw.folder_exists(SUBFOLDER);
    let mut clean = Cleanup { raw: &raw, tasks: vec![main_path.clone(), s4u_path.clone(), sub_path.clone(), validate_path.clone()], folder_created: false };

    // ① 루트 등록(InteractiveToken) → 제품 왕복
    let reg = raw.register(&main_path, &task_xml("InteractiveToken", false), TASK_CREATE.0, TASK_LOGON_INTERACTIVE_TOKEN);
    line(vec![("step", Value::from("register_root")), ("ok", Value::from(reg.is_ok())), ("hresult", reg.as_ref().err().map_or(Value::Null, |h| Value::from(h.as_str())))]);
    let main_ok = reg.is_ok() && product_round_trip("root", &dir, &main_path);

    // ② S4U 등록 → 왕복(M-3 ⓐ 실측)
    let reg = raw.register(&s4u_path, &task_xml("S4U", false), TASK_CREATE.0, TASK_LOGON_S4U);
    line(vec![("step", Value::from("register_s4u")), ("ok", Value::from(reg.is_ok())), ("hresult", reg.as_ref().err().map_or(Value::Null, |h| Value::from(h.as_str())))]);
    if reg.is_ok() {
        product_round_trip("s4u", &dir, &s4u_path);
    }

    // ③ 하위 폴더 등록(M-3 ⓒ 실측) — 제품은 SUBFOLDER_REREGISTER_VERIFIED = 거짓이라 [삭제] 가 없다: 등록·재등록 가능 여부만 본다
    let reg = raw.register(&sub_path, &task_xml("InteractiveToken", false), TASK_CREATE.0, TASK_LOGON_INTERACTIVE_TOKEN);
    clean.folder_created = !had_folder && raw.folder_exists(SUBFOLDER);
    let mut sub = vec![("step", Value::from("subfolder")), ("register", Value::from(reg.is_ok())), ("hresult", reg.as_ref().err().map_or(Value::Null, |h| Value::from(h.as_str())))];
    if reg.is_ok() {
        let xml = WinTasksBackend::new().xml(&sub_path).unwrap_or_default();
        raw.delete_task(&sub_path);
        let again = raw.register(&sub_path, &xml, TASK_CREATE.0, TASK_LOGON_INTERACTIVE_TOKEN);
        sub.push(("deleted", Value::from(!raw.exists(&sub_path) || again.is_ok())));
        sub.push(("reregister", Value::from(again.is_ok())));
        sub.push(("reregister_hresult", again.err().map_or(Value::Null, Value::from)));
    }
    line(sub);

    // ④ TASK_VALIDATE_ONLY 가 권한까지 보는지(M-3 ⓓ 실측): 부팅 트리거 = 관리자만 등록(#3b). 검증만 성공하면 "형식 검사만" 으로 기록
    let boot_validate = raw.register(&validate_path, &task_xml("InteractiveToken", true), TASK_VALIDATE_ONLY.0, TASK_LOGON_INTERACTIVE_TOKEN);
    let boot_create = raw.register(&validate_path, &task_xml("InteractiveToken", true), TASK_CREATE.0, TASK_LOGON_INTERACTIVE_TOKEN);
    line(vec![
        ("step", Value::from("validate_only")),
        ("boot_validate_ok", Value::from(boot_validate.is_ok())),
        ("boot_validate_hresult", boot_validate.err().map_or(Value::Null, Value::from)),
        ("boot_create_ok", Value::from(boot_create.is_ok())),
        ("boot_create_hresult", boot_create.err().map_or(Value::Null, Value::from)),
        ("registered_by_validate", Value::from(false)),
    ]);

    drop(clean);
    // SAFETY: Raw::open 의 CoInitializeEx 와 짝(이 스레드).
    unsafe { CoUninitialize() };
    std::process::exit(if main_ok { 0 } else { 1 });
}
