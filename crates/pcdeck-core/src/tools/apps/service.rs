//! 기본 앱 제거 서비스 — 목록 한 자리(불투명 `package_id` + 미리보기 토큰), 위험 확인 토큰(R9 장치 재사용), 제거(선기록 → 실행 중 검사 →
//! 제거 → 다시 열거 → 확정), Store 화면 열기, 재설치 감지(`reverted`), 시작·목록 때 `pending` 재확정. 앱은 하나만 둔다.
//!
//! - **식별자**(불변식 3): `remove`·`confirm_risk`·`open_store` 는 직전 `list` 가 발급한 `package_id` 만 받는다(패키지 이름·경로를 밖에서 받지
//!   않는다). 새 `list` 가 나오면 이전 식별자는 모두 `PREVIEW_EXPIRED`. `remove` 는 패키지를 **다시 열거해** 전체 이름이 목록 때와 다르거나
//!   없어졌으면 `PREVIEW_EXPIRED`, 목록 조건(D-3)을 더는 만족하지 않으면 `INVALID_REQUEST`.
//! - **목록 밖**: System·Developer·Enterprise·None 서명, 프레임워크·리소스·번들 패키지는 목록에 없어 식별자가 없다 → `INVALID_REQUEST`(변경 0).
//!   제거한 앱(목록의 `removed[]`)의 식별자로 `remove` 를 부르면 `INVALID_REQUEST`.
//! - **거부 순서**(어느 거부든 제거 호출·기록 0): 식별자·토큰(`PREVIEW_EXPIRED`) → 잠금(`BUSY`) → 다시 열거(`PREVIEW_EXPIRED`·`INVALID_REQUEST`)
//!   → 실행 중 검사(D-2 `APP_RUNNING` — 검사 자체가 실패하면 `INTERNAL`, 제거하지 않음) → 위험 확인 토큰(미확인 앱이 하나라도 있으면 필수 —
//!   없거나 다르면 `RISK_NOT_CONFIRMED`, F-00.17·AC-81). 실행 중 검사를 토큰보다 먼저 두어 "먼저 앱을 닫으세요" 뒤 다시 시도할 때 경고 창의
//!   확인이 헛되이 타지 않게 한다.
//! - **제거 직전 검사**(D-2): 기록 뒤 패키지마다 `RemovePackageAsync` 바로 앞에서 실행 중 검사를 한 번 더 한다 — 그 사이 열렸으면 그 행은
//!   `not_applied`·`APP_RUNNING` 이고 제거 호출은 없다. 검사와 제거 사이의 짧은 틈은 받아들인다(D-2·L-1 — 미리보기 문구 `tools.apps.close_note`).
//! - **시간 제한**(M-10): 앱은 `ipc::tools::apps::handle_limited` 로 부른다 — 화면 응답은 30초까지, 일은 끝까지 돌아 기록을 확정한다. 그동안
//!   잠금이 다른 변경을 `BUSY` 로 막고(R12-T2 부터 **도구 공용 잠금** [`crate::tools::lock::ToolsLock`] — 시작 프로그램·예약 작업의 변경도 막는다),
//!   5분이 지나면 낡은 잠금으로 넘겨받는다(영구 `BUSY` 없음). 아직 돌고 있는 제거의 행은 재확정이 건드리지
//!   않는다(`inflight` — 늦게 끝난 일이 스스로 확정한다).
//! - 행위자는 사용자뿐(묶음 `actor='user'` — DB CHECK). 이 서비스는 대시보드 다리만 부른다(F-00.18, `ipc::tools::gate`).

use super::backend::{AppsBackend, REMOVE_WAIT, RemoveOutcome};
use super::model::{
    AppGrade, CATALOG_KEY_REMOVE, E_ACCESSDENIED, RawPackage, eligible, encode_absent, encode_present, fixed_root_candidate, hresult_text,
    store_uri, valid_family,
};
use super::record::{self, NewRow};
use super::verified::{VERIFIED_REINSTALL, Verified, lookup_in};
use crate::error::{CoreError, ErrorCode};
use crate::tools::lock::{ToolsGuard, ToolsLock};
use crate::tools::startup::limits::Limits;
use crate::tools::startup::model::{DriveKind, target_ref};
use crate::winset::confirm::{ConfirmStore, RiskPick};
use crate::winset::store;
use crate::winset::types::{ChangeResult, ChangeState};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

/// 미리보기 토큰 만료(5분 — 03 §5.10 미리보기 토큰과 같은 길이).
pub const PREVIEW_TTL_MS: i64 = 5 * 60 * 1000;
/// 한 번에 제거할 수 있는 패키지 수 상한.
pub const MAX_PER_REQUEST: usize = 64;
/// 목록에 싣는 "제거한 앱" 행 수 상한.
pub const REMOVED_LIMIT: i64 = 200;

pub const RUNNING_CHECK_FAILED: &str = crate::i18n::table::resp_tools::APPS_RUNNING_CHECK_FAILED.ko;
pub const NOT_REMOVABLE_ID: &str = crate::i18n::table::resp_tools::APPS_NOT_REMOVABLE_ID.ko;
pub const NO_STORE_LINK: &str = crate::i18n::table::resp_tools::APPS_NO_STORE_LINK.ko;
pub const STORE_OPEN_FAILED: &str = crate::i18n::table::resp_tools::APPS_STORE_OPEN_FAILED.ko;
pub const LIST_FAILED: &str = crate::i18n::table::resp_tools::APPS_LIST_FAILED.ko;
/// 앱 하나를 제거하는 동안 공용 잠금의 생존 표시 길이 = 뒷단 최대 대기 + 1분 여유(R12-T8 · 구현 검토 R12I-L4). 제거가 도는 동안
/// 5분 낡음 기준으로 다른 변경(같은 앱 재요청 포함)이 잠금을 넘겨받지 않는다. 늘 유한 — 멈춘 일은 마지막 표시 뒤 이 길이가 지나면 넘겨진다.
pub const REMOVE_HOLD: std::time::Duration = REMOVE_WAIT.saturating_add(std::time::Duration::from_secs(60));

/// 목록의 설치된 앱 하나(응답은 `payload` 가 H-1 정규화해 싣는다).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppEntry {
    pub full_name: String,
    pub family: String,
    pub version: String,
    pub display_name: String,
    pub publisher: String,
    /// 설치 폴더 크기(읽지 못함·고정 드라이브 아님 = `None`)
    pub size_bytes: Option<u64>,
    /// 재설치 확인 목록의 항목(없으면 미확인 — 위험 I)
    pub verified: Option<Verified>,
    pub grade: AppGrade,
    /// 전에 Windows 가 제거를 거부했다(D-3)
    pub unremovable: bool,
    /// 지금 이 패키지의 프로세스가 돌고 있다(D-2 검사 결과)
    pub running: bool,
}

/// 목록의 제거한 앱 하나(변경 기록의 [스토어에서 다시 받기] — F-33.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovedEntry {
    pub change_id: i64,
    /// 기록 칸(가린 패밀리 이름) — 화면 표시용
    pub target_ref: String,
    /// Store 링크에 쓸 수 있는 패밀리 이름(가림이 글자를 바꿨거나 모양이 틀리면 `None` — 링크 없음)
    pub family: Option<String>,
    pub verified: Option<Verified>,
    pub state: ChangeState,
}

#[derive(Clone, Debug)]
enum Item {
    Installed(AppEntry),
    Removed(RemovedEntry),
}

struct Listed {
    id: String,
    item: Item,
}

struct Snapshot {
    token: String,
    created_ms: i64,
    items: Vec<Listed>,
}

/// `list` 결과.
pub struct ListView {
    pub preview_token: String,
    pub expires_at_ms: i64,
    pub apps: Vec<(String, AppEntry)>,
    pub removed: Vec<(String, RemovedEntry)>,
    /// 실행 중 검사를 했는가(실패면 `running` 칸은 모두 거짓이고 화면은 '실행 중인지 모름')
    pub running_checked: bool,
    /// 이번 목록에서 다시 설치된 것을 보고 `reverted` 로 바꾼 행 수
    pub reverted_now: usize,
}

/// 제거한 패키지 하나의 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemOutcome {
    pub package_id: String,
    pub change_id: i64,
    pub result: ChangeResult,
    pub state: ChangeState,
    /// 응답용 코드: `APP_RUNNING`·`APP_REMOVE_FAILED`·`ELEVATION_REQUIRED`·`NOT_APPLIED` 또는 `None`
    pub error_code: Option<&'static str>,
    /// `APP_REMOVE_FAILED` 의 HRESULT(`0x%08X`)
    pub hresult: Option<String>,
}

/// `remove` 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoveReport {
    pub batch_id: i64,
    pub items: Vec<ItemOutcome>,
}

/// 시작·목록 때 재확정 결과.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecoverReport {
    pub ok: usize,
    pub not_applied: usize,
    pub batches_closed: usize,
    /// 열거를 못 해 결과 모름으로 둔 행
    pub left_pending: usize,
}

/// 돌고 있는 제거의 행 id — 버려질 때(패닉 포함) 뺀다.
struct Inflight {
    set: Arc<Mutex<BTreeSet<i64>>>,
    ids: Vec<i64>,
}

impl Drop for Inflight {
    fn drop(&mut self) {
        let mut s = self.set.lock().unwrap_or_else(PoisonError::into_inner);
        for id in &self.ids {
            s.remove(id);
        }
    }
}

fn expired() -> CoreError {
    CoreError::new(ErrorCode::PreviewExpired)
}

fn internal<E>(_e: E) -> CoreError {
    CoreError::new(ErrorCode::Internal)
}

fn lower_set(names: Vec<String>) -> BTreeSet<String> {
    names.into_iter().map(|n| n.to_lowercase()).collect()
}

/// 기본 앱 서비스.
pub struct AppsService<B: AppsBackend> {
    backend: B,
    verified: &'static [Verified],
    snapshot: Mutex<Option<Snapshot>>,
    confirm: ConfirmStore,
    busy: ToolsLock,
    inflight: Arc<Mutex<BTreeSet<i64>>>,
    limits: Limits,
}

impl<B: AppsBackend> AppsService<B> {
    /// 기본 시간 제한·코드 상수 재설치 확인 목록으로 만든다(잠금은 이 서비스만의 것 — 앱은 [`Self::with_lock`]).
    pub fn new(backend: B) -> AppsService<B> {
        Self::build(backend, VERIFIED_REINSTALL, Limits::default(), ToolsLock::new())
    }

    /// 시간 제한을 정해 만든다(시험이 짧게 준다).
    pub fn with_limits(backend: B, limits: Limits) -> AppsService<B> {
        Self::build(backend, VERIFIED_REINSTALL, limits, ToolsLock::new())
    }

    /// 도구 공용 잠금을 받아 만든다(R12-T2 — 앱은 세 도구 서비스에 같은 잠금을 넘긴다).
    pub fn with_lock(backend: B, limits: Limits, lock: ToolsLock) -> AppsService<B> {
        Self::build(backend, VERIFIED_REINSTALL, limits, lock)
    }

    /// 시험 전용: 재설치 확인 목록을 바꿔 만든다(운영 결과물에는 없다 — 목록은 코드 상수뿐, `verified.rs`).
    #[cfg(any(test, feature = "test-winset"))]
    pub fn with_verified_for_test(backend: B, verified: &'static [Verified], limits: Limits) -> AppsService<B> {
        Self::build(backend, verified, limits, ToolsLock::new())
    }

    fn build(backend: B, verified: &'static [Verified], limits: Limits, lock: ToolsLock) -> AppsService<B> {
        AppsService {
            backend,
            verified,
            snapshot: Mutex::new(None),
            confirm: ConfirmStore::new(),
            busy: lock,
            inflight: Arc::new(Mutex::new(BTreeSet::new())),
            limits,
        }
    }

    /// 이 서비스가 쓰는 잠금(앱 연결 시험이 세 서비스가 같은 잠금인지 본다).
    pub fn tools_lock(&self) -> &ToolsLock {
        &self.busy
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// 변경이 지금 돌고 있는가(낡은 잠금은 돌고 있지 않은 것으로 본다).
    pub fn is_busy(&self) -> bool {
        self.busy.is_busy()
    }

    fn lock(&self) -> Result<ToolsGuard, CoreError> {
        self.busy.acquire(self.limits.give_up)
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Option<Snapshot>> {
        self.snapshot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn verified_of(&self, family: &str) -> Option<Verified> {
        lookup_in(self.verified, family).copied()
    }

    fn tref(&self, family: &str, terms: &[String]) -> String {
        target_ref(family, terms)
    }

    fn size_of(&self, p: &RawPackage) -> Option<u64> {
        let path = p.installed_path.as_deref()?;
        let root = fixed_root_candidate(path)?;
        // 고정 드라이브가 아니면 열지 않는다(불변식 10 — 네트워크·이동식 경로)
        (self.backend.drive_kind(&root) == DriveKind::Fixed).then(|| self.backend.folder_size(path)).flatten()
    }

    /// 목록 — 패키지를 열거해 D-3 조건으로 거르고, 실행 중 검사·"제거할 수 없음" 기록·재설치 감지(F-33.6)를 붙여 새 식별자·토큰을 발급한다.
    pub fn list(&self, conn: &Connection, now_ms: i64) -> Result<ListView, CoreError> {
        let all = self.backend.packages().map_err(|_| CoreError::text(ErrorCode::Internal, crate::i18n::table::resp_tools::APPS_LIST_FAILED.key))?;
        let terms = self.backend.user_terms();
        let running = self.backend.running_package_full_names().map(lower_set);
        let running_checked = running.is_ok();
        let running = running.unwrap_or_default();
        let failed = record::failed_targets(conn).unwrap_or_default();
        // 재설치 감지: 지금 있는 모든 패키지의 패밀리(가린 값) — 그 행이 다시 보이면 `reverted`
        let present: BTreeSet<String> = all.iter().map(|p| self.tref(&p.family_name, &terms)).collect();
        let mut reverted_now = 0;
        let mut removed = Vec::new();
        for row in record::removed_rows(conn, REMOVED_LIMIT).unwrap_or_default() {
            if present.contains(&row.target_ref) {
                if record::mark_reverted(conn, row.change_id, now_ms).unwrap_or(0) == 1 {
                    reverted_now += 1;
                }
                continue;
            }
            let family = valid_family(&row.target_ref).then(|| row.target_ref.clone());
            let verified = family.as_deref().and_then(|f| self.verified_of(f));
            removed.push(RemovedEntry { change_id: row.change_id, target_ref: row.target_ref, family, verified, state: row.state });
        }
        let mut apps: Vec<AppEntry> = all
            .iter()
            .filter(|p| eligible(p))
            .map(|p| {
                let verified = self.verified_of(&p.family_name);
                AppEntry {
                    full_name: p.full_name.clone(),
                    family: p.family_name.clone(),
                    version: p.version.clone(),
                    display_name: p.display_name.clone(),
                    publisher: p.publisher.clone(),
                    size_bytes: self.size_of(p),
                    verified,
                    grade: AppGrade::of(verified.is_some()),
                    unremovable: failed.contains(&self.tref(&p.family_name, &terms)),
                    running: running.contains(&p.full_name.to_lowercase()),
                }
            })
            .collect();
        apps.sort_by(|a, b| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()).then_with(|| a.family.cmp(&b.family)));
        let new_id = || crate::winset::confirm::random_token().ok_or_else(|| CoreError::new(ErrorCode::Internal));
        let token = new_id()?;
        let mut items = Vec::with_capacity(apps.len() + removed.len());
        let mut view_apps = Vec::with_capacity(apps.len());
        let mut view_removed = Vec::with_capacity(removed.len());
        for a in apps {
            let id = new_id()?;
            view_apps.push((id.clone(), a.clone()));
            items.push(Listed { id, item: Item::Installed(a) });
        }
        for r in removed {
            let id = new_id()?;
            view_removed.push((id.clone(), r.clone()));
            items.push(Listed { id, item: Item::Removed(r) });
        }
        *self.slot() = Some(Snapshot { token: token.clone(), created_ms: now_ms, items });
        Ok(ListView {
            preview_token: token,
            expires_at_ms: now_ms.saturating_add(PREVIEW_TTL_MS),
            apps: view_apps,
            removed: view_removed,
            running_checked,
            reverted_now,
        })
    }

    fn lookup_item(&self, package_id: &str, token: Option<&str>, now_ms: i64) -> Result<Item, CoreError> {
        let slot = self.slot();
        let snap = slot.as_ref().ok_or_else(expired)?;
        if let Some(t) = token {
            let same = crate::peers::crypto::constant_time_eq(snap.token.as_bytes(), t.as_bytes());
            let fresh = (0..=PREVIEW_TTL_MS).contains(&(now_ms - snap.created_ms));
            if !same || !fresh {
                return Err(expired());
            }
        }
        snap.items
            .iter()
            .find(|i| crate::peers::crypto::constant_time_eq(i.id.as_bytes(), package_id.as_bytes()))
            .map(|i| i.item.clone())
            .ok_or_else(expired)
    }

    /// 설치된 앱 식별자들을 찾는다(중복·빈 목록·상한 초과·제거한 앱 식별자 = `INVALID_REQUEST`).
    fn lookup_installed(&self, ids: &[String], token: &str, now_ms: i64) -> Result<Vec<(String, AppEntry)>, CoreError> {
        if ids.is_empty() || ids.len() > MAX_PER_REQUEST {
            return Err(CoreError::invalid_text("tools.err.package_ids_count"));
        }
        let unique: BTreeSet<&String> = ids.iter().collect();
        if unique.len() != ids.len() {
            return Err(CoreError::invalid_text("tools.err.package_ids_dup"));
        }
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            match self.lookup_item(id, Some(token), now_ms)? {
                Item::Installed(a) => out.push((id.clone(), a)),
                Item::Removed(_) => return Err(CoreError::invalid_text(crate::i18n::table::resp_tools::APPS_NOT_REMOVABLE_ID.key)),
            }
        }
        Ok(out)
    }

    fn risk_picks(entries: &[(String, AppEntry)]) -> BTreeSet<RiskPick> {
        entries
            .iter()
            .filter(|(_, a)| a.grade.is_risk())
            .map(|(id, _)| RiskPick { key: CATALOG_KEY_REMOVE.to_owned(), direction: id.clone() })
            .collect()
    }

    /// 위험 경고 창의 [실행](F-00.17·F-24.6): 요청한 앱 중 **재설치 미확인 앱**(위험 I) 집합에 묶인 1회용·5분 토큰. 미확인 앱이 없으면
    /// `INVALID_REQUEST`(토큰이 필요 없다). 자리는 하나 — 새 토큰이 나오면 이전 토큰은 사라진다(R9 `ConfirmStore`).
    pub fn confirm_risk(&self, package_ids: &[String], preview_token: &str, now_ms: i64) -> Result<String, CoreError> {
        let entries = self.lookup_installed(package_ids, preview_token, now_ms)?;
        let picks: Vec<RiskPick> = Self::risk_picks(&entries).into_iter().collect();
        if picks.is_empty() {
            return Err(CoreError::invalid_text("tools.err.no_risk_no_token"));
        }
        self.confirm.issue(&picks, now_ms).ok_or_else(|| CoreError::new(ErrorCode::Internal))
    }

    /// 제거(F-33.3·D-2·D-3·불변식 5) — 머리말의 거부 순서와 기록 규칙.
    pub fn remove(
        &self,
        conn: &Connection,
        package_ids: &[String],
        preview_token: &str,
        risk_token: Option<&str>,
        now_ms: i64,
    ) -> Result<RemoveReport, CoreError> {
        let entries = self.lookup_installed(package_ids, preview_token, now_ms)?;
        let guard = self.lock()?;
        let fresh = self.backend.packages().map_err(|_| CoreError::text(ErrorCode::Internal, crate::i18n::table::resp_tools::APPS_LIST_FAILED.key))?;
        for (_, a) in &entries {
            let now = fresh.iter().find(|p| p.family_name.eq_ignore_ascii_case(&a.family)).ok_or_else(expired)?;
            if now.full_name != a.full_name {
                return Err(expired());
            }
            if !eligible(now) {
                return Err(CoreError::invalid_text(crate::i18n::table::resp_tools::APPS_NOT_REMOVABLE_ID.key));
            }
        }
        // D-2: 실행 중이면 제거하지 않는다(검사 실패 = 제거하지 않음 — fail-closed)
        let running = lower_set(self.backend.running_package_full_names().map_err(|_| CoreError::text(ErrorCode::Internal, crate::i18n::table::resp_tools::APPS_RUNNING_CHECK_FAILED.key))?);
        let busy_apps = entries.iter().filter(|(_, a)| running.contains(&a.full_name.to_lowercase())).count();
        if busy_apps > 0 {
            return Err(CoreError::localized(ErrorCode::AppRunning, crate::i18n::Msg::new("tools.err.apps_running").with("busy_apps", busy_apps.to_string())));
        }
        // F-00.17: 미확인 앱이 섞이면 경고 창 토큰 필수(정확히 그 집합)
        let needed = Self::risk_picks(&entries);
        if !needed.is_empty() {
            let token = risk_token.ok_or_else(|| CoreError::new(ErrorCode::RiskNotConfirmed))?;
            self.confirm.take(token, &needed, now_ms).map_err(|_| CoreError::new(ErrorCode::RiskNotConfirmed))?;
        }
        let terms = self.backend.user_terms();
        let rows: Vec<NewRow> = entries
            .iter()
            .map(|(_, a)| NewRow { target_ref: self.tref(&a.family, &terms), grade: a.grade, before_json: encode_present(&a.full_name, &a.version) })
            .collect();
        let pending = record::insert_pending(conn, &rows, now_ms).map_err(internal)?;
        let _inflight = {
            let mut s = self.inflight.lock().unwrap_or_else(PoisonError::into_inner);
            s.extend(pending.change_ids.iter().copied());
            Inflight { set: Arc::clone(&self.inflight), ids: pending.change_ids.clone() }
        };
        let mut items = Vec::with_capacity(entries.len());
        for ((id, a), change_id) in entries.iter().zip(pending.change_ids.iter().copied()) {
            // R12I-L4: 이 앱의 제거는 최대 REMOVE_WAIT 를 기다린다 — 그동안 잠금이 낡음으로 넘겨지지 않게 생존 표시를 다시 적는다
            guard.extend(REMOVE_HOLD.max(self.limits.give_up));
            let out = self.remove_one(conn, id, a, change_id, now_ms)?;
            self.after_item(id, &out);
            items.push(out);
        }
        if record::pending_in_batch(conn, pending.batch_id).map_err(internal)? == 0 {
            store::finish_batch(conn, pending.batch_id, now_ms).map_err(internal)?;
        }
        Ok(RemoveReport { batch_id: pending.batch_id, items })
    }

    /// 패키지 하나: 제거 직전 실행 중 검사 → 제거 → 다시 열거 → 행 확정.
    fn remove_one(&self, conn: &Connection, id: &str, a: &AppEntry, change_id: i64, now_ms: i64) -> Result<ItemOutcome, CoreError> {
        let settle = |result: ChangeResult, state: ChangeState, verified: Option<&str>, code: Option<&str>| -> Result<(), CoreError> {
            store::settle_change(conn, change_id, result, state, verified, code, (result == ChangeResult::Ok).then_some(now_ms)).map_err(internal)?;
            Ok(())
        };
        let outcome = |result, state, error_code, hresult| ItemOutcome { package_id: id.to_owned(), change_id, result, state, error_code, hresult };
        let still_running = self.backend.running_package_full_names().map(lower_set).map(|s| s.contains(&a.full_name.to_lowercase()));
        if !matches!(still_running, Ok(false)) {
            settle(ChangeResult::NotApplied, ChangeState::NotApplied, None, Some(ErrorCode::AppRunning.as_str()))?;
            return Ok(outcome(ChangeResult::NotApplied, ChangeState::NotApplied, Some(ErrorCode::AppRunning.as_str()), None));
        }
        match self.backend.remove_package(&a.full_name) {
            RemoveOutcome::Unknown => Ok(outcome(ChangeResult::Pending, ChangeState::Pending, None, None)),
            RemoveOutcome::Failed(hr) if hr == E_ACCESSDENIED => {
                let code = ErrorCode::ElevationRequired.as_str();
                settle(ChangeResult::Failed, ChangeState::NotApplied, None, Some(code))?;
                Ok(outcome(ChangeResult::Failed, ChangeState::NotApplied, Some(code), Some(hresult_text(hr))))
            }
            RemoveOutcome::Failed(hr) => {
                let text = hresult_text(hr);
                settle(ChangeResult::Failed, ChangeState::NotApplied, None, Some(&text))?;
                Ok(outcome(ChangeResult::Failed, ChangeState::NotApplied, Some(ErrorCode::AppRemoveFailed.as_str()), Some(text)))
            }
            RemoveOutcome::Completed => {
                let Ok(now) = self.backend.packages() else {
                    // 다시 열거하지 못함 — 결과 모름(다음 목록·시작 때 확정)
                    return Ok(outcome(ChangeResult::Pending, ChangeState::Pending, None, None));
                };
                match now.iter().find(|p| p.family_name.eq_ignore_ascii_case(&a.family)) {
                    None => {
                        let state = if a.grade.is_risk() { ChangeState::Irreversible } else { ChangeState::Applied };
                        settle(ChangeResult::Ok, state, Some(&encode_absent()), None)?;
                        Ok(outcome(ChangeResult::Ok, state, None, None))
                    }
                    Some(p) => {
                        let code = ErrorCode::NotApplied.as_str();
                        settle(ChangeResult::NotApplied, ChangeState::NotApplied, Some(&encode_present(&p.full_name, &p.version)), Some(code))?;
                        Ok(outcome(ChangeResult::NotApplied, ChangeState::NotApplied, Some(code), None))
                    }
                }
            }
        }
    }

    /// 목록 자리 갱신: 제거된 앱은 같은 식별자로 "제거한 앱" 이 되고(바로 [스토어에서 다시 받기] 가능), 실패한 앱은 "제거할 수 없음".
    fn after_item(&self, id: &str, out: &ItemOutcome) {
        let mut slot = self.slot();
        let Some(snap) = slot.as_mut() else { return };
        let Some(listed) = snap.items.iter_mut().find(|i| i.id == id) else { return };
        let Item::Installed(a) = &mut listed.item else { return };
        if out.result == ChangeResult::Ok {
            let terms = self.backend.user_terms();
            let tref = self.tref(&a.family, &terms);
            let family = valid_family(&tref).then(|| tref.clone());
            listed.item = Item::Removed(RemovedEntry { change_id: out.change_id, target_ref: tref, family, verified: a.verified, state: out.state });
        } else if out.result == ChangeResult::Failed {
            a.unremovable = true;
        }
    }

    /// [스토어에서 다시 받기](F-33.6·D-9·L-3): 그 앱의 Store 화면을 연다(내려받지 않는다). 링크는 코드가 만든 고정 형식뿐.
    pub fn open_store(&self, package_id: &str, now_ms: i64) -> Result<String, CoreError> {
        let (family, verified) = match self.lookup_item(package_id, None, now_ms)? {
            Item::Installed(a) => (Some(a.family), a.verified),
            Item::Removed(r) => (r.family, r.verified),
        };
        let family = family.ok_or_else(|| CoreError::invalid_text(crate::i18n::table::resp_tools::APPS_NO_STORE_LINK.key))?;
        let uri = store_uri(&family, verified.map(|v| v.product_id)).ok_or_else(|| CoreError::invalid_text(crate::i18n::table::resp_tools::APPS_NO_STORE_LINK.key))?;
        match self.backend.launch_uri(&uri) {
            Ok(true) => Ok(uri),
            _ => Err(CoreError::text(ErrorCode::Internal, crate::i18n::table::resp_tools::APPS_STORE_OPEN_FAILED.key)),
        }
    }

    /// 시작 때 한 번·목록 때: 이 도구의 `pending` 행(돌고 있는 제거의 행은 빼고)을 실제 상태로 확정한다 — 그 패밀리가 없으면 `ok`
    /// (주의 `applied`·위험 I `irreversible`), 있으면 `not_applied`. 패키지를 열거하지 못하면 아무것도 바꾸지 않는다(결과 모름 그대로).
    /// 다른 도구·설정 행은 건드리지 않는다. 변경이 돌고 있으면(잠금) `BUSY`.
    pub fn recover_pending(&self, conn: &Connection, now_ms: i64) -> Result<RecoverReport, CoreError> {
        let _guard = self.lock()?;
        let inflight = self.inflight.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let rows: Vec<_> =
            store::pending_tool_changes(conn).map_err(internal)?.into_iter().filter(|r| record::is_apps_key(&r.catalog_key) && !inflight.contains(&r.id)).collect();
        let mut rep = RecoverReport::default();
        if rows.is_empty() {
            return Ok(rep);
        }
        let Ok(all) = self.backend.packages() else {
            rep.left_pending = rows.len();
            return Ok(rep);
        };
        let terms = self.backend.user_terms();
        let present: BTreeMap<String, &RawPackage> = all.iter().map(|p| (self.tref(&p.family_name, &terms), p)).collect();
        let mut batches = BTreeSet::new();
        for row in rows {
            let tref = record::target_ref_of(conn, row.id).map_err(internal)?;
            let hit = tref.as_deref().and_then(|t| present.get(t));
            let (result, state, verified, code) = match (tref.as_deref(), hit) {
                (None, _) => (ChangeResult::NotApplied, ChangeState::NotApplied, None, Some("unknown_after_crash".to_owned())),
                (Some(_), Some(p)) => (ChangeResult::NotApplied, ChangeState::NotApplied, Some(encode_present(&p.full_name, &p.version)), Some("NOT_APPLIED".to_owned())),
                (Some(_), None) => (ChangeResult::Ok, record::success_state(row.grade), Some(encode_absent()), None),
            };
            store::settle_change(conn, row.id, result, state, verified.as_deref(), code.as_deref(), (result == ChangeResult::Ok).then_some(now_ms))
                .map_err(internal)?;
            if result == ChangeResult::Ok {
                rep.ok += 1;
            } else {
                rep.not_applied += 1;
            }
            batches.insert(row.batch_id);
        }
        for b in batches {
            if record::pending_in_batch(conn, b).map_err(internal)? == 0 && store::finish_batch(conn, b, now_ms).map_err(internal)?.is_some() {
                rep.batches_closed += 1;
            }
        }
        Ok(rep)
    }

    /// 목록 때(M-10 "다음 열거에서 확정"): 돌고 있는 변경이 없으면 남은 `pending` 행을 확정한다. 실패는 목록을 막지 않는다.
    pub fn settle_unknown(&self, conn: &Connection, now_ms: i64) -> Option<RecoverReport> {
        self.recover_pending(conn, now_ms).ok()
    }
}
