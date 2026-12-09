//! 대시보드 "업데이트"(R6 S6 — `update.status`·`update.check`·`update.install`·`update.restart`, 코어 `ipc/update.rs`, 03 §5.10 "업데이트" 행·`[R6 S6]`).
//!
//! ## 손잡이와 길
//! 앱이 쥐는 업데이트 손잡이는 여기 하나다([`start`] — `app/startup.rs` 가 막대 뒤에 부른다, [`shutdown`] — 메시지 루프가 끝난 뒤 `app/shutdown.rs`).
//! 명령은 모두 **화면(UI) 스레드에서 짧게** 처리한다(손잡이 메서드는 잠금·메시지 하나뿐, 레지스트리 읽기는 값 둘) — 작업 스레드를 만들지 않는다.
//! 이 묶음은 대시보드 다리에만 있다(패널·기기 간 처리기·시험 제어에는 없다). 설치 파일 내려받기는 코어 작업 스레드가 하고, 끝나면 코어가
//! `notify` 로 주 창에 [`WM_APP_UPDATE`] 를 게시한다([`on_message`]).
//!
//! ## 설치기 시작 (SPEC-R6 §2.1·§2.6·§4.6)
//! `update.install` = ① 제안 중인 버전이면 내려받기 시작(`started`, [`WANT_INSTALL`] 켬) ② 준비가 끝나면(코어 상태 `ready`) 주 창 메시지에서 코어의
//! 준비 파일 핸들 API(`take_ready`)로 받아 `CreateProcessW`(절대 경로 `lpApplicationName` + 따옴표 명령줄 — `launch.rs`)로
//! `"<updates\pcdeck-setup-x.y.z.exe>" /update x.y.z` 를 시작 → 파일 핸들 닫기 → **앱 정상 종료**(트레이 [끝내기] 와 같은 `Action::Quit`).
//! 시작에 실패하면 종료하지 않는다 — 준비 파일은 [`HELD`] 에 쥐고 상태에 이유(`failed`·"설치기를 시작하지 못했습니다")를 보이며 [지금 설치] 를 다시
//! 누르면 같은 파일로 다시 시작한다(다시 내려받지 않는다). 설치기가 실행 중 pcdeck 을 닫고 파일을 바꾸는 일은 S5.
//! **목록의 어떤 필드도 실행하지 않는다**(F-00.15) — 시작하는 파일은 앱이 직접 내려받아 크기·SHA-256 을 두 번 대조한 `updates\` 의 파일뿐이다.
//! 대시보드를 닫으면 [`WANT_INSTALL`] 을 끈다(받는 동안 닫았다면 준비가 끝나도 설치기를 띄우지 않는다 — 다음에 열면 [지금 설치] 가 남아 있다).
//!
//! ## 다시 시작 배너 (N-18, SPEC-R6 §5)
//! 설치된 버전 = HKCU 제거 항목 `DisplayVersion`(운영 = `Software\Microsoft\Windows\CurrentVersion\Uninstall\pcdeck`, 시험 모드 = 환경 변수 [`ENV_TEST_HKCU`]
//! 의 시험 하위 키 `Software\pcdeck-test-…\Uninstall\pcdeck` — 없으면 읽지 않음 = "설치 정보 없음"). 실행 중 버전 = 빌드 상수. 판정은 코어
//! `ipc::update::judge`. `update.restart` 는 "정상 종료 → 그 뒤 설치 폴더의 `pcdeck.exe` 시작" 이라 계획([`RESTART_AFTER_EXIT`])만 세우고 종료 메시지를
//! 게시한다 — 새 프로세스는 `main.rs` 가 **단일 인스턴스 뮤텍스를 놓은 뒤** [`spawn_restart`] 로 시작한다(안 그러면 새 pcdeck 이 "이미 실행 중" 으로 끝난다).
//! 시작할 파일은 지금 실행 중인 `pcdeck.exe` 와 **같은 폴더**의 `pcdeck.exe`(제거 항목의 `InstallLocation` 과 같음을 확인한 폴더)뿐이다.
//!
//! 이 파일에는 네트워크 호출·삭제·프로세스 끝내기가 없다(업데이트 확인·내려받기는 코어 `update/fetch.rs` 한 곳).

use super::launch;
use crate::app::{self, Action, log, with};
use pcdeck_core::home::{DataHome, RunMode};
use pcdeck_core::ipc::Response;
use pcdeck_core::ipc::update::{InstallFacts, InstallView, StatusExtra, UpdateCommand, UpdateRequest, check_value, install_launch_value, install_value, judge, restart_value, status_value, unavailable};
use pcdeck_core::json::Value;
use pcdeck_core::update::Version;
use pcdeck_core::update::files::ReadyInstaller;
use pcdeck_core::update::service::{InstallRequest, UpdateHandle};
use pcdeck_core::update::state::State;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use windows::Win32::Foundation::{ERROR_SUCCESS, LPARAM, WPARAM};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_VALUE_TYPE, RRF_NOEXPAND, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::PCWSTR;

/// 업데이트 상태가 바뀜(wParam [`MSG_CHANGED`], 코어 작업 스레드 → 합침) 또는 종료 요청(wParam [`MSG_QUIT`]) — 주 창이 받는다.
pub const WM_APP_UPDATE: u32 = WM_APP + 14;
const MSG_CHANGED: usize = 0;
const MSG_QUIT: usize = 1;

/// 시험 모드의 제거 항목 위치(시험 HKCU 하위 키) 환경 변수. 운영 모드에서는 읽지 않는다.
pub const ENV_TEST_HKCU: &str = "PCDECK_TEST_HKCU";
const UNINSTALL_KEY_PROD: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\pcdeck";
const APP_EXE: &str = "pcdeck.exe";

static HANDLE: Mutex<Option<UpdateHandle>> = Mutex::new(None);
/// 시작할 때의 데이터 폴더(설치기 덧붙임 인자·실행 모드 판정에 쓴다).
static HOME: Mutex<Option<DataHome>> = Mutex::new(None);
/// 설치기 시작에 실패해 쥐고 있는 준비 파일(없으면 정상).
static HELD: Mutex<Option<ReadyInstaller>> = Mutex::new(None);
/// [지금 설치] 를 눌렀다 — 준비가 끝나면 설치기를 띄운다(대시보드를 닫으면 꺼진다).
static WANT_INSTALL: AtomicBool = AtomicBool::new(false);
/// 코어 알림 합침(같은 알림은 하나로).
static PENDING: AtomicBool = AtomicBool::new(false);

/// 정상 종료 뒤에 시작할 프로세스(다시 시작).
#[derive(Debug, PartialEq, Eq)]
pub struct RestartPlan {
    pub exe: PathBuf,
    pub args: Vec<String>,
}
static RESTART_AFTER_EXIT: Mutex<Option<RestartPlan>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 손잡이가 있으면 `f` 를 부른다(잠금 안 — `f` 는 짧게).
fn with_handle<R>(f: impl FnOnce(&UpdateHandle) -> R) -> Option<R> {
    lock(&HANDLE).as_ref().map(f)
}

/// 코어 작업 스레드 → 주 창 (합침).
fn notify() {
    if !PENDING.swap(true, Ordering::SeqCst) {
        post(MSG_CHANGED);
    }
}

fn post(kind: usize) {
    let main = app::main_hwnd();
    if main.is_invalid() {
        if kind == MSG_CHANGED {
            PENDING.store(false, Ordering::SeqCst);
        }
        return;
    }
    // SAFETY: 주 창 핸들에 메시지 하나를 게시한다(실패해도 해로운 일 없음 — 다음 알림·갱신이 다시 읽는다).
    unsafe {
        let _ = PostMessageW(Some(main), WM_APP_UPDATE, WPARAM(kind), LPARAM(0));
    }
}

/// 시작(막대 뒤, 안전 모드 아님 — `app/startup.rs`). 운영 모드 = 운영 시작, 시험 모드 = 시험 입구 또는 배포처 없음(코어 `start_app`).
pub fn start(home: &DataHome) {
    let enabled = with(|a| pcdeck_core::update::read_enabled(a.db.conn())).unwrap_or(false);
    *lock(&HOME) = Some(home.clone());
    match UpdateHandle::start_app(home, enabled, notify) {
        Ok(h) => {
            let source_set = h.status().source_set;
            log(&format!("update started mode={:?} enabled={enabled} source_set={source_set}", home.mode()));
            *lock(&HANDLE) = Some(h);
        }
        Err(e) => log(&format!("update-start-failed {e} — continuing without update checks")),
    }
}

/// 끝(메시지 루프 뒤 — `app/shutdown.rs`): 쥔 준비 파일·핸들을 놓고 작업 스레드를 멈춘다(요청이 진행 중이면 코어가 최대 3초).
pub fn shutdown() {
    WANT_INSTALL.store(false, Ordering::SeqCst);
    drop(lock(&HELD).take());
    let h = lock(&HANDLE).take();
    if let Some(h) = h {
        h.shutdown();
        log("update stopped");
    }
}

/// 대시보드가 닫힐 때: 받는 동안 닫았다면 준비가 끝나도 설치기를 띄우지 않는다.
pub(super) fn forget() {
    WANT_INSTALL.store(false, Ordering::SeqCst);
}

/// 설정 다시 읽기 뒤(`app/settings_apply.rs`, UI 스레드): 켬·끔을 작업 스레드에 반영하고 ack(IF-08 #3, 소비 모듈 `update`).
/// 저장된 값이 "적용 대기" 일 때만 ack 한다. 손잡이가 없으면(안전 모드·시작 실패) ack 하지 않는다 — 실제로 적용되지 않았다.
pub fn apply_setting(db: &mut pcdeck_core::db::Database) {
    use pcdeck_core::settings::{ApplyState, store};
    let Ok(entry) = store::entry(db.conn(), pcdeck_core::update::ENABLED_KEY) else { return };
    let on = entry.value == "1";
    let Some(()) = with_handle(|h| h.set_enabled(on)) else { return };
    if !on {
        // 끄면 준비 파일·제안이 코어에서 버려진다 — 우리가 쥔 준비 파일·설치 의사도 같이 놓는다
        WANT_INSTALL.store(false, Ordering::SeqCst);
        drop(lock(&HELD).take());
    }
    if entry.state == Some(ApplyState::Pending) {
        match pcdeck_core::update::ack_enabled(db.conn_mut(), on, pcdeck_core::now_ms()) {
            Ok(o) => log(&format!("setting-ack key={} effective={} outcome={o:?}", pcdeck_core::update::ENABLED_KEY, u8::from(on))),
            Err(_) => log(&format!("setting-ack-failed key={}", pcdeck_core::update::ENABLED_KEY)),
        }
    }
}

/// 주 창 `WM_APP_UPDATE`(UI 스레드, 앱 상태 빌림 밖).
pub fn on_message(kind: usize) {
    match kind {
        MSG_QUIT => app::perform(Action::Quit),
        _ => {
            PENDING.store(false, Ordering::SeqCst);
            if WANT_INSTALL.load(Ordering::SeqCst) && with_handle(|h| h.status().state == State::Ready) == Some(true) {
                // 사용자가 [지금 설치] 를 눌렀고 준비가 끝났다 — 설치기를 띄우고 종료 요청(실패하면 상태에 이유)
                let _ = launch_ready();
            }
        }
    }
}

// ---------------------------------------------------------------- 설치기 시작

/// 설치기 시작 인자 — 운영 = `/update <버전>` 뿐, 시험 입구가 있는 시험 빌드만 시험 위치 인자를 덧붙인다(코어 `installer_extra_args`).
fn installer_args(version: Version, home: &DataHome) -> Vec<String> {
    let mut args = vec!["/update".to_owned(), version.to_string()];
    args.extend(pcdeck_core::update::installer_extra_args(home));
    args
}

/// 준비 파일(코어가 쥐고 있던 것 또는 [`HELD`])로 설치기를 시작한다. 성공 = 파일 핸들을 닫고 종료 요청, 실패 = 파일을 [`HELD`] 에 쥐고 이유를 남긴다.
fn launch_ready() -> bool {
    WANT_INSTALL.store(false, Ordering::SeqCst);
    let held = lock(&HELD).take();
    let ready = match held.or_else(|| with_handle(UpdateHandle::take_ready).flatten()) {
        Some(r) => r,
        None => {
            log("update-install no-ready-file");
            return false;
        }
    };
    let home = lock(&HOME).clone();
    let args = home.as_ref().map(|h| installer_args(ready.version(), h)).unwrap_or_else(|| vec!["/update".to_owned(), ready.version().to_string()]);
    match launch::spawn(ready.path(), &args) {
        Ok(pid) => {
            log(&format!("update-install launched version={} pid={pid} → quit", ready.version()));
            drop(ready); // §4.6: 설치기를 시작한 뒤 핸들을 닫는다
            post(MSG_QUIT);
            true
        }
        Err(code) => {
            log(&format!("update-install launch-failed version={} win32={code} — not quitting", ready.version()));
            *lock(&HELD) = Some(ready);
            false
        }
    }
}

// ---------------------------------------------------------------- 설치된 버전 판정

fn wz(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 시험 HKCU 하위 키 모양 — `Software\pcdeck-test-<글자·숫자·-·_>` 한 단계(설치기·`--uninstall-cleanup` 과 같은 규칙).
fn test_hkcu_ok(s: &str) -> bool {
    const P: &str = r"Software\pcdeck-test-";
    s.len() > P.len() && s.len() <= 120 && s[..P.len()].eq_ignore_ascii_case(P) && s[P.len()..].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// 제거 항목 키 경로. 운영 모드 = 실제 위치, 시험 모드 = 환경 변수의 시험 키(없거나 모양이 틀리면 `None` = 읽지 않음 — 시험이 실제 제거 항목을 읽지 않는다).
fn uninstall_key(mode: RunMode, test_hkcu: Option<&str>) -> Option<String> {
    match mode {
        RunMode::Production => Some(UNINSTALL_KEY_PROD.to_owned()),
        RunMode::Test => test_hkcu.filter(|k| test_hkcu_ok(k)).map(|k| format!(r"{k}\Uninstall\pcdeck")),
    }
}

/// HKCU 아래 글자 값 하나(없거나 글자가 아니거나 2048 글자를 넘으면 `None`).
fn reg_string(key: &str, name: &str) -> Option<String> {
    let (k, n) = (wz(key), wz(name));
    let mut buf = vec![0u16; 2048];
    let mut len = (buf.len() * 2) as u32;
    let mut ty = REG_VALUE_TYPE::default();
    // SAFETY: 키·이름은 NUL 로 끝나는 UTF-16, 출력 버퍼·길이는 같은 지역 변수(RegGetValueW 문서: 길이는 바이트).
    let e = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_REG_SZ | RRF_NOEXPAND, Some(&mut ty), Some(buf.as_mut_ptr().cast()), Some(&mut len))
    };
    if e != ERROR_SUCCESS {
        return None;
    }
    let units = (len as usize / 2).min(buf.len());
    let end = buf[..units].iter().position(|&u| u == 0).unwrap_or(units);
    Some(String::from_utf16_lossy(&buf[..end]))
}

/// 지금 사실(레지스트리 값 둘 + 실행 파일 폴더).
fn read_facts() -> InstallFacts {
    let mode = lock(&HOME).as_ref().map_or(RunMode::Production, DataHome::mode);
    let test_hkcu = std::env::var(ENV_TEST_HKCU).ok();
    let running_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_string_lossy().into_owned()));
    match uninstall_key(mode, test_hkcu.as_deref()) {
        Some(key) => InstallFacts { installed_version: reg_string(&key, "DisplayVersion"), install_location: reg_string(&key, "InstallLocation"), running_dir },
        None => InstallFacts { installed_version: None, install_location: None, running_dir },
    }
}

fn running_version() -> Version {
    Version::parse(pcdeck_core::APP_VERSION).unwrap_or(Version(0, 0, 0))
}

fn view() -> InstallView {
    judge(running_version(), &read_facts())
}

// ---------------------------------------------------------------- 다시 시작

/// 다시 시작 계획 — 설치 폴더에서 실행 중이고 설치된 버전과 다를 때만, 지금 실행 중인 `pcdeck.exe` 와 같은 폴더의 `pcdeck.exe`.
fn plan_restart(view: &InstallView, running_dir: Option<&str>, mode: RunMode) -> Option<RestartPlan> {
    if !(view.placement == pcdeck_core::ipc::update::Placement::Here && view.restart_needed) {
        return None;
    }
    let exe = PathBuf::from(running_dir?).join(APP_EXE);
    if !exe.is_absolute() || !exe.is_file() {
        return None;
    }
    // 운영 모드 = 인자 없이(§2.6). 시험 모드 = 시험 인자를 그대로 물려준다(같은 데이터 폴더로 다시 뜨게)
    let args = if mode == RunMode::Test { std::env::args().skip(1).collect() } else { Vec::new() };
    Some(RestartPlan { exe, args })
}

/// 종료 뒤 시작할 프로세스를 꺼낸다(`main.rs` — 뮤텍스를 놓은 뒤).
pub fn take_restart() -> Option<RestartPlan> {
    lock(&RESTART_AFTER_EXIT).take()
}

/// 다시 시작 계획대로 시작한다(실패는 기록만 — 앱은 이미 끝났다).
pub fn spawn_restart(plan: &RestartPlan) {
    match launch::spawn(&plan.exe, &plan.args) {
        Ok(pid) => app::log(&format!("update-restart started pid={pid}")),
        Err(code) => app::log(&format!("update-restart failed win32={code}")),
    }
}

// ---------------------------------------------------------------- 명령

/// 다리(`bridge::route`)에서: 해석이 끝난 요청 → 응답 문자열(화면 스레드에서 바로).
pub fn reply(request: UpdateRequest) -> String {
    let id = request.id;
    match run(request.command) {
        Ok(v) => Response::ok(id, pcdeck_core::ipc::Payload::Storage(v)).to_json(),
        Err(e) => Response::error(Some(id), e).to_json(),
    }
}

fn run(command: UpdateCommand) -> Result<Value, pcdeck_core::error::CoreError> {
    if lock(&HANDLE).is_none() {
        return Err(unavailable());
    }
    match command {
        UpdateCommand::Status => {
            let extra = StatusExtra { launch_failed: lock(&HELD).is_some(), view: view() };
            with_handle(|h| status_value(&h.status(), &extra)).ok_or_else(unavailable)
        }
        UpdateCommand::Check => with_handle(|h| check_value(h.check_now())).ok_or_else(unavailable),
        UpdateCommand::Install { version } => install(&version),
        UpdateCommand::Restart => {
            let mode = lock(&HOME).as_ref().map_or(RunMode::Production, DataHome::mode);
            let facts = read_facts();
            let plan = plan_restart(&judge(running_version(), &facts), facts.running_dir.as_deref(), mode);
            let ok = plan.is_some();
            if let Some(plan) = plan {
                log(&format!("update-restart planned args={}", plan.args.len()));
                *lock(&RESTART_AFTER_EXIT) = Some(plan);
                post(MSG_QUIT);
            }
            Ok(restart_value(ok))
        }
    }
}

fn install(version: &str) -> Result<Value, pcdeck_core::error::CoreError> {
    // 설치기 시작에 한 번 실패해 준비 파일을 쥐고 있으면 그 파일로 다시 시작한다(다시 내려받지 않는다)
    let held_matches = lock(&HELD).as_ref().is_some_and(|r| r.version().to_string() == version);
    if held_matches {
        return Ok(install_launch_value(launch_ready()));
    }
    let r = with_handle(|h| h.install(version)).ok_or_else(unavailable)?;
    match r {
        InstallRequest::Started => {
            WANT_INSTALL.store(true, Ordering::SeqCst);
            Ok(install_value(r))
        }
        InstallRequest::Ready => Ok(install_launch_value(launch_ready())),
        _ => Ok(install_value(r)),
    }
}

/// 시험: 손잡이 자리·준비 파일 자리를 쓰는 단위 시험끼리 차례로(자리가 프로세스에 하나).
#[cfg(test)]
pub fn test_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    lock(&LOCK)
}

/// 시험: 손잡이·데이터 폴더 자리에 넣고 앞의 손잡이를 돌려받는다.
#[cfg(test)]
pub fn put_handle_for_test(h: Option<UpdateHandle>, home: Option<DataHome>) -> Option<UpdateHandle> {
    *lock(&HOME) = home;
    std::mem::replace(&mut *lock(&HANDLE), h)
}

/// 시험: 새 시험 모드 데이터 폴더(%TEMP% 아래 새 폴더 — R-018: 이 시험 묶음이 끝날 때 정리).
#[cfg(test)]
pub fn test_home(name: &str) -> DataHome {
    use pcdeck_core::home::{ENV_HOME, MapEnv, ProtectedRoots};
    let root = crate::test_dir::fresh_path("pcdeck-bin-unit-update", name);
    crate::test_dir::own(&root);
    std::fs::create_dir_all(&root).unwrap();
    DataHome::resolve(
        RunMode::Test,
        &MapEnv::default().with(ENV_HOME, root.as_os_str()),
        ProtectedRoots { production: std::env::temp_dir().join("pcdeck-bin-unit-fake-prod"), others: Vec::new(), broad: Vec::new() },
    )
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pcdeck_core::ipc::update::Placement;

    #[test]
    fn uninstall_key_per_mode() {
        assert_eq!(uninstall_key(RunMode::Production, None).as_deref(), Some(UNINSTALL_KEY_PROD));
        // 운영 모드는 환경 변수를 보지 않는다
        assert_eq!(uninstall_key(RunMode::Production, Some(r"Software\pcdeck-test-x")).as_deref(), Some(UNINSTALL_KEY_PROD));
        // 시험 모드: 환경 변수가 시험 하위 키일 때만, 아니면 읽지 않는다(실제 제거 항목 무접촉)
        assert_eq!(uninstall_key(RunMode::Test, Some(r"Software\pcdeck-test-s6-1")).as_deref(), Some(r"Software\pcdeck-test-s6-1\Uninstall\pcdeck"));
        for bad in [None, Some(""), Some(r"Software\Microsoft\Windows\CurrentVersion\Uninstall"), Some(r"Software\pcdeck-test-"), Some(r"Software\pcdeck-test-a\b"), Some(r"HKLM\Software\pcdeck-test-a"), Some("Software\\pcdeck-test-a\u{0}")] {
            assert_eq!(uninstall_key(RunMode::Test, bad), None, "{bad:?}");
        }
    }

    fn here(restart: bool) -> InstallView {
        InstallView { installed: Some(Version(0, 2, 0)), placement: Placement::Here, restart_needed: restart }
    }

    #[test]
    fn restart_plan_needs_the_install_folder_and_a_pcdeck_exe_there() {
        let dir = crate::test_dir::fresh_path("pcdeck-bin-unit-update", "restart");
        crate::test_dir::own(&dir); // 이 시험 묶음이 끝날 때 정리된다(R-018) — 시험 코드가 직접 지우지 않는다
        std::fs::create_dir_all(&dir).unwrap();
        let d = dir.to_string_lossy().into_owned();
        // 폴더에 pcdeck.exe 가 없으면 계획 없음
        assert_eq!(plan_restart(&here(true), Some(&d), RunMode::Production), None);
        std::fs::write(dir.join(APP_EXE), b"x").unwrap();
        let plan = plan_restart(&here(true), Some(&d), RunMode::Production).unwrap();
        assert_eq!((plan.exe.clone(), plan.args.clone()), (dir.join(APP_EXE), Vec::<String>::new()), "운영 모드는 인자 없이");
        // 배너 조건이 아니면(같은 버전·다른 폴더·설치 정보 없음) 계획 없음
        assert_eq!(plan_restart(&here(false), Some(&d), RunMode::Production), None);
        for placement in [Placement::Elsewhere, Placement::NoInfo] {
            let v = InstallView { installed: Some(Version(0, 2, 0)), placement, restart_needed: true };
            assert_eq!(plan_restart(&v, Some(&d), RunMode::Production), None, "{placement:?}");
        }
        assert_eq!(plan_restart(&here(true), None, RunMode::Production), None);
    }

    #[test]
    fn installer_args_are_update_and_the_version_only_without_the_test_entry() {
        let home = test_home("args");
        // 시험 입구가 없는 빌드(기본 기능)·시험 입구 폴더 없음 — 덧붙임 0
        assert_eq!(installer_args(Version(0, 2, 0), &home), ["/update", "0.2.0"]);
    }
}
