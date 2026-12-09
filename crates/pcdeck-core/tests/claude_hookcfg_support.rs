//! R4-T3 설정 병합·원복 시험 공통 도우미 — `claude_hookcfg*.rs` 가 `#[path]` 로 끌어 쓴다(이 파일 자체도 시험 묶음으로 빌드되지만
//! 시험은 0개).
//!
//! **사용자의 실제 `~/.claude` 는 읽지도 쓰지도 않는다.** 모든 Claude 홈은 `%TEMP%\pcdeck-r4-t3\<시험>-<pid>-<시각>-<순번>\claude-home`
//! (가짜 홈), 되돌림 기록은 같은 폴더의 `data\`. 서비스는 늘 [`ClaudeHome::resolve`] 시험 모드(명시 홈 + 실제 홈 겹침 거부 가드)를
//! 거쳐 만든다. 고정 입력은 `tests/r4/fixtures/hookcfg/*.settings`(가짜 값 — `gen_fixtures.py`). 시험 폴더는 이 시험 묶음이 끝날 때
//! 가드(`common/test_dir.rs`)가 정리한다(R-018).

#![allow(dead_code, unused_imports)]

use pcdeck_core::claude::hookcfg::service::{HookAction, HookError, HookFaultHook, HookService, HookServiceConfig, WriteOutcome};
use pcdeck_core::claude::hookcfg::{ClaudeHome, HookPlan, RealClaudeRoots};
use pcdeck_core::event_log::Level;
use pcdeck_core::home::{ProcessEnv, RunMode};
use std::path::{Path, PathBuf};

#[path = "common/test_dir.rs"]
mod test_dir;

/// 시험용 가짜 설치 경로(S-9 스파이크와 같음 — 실제 설치 경로 아님).
pub const EXE: &str = r"C:\fake-install\pcdeck\pcdeck-hook.exe";
/// 고정 입력의 이전 위치 항목 경로.
pub const LEGACY: &str = r"C:\old-install\pcdeck\pcdeck-hook.exe";
pub const T0: i64 = 1_800_000_000_000;

pub fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tests").join("r4").join("fixtures").join("hookcfg")
}

pub fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(fixtures_dir().join(format!("{name}.settings"))).unwrap()
}

/// S-9 의 13 변형 이름.
pub const VARIANTS: [&str; 13] = [
    "v00_main_requested_path",
    "v01_canonical_lf_2sp",
    "v02_crlf",
    "v03_indent4",
    "v04_tab_indent",
    "v05_compact_one_line",
    "v06_utf8_bom",
    "v07_u_escapes",
    "v08_no_final_newline",
    "v09_no_hooks_key",
    "v10_empty_object",
    "v11_only_permissions",
    "v12_noncanonical_numbers",
];

/// 시험 하나의 가짜 홈.
pub struct Env {
    pub root: PathBuf,
    pub claude: PathBuf,
    pub data: PathBuf,
}

impl Env {
    /// 새 시험 폴더(Claude 홈 폴더를 만든다 — `make_claude=false` 면 만들지 않음).
    pub fn new(name: &str, make_claude: bool) -> Env {
        let root = test_dir::fresh_path("pcdeck-r4-t3", name);
        test_dir::own(&root); // 이 시험 묶음이 끝날 때 정리(R-018). 만들기 전에 등록한다
        let claude = root.join("claude-home");
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        if make_claude {
            std::fs::create_dir_all(&claude).unwrap();
        }
        Env { root, claude, data }
    }

    pub fn with_settings(name: &str, bytes: &[u8]) -> Env {
        let e = Env::new(name, true);
        std::fs::write(e.settings(), bytes).unwrap();
        e
    }

    pub fn settings(&self) -> PathBuf {
        self.claude.join("settings.json")
    }

    pub fn temp_file(&self) -> PathBuf {
        self.claude.join("settings.json.pcdeck-tmp")
    }

    pub fn read(&self) -> Vec<u8> {
        std::fs::read(self.settings()).unwrap()
    }

    pub fn records(&self) -> Vec<String> {
        match std::fs::read_dir(self.data.join("claude-hook")) {
            Ok(rd) => rd.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect(),
            Err(_) => Vec::new(),
        }
    }

    pub fn home(&self) -> ClaudeHome {
        let real = RealClaudeRoots::from_os(&ProcessEnv).unwrap();
        ClaudeHome::resolve(RunMode::Test, Some(&self.claude), &ProcessEnv, real).unwrap()
    }

    pub fn config(&self, plan: HookPlan) -> HookServiceConfig {
        HookServiceConfig { home: self.home(), data_dir: self.data.clone(), hook_exe: PathBuf::from(EXE), plan, managed_settings: None }
    }

    pub fn svc(&self) -> HookService {
        HookService::new(self.config(HookPlan::r4_default())).unwrap()
    }

    pub fn svc_with_fault(&self, hook: HookFaultHook) -> HookService {
        self.svc().with_fault(hook)
    }
}

/// 사건 기록 모음.
#[derive(Default)]
pub struct Log(pub Vec<(&'static str, Level)>);

impl Log {
    pub fn f(&mut self) -> impl FnMut(&'static str, Level) + '_ {
        |e, l| self.0.push((e, l))
    }

    pub fn events(&self) -> Vec<&'static str> {
        self.0.iter().map(|x| x.0).collect()
    }
}

pub fn install(svc: &HookService, legacy: bool, now: i64) -> Result<WriteOutcome, HookError> {
    let p = svc.preview(HookAction::Install, legacy, now)?;
    let token = p.token.expect("바뀔 것이 있어야 토큰");
    let mut log = Log::default();
    svc.install(&token, now, &mut log.f())
}

pub fn remove(svc: &HookService, legacy: bool, now: i64) -> Result<WriteOutcome, HookError> {
    let p = svc.preview(HookAction::Remove, legacy, now)?;
    let token = p.token.expect("뺄 것이 있어야 토큰");
    let mut log = Log::default();
    svc.remove(&token, now, &mut log.f())
}

pub fn parse(bytes: &[u8]) -> pcdeck_core::json::Value {
    pcdeck_core::claude::hookcfg::doc::Doc::load(bytes).unwrap().value
}

/// 핸들러 `command` 가 `cmd` 인 개수(모든 이벤트).
pub fn count_command(v: &pcdeck_core::json::Value, cmd: &str) -> usize {
    let Some(hooks) = v.get("hooks").and_then(|h| h.as_object()) else { return 0 };
    hooks
        .values()
        .filter_map(|g| g.as_array())
        .flatten()
        .filter_map(|g| g.get("hooks").and_then(|h| h.as_array()))
        .flatten()
        .filter(|h| h.get("command").and_then(|c| c.as_str()) == Some(cmd))
        .count()
}

/// 원본 바이트 앞에 루트 멤버 하나를 더한다(사용자가 다른 키를 고친 흉내 — BOM 은 그대로).
pub fn user_adds_root_key(bytes: &[u8]) -> Vec<u8> {
    let bom = bytes.starts_with(b"\xEF\xBB\xBF");
    let body = &bytes[if bom { 3 } else { 0 }..];
    let text = std::str::from_utf8(body).unwrap();
    let i = text.find('{').unwrap();
    let mut out = Vec::new();
    if bom {
        out.extend_from_slice(b"\xEF\xBB\xBF");
    }
    out.extend_from_slice(text[..=i].as_bytes());
    out.extend_from_slice(b"\"userAddedAfterInstall\": \"\xEC\x82\xAC\xEC\x9A\xA9\xEC\x9E\x90 \xEC\x88\x98\xEC\xA0\x95\"");
    if !text[i + 1..].trim_start().starts_with('}') {
        out.push(b',');
    }
    out.extend_from_slice(text[i + 1..].as_bytes());
    out
}
