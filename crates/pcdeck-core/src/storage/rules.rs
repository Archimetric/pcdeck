//! 내장 정리 규칙 v1 (03 §3.4.1, MASTERPLAN-R3 D-4·D-5·D-7) — 코드 상수가 유일한 판정 근거.
//!
//! - **직접 삭제 허가는 DB 행이 아니라 이 파일의 상수와 경로 일치로만** 판단한다(D-5). `cleanup_rules` 의 내장 행은 화면
//!   표시용 사본이고 [`sync_builtin_rules`] 가 시작 때 상수로 덮어쓴다. DB 에 `builtin=1, kind='regenerable_delete'` 행을
//!   몰래 넣거나 내장 행의 `path_pattern` 을 바꿔도 [`RuleTargets`] 는 그 행을 읽지 않으므로 직접 삭제 범위가 늘지 않는다.
//! - 사용자 규칙(F-03.17)은 `builtin=0 AND kind='quarantine_move' AND enabled=1` 인 행만 읽고, 분류 순서 ② 바로 뒤 ②′ 에
//!   둔다(D-4 — 사용자가 격리로 지정한 경로를 A 규칙이 직접 삭제로 가져가지 못하게).
//! - [`DIRECT_DELETE_APPROVED`] = F-D12 승인 스위치. `false` 면 A 규칙도 `quarantine` 으로 나가고(스캔), 증서
//!   [`RegenerableProof`] 를 만들 수 없다(실행).
//! - [`RegenerableProof`] = `fsops/remove.rs`(R3-T3)의 `remove_regenerable` 가 받는 증서(D-7). 필드는 비공개이고 만드는
//!   길은 [`prove_regenerable`] 하나 — 시험용 생성자는 없다(시험은 시험 트리의 실제 일치 경로로 얻는다).
//!
//! 분류 순위(D 순서 + D-4 ②′): ① 시스템 10 · ② 클라우드 20 · ②′ 사용자 규칙 25 · ③ A 30 · ④ `dev_build_outputs` 40 ·
//! ⑤ `git_work_folder` 50 · ⑥ `reacquirable_models` 60 · ⑦ `large_files_profile` 70 · ⑧ 알 수 없음 80. 어떤 항목 안에서
//! **순위가 더 앞선**(숫자가 작은) 규칙에 맞는 하위 경로만 따로 항목이 되고 나머지는 위 항목에 속한다 — "먼저 일치하는
//! 것이 이긴다"(F-03.21)와 "하위 항목은 상위 크기에서 뺀다" 를 같은 규칙 하나로 지킨다(엔진: `scan::engine`).

use super::exec::recycle::RecycleDrive;
use super::fsops::read::{DirEntry, FileId, stat_no_follow};
use super::pathguard::{NormPath, PathRefusal, check_local_drive, check_no_surrogate_chain, key_within, normalize};
use super::roots::{RootsOrigin, StorageRoots};
use super::scan::engine::{self, ItemMeasure};
use super::scan::lister::{Lister, OsLister};
use super::types::{Category, CloudTrust, ErrorDetail, ItemResult, RuleKind};
use rusqlite::{Connection, params};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::Path;

/// F-D12 승인 스위치 — **제품 결정 2026-11-11 "권장안대로"(안 가: §3.4.1 A 의 6개 규칙만 직접 삭제)**.
/// `false` 로 바꾸면 A 규칙 항목도 격리 이동으로 나가고 직접 삭제 증서를 만들 수 없다. `regenerable_delete` 규칙의 변경은
/// 릴리스 전 제품 소유자 승인(F-03.17).
pub const DIRECT_DELETE_APPROVED: bool = true;

/// 하루(밀리초).
pub const DAY_MS: i64 = 86_400_000;

/// `large_files_profile` 기준 — 단일 파일 ≥ 1 GiB(D-4 확정, 03 정정 목록).
pub const LARGE_FILE_MIN_BYTES: u64 = 1 << 30;

/// §3.4.1 의 내장 규칙 15개(v1 13개 − `recycle_bin` + R12-T5 새 규칙 3개).
///
/// **변형 선언 순서 = [`BUILTIN_RULES`] 순서**여야 한다(스캔 엔진의 `ItemKindOrd` 가 `규칙 as usize` 를 그 배열의 번호로 쓴다).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BuiltinRule {
    // A — 직접 삭제
    UserTemp,
    NpmCache,
    PipCache,
    YarnCache,
    NugetHttpCache,
    ChromiumCache,
    /// [R12-T5] 대조 K-06 — `regenerable_delete`·`grade='caution'`·미리 선택 안 함·원격 불가(D-7·M-6)
    Thumbcache,
    // B — 격리 이동
    DevBuildOutputs,
    GitWorkFolder,
    ReacquirableModels,
    LargeFilesProfile,
    // C — 표시만
    PagefileFamily,
    WindowsSystemDirs,
    // C′ — 되돌릴 수 없는 삭제(R12-T5, 위험 I — `irreversible_delete`·`grade='risk'`·미리 선택 안 함·원격 불가·위험 확인 토큰 필수)
    /// 대조 K-07 의 내 계정 몫 — `%LOCALAPPDATA%\CrashDumps\*.dmp`(D-6)
    CrashdumpsUser,
    /// 대조 K-01 — 고정 드라이브마다 휴지통(셸 API 로만, `exec::recycle` — D-8·M-8). v1.1 표시 전용 `recycle_bin` 을 대체(F-35.5)
    RecycleBinEmpty,
}

/// 03 §3.4.1 표 순서(A 6 + `thumbcache` · B 4 · C 2 · C′ 2).
pub const BUILTIN_RULES: [BuiltinRule; 15] = [
    BuiltinRule::UserTemp,
    BuiltinRule::NpmCache,
    BuiltinRule::PipCache,
    BuiltinRule::YarnCache,
    BuiltinRule::NugetHttpCache,
    BuiltinRule::ChromiumCache,
    BuiltinRule::Thumbcache,
    BuiltinRule::DevBuildOutputs,
    BuiltinRule::GitWorkFolder,
    BuiltinRule::ReacquirableModels,
    BuiltinRule::LargeFilesProfile,
    BuiltinRule::PagefileFamily,
    BuiltinRule::WindowsSystemDirs,
    BuiltinRule::CrashdumpsUser,
    BuiltinRule::RecycleBinEmpty,
];

/// 상수에서 빠진 옛 내장 규칙 열쇠(F-35.5 이주). 행은 지우지 않는다(옛 스캔 항목의 `rule_id` 가 가리킨다) — 동기화가 읽지도 고치지도
/// 않고, [`SyncReport::retired_rows`] 로 따로 센다(위조 행 수 `unknown_builtin_rows` 에 섞지 않는다).
pub const RETIRED_BUILTIN_KEYS: [&str; 1] = ["recycle_bin"];

/// `cleanup_rules.grade` 값(03 §4.3 v7 CHECK).
pub const GRADE_SAFE: &str = "safe";
pub const GRADE_CAUTION: &str = "caution";
pub const GRADE_RISK: &str = "risk";
/// `cleanup_rules.scope` — v1.2 축소로 내장 규칙은 전부 내 계정 몫(`machine` 은 쓰지 않는다, 2026-11-30).
pub const SCOPE_USER: &str = "user";

/// 썸네일 캐시 파일 이름인가(소문자 — `thumbcache_*.db`, `*` 는 한 글자 이상).
pub(crate) fn is_thumbcache_name(name_lower: &str) -> bool {
    name_lower.len() > "thumbcache_.db".len() && name_lower.starts_with("thumbcache_") && name_lower.ends_with(".db")
}

/// 충돌 덤프 파일 이름인가(소문자 — `*.dmp`, `*` 는 한 글자 이상).
pub(crate) fn is_dump_name(name_lower: &str) -> bool {
    name_lower.len() > ".dmp".len() && name_lower.ends_with(".dmp")
}

/// 분류 순위(작을수록 앞선다).
pub const RANK_SYSTEM: u8 = 10;
pub const RANK_CLOUD: u8 = 20;
pub const RANK_USER_RULE: u8 = 25;
pub const RANK_REGENERABLE: u8 = 30;
pub const RANK_DEV_BUILD: u8 = 40;
pub const RANK_GIT: u8 = 50;
pub const RANK_MODELS: u8 = 60;
pub const RANK_LARGE: u8 = 70;
pub const RANK_UNKNOWN: u8 = 80;

impl BuiltinRule {
    pub const fn key(self) -> &'static str {
        match self {
            BuiltinRule::UserTemp => "user_temp",
            BuiltinRule::NpmCache => "npm_cache",
            BuiltinRule::PipCache => "pip_cache",
            BuiltinRule::YarnCache => "yarn_cache",
            BuiltinRule::NugetHttpCache => "nuget_http_cache",
            BuiltinRule::ChromiumCache => "chromium_cache",
            BuiltinRule::DevBuildOutputs => "dev_build_outputs",
            BuiltinRule::GitWorkFolder => "git_work_folder",
            BuiltinRule::ReacquirableModels => "reacquirable_models",
            BuiltinRule::LargeFilesProfile => "large_files_profile",
            BuiltinRule::Thumbcache => "thumbcache",
            BuiltinRule::PagefileFamily => "pagefile_family",
            BuiltinRule::WindowsSystemDirs => "windows_system_dirs",
            BuiltinRule::CrashdumpsUser => "crashdumps_user",
            BuiltinRule::RecycleBinEmpty => "recycle_bin_empty",
        }
    }

    pub fn from_key(key: &str) -> Option<BuiltinRule> {
        BUILTIN_RULES.iter().copied().find(|r| r.key() == key)
    }

    /// 분류. 되돌릴 수 없는 삭제 2개(C′)는 `system_info`(Windows 가 만든 기록 — v1.1 `recycle_bin` 행과 같은 분류라 기존 화면의 "시스템이
    /// 관리" 묶음 표시가 그대로다. 03 DDL 의 분류 7종에 "되돌릴 수 없는 것" 칸이 없다 — R12-T5 결정, 03 §3.4.1 C′).
    pub const fn category(self) -> Category {
        match self {
            BuiltinRule::UserTemp
            | BuiltinRule::NpmCache
            | BuiltinRule::PipCache
            | BuiltinRule::YarnCache
            | BuiltinRule::NugetHttpCache
            | BuiltinRule::ChromiumCache
            | BuiltinRule::Thumbcache
            | BuiltinRule::DevBuildOutputs => Category::Regenerable,
            BuiltinRule::GitWorkFolder => Category::WorkFolder,
            BuiltinRule::ReacquirableModels => Category::Reacquirable,
            BuiltinRule::LargeFilesProfile => Category::LargeFile,
            BuiltinRule::PagefileFamily
            | BuiltinRule::WindowsSystemDirs
            | BuiltinRule::CrashdumpsUser
            | BuiltinRule::RecycleBinEmpty => Category::SystemInfo,
        }
    }

    /// `cleanup_rules.grade`(F-35.2: 추천(미리 선택)은 `safe` 만). 썸네일 캐시 = `caution`(폴더를 처음 열 때 느려짐 — D-7), C′ = `risk`
    /// (DDL CHECK: `irreversible_delete` → `risk`).
    pub const fn grade(self) -> &'static str {
        match self {
            BuiltinRule::Thumbcache => GRADE_CAUTION,
            BuiltinRule::CrashdumpsUser | BuiltinRule::RecycleBinEmpty => GRADE_RISK,
            _ => GRADE_SAFE,
        }
    }

    /// `cleanup_rules.scope` — 전부 `user`(v1.2 축소).
    pub const fn scope(self) -> &'static str {
        SCOPE_USER
    }

    /// 항목을 파일 시스템에서 직접 지우는 규칙인가(직접 삭제 증서 [`prove_regenerable`] 를 받을 수 있는 규칙) — §3.4.1 A 6개 +
    /// `thumbcache` + `crashdumps_user`. 휴지통(`recycle_bin_empty`)은 파일을 직접 지우지 않는다(셸 API — `exec::recycle`).
    pub const fn deletes_files(self) -> bool {
        self.is_direct_delete_rule() || matches!(self, BuiltinRule::Thumbcache | BuiltinRule::CrashdumpsUser)
    }

    /// 항목이 파일 하나일 수 있는 규칙(`user_temp` 는 최상위 파일·폴더, 썸네일·덤프는 파일만).
    pub const fn allows_file_item(self) -> bool {
        matches!(self, BuiltinRule::UserTemp | BuiltinRule::Thumbcache | BuiltinRule::CrashdumpsUser)
    }

    /// 항목이 그 폴더 **바로 아래 파일**뿐인 규칙(L-5 — 하위 폴더 없음, 이름 패턴만).
    pub const fn file_only(self) -> bool {
        matches!(self, BuiltinRule::Thumbcache | BuiltinRule::CrashdumpsUser)
    }

    /// §3.4.1 A(직접 삭제 규칙)인가 — 승인 스위치와 무관한 "규칙 종류".
    pub const fn is_direct_delete_rule(self) -> bool {
        matches!(
            self,
            BuiltinRule::UserTemp
                | BuiltinRule::NpmCache
                | BuiltinRule::PipCache
                | BuiltinRule::YarnCache
                | BuiltinRule::NugetHttpCache
                | BuiltinRule::ChromiumCache
        )
    }

    /// 03 표의 `kind`(승인 뒤 모양).
    pub const fn table_kind(self) -> RuleKind {
        match self {
            r if r.is_direct_delete_rule() => RuleKind::RegenerableDelete,
            BuiltinRule::Thumbcache => RuleKind::RegenerableDelete,
            BuiltinRule::PagefileFamily | BuiltinRule::WindowsSystemDirs => RuleKind::InfoOnly,
            BuiltinRule::CrashdumpsUser | BuiltinRule::RecycleBinEmpty => RuleKind::IrreversibleDelete,
            _ => RuleKind::QuarantineMove,
        }
    }

    /// 승인 스위치를 반영한 실제 `kind`(§3.4.1: 승인 전 빌드는 A 도 `quarantine_move`).
    pub const fn kind(self, approved: bool) -> RuleKind {
        match self.table_kind() {
            RuleKind::RegenerableDelete if !approved => RuleKind::QuarantineMove,
            k => k,
        }
    }

    pub const fn min_age_days(self) -> i64 {
        match self {
            BuiltinRule::UserTemp => 3,
            BuiltinRule::NpmCache | BuiltinRule::PipCache | BuiltinRule::YarnCache | BuiltinRule::NugetHttpCache => 7,
            BuiltinRule::DevBuildOutputs | BuiltinRule::GitWorkFolder | BuiltinRule::LargeFilesProfile => 30,
            BuiltinRule::ChromiumCache
            | BuiltinRule::Thumbcache
            | BuiltinRule::ReacquirableModels
            | BuiltinRule::PagefileFamily
            | BuiltinRule::WindowsSystemDirs
            | BuiltinRule::CrashdumpsUser
            | BuiltinRule::RecycleBinEmpty => 0,
        }
    }

    /// 경과일을 파일마다 보는 규칙(D-4: 캐시 4종·브라우저 캐시 — 항목 크기 = 경과일 넘은 파일 합계, 실행은 그 파일만).
    pub const fn per_file_age(self) -> bool {
        matches!(
            self,
            BuiltinRule::NpmCache | BuiltinRule::PipCache | BuiltinRule::YarnCache | BuiltinRule::NugetHttpCache | BuiltinRule::ChromiumCache
        )
    }

    /// 분류 순위. `recycle_bin_empty` 는 ①(시스템 — 시스템 드라이브의 `$Recycle.Bin` 폴더 경로 표지): 그 안은 지우거나 옮기거나 규칙으로
    /// 저장하지 않는다(파일 시스템 경로로는 어떤 규칙에도 맞지 않음 — 휴지통 항목은 셸 질의로만 생긴다).
    pub const fn rank(self) -> u8 {
        match self {
            BuiltinRule::PagefileFamily | BuiltinRule::WindowsSystemDirs | BuiltinRule::RecycleBinEmpty => RANK_SYSTEM,
            BuiltinRule::DevBuildOutputs => RANK_DEV_BUILD,
            BuiltinRule::GitWorkFolder => RANK_GIT,
            BuiltinRule::ReacquirableModels => RANK_MODELS,
            BuiltinRule::LargeFilesProfile => RANK_LARGE,
            _ => RANK_REGENERABLE,
        }
    }

    /// `cleanup_rules.path_pattern` — 환경 변수 모양만(§3.4.1: 개인 고유 경로·이름 금지, 누출 검사 대상).
    pub const fn path_pattern(self) -> &'static str {
        match self {
            BuiltinRule::UserTemp => r"%TEMP%\*",
            BuiltinRule::NpmCache => r"%LOCALAPPDATA%\npm-cache",
            BuiltinRule::PipCache => r"%LOCALAPPDATA%\pip\Cache",
            BuiltinRule::YarnCache => r"%LOCALAPPDATA%\Yarn\Cache",
            BuiltinRule::NugetHttpCache => r"%LOCALAPPDATA%\NuGet\v3-cache",
            BuiltinRule::ChromiumCache => {
                r"%LOCALAPPDATA%\Google\Chrome\User Data\*\{Cache,Code Cache,GPUCache}; %LOCALAPPDATA%\Microsoft\Edge\User Data\*\{Cache,Code Cache,GPUCache}"
            }
            BuiltinRule::DevBuildOutputs => r"{node_modules,.next,dist,build,target,__pycache__,.pytest_cache} (매니페스트 옆)", // text-exempt: 규칙 경로 패턴 — DB cleanup_rules.path_pattern 값(03 §4.3 원문), 화면에 안 나감
            BuiltinRule::GitWorkFolder => r"%USERPROFILE%\**\.git",
            BuiltinRule::ReacquirableModels => r"%USERPROFILE%\.ollama\models; %USERPROFILE%\.cache\huggingface; %USERPROFILE%\.lmstudio\models",
            BuiltinRule::LargeFilesProfile => r"%USERPROFILE%\** (단일 파일 1 GiB 이상)", // text-exempt: 규칙 경로 패턴 — DB cleanup_rules.path_pattern 값(03 §4.3 원문), 화면에 안 나감
            BuiltinRule::Thumbcache => r"%LOCALAPPDATA%\Microsoft\Windows\Explorer\thumbcache_*.db",
            BuiltinRule::PagefileFamily => r"%SystemDrive%\{pagefile.sys,hiberfil.sys,swapfile.sys}",
            BuiltinRule::WindowsSystemDirs => r"%WINDIR%; %ProgramFiles%; %ProgramFiles(x86)%; %SystemDrive%\Windows.old",
            BuiltinRule::CrashdumpsUser => r"%LOCALAPPDATA%\CrashDumps\*.dmp",
            BuiltinRule::RecycleBinEmpty => r"{고정 드라이브마다}\$Recycle.Bin (셸 휴지통 질의·비우기로만)", // text-exempt: 규칙 경로 패턴 — DB cleanup_rules.path_pattern 값(03 §4.3 원문), 화면에 안 나감
        }
    }

    /// 규칙 이름(한국어 — DB `cleanup_rules.label_ko` 행 값. 화면 문구는 [`BuiltinRule::label_text`]).
    pub fn label_ko(self) -> &'static str {
        self.label_text().ko
    }

    /// 규칙 이름의 문구 표 줄(`resp_storage.rs`).
    pub const fn label_text(self) -> crate::i18n::Text {
        use crate::i18n::table::resp_storage as rs;
        match self {
            BuiltinRule::UserTemp => rs::RULE_TEMP,
            BuiltinRule::NpmCache => rs::RULE_NPM,
            BuiltinRule::PipCache => rs::RULE_PIP,
            BuiltinRule::YarnCache => rs::RULE_YARN,
            BuiltinRule::NugetHttpCache => rs::RULE_NUGET,
            BuiltinRule::ChromiumCache => rs::RULE_CHROMIUM,
            BuiltinRule::DevBuildOutputs => rs::RULE_BUILD,
            BuiltinRule::GitWorkFolder => rs::RULE_GIT,
            BuiltinRule::ReacquirableModels => rs::RULE_MODELS,
            BuiltinRule::LargeFilesProfile => rs::RULE_LARGE,
            BuiltinRule::Thumbcache => rs::RULE_THUMB,
            BuiltinRule::PagefileFamily => rs::RULE_PAGEFILE,
            BuiltinRule::WindowsSystemDirs => rs::RULE_SYSTEM,
            BuiltinRule::CrashdumpsUser => rs::RULE_CRASHDUMPS,
            BuiltinRule::RecycleBinEmpty => rs::RULE_RECYCLE,
        }
    }

    /// 규칙 설명(한국어 — DB `cleanup_rules.explanation_ko` 행 값).
    pub fn explanation_ko(self) -> &'static str {
        self.explanation_text().ko
    }

    /// 규칙 설명의 문구 표 줄 — 정리 항목 설명의 첫 조각(`storage::explain`).
    pub const fn explanation_text(self) -> crate::i18n::Text {
        use crate::i18n::table::resp_storage as rs;
        match self {
            BuiltinRule::UserTemp => rs::RX_TEMP,
            BuiltinRule::NpmCache | BuiltinRule::PipCache | BuiltinRule::YarnCache | BuiltinRule::NugetHttpCache => rs::RX_DEV_CACHE,
            BuiltinRule::ChromiumCache => rs::RX_CHROMIUM,
            BuiltinRule::DevBuildOutputs => rs::RX_BUILD,
            BuiltinRule::GitWorkFolder => rs::RX_GIT,
            BuiltinRule::ReacquirableModels => rs::RX_MODELS,
            BuiltinRule::LargeFilesProfile => rs::RX_LARGE,
            BuiltinRule::PagefileFamily => rs::RX_PAGEFILE,
            BuiltinRule::Thumbcache => rs::RX_THUMB,
            BuiltinRule::WindowsSystemDirs => rs::RX_SYSTEM,
            BuiltinRule::CrashdumpsUser => rs::RX_CRASHDUMPS,
            BuiltinRule::RecycleBinEmpty => rs::RX_RECYCLE,
        }
    }
}

/// 스캔 쪽 정책. 실행 쪽 증서는 이 값이 아니라 [`DIRECT_DELETE_APPROVED`] 상수만 본다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub direct_delete_approved: bool,
}

impl Policy {
    pub const fn builtin() -> Policy {
        Policy { direct_delete_approved: DIRECT_DELETE_APPROVED }
    }
}

/// 등록된 클라우드 루트(`cloud_roots.visible=1`). 행을 쓰는 것은 R3-T2(`cloud/roots.rs`) — 여기서는 읽기만.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudRootRef {
    pub id: i64,
    pub path: NormPath,
    pub trust: CloudTrust,
}

/// 사용자 규칙(F-03.17 — `quarantine_move` 만).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserRule {
    pub id: i64,
    pub rule_key: String,
    pub category: Category,
    pub path: NormPath,
    pub min_age_days: i64,
}

/// 사용자 규칙이 가질 수 있는 분류(D-10 `storage.rule_add`).
pub const USER_RULE_CATEGORIES: [Category; 3] = [Category::WorkFolder, Category::Reacquirable, Category::LargeFile];

/// 항목이 무엇으로 잡혔나.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemKind {
    Builtin(BuiltinRule),
    /// [`RuleContext::cloud_roots`] 의 위치
    Cloud(usize),
    /// [`RuleContext::user_rules`] 의 위치
    User(usize),
    Unknown,
}

impl ItemKind {
    pub fn rank(self) -> u8 {
        match self {
            ItemKind::Builtin(r) => r.rank(),
            ItemKind::Cloud(_) => RANK_CLOUD,
            ItemKind::User(_) => RANK_USER_RULE,
            ItemKind::Unknown => RANK_UNKNOWN,
        }
    }
}

// ---- 경로 일치표 ----

/// `dev_build_outputs` 판정용 매니페스트 비트.
pub(crate) const MF_PACKAGE_JSON: u8 = 1;
pub(crate) const MF_CARGO_TOML: u8 = 2;
pub(crate) const MF_PYPROJECT: u8 = 4;
pub(crate) const MF_SETUP_PY: u8 = 8;
pub(crate) const MF_SETUP_CFG: u8 = 16;
const MF_PYTHON: u8 = MF_PYPROJECT | MF_SETUP_PY | MF_SETUP_CFG;

/// 폴더 안 파일 이름(소문자) → 매니페스트 비트.
pub(crate) fn manifest_bit(name_lower: &str) -> u8 {
    match name_lower {
        "package.json" => MF_PACKAGE_JSON,
        "cargo.toml" => MF_CARGO_TOML,
        "pyproject.toml" => MF_PYPROJECT,
        "setup.py" => MF_SETUP_PY,
        "setup.cfg" => MF_SETUP_CFG,
        _ => 0,
    }
}

/// 빌드 산출물 폴더 이름(소문자) → 부모에 있어야 하는 매니페스트(하나라도).
pub(crate) fn dev_output_needs(name_lower: &str) -> Option<u8> {
    match name_lower {
        "node_modules" | ".next" => Some(MF_PACKAGE_JSON),
        "dist" | "build" => Some(MF_PACKAGE_JSON | MF_PYTHON),
        "target" => Some(MF_CARGO_TOML),
        "__pycache__" | ".pytest_cache" => Some(MF_PYTHON),
        _ => None,
    }
}

pub(crate) const CHROMIUM_CACHE_DIRS: [&str; 3] = ["cache", "code cache", "gpucache"];
pub(crate) const PAGEFILE_NAMES: [&str; 3] =["pagefile.sys", "hiberfil.sys", "swapfile.sys"];

/// 규칙 경로 일치표(소문자 열쇠). DB 의 내장 행이 아니라 상수 + 루트에서 만든다(D-5).
#[derive(Clone, Debug)]
pub struct RuleTargets {
    exact: HashMap<String, ItemKind>,
    temp_key: Option<String>,
    chromium_user_data: Vec<String>,
    /// `%LOCALAPPDATA%\Microsoft\Windows\Explorer`(소문자 열쇠) — 바로 아래 `thumbcache_*.db` 파일만 `thumbcache`(L-5)
    thumb_dir_key: String,
    /// `%LOCALAPPDATA%\CrashDumps` — 바로 아래 `*.dmp` 파일만 `crashdumps_user`(D-6·L-5)
    dumps_dir_key: String,
    profile_key: String,
    excluded: Vec<String>,
}

fn add_exact(map: &mut HashMap<String, ItemKind>, key: String, kind: ItemKind) {
    match map.get(&key) {
        Some(old) if old.rank() <= kind.rank() => {}
        _ => {
            map.insert(key, kind);
        }
    }
}

impl RuleTargets {
    fn build(roots: &StorageRoots, cloud: &[CloudRootRef], user: &[UserRule]) -> RuleTargets {
        let mut exact = HashMap::new();
        let sys = roots.system();
        if let Some(w) = &sys.windows_dir {
            add_exact(&mut exact, w.key().to_owned(), ItemKind::Builtin(BuiltinRule::WindowsSystemDirs));
        }
        for pf in &sys.program_files {
            add_exact(&mut exact, pf.key().to_owned(), ItemKind::Builtin(BuiltinRule::WindowsSystemDirs));
        }
        if let Some(d) = &sys.system_drive {
            for (name, rule) in [
                ("windows.old", BuiltinRule::WindowsSystemDirs),
                // ① 표지만(휴지통 항목은 셸 질의로 생긴다 — 이 폴더는 걷지도, 지우거나 옮기지도 않는다)
                ("$recycle.bin", BuiltinRule::RecycleBinEmpty),
                ("pagefile.sys", BuiltinRule::PagefileFamily),
                ("hiberfil.sys", BuiltinRule::PagefileFamily),
                ("swapfile.sys", BuiltinRule::PagefileFamily),
            ] {
                add_exact(&mut exact, join_key(d.key(), name), ItemKind::Builtin(rule));
            }
        }
        for (i, c) in cloud.iter().enumerate() {
            add_exact(&mut exact, c.path.key().to_owned(), ItemKind::Cloud(i));
        }
        for (i, u) in user.iter().enumerate() {
            add_exact(&mut exact, u.path.key().to_owned(), ItemKind::User(i));
        }
        let local = roots.local_app_data().key();
        for (rel, rule) in [
            ("npm-cache", BuiltinRule::NpmCache),
            ("pip\\cache", BuiltinRule::PipCache),
            ("yarn\\cache", BuiltinRule::YarnCache),
            ("nuget\\v3-cache", BuiltinRule::NugetHttpCache),
        ] {
            add_exact(&mut exact, join_key(local, rel), ItemKind::Builtin(rule));
        }
        let profile = roots.profile().key();
        for rel in [".ollama\\models", ".cache\\huggingface", ".lmstudio\\models"] {
            add_exact(&mut exact, join_key(profile, rel), ItemKind::Builtin(BuiltinRule::ReacquirableModels));
        }
        RuleTargets {
            exact,
            temp_key: roots.user_temp_valid().then(|| roots.temp().key().to_owned()),
            chromium_user_data: vec![join_key(local, "google\\chrome\\user data"), join_key(local, "microsoft\\edge\\user data")],
            thumb_dir_key: join_key(local, "microsoft\\windows\\explorer"),
            dumps_dir_key: join_key(local, "crashdumps"),
            profile_key: profile.to_owned(),
            excluded: roots.excluded().iter().map(|e| e.key().to_owned()).collect(),
        }
    }

    /// 항상 제외 목록 안인가(같음 포함).
    pub fn is_excluded_key(&self, key: &str) -> bool {
        self.excluded.iter().any(|ex| key_within(key, ex))
    }

    /// 경로가 사용자 프로필 안인가(`git_work_folder`·`large_files_profile` 의 적용 범위).
    pub fn under_profile_key(&self, key: &str) -> bool {
        key_within(key, &self.profile_key)
    }

    /// 경로 자신(정확히 같은 열쇠)으로 정해지는 대상 — ①·②·②′·캐시 4종·모델.
    pub fn exact(&self, key: &str) -> Option<ItemKind> {
        self.exact.get(key).copied()
    }

    /// 항목 하나의 규칙 일치(⑤ `git_work_folder` 는 폴더 안을 봐야 해서 엔진이 따로 판정한다).
    /// - `parent_key`·`key`·`name_lower` = 소문자 열쇠, `size` = 파일 로컬 크기(폴더 0)
    /// - `parent_manifests` = 부모 폴더 안 매니페스트 비트(④)
    pub fn match_entry(
        &self,
        parent_key: &str,
        key: &str,
        name_lower: &str,
        is_dir: bool,
        size: u64,
        parent_manifests: u8,
        under_profile: bool,
    ) -> Option<ItemKind> {
        let mut best: Option<ItemKind> = None;
        self.each_candidate(parent_key, key, name_lower, is_dir, size, parent_manifests, under_profile, &mut |k| {
            if best.is_none_or(|b| k.rank() < b.rank()) {
                best = Some(k);
            }
        });
        best
    }

    /// 이 항목에 들어맞는 규칙 후보 전부(순위 무관). [`Self::match_entry`] 는 이 중 순위가 가장 앞선 것을, 실행 직전 규칙
    /// 재일치([`builtin_rule_fits`])는 행이 말하는 규칙이 후보에 있는지를 본다 — 두 판정이 같은 조건 한 벌을 쓴다.
    #[allow(clippy::too_many_arguments)]
    fn each_candidate(
        &self,
        parent_key: &str,
        key: &str,
        name_lower: &str,
        is_dir: bool,
        size: u64,
        parent_manifests: u8,
        under_profile: bool,
        consider: &mut dyn FnMut(ItemKind),
    ) {
        if let Some(k) = self.exact(key) {
            consider(k);
        }
        if self.temp_key.as_deref() == Some(parent_key) {
            consider(ItemKind::Builtin(BuiltinRule::UserTemp));
        }
        if is_dir && CHROMIUM_CACHE_DIRS.contains(&name_lower) {
            if let Some(grand) = parent_of_key(parent_key)
                && self.chromium_user_data.iter().any(|u| u == grand)
            {
                consider(ItemKind::Builtin(BuiltinRule::ChromiumCache));
            }
        }
        if is_dir && let Some(need) = dev_output_needs(name_lower)
            && parent_manifests & need != 0
        {
            consider(ItemKind::Builtin(BuiltinRule::DevBuildOutputs));
        }
        if !is_dir && under_profile && size >= LARGE_FILE_MIN_BYTES {
            consider(ItemKind::Builtin(BuiltinRule::LargeFilesProfile));
        }
        // [R12-T5] 폴더 바로 아래 파일 + 이름 패턴만(L-5 — 하위 폴더 안·폴더 자신은 맞지 않는다)
        if !is_dir && parent_key == self.thumb_dir_key && is_thumbcache_name(name_lower) {
            consider(ItemKind::Builtin(BuiltinRule::Thumbcache));
        }
        if !is_dir && parent_key == self.dumps_dir_key && is_dump_name(name_lower) {
            consider(ItemKind::Builtin(BuiltinRule::CrashdumpsUser));
        }
    }

    /// 썸네일 캐시 폴더의 소문자 열쇠.
    pub fn thumb_dir_key(&self) -> &str {
        &self.thumb_dir_key
    }

    /// 충돌 덤프 폴더의 소문자 열쇠.
    pub fn dumps_dir_key(&self) -> &str {
        &self.dumps_dir_key
    }
}

/// 소문자 열쇠 이어 붙이기(부모가 드라이브 루트 `x:\` 면 구분자를 다시 넣지 않는다).
pub(crate) fn join_key(parent: &str, rel: &str) -> String {
    if parent.ends_with('\\') { format!("{parent}{rel}") } else { format!("{parent}\\{rel}") }
}

/// 소문자 열쇠의 부모(드라이브 루트 위는 `None`).
pub(crate) fn parent_of_key(key: &str) -> Option<&str> {
    let i = key.rfind('\\')?;
    if i == 2 && key.len() > 3 {
        Some(&key[..3])
    } else if i > 2 {
        Some(&key[..i])
    } else {
        None
    }
}

/// 규칙 판정에 필요한 것 전부 — 스캔·증서·재측정이 같은 값을 쓴다.
#[derive(Clone, Debug)]
pub struct RuleContext {
    pub roots: StorageRoots,
    pub cloud_roots: Vec<CloudRootRef>,
    pub user_rules: Vec<UserRule>,
    /// 내장 규칙 → `cleanup_rules.id`(항목의 `rule_id`). 없으면 `rule_id` 를 비운다.
    pub rule_ids: BTreeMap<BuiltinRule, i64>,
    pub policy: Policy,
    pub now_ms: i64,
    /// [R12-T5] `rules` 스캔이 실을 휴지통 드라이브(고정 드라이브마다 셸 질의 — `exec::recycle::survey`). 기본 = 비어 있음(항목 0).
    /// 저장공간 엔진의 스캔 스레드가 스캔 직전에 채운다([`RuleContext::with_recycle_drives`]).
    pub recycle_drives: Vec<RecycleDrive>,
    targets: RuleTargets,
}

impl RuleContext {
    pub fn new(
        roots: StorageRoots,
        cloud_roots: Vec<CloudRootRef>,
        user_rules: Vec<UserRule>,
        rule_ids: BTreeMap<BuiltinRule, i64>,
        now_ms: i64,
    ) -> RuleContext {
        let targets = RuleTargets::build(&roots, &cloud_roots, &user_rules);
        RuleContext { roots, cloud_roots, user_rules, rule_ids, policy: Policy::builtin(), now_ms, recycle_drives: Vec::new(), targets }
    }

    /// 휴지통 드라이브 질의 값을 싣는다(`rules` 스캔이 드라이브마다 `recycle_bin_empty` 항목 하나로 쓴다).
    pub fn with_recycle_drives(mut self, drives: Vec<RecycleDrive>) -> RuleContext {
        self.recycle_drives = drives;
        self
    }

    /// DB 에서 읽어 만든다: 내장 행을 상수로 맞추고(없으면 넣고) id 를 모으고, 사용자 규칙·등록된 클라우드 루트를 읽는다.
    pub fn load(conn: &Connection, roots: StorageRoots, now_ms: i64) -> rusqlite::Result<RuleContext> {
        sync_builtin_rules(conn)?;
        let rule_ids = builtin_rule_ids(conn)?;
        let (user_rules, _skipped) = load_user_rules(conn)?;
        let cloud_roots = load_cloud_roots(conn)?;
        Ok(RuleContext::new(roots, cloud_roots, user_rules, rule_ids, now_ms))
    }

    /// 스캔 쪽 정책을 바꾼다(F-D12 스위치 `false` 시험용 — 실행 증서는 상수만 본다).
    pub fn with_policy(mut self, policy: Policy) -> RuleContext {
        self.policy = policy;
        self
    }

    pub fn targets(&self) -> &RuleTargets {
        &self.targets
    }

    pub fn category_of(&self, kind: ItemKind) -> Category {
        match kind {
            ItemKind::Builtin(r) => r.category(),
            ItemKind::Cloud(_) => Category::CloudLocalCopy,
            ItemKind::User(i) => self.user_rules.get(i).map_or(Category::Unknown, |u| u.category),
            ItemKind::Unknown => Category::Unknown,
        }
    }

    /// `cleanup_items.rule_id` — 내장은 상수 행 id, 사용자 규칙은 그 행 id, 클라우드·알 수 없음은 비움(§3.4.1 D ②).
    pub fn rule_id_of(&self, kind: ItemKind) -> Option<i64> {
        match kind {
            ItemKind::Builtin(r) => self.rule_ids.get(&r).copied(),
            ItemKind::User(i) => self.user_rules.get(i).map(|u| u.id),
            ItemKind::Cloud(_) | ItemKind::Unknown => None,
        }
    }

    /// 항목 행(`rule_id`·`category`)에서 다시 [`ItemKind`] 를 찾는다(R3-T3 재검증이 [`crate::storage::scan::measure_existing`] 에 넘길 값).
    /// 클라우드 항목은 경로가 들어 있는 등록 루트로 찾는다.
    pub fn kind_for_row(&self, rule_id: Option<i64>, category: Category, path: &NormPath) -> ItemKind {
        if let Some(id) = rule_id {
            if let Some((&r, _)) = self.rule_ids.iter().find(|(_, v)| **v == id) {
                return ItemKind::Builtin(r);
            }
            if let Some(i) = self.user_rules.iter().position(|u| u.id == id) {
                return ItemKind::User(i);
            }
            return ItemKind::Unknown;
        }
        if category == Category::CloudLocalCopy
            && let Some(i) = self.cloud_roots.iter().position(|c| path.is_within(&c.path))
        {
            return ItemKind::Cloud(i);
        }
        ItemKind::Unknown
    }
}

// ---- DB: 내장 행 맞추기 · 읽기 ----

/// [`sync_builtin_rules`] 결과.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub inserted: usize,
    pub updated: usize,
    /// `builtin=1` 인데 상수에 없는 열쇠의 행 수(위조·옛 버전). 읽지 않으므로 효과가 없다 — 수만 보고. [`RETIRED_BUILTIN_KEYS`] 는 빼고 센다.
    pub unknown_builtin_rows: usize,
    /// 상수에서 빠진 옛 내장 규칙 행 수([`RETIRED_BUILTIN_KEYS`] — F-35.5 이주). 지우지도 고치지도 않는다.
    pub retired_rows: usize,
}

/// 내장 행 한 줄의 상수 모양(비교·쓰기 순서 = SELECT·UPDATE 칸 순서).
type RuleRowShape = (String, String, String, String, String, i64, i64, String, String);

/// 시작 때 내장 15개 행을 상수로 맞춘다(라벨·설명·경로 표시·종류·경과일·`scope`·`grade`, `builtin=1`). `enabled` 는 사용자가 바꾼 값을
/// 그대로 둔다. 행을 지우지 않는다(상수에서 빠진 옛 열쇠 [`RETIRED_BUILTIN_KEYS`] 의 행도 그대로 — 옛 스캔 항목이 가리킨다).
///
/// `kind`·`grade` 를 한 문장으로 같이 쓴다 — DDL CHECK(`irreversible_delete` → `grade='risk'`)가 중간 상태를 거부하지 않게.
pub fn sync_builtin_rules(conn: &Connection) -> rusqlite::Result<SyncReport> {
    let mut report = SyncReport::default();
    let tx = conn.unchecked_transaction()?;
    for rule in BUILTIN_RULES {
        let kind = rule.kind(DIRECT_DELETE_APPROVED);
        let existing: Option<RuleRowShape> = tx
            .query_row(
                "SELECT category, label_ko, explanation_ko, path_pattern, kind, min_age_days, builtin, scope, grade FROM cleanup_rules \
                 WHERE rule_key = ?1",
                params![rule.key()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?)),
            )
            .map(Some)
            .or_else(|e| if matches!(e, rusqlite::Error::QueryReturnedNoRows) { Ok(None) } else { Err(e) })?;
        let want: RuleRowShape = (
            rule.category().as_str().to_owned(),
            rule.label_ko().to_owned(),
            rule.explanation_ko().to_owned(),
            rule.path_pattern().to_owned(),
            kind.as_str().to_owned(),
            rule.min_age_days(),
            1i64,
            rule.scope().to_owned(),
            rule.grade().to_owned(),
        );
        match existing {
            None => {
                tx.execute(
                    "INSERT INTO cleanup_rules (rule_key, category, label_ko, explanation_ko, path_pattern, kind, min_age_days, builtin, enabled, \
                     scope, grade) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, 1, ?8, ?9)",
                    params![rule.key(), want.0, want.1, want.2, want.3, want.4, want.5, want.7, want.8],
                )?;
                report.inserted += 1;
            }
            Some(have) if have != want => {
                tx.execute(
                    "UPDATE cleanup_rules SET category = ?2, label_ko = ?3, explanation_ko = ?4, path_pattern = ?5, kind = ?6,
                     min_age_days = ?7, builtin = 1, scope = ?8, grade = ?9 WHERE rule_key = ?1",
                    params![rule.key(), want.0, want.1, want.2, want.3, want.4, want.5, want.7, want.8],
                )?;
                report.updated += 1;
            }
            Some(_) => {}
        }
    }
    let keys: Vec<String> = {
        let mut st = tx.prepare("SELECT rule_key FROM cleanup_rules WHERE builtin = 1")?;
        st.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<_>>()?
    };
    report.retired_rows = keys.iter().filter(|k| RETIRED_BUILTIN_KEYS.contains(&k.as_str())).count();
    report.unknown_builtin_rows =
        keys.iter().filter(|k| BuiltinRule::from_key(k).is_none() && !RETIRED_BUILTIN_KEYS.contains(&k.as_str())).count();
    tx.commit()?;
    Ok(report)
}

/// 내장 규칙 → 행 id(`builtin=1` 이고 열쇠가 상수에 있는 행만).
pub fn builtin_rule_ids(conn: &Connection) -> rusqlite::Result<BTreeMap<BuiltinRule, i64>> {
    let mut st = conn.prepare("SELECT id, rule_key FROM cleanup_rules WHERE builtin = 1")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (id, key) = row?;
        if let Some(rule) = BuiltinRule::from_key(&key) {
            out.insert(rule, id);
        }
    }
    Ok(out)
}

/// 사용자 규칙 읽기(F-03.17): `builtin=0 AND kind='quarantine_move' AND enabled=1`, 분류는 [`USER_RULE_CATEGORIES`],
/// 경로는 정규화를 통과해야 한다. 반환 = (규칙들, 건너뛴 행 수).
pub fn load_user_rules(conn: &Connection) -> rusqlite::Result<(Vec<UserRule>, usize)> {
    let mut st = conn.prepare(
        "SELECT id, rule_key, category, path_pattern, min_age_days FROM cleanup_rules
         WHERE builtin = 0 AND kind = 'quarantine_move' AND enabled = 1 ORDER BY id",
    )?;
    let rows = st.query_map([], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?))
    })?;
    let (mut out, mut skipped) = (Vec::new(), 0usize);
    for row in rows {
        let (id, rule_key, category, pattern, min_age_days) = row?;
        let cat = Category::parse(&category).filter(|c| USER_RULE_CATEGORIES.contains(c));
        match (cat, normalize(Path::new(&pattern))) {
            (Some(category), Ok(path)) if !path.is_drive_root() && min_age_days >= 0 => {
                out.push(UserRule { id, rule_key, category, path, min_age_days });
            }
            _ => skipped += 1,
        }
    }
    Ok((out, skipped))
}

/// 사용자 규칙 추가를 거부한 이유(IF-09 `storage.rule_add` → `INVALID_REQUEST`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleAddRefusal {
    /// 분류가 [`USER_RULE_CATEGORIES`] 밖
    Category,
    Path(PathRefusal),
    DriveRoot,
    /// 시스템 경로(①)·클라우드 루트(②) 안 — 앞선 순위의 땅이라 규칙을 만들어도 쓰이지 않는다
    InsideSystemOrCloud,
    /// pcdeck 이 쓰는 폴더(항상 제외)
    Excluded,
}

impl RuleAddRefusal {
    pub fn message_ko(self) -> &'static str {
        self.text().ko
    }

    /// 사람용 문구(문구 표 `resp_storage.rs`).
    pub fn text(self) -> crate::i18n::Text {
        use crate::i18n::table::resp_storage as rs;
        match self {
            RuleAddRefusal::Category => rs::ADD_CATEGORY,
            RuleAddRefusal::Path(PathRefusal::NetworkDrive) => rs::ADD_NETWORK,
            RuleAddRefusal::Path(_) => rs::ADD_PATH,
            RuleAddRefusal::DriveRoot => rs::ADD_DRIVE_ROOT,
            RuleAddRefusal::InsideSystemOrCloud => rs::ADD_SYSTEM_CLOUD,
            RuleAddRefusal::Excluded => rs::ADD_EXCLUDED,
        }
    }
}

/// 사용자 규칙 추가(F-03.17, IF-09 `storage.rule_add`) — **`quarantine_move`·`builtin=0` 만**(DDL CHECK 가 한 번 더 막는다:
/// 직접 삭제 규칙은 내장 한정). 같은 경로의 켜진 사용자 규칙이 이미 있으면 그 id 를 돌려준다(중복 행 없음).
/// `rule_key` = `user_<n>`(경로를 넣지 않는다), `label_ko` = 폴더 이름. 파일을 바꾸지 않는다(DB 한 행).
pub fn add_user_rule(ctx: &RuleContext, conn: &Connection, path: &Path, category: Category) -> Result<i64, AddRuleError> {
    if !USER_RULE_CATEGORIES.contains(&category) {
        return Err(AddRuleError::Refused(RuleAddRefusal::Category));
    }
    let p = normalize(path).map_err(|e| AddRuleError::Refused(RuleAddRefusal::Path(e)))?;
    if p.is_drive_root() {
        return Err(AddRuleError::Refused(RuleAddRefusal::DriveRoot));
    }
    check_local_drive(&p).map_err(|e| AddRuleError::Refused(RuleAddRefusal::Path(e)))?;
    if ctx.roots.is_excluded(&p) {
        return Err(AddRuleError::Refused(RuleAddRefusal::Excluded));
    }
    let mut cur = Some(p.clone());
    while let Some(a) = cur {
        match ctx.targets.exact(a.key()) {
            Some(ItemKind::Builtin(r)) if r.rank() == RANK_SYSTEM => return Err(AddRuleError::Refused(RuleAddRefusal::InsideSystemOrCloud)),
            Some(ItemKind::Cloud(_)) => return Err(AddRuleError::Refused(RuleAddRefusal::InsideSystemOrCloud)),
            _ => {}
        }
        cur = a.parent();
    }
    let tx = conn.unchecked_transaction().map_err(AddRuleError::Db)?;
    let existing: Option<i64> = tx
        .query_row(
            "SELECT id FROM cleanup_rules WHERE builtin = 0 AND kind = 'quarantine_move' AND enabled = 1 AND path_pattern = ?1 \
             ORDER BY id LIMIT 1",
            params![p.as_str()],
            |r| r.get(0),
        )
        .map(Some)
        .or_else(|e| if matches!(e, rusqlite::Error::QueryReturnedNoRows) { Ok(None) } else { Err(e) })
        .map_err(AddRuleError::Db)?;
    if let Some(id) = existing {
        return Ok(id);
    }
    let next: i64 = tx.query_row("SELECT COALESCE(MAX(id), 0) + 1 FROM cleanup_rules", [], |r| r.get(0)).map_err(AddRuleError::Db)?;
    let label = if p.file_name().is_empty() { crate::i18n::table::resp_storage::RULE_USER.ko.to_owned() } else { p.file_name().to_owned() };
    tx.execute(
        "INSERT INTO cleanup_rules (rule_key, category, label_ko, explanation_ko, path_pattern, kind, min_age_days, builtin, enabled)
         VALUES (?1, ?2, ?3, ?4, ?5, 'quarantine_move', 0, 0, 1)",
        params![format!("user_{next}"), category.as_str(), label, super::scan::finalize::TEXT_USER_RULE, p.as_str()],
    )
    .map_err(AddRuleError::Db)?;
    let id = tx.last_insert_rowid();
    tx.commit().map_err(AddRuleError::Db)?;
    Ok(id)
}

/// [`add_user_rule`] 실패.
#[derive(Debug)]
pub enum AddRuleError {
    Refused(RuleAddRefusal),
    Db(rusqlite::Error),
}

/// 등록된 클라우드 루트(`visible=1`) 읽기. 정규화를 통과하지 못한 루트·모르는 신뢰 값은 건너뛴다.
pub fn load_cloud_roots(conn: &Connection) -> rusqlite::Result<Vec<CloudRootRef>> {
    let mut st = conn.prepare("SELECT id, root_path, trust_level FROM cloud_roots WHERE visible = 1 ORDER BY id")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (id, path, trust) = row?;
        if let (Ok(path), Some(trust)) = (normalize(Path::new(&path)), CloudTrust::parse(&trust))
            && !path.is_drive_root()
        {
            out.push(CloudRootRef { id, path, trust });
        }
    }
    Ok(out)
}

// ---- 직접 삭제 증서 (D-7) ----

/// 직접 삭제 증서. `fsops/remove.rs` 의 `remove_regenerable` 가 소유권으로 받는다(복제 불가). 만드는 길은
/// [`prove_regenerable`] 하나.
///
/// 묶인 것: 정규화한 경로 + 파일 ID(볼륨 일련번호 + `FileIdInfo`) — 실행 때 같은 경로를 다시 열어 ID 가 다르면 거부해야
/// 한다(증서 돌려쓰기·교체 반증, R3-T3). 증서를 만들 때 잰 값([`RegenerableProof::measure`])은 스캔과 같은 엔진으로 잰
/// 것이라 스캔 값과 바로 비교할 수 있다(F-03.6 재검증).
#[must_use = "증서는 remove_regenerable 에 넘겨야 의미가 있다"]
pub struct RegenerableProof {
    path: NormPath,
    file_id: FileId,
    is_directory: bool,
    rule: BuiltinRule,
    checked_at_ms: i64,
    measure: ItemMeasure,
}

impl fmt::Debug for RegenerableProof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // 경로는 로그로 나가지 않게 빼고 규칙만.
        f.debug_struct("RegenerableProof").field("rule", &self.rule.key()).field("is_directory", &self.is_directory).finish()
    }
}

impl RegenerableProof {
    pub fn path(&self) -> &NormPath {
        &self.path
    }

    pub fn file_id(&self) -> FileId {
        self.file_id
    }

    pub fn is_directory(&self) -> bool {
        self.is_directory
    }

    pub fn rule(&self) -> BuiltinRule {
        self.rule
    }

    pub fn checked_at_ms(&self) -> i64 {
        self.checked_at_ms
    }

    pub fn measure(&self) -> &ItemMeasure {
        &self.measure
    }

    /// 캐시·브라우저 캐시 규칙이면 `true` — 지울 파일을 파일마다 [`RegenerableProof::file_old_enough`] 로 고른다(D-4).
    /// `user_temp` 는 항목 전체가 경과일을 넘었음을 이미 확인했다.
    pub fn per_file_age(&self) -> bool {
        self.rule.per_file_age()
    }

    /// 파일의 수정 시각이 규칙 경과일을 넘었는가(증서를 만든 시각 기준).
    pub fn file_old_enough(&self, last_write_ms: i64) -> bool {
        is_old_enough(last_write_ms, self.checked_at_ms, self.rule.min_age_days())
    }
}

/// `last_write_ms` 가 `now_ms` 보다 `days` 일 이상 전인가(경계 포함). `days == 0` 이면 언제나 참.
pub fn is_old_enough(last_write_ms: i64, now_ms: i64, days: i64) -> bool {
    days <= 0 || last_write_ms <= now_ms.saturating_sub(days.saturating_mul(DAY_MS))
}

/// 증서를 만들지 못한 이유.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofRefusal {
    /// [`DIRECT_DELETE_APPROVED`] 가 `false`
    NotApproved,
    /// C-1 실제 읽기 모드 루트(변경 금지)
    ReadOnlyRoots,
    Path(PathRefusal),
    /// 파일을 직접 지우는 규칙(§3.4.1 A 6개 + R12 `thumbcache`·`crashdumps_user`)의 경로가 아니다(DB 위조 행·사용자 규칙 포함)
    NotDirectDeleteRule,
    InsideSystem,
    InsideCloudRoot,
    /// 사용자 격리 규칙 폴더 안(②′ 가 ③ 보다 앞선다)
    InsideUserRule,
    /// `.git` 작업 트리 안이거나 항목 안에 `.git`
    GitInside,
    /// 항목 안(또는 자신)에 이름 대리 재분석 지점
    ReparseInside,
    /// 항목 안(또는 자신)에 클라우드 자리표시자·등록된 클라우드 루트
    CloudPlaceholder,
    /// 항목 안에 제외 폴더(pcdeck 데이터·격리 보관함·`%TEMP%\claude`)·사용자 규칙 폴더·시스템 경로
    ProtectedInside,
    /// 경과일 미달(`user_temp` 는 트리 안 가장 최근 수정 시각, K-49 ②)
    TooNew,
    /// 경과일을 넘은 파일이 하나도 없다(캐시 규칙)
    NothingOld,
    Os(i64),
}

impl ProofRefusal {
    pub const fn code(self) -> &'static str {
        match self {
            ProofRefusal::NotApproved => "not_approved",
            ProofRefusal::ReadOnlyRoots => "read_only_roots",
            ProofRefusal::Path(p) => p.code(),
            ProofRefusal::NotDirectDeleteRule => "not_direct_delete_rule",
            ProofRefusal::InsideSystem => "inside_system",
            ProofRefusal::InsideCloudRoot => "inside_cloud_root",
            ProofRefusal::InsideUserRule => "inside_user_rule",
            ProofRefusal::GitInside => "git_inside",
            ProofRefusal::ReparseInside => "reparse_inside",
            ProofRefusal::CloudPlaceholder => "cloud_placeholder",
            ProofRefusal::ProtectedInside => "protected_inside",
            ProofRefusal::TooNew => "too_new",
            ProofRefusal::NothingOld => "nothing_old",
            ProofRefusal::Os(_) => "os_error",
        }
    }

    /// 실행 결과 칸으로 옮길 때(R3-T3 참고값). 경과일·지울 것 없음 = 건너뜀, OS 오류 = 실패, 나머지 = 경계 거부.
    pub const fn item_result(self) -> ItemResult {
        match self {
            ProofRefusal::Path(p) => p.item_result(),
            ProofRefusal::TooNew | ProofRefusal::NothingOld => ItemResult::Skipped,
            ProofRefusal::Os(_) => ItemResult::Failed,
            _ => ItemResult::RefusedPath,
        }
    }

    pub const fn error_detail(self) -> Option<ErrorDetail> {
        match self {
            ProofRefusal::Path(p) => p.error_detail(),
            ProofRefusal::ReparseInside => Some(ErrorDetail::ReparseInside),
            ProofRefusal::CloudPlaceholder | ProofRefusal::InsideCloudRoot => Some(ErrorDetail::CloudPlaceholder),
            ProofRefusal::GitInside => Some(ErrorDetail::GitInside),
            ProofRefusal::Os(5) => Some(ErrorDetail::AccessDenied),
            _ => None,
        }
    }
}

impl fmt::Display for ProofRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "direct delete proof refused ({})", self.code())
    }
}

impl std::error::Error for ProofRefusal {}

/// 직접 삭제 증서를 만든다 — §3.4.1 A 상수 일치 + 경과일 + 허용 루트 안 + 클라우드·`.git`·재분석 지점 없음 +
/// [`DIRECT_DELETE_APPROVED`]. 파일 내용은 읽지 않는다(메타데이터만, 스캔과 같은 엔진).
pub fn prove_regenerable(ctx: &RuleContext, path: &Path) -> Result<RegenerableProof, ProofRefusal> {
    prove_with(ctx, &OsLister, path)
}

fn prove_with(ctx: &RuleContext, lister: &dyn Lister, path: &Path) -> Result<RegenerableProof, ProofRefusal> {
    // 승인 스위치는 상수만 본다(정책 값·DB 행 무관 — D-5).
    if !DIRECT_DELETE_APPROVED {
        return Err(ProofRefusal::NotApproved);
    }
    if ctx.roots.origin() == RootsOrigin::RealReadOnly {
        return Err(ProofRefusal::ReadOnlyRoots);
    }
    let p = normalize(path).map_err(ProofRefusal::Path)?;
    if p.is_drive_root() {
        return Err(ProofRefusal::Path(PathRefusal::DriveRoot));
    }
    check_local_drive(&p).map_err(ProofRefusal::Path)?;
    if !ctx.roots.base_allowed().iter().any(|r| p.is_within(r)) {
        return Err(ProofRefusal::Path(PathRefusal::OutsideRoots));
    }
    if ctx.roots.is_excluded(&p) {
        return Err(ProofRefusal::Path(PathRefusal::Excluded));
    }
    // 조상: ①·②·②′ 안이면 거부(순위가 앞선 규칙의 땅).
    let mut anc = p.parent();
    while let Some(a) = anc {
        match ctx.targets.exact(a.key()) {
            Some(ItemKind::Builtin(r)) if r.rank() == RANK_SYSTEM => return Err(ProofRefusal::InsideSystem),
            Some(ItemKind::Cloud(_)) => return Err(ProofRefusal::InsideCloudRoot),
            Some(ItemKind::User(_)) => return Err(ProofRefusal::InsideUserRule),
            _ => {}
        }
        anc = a.parent();
    }
    // 항목 자신의 열거 값(부모를 열거해 찾는다 — RECALL_ON_OPEN 항목을 열지 않기 위해).
    let parent = p.parent().ok_or(ProofRefusal::Path(PathRefusal::DriveRoot))?;
    let (entry, parent_manifests) = engine::find_entry(lister, &parent, p.file_name()).map_err(|e| match e {
        engine::FindError::NotFound => ProofRefusal::Path(PathRefusal::NotFound),
        engine::FindError::Os(code) => ProofRefusal::Os(code),
    })?;
    if entry.is_name_surrogate() {
        return Err(ProofRefusal::ReparseInside);
    }
    if entry.is_cloud_placeholder() || entry.open_would_recall() {
        return Err(ProofRefusal::CloudPlaceholder);
    }
    let under_profile = ctx.targets.under_profile_key(p.key());
    let parent_key = parent.key();
    let name_lower = p.file_name().to_lowercase();
    let size = if entry.is_dir() { 0 } else { entry.size };
    let kind = ctx
        .targets
        .match_entry(parent_key, p.key(), &name_lower, entry.is_dir(), size, parent_manifests, under_profile)
        .or_else(|| ctx.targets.exact(p.key()));
    // [R12-T5] 파일을 직접 지우는 규칙 = §3.4.1 A 6개 + `thumbcache` + `crashdumps_user`. 어느 쪽 처분(되돌릴 수 있게 다시 생김 /
    // 되돌릴 수 없음)으로 지울지는 실행이 행의 `proposed_action` 과 이 증서의 규칙 종류를 대조해 정한다(`exec::regenerable`).
    let rule = match kind {
        Some(ItemKind::Builtin(r)) if r.deletes_files() => r,
        _ => return Err(ProofRefusal::NotDirectDeleteRule),
    };
    if (!rule.allows_file_item() && !entry.is_dir()) || (rule.file_only() && entry.is_dir()) {
        return Err(ProofRefusal::NotDirectDeleteRule);
    }
    // 실제 위치: 드라이브 루트부터 자신까지 정션·심볼릭 링크 없음.
    check_no_surrogate_chain(&p).map_err(|e| match e {
        PathRefusal::NameSurrogate => ProofRefusal::ReparseInside,
        other => ProofRefusal::Path(other),
    })?;
    // `.git` 작업 트리 안인가(조상 어디든 `.git` 이 있으면).
    if engine::ancestor_has_git(lister, &p) {
        return Err(ProofRefusal::GitInside);
    }
    // 항목 안(스캔과 같은 엔진).
    let measure =
        engine::measure_item(ctx, lister, &p, &entry, ItemKind::Builtin(rule), None).map_err(|_| ProofRefusal::Os(0))?;
    if measure.link_inside {
        return Err(ProofRefusal::ReparseInside);
    }
    if measure.cloud_inside {
        return Err(ProofRefusal::CloudPlaceholder);
    }
    if measure.git_inside {
        return Err(ProofRefusal::GitInside);
    }
    if measure.protected_inside {
        return Err(ProofRefusal::ProtectedInside);
    }
    let now = ctx.now_ms;
    if rule.per_file_age() {
        if measure.old_bytes == 0 && measure.old_files == 0 {
            return Err(ProofRefusal::NothingOld);
        }
    } else if !is_old_enough(measure.newest_ms, now, rule.min_age_days()) {
        return Err(ProofRefusal::TooNew);
    }
    // 파일 ID 를 묶는다(열거로 RECALL 표시가 없음을 확인한 뒤에만 연다).
    let info = stat_no_follow(p.as_path()).map_err(|e| {
        if e.is_not_found() { ProofRefusal::Path(PathRefusal::NotFound) } else { ProofRefusal::Os(e.code().unwrap_or(0)) }
    })?;
    if info.is_name_surrogate() {
        return Err(ProofRefusal::ReparseInside);
    }
    if info.is_cloud_placeholder() {
        return Err(ProofRefusal::CloudPlaceholder);
    }
    if info.is_directory != entry.is_dir() {
        return Err(ProofRefusal::Path(PathRefusal::NotFound));
    }
    Ok(RegenerableProof { path: p, file_id: info.file_id, is_directory: info.is_directory, rule, checked_at_ms: now, measure })
}

/// 실행 직전 규칙 재일치(MASTERPLAN-R3 D-6 ③, R3-D6) — 항목 행이 말하는 내장 규칙 `rule` 이 **지금 이 경로에** 실제로
/// 들어맞는가. 행의 `rule_id` 만 믿으면 DB 를 고친 행(처분 `quarantine` + 아무 규칙)이 어떤 규칙에도 안 맞는 폴더를 격리할
/// 수 있다(T7a 결함 4). 스캔과 같은 판정 한 벌을 쓴다: 경로 일치표 후보([`RuleTargets::match_entry`] 와 같은 조건 —
/// `each_candidate`)와 ⑤ `.git` 표지(스캔의 폴더 범위 판정과 같은 조건 — 프로필 안 폴더 바로 아래 `.git`).
///
/// 순위 다툼(어느 규칙이 이기는가)은 보지 않는다 — 스캔 뒤 다른 규칙이 앞서게 됐어도 행의 규칙이 여전히 맞으면 그 처분
/// (격리 — 되돌릴 수 있음)은 정당하다. ①(시스템)은 언제나 거짓. 직접 삭제 허가는 이 함수가 아니라 [`prove_regenerable`]
/// 만 준다. `entry` = 이름 찾기로 얻은 항목 자신(따라가지 않은 값).
pub fn builtin_rule_fits(ctx: &RuleContext, lister: &dyn Lister, rule: BuiltinRule, p: &NormPath, entry: &DirEntry) -> bool {
    if rule.rank() == RANK_SYSTEM || entry.is_name_surrogate() {
        return false;
    }
    let Some(parent) = p.parent() else { return false };
    let under_profile = ctx.targets.under_profile_key(p.key());
    if rule == BuiltinRule::GitWorkFolder {
        return entry.is_dir()
            && under_profile
            && p.key() != ctx.roots.profile().key()
            && lister.exists_no_follow(&p.as_path().join(".git"));
    }
    let name_lower = p.file_name().to_lowercase();
    // ④ 는 부모 폴더의 매니페스트를 봐야 한다 — 그 이름일 때만 부모를 열거한다(재측정은 부모 전체를 열거하지 않는 것이
    // 기본이라 다른 규칙에는 이 비용을 들이지 않는다).
    let manifests = if entry.is_dir() && dev_output_needs(&name_lower).is_some() {
        match engine::find_entry(lister, &parent, p.file_name()) {
            Ok((_, m)) => m,
            Err(_) => return false,
        }
    } else {
        0
    };
    let size = if entry.is_dir() { 0 } else { lister.local_size(p.as_path(), entry) };
    let want = ItemKind::Builtin(rule);
    let mut fits = false;
    ctx.targets.each_candidate(parent.key(), p.key(), &name_lower, entry.is_dir(), size, manifests, under_profile, &mut |k| {
        fits |= k == want;
    });
    fits
}

/// `DirEntry` 의 이름(소문자 열쇠용). 짝 없는 서로게이트는 대체 문자.
pub(crate) fn lower_name(e: &DirEntry) -> String {
    e.name.to_string_lossy().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifteen_rules_with_03_values() {
        assert_eq!(BUILTIN_RULES.len(), 15);
        let a: Vec<_> = BUILTIN_RULES.iter().filter(|r| r.table_kind() == RuleKind::RegenerableDelete).collect();
        let b: Vec<_> = BUILTIN_RULES.iter().filter(|r| r.table_kind() == RuleKind::QuarantineMove).collect();
        let c: Vec<_> = BUILTIN_RULES.iter().filter(|r| r.table_kind() == RuleKind::InfoOnly).collect();
        let c2: Vec<_> = BUILTIN_RULES.iter().filter(|r| r.table_kind() == RuleKind::IrreversibleDelete).collect();
        assert_eq!((a.len(), b.len(), c.len(), c2.len()), (7, 4, 2, 2));
        for (i, r) in BUILTIN_RULES.iter().enumerate() {
            assert_eq!(*r as usize, i, "변형 선언 순서 = 배열 순서(ItemKindOrd): {}", r.key());
            assert_eq!(BuiltinRule::from_key(r.key()), Some(*r));
            assert!(!r.label_ko().is_empty() && !r.explanation_ko().is_empty());
            assert!(!r.path_pattern().contains(":\\"), "규칙에 고유 경로 금지: {}", r.key());
            assert_eq!(r.scope(), SCOPE_USER);
            // DDL CHECK 와 같은 조건: 되돌릴 수 없는 삭제 → 위험 등급
            assert!(r.table_kind() != RuleKind::IrreversibleDelete || r.grade() == GRADE_RISK, "{}", r.key());
        }
        assert!(DIRECT_DELETE_APPROVED, "F-D12 결재 2026-11-11");
        assert_eq!(BuiltinRule::NpmCache.kind(false), RuleKind::QuarantineMove);
        assert_eq!(BuiltinRule::NpmCache.kind(true), RuleKind::RegenerableDelete);
        assert_eq!(BuiltinRule::GitWorkFolder.kind(true), RuleKind::QuarantineMove);
        assert_eq!(BuiltinRule::RecycleBinEmpty.kind(true), RuleKind::IrreversibleDelete);
        assert_eq!(BuiltinRule::Thumbcache.grade(), GRADE_CAUTION, "D-7 · M-6");
        assert_eq!(BuiltinRule::from_key("recycle_bin"), None, "F-35.5 — 옛 표시 전용 규칙은 상수에서 빠졌다");
        assert!(RETIRED_BUILTIN_KEYS.contains(&"recycle_bin"));
        assert!(BuiltinRule::GitWorkFolder.explanation_ko().contains("커밋하지 않은 변경이 있는지 pcdeck 은 확인하지 못합니다"));
    }

    #[test]
    fn r12_name_patterns() {
        assert!(is_thumbcache_name("thumbcache_256.db") && is_thumbcache_name("thumbcache_idx.db"));
        for no in ["thumbcache_.db", "thumbcache_256.db-wal", "iconcache_16.db", "thumbcache256.db", "xthumbcache_1.db"] {
            assert!(!is_thumbcache_name(no), "{no}");
        }
        assert!(is_dump_name("app.exe.1234.dmp"));
        assert!(!is_dump_name(".dmp") && !is_dump_name("a.dmp.txt"));
    }

    #[test]
    fn ages_and_keys() {
        assert!(is_old_enough(0, 3 * DAY_MS, 3));
        assert!(!is_old_enough(1, 3 * DAY_MS, 3));
        assert!(is_old_enough(i64::MAX, 0, 0));
        assert_eq!(join_key(r"c:\", "a"), r"c:\a");
        assert_eq!(join_key(r"c:\x", r"a\b"), r"c:\x\a\b");
        assert_eq!(parent_of_key(r"c:\a\b"), Some(r"c:\a"));
        assert_eq!(parent_of_key(r"c:\a"), Some(r"c:\"));
        assert_eq!(parent_of_key(r"c:\"), None);
        assert_eq!(dev_output_needs("target"), Some(MF_CARGO_TOML));
        assert_eq!(dev_output_needs("src"), None);
        assert_eq!(manifest_bit("package.json"), MF_PACKAGE_JSON);
        assert_eq!(PAGEFILE_NAMES.len(), 3);
    }
}
