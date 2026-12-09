//! 안전 모드 (F-01.10, AC-04) 의 앱 쪽 — 판정 파일 보관·정상 종료 표식·해제·상태 조회·시작 기록.
//!
//! 판정 자체는 main.rs 가 DB 를 열기 전에 core `safemode` 로 한다. 여기서는 그 판정 파일을 받아 두고
//! 정상 종료(`mark_clean_exit`)와 해제(`clear_safe_mode` — 탈출구 ① 트레이, ② IF-09)에서 쓴다.

use super::{log, with};
use pcdeck_core::db::Database;
use pcdeck_core::event_log::{self, Actor, EventKind, EventRecord, Level};
use pcdeck_core::safemode::{self, SafeModeFile, StartOutcome};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// 안전 모드 판정 파일 (main.rs 가 시작 판정 직후 넣는다). 정상 종료 표식·해제가 쓴다.
static SAFE_FILE: OnceLock<SafeModeFile> = OnceLock::new();
static CLEAN_MARKED: AtomicBool = AtomicBool::new(false);

pub fn init_safemode(f: SafeModeFile) {
    let _ = SAFE_FILE.set(f);
}

/// 정상 종료 표식 — 실행 중 표식을 지우고 비정상 종료 카운터를 비운다(F-01.10). 여러 번 불려도 1번만.
/// 메시지 루프가 끝났을 때(main.rs)와 `WM_ENDSESSION`(로그오프·종료 — 돌아온 뒤 곧 끝날 수 있다)에서 부른다.
pub fn mark_clean_exit(reason: &str) {
    if CLEAN_MARKED.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Some(f) = SAFE_FILE.get() {
        match f.clean_exit(std::process::id()) {
            Ok(()) => log(&format!("safemode-clean-exit reason={reason}")),
            Err(e) => log(&format!("safemode-clean-exit-failed reason={reason} err={e}")),
        }
    }
}

/// 안전 모드 해제 (탈출구 ① 트레이 메뉴, ② IF-09 `safemode.clear` — R1-T5 대시보드 다리가 부른다).
/// 반환 = `Some(해제 전 안전 모드였나)`, 판정 파일을 못 쓰면 `None`. 이번 실행은 그대로이고 다음 시작에 막대가 나온다.
/// 03 §4.5 에 해제 kind 가 없어 `event_log` 에는 남기지 않는다(시험 모드 events.log 에만 — R1-T4 보고).
pub fn clear_safe_mode(source: &str) -> Option<bool> {
    let f = SAFE_FILE.get()?;
    match f.clear() {
        Ok(was) => {
            log(&format!("safemode-cleared source={source} was_active={was}"));
            with(|a| {
                a.safe_cleared = true;
                if was && let Some(t) = a.tray.as_mut() {
                    t.warn("pcdeck", crate::ui_text::text("native.tray.safe_off_balloon"));
                }
            });
            Some(was)
        }
        Err(e) => {
            log(&format!("safemode-clear-failed source={source} err={e}"));
            None
        }
    }
}

/// 진단 화면(R1-T5)용: 안전 모드 상태 (판정 파일 기준 — 해제했으면 `active=false`).
pub fn safe_mode_status() -> Option<safemode::Status> {
    SAFE_FILE.get().map(SafeModeFile::status)
}

/// 시작 판정 결과를 기록한다 (`run` 이 앱 상태를 만들기 전에, 화면 쪽 DB 연결로).
/// 안전 모드에 들어간 그 시작에서 1회 `safe_mode_entered`(03 §4.5), 시간 만료로 풀렸으면 events.log 한 줄.
pub(super) fn record_start(db: &Database, safe: Option<StartOutcome>) {
    // 안전 모드 진입 기록 (03 §4.5 safe_mode_entered — 들어간 그 시작에서 1회)
    if let Some(o) = safe.filter(|o| o.entered_now) {
        let rec = EventRecord::new(EventKind::SafeModeEntered, Level::Warn, Actor::System, pcdeck_core::now_ms())
            .detail("crashes_in_window", o.crashes_in_window as i64)
            .detail("window_sec", safemode::CRASH_WINDOW_MS / 1_000);
        match event_log::write(db.conn(), &rec) {
            Ok(id) => log(&format!("event_log id={id} kind=safe_mode_entered")),
            Err(e) => log(&format!("event_log-write-failed kind=safe_mode_entered err={e}")),
        }
    }
    if let Some(o) = safe.filter(|o| o.left_now.is_some()) {
        log(&format!("safemode-left-by-expiry reason={:?}", o.left_now));
    }
}
