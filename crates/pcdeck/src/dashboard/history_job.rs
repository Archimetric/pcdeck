//! 대시보드 "나의 기록"(R7 S7 — `history.series`·`history.export_csv`, 03 §5.10 "나의 기록" 행·`[R7 S7]`)이 닿는 곳.
//!
//! ## 길
//! | 단계 | 어디서 | 하는 일 |
//! |---|---|---|
//! | [`route`] | 화면 스레드(웹 메시지 처리 안) | 데이터 폴더·발표 모드를 앱 상태에서 짧게 읽어(`app::with`) 작업표를 만든다 — DB 는 여기서 읽지 않는다 |
//! | `history.series` | 대시보드 작업 스레드(`jobs.rs`) | 자기 DB 연결(`Database::open`)로 칸 묶음 질의 → 코어 `ipc::history::series_value` |
//! | `history.export_csv` ① | `jobs::submit` → [`park`] | 저장 대화상자가 필요한 작업은 스레드를 만들지 않고 맡겨 둔 뒤 대시보드 창에 `WM_DASH_REPLY` 를 보낸다 |
//! | ② | 화면 스레드(창 메시지 — 웹 메시지 처리 **밖**) | [`on_save_dialog`] 가 표준 저장 대화상자(`IFileSaveDialog`, 주인 = 대시보드 창)를 연다 |
//! | ③ | 대시보드 작업 스레드 | 고른 경로로 코어 `history::export::export` (임시 파일 → 이름 바꾸기) → 응답은 `WM_DASH_REPLY` 로 |
//!
//! **왜 창 메시지로 한 번 미루나**: WebView2 이벤트 처리기 안에서 모달 UI(중첩 메시지 루프)를 열면 재진입이라 지원되지 않는다
//! ("Threading model for WebView2 apps" — Reentrancy, learn.microsoft.com 대조 2026-11-19). 그래서 처리기는 작업표만 맡기고 끝나고,
//! 대화상자는 그 뒤 대시보드 창의 메시지에서 연다. 대화상자를 여는 동안 `DASH`·`app::with` 를 빌리지 않는다(그동안 `WM_SIZE`·
//! `WM_DASH_REPLY` 가 같은 창 처리기로 다시 들어온다).
//!
//! **저장 대화상자**(learn.microsoft.com `IFileDialog::SetOptions`·`FILEOPENDIALOGOPTIONS`·`IModalWindow::Show`·`SetFileTypes`(저장
//! 대화상자에서는 붙일 확장자를 정한다)·`SetFileTypeIndex`(1부터 세는 번호, 보이기 전에)·`SetDefaultExtension`·`IShellItem::GetDisplayName` 대조 2026-11-19): `CoCreateInstance(CLSID_FileSaveDialog, CLSCTX_INPROC_SERVER)` —
//! 대시보드 화면 스레드는 대시보드를 열 때 STA 로 초기화돼 있다(`dashboard::open`). `GetOptions` 에 `FOS_OVERWRITEPROMPT`(덮어쓰기 확인)·
//! `FOS_FORCEFILESYSTEM`(파일 시스템 항목만)·`FOS_PATHMUSTEXIST`·`FOS_NOREADONLYRETURN` 을 더한다. 취소는
//! `HRESULT_FROM_WIN32(ERROR_CANCELLED)` — 오류가 아니라 "취소" 응답. 경로 글자(`SIGDN_FILESYSPATH`)는 `CoTaskMemFree` 로 놓는다.
//! 경로는 기록·응답에 넣지 않는다(파일 이름만 응답에).
//!
//! **요약 내보내기(R6 S2)도 이 길을 쓴다**: 맡김([`park`])·대화상자([`on_save_dialog`])·`DIALOG_OPEN` 이 같고, 대화상자 제목·형식·기본 파일 이름만
//! 작업이 정한다([`SaveSpec`] — CSV 는 `HistoryJob::save_spec`, 요약은 `summary_job.rs`). 대화상자는 한 번에 하나 — 둘 중 하나가 열려 있으면 다른
//! 저장은 `BUSY`.
//!
//! **시험 전용 길**: 시험 제어 파일 명령 `dashboard history-save-path <파일>`([`set_test_save_path`] — 제어 파일은 시험 모드에만 있다)
//! 이 경로를 주면 대화상자 대신 그 경로를 쓴다(요약 저장도 같다). 쓸 때 데이터 폴더가 시험 모드인지 **한 번 더** 본다([`test_override_applies`]) —
//! 운영 모드 데이터 폴더면 무시하고 대화상자를 연다.

use super::bridge::ModeJob;
use super::{jobs, webview};
// 오류 글자는 기록에 한 줄·짧게(경로가 섞일 수 있는 DB 오류 글자는 앞 60자만 — 데이터 폴더는 시험·운영 공통 위치라 사용자 파일 경로가 아니다)
use super::job_util::log_short as short;
use crate::app;
use crate::win;
use pcdeck_core::db::Database;
use pcdeck_core::error::{CoreError, ErrorCode};
use pcdeck_core::history::export::{self, ExportOutcome};
use pcdeck_core::history::{Metric, Range, series};
use pcdeck_core::home::{DataHome, RunMode};
use pcdeck_core::ipc::history::{self as ipc_history, HistoryCommand, HistoryRequest, text};
use pcdeck_core::ipc::Response;
use pcdeck_core::json::Value;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::Win32::Foundation::{ERROR_CANCELLED, FILETIME, HWND, LPARAM, SYSTEMTIME, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, FileTimeToSystemTime, GetDynamicTimeZoneInformation, SystemTimeToFileTime,
    SystemTimeToTzSpecificLocalTimeEx,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_NOREADONLYRETURN, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FileSaveDialog, IFileSaveDialog, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{HSTRING, PCWSTR};

// 대화상자를 열라는 신호는 새 창 메시지를 만들지 않고 기존 `jobs::WM_DASH_REPLY`("대시보드에 처리할 일이 생겼다")를 쓴다 — 그 처리기가
// 응답을 내보낸 뒤 [`on_save_dialog`] 를 부른다(맡긴 것이 없으면 아무 일 없음). AC-66 ③ 의 보내는 메시지 목록을 늘리지 않는다.
use super::jobs::WM_DASH_REPLY;

/// 작업표에 든 나의 기록 작업.
pub struct HistoryJob {
    kind: Kind,
    home: DataHome,
}

enum Kind {
    Series { range: Range, metric: Option<Metric>, presentation: bool },
    /// `target` 이 없으면 아직 저장 위치를 고르기 전(대화상자 필요)
    Export { range: Range, target: Option<PathBuf> },
}

impl HistoryJob {
    pub fn name(&self) -> &'static str {
        match self.kind {
            Kind::Series { .. } => "history.series",
            Kind::Export { .. } => "history.export_csv",
        }
    }

    /// 저장 대화상자가 먼저 필요한가.
    pub fn needs_save_dialog(&self) -> bool {
        matches!(self.kind, Kind::Export { target: None, .. })
    }

    fn range(&self) -> Range {
        match self.kind {
            Kind::Series { range, .. } | Kind::Export { range, .. } => range,
        }
    }

    pub fn with_target_path(mut self, path: PathBuf) -> HistoryJob {
        if let Kind::Export { target, .. } = &mut self.kind {
            *target = Some(path);
        }
        self
    }

    /// 저장 대화상자의 이름·형식·기본 파일 이름(CSV).
    pub fn save_spec(&self, offset: &LocalOffset) -> SaveSpec {
        let now = pcdeck_core::now_ms();
        SaveSpec {
            mode: self.home.mode(),
            title: crate::ui_text::text("host.history_dialog_title"),
            filter_name: crate::ui_text::text("host.history_dialog_filter"),
            pattern: "*.csv",
            extension: "csv",
            default_name: export::default_file_name_at(self.range(), now, offset.minutes(now)),
        }
    }

    /// 작업 스레드에서: 자기 DB 연결로 읽고(내보내기면 쓰고) 응답 값을 만든다.
    pub fn run(self) -> Result<Value, CoreError> {
        let db = match Database::open(&self.home, pcdeck_core::APP_VERSION, pcdeck_core::now_ms()) {
            Ok(db) => db,
            Err(e) => {
                app::log(&format!("dashboard-history db-open-failed {}", short(&e.to_string())));
                return Err(ipc_history::read_error());
            }
        };
        let now = pcdeck_core::now_ms();
        match self.kind {
            Kind::Series { range, metric, presentation } => {
                let metrics: Vec<Metric> = metric.into_iter().collect();
                match series::query(db.conn(), range, &metrics, now, presentation) {
                    Ok(s) => Ok(ipc_history::series_value(&s)),
                    Err(e) => {
                        app::log(&format!("dashboard-history series-failed {}", short(&e.to_string())));
                        Err(ipc_history::read_error())
                    }
                }
            }
            Kind::Export { range, target: Some(target) } => {
                let offset = LocalOffset::new();
                let r = export::export(db.conn(), &self.home, range, now, &target, &|ms| offset.minutes(ms));
                match &r {
                    // 경로는 남기지 않는다 — 행 수·결과 이름만
                    Ok(o) => app::log(&format!(
                        "dashboard-history export ok range={} samples={} events={} truncated={}",
                        range.as_str(),
                        o.sample_rows,
                        o.event_rows,
                        o.truncated
                    )),
                    Err(e) => app::log(&format!("dashboard-history export-failed range={} code={}", range.as_str(), e.code())),
                }
                r.map(|o: ExportOutcome| ipc_history::export_value(Some(&o))).map_err(|e| ipc_history::export_error(&e))
            }
            Kind::Export { target: None, .. } => Ok(ipc_history::export_value(None)),
        }
    }
}

/// 앱 상태에서 (데이터 폴더, 발표 모드) — 화면 스레드에서만. 앱이 없거나 빌려져 있으면 `None`.
fn context() -> Option<(DataHome, bool)> {
    app::with(|a| (a.db.home().clone(), a.presentation_active))
}

fn unavailable(id: i64) -> String {
    Response::error(Some(id), CoreError::with_message(ErrorCode::LocalRefused, text::UNAVAILABLE)).to_json()
}

/// 다리(`bridge::route`)에서: 해석이 끝난 요청 → 작업표 또는 곧바로 보낼 응답.
pub fn route(request: HistoryRequest) -> Result<(i64, HistoryJob), String> {
    let id = request.id;
    let Some((home, presentation)) = context() else { return Err(unavailable(id)) };
    let kind = match request.command {
        HistoryCommand::Series { range, metric } => Kind::Series { range, metric, presentation },
        HistoryCommand::ExportCsv { range } => Kind::Export { range, target: None },
    };
    Ok((id, HistoryJob { kind, home }))
}

// ------------------------------------------------------------------------------------------------------ 저장 대화상자

/// 대화상자를 기다리는 작업 하나(한 번에 하나).
struct Parked {
    job: ModeJob,
    generation: u64,
    hwnd_raw: isize,
}

static PARKED: Mutex<Option<Parked>> = Mutex::new(None);
/// 대화상자를 지금 열고 있나(그동안 새 내보내기는 `BUSY`).
static DIALOG_OPEN: Mutex<bool> = Mutex::new(false);
/// 시험 전용 저장 경로(시험 제어 파일 명령으로만 정해진다).
static TEST_SAVE_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

fn lock<T>(m: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// `jobs::submit` 에서: 대화상자가 필요한 작업을 맡기고 창에 신호를 보낸다. 곧바로 보낼 응답이 있으면 돌려준다(이미 하나가 기다리는 중 = `BUSY`).
pub(super) fn park(job: ModeJob, generation: u64, hwnd_raw: isize) -> Option<String> {
    let busy = Response::error(Some(job.id_for_reply()), CoreError::with_message(ErrorCode::Busy, text::DIALOG_BUSY)).to_json();
    {
        let mut slot = lock(&PARKED);
        if slot.is_some() || *lock(&DIALOG_OPEN) {
            return Some(busy);
        }
        let failed = job.failed_reply();
        *slot = Some(Parked { job, generation, hwnd_raw });
        // SAFETY: 창 핸들은 세대로 걸러진다 — 이미 닫혀 있으면 PostMessageW 가 실패할 뿐이다.
        if unsafe { PostMessageW(Some(win::from_raw(hwnd_raw)), WM_DASH_REPLY, WPARAM(0), LPARAM(0)) }.is_err() {
            *slot = None;
            return Some(failed);
        }
    }
    None
}

/// 창이 닫힐 때(`dashboard::teardown`): 기다리던 작업을 버린다(응답을 받을 페이지가 없다).
pub(super) fn forget() {
    lock(&PARKED).take();
}

/// 시험 제어 파일 명령 `dashboard history-save-path <파일>` — 빈 값이면 해제.
pub(super) fn set_test_save_path(rest: &str) {
    let p = rest.trim();
    *lock(&TEST_SAVE_PATH) = if p.is_empty() { None } else { Some(PathBuf::from(p)) };
    app::log(&format!("dashboard-history test-save-path set={}", !p.is_empty()));
}

/// 시험 전용 경로를 이번 내보내기에 쓰는가 — 경로가 정해져 있고 **데이터 폴더가 시험 모드일 때만**(순수 — 시험 대상).
pub fn test_override_applies(mode: RunMode, override_path: Option<&Path>) -> bool {
    mode == RunMode::Test && override_path.is_some()
}

/// 창 메시지 `WM_DASH_REPLY` 처리 끝에서(화면 스레드, 웹 메시지 처리 밖): 대화상자를 열고 결과에 따라 작업 스레드로 넘기거나 응답한다.
pub(super) fn on_save_dialog(current_generation: Option<u64>) {
    let Some(parked) = lock(&PARKED).take() else { return };
    if current_generation != Some(parked.generation) {
        return; // 그 페이지는 이미 닫혔다
    }
    // 나의 기록 CSV 와 요약 내보내기(R6 S2)가 같은 길을 쓴다 — 이름·형식만 작업이 정한다
    let offset = LocalOffset::new();
    let Some(spec) = parked.job.save_spec(&offset) else { return };
    let override_path = lock(&TEST_SAVE_PATH).clone();
    let chosen: Result<Option<PathBuf>, String> = if test_override_applies(spec.mode, override_path.as_deref()) {
        app::log("dashboard-history save-dialog skipped (test path)");
        Ok(override_path)
    } else {
        *lock(&DIALOG_OPEN) = true;
        let r = show_save_dialog(win::from_raw(parked.hwnd_raw), &spec);
        *lock(&DIALOG_OPEN) = false;
        r.map_err(|e| format!("0x{:08x}", e.code().0 as u32))
    };
    // 대화상자가 떠 있는 동안 대시보드가 닫혔다가 다시 열렸을 수 있다(그 사이 메시지 루프가 돌았다). 지금 창이 그 세대가 아니면 결과를 버린다 —
    // 새 페이지의 요청 번호는 1부터 다시 시작하므로 옛 응답이 엉뚱한 요청의 답이 되지 않게(파일도 쓰지 않는다)
    if super::current_hwnd(parked.generation).is_none() {
        app::log("dashboard-history save-dialog result dropped (dashboard closed meanwhile)");
        return;
    }
    let reply = match chosen {
        Ok(Some(path)) => {
            let job = parked.job.with_save_target(path);
            jobs::submit(job, parked.generation, parked.hwnd_raw)
        }
        Ok(None) => {
            app::log("dashboard-history save-dialog canceled");
            Some(parked.job.canceled_reply())
        }
        Err(code) => {
            app::log(&format!("dashboard-history save-dialog-failed hr={code}"));
            Some(parked.job.reply_value(Err(CoreError::with_message(ErrorCode::Internal, text::WRITE_FAILED))))
        }
    };
    if let Some(mut text) = reply {
        webview::post_to_page(&text);
        pcdeck_core::peers::crypto::wipe_string(&mut text);
    }
}

/// 저장 대화상자 하나의 모양 — 작업(CSV·요약)이 정한다.
pub struct SaveSpec {
    /// 데이터 폴더의 실행 모드(시험 모드일 때만 시험 전용 경로가 대화상자를 대신한다)
    pub mode: RunMode,
    pub title: &'static str,
    /// 형식 칸에 보이는 이름(예 `CSV 파일 (*.csv)`)
    pub filter_name: &'static str,
    /// 형식 칸의 패턴(예 `*.csv`)
    pub pattern: &'static str,
    /// 붙여 줄 확장자(점 없이)
    pub extension: &'static str,
    pub default_name: String,
}

/// 표준 저장 대화상자. `Ok(None)` = 사용자가 취소.
fn show_save_dialog(owner: HWND, spec: &SaveSpec) -> windows::core::Result<Option<PathBuf>> {
    // SAFETY: STA 화면 스레드(대시보드가 열 때 CoInitializeEx(STA))에서 만든 COM 개체를 같은 스레드에서만 쓴다.
    unsafe {
        let dlg: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        let opts = dlg.GetOptions()?;
        dlg.SetOptions(opts | FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOREADONLYRETURN)?;
        let filter_name = HSTRING::from(spec.filter_name);
        let filter_spec = HSTRING::from(spec.pattern);
        let types = [COMDLG_FILTERSPEC { pszName: PCWSTR(filter_name.as_ptr()), pszSpec: PCWSTR(filter_spec.as_ptr()) }];
        dlg.SetFileTypes(&types)?;
        dlg.SetFileTypeIndex(1)?;
        dlg.SetDefaultExtension(&HSTRING::from(spec.extension))?;
        dlg.SetTitle(&HSTRING::from(spec.title))?;
        dlg.SetFileName(&HSTRING::from(spec.default_name.as_str()))?;
        if let Err(e) = dlg.Show(Some(owner)) {
            if e.code() == ERROR_CANCELLED.to_hresult() {
                return Ok(None);
            }
            return Err(e);
        }
        let item = dlg.GetResult()?;
        let raw = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = raw.to_string();
        CoTaskMemFree(Some(raw.0 as *const _));
        match path {
            Ok(p) if !p.is_empty() => Ok(Some(PathBuf::from(p))),
            _ => Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL)),
        }
    }
}

// ------------------------------------------------------------------------------------------------------ 현지 시각

/// CSV `time_local` 의 현지 차이 — 지금 시간대(`GetDynamicTimeZoneInformation`)의 그 시각 규칙으로
/// (`SystemTimeToTzSpecificLocalTimeEx` — 일광 절약 시간 반영, learn.microsoft.com 대조 2026-11-19). 실패하면 `None`(빈 칸).
pub struct LocalOffset {
    tz: Option<DYNAMIC_TIME_ZONE_INFORMATION>,
}

/// 1601-01-01 → 1970-01-01 (100ns 단위가 아니라 밀리초).
const EPOCH_DIFF_MS: i64 = 11_644_473_600_000;

fn to_filetime(ms: i64) -> Option<FILETIME> {
    let ticks = u64::try_from(ms.checked_add(EPOCH_DIFF_MS)?).ok()?.checked_mul(10_000)?;
    Some(FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 })
}

fn from_filetime(ft: FILETIME) -> i64 {
    let ticks = (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
    (ticks / 10_000) as i64 - EPOCH_DIFF_MS
}

impl LocalOffset {
    pub fn new() -> LocalOffset {
        let mut tz = DYNAMIC_TIME_ZONE_INFORMATION::default();
        // SAFETY: 출력 구조체 하나를 채운다. 실패 = TIME_ZONE_ID_INVALID(0xFFFFFFFF).
        let r = unsafe { GetDynamicTimeZoneInformation(&mut tz) };
        LocalOffset { tz: (r != u32::MAX).then_some(tz) }
    }

    /// 그 시각의 현지 날짜·시각(R-048 저장한 기준 줄도 쓴다).
    pub fn local(&self, ms: i64) -> Option<SYSTEMTIME> {
        let tz = self.tz.as_ref()?;
        let ft = to_filetime(ms)?;
        let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        // SAFETY: 입력·출력 구조체는 이 스택에 있다.
        unsafe {
            FileTimeToSystemTime(&ft, &mut utc).ok()?;
            SystemTimeToTzSpecificLocalTimeEx(Some(tz), &utc, &mut local).ok()?;
        }
        Some(local)
    }

    pub fn minutes(&self, ms: i64) -> Option<i32> {
        let local = self.local(ms)?;
        let mut out = FILETIME::default();
        // SAFETY: 입력·출력 구조체는 이 스택에 있다.
        unsafe { SystemTimeToFileTime(&local, &mut out) }.ok()?;
        // 초 아래(밀리초)는 SYSTEMTIME 에 남으므로 차이는 분 단위로 떨어진다
        i32::try_from((from_filetime(out) - ms).div_euclid(60_000)).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_path_is_used_only_for_test_mode_homes() {
        let p = Path::new(r"C:\x\a.csv");
        assert!(test_override_applies(RunMode::Test, Some(p)));
        assert!(!test_override_applies(RunMode::Production, Some(p)), "운영 모드 데이터 폴더면 대화상자를 연다");
        assert!(!test_override_applies(RunMode::Test, None));
    }

    #[test]
    fn filetime_round_trips_and_local_offset_is_whole_minutes() {
        for ms in [0i64, 1_763_510_400_123, 951_782_400_000] {
            assert_eq!(from_filetime(to_filetime(ms).unwrap()), ms);
        }
        assert!(to_filetime(-EPOCH_DIFF_MS - 1).is_none());
        // 이 PC 의 시간대가 무엇이든 차이는 -14h ~ +14h 의 분
        if let Some(m) = LocalOffset::new().minutes(1_763_510_400_000) {
            assert!((-14 * 60..=14 * 60).contains(&m), "{m}");
        }
    }
}
