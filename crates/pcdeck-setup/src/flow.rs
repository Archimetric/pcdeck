//! 작업 스레드에서 도는 흐름 넷 — 설치(화면에서 [설치])·업데이트(`/update`)·제거 원본(`/uninstall` → [제거])·제거 임시 사본
//! (`/uninstall-continue`). 화면 스레드는 [`Outcome`] 만 받아 화면을 바꾼다(`ui`).
//!
//! 종료 코드(SPEC-R6 §2.1): 0 성공 · 1 사용자가 취소 · 2 실패 · 3 인자 거부 · 4 다운그레이드 거부.

use crate::install::{self, InstallError, Mode, Opts, Report};
use crate::log::line;
use crate::payload::Embedded;
use crate::proc::{self, Close, SpawnOpts};
use crate::target::Target;
use crate::text;
use crate::uninstall::{self, Finished, Stop};
use crate::version::Version;

/// 흐름에 필요한 것(화면 스레드가 만들어 작업 스레드로 복사해 넘긴다).
#[derive(Clone)]
pub struct Ctx {
    pub target: Target,
    pub version: Version,
    pub payload: Result<[Embedded; 2], &'static str>,
    /// 제거 임시 사본에 덧붙일 인자(시험 기능 자동 진행 — 운영 = 빈 목록)
    pub continue_extra: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum Outcome {
    Installed(Report),
    /// 업데이트 끝 + 새 pcdeck 시작(창을 스스로 닫는다)
    Updated,
    /// 제거 원본 끝 — 임시 사본에 넘김(창을 스스로 닫는다)
    HandedOff,
    /// 제거 끝(⑦) — (남긴 것, 격리 보관함 위치)
    Uninstalled(Finished, Option<Option<String>>),
    Failed { lines: Vec<String>, code: i32 },
}

fn failed(lines: &[&str], code: i32) -> Outcome {
    Outcome::Failed { lines: lines.iter().map(|s| (*s).to_owned()).collect(), code }
}

fn close_app(t: &Target, progress: &dyn Fn(String)) -> Result<(), Outcome> {
    if proc::mutex_exists(&t.mutex_name()) {
        progress(text::WORK_CLOSING.get().to_owned());
    }
    match proc::close_running(&t.mutex_name(), &t.main_title(), proc::CLOSE_WAIT) {
        Close::NotRunning => Ok(()),
        Close::Closed(n) => {
            line(format!("app_closed windows={n}"));
            Ok(())
        }
        Close::StillRunning(n) => {
            line(format!("app_still_running windows={n}"));
            Err(failed(&[text::ERR_CLOSE_APP.get()], 2))
        }
    }
}

fn install_core(ctx: &Ctx, mode: Mode, autostart: bool, progress: &dyn Fn(String)) -> Result<Report, Outcome> {
    let embedded = match ctx.payload {
        Ok(p) => p,
        Err(why) => {
            line(format!("payload refused {why}"));
            return Err(failed(&[text::ERR_NO_PAYLOAD.get()], 2));
        }
    };
    close_app(&ctx.target, progress)?;
    progress(text::WORK_INSTALL.get().to_owned());
    let files = install::payload_files(&embedded, crate::lang::current()).map_err(|e| {
        line(format!("read_self win32={e}"));
        failed(&[text::ERR_INSTALL.get(), text::ERR_LOG_HINT.get()], 2)
    })?;
    let (date, _) = crate::log::local_stamp();
    let opts = Opts { mode, autostart, version: ctx.version, install_date: date };
    install::run(&ctx.target, &files, &opts).map_err(|e: InstallError| {
        line(format!("install failed {}", e.code()));
        let first = if e.is_in_use() { text::ERR_RENAME.get() } else { text::ERR_INSTALL.get() };
        failed(&[first, text::ERR_LOG_HINT.get()], 2)
    })
}

/// 설치 화면 [설치] — `mode` 는 화면이 보인 판정(다운그레이드는 화면이 막는다).
pub fn install(ctx: &Ctx, mode: Mode, autostart: bool, progress: &dyn Fn(String)) -> Outcome {
    line(format!("flow install mode={mode:?} autostart={autostart}"));
    match install_core(ctx, mode, autostart, progress) {
        Ok(r) => Outcome::Installed(r),
        Err(o) => o,
    }
}

/// `/update <버전>` — 버전 일치는 시작할 때 확인했다(`main`). 다운그레이드면 4.
pub fn update(ctx: &Ctx, progress: &dyn Fn(String)) -> Outcome {
    let installed = install::detect(&ctx.target).version;
    let mode = install::mode_for(installed, ctx.version);
    line(format!("flow update mode={mode:?}"));
    if mode == Mode::Downgrade {
        return failed(&[&text::status_downgrade(&installed.map(|v| v.to_string()).unwrap_or_default())], 4);
    }
    if let Err(o) = install_core(ctx, mode, false, progress) {
        return o;
    }
    start_app(&ctx.target);
    Outcome::Updated
}

/// 새 `pcdeck.exe` 시작(§2.6 규칙 — 절대 경로·따옴표). 실패는 기록만(설치는 끝났다).
pub fn start_app(t: &Target) {
    let r = proc::spawn(&t.app_exe(), &t.app_start_args(), app_spawn_opts(t));
    line(format!("start_app ok={}", r.is_ok()));
}

/// 앱 시작 선택 사항: 환경 + **작업 폴더 = 설치 폴더**(R6 S8-FIX2 — 보안 검토 발견 3. 설치기가 내려받기 폴더 같은 곳에서 실행돼도 앱이
/// 그 폴더를 작업 폴더로 물려받지 않는다 — 작업 폴더 기준 상대 경로 적재·검색이 있어도 그 폴더를 보지 않게).
fn app_spawn_opts(t: &Target) -> SpawnOpts {
    SpawnOpts { env: t.app_env(), cwd: Some(t.install_dir.clone()), ..Default::default() }
}

fn stop_lines(s: &Stop) -> Outcome {
    line(format!("uninstall stopped {}", s.code()));
    match s {
        Stop::NotInstalled => failed(&[text::ERR_NOT_INSTALLED.get()], 2),
        Stop::CloseFailed => failed(&[text::ERR_CLOSE_APP.get()], 2),
        Stop::Cleanup(_) | Stop::Spawn(_) => failed(&[text::ERR_CLEANUP.get()], 2),
        Stop::AppMismatch => failed(&[text::ERR_APP_CHANGED.get(), text::ERR_MANIFEST.get()], 2),
        Stop::Manifest(_) | Stop::ManifestIo(_) | Stop::InstallDirReparse => failed(&[text::ERR_MANIFEST.get()], 2),
        Stop::Copy(_) => failed(&[text::ERR_UNINSTALL.get(), text::ERR_LOG_HINT.get()], 2),
    }
}

/// 제거 원본 ②~⑤.
pub fn uninstall(ctx: &Ctx, progress: &dyn Fn(String)) -> Outcome {
    let t = &ctx.target;
    let m = match uninstall::read_manifest(t) {
        Ok(m) => m,
        Err(s) => return stop_lines(&s),
    };
    if proc::mutex_exists(&t.mutex_name()) {
        progress(text::WORK_CLOSING.get().to_owned());
    }
    let qroot = match uninstall::close_and_cleanup(t, &m) {
        Ok(q) => q,
        Err(s) => return stop_lines(&s),
    };
    progress(text::WORK_UNINSTALL.get().to_owned());
    uninstall::remove_shortcut(t);
    match uninstall::spawn_continue(t, qroot.as_deref(), &ctx.continue_extra) {
        Ok(()) => Outcome::HandedOff,
        Err(s) => stop_lines(&s),
    }
}

/// 원본이 끝났을 때만 ⑥ 으로 간다(R6 S8-FIX2 — 보안 검토 발견 2). 핸들이 이상하면 3(인자 거부), 시한 안에 안 끝났으면 2 —
/// 어느 쪽이든 아무것도 지우지 않고 제거 항목도 남긴다(원본이 끝나기 전에 설치 파일을 지우면 사용 중인 파일을 건드리고, 사용자가
/// 사본을 직접 띄운 경우 훅 정리(③)를 건너뛴 채 지우게 된다).
pub(crate) fn parent_gate(waited: Result<bool, &'static str>) -> Result<(), Outcome> {
    match waited {
        Ok(true) => {
            line("continue parent_exited=true");
            Ok(())
        }
        Ok(false) => {
            line("continue parent_exited=false nothing_removed");
            Err(failed(&[text::ERR_UNINSTALL.get()], 2))
        }
        Err(why) => {
            line(format!("continue refused {why}"));
            Err(failed(&[text::ERR_UNINSTALL.get()], 3))
        }
    }
}

/// 제거 임시 사본 ⑥.
pub fn uninstall_continue(ctx: &Ctx, _progress: &dyn Fn(String)) -> Outcome {
    continue_after(ctx, || proc::wait_parent(uninstall::PARENT_WAIT))
}

/// ⑥ 본체 — 부모 대기는 설치 폴더 밖 확인 뒤에 한다. 시험이 대기 결과를 직접 줄 수 있게 함수로 받는다.
fn continue_after(ctx: &Ctx, wait: impl FnOnce() -> Result<bool, &'static str>) -> Outcome {
    let t = &ctx.target;
    // 사본은 설치 폴더 밖에서만 돈다(설치 폴더의 설치기를 직접 이 인자로 띄우면 자기 파일을 지우려 함)
    let here = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
    if here.as_deref().is_some_and(|d| d.to_string_lossy().eq_ignore_ascii_case(&t.install_dir.to_string_lossy())) {
        line("continue refused running_from_install_dir");
        return failed(&[text::ERR_UNINSTALL.get()], 3);
    }
    if let Err(o) = parent_gate(wait()) {
        return o;
    }
    let Some(_lock) = proc::setup_lock(&t.instance_key) else {
        line("continue busy");
        return failed(&[text::ERR_BUSY.get()], 2);
    };
    match uninstall::finish(t) {
        Ok(f) => Outcome::Uninstalled(f, uninstall::qroot_from_env()),
        Err(s) => stop_lines(&s),
    }
}

// `cfg(test)` 와 `cfg(feature)` 를 두 줄로 — 같은 뜻이다. 검사기(`check_hardcoded_text.py`)는 `#[cfg(test)]` 로 시작하는 항목만 시험으로 안다.
#[cfg(test)]
#[cfg(feature = "test-root")]
mod tests {
    use super::*;
    use crate::install::tests::{Place, drop_reg, file, place};
    use crate::install::{self, Mode, Opts};
    use crate::manifest::MANIFEST_NAME;
    use crate::reg;
    use crate::target::{APP_EXE, HOOK_EXE, SETUP_EXE};
    use std::time::Duration;

    fn installed(tag: &str) -> (Place, Ctx) {
        let (d, t) = place(tag);
        let o = Opts { mode: Mode::Fresh, autostart: false, version: Version(0, 1, 0), install_date: "20261120".into() };
        install::run(&t, &[file(APP_EXE, b"a1"), file(HOOK_EXE, b"h1"), file(SETUP_EXE, b"s1")], &o).unwrap();
        let ctx = Ctx { target: t, version: Version(0, 1, 0), payload: Err("none"), continue_extra: Vec::new() };
        (d, ctx)
    }

    fn untouched(t: &Target) {
        for n in [APP_EXE, HOOK_EXE, SETUP_EXE, MANIFEST_NAME] {
            assert!(t.install_dir.join(n).is_file(), "{n} 가 남아 있어야 한다");
        }
        assert_eq!(reg::get_sz(&t.uninstall_key, "DisplayName").unwrap().as_deref(), Some("pcdeck"), "제거 항목도 남긴다");
    }

    fn code_of(o: &Outcome) -> i32 {
        match o {
            Outcome::Failed { code, .. } => *code,
            other => panic!("실패여야 한다: {other:?}"),
        }
    }

    /// 발견 2: 의사 핸들(-1)·자기 자신 핸들·프로세스 아닌 값 → 종료 코드 3, 아무것도 안 지움.
    #[test]
    fn continue_refuses_pseudo_and_self_handles() {
        let (_d, ctx) = installed("f-badparent");
        let short = Duration::from_millis(50);
        let me = proc::Owned(
            unsafe {
                windows::Win32::System::Threading::OpenProcess(
                    windows::Win32::System::Threading::PROCESS_SYNCHRONIZE | windows::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION,
                    false,
                    windows::Win32::System::Threading::GetCurrentProcessId(),
                )
            }
            .unwrap(),
        );
        for raw in [usize::MAX, me.0.0 as usize, 0usize] {
            let o = continue_after(&ctx, || proc::wait_parent_handle(raw, short));
            assert_eq!(code_of(&o), 3, "raw={raw:#x}");
            untouched(&ctx.target);
        }
        // 환경 변수가 없거나 이상한 모양도 3
        assert_eq!(code_of(&continue_after(&ctx, || Err("parent_handle_missing"))), 3);
        untouched(&ctx.target);
        drop_reg(&ctx.target);
    }

    /// 발견 2: 시한 안에 안 끝난 부모 → 종료 코드 2, 아무것도 안 지움. 끝난 뒤에는 진행해 지운다(양성 대조).
    #[test]
    fn continue_proceeds_only_after_parent_exited() {
        let (_d, ctx) = installed("f-parent-timeout");
        let mut parent = proc::tests::short_lived_child(3);
        let o = continue_after(&ctx, || proc::wait_parent_handle(proc::tests::dup_of(&parent), Duration::from_millis(100)));
        assert_eq!(code_of(&o), 2);
        untouched(&ctx.target);
        assert!(crate::log::lines().iter().any(|l| l == "continue parent_exited=false nothing_removed"));

        parent.wait().unwrap(); // 스스로 끝날 때까지(끝내기 호출 없음)
        let o = continue_after(&ctx, || proc::wait_parent_handle(proc::tests::dup_of(&parent), Duration::from_secs(5)));
        match o {
            Outcome::Uninstalled(f, _) => assert!(f.left.is_empty() && f.registry_removed, "{f:?}"),
            other => panic!("끝난 부모면 진행해야 한다: {other:?}"),
        }
        assert!(!ctx.target.install_dir.join(APP_EXE).exists());
        drop_reg(&ctx.target);
    }

    /// 발견 3: 앱 시작 선택 사항의 작업 폴더 = 설치 폴더.
    #[test]
    fn app_starts_in_install_dir() {
        let (_d, ctx) = installed("f-cwd");
        let o = app_spawn_opts(&ctx.target);
        assert_eq!(o.cwd.as_deref(), Some(ctx.target.install_dir.as_path()));
        assert!(!o.env.is_empty());
        drop_reg(&ctx.target);
    }
}
