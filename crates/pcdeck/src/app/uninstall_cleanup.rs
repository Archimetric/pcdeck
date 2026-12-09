//! `pcdeck.exe --uninstall-cleanup` — 설치기 제거 ③ (SPEC-R6 §2.4 `[M-5]`·`[R-4]`, 03 N-21).
//!
//! 하는 일 두 가지(창·트레이·수집기·IPC·기기 간 경로 없음 — 메시지 루프를 돌지 않는다):
//! 1. pcdeck 이 넣은 Claude Code 훅 항목 제거 — F-04.3 코어 경로(`HookService` 미리보기 → 해제) 그대로. 미리보기 토큰은 이 명령
//!    안에서 발급·소모한다. 되돌림 기록(연결 때 데이터 폴더에 남긴 것)이 지금 파일과 맞으면 바이트 그대로 원복, 아니면 내용 동치
//!    원복(코어 규칙). "우리 것" = 지금 실행 중인 `pcdeck.exe` 옆 `pcdeck-hook.exe` 절대 경로와 정확히 같은 항목만. 다른 위치의
//!    pcdeck 항목(이전 위치 — 코어 `Legacy`)은 빼지 않는다: 이번 제거로 사라지는 실행 파일을 가리키지 않는다.
//! 2. 자동 시작 값 `HKCU\…\Run\pcdeck` 삭제 — **값의 데이터가 이 `pcdeck.exe` 경로(따옴표 있든 없든)와 같을 때만**. 남의 경로면 그대로.
//!
//! 규칙:
//! - 운영 모드: 인자는 `--uninstall-cleanup` **하나뿐**(다른 인자와 함께 오면 거부 — 종료 코드 3).
//! - 시험 모드(`--test-mode` + `PCDECK_HOME`): 시험 위치 인자만 더 받는다 — `--claude-home <폴더>`(가짜 Claude 홈, 코어가 실제
//!   `~/.claude` 와 겹치면 거부)·`--test-hkcu=Software\pcdeck-test-…`(자동 시작 값을 그 아래 `Run` 에서 찾음, **필수** — 시험이
//!   실제 Run 키를 건드릴 길이 없다).
//! - **단일 인스턴스 뮤텍스를 직접 잡은 뒤에만** 동작(못 잡으면 = pcdeck 이 실행 중 → 종료 코드 2).
//! - 결과는 종료 코드: 0 성공 · 2 실패(훅 제거 실패·뮤텍스·데이터 폴더·레지스트리) · 3 인자 거부. 표준 출력에 `reason=<이름>` 줄과
//!   (읽었으면) `quarantine_root=<값>` 줄 — 설치기 제거 마지막 화면 ⑦ 의 격리 보관함 위치(설정 값, 빈 값 = 정하지 않음).
//!
//! 이 모듈은 `crates/pcdeck/Cargo.toml` 에 적힌 기능 밖의 `Win32_System_Registry` 를 쓴다 — 코어가 같은 `windows` 크레이트에 켠
//! 기능이 통합돼 쓸 수 있다(S5-RESULT "명세 변경 제안" — 앱 Cargo.toml 에 명시 권고).

use crate::instance;
use pcdeck_core::claude::hookcfg::ident::HOOK_EXE_NAME;
use pcdeck_core::claude::hookcfg::{ClaudeHome, HookAction, HookError, HookPlan, HookService, HookServiceConfig, RealClaudeRoots};
use pcdeck_core::event_log::Level;
use pcdeck_core::home::{DataHome, ProcessEnv, RunMode};
use std::io::Write;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_VALUE_TYPE, RRF_NOEXPAND, RRF_RT_REG_SZ, RegCloseKey, RegDeleteValueW, RegGetValueW,
    RegOpenKeyExW,
};
use windows::core::PCWSTR;

pub const ARG: &str = "--uninstall-cleanup";
const ARG_TEST_HKCU: &str = "--test-hkcu";
const RUN_KEY_PROD: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "pcdeck";
/// 설치기 `uninstall.rs` 의 `QROOT_PREFIX` 와 같은 값
const QROOT_PREFIX: &str = "quarantine_root=";

/// 명령줄에 이 인자가 있는가(있으면 `main` 이 다른 시작 단계보다 먼저 이 모듈로 보낸다).
pub fn requested(raw: &[String]) -> bool {
    raw.iter().any(|a| a == ARG)
}

#[derive(Debug, PartialEq, Eq)]
struct Req {
    claude_home: Option<PathBuf>,
    test_hkcu: Option<String>,
}

/// 시험 HKCU 하위 키 모양 — `Software\pcdeck-test-<글자·숫자·-·_>` 한 단계.
fn test_hkcu_ok(s: &str) -> bool {
    const P: &str = r"Software\pcdeck-test-";
    s.len() > P.len()
        && s.len() <= 120
        && s[..P.len()].eq_ignore_ascii_case(P)
        && s[P.len()..].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn parse(raw: &[String], mode: RunMode) -> Result<Req, &'static str> {
    if mode == RunMode::Production {
        return if raw.len() == 1 && raw[0] == ARG { Ok(Req { claude_home: None, test_hkcu: None }) } else { Err("args_production") };
    }
    let mut req = Req { claude_home: None, test_hkcu: None };
    let (mut seen_arg, mut seen_mode) = (false, false);
    let mut it = raw.iter();
    while let Some(a) = it.next() {
        if a == ARG && !seen_arg {
            seen_arg = true;
        } else if a == "--test-mode" && !seen_mode {
            seen_mode = true;
        } else if (a == "--claude-home" || a.starts_with("--claude-home=")) && req.claude_home.is_none() {
            let v = match a.strip_prefix("--claude-home=") {
                Some(v) => v.to_owned(),
                None => it.next().cloned().ok_or("args_claude_home")?,
            };
            if v.is_empty() {
                return Err("args_claude_home");
            }
            req.claude_home = Some(PathBuf::from(v.trim_matches('"')));
        } else if let Some(v) = a.strip_prefix(ARG_TEST_HKCU).and_then(|r| r.strip_prefix('=')) {
            if req.test_hkcu.is_some() || !test_hkcu_ok(v) {
                return Err("args_test_hkcu");
            }
            req.test_hkcu = Some(v.to_owned());
        } else {
            return Err("args_test");
        }
    }
    if req.test_hkcu.is_none() {
        return Err("args_test_hkcu_missing");
    }
    Ok(req)
}

fn say(line: &str) {
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// 진입점. 반환 = 종료 코드.
pub fn run(raw: &[String]) -> i32 {
    let mode = RunMode::detect(raw, &ProcessEnv);
    let req = match parse(raw, mode) {
        Ok(r) => r,
        Err(why) => {
            say(&format!("reason={why}"));
            return 3;
        }
    };
    let home = match DataHome::resolve_os(mode) {
        Ok(h) => h,
        Err(_) => {
            say("reason=data_home");
            return 2;
        }
    };
    let key = instance::key_for(mode, home.root());
    let _guard = match instance::acquire(&key) {
        Ok(instance::Acquire::First(g)) => g,
        Ok(instance::Acquire::AlreadyRunning) => {
            say("reason=already_running");
            return 2;
        }
        Err(_) => {
            say("reason=mutex");
            return 2;
        }
    };
    let Ok(exe) = std::env::current_exe() else {
        say("reason=current_exe");
        return 2;
    };
    match remove_hooks(mode, req.claude_home.as_deref(), home.root(), &exe) {
        Ok(what) => say(&format!("reason=hooks_{what}")),
        Err(why) => {
            say(&format!("reason=hooks_failed_{why}"));
            return 2;
        }
    }
    let run_key = match &req.test_hkcu {
        Some(r) => format!(r"{r}\Run"),
        None => RUN_KEY_PROD.to_owned(),
    };
    match remove_run_value(&run_key, &exe) {
        Ok(what) => say(&format!("reason=run_{what}")),
        Err(e) => {
            say(&format!("reason=run_failed_win32_{e}"));
            return 2;
        }
    }
    if let Some(q) = quarantine_root(&home) {
        say(&format!("{QROOT_PREFIX}{q}"));
    }
    0
}

/// F-04.3 해제 경로. 반환 = 결과 이름(`no_claude_home`·`nothing`·코어 갈래 이름).
fn remove_hooks(mode: RunMode, explicit: Option<&Path>, data_root: &Path, exe: &Path) -> Result<&'static str, &'static str> {
    let real = RealClaudeRoots::from_os(&ProcessEnv).map_err(|_| "known_folder")?;
    let home = ClaudeHome::resolve(mode, explicit, &ProcessEnv, real).map_err(|_| "claude_home")?;
    if !home.dir().is_dir() {
        return Ok("no_claude_home"); // Claude 폴더가 없으면 넣은 항목도 없다(F-04.1)
    }
    let cfg = HookServiceConfig {
        home,
        data_dir: data_root.to_path_buf(),
        hook_exe: exe.with_file_name(HOOK_EXE_NAME),
        plan: HookPlan::r4_default().with_test_mode_arg(mode == RunMode::Test),
        managed_settings: None,
    };
    let svc = HookService::new(cfg).map_err(|e| e.code())?;
    let now = pcdeck_core::now_ms();
    let preview = match svc.preview(HookAction::Remove, false, now) {
        Ok(p) => p,
        Err(HookError::NoClaudeHome) => return Ok("no_claude_home"),
        Err(e) => return Err(e.code()),
    };
    if !preview.changes {
        return Ok("nothing");
    }
    let token = preview.token.ok_or("no_token")?;
    let mut log = |_: &'static str, _: Level| {};
    svc.remove(&token, now, &mut log).map(|o| o.result).map_err(|e| e.code())
}

fn wz(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 자동 시작 값이 이 실행 파일을 가리킬 때만 지운다. 반환 = `absent`·`foreign_kept`·`removed`.
fn remove_run_value(run_key: &str, exe: &Path) -> Result<&'static str, u32> {
    let (k, n) = (wz(run_key), wz(RUN_VALUE));
    let mut buf = vec![0u16; 2048];
    let mut len = (buf.len() * 2) as u32;
    let mut ty = REG_VALUE_TYPE::default();
    let e = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            PCWSTR(n.as_ptr()),
            RRF_RT_REG_SZ | RRF_NOEXPAND,
            Some(&mut ty),
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        )
    };
    if e == ERROR_FILE_NOT_FOUND || e.0 == 3 {
        return Ok("absent");
    }
    if e != ERROR_SUCCESS {
        return Err(e.0);
    }
    let units = (len as usize / 2).min(buf.len());
    let end = buf[..units].iter().position(|&u| u == 0).unwrap_or(units);
    let value = String::from_utf16_lossy(&buf[..end]);
    if !is_ours(&value, exe) {
        return Ok("foreign_kept");
    }
    let mut h = HKEY::default();
    let e = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), None, KEY_SET_VALUE, &mut h) };
    if e != ERROR_SUCCESS {
        return Err(e.0);
    }
    let d = unsafe { RegDeleteValueW(h, PCWSTR(n.as_ptr())) };
    unsafe {
        let _ = RegCloseKey(h);
    }
    if d == ERROR_SUCCESS || d == ERROR_FILE_NOT_FOUND { Ok("removed") } else { Err(d.0) }
}

/// 값의 데이터 = `"<exe>"` 또는 `<exe>`(대소문자 무시 — Windows 경로). 인자가 붙은 값은 우리 것으로 보지 않는다.
fn is_ours(value: &str, exe: &Path) -> bool {
    let exe = exe.display().to_string();
    let v = value.trim();
    let inner = v.strip_prefix('"').and_then(|r| r.strip_suffix('"')).unwrap_or(v);
    inner.eq_ignore_ascii_case(&exe)
}

/// 격리 보관함 위치(설정 `quarantine_root` — 빈 값 = 정하지 않음). DB 가 없으면 빈 값, 열지 못하면 `None`(모름).
fn quarantine_root(home: &DataHome) -> Option<String> {
    if !home.db_path().is_file() {
        return Some(String::new());
    }
    let db = pcdeck_core::db::Database::open(home, pcdeck_core::APP_VERSION, pcdeck_core::now_ms()).ok()?;
    let e = pcdeck_core::settings::store::entry(db.conn(), pcdeck_core::settings::defs::QUARANTINE_ROOT_KEY).ok()?;
    Some(e.value.chars().filter(|c| !c.is_control()).collect())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;
    use pcdeck_core::claude::hookcfg::HookAction;

    fn s(a: &[&str]) -> Vec<String> {
        a.iter().map(|x| (*x).to_owned()).collect()
    }

    /// 운영: 단독 인자만. 시험: 시험 위치 인자만 + `--test-hkcu` 필수.
    #[test]
    fn argument_rules() {
        assert!(requested(&s(&["--uninstall-cleanup"])));
        assert!(!requested(&s(&["--uninstall-cleanupx"])));
        assert_eq!(parse(&s(&[ARG]), RunMode::Production), Ok(Req { claude_home: None, test_hkcu: None }));
        for bad in [&[ARG, "--no-hotkeys"][..], &[ARG, ARG], &["--test-mode", ARG], &[ARG, "--claude-home=C:\\x"]] {
            assert!(parse(&s(bad), RunMode::Production).is_err(), "{bad:?}");
        }
        let ok = parse(&s(&[ARG, "--test-mode", r"--claude-home=C:\t\c h", r"--test-hkcu=Software\pcdeck-test-ab_1"]), RunMode::Test).unwrap();
        assert_eq!(ok.claude_home.as_deref(), Some(Path::new(r"C:\t\c h")));
        assert_eq!(ok.test_hkcu.as_deref(), Some(r"Software\pcdeck-test-ab_1"));
        assert_eq!(parse(&s(&[ARG, "--test-mode"]), RunMode::Test), Err("args_test_hkcu_missing"));
        for bad_key in [r"Software\Microsoft\Windows\CurrentVersion", r"Software\pcdeck-test-", r"Software\pcdeck-test-a\b", r"Software\pcdeck-test-a.."] {
            let arg = format!("{ARG_TEST_HKCU}={bad_key}");
            assert_eq!(parse(&s(&[ARG, "--test-mode", &arg]), RunMode::Test), Err("args_test_hkcu"), "{bad_key}");
        }
        assert_eq!(parse(&s(&[ARG, "--test-mode", r"--test-hkcu=Software\pcdeck-test-a", "--fake-data"]), RunMode::Test), Err("args_test"));
    }

    #[test]
    fn run_value_ownership() {
        let exe = Path::new(r"C:\Users\A B\AppData\Local\Programs\pcdeck\pcdeck.exe");
        assert!(is_ours(r#""C:\Users\A B\AppData\Local\Programs\pcdeck\pcdeck.exe""#, exe));
        assert!(is_ours(r"c:\users\a b\appdata\local\programs\pcdeck\PCDECK.EXE", exe));
        assert!(!is_ours(r#""C:\dev\pcdeck\target\release\pcdeck.exe""#, exe));
        assert!(!is_ours(r#""C:\Users\A B\AppData\Local\Programs\pcdeck\pcdeck.exe" --x"#, exe));
    }

    /// 시험 HKCU 하위 키에서만: 우리 값은 지우고 남의 값은 남긴다
    #[test]
    fn run_value_removed_only_when_ours() {
        let sub = format!(r"Software\pcdeck-test-appunit-{}", std::process::id());
        let run_key = format!(r"{sub}\Run");
        let exe = Path::new(r"C:\x y\pcdeck.exe");
        assert_eq!(remove_run_value(&run_key, exe), Ok("absent"));
        let set = |v: &str| {
            let out = std::process::Command::new("reg")
                .args(["add", &format!(r"HKCU\{run_key}"), "/v", RUN_VALUE, "/t", "REG_SZ", "/d", v, "/f"])
                .output()
                .unwrap();
            assert!(out.status.success());
        };
        set(r"C:\other\pcdeck.exe");
        assert_eq!(remove_run_value(&run_key, exe), Ok("foreign_kept"));
        set(r#""C:\x y\pcdeck.exe""#);
        assert_eq!(remove_run_value(&run_key, exe), Ok("removed"));
        assert_eq!(remove_run_value(&run_key, exe), Ok("absent"));
        let _ = std::process::Command::new("reg").args(["delete", &format!(r"HKCU\{sub}"), "/f"]).output();
    }

    /// 훅 원복 = 연결 때 남긴 되돌림 기록과 대조해 **바이트 그대로**(F-04.3) — 가짜 Claude 홈·가짜 데이터 폴더(실제 ~/.claude 무접촉)
    #[test]
    fn hooks_restored_byte_identical() {
        let d = TestDir::new("pcdeck-app-tests", "uninstall-hooks");
        let claude = d.path().join("claude");
        let data = d.path().join("data");
        std::fs::create_dir_all(&claude).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let original = b"{\r\n  \"theme\": \"dark\",\r\n  \"hooks\": {\"Stop\": [{\"hooks\": [{\"type\": \"command\", \"command\": \"echo mine\"}]}]}\r\n}\r\n";
        std::fs::write(claude.join("settings.json"), original).unwrap();
        let exe = d.path().join("inst").join("pcdeck.exe");
        // 연결(대시보드와 같은 코어 경로)
        let real = RealClaudeRoots::from_os(&ProcessEnv).unwrap();
        let home = ClaudeHome::resolve(RunMode::Test, Some(&claude), &ProcessEnv, real).unwrap();
        let svc = HookService::new(HookServiceConfig {
            home,
            data_dir: data.clone(),
            hook_exe: exe.with_file_name(HOOK_EXE_NAME),
            plan: HookPlan::r4_default().with_test_mode_arg(true),
            managed_settings: None,
        })
        .unwrap();
        let p = svc.preview(HookAction::Install, false, 1).unwrap();
        svc.install(&p.token.unwrap(), 1, &mut |_, _| {}).unwrap();
        let installed = std::fs::read(claude.join("settings.json")).unwrap();
        assert_ne!(installed, original);
        // 해제(이 모듈 경로)
        assert_eq!(remove_hooks(RunMode::Test, Some(&claude), &data, &exe), Ok("byte_identical"));
        assert_eq!(std::fs::read(claude.join("settings.json")).unwrap(), original);
        // 두 번째는 할 일 없음
        assert_eq!(remove_hooks(RunMode::Test, Some(&claude), &data, &exe), Ok("nothing"));
        // Claude 홈 폴더가 없으면 할 일 없음
        assert_eq!(remove_hooks(RunMode::Test, Some(&d.path().join("none")), &data, &exe), Ok("no_claude_home"));
        // 깨진 설정 파일 → 실패(설치기는 제거를 멈춘다 — M-5)
        std::fs::write(claude.join("settings.json"), b"{ broken").unwrap();
        assert!(remove_hooks(RunMode::Test, Some(&claude), &data, &exe).is_err());
    }
}
