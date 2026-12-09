//! 병합·원복 서비스 — 미리보기 토큰(1회용, 10분), 되돌림 기록, 원자적 교체, 다시 읽어 검증, 실패 시 즉시 복구.
//!
//! ## 쓰기 절차 (D-5 ①~⑤, F-04.2 정정안)
//! 1. 읽기: 대상이 재분석 지점(심볼릭 링크·정션)·폴더·읽기 전용이면 **쓰기 0**(I-H4). 엄격 JSON 검사 실패도 쓰기 0.
//! 2. 미리보기 때의 해시와 지금 해시가 다르면 중단 — 다시 미리보기(I-H6 첫째 확인).
//! 3. **되돌림 기록**을 데이터 폴더에 먼저 쓴다(I-H1). 원본이 없었으면 그다음 뼈대 `{}` 를 `create_new` 로 만든다.
//! 4. 같은 폴더 고정 이름 임시 파일 `settings.json.pcdeck-tmp` 에 새 바이트를 쓰고 디스크에 반영.
//! 5. 대상 해시를 **다시** 확인(교체 직전 외부 수정 → 중단, I-H6 둘째 확인).
//! 6. `ReplaceFileW` 로 교체(I-H5 — 반쯤 쓴 대상 파일은 생기지 않는다: 쓰는 것은 늘 임시 파일).
//! 7. 다시 읽어 해시 H1 + 구문 검사. 다르면 메모리의 원본 바이트로 즉시 복구 → `verify_failed`·`restored_from_backup` 기록.
//!
//! **임시 파일이 남는 경우**(지우지 않는다 — 삭제 금지): 4~6 사이에서 멈추거나(중단·외부 수정·교체 실패) 복구 중 교체가
//! 실패한 때. 이름이 고정이라 하나를 넘지 않고, 다음 쓰기가 덮어써 교체되면 사라진다. [`HookStatus::temp_left`] 로 보인다.
//!
//! 시험 전용 중단 주입([`HookFault`])은 R3 `storage/fault.rs` 와 같은 꼴 — 운영 경로는 훅이 없다.

use super::doc::{Doc, DocRefusal, Inspect, MAX_SETTINGS_BYTES};
use super::edit::{EditError, PlanRefusal};
use super::engine::{self, ByteUndo, EngineError, Hunk, RemoveBranch, SKELETON};
use super::fileio::{self, IoFail};
use super::home::{ClaudeHome, ClaudeHomeError, overlaps_real};
use super::ident::{HOOK_EXE_NAME, HookPlan, is_abs_windows_path};
use super::undo::{self, RecordKind, UndoRecord};
use crate::error::{CoreError, ErrorCode};
use crate::event_log::Level;
use crate::home::RunMode;
use crate::storage::fsops::hash;
use crate::storage::preview::TokenBook;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};

/// 되돌림 기록을 찾을 때 보는 최근 기록 수 상한.
const MAX_RECORDS_SCANNED: usize = 64;

/// 시험 전용 중단 지점.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HookFault {
    /// 되돌림 기록을 쓴 직후
    AfterUndoRecord,
    /// 원본이 없어 뼈대를 만든 직후
    AfterSkeleton,
    /// 임시 파일을 절반만 쓰고 멈춤(쓰는 도중 죽은 것과 같음)
    TempPartial,
    /// 임시 파일을 다 쓴 뒤, 교체 직전 재확인 전(시험이 여기서 대상 파일을 바꿔 I-H6 을 본다)
    BeforeRecheck,
    /// 재확인 뒤, 교체 호출 전
    BeforeReplace,
    /// 교체 호출 뒤, 다시 읽기 전
    AfterReplace,
    /// 다시 읽은 결과를 "다름" 으로 취급(검증 실패 → 즉시 복구 경로)
    CorruptReadback,
}

/// `true` = 그 자리에서 멈춤(`CorruptReadback` 은 "검증 실패로 봄").
pub type HookFaultHook = Box<dyn Fn(HookFault) -> bool + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookAction {
    Install,
    Remove,
}

impl HookAction {
    pub fn as_str(self) -> &'static str {
        match self {
            HookAction::Install => "install",
            HookAction::Remove => "remove",
        }
    }

    pub fn parse(s: &str) -> Option<HookAction> {
        match s {
            "install" => Some(HookAction::Install),
            "remove" => Some(HookAction::Remove),
            _ => None,
        }
    }
}

/// 미리보기 토큰이 묶는 것.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookGrant {
    pub action: HookAction,
    pub remove_legacy: bool,
    /// 미리보기 때 파일 해시(`None` = 파일 없음)
    pub before_sha: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HookError {
    /// Claude 홈 폴더가 없다(F-04.1 — 이 기능 없음)
    NoClaudeHome,
    Guard(ClaudeHomeError),
    /// 대상이 손대면 안 되는 종류(`reparse`·`directory`·`readonly`)
    Unsafe(&'static str),
    Doc(DocRefusal),
    Plan(PlanRefusal),
    /// 계산·검사 실패(사유 코드) — 쓰지 않음
    Engine(&'static str),
    /// 토큰 없음·만료·이미 씀
    TokenInvalid,
    /// 다른 동작의 토큰
    TokenAction,
    /// 미리보기 뒤(또는 교체 직전) 파일이 바뀜 — 다시 미리보기
    Changed,
    /// 파일 입출력 실패(단계, Win32 코드). `restored` = 대상이 원본 바이트로 확인됨
    Io { stage: &'static str, code: u32, restored: bool },
    /// 시험 중단 주입
    Interrupted(HookFault),
    /// 쓴 뒤 다시 읽은 결과가 다름. `restored` = 원본으로 되돌렸고 해시가 맞음
    VerifyFailed { restored: bool },
    /// 중계기 경로가 `…\pcdeck-hook.exe` 절대 경로가 아님
    BadExe,
}

impl HookError {
    pub fn code(&self) -> &'static str {
        match self {
            HookError::NoClaudeHome => "no_claude_home",
            HookError::Guard(_) => "guard",
            HookError::Unsafe(c) => c,
            HookError::Doc(d) => d.code(),
            HookError::Plan(PlanRefusal::RootNotObject) => "root_not_object",
            HookError::Plan(PlanRefusal::HooksNotObject) => "hooks_not_object",
            HookError::Plan(PlanRefusal::EventNotArray(_)) => "event_not_array",
            HookError::Plan(PlanRefusal::Internal) => "plan_internal",
            HookError::Engine(c) => c,
            HookError::TokenInvalid => "token_invalid",
            HookError::TokenAction => "token_action",
            HookError::Changed => "changed",
            HookError::Io { .. } => "io",
            HookError::Interrupted(_) => "interrupted",
            HookError::VerifyFailed { .. } => "verify_failed",
            HookError::BadExe => "bad_exe",
        }
    }

    /// IF-09 오류(문구에 경로·값 없음).
    pub fn to_core(&self) -> CoreError {
        use crate::i18n::Msg;
        let invalid = CoreError::invalid_text;
        match self {
            HookError::NoClaudeHome => invalid("hooks.error.no_home"),
            HookError::Guard(e) => CoreError::with_message(ErrorCode::Internal, format!("{e}")),
            HookError::Unsafe("reparse") => invalid("hooks.error.reparse"),
            HookError::Unsafe("readonly") => invalid("hooks.error.readonly"),
            HookError::Unsafe(_) => invalid("hooks.error.not_file"),
            HookError::Doc(d) => CoreError::invalid_msg(d.msg()),
            HookError::Plan(PlanRefusal::EventNotArray(ev)) => {
                CoreError::invalid_msg(Msg::new("hooks.error.event_not_array").with("ev", ev.to_string()))
            }
            HookError::Plan(PlanRefusal::HooksNotObject) => invalid("hooks.error.hooks_not_object"),
            HookError::Plan(_) | HookError::Engine(_) => CoreError::text(ErrorCode::Internal, "hooks.error.plan_failed"),
            HookError::TokenInvalid => CoreError::new(ErrorCode::PreviewExpired),
            HookError::TokenAction => invalid("hooks.error.token_action"),
            HookError::Changed => CoreError::text(ErrorCode::PreviewExpired, "hooks.error.changed"),
            HookError::Io { stage, code, restored } => CoreError::localized(
                ErrorCode::Internal,
                Msg::new(if *restored { "hooks.error.io_restored" } else { "hooks.error.io_check" })
                    .with("stage", stage.to_string())
                    .with("code", code.to_string()),
            ),
            HookError::Interrupted(_) => CoreError::text(ErrorCode::Internal, "hooks.error.interrupted"),
            HookError::VerifyFailed { restored } => CoreError::text(
                ErrorCode::Internal,
                if *restored { "hooks.error.verify_restored" } else { "hooks.error.verify_unknown" },
            ),
            HookError::BadExe => CoreError::text(ErrorCode::Internal, "hooks.error.bad_exe"),
        }
    }
}

impl From<EngineError> for HookError {
    fn from(e: EngineError) -> Self {
        match e {
            EngineError::Doc(d) => HookError::Doc(d),
            EngineError::Plan(p) => HookError::Plan(p),
            EngineError::Edit(EditError::Overlap) => HookError::Engine("edit_overlap"),
            EngineError::Edit(EditError::Mismatch) => HookError::Engine("edit_mismatch"),
            EngineError::Verify(c) => HookError::Engine(c),
        }
    }
}

/// 서비스 설정.
#[derive(Clone, Debug)]
pub struct HookServiceConfig {
    pub home: ClaudeHome,
    /// pcdeck 데이터 폴더(되돌림 기록은 그 안 `claude-hook\`)
    pub data_dir: PathBuf,
    /// 현재 설치의 `pcdeck-hook.exe` 절대 경로
    pub hook_exe: PathBuf,
    pub plan: HookPlan,
    /// 관리 정책 설정 파일(있으면 `disableAllHooks`·`allowManagedHooksOnly` 를 읽기만). 위치는 미대조(H-M1) — 부르는 쪽이 준다.
    pub managed_settings: Option<PathBuf>,
}

/// 관리 정책 파일에서 읽은 값.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ManagedPolicy {
    /// `"not_configured"` / `"absent"` / `"read"` / `"unreadable"`
    pub read: &'static str,
    pub disable_all_hooks: Option<bool>,
    pub allow_managed_hooks_only: Option<bool>,
}

/// `claude.hook_status`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookStatus {
    pub claude_home_found: bool,
    pub settings_found: bool,
    /// `"unavailable"`(홈 없음) / `"unreadable"`(검사 실패) / `"not_installed"` / `"partial"` / `"installed"`
    pub state: &'static str,
    pub problem: Option<(&'static str, CoreError)>,
    pub inspect: Inspect,
    pub managed: ManagedPolicy,
    /// 우선순위 적용 뒤 `disableAllHooks`(관리 정책 > 사용자 파일 — 프로젝트·로컬 설정은 보지 않음)
    pub disable_all_hooks_effective: bool,
    pub temp_left: bool,
    pub hook_exe: String,
    pub hook_exe_found: bool,
    pub planned_events: Vec<&'static str>,
    /// 지금 파일이 마지막 연결 직후 그대로라 해제가 바이트 동일로 될 수 있음
    pub byte_restore_ready: bool,
}

/// `claude.hook_preview`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookPreview {
    pub action: HookAction,
    pub changes: bool,
    pub original_absent: bool,
    pub added: Vec<&'static str>,
    pub already: Vec<&'static str>,
    pub legacy_found: usize,
    pub legacy_removed: usize,
    pub removed_handlers: usize,
    /// 해제 미리보기의 갈래
    pub branch: Option<RemoveBranch>,
    pub hunks: Vec<Hunk>,
    pub inspect: Inspect,
    pub token: Option<String>,
}

/// 연결·해제 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteOutcome {
    pub action: HookAction,
    /// 연결: `"installed"`/`"already"` · 해제: [`RemoveBranch::as_str`]
    pub result: &'static str,
    pub added: Vec<&'static str>,
    pub removed_handlers: usize,
    pub legacy_removed: usize,
    /// 되돌림 기록 파일 이름(썼으면)
    pub record: Option<String>,
    pub disable_all_hooks_effective: bool,
}

pub struct HookService {
    cfg: HookServiceConfig,
    exe: String,
    book: Mutex<TokenBook<HookGrant>>,
    op: Mutex<()>,
    seq: AtomicU32,
    fault: Option<HookFaultHook>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn sha_hex(b: &[u8]) -> Option<String> {
    hash::sha256(b).ok().map(|d| hash::hex(&d))
}

impl HookService {
    pub fn new(cfg: HookServiceConfig) -> Result<HookService, HookError> {
        let exe = cfg.hook_exe.to_str().ok_or(HookError::BadExe)?.to_owned();
        // 글자 그대로의 마지막 조각(`Path::file_name` 은 끝 구분자를 무시하므로 `…\pcdeck-hook.exe\` 를 통과시킨다)
        let name_ok = exe.rsplit(['\\', '/']).next().is_some_and(|n| n.eq_ignore_ascii_case(HOOK_EXE_NAME));
        if !is_abs_windows_path(&exe) || !name_ok || exe.chars().any(char::is_control) {
            return Err(HookError::BadExe);
        }
        if cfg.home.mode() == RunMode::Test {
            // 되돌림 기록 폴더도 실제 Claude 홈과 겹치면 안 된다.
            let real = super::home::RealClaudeRoots::from_os(&crate::home::ProcessEnv).map_err(HookError::Guard)?;
            if overlaps_real(&cfg.data_dir, &real) {
                return Err(HookError::Guard(ClaudeHomeError::OverlapsReal));
            }
        }
        Ok(HookService {
            cfg,
            exe,
            book: Mutex::new(TokenBook::new("hk")),
            op: Mutex::new(()),
            seq: AtomicU32::new(0),
            fault: None,
        })
    }

    /// 시험 전용 중단 주입.
    pub fn with_fault(mut self, hook: HookFaultHook) -> HookService {
        self.fault = Some(hook);
        self
    }

    pub fn config(&self) -> &HookServiceConfig {
        &self.cfg
    }

    fn hit(&self, f: HookFault) -> bool {
        self.fault.as_ref().is_some_and(|h| h(f))
    }

    fn target(&self) -> Result<PathBuf, HookError> {
        let p = self.cfg.home.settings_path();
        self.cfg.home.guard(&p).map_err(HookError::Guard)?;
        Ok(p)
    }

    fn temp(&self) -> Result<PathBuf, HookError> {
        let p = self.cfg.home.temp_path();
        self.cfg.home.guard(&p).map_err(HookError::Guard)?;
        Ok(p)
    }

    fn records_dir(&self) -> PathBuf {
        self.cfg.data_dir.join(undo::DIR_NAME)
    }

    fn home_found(&self) -> bool {
        self.cfg.home.guard(self.cfg.home.dir()).is_ok()
            && matches!(fileio::stat(self.cfg.home.dir()), Ok(Some(s)) if s.directory)
    }

    /// 대상 읽기(없으면 `None`). 링크·폴더·읽기 전용이면 거부.
    fn read_target(&self) -> Result<Option<Vec<u8>>, HookError> {
        let p = self.target()?;
        let st = fileio::stat(&p).map_err(|e| io_err("stat", e))?;
        let Some(st) = st else { return Ok(None) };
        if st.reparse {
            return Err(HookError::Unsafe("reparse"));
        }
        if st.directory {
            return Err(HookError::Unsafe("directory"));
        }
        if st.readonly {
            return Err(HookError::Unsafe("readonly"));
        }
        match fileio::read_capped(&p, MAX_SETTINGS_BYTES as u64) {
            Ok(b) => Ok(Some(b)),
            Err(IoFail::Missing) => Ok(None),
            Err(IoFail::TooLarge) => Err(HookError::Doc(DocRefusal::TooLarge)),
            Err(e) => Err(io_err("read", e)),
        }
    }

    fn managed(&self) -> ManagedPolicy {
        let Some(p) = &self.cfg.managed_settings else { return ManagedPolicy { read: "not_configured", ..Default::default() } };
        if self.cfg.home.mode() == RunMode::Test {
            let real = super::home::RealClaudeRoots::from_os(&crate::home::ProcessEnv);
            if real.map_or(true, |r| overlaps_real(p, &r)) {
                return ManagedPolicy { read: "unreadable", ..Default::default() };
            }
        }
        match fileio::read_capped(p, MAX_SETTINGS_BYTES as u64) {
            Err(IoFail::Missing) => ManagedPolicy { read: "absent", ..Default::default() },
            Err(_) => ManagedPolicy { read: "unreadable", ..Default::default() },
            Ok(b) => match Doc::load(&b) {
                Ok(d) => ManagedPolicy {
                    read: "read",
                    disable_all_hooks: d.value.get("disableAllHooks").and_then(crate::json::Value::as_bool),
                    allow_managed_hooks_only: d.value.get("allowManagedHooksOnly").and_then(crate::json::Value::as_bool),
                },
                Err(_) => ManagedPolicy { read: "unreadable", ..Default::default() },
            },
        }
    }

    /// 지금 해시와 H1 이 같은 가장 최근 연결 기록.
    fn matching_install_record(&self, target: &Path, sha_now: &str) -> Option<UndoRecord> {
        let dir = self.records_dir();
        let mut names: Vec<((i64, u32), String)> =
            fileio::list_names(&dir).ok()?.into_iter().filter_map(|n| undo::name_key(&n).map(|k| (k, n))).collect();
        names.sort_by(|a, b| b.0.cmp(&a.0));
        let target_s = target.to_str()?;
        names.into_iter().take(MAX_RECORDS_SCANNED).find_map(|(_, n)| {
            let bytes = fileio::read_capped(&dir.join(&n), undo::MAX_RECORD_BYTES).ok()?;
            let r = UndoRecord::parse(std::str::from_utf8(&bytes).ok()?)?;
            (r.kind == RecordKind::Install && r.target == target_s && r.h1 == sha_now).then_some(r)
        })
    }

    fn write_record(&self, rec: &UndoRecord) -> Result<String, HookError> {
        let dir = self.records_dir();
        fileio::ensure_dir(&dir).map_err(|e| io_err("record_dir", e))?;
        for _ in 0..16 {
            let name = rec.file_name(self.seq.fetch_add(1, Ordering::SeqCst));
            match fileio::create_new(&dir.join(&name), rec.to_json().as_bytes()) {
                Ok(()) => return Ok(name),
                Err(IoFail::Exists) => continue,
                Err(e) => return Err(io_err("record", e)),
            }
        }
        Err(HookError::Io { stage: "record", code: 0, restored: true })
    }

    // ------------------------------------------------------------------ 상태

    pub fn status(&self) -> HookStatus {
        let managed = self.managed();
        let hook_exe_found = matches!(fileio::stat(&self.cfg.hook_exe), Ok(Some(s)) if !s.directory);
        let mut st = HookStatus {
            claude_home_found: self.home_found(),
            settings_found: false,
            state: "unavailable",
            problem: None,
            inspect: Inspect::default(),
            disable_all_hooks_effective: managed.disable_all_hooks == Some(true),
            managed,
            temp_left: false,
            hook_exe: self.exe.clone(),
            hook_exe_found,
            planned_events: self.cfg.plan.events.iter().map(|p| p.event.as_str()).collect(),
            byte_restore_ready: false,
        };
        if !st.claude_home_found {
            return st;
        }
        st.temp_left = self.temp().ok().is_some_and(|t| matches!(fileio::stat(&t), Ok(Some(_))));
        let bytes = match self.read_target() {
            Ok(b) => b,
            Err(e) => {
                st.state = "unreadable";
                st.settings_found = true;
                st.problem = Some((e.code(), e.to_core()));
                return st;
            }
        };
        let Some(bytes) = bytes else {
            st.state = "not_installed";
            return st;
        };
        st.settings_found = true;
        match Doc::load(&bytes) {
            Err(d) => {
                st.state = "unreadable";
                st.problem = Some((d.code(), CoreError::invalid_msg(d.msg())));
            }
            Ok(doc) => {
                st.inspect = Inspect::of(&doc.value, &self.exe, &self.cfg.plan);
                st.state = if st.inspect.missing.is_empty() {
                    "installed"
                } else if st.inspect.any_ours() {
                    "partial"
                } else {
                    "not_installed"
                };
                st.disable_all_hooks_effective = match st.managed.disable_all_hooks {
                    Some(v) => v,
                    None => st.inspect.disable_all_hooks == Some(true),
                };
                if let (Ok(t), Some(h)) = (self.target(), sha_hex(&bytes)) {
                    st.byte_restore_ready = self.matching_install_record(&t, &h).is_some();
                }
            }
        }
        st
    }

    // ------------------------------------------------------------------ 미리보기

    pub fn preview(&self, action: HookAction, remove_legacy: bool, now: i64) -> Result<HookPreview, HookError> {
        if !self.home_found() {
            return Err(HookError::NoClaudeHome);
        }
        let current = self.read_target()?;
        let before_sha = match &current {
            Some(b) => Some(sha_hex(b).ok_or(HookError::Engine("hash"))?),
            None => None,
        };
        let mut p = match action {
            HookAction::Install => {
                let calc = engine::install(current.as_deref(), &self.exe, &self.cfg.plan, remove_legacy)?;
                let base = Doc::load(&calc.base).map_err(HookError::Doc)?;
                HookPreview {
                    action,
                    changes: calc.changes(),
                    original_absent: calc.base_absent,
                    added: calc.added.clone(),
                    already: calc.already.clone(),
                    legacy_found: Inspect::of(&base.value, &self.exe, &self.cfg.plan).legacy,
                    legacy_removed: calc.legacy_removed,
                    removed_handlers: 0,
                    branch: None,
                    hunks: engine::hunks(&base.text, &calc.layers),
                    inspect: Inspect::of(&base.value, &self.exe, &self.cfg.plan),
                    token: None,
                }
            }
            HookAction::Remove => {
                let bytes = current.clone().unwrap_or_else(|| SKELETON.as_bytes().to_vec());
                let doc = Doc::load(&bytes).map_err(HookError::Doc)?;
                let inspect = Inspect::of(&doc.value, &self.exe, &self.cfg.plan);
                let calc = self.remove_calc(current.as_deref(), before_sha.as_deref(), remove_legacy)?;
                HookPreview {
                    action,
                    changes: calc.branch != RemoveBranch::NothingToRemove,
                    original_absent: current.is_none(),
                    added: Vec::new(),
                    already: Vec::new(),
                    legacy_found: inspect.legacy,
                    legacy_removed: if remove_legacy { inspect.legacy } else { 0 },
                    removed_handlers: calc.removed_handlers,
                    branch: Some(calc.branch),
                    hunks: engine::hunks(&doc.text, &calc.layers),
                    inspect,
                    token: None,
                }
            }
        };
        if p.changes {
            p.token = Some(lock(&self.book).issue(HookGrant { action, remove_legacy, before_sha }, now));
        }
        Ok(p)
    }

    fn remove_calc(&self, current: Option<&[u8]>, sha_now: Option<&str>, remove_legacy: bool) -> Result<engine::RemoveCalc, HookError> {
        let Some(cur) = current else {
            return Ok(engine::RemoveCalc { new: Vec::new(), layers: Vec::new(), branch: RemoveBranch::NothingToRemove, removed_handlers: 0 });
        };
        let target = self.target()?;
        let rec = sha_now.and_then(|h| self.matching_install_record(&target, h));
        let undo = rec.as_ref().map(|r| ByteUndo { h0: &r.h0, layers: &r.layers });
        Ok(engine::remove(cur, &self.exe, undo, remove_legacy, &sha_hex)?)
    }

    /// 토큰 확인 → 지금 파일 읽기 → 미리보기 때 해시와 대조 → 토큰 소모.
    fn take_grant(&self, token: &str, action: HookAction, now: i64) -> Result<(HookGrant, Option<Vec<u8>>), HookError> {
        let grant = lock(&self.book).peek(token, now).cloned().ok_or(HookError::TokenInvalid)?;
        if grant.action != action {
            return Err(HookError::TokenAction);
        }
        let current = self.read_target()?;
        let sha_now = match &current {
            Some(b) => Some(sha_hex(b).ok_or(HookError::Engine("hash"))?),
            None => None,
        };
        lock(&self.book).consume(token);
        if sha_now != grant.before_sha {
            return Err(HookError::Changed);
        }
        Ok((grant, current))
    }

    // ------------------------------------------------------------------ 연결

    pub fn install(&self, token: &str, now: i64, log: &mut dyn FnMut(&'static str, Level)) -> Result<WriteOutcome, HookError> {
        let _op = lock(&self.op);
        if !self.home_found() {
            return Err(HookError::NoClaudeHome);
        }
        let (grant, current) = self.take_grant(token, HookAction::Install, now)?;
        let calc = engine::install(current.as_deref(), &self.exe, &self.cfg.plan, grant.remove_legacy)?;
        let mut out = WriteOutcome {
            action: HookAction::Install,
            result: "already",
            added: calc.added.clone(),
            removed_handlers: 0,
            legacy_removed: calc.legacy_removed,
            record: None,
            disable_all_hooks_effective: false,
        };
        if calc.changes() {
            let h0 = sha_hex(&calc.base).ok_or(HookError::Engine("hash"))?;
            let h1 = sha_hex(&calc.new).ok_or(HookError::Engine("hash"))?;
            let target = self.target()?;
            let rec = UndoRecord {
                kind: RecordKind::Install,
                target: target.to_str().ok_or(HookError::Engine("path"))?.to_owned(),
                original_absent: calc.base_absent,
                h0: h0.clone(),
                h1: h1.clone(),
                created_at_ms: now,
                exe: self.exe.clone(),
                layers: calc.layers.clone(),
            };
            out.record = Some(self.write_record(&rec)?);
            if self.hit(HookFault::AfterUndoRecord) {
                return Err(HookError::Interrupted(HookFault::AfterUndoRecord));
            }
            if calc.base_absent {
                match fileio::create_new(&target, SKELETON.as_bytes()) {
                    Ok(()) => {}
                    Err(IoFail::Exists) => return Err(HookError::Changed),
                    Err(e) => return Err(io_err("skeleton", e)),
                }
                if self.hit(HookFault::AfterSkeleton) {
                    return Err(HookError::Interrupted(HookFault::AfterSkeleton));
                }
            }
            self.write_verified(&calc.base, &calc.new, &h0, &h1, log)?;
            log("install", Level::Info);
            out.result = "installed";
        }
        out.disable_all_hooks_effective = self.status().disable_all_hooks_effective;
        Ok(out)
    }

    // ------------------------------------------------------------------ 해제

    pub fn remove(&self, token: &str, now: i64, log: &mut dyn FnMut(&'static str, Level)) -> Result<WriteOutcome, HookError> {
        let _op = lock(&self.op);
        if !self.home_found() {
            return Err(HookError::NoClaudeHome);
        }
        let (grant, current) = self.take_grant(token, HookAction::Remove, now)?;
        let sha_now = current.as_deref().and_then(sha_hex);
        let calc = self.remove_calc(current.as_deref(), sha_now.as_deref(), grant.remove_legacy)?;
        let mut out = WriteOutcome {
            action: HookAction::Remove,
            result: calc.branch.as_str(),
            added: Vec::new(),
            removed_handlers: calc.removed_handlers,
            legacy_removed: 0,
            record: None,
            disable_all_hooks_effective: false,
        };
        if let (Some(cur), Some(h0), true) = (current.as_deref(), sha_now, calc.branch != RemoveBranch::NothingToRemove) {
            let h1 = sha_hex(&calc.new).ok_or(HookError::Engine("hash"))?;
            let target = self.target()?;
            let rec = UndoRecord {
                kind: RecordKind::Remove,
                target: target.to_str().ok_or(HookError::Engine("path"))?.to_owned(),
                original_absent: false,
                h0: h0.clone(),
                h1: h1.clone(),
                created_at_ms: now,
                exe: self.exe.clone(),
                layers: calc.layers.clone(),
            };
            out.record = Some(self.write_record(&rec)?);
            if self.hit(HookFault::AfterUndoRecord) {
                return Err(HookError::Interrupted(HookFault::AfterUndoRecord));
            }
            self.write_verified(cur, &calc.new, &h0, &h1, log)?;
            log("remove", Level::Info);
        }
        out.disable_all_hooks_effective = self.status().disable_all_hooks_effective;
        Ok(out)
    }

    // ------------------------------------------------------------------ 쓰기·검증·복구

    /// 임시 파일 → 재확인 → 교체 → 다시 읽어 검증. `base`/`h0` = 지금 대상(바꾸기 전), `new`/`h1` = 쓸 내용.
    fn write_verified(&self, base: &[u8], new: &[u8], h0: &str, h1: &str, log: &mut dyn FnMut(&'static str, Level)) -> Result<(), HookError> {
        let target = self.target()?;
        let temp = self.temp()?;
        if self.hit(HookFault::TempPartial) {
            let _ = fileio::write_temp(&temp, new.get(..new.len() / 2).unwrap_or(&[]));
            return Err(HookError::Interrupted(HookFault::TempPartial));
        }
        fileio::write_temp(&temp, new).map_err(|e| io_err("temp", e))?;
        if self.hit(HookFault::BeforeRecheck) {
            return Err(HookError::Interrupted(HookFault::BeforeRecheck));
        }
        let now_bytes = self.read_target()?;
        if now_bytes.as_deref().and_then(sha_hex).as_deref() != Some(h0) {
            return Err(HookError::Changed);
        }
        if self.hit(HookFault::BeforeReplace) {
            return Err(HookError::Interrupted(HookFault::BeforeReplace));
        }
        if let Err(code) = fileio::replace(&target, &temp) {
            let restored = self.ensure_original(base, h0);
            return Err(HookError::Io { stage: "replace", code, restored });
        }
        if self.hit(HookFault::AfterReplace) {
            return Err(HookError::Interrupted(HookFault::AfterReplace));
        }
        let back = self.read_target().ok().flatten();
        let mut ok = back.as_deref().and_then(sha_hex).as_deref() == Some(h1) && back.as_deref().is_some_and(|b| Doc::load(b).is_ok());
        if self.hit(HookFault::CorruptReadback) {
            ok = false;
        }
        if !ok {
            log("verify_failed", Level::Warn);
            let restored = self.restore_bytes(base, h0);
            if restored {
                log("restored_from_backup", Level::Warn);
            }
            return Err(HookError::VerifyFailed { restored });
        }
        Ok(())
    }

    /// 교체 실패 뒤: 대상이 원본 그대로인지 보고, 없어졌으면(1176) 원본 바이트로 새로 만든다.
    fn ensure_original(&self, base: &[u8], h0: &str) -> bool {
        let Ok(target) = self.target() else { return false };
        match fileio::stat(&target) {
            Ok(None) => fileio::create_new(&target, base).is_ok() && self.target_sha().as_deref() == Some(h0),
            Ok(Some(_)) => self.target_sha().as_deref() == Some(h0) || self.restore_bytes(base, h0),
            Err(_) => false,
        }
    }

    fn target_sha(&self) -> Option<String> {
        self.read_target().ok().flatten().as_deref().and_then(sha_hex)
    }

    /// 메모리의 원본 바이트로 대상을 되돌린다(임시 파일 → 교체, 대상이 없으면 새로 만들기). 결과 해시가 `h0` 이면 `true`.
    fn restore_bytes(&self, base: &[u8], h0: &str) -> bool {
        let (Ok(target), Ok(temp)) = (self.target(), self.temp()) else { return false };
        match fileio::stat(&target) {
            Ok(None) => {
                if fileio::create_new(&target, base).is_err() {
                    return false;
                }
            }
            Ok(Some(_)) => {
                if fileio::write_temp(&temp, base).is_err() || fileio::replace(&target, &temp).is_err() {
                    return false;
                }
            }
            Err(_) => return false,
        }
        self.target_sha().as_deref() == Some(h0)
    }
}

fn io_err(stage: &'static str, e: IoFail) -> HookError {
    let code = match e {
        IoFail::Os(c) => c,
        IoFail::Missing => 2,
        IoFail::Exists => 80,
        IoFail::TooLarge => 0,
    };
    HookError::Io { stage, code, restored: true }
}
