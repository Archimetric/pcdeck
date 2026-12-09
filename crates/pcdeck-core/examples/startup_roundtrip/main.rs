//! R12 실측용 시험 실행 파일 (SPEC-R12 §5 S-19 · AC-86·87) — **시험 전용 계정에서만** 돈다.
//!
//! 시험 기능 `test-real-hkcu` 로만 빌드된다(`Cargo.toml` `[[example]] required-features` — release 산출물에 없음, 기능 표식은
//! `tools/build_release.py` 의 `TEST_MARKERS`). **실행한 계정의 실제 HKCU 를 바꾼다** — 개발자 본인 계정으로 실행하지 않는다(RG5). 실행 장소는
//! R9 `winset_roundtrip` 과 같다(개발 노트북의 별도 표준 계정 `pcdeck-test`, 계정 확인 래퍼를 거쳐서만). 작업 관리자·설정 > 앱 > 시작 프로그램
//! 표시 대조(S-19 의 핵심)는 **대화형 로그인이 필요**해 개발자가 함께 한다 — 그때는 `--setup` → `--off` → (화면 확인) → `--on` → `--cleanup` 을 나눠 쓴다.
//!
//! 시험 항목: HKCU `Run` 의 값 `pcdeck-s19-probe` = `"C:\s19-probe-none\does-not-exist.exe"`(없는 파일 — 로그인 때 떠도 아무것도 실행되지
//! 않는다). 이 예제만 그 값을 만들고(`--setup`) 지운다(`--cleanup` — 이 예제가 만든 이름 하나만, `StartupApproved` 두 자리의 같은 이름 포함).
//! 제품 코드(서비스)는 `StartupApproved` 의 첫 바이트만 바꾼다(지우지 않음).
//!
//! 사용:
//!   startup_roundtrip <빈 임시 폴더(절대 경로)>   전체 왕복: setup → 목록 → 끄기 → 다시 읽기 → 되돌리기 → 다시 읽기 → cleanup
//!   startup_roundtrip --setup | --cleanup          시험 항목 만들기 / 지우기
//!   startup_roundtrip --off <임시 폴더> | --on <임시 폴더>   서비스로 시험 항목 끄기/켜기(제품과 같은 길)
//!   startup_roundtrip --status                     시험 항목 상태(첫 바이트·길이만)
//! 출력 = 단계마다 JSON 한 줄(단계·결과·첫 바이트·길이 — 다른 항목의 이름·명령줄·경로는 넣지 않는다). 기대와 다르면 종료 코드 1.
//! DB 는 인자로 받은 임시 폴더에만 만든다(운영 DB 를 열지 않는다). 그 폴더는 실행한 쪽이 정리한다.

use pcdeck_core::db::Database;
use pcdeck_core::home::{DataHome, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::json::{self, Value};
use pcdeck_core::tools::startup::StartupService;
use pcdeck_core::tools::startup::backend::StartupBackend;
use pcdeck_core::tools::startup::backend_win::WinStartupBackend;
use pcdeck_core::tools::startup::model::{ApprovedSlot, Location};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};
use windows::core::PCWSTR;

const PROBE: &str = "pcdeck-s19-probe";
const PROBE_COMMAND: &str = r#""C:\s19-probe-none\does-not-exist.exe""#;
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const APPROVED_FOLDER: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";
const APP_VERSION: &str = "0.0.0-startup-roundtrip";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn line(pairs: Vec<(&str, Value)>) {
    println!("{}", json::to_string(&Value::object(pairs)));
}

fn setup() -> bool {
    let data: Vec<u8> = wide(PROBE_COMMAND).iter().flat_map(|u| u.to_le_bytes()).collect();
    let (sub, name) = (wide(RUN), wide(PROBE));
    // SAFETY: HKCU 아래 고정 경로·이름, REG_SZ 바이트(끝 NUL 포함).
    let rc = unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), PCWSTR(name.as_ptr()), REG_SZ.0, Some(data.as_ptr().cast()), data.len() as u32)
    };
    line(vec![("step", Value::from("setup")), ("ok", Value::from(rc == ERROR_SUCCESS)), ("os", Value::from(rc.0))]);
    rc == ERROR_SUCCESS
}

fn cleanup() -> bool {
    let mut ok = true;
    for path in [RUN, APPROVED_RUN, APPROVED_FOLDER] {
        let (sub, name) = (wide(path), wide(PROBE));
        // SAFETY: HKCU 아래 고정 경로의 이 예제가 만든 이름 하나만 지운다.
        let rc = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), PCWSTR(name.as_ptr())) };
        let fine = rc == ERROR_SUCCESS || rc == ERROR_FILE_NOT_FOUND || rc.0 == 3;
        ok &= fine;
        line(vec![("step", Value::from("cleanup")), ("ok", Value::from(fine)), ("os", Value::from(rc.0))]);
    }
    ok
}

/// 시험 항목의 `StartupApproved\Run` 값(첫 바이트, 길이). 값이 없으면 `None`.
fn probe_bytes() -> Option<(u8, usize)> {
    let values = WinStartupBackend.approved_values(ApprovedSlot::HkcuRun).ok()?;
    values.into_iter().find(|(n, _)| n.eq_ignore_ascii_case(PROBE)).map(|(_, v)| (v.data.first().copied().unwrap_or(0), v.data.len()))
}

fn status() -> bool {
    let b = probe_bytes();
    line(vec![
        ("step", Value::from("status")),
        ("present", Value::from(b.is_some())),
        ("first_byte", b.map_or(Value::Null, |(f, _)| Value::from(i64::from(f)))),
        ("len", b.map_or(Value::Null, |(_, l)| Value::from(l as i64))),
    ]);
    true
}

fn open_db(dir: &str) -> Option<Database> {
    let env = MapEnv::default().with("PCDECK_HOME", dir);
    let home = DataHome::resolve(RunMode::Test, &env, ProtectedRoots::from_os().ok()?).ok()?;
    Database::open(&home, APP_VERSION, pcdeck_core::now_ms()).ok()
}

/// 서비스로 시험 항목을 켜거나 끈다. 반환 = (성공, 변경 행 id).
fn switch(svc: &StartupService<WinStartupBackend>, db: &Database, enable: bool) -> (bool, Option<i64>) {
    let Ok(view) = svc.list(pcdeck_core::now_ms()) else { return (false, None) };
    let Some((id, _)) = view.items.iter().find(|(_, e)| e.location == Location::HkcuRun && e.value_name == PROBE) else {
        line(vec![("step", Value::from("find")), ("ok", Value::from(false))]);
        return (false, None);
    };
    let r = svc.set(db.conn(), id, enable, &view.preview_token, pcdeck_core::now_ms());
    let (ok, change) = match &r {
        Ok(o) => (o.unchanged || o.result.is_some_and(|x| x.as_str() == "ok"), o.change_id),
        Err(_) => (false, None),
    };
    let b = probe_bytes();
    line(vec![
        ("step", Value::from(if enable { "on" } else { "off" })),
        ("ok", Value::from(ok)),
        ("error", r.as_ref().err().map_or(Value::Null, |e| Value::from(e.code.as_str()))),
        ("first_byte", b.map_or(Value::Null, |(f, _)| Value::from(i64::from(f)))),
        ("len", b.map_or(Value::Null, |(_, l)| Value::from(l as i64))),
    ]);
    (ok, change)
}

fn switch_only(dir: &str, enable: bool) -> i32 {
    let Some(db) = open_db(dir) else {
        eprintln!("임시 DB 를 만들지 못했습니다(절대 경로·보호되지 않은 폴더인지 확인)");
        return 2;
    };
    let svc = StartupService::new(WinStartupBackend);
    i32::from(!switch(&svc, &db, enable).0)
}

fn roundtrip(dir: &str) -> i32 {
    let Some(db) = open_db(dir) else {
        eprintln!("임시 DB 를 만들지 못했습니다(절대 경로·보호되지 않은 폴더인지 확인)");
        return 2;
    };
    if !setup() {
        return 1;
    }
    let svc = StartupService::new(WinStartupBackend);
    let before = probe_bytes();
    let (off_ok, change) = switch(&svc, &db, false);
    let off_bytes = probe_bytes();
    let off_expected = off_bytes.is_some_and(|(f, l)| f == 0x03 && before.map_or(l == 12, |(_, bl)| bl == l));
    let reverted = change.and_then(|c| svc.revert(db.conn(), c, pcdeck_core::now_ms()).ok());
    let after = probe_bytes();
    let back_expected = after.is_some_and(|(f, _)| f == 0x02);
    line(vec![
        ("step", Value::from("revert")),
        ("ok", Value::from(reverted.as_ref().is_some_and(|o| o.result.is_some_and(|x| x.as_str() == "ok")))),
        ("first_byte", after.map_or(Value::Null, |(f, _)| Value::from(i64::from(f)))),
    ]);
    let cleaned = cleanup();
    let pass = off_ok && off_expected && back_expected && cleaned;
    line(vec![("summary", Value::from(true)), ("pass", Value::from(pass))]);
    i32::from(!pass)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.as_slice() {
        [f] if f == "--setup" => i32::from(!setup()),
        [f] if f == "--cleanup" => i32::from(!cleanup()),
        [f] if f == "--status" => i32::from(!status()),
        [f, dir] if f == "--off" => switch_only(dir, false),
        [f, dir] if f == "--on" => switch_only(dir, true),
        [dir] if !dir.starts_with("--") => roundtrip(dir),
        _ => {
            eprintln!("사용: startup_roundtrip <빈 임시 폴더> | --setup | --cleanup | --status | --off <임시 폴더> | --on <임시 폴더>");
            2
        }
    };
    std::process::exit(code);
}
