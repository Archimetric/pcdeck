//! IF-09 명령이 닿는 앱 쪽 구현 — 화면 스레드의 앱 상태(`app::with`)와 그 DB 연결을 쓴다.
//!
//! 막대·패널과 같은 값을 보게 하려고 개요·프로세스 표는 `app` 이 막대에 먹이는 것(`App::latest`)을 그대로 돌려준다
//! (대시보드 홈의 "21.5 / 34.7 GB" 가 막대의 "메모리 62%" 와 한 값에서 나온다). 빌림 중(재진입)이면 `BUSY` 로 답하고
//! 페이지가 다음 주기에 다시 묻는다.

use super::bridge::{Host, busy};
use crate::app::{self, App};
use crate::text::MASK;
use pcdeck_core::claude::hookcfg::HookService;
use pcdeck_core::collector::CollectorHandle;
use pcdeck_core::db::samples::latest_app_self_sample;
use pcdeck_core::error::{CoreError, ErrorCode};
use pcdeck_core::ipc::{Payload, RuntimeStatus};
use pcdeck_core::model::{CapabilityStatus, Overview, ProbeResult};
use pcdeck_core::modes::Engine;
use pcdeck_core::settings::defs::SELF_MEMORY_LIMIT_MIB;
use pcdeck_core::settings::{SettingEntry, store};
use pcdeck_core::ipc::storage::windirstat;
use pcdeck_core::storage::job::StorageService;
use std::sync::Arc;

pub struct AppHost;

const BUSY_TRY_AGAIN: &str = "host.try_again";

impl Host for AppHost {
    /// 앱이 나눠 준 엔진만 쓴다(R2-T3c). 대시보드가 자기 엔진을 만들지 않는다 — 안전 모드(앱이 일부러 엔진을 만들지
    /// 않음)에서 대시보드로 작업 모드가 살아나지 않게, 그리고 복구 대기·진행 중 실행이 패널과 늘 같게.
    fn mode_engine(&mut self) -> Result<Arc<Engine>, CoreError> {
        if let Some(shared) = super::shared_mode_engine() {
            return Ok(shared);
        }
        // 이유 값이 있으면 그 문구 키, 없으면 "아직 준비되지 않음" — 둘 다 응답 `message` 가 응답 언어로 풀린다
        Err(match crate::modes_ui::worker::unavailable() {
            Some(why) => CoreError::localized(ErrorCode::LocalRefused, pcdeck_core::i18n::Msg::new(why.key())),
            None => CoreError::text(ErrorCode::LocalRefused, "host.mode_not_ready"),
        })
    }

    fn overview(&mut self) -> Result<Overview, CoreError> {
        match app::with(|a| a.latest.as_ref().map(|u| u.overview.clone())) {
            Some(Some(o)) => Ok(o),
            Some(None) => Err(busy("host.no_sample_yet")),
            None => Err(busy(BUSY_TRY_AGAIN)),
        }
    }

    fn processes_top(&mut self, n: usize) -> Result<Payload, CoreError> {
        let got = app::with(|a| (latest_snapshot(a), a.presentation_active));
        let Some((snap, masked)) = got else { return Err(busy(BUSY_TRY_AGAIN)) };
        let Some(snap) = snap else { return Err(busy("host.no_process_yet")) };
        let mut payload = Payload::processes_top(&snap, n);
        if masked && let Payload::ProcessesTop { groups, .. } = &mut payload {
            // 발표 모드(F-01.15): 이름이 페이지에 아예 가지 않게 본체에서 가린다 (순서는 가리기 전 기준)
            for g in groups.iter_mut() {
                g.exe_name = MASK.to_owned();
            }
        }
        Ok(payload)
    }

    fn config_get(&mut self, keys: Option<&[String]>) -> Result<Vec<SettingEntry>, CoreError> {
        let got = app::with(|a| match keys {
            Some(keys) => keys.iter().map(|k| store::entry(a.db.conn(), k)).collect::<Result<Vec<_>, _>>(),
            None => store::entries(a.db.conn()),
        });
        match got {
            Some(Ok(entries)) => Ok(entries),
            Some(Err(e)) => Err(e.to_core_error()),
            None => Err(busy(BUSY_TRY_AGAIN)),
        }
    }

    fn config_set(&mut self, key: &str, value: &str) -> Result<SettingEntry, CoreError> {
        let got = app::with(|a| store::set(a.db.conn(), key, value, pcdeck_core::now_ms()));
        match got {
            Some(Ok(entry)) => {
                app::log(&format!("dashboard-config-set key={key} value={value} state_after_save={}", state_name(&entry)));
                // 저장만으로는 "적용됨" 이 아니다 — 막대가 다시 읽어 실제로 적용한 뒤 ack 한다 (F-00.12, IF-08)
                app::notify_settings_changed();
                if key == PROTECTED_EXTRA_KEY {
                    return self.ack_protected_extra(entry);
                }
                if key == pcdeck_core::settings::defs::UI_LANGUAGE_KEY {
                    return Ok(Self::refresh_ui_language(entry));
                }
                if key == pcdeck_core::settings::defs::UI_THEME_KEY {
                    return Ok(Self::refresh_ui_theme(entry));
                }
                Ok(entry)
            }
            Some(Err(e)) => Err(e.to_core_error()),
            None => Err(busy(BUSY_TRY_AGAIN)),
        }
    }

    fn diagnostics(&mut self) -> Result<Payload, CoreError> {
        app::with(|a| {
            let mut items = a.collector().map(CollectorHandle::capabilities).unwrap_or_default();
            items.extend(capture_item(a));
            // 수집기가 있으면 이번 실행의 최근 표본, 없으면(안전 모드) 마지막으로 기록된 표본 (시각이 함께 보인다)
            let self_sample = match a.collector() {
                Some(c) => c.latest_self_sample(),
                None => latest_app_self_sample(a.db.conn()).ok().flatten(),
            };
            Payload::Capabilities {
                items,
                self_sample,
                self_memory_limit_mib: SELF_MEMORY_LIMIT_MIB,
                runtime: RuntimeStatus {
                    safe_mode_this_run: a.safe_mode(),
                    safe_mode: app::safe_mode_status(),
                    collector: a.collector().map(CollectorHandle::stats),
                    presentation_active: a.presentation_active,
                },
            }
        })
        .ok_or_else(|| busy(BUSY_TRY_AGAIN))
    }

    fn safemode_clear(&mut self) -> Result<bool, CoreError> {
        app::clear_safe_mode("dashboard")
            .ok_or_else(|| CoreError::text(ErrorCode::Internal, "host.safemode_write_failed"))
    }

    fn subscribe_overview(&mut self) {
        super::set_subscribed();
    }

    /// 앱이 하나만 만든 저장공간 엔진(R3-T4 — `app::storage`). 안전 모드·루트 해석 실패면 그 이유.
    fn storage(&mut self) -> Result<StorageService, CoreError> {
        app::storage_service().cloned().ok_or_else(app::storage_unavailable_error)
    }

    fn windirstat_available(&mut self) -> bool {
        windirstat::detect().is_some()
    }

    /// 발표 모드(R12-T4 — `tools.pcinfo.*` 가림). 앱 상태를 못 빌리면 참(가리는 쪽).
    fn presentation_active(&mut self) -> bool {
        app::presentation_active()
    }

    /// 이 PC 정보 화면의 캡처 제외(R12-T6, M-7 ①) — 설정을 짧게 읽고(못 읽으면 켜짐 — F-D13) 창 속성은 `dashboard::capture_view` 가 맞춘다.
    fn capture_view(&mut self, sensitive: bool) -> super::capture_view::CaptureView {
        let wanted = app::with(|a| a.settings.capture_exclude).unwrap_or(true);
        let excluded = super::capture_view_apply(sensitive, wanted);
        super::capture_view::CaptureView { wanted, excluded }
    }

    /// Claude Code 설정 병합 서비스(R4-T4b) — 처음 부를 때 만들고, 만들지 못하면 `None`(Claude 폴더 없음 — F-04.1).
    fn claude_hooks(&mut self) -> Option<Arc<HookService>> {
        super::claude_job::service()
    }

    /// `claude.hook_status.signal` 사실(R4-T5a): 화면 스레드의 DB 연결로 질의 3번 + 이 실행의 수신기 동작 여부.
    /// 앱 상태가 빌려져 있으면 `None` — 그 응답은 `signal:null`(화면은 신호 줄을 비우고 다음 5초 갱신에 다시 묻는다).
    fn claude_signal_input(&mut self) -> Option<super::claude_job::SignalInput> {
        let receiving = crate::claude_ui::receiving();
        app::with(|a| super::claude_job::signal_input(&a.db, receiving)).flatten()
    }

    fn storage_set_root(&mut self, value: &str, confirm_removable: bool) -> Result<SettingEntry, CoreError> {
        let svc = self.storage()?;
        let r = svc.set_quarantine_root(value, confirm_removable, pcdeck_core::now_ms());
        // 경로는 기록하지 않는다(§0) — 결과만
        app::log(&format!(
            "dashboard-config-set key=quarantine_root confirm_removable={confirm_removable} result={}",
            match &r {
                Ok(e) => state_name(e).to_owned(),
                Err(e) => e.code.as_str().to_owned(),
            }
        ));
        r
    }
}

/// 사용자 보호 목록 설정 — 소비자는 막대가 아니라 모드 엔진이다(03 §4.6).
const PROTECTED_EXTRA_KEY: &str = "protected_extra_json";

impl AppHost {
    /// IF-08(F-36.1): `ui_language` 를 저장한 직후 프로세스의 지금 언어를 바꾸고 실제 언어(`ko`/`en`)로 ack 한다. 화면은 이 응답을 받은 뒤 `i18n.table` 을
    /// 다시 읽어 새 언어로 그린다(그 응답이 새 언어 표다). 갱신하지 못하면 저장 직후의 항목(적용 대기)을 그대로 준다.
    /// 실제 언어가 바뀌었으면 네이티브 창(막대·덱·카드·알림 말풍선)에도 다시 그리기를 보낸다(SPEC-R13 D-4 — `app/language.rs`).
    fn refresh_ui_language(saved: SettingEntry) -> SettingEntry {
        let before = pcdeck_core::i18n::current();
        if !super::winset_job::refresh_language() {
            return saved;
        }
        if app::language_changed(before, pcdeck_core::i18n::current()) {
            app::notify_language_changed();
        }
        match app::with(|a| store::entry(a.db.conn(), pcdeck_core::settings::defs::UI_LANGUAGE_KEY)) {
            Some(Ok(fresh)) => fresh,
            _ => saved,
        }
    }

    /// IF-08(F-39.2): `ui_theme` 를 저장한 직후 지금 테마로 ack 하고(`dark`/`light`/`high_contrast`) 주 창에 다시 판정을 게시한다 — 바뀌었으면
    /// 네이티브 창 다시 그리기와 대시보드 `theme.changed` 가 그쪽에서 간다(`app/theme_switch.rs`). ack 하지 못하면 저장 직후의 항목(적용 대기).
    fn refresh_ui_theme(saved: SettingEntry) -> SettingEntry {
        if !app::refresh_theme_after_setting() {
            return saved;
        }
        match app::with(|a| store::entry(a.db.conn(), pcdeck_core::settings::defs::UI_THEME_KEY)) {
            Some(Ok(fresh)) => fresh,
            _ => saved,
        }
    }

    /// IF-08: `protected_extra_json` 을 저장한 직후 엔진의 판정 경로가 새 값을 읽을 수 있는지 확인해 ack 를 남기고,
    /// 갱신된 상태(`applied`)를 응답으로 돌려준다. 엔진이 없거나 ack 하지 못하면 저장 직후의 항목(적용 대기)을 그대로 준다.
    fn ack_protected_extra(&mut self, saved: SettingEntry) -> Result<SettingEntry, CoreError> {
        let Ok(engine) = self.mode_engine() else { return Ok(saved) };
        match engine.ack_settings() {
            Ok(acked) => app::log(&format!("dashboard-config-ack key={PROTECTED_EXTRA_KEY} acked={acked}")),
            Err(e) => {
                app::log(&format!("dashboard-config-ack-failed key={PROTECTED_EXTRA_KEY} err={e}"));
                return Ok(saved);
            }
        }
        match app::with(|a| store::entry(a.db.conn(), PROTECTED_EXTRA_KEY)) {
            Some(Ok(fresh)) => Ok(fresh),
            _ => Ok(saved),
        }
    }
}

/// 메모리 표시(`processes.top` — 홈 "상위 프로그램")가 쓰는 프로세스 묶음 표본 하나: 막대에 먹인 마지막 표(`App::latest`), 없으면 수집기의
/// 마지막 표본. 시작 프로그램 메모리 칸(R13 T-C D-12)도 **이 함수 하나**로 같은 표본을 받는다(AC-101 — 같은 원본).
pub(super) fn latest_snapshot(a: &App) -> Option<pcdeck_core::model::ProcessSnapshot> {
    a.latest.as_ref().and_then(|u| u.processes.clone()).or_else(|| a.collector().and_then(CollectorHandle::latest_processes))
}

/// 화면 스레드에서: 위 표본(앱 상태를 빌릴 수 없으면 `None`).
pub(super) fn memory_snapshot() -> Option<pcdeck_core::model::ProcessSnapshot> {
    app::with(|a| latest_snapshot(a)).flatten()
}

fn state_name(e: &SettingEntry) -> &'static str {
    match e.state {
        None => "default",
        Some(pcdeck_core::settings::ApplyState::Pending) => "pending",
        Some(pcdeck_core::settings::ApplyState::Applied { .. }) => "applied",
    }
}

/// 캡처 제외가 요청대로 걸렸는지 (F-01.14) — 켜 달라고 했는데 막대 창에 실제로 안 걸렸으면 `ok` 가 아니다.
/// 막대 창이 없으면(안전 모드) 확인할 수 없으므로 항목을 내지 않는다.
fn capture_item(a: &App) -> Option<CapabilityStatus> {
    if !a.settings.capture_exclude {
        return None;
    }
    let aff = a.capture.bar?;
    let (result, code) = if aff.excluded() {
        (ProbeResult::Ok, None)
    } else {
        let code = aff.set_error.map(i64::from).or(aff.readback.map(i64::from));
        (if aff.set_error.is_some() { ProbeResult::Error } else { ProbeResult::Unavailable }, code)
    };
    Some(CapabilityStatus { capability: "capture_exclude".into(), result, code })
}
