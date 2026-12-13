//! pcdeck 실행 파일 진입점 — 막대·펼침 패널·트레이·전역 단축키·알림 말풍선 (R1-T3·T4), 열 때만 뜨는 대시보드 (R1-T5, `dashboard/`).
//!
//! 시작 순서: 오류 대화 상자 끄기 → 인자 → 실행 모드·데이터 폴더 검사(core `home`, 시험 격리) →
//! Per-Monitor V2 → 단일 인스턴스 → (시험 모드) events.log → **안전 모드 판정**(core `safemode`, DB 보다 먼저) →
//! DB 열기(core) → 창·트레이·단축키·수집기 → 메시지 루프 → 정상 종료 표식.
//! 실패는 모달 창 없이 부모 콘솔(있으면)·events.log 에 남기고 0 이 아닌 코드로 끝난다.

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod agenda_ui;
mod app;
mod args;
mod bar;
mod calendar_ui;
mod claude_ui;
mod dashboard;
#[cfg(test)]
mod english_tests;
mod feed;
mod fullscreen;
mod gdi_draw;
mod gfx;
mod harness;
mod hotkey;
mod instance;
mod level_mark;
mod links;
mod media_ui;
mod modes_ui;
mod notify;
mod panel;
mod text;
mod theme;
mod tray;
mod ui_text;
/// 설치기 제거 ③ `--uninstall-cleanup`(R6 S5, SPEC-R6 §2.4) — 창·메시지 루프 없이 끝나는 별도 진입점이라 `app` 의 하위 모듈로
/// 엮지 않고 여기서 끌어 쓴다(파일 위치는 `app/` — 앱 진입 경로 모음).
#[path = "app/uninstall_cleanup.rs"]
mod uninstall_cleanup;
mod widgets_ui;
mod win;

/// 시험 임시 폴더 가드(R-018) — `pcdeck-core/tests/common/test_dir.rs` 한 파일을 단위 시험도 같이 쓴다(시험 빌드에만 있다).
#[cfg(test)]
#[path = "../../pcdeck-core/tests/common/test_dir.rs"]
mod test_dir;

/// 내부 설계 문서 읽기 도우미(R-044 ⓒ) — 같은 파일 한 개를 코어 시험·설치기와 함께 쓴다. 공개 소스 트리(내부 설계 문서 폴더 없음)에서는
/// 문서 대조 시험이 건너뛴다(시험 빌드에만 있다).
#[cfg(test)]
#[path = "../../pcdeck-core/tests/common/design_docs.rs"]
mod design_docs;

use pcdeck_core::db::Database;
use pcdeck_core::home::{DataHome, ProcessEnv, RunMode};
use pcdeck_core::safemode::SafeModeFile;

fn fail(msg: &str) -> i32 {
    win::attach_parent_console();
    eprintln!("pcdeck: {msg}");
    app::log(&format!("start-refused {msg}"));
    2
}

fn real_main() -> i32 {
    win::quiet_error_mode();
    let raw: Vec<String> = std::env::args().skip(1).collect();
    // 설치기 제거 ③(SPEC-R6 §2.4): 인자 검사·뮤텍스·훅 원복·자동 시작 값만 하고 끝난다 — 창·DB 시작 단계 전에 갈라진다.
    if uninstall_cleanup::requested(&raw) {
        return uninstall_cleanup::run(&raw);
    }
    let opts = match args::parse(&raw) {
        Ok(o) => o,
        Err(e) => return fail(&e.to_string()),
    };
    if opts.version {
        win::attach_parent_console();
        println!("pcdeck {}", pcdeck_core::APP_VERSION);
        return 0;
    }
    let mode = RunMode::detect(&raw, &ProcessEnv);
    if mode == RunMode::Production && (opts.test_harness || opts.wide_window || opts.test_crash || opts.test_real_providers) {
        return fail(
            "--test-harness, --test-wide-window, --test-crash and --test-real-providers can only be used in test mode (--test-mode + PCDECK_HOME)",
        );
    }
    let home = match DataHome::resolve_os(mode) {
        Ok(h) => h,
        Err(e) => return fail(&e.to_string()),
    };
    // 어떤 창보다 먼저 (매니페스트 없이 API 로 — SetProcessDpiAwarenessContext 문서).
    let dpi_aware = win::set_dpi_awareness();

    let key = instance::key_for(mode, home.root());
    let guard = match instance::acquire(&key) {
        Ok(instance::Acquire::First(g)) => g,
        Ok(instance::Acquire::AlreadyRunning) => {
            // 두 번째 실행은 안전 모드 표식을 건드리지 않는다(첫 실행의 표식이다).
            let sent = instance::signal_existing(&key);
            win::attach_parent_console();
            eprintln!("pcdeck: already running - signaled the existing bar (delivered={sent}).");
            return 0;
        }
        Err(code) => return fail(&format!("single-instance check failed (Win32 {code})")),
    };

    let logs = (mode == RunMode::Test).then(|| {
        let _ = std::fs::create_dir_all(home.root());
        harness::Logs::open(home.root(), opts.test_harness)
    });
    app::init_logs(logs);
    std::panic::set_hook(Box::new(|info| app::log(&format!("panic {info}"))));
    app::log(&format!(
        "start pid={} version={} mode={mode:?} argv={raw:?} dpi_awareness_set={dpi_aware}",
        std::process::id(),
        pcdeck_core::APP_VERSION
    ));

    // 안전 모드 판정 (F-01.10) — DB 를 열기 전에. 파일을 못 쓰면 판정만 쓰고 계속(보통 시작 쪽).
    let safe = match SafeModeFile::for_home(&home) {
        Ok(f) => {
            let (outcome, written) = f.start(pcdeck_core::now_ms(), std::process::id());
            if let Err(e) = written {
                app::log(&format!("safemode-state-write-failed err={e}"));
            }
            app::log(&format!("safemode-start {outcome:?}"));
            app::init_safemode(f);
            Some(outcome)
        }
        Err(e) => {
            app::log(&format!("safemode-file-refused err={e}"));
            None
        }
    };

    let db = match Database::open(&home, pcdeck_core::APP_VERSION, pcdeck_core::now_ms()) {
        Ok(d) => d,
        Err(e) => {
            // 제어된 실패는 비정상 종료로 세지 않는다(안전 모드로도 DB 는 고쳐지지 않는다).
            app::mark_clean_exit("db_open_failed");
            return fail(&e.to_string());
        }
    };
    app::log(&format!("db-open {:?}", db.report()));

    let code = app::run(opts, &home, db, dpi_aware, &key, safe);
    app::mark_clean_exit("main_loop_ended");
    drop(guard);
    // [다시 시작](R6 S6, N-18): 정상 종료가 끝나고 **단일 인스턴스 뮤텍스를 놓은 뒤에** 설치 폴더의 pcdeck.exe 를 시작한다
    if let Some(plan) = dashboard::update_job::take_restart() {
        dashboard::update_job::spawn_restart(&plan);
    }
    code
}

fn main() {
    std::process::exit(real_main());
}
