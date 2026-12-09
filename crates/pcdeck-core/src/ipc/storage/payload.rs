//! IF-09 저장공간·격리·클라우드 응답 `ok` 의 모양 (MASTERPLAN-R3 D-10 — T5 화면과의 계약). 필드 이름은 D-10 표 그대로,
//! 표에 없는 보조 필드는 덧붙이기만 한다(화면이 모르면 무시). 바이트는 정수, 시각은 Unix ms.
//!
//! 문구는 코어가 만든 것을 그대로 싣는다 — 화면이 같은 뜻을 따로 쓰지 않게(정직 안내 문구가 한 곳에서 나온다). SPEC-R13 D-2: 언어 중립 칸
//! (`warn`·`explanation`·`message` …)은 지금 언어로 푼 글자, `*_ko` 는 한 판 동안 함께 싣는 한국어다. 경고 목록에는 `warn_codes`(문구 키의
//! 마지막 조각 — 화면이 문장 모양을 정규식으로 읽지 않게), 시스템 폴더 저장값 행에는 `stored_age_hours`(숫자)를 같이 싣는다.

use crate::cloud::online_only::{ApplyOutcome, Preview as CloudPreview, VerifyOutcome};
use crate::cloud::roots::RootRow;
use crate::i18n::Text;
use crate::i18n::table::resp_storage as rs;
use crate::json::Value;
use crate::storage::explain;
use crate::storage::job::{ExecSummary, JobStatus, LastJob};
use crate::storage::preview::{PREVIEW_TTL_MS, Preview};
use crate::storage::quarantine::check::{CheckReport, ListRow, MismatchKind};
use crate::storage::quarantine::purge::{PurgeOutcome, PurgePreview};
use crate::storage::quarantine::restore::RestoreOutcome;
use crate::storage::quarantine::vault::{RootCandidate, VaultRefusal};
use crate::storage::roots::StorageRoots;
use crate::storage::types::Category;

/// 짧은 경로의 루트 이름표 — 프로필(한국어 — 시험 호환. 응답은 지금 언어 [`label_profile`]).
pub const LABEL_PROFILE: &str = rs::LABEL_PROFILE.ko;

/// 짧은 경로의 루트 이름표 — 프로필, 지금 언어.
pub fn label_profile() -> &'static str {
    rs::LABEL_PROFILE.now()
}
/// 짧은 경로의 루트 이름표 — 임시 폴더.
pub const LABEL_TEMP: &str = "%TEMP%";

/// 화면 표시용 짧은 경로(R3-D9): 항목이 속한 루트(가장 안쪽 — `%TEMP%` 가 프로필보다 먼저)를 이름표로 바꾸고 그 아래 상대 경로를
/// 붙인다(`프로필\프로젝트\node_modules`, `%TEMP%\x`). 어느 루트에도 속하지 않으면(시스템 드라이브 항목 등) 원래 경로 그대로.
/// 전체 경로는 응답의 원래 칸(`display_path`·`original_path`)에 그대로 남는다 — 이 칸은 보여 주기만 한다(명령 인자로 쓰지 않음).
#[derive(Clone, Debug, Default)]
pub struct PathLabels {
    /// (루트 경로 조각 — 소문자, 이름표). 조각이 많은(안쪽) 루트가 앞.
    roots: Vec<(Vec<String>, &'static str)>,
}

fn lower_parts(p: &str) -> Vec<String> {
    p.split(['\\', '/']).filter(|c| !c.is_empty()).map(str::to_lowercase).collect()
}

impl PathLabels {
    /// 저장공간 엔진의 루트(운영·시험 주입 같은 규칙 — 시험 트리의 `profile` 도 "프로필").
    pub fn from_roots(roots: &StorageRoots) -> PathLabels {
        PathLabels::new(&[(roots.temp().as_str(), LABEL_TEMP), (roots.profile().as_str(), label_profile())])
    }

    /// (루트 경로, 이름표) 목록에서. 빈 경로는 무시한다.
    pub fn new(list: &[(&str, &'static str)]) -> PathLabels {
        let mut roots: Vec<(Vec<String>, &'static str)> =
            list.iter().map(|(p, l)| (lower_parts(p), *l)).filter(|(parts, _)| !parts.is_empty()).collect();
        roots.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
        PathLabels { roots }
    }

    /// `(이름표, 짧은 경로)` — 맞는 루트가 없으면 `(None, 원래 경로)`. 대소문자는 무시하고 조각 단위로만 맞춘다(`C:\Users\ab` 는
    /// `C:\Users\a` 아래가 아니다).
    pub fn short(&self, full: &str) -> (Option<&'static str>, String) {
        let parts: Vec<&str> = full.split(['\\', '/']).filter(|c| !c.is_empty()).collect();
        for (root, label) in &self.roots {
            if parts.len() >= root.len() && parts.iter().zip(root).all(|(a, b)| a.to_lowercase() == *b) {
                let rest = &parts[root.len()..];
                let mut s = String::from(*label);
                for c in rest {
                    s.push('\\');
                    s.push_str(c);
                }
                return (Some(*label), s);
            }
        }
        (None, full.to_owned())
    }
}

/// `u64` → JSON 정수(2^63 을 넘는 값은 없다 — 넘으면 상한으로).
pub fn n(v: u64) -> Value {
    Value::from(i64::try_from(v).unwrap_or(i64::MAX))
}

/// 문구 목록 → 지금 언어 글자 배열(언어 중립 칸).
fn texts(v: &[Text]) -> Value {
    Value::Array(v.iter().map(|t| Value::from(t.now())).collect())
}

/// 문구 목록 → 한국어 글자 배열(`*_ko` 호환 칸).
fn texts_ko(v: &[Text]) -> Value {
    Value::Array(v.iter().map(|t| Value::from(t.ko)).collect())
}

/// 경고 문구의 코드 = 키의 마지막 조각(`storage.warn.same_drive` → `same_drive`).
pub fn warn_code(t: &Text) -> &'static str {
    t.key.rsplit('.').next().unwrap_or(t.key)
}

/// 문구 목록 → 코드 배열(`warn_codes`).
fn codes(v: &[Text]) -> Value {
    Value::Array(v.iter().map(|t| Value::from(warn_code(t))).collect())
}

fn exec_value(e: &ExecSummary) -> Value {
    Value::object([
        ("ok_count", n(e.ok_count)),
        ("locked_count", n(e.locked_count)),
        ("changed_count", n(e.changed_count)),
        ("failed_count", n(e.failed_count)),
        ("skipped_count", n(e.skipped_count)),
        ("refused_count", n(e.refused_count)),
        ("bytes_total", n(e.bytes_total)),
        // [R12-T6] 휴지통을 비운 뒤 다시 질의한 남은 크기 합(M-8 — 화면 결과 줄 "남은 크기"). 휴지통 항목이 없으면 0
        ("recycle_remaining_bytes", n(e.recycle_remaining_bytes)),
    ])
}

fn last_value(l: &LastJob) -> Value {
    Value::object([
        ("job", Value::from(l.kind.as_str())),
        ("scan_id", Value::from(l.scan_id)),
        ("finished_at_ms", Value::from(l.finished_at_ms)),
        ("outcome", Value::from(l.outcome)),
        ("exec", l.exec.as_ref().map_or(Value::Null, exec_value)),
        ("message", Value::from(l.message.as_ref().map(|e| e.message(crate::i18n::current())))),
        ("message_ko", Value::from(l.message.as_ref().map(|e| e.message_ko.clone()))),
    ])
}

/// `storage.status`. `unavailable` = (지금 언어, 한국어) 이유 — 엔진이 없을 때만.
pub fn status(s: &JobStatus, windirstat_available: bool, available: bool, unavailable: Option<(&str, &str)>) -> Value {
    Value::object([
        ("job", Value::from(s.job.map(|k| k.as_str()))),
        ("scan_id", Value::from(s.scan_id)),
        ("bytes_seen", n(s.bytes_seen)),
        ("entries_seen", n(s.entries_seen)),
        ("item_count", n(s.item_count)),
        ("truncated", Value::from(s.truncated)),
        ("started_at_ms", Value::from(s.started_at_ms)),
        ("cancel_requested", Value::from(s.cancel_requested)),
        ("last", s.last.as_ref().map_or(Value::Null, last_value)),
        ("windirstat_available", Value::from(windirstat_available)),
        ("windirstat_installed", Value::from(windirstat_available)),
        ("available", Value::from(available)),
        ("unavailable", Value::from(unavailable.map(|u| u.0))),
        ("unavailable_ko", Value::from(unavailable.map(|u| u.1))),
    ])
}

/// `storage.preview`.
pub fn preview(p: &Preview, refusal: Option<VaultRefusal>) -> Value {
    let items = p
        .items
        .iter()
        .map(|i| {
            Value::object([
                ("item_id", Value::from(i.item_id)),
                ("disposition", Value::from(i.disposition.as_str())),
                ("reversible", Value::from(i.reversible)),
                ("same_volume", Value::from(i.same_volume)),
                ("size_bytes", n(i.size_bytes)),
                ("warn", texts(&i.warn)),
                ("warn_ko", texts_ko(&i.warn)),
                ("warn_codes", codes(&i.warn)),
                // [R12-T7] 규칙 이름(화면이 문구·파일 이름으로 규칙을 짐작하지 않게) · 휴지통 항목의 미리보기 때 항목 수(그 밖은 null)
                ("rule_key", Value::from(i.rule_key.clone())),
                ("item_count", i.item_count.map_or(Value::Null, n)),
            ])
        })
        .collect();
    let problem = match refusal {
        Some(VaultRefusal::Unset) | None => None,
        Some(r) => Some(r.text()),
    };
    Value::object([
        ("scan_id", Value::from(p.scan_id)),
        ("items", Value::Array(items)),
        (
            "totals",
            Value::object([
                ("count", n(p.totals.count)),
                ("bytes", n(p.totals.bytes)),
                ("irreversible_count", n(p.totals.irreversible_count)),
                ("freed_now_bytes", n(p.totals.freed_now_bytes)),
            ]),
        ),
        ("needs_quarantine_root", Value::from(p.needs_quarantine_root)),
        ("quarantine_root_problem", Value::from(problem.map(|t| t.now()))),
        ("quarantine_root_problem_ko", Value::from(problem.map(|t| t.ko))),
        ("vault_warn", texts(&p.vault_warn)),
        ("vault_warn_ko", texts_ko(&p.vault_warn)),
        ("vault_warn_codes", codes(&p.vault_warn)),
        ("token", Value::from(p.token.as_str())),
        ("expires_in_ms", Value::from(PREVIEW_TTL_MS)),
    ])
}

/// `storage.items` 의 항목 한 줄.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemLine {
    pub id: i64,
    pub rule_id: Option<i64>,
    pub category: String,
    pub path: String,
    pub size_bytes: i64,
    pub last_modified_at_ms: Option<i64>,
    pub proposed_action: String,
    pub recommended: bool,
    /// DB 에 저장된 설명(R13 부터 문구 키 모양 — [`explain`]. 옛 행은 한국어 문장)
    pub explanation_stored: Option<String>,
    pub error_detail: Option<String>,
    pub executed_action: Option<String>,
    pub executed_at_ms: Option<i64>,
    pub result: Option<String>,
    pub ledger_id: Option<i64>,
    /// [R12-T7] `cleanup_rules.rule_key`(규칙이 없는 항목은 `None`).
    pub rule_key: Option<String>,
}

/// 휴지통 규칙의 이름(`cleanup_rules.rule_key`).
pub const RULE_RECYCLE_BIN: &str = "recycle_bin_empty";

/// 휴지통 항목의 저장된 설명에서 항목 수(`storage.explain.recycle_items` 조각의 `n`)를 읽는다 — 숫자 칸이 따로 저장되지 않아(스키마 변경
/// 없음) 코어가 설명 조각의 숫자 인자를 응답 칸으로 낸다. R13 전에 저장된 옛 행(한국어 문장)은 `None`(화면은 '?').
pub fn recycle_item_count(explanation_stored: &str) -> Option<u64> {
    explain::param(explanation_stored, rs::EX_RECYCLE_ITEMS, "n").and_then(|n| u64::try_from(n).ok())
}

/// 시스템 폴더 저장값 행의 "크기는 N시간 전에 잰 값" — 0 = 1시간 안, 없으면 `None`(새로 잰 값·옛 행).
pub fn stored_age_hours(explanation_stored: &str) -> Option<i64> {
    if explain::has(explanation_stored, rs::EX_STORED_WITHIN) {
        return Some(0);
    }
    explain::param(explanation_stored, rs::EX_STORED_AGO, "age_hours")
}

impl ItemLine {
    /// 이 항목의 휴지통 항목 수 — 휴지통 규칙의 행만, 그 밖은 `None`.
    pub fn item_count(&self) -> Option<u64> {
        if self.rule_key.as_deref() == Some(RULE_RECYCLE_BIN) { self.explanation_stored.as_deref().and_then(recycle_item_count) } else { None }
    }

    /// 고를 수 있는가: 크기만 보여 주는 항목(`info_only`)이 아니고 아직 실행하지 않았다.
    pub fn selectable(&self) -> bool {
        self.proposed_action != "info_only" && self.executed_action.is_none()
    }

    /// 실험적 클라이언트의 클라우드 항목인가 — 온라인 전용 제안인데 미리 선택이 없다(F-03.5: `verified` 루트만 미리 선택,
    /// 지원 안 함 = `info_only`). 행에 신뢰 칸이 없어 이 규칙으로 판정한다.
    pub fn experimental(&self) -> bool {
        self.proposed_action == "online_only" && !self.recommended
    }
}

/// `storage.items` 의 스캔 머리.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanHead {
    pub id: i64,
    pub scope: String,
    pub status: String,
    pub started_at_ms: i64,
    pub finished_at_ms: Option<i64>,
    pub bytes_seen: i64,
    pub item_count: i64,
}

/// F-03.19 — 시스템 드라이브 여유 공간 7일 변화(`resource_samples.disk_free_bytes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskTrend {
    pub now_free_bytes: i64,
    pub now_ts_ms: i64,
    pub then_free_bytes: i64,
    pub then_ts_ms: i64,
}

impl DiskTrend {
    /// 두 표본 사이 날 수(소수 버림, 최소 0).
    pub fn days(&self) -> i64 {
        (self.now_ts_ms.saturating_sub(self.then_ts_ms) / 86_400_000).max(0)
    }
}

/// `storage.items`. `labels` = 짧은 경로 이름표(R3-D9 — `short_path`·`root_label`).
pub fn items(
    head: &ScanHead,
    totals: &[(Category, u64, u64)],
    truncated: bool,
    total_count: i64,
    lines: &[ItemLine],
    trend: Option<DiskTrend>,
    labels: &PathLabels,
) -> Value {
    let cats = totals
        .iter()
        .map(|(c, bytes, count)| {
            Value::object([("category", Value::from(c.as_str())), ("bytes", n(*bytes)), ("count", n(*count))])
        })
        .collect();
    let cat_totals = totals
        .iter()
        .map(|(c, bytes, count)| {
            Value::object([("category", Value::from(c.as_str())), ("size_bytes", n(*bytes)), ("item_count", n(*count))])
        })
        .collect();
    let rows = lines
        .iter()
        .map(|l| {
            let (label, short) = labels.short(&l.path);
            Value::object([
                ("id", Value::from(l.id)),
                ("item_id", Value::from(l.id)),
                ("is_directory", Value::Null),
                ("experimental", Value::from(l.experimental())),
                ("rule_id", Value::from(l.rule_id)),
                // [R12-T7] 규칙 이름 · 휴지통 항목 수(휴지통 규칙의 행만, 그 밖은 null) — 화면이 한국어 문구·파일 이름으로 짐작하지 않게
                ("rule_key", Value::from(l.rule_key.clone())),
                ("item_count", l.item_count().map_or(Value::Null, n)),
                ("category", Value::from(l.category.as_str())),
                ("display_path", Value::from(l.path.as_str())),
                ("short_path", Value::from(short)),
                ("root_label", Value::from(label)),
                ("size_bytes", Value::from(l.size_bytes)),
                ("last_modified_at_ms", Value::from(l.last_modified_at_ms)),
                ("proposed_action", Value::from(l.proposed_action.as_str())),
                ("recommended", Value::from(l.recommended)),
                ("selectable", Value::from(l.selectable())),
                ("explanation", Value::from(l.explanation_stored.as_deref().map(|s| explain::render(s, crate::i18n::current())))),
                ("explanation_ko", Value::from(l.explanation_stored.as_deref().map(|s| explain::render(s, crate::i18n::Lang::Ko)))),
                ("stored_age_hours", Value::from(l.explanation_stored.as_deref().and_then(stored_age_hours))),
                ("experimental", Value::from(l.explanation_stored.as_deref().is_some_and(|s| explain::has(s, rs::EX_CLOUD_EXPERIMENTAL)))),
                ("link_inside", Value::from(l.error_detail.as_deref() == Some("reparse_inside"))),
                ("error_detail", Value::from(l.error_detail.clone())),
                ("executed_action", Value::from(l.executed_action.clone())),
                ("executed_at_ms", Value::from(l.executed_at_ms)),
                ("result", Value::from(l.result.clone())),
                ("ledger_id", Value::from(l.ledger_id)),
            ])
        })
        .collect();
    let trend = trend_value(trend);
    Value::object([
        (
            "scan",
            Value::object([
                ("id", Value::from(head.id)),
                ("scope", Value::from(head.scope.as_str())),
                ("status", Value::from(head.status.as_str())),
                ("started_at_ms", Value::from(head.started_at_ms)),
                ("finished_at_ms", Value::from(head.finished_at_ms)),
                ("bytes_seen", Value::from(head.bytes_seen)),
                ("item_count", Value::from(head.item_count)),
                ("truncated", Value::from(truncated)),
            ]),
        ),
        ("categories", Value::Array(cats)),
        ("category_totals", Value::Array(cat_totals)),
        ("truncated", Value::from(truncated)),
        ("total_count", Value::from(total_count)),
        ("items", Value::Array(rows)),
        ("disk_trend", trend),
    ])
}

/// `quarantine.roots`.
pub fn roots(cands: &[RootCandidate], current_value: &str, current_state: &str, usable: bool, problem: Option<Text>) -> Value {
    let current = Value::object([
        ("value", Value::from(current_value)),
        ("state", Value::from(current_state)),
        ("usable", Value::from(usable)),
        ("problem", Value::from(problem.map(|t| t.now()))),
        ("problem_ko", Value::from(problem.map(|t| t.ko))),
    ]);
    let list = cands
        .iter()
        .map(|c| {
            Value::object([
                ("mount", Value::from(c.mount.as_str())),
                ("suggested_path", Value::from(c.suggested_path.as_str())),
                ("volume_id", Value::from(c.volume_id.as_str())),
                ("kind", Value::from(c.kind.as_str())),
                ("same_as_profile", Value::from(c.same_as_profile)),
                ("free_bytes", c.free_bytes.map_or(Value::Null, n)),
                ("recommended", Value::from(c.recommended)),
                ("needs_confirm_removable", Value::from(c.kind.treat_as_removable())),
                ("warn", texts(&c.warn)),
                ("warn_ko", texts_ko(&c.warn)),
                ("warn_codes", codes(&c.warn)),
            ])
        })
        .collect();
    Value::object([
        ("candidates", Value::Array(list)),
        ("quarantine_root", current.clone()),
        ("current", current),
    ])
}

/// `quarantine.list`. `labels` = 짧은 경로 이름표(R3-D9 — `short_original_path`·`root_label`·`short_restore_path`).
pub fn list(rows: &[ListRow], total: i64, labels: &PathLabels) -> Value {
    let list = rows
        .iter()
        .map(|r| {
            let l = &r.row;
            let (label, short) = labels.short(&l.original_path);
            Value::object([
                ("ledger_id", Value::from(l.id)),
                ("item_id", Value::from(l.item_id)),
                ("original_path", Value::from(l.original_path.as_str())),
                ("short_original_path", Value::from(short)),
                ("root_label", Value::from(label)),
                ("short_restore_path", Value::from(l.restore_path.as_deref().map(|p| labels.short(p).1))),
                ("display_quarantine_path", Value::from(r.display_quarantine_path.clone())),
                ("is_directory", Value::from(l.is_directory)),
                ("size_bytes", Value::from(l.size_bytes)),
                ("same_volume", Value::from(l.same_volume)),
                ("state", Value::from(l.state.map(|s| s.as_str()))),
                ("moved_at_ms", Value::from(l.moved_at_ms)),
                ("retention_until_ms", Value::from(l.retention_until_ms)),
                ("restored_at_ms", Value::from(l.restored_at_ms)),
                ("restore_path", Value::from(l.restore_path.clone())),
                ("purged_at_ms", Value::from(l.purged_at_ms)),
                ("note", Value::from(l.note.clone())),
                ("volume_attached", Value::from(r.volume_attached)),
                ("purge_candidate", Value::from(r.purge_candidate)),
                ("restorable", Value::from(r.restorable)),
                ("purgeable", Value::from(r.purgeable)),
                ("detached", Value::from((!r.volume_attached).then(|| crate::i18n::error_message(crate::error::ErrorCode::VolumeDetached, crate::i18n::current())))),
                ("detached_ko", Value::from((!r.volume_attached).then(|| crate::error::ErrorCode::VolumeDetached.message_ko()))),
            ])
        })
        .collect();
    Value::object([("rows", Value::Array(list)), ("total", Value::from(total))])
}

/// `quarantine.restore`.
pub fn restored(o: &RestoreOutcome, state: Option<&str>) -> Value {
    Value::object([
        ("ledger_id", Value::from(o.ledger_id)),
        ("state", Value::from(state)),
        ("restore_path", Value::from(o.restore_path.as_str())),
        ("renamed", Value::from(o.renamed)),
        ("note", Value::from(o.note)),
    ])
}

/// `quarantine.purge_preview`.
pub fn purge_preview(p: &PurgePreview) -> Value {
    Value::object([
        ("count", n(p.count)),
        ("bytes", n(p.bytes)),
        ("token", Value::from(p.token.as_str())),
        // 사용자가 입력할 확인 문구 — 지금 언어(`confirm_text`). 본체는 그 언어의 글자 또는 한국어 원문을 받는다(`quarantine::purge::accept_confirm_text`)
        ("confirm_text", Value::from(rs::PURGE_CONFIRM.now())),
        ("confirm_text_ko", Value::from(rs::PURGE_CONFIRM.ko)),
        ("expires_in_ms", Value::from(PREVIEW_TTL_MS)),
    ])
}

/// `quarantine.purge`.
pub fn purged(o: &PurgeOutcome) -> Value {
    Value::object([("purged", n(o.purged)), ("partial", n(o.partial))])
}

fn mismatch_kind(k: MismatchKind) -> &'static str {
    match k {
        MismatchKind::MissingFile => "missing_file",
        MismatchKind::MissingLedger => "missing_ledger",
        MismatchKind::HashMismatch => "hash_mismatch",
        MismatchKind::Noted(code) => code,
    }
}

/// `quarantine.check`.
pub fn check(r: &CheckReport) -> Value {
    let details = r
        .details
        .iter()
        .map(|d| Value::object([("ledger_id", Value::from(d.ledger_id)), ("kind", Value::from(mismatch_kind(d.kind)))]))
        .collect();
    Value::object([
        ("mismatch_total", n(r.mismatch_total())),
        ("missing_file", n(r.missing_file)),
        ("missing_ledger", n(r.missing_ledger)),
        ("hash_mismatch", n(r.hash_mismatch)),
        ("noted", n(r.noted)),
        ("detached_rows", n(r.detached_rows)),
        ("detached_volumes", n(r.detached_volumes)),
        ("purge_candidates", n(r.purge_candidates)),
        ("hashed_bytes", n(r.hashed_bytes)),
        ("details", Value::Array(details)),
    ])
}

/// `cloud.roots` — `{roots:[…]}`(0개면 빈 배열 — 화면은 카드를 만들지 않는다, F-03.13·AC-17). D-10 표는 배열 그대로였으나
/// T5 화면이 객체로 받는다(보고서 차이 표).
pub fn cloud_roots(rows: &[(RootRow, Option<bool>)]) -> Value {
    Value::object([("roots", cloud_roots_array(rows))])
}

fn cloud_roots_array(rows: &[(RootRow, Option<bool>)]) -> Value {
    Value::Array(
        rows.iter()
            .map(|(r, running)| {
                Value::object([
                    ("id", Value::from(r.id)),
                    ("provider_key", Value::from(r.provider_key.as_str())),
                    ("display_name", Value::from(r.display_name.as_str())),
                    ("display_path", Value::from(r.root_path.to_string_lossy().into_owned())),
                    ("trust_level", Value::from(r.trust_level.as_str())),
                    ("client_running", Value::from(*running)),
                ])
            })
            .collect(),
    )
}

/// `cloud.preview`.
pub fn cloud_preview(p: &CloudPreview, token: &str) -> Value {
    let mut warn = vec![rs::CLOUD_CHANGING];
    if p.client_running == Some(false) {
        warn.push(rs::CLOUD_CLIENT_NOT_RUNNING);
    }
    Value::object([
        ("root_id", Value::from(p.root_id)),
        ("files_matched", n(p.files_matched)),
        ("bytes_local", n(p.bytes_local)),
        ("skipped_pinned", n(p.skipped_pinned)),
        ("already_unpinned", n(p.already_unpinned)),
        ("not_local", n(p.not_local)),
        ("unreadable", n(p.unreadable)),
        ("client_running", Value::from(p.client_running)),
        ("trust_level", Value::from(p.trust.as_str())),
        ("experimental", Value::from(p.experimental)),
        ("warn", texts(&warn)),
        ("warn_ko", texts_ko(&warn)),
        ("warn_codes", codes(&warn)),
        ("token", Value::from(token)),
        ("expires_in_ms", Value::from(PREVIEW_TTL_MS)),
    ])
}

/// `cloud.apply`.
pub fn cloud_applied(o: &ApplyOutcome, verify_due_at_ms: Option<i64>) -> Value {
    Value::object([
        ("action_id", Value::from(o.action_id)),
        ("result", Value::from(o.result.as_str())),
        ("files_requested", n(o.files_requested)),
        ("files_failed", n(o.files_failed)),
        ("skipped_pinned", n(o.skipped_pinned)),
        ("cancelled", Value::from(o.cancelled)),
        ("verify_due_at_ms", Value::from(verify_due_at_ms)),
    ])
}

/// `cloud.verify` — 재기 전이면 `result:"pending"`(값 없음), 미뤘으면 `"postponed"`, 끝났으면 `verified`/`no_effect`/
/// `partial`/`failed`. "효과 없음" 문구는 0 일 때만.
pub fn cloud_verified(v: &VerifyOutcome) -> Value {
    match v {
        VerifyOutcome::Pending { due_at_ms } => Value::object([
            ("result", Value::from("pending")),
            ("verified_freed_bytes", Value::Null),
            ("due_at_ms", Value::from(*due_at_ms)),
        ]),
        VerifyOutcome::Postponed { due_at_ms } => Value::object([
            ("result", Value::from("postponed")),
            ("verified_freed_bytes", Value::Null),
            ("due_at_ms", Value::from(*due_at_ms)),
            ("message", Value::from(rs::CLOUD_CLIENT_NOT_RUNNING.now())),
            ("message_ko", Value::from(rs::CLOUD_CLIENT_NOT_RUNNING.ko)),
        ]),
        VerifyOutcome::Done { verified_freed_bytes, result } => Value::object([
            ("result", Value::from(result.as_str())),
            ("verified_freed_bytes", n(*verified_freed_bytes)),
            ("due_at_ms", Value::Null),
            ("message", Value::from((result.as_str() == "no_effect").then(|| rs::CLOUD_NO_EFFECT.now()))),
            ("message_ko", Value::from((result.as_str() == "no_effect").then_some(rs::CLOUD_NO_EFFECT.ko))),
        ]),
    }
}

/// 7일 변화 값(없으면 `null`).
pub fn trend_value(trend: Option<DiskTrend>) -> Value {
    trend.map_or(Value::Null, |t| {
        Value::object([
            ("now_free_bytes", Value::from(t.now_free_bytes)),
            ("now_ts_ms", Value::from(t.now_ts_ms)),
            ("then_free_bytes", Value::from(t.then_free_bytes)),
            ("then_ts_ms", Value::from(t.then_ts_ms)),
            ("change_bytes", Value::from(t.now_free_bytes.saturating_sub(t.then_free_bytes))),
            ("delta_bytes", Value::from(t.now_free_bytes.saturating_sub(t.then_free_bytes))),
            ("days", Value::from(t.days())),
        ])
    })
}

/// `storage.items` 를 `scan_id` 없이(또는 0) 부른 경우 — 7일 변화만(스캔 전 탭 머리).
pub fn trend_only(trend: Option<DiskTrend>) -> Value {
    Value::object([("disk_trend", trend_value(trend))])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_path_uses_innermost_root_and_whole_components() {
        let l = PathLabels::new(&[(r"C:\Users\Kim\AppData\Local\Temp", LABEL_TEMP), (r"C:\Users\Kim", LABEL_PROFILE)]);
        assert_eq!(l.short(r"C:\Users\Kim\proj\node_modules"), (Some(LABEL_PROFILE), r"프로필\proj\node_modules".to_owned()));
        assert_eq!(l.short(r"c:\users\KIM\AppData\Local\Temp\old-a"), (Some(LABEL_TEMP), r"%TEMP%\old-a".to_owned()), "대소문자 무시, 안쪽 루트 먼저");
        assert_eq!(l.short(r"C:\Users\Kim"), (Some(LABEL_PROFILE), "프로필".to_owned()));
        assert_eq!(l.short(r"C:\Users\Kimchi\x"), (None, r"C:\Users\Kimchi\x".to_owned()), "조각 단위로만 — 이름 앞부분이 같아도 아님");
        assert_eq!(l.short(r"C:\Windows"), (None, r"C:\Windows".to_owned()), "루트 밖은 그대로");
        assert_eq!(l.short(r"C:\Users\Kim\문서\보고서.docx"), (Some(LABEL_PROFILE), r"프로필\문서\보고서.docx".to_owned()));
        assert_eq!(PathLabels::default().short(r"C:\x"), (None, r"C:\x".to_owned()));
        assert_eq!(PathLabels::new(&[("", LABEL_PROFILE)]).short(r"C:\x").0, None, "빈 루트는 무시");
    }

    fn recycle_stored(n: i64) -> String {
        let mut e = explain::Explain::of(rs::RX_RECYCLE);
        e.push_with(rs::EX_RECYCLE_ITEMS, &[("n", n)]);
        e.encode()
    }

    #[test]
    fn recycle_count_reads_back_exactly_what_the_scan_writes() {
        for n in [0i64, 1, 7, 12_345, 4_000_000_000] {
            let stored = recycle_stored(n);
            assert_eq!(recycle_item_count(&stored), u64::try_from(n).ok(), "{stored}");
        }
        assert_eq!(recycle_item_count("휴지통 항목 12개(스캔 때 확인한 값)."), None, "옛 한국어 행은 읽지 않는다(화면 '?')");
        assert_eq!(recycle_item_count("i18n:storage.explain.recycle_items"), None, "숫자 인자 없음");
        assert_eq!(recycle_item_count(""), None);
    }

    #[test]
    fn stored_age_comes_from_the_note_part_not_the_sentence() {
        let mut e = explain::Explain::of(rs::RX_SYSTEM);
        crate::storage::scan::system::push_stored_note(&mut e, 30);
        assert_eq!(stored_age_hours(&e.encode()), Some(30));
        let mut e = explain::Explain::of(rs::RX_SYSTEM);
        crate::storage::scan::system::push_stored_note(&mut e, 0);
        assert_eq!(stored_age_hours(&e.encode()), Some(0));
        assert_eq!(stored_age_hours(&explain::Explain::of(rs::RX_SYSTEM).encode()), None, "새로 잰 값");
        assert_eq!(stored_age_hours("크기는 3시간 전에 잰 값입니다."), None, "옛 행");
    }

    fn line(rule_key: Option<&str>, explanation: Option<&str>) -> ItemLine {
        ItemLine {
            id: 1,
            rule_id: Some(3),
            category: "system_info".to_owned(),
            path: r"C:\".to_owned(),
            size_bytes: 10,
            last_modified_at_ms: None,
            proposed_action: "delete_irreversible".to_owned(),
            recommended: false,
            explanation_stored: explanation.map(str::to_owned),
            error_detail: None,
            executed_action: None,
            executed_at_ms: None,
            result: None,
            ledger_id: None,
            rule_key: rule_key.map(str::to_owned),
        }
    }

    #[test]
    fn item_count_exists_only_for_recycle_rule_rows() {
        let text = recycle_stored(42);
        assert_eq!(line(Some(RULE_RECYCLE_BIN), Some(&text)).item_count(), Some(42));
        assert_eq!(line(Some("thumbcache"), Some(&text)).item_count(), None, "다른 규칙의 행은 문구에 있어도 세지 않는다");
        assert_eq!(line(None, Some(&text)).item_count(), None);
        assert_eq!(line(Some(RULE_RECYCLE_BIN), None).item_count(), None);
    }
}
