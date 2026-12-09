//! `event_log.kind` 어휘 (03 §4.5 표가 유일한 원본).
//!
//! 각 kind 가 허용하는 `level`·`actor`·`detail_json` 키를 표 그대로 옮겼다. 시험
//! (`tests/doc_contract.rs`)이 03 원문 표와 이 목록을 대조한다(AC-48 의 소스 쪽 절반).
//! 새 kind 는 03 표에 행을 먼저 더한 뒤 여기에 더한다.

use super::{Actor, Level};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventKind {
    FirstRun,
    StartupTiming,
    RestoreFailed,
    SafeModeEntered,
    CountdownCancelled,
    SummaryExported,
    GlitchMarker,
    HitTestFailed,
    CapabilityProbe,
    SettingEffective,
    RetentionPrune,
    UpdateRejected,
    ModeEvent,
    CleanupEvent,
    QuarantineEvent,
    LedgerMismatch,
    QuarantineVolumeDetached,
    CloudEvent,
    RemoteRequest,
    PeerEvent,
    PeerRejected,
    WakeResult,
    PowerEvent,
    ClaudeHookConfig,
    HookRejected,
    ClaudeSignalUnknown,
    DiagExport,
    InternalError,
    // ---- v1.2 (03 §4.5 `[v1.2]` 행 — R9-T1) ----
    SettingChange,
    ElevationEvent,
    CatalogMismatch,
    RestorePointEvent,
    SettingDrift,
    UiLanguageChanged,
    // ---- R13-T-A2a (03 §4.5 `[v1.2]` 행) ----
    UiThemeChanged,
}

/// 한 kind 의 규칙.
pub struct KindSpec {
    pub name: &'static str,
    pub levels: &'static [Level],
    pub actors: &'static [Actor],
    pub detail_keys: &'static [&'static str],
}

use Actor::{Auto, Remote, System, User};
use Level::{Error, Info, Warn};

const fn spec(
    name: &'static str,
    levels: &'static [Level],
    actors: &'static [Actor],
    detail_keys: &'static [&'static str],
) -> KindSpec {
    KindSpec { name, levels, actors, detail_keys }
}

impl EventKind {
    pub const ALL: [EventKind; 35] = [
        EventKind::FirstRun,
        EventKind::StartupTiming,
        EventKind::RestoreFailed,
        EventKind::SafeModeEntered,
        EventKind::CountdownCancelled,
        EventKind::SummaryExported,
        EventKind::GlitchMarker,
        EventKind::HitTestFailed,
        EventKind::CapabilityProbe,
        EventKind::SettingEffective,
        EventKind::RetentionPrune,
        EventKind::UpdateRejected,
        EventKind::ModeEvent,
        EventKind::CleanupEvent,
        EventKind::QuarantineEvent,
        EventKind::LedgerMismatch,
        EventKind::QuarantineVolumeDetached,
        EventKind::CloudEvent,
        EventKind::RemoteRequest,
        EventKind::PeerEvent,
        EventKind::PeerRejected,
        EventKind::WakeResult,
        EventKind::PowerEvent,
        EventKind::ClaudeHookConfig,
        EventKind::HookRejected,
        EventKind::ClaudeSignalUnknown,
        EventKind::DiagExport,
        EventKind::InternalError,
        EventKind::SettingChange,
        EventKind::ElevationEvent,
        EventKind::CatalogMismatch,
        EventKind::RestorePointEvent,
        EventKind::SettingDrift,
        EventKind::UiLanguageChanged,
        EventKind::UiThemeChanged,
    ];

    pub fn spec(self) -> KindSpec {
        match self {
            EventKind::FirstRun => spec("first_run", &[Info], &[System], &["app_version", "os_build"]),
            EventKind::StartupTiming => {
                spec("startup_timing", &[Info], &[System], &["startup_ms", "stage"])
            }
            EventKind::RestoreFailed => {
                spec("restore_failed", &[Warn], &[User], &["ledger_id", "reason"])
            }
            EventKind::SafeModeEntered => spec(
                "safe_mode_entered",
                &[Warn],
                &[System],
                &["crashes_in_window", "window_sec"],
            ),
            EventKind::CountdownCancelled => spec(
                "countdown_cancelled",
                &[Info],
                &[User],
                &["preset_kind", "trigger_source"],
            ),
            EventKind::SummaryExported => spec(
                "summary_exported",
                &[Info],
                &[User],
                &["report_version", "window_days", "size_bytes"],
            ),
            EventKind::GlitchMarker => spec(
                "glitch_marker",
                &[Info],
                &[User],
                &["symptom", "zoom_running", "source"],
            ),
            EventKind::HitTestFailed => {
                spec("hit_test_failed", &[Error], &[System], &["monitor_index", "bar_shape"])
            }
            EventKind::CapabilityProbe => spec(
                "capability_probe",
                &[Info, Warn],
                &[System],
                &["capability", "result", "code"],
            ),
            EventKind::SettingEffective => {
                spec("setting_effective", &[Info], &[System], &["setting_key", "applied_by"])
            }
            EventKind::RetentionPrune => {
                spec("retention_prune", &[Info], &[System], &["table", "deleted_rows"])
            }
            EventKind::UpdateRejected => {
                spec("update_rejected", &[Warn], &[System], &["reason", "offered_version"])
            }
            EventKind::ModeEvent => spec(
                "mode_event",
                &[Info, Warn],
                &[User, Auto, Remote],
                &["event", "refused_count", "failed_count", "protected_skipped"],
            ),
            EventKind::CleanupEvent => spec(
                "cleanup_event",
                &[Info],
                &[User, Remote],
                &["ok_count", "locked_count", "changed_count", "failed_count", "bytes_total"],
            ),
            EventKind::QuarantineEvent => spec(
                "quarantine_event",
                &[Info],
                &[User],
                &["event", "same_volume", "ledger_id"],
            ),
            EventKind::LedgerMismatch => spec(
                "ledger_mismatch",
                &[Warn],
                &[System],
                &["missing_file", "missing_ledger", "hash_mismatch"],
            ),
            EventKind::QuarantineVolumeDetached => spec(
                "quarantine_volume_detached",
                &[Info],
                &[System],
                &["volume_id_known", "ledger_count"],
            ),
            EventKind::CloudEvent => {
                spec("cloud_event", &[Info, Warn], &[User, Auto], &["event", "result"])
            }
            EventKind::RemoteRequest => {
                spec("remote_request", &[Info, Warn], &[Remote], &["type", "result"])
            }
            EventKind::PeerEvent => {
                spec("peer_event", &[Info, Warn], &[User, Remote, System], &["event"])
            }
            // R5-T4 (03 정정 P-15 — PAIRING-SPEC §13): 1분 집계, R4 `hook_rejected` 와 같은 꼴. 주소·키·본문은 담지 않는다.
            EventKind::PeerRejected => {
                spec("peer_rejected", &[Warn], &[System], &["reason", "count", "window_sec"])
            }
            EventKind::WakeResult => spec(
                "wake_result",
                &[Info, Warn],
                &[User],
                &["route", "outcome", "waited_sec"],
            ),
            EventKind::PowerEvent => spec(
                "power_event",
                &[Info, Warn],
                &[User, Remote],
                &["action", "side", "outcome", "waited_sec"],
            ),
            EventKind::ClaudeHookConfig => {
                spec("claude_hook_config", &[Info, Warn], &[User], &["event"])
            }
            EventKind::HookRejected => spec(
                "hook_rejected",
                &[Warn],
                &[System],
                &["http_status", "count", "window_sec"],
            ),
            EventKind::ClaudeSignalUnknown => {
                spec("claude_signal_unknown", &[Warn], &[System], &["source", "reason"])
            }
            EventKind::DiagExport => spec("diag_export", &[Info], &[User], &["size_bytes"]),
            EventKind::InternalError => {
                spec("internal_error", &[Error], &[System], &["module", "code"])
            }
            // v1.2 (R9-T1) — 03 §4.5 표 그대로. 항목 키·값·요청 원문·경로는 어느 kind 에도 담지 않는다.
            EventKind::SettingChange => spec(
                "setting_change",
                &[Info, Warn],
                &[User],
                &[
                    "batch_id",
                    "origin",
                    "item_count",
                    "ok_count",
                    "not_applied_count",
                    "failed_count",
                    "skipped_count",
                    "risk_count",
                    "elevated",
                ],
            ),
            EventKind::ElevationEvent => {
                spec("elevation_event", &[Info, Warn], &[User, System], &["event", "reason", "batch_id"])
            }
            EventKind::CatalogMismatch => {
                spec("catalog_mismatch", &[Error], &[System], &["core_version", "helper_version"])
            }
            EventKind::RestorePointEvent => {
                spec("restore_point_event", &[Info, Warn], &[User], &["result", "batch_id"])
            }
            EventKind::SettingDrift => {
                spec("setting_drift", &[Info], &[System], &["drifted_count", "checked_count"])
            }
            EventKind::UiLanguageChanged => {
                spec("ui_language_changed", &[Info], &[User], &["from", "to", "effective"])
            }
            EventKind::UiThemeChanged => spec("ui_theme_changed", &[Info], &[User], &["from", "to", "effective"]),
        }
    }

    pub fn as_str(self) -> &'static str {
        self.spec().name
    }

    pub fn parse(s: &str) -> Option<EventKind> {
        EventKind::ALL.into_iter().find(|k| k.as_str() == s)
    }
}
