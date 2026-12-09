//! R4-T5 중계기 시험 공통 — 실제 `pcdeck-hook.exe` 를 자식으로 띄우고(끝날 때까지 기다림, 강제 종료 없음) 종료 코드·출력 바이트·
//! 시간을 잰다. 격리: `PCDECK_TEST_MODE=1` + `%TEMP%\pcdeck-hook-t5\…` 가짜 데이터 폴더, `CLAUDE_CONFIG_DIR` = 가짜(중계기는 읽지 않음).
//! 카나리·토큰 모양 문자열은 **실행 중 조각을 이어 붙여** 만든다(소스에 완성형 없음 — 개발 규칙 §16, 누출 검사 오탐 방지).

#![allow(dead_code)]

use pcdeck_core::claude::ingest::HookSignal;
use pcdeck_core::claude::receiver::{self, Receiver, ReceiverConfig, Reject, Sink};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[path = "../../../pcdeck-core/tests/common/test_dir.rs"]
pub mod test_dir;

pub const EVENTS: [&str; 8] =
    ["SessionStart", "UserPromptSubmit", "PreToolUse", "PermissionRequest", "Notification", "Stop", "StopFailure", "SessionEnd"];

/// `%TEMP%\pcdeck-hook-t5\<이름>-<실행ID>` — 이 시험 묶음이 끝날 때 정리(R-018).
pub fn fresh(name: &str) -> PathBuf {
    let d = test_dir::fresh_path("pcdeck-hook-t5", name);
    test_dir::own(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub fn exe() -> PathBuf {
    std::env::var_os("PCDECK_HOOK_EXE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_pcdeck-hook")))
}

/// 실행마다 다른 난수 조각(시각·pid·순번 섞음 — 외부 크레이트 없이).
pub fn noise(n: usize, alphabet: &[u8]) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0x9e37_79b9_7f4a_7c15);
    let mut x = SEQ.fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::SeqCst)
        ^ (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1))
        ^ (u64::from(std::process::id()) << 32);
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            alphabet[(x % alphabet.len() as u64) as usize] as char
        })
        .collect()
}

const ALNUM: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// 이 실행의 카나리 묶음(평문 카나리 + 토큰 모양 가짜 3종). 값은 출력하지 않는다.
pub struct Canaries {
    pub plain: String,
    pub anthropic_like: String,
    pub github_like: String,
    pub base64_like: String,
}

impl Canaries {
    pub fn new() -> Canaries {
        Canaries {
            plain: ["PCD", "T5", "CANARY", &noise(10, ALNUM)].join("-"),
            anthropic_like: ["sk", "-", "ant", "-", "api03", "-", &noise(80, ALNUM)].concat(),
            github_like: ["gh", "p_", &noise(36, ALNUM)].concat(),
            base64_like: noise(120, B64),
        }
    }
    pub fn all(&self) -> [&str; 4] {
        [&self.plain, &self.anthropic_like, &self.github_like, &self.base64_like]
    }
    /// 주어진 바이트에 카나리(UTF-8·UTF-16LE)가 있으면 그 종류 이름들.
    pub fn found_in(&self, bytes: &[u8]) -> Vec<&'static str> {
        let names = ["plain", "anthropic_like", "github_like", "base64_like"];
        let mut out = Vec::new();
        for (name, c) in names.iter().zip(self.all()) {
            let u8b = c.as_bytes().to_vec();
            let u16b: Vec<u8> = c.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
            if contains(bytes, &u8b) || contains(bytes, &u16b) {
                out.push(*name);
            }
        }
        out
    }
}

pub fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// 훅 입력(JSON). 카나리를 비밀 자리 전부(`prompt`·`tool_input`·`tool_response`·`last_assistant_message`·`transcript_path`·`message`)에.
pub fn hook_json(event: &str, session: &str, cwd: &str, c: &Canaries, extra: &str) -> Vec<u8> {
    format!(
        "{{\"session_id\":\"{session}\",\"transcript_path\":\"C:\\\\fake\\\\{p}\\\\{a}.jsonl\",\"cwd\":\"{cwd}\",\
         \"permission_mode\":\"default\",\"hook_event_name\":\"{event}\",\"prompt\":\"{p} {a} {g} {b}\",\
         \"tool_name\":\"Bash\",\"tool_input\":{{\"command\":\"echo {a}\",\"env\":{{\"T\":\"{g}\"}},\"k\":[{{\"x\":\"{b}\"}}]}},\
         \"tool_response\":{{\"stdout\":\"{p}\"}},\"last_assistant_message\":\"{p} {g}\",\"message\":\"{a}\",\
         \"stop_hook_active\":false{extra}}}",
        cwd = esc(cwd),
        p = c.plain,
        a = c.anthropic_like,
        g = c.github_like,
        b = c.base64_like,
    )
    .into_bytes()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Got {
    Accepted(HookSignal),
    Rejected(Reject),
}

#[derive(Clone, Default)]
pub struct Collect(pub Arc<Mutex<Vec<Got>>>);

impl Sink for Collect {
    fn accepted(&mut self, sig: HookSignal, _now: i64) {
        self.0.lock().unwrap().push(Got::Accepted(sig));
    }
    fn rejected(&mut self, why: Reject, _now: i64) {
        self.0.lock().unwrap().push(Got::Rejected(why));
    }
}

impl Collect {
    pub fn settle(&self, want: usize, max: Duration) -> Vec<Got> {
        let until = Instant::now() + max;
        loop {
            let v = self.0.lock().unwrap().clone();
            if v.len() >= want || Instant::now() > until {
                return v;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// 데이터 폴더 + 수신기.
pub fn live(name: &str, tweak: impl FnOnce(&mut ReceiverConfig)) -> (PathBuf, Receiver, Collect) {
    let home = fresh(name);
    let mut cfg = ReceiverConfig::new(receiver::run_dir(&home));
    tweak(&mut cfg);
    let c = Collect::default();
    let r = Receiver::start(cfg, Box::new(c.clone())).unwrap();
    (home, r, c)
}

pub enum Stdin {
    Bytes(Vec<u8>),
    /// 닫지 않음(중계기 자체 상한까지)
    HoldOpen,
}

#[derive(Debug)]
pub struct Outcome {
    pub code: Option<i32>,
    pub out_bytes: usize,
    pub err_bytes: usize,
    pub took: Duration,
}

impl Outcome {
    pub fn silent_zero(&self) -> bool {
        self.code == Some(0) && self.out_bytes == 0 && self.err_bytes == 0
    }
    pub fn ms(&self) -> f64 {
        self.took.as_secs_f64() * 1000.0
    }
}

/// 중계기 한 번. `home` = None 이면 `PCDECK_HOME` 없음. 시간 = 생성 직전 → 종료 확인(Claude Code 가 겪는 시간과 같은 정의).
pub fn run_hook(args: &[&str], home: Option<&Path>, stdin: Stdin, extra_env: &[(&str, &str)]) -> Outcome {
    let claude_home = std::env::temp_dir().join("pcdeck-hook-t5").join("fake-claude-home");
    let mut cmd = Command::new(exe());
    cmd.args(args)
        .env_remove("PCDECK_HOME")
        .env("PCDECK_TEST_MODE", "1")
        .env("CLAUDE_CONFIG_DIR", &claude_home)
        .env_remove("PCDECK_HOOK_FAULT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(h) = home {
        cmd.env("PCDECK_HOME", h);
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let t0 = Instant::now();
    let mut child = cmd.spawn().unwrap();
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let ro = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = out.read_to_end(&mut v);
        v.len()
    });
    let re = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = err.read_to_end(&mut v);
        v.len()
    });
    let pipe = child.stdin.take().unwrap();
    let (status, took) = match stdin {
        Stdin::Bytes(b) => {
            let w = std::thread::spawn(move || {
                let mut pipe = pipe;
                let _ = pipe.write_all(&b);
            });
            let status = child.wait().unwrap();
            let took = t0.elapsed();
            let _ = w.join();
            (status, took)
        }
        Stdin::HoldOpen => {
            let status = child.wait().unwrap();
            let took = t0.elapsed();
            drop(pipe);
            (status, took)
        }
    };
    Outcome { code: status.code(), out_bytes: ro.join().unwrap(), err_bytes: re.join().unwrap(), took }
}

pub struct Stats {
    pub n: usize,
    pub mean: f64,
    pub p50: f64,
    pub p95: f64,
    pub max: f64,
}

pub fn stats(mut v: Vec<f64>) -> Stats {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    let mean = v.iter().sum::<f64>() / n.max(1) as f64;
    let p = |q: f64| v[((n as f64 * q).ceil() as usize).clamp(1, n) - 1];
    Stats { n, mean, p50: p(0.5), p95: p(0.95), max: v[n - 1] }
}

impl std::fmt::Display for Stats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "n={} mean={:.2} p50={:.2} p95={:.2} max={:.2}", self.n, self.mean, self.p50, self.p95, self.max)
    }
}
