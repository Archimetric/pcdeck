//! `pcdeck-setup.exe` — pcdeck 자체 설치기 (원장 R-008 R6 조각 S5, 계약 = `docs/r6/SPEC-R6.md` §1·§2).
//!
//! 사용자 단위 설치(관리자 권한 0): `%LOCALAPPDATA%\Programs\pcdeck\` 에 `pcdeck.exe`·`pcdeck-hook.exe`·`pcdeck-setup.exe`·
//! `install-manifest.json` 과 면책·개인정보·이용 조건 문서 셋(`DISCLAIMER.txt`·`PRIVACY.txt`·`TERMS.txt`, R13 T-B5)·라이선스 원문(`LICENSE.txt`, R-044)만 둔다.
//! HKCU 제거 항목·시작 메뉴 바로 가기·(선택) 자동 시작 값. 데이터 폴더는 읽지도 쓰지도 않는다.
//! 화면 언어 = Windows 표시 언어(`lang.rs`), 색 = 앱의 테마 표(`theme.rs`), 문구 = 두 언어 표(`text.rs`).
//!
//! 시작 순서(보안 — SPEC-R6 §2.6):
//! 1. **가장 먼저** `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)` — 이후 동적 적재 DLL 은 System32 에서만.
//!    정적 가져오기는 링크 인자 `/DEPENDENTLOADFLAG:0x800`(build.rs)이, `.local` 리디렉션은 매니페스트가 막는다.
//! 2. Windows 오류 대화 상자 끔.
//! 3. 인자(§2.1 — 거부 = 종료 코드 3). 4. 위치(운영 = 알려진 폴더·HKCU / 시험 기능 = 시험 위치).
//! 5. 토큰: 상승(관리자) 또는 SYSTEM 이면 거부(종료 코드 3 `[R-3]`). 6. 설치기 동시 실행 막기(제거 임시 사본은 원본이 끝난 뒤에 잡는다).
//! 7. 창(ui) — 일은 작업 스레드(flow).
//!
//! 종료 코드: 0 성공 · 1 사용자가 취소 · 2 실패(이유 = 화면 + `%TEMP%\pcdeck-setup-<시각>.log`, 경로·사용자 이름 없음) ·
//! 3 인자 거부 · 4 다운그레이드 거부.

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod args;
mod docs;
mod docview;
mod flow;
mod fsops;
mod install;
mod lang;
mod log;
mod manifest;
mod payload;
mod proc;
mod reg;
mod sha256;
mod shortcut;
mod target;
mod text;
mod theme;
mod titlebar;
mod ui;
mod uninstall;
mod version;

/// 시험 임시 폴더 가드(R-018) — 코어 시험 도우미 한 파일을 같이 쓴다(시험 빌드에만 있다).
#[cfg(test)]
#[path = "../../pcdeck-core/tests/common/test_dir.rs"]
mod test_dir;

/// 내부 설계 문서 읽기 도우미(R-044 ⓒ) — 코어 시험 도우미 한 파일을 같이 쓴다. 공개 소스 트리(내부 설계 문서 폴더 없음)에서는
/// 문서 대조 시험이 건너뛴다(시험 빌드에만 있다).
#[cfg(test)]
#[path = "../../pcdeck-core/tests/common/design_docs.rs"]
mod design_docs;

use args::Command;
use std::ffi::OsString;
use version::Version;
use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode};
use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories};

fn main() {
    // SAFETY: 인자 없는 프로세스 전역 설정 두 개. 실패해도(아주 오래된 Windows) 계속 — 정적 가져오기는 링크 인자가 막는다.
    let dll_dirs = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) }.is_ok();
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    }
    log::line(format!("start dll_dirs_system32={dll_dirs}"));
    let (code, log_dir, always_log) = real_main();
    if code == 2 || always_log {
        if let Some(d) = log_dir {
            log::write(&d, code);
        }
    }
    std::process::exit(code);
}

/// 반환 = (종료 코드, 기록 폴더, 늘 기록할지).
fn real_main() -> (i32, Option<std::path::PathBuf>, bool) {
    let raw: Vec<OsString> = std::env::args_os().skip(1).collect();
    let fallback_log = Some(std::env::temp_dir());
    let parsed = match args::parse(&raw) {
        Ok(a) => a,
        Err(e) => {
            log::line(format!("args refused {e:?}"));
            return (3, fallback_log, false);
        }
    };
    let mut version = Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version(0, 0, 0));
    let mut auto = ui::Auto::default();
    let mut autostart_default = true;
    let mut continue_extra: Vec<String> = Vec::new();
    // 화면 언어 = Windows 표시 언어(설치 시점에는 pcdeck 설정이 없다 — SPEC-R13 D-5). 시험 기능 `/test-lang` 이 고정할 수 있다.
    let mut ui_lang = lang::detect();
    // 테마 = Windows 상태(고대비 → 시스템 색, 아니면 어두운). 시험 기능 `/test-theme` 이 고정할 수 있다(운영 빌드 = 항상 `None`).
    let mut forced_theme: Option<theme::Theme> = None;
    #[cfg(feature = "test-root")]
    let target = match &parsed.test {
        Some(t) => {
            if let Some(v) = t.version {
                version = v;
            }
            // 제거 임시 사본(`/uninstall-continue`)이 같은 언어·테마로 끝 화면을 그리도록 같은 인자를 넘긴다
            if let Some(l) = t.lang {
                ui_lang = l;
                continue_extra.extend(["/test-lang".to_owned(), l.code().to_owned()]);
            }
            if let Some(th) = t.theme {
                forced_theme = Some(th);
                continue_extra.extend(["/test-theme".to_owned(), th.code().to_owned()]);
            }
            auto = ui::Auto { confirm: t.auto, start: t.auto_start };
            autostart_default = !t.no_autostart;
            if t.auto {
                continue_extra.push("/test-auto".to_owned());
            }
            target::Target::test_place(&t.root, &t.reg)
        }
        None => target::Target::production(),
    };
    #[cfg(not(feature = "test-root"))]
    let target = target::Target::production();
    // 시험 기능이 없는 빌드에서는 위 값들을 바꾸는 줄이 없다 — `mut` 경고를 막는 빌림(동작 없음)
    let _ = (&mut version, &mut auto, &mut autostart_default, &mut continue_extra, &mut ui_lang, &mut forced_theme);
    lang::set_current(ui_lang);
    let target = match target {
        Ok(t) => t,
        Err(why) => {
            log::line(format!("target refused {why}"));
            return (3, fallback_log, false);
        }
    };
    #[cfg(feature = "test-root")]
    let always = target.test.is_some();
    #[cfg(not(feature = "test-root"))]
    let always = false;
    let log_dir = Some(target.log_dir.clone());
    log::line(format!("command {:?} version={version} lang={}", parsed.command, ui_lang.code()));

    let payload = payload::verified();
    if let Err(why) = payload {
        log::line(format!("payload {why}"));
    }
    let ctx = flow::Ctx { target: target.clone(), version, payload, continue_extra };
    let title = match parsed.command {
        Command::Uninstall | Command::UninstallContinue => text::TITLE_UNINSTALL.get(),
        Command::Update(_) => text::TITLE_UPDATE.get(),
        Command::Install => text::TITLE_INSTALL.get(),
    };
    let refuse = |lines: &[&str], code: i32| {
        let lines = lines.iter().map(|s| (*s).to_owned()).collect();
        ui::run(ctx.clone(), ui::Start::Message { title: title.to_owned(), lines, code }, auto, autostart_default, forced_theme)
    };

    if let Some(why) = proc::refused_token() {
        log::line(format!("token refused {why}"));
        return (refuse(&[text::ERR_TOKEN.get()], 3), log_dir, always);
    }
    if let Command::Update(v) = parsed.command {
        if v != version {
            log::line(format!("update version_mismatch asked={v}"));
            // 앱은 이 설치기를 띄운 뒤 스스로 끝났다 — 설치돼 있던 pcdeck 을 다시 띄운다(R-045, 화면 없이 3 그대로). 토큰 검사는 위에서
            // 통과했다. 다른 설치기가 돌고 있으면(잠금 실패) 그 설치기와 겹치지 않게 띄우지 않는다.
            match proc::setup_lock(&target.instance_key) {
                Some(_lock) => {
                    flow::restart_if_gone(&target);
                }
                None => log::line("update version_mismatch restart_skipped busy"),
            }
            return (3, log_dir, always);
        }
    }
    // 제거 임시 사본은 원본이 끝난 뒤 작업 스레드에서 잡는다(flow::uninstall_continue)
    let _lock = if parsed.command == Command::UninstallContinue {
        None
    } else {
        match proc::setup_lock(&target.instance_key) {
            Some(l) => Some(l),
            None => {
                log::line("busy another_setup");
                return (refuse(&[text::ERR_BUSY.get()], 2), log_dir, always);
            }
        }
    };
    if parsed.command == Command::Install && ctx.payload.is_err() {
        return (refuse(&[text::ERR_NO_PAYLOAD.get()], 2), log_dir, always);
    }
    let start = match parsed.command {
        Command::Install => ui::Start::InstallAsk,
        Command::Update(_) => ui::Start::Update,
        Command::Uninstall => ui::Start::UninstallAsk,
        Command::UninstallContinue => ui::Start::Continue,
    };
    let code = ui::run(ctx, start, auto, autostart_default, forced_theme);
    log::line(format!("exit {code}"));
    (code, log_dir, always)
}
