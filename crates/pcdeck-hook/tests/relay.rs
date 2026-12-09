//! 실제 `pcdeck-hook.exe` 프로세스 시험 (MASTERPLAN-R4 D-1 — 종료 코드 0·출력 0바이트·800 ms, 오류 주입, 허용 필드만 전달).
//!
//! 격리(RG5·개발 규칙 §16): 모든 실행은 `PCDECK_TEST_MODE=1` + `%TEMP%\pcdeck-hook-tests\…` 가짜 데이터 폴더(`PCDECK_HOME`) +
//! 가짜 Claude 홈(`CLAUDE_CONFIG_DIR`, 중계기는 읽지 않음 — 혹시 읽어도 가짜)으로만 띄운다. 실제 `~/.claude`·운영 데이터
//! 폴더·실제 Claude Code 를 건드리지 않는다. 카나리·토큰 모양 값은 가짜. 시험 폴더는 이 시험 묶음이 끝날 때 가드가 지운다(R-018).
//! 자식 프로세스는 끝날 때까지 기다린다(강제 종료 없음 — F-00.16).
//!
//! `measure_pipe_judgment`(#[ignore]) = 파이프 판정 수치: 서버 없음·이름 남음·바쁨·정상 × N회. 릴리스 결과물로 재려면
//! `PCDECK_HOOK_EXE=<경로>` 를 주고 `cargo test -p pcdeck-hook --test relay -- --ignored --nocapture`.

use pcdeck_core::claude::ingest::HookSignal;
use pcdeck_core::claude::receiver::{self, Receiver, ReceiverConfig, Reject, Sink, client};
use pcdeck_core::claude::state::HookEvent;
use pcdeck_core::claude::token;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CANARY: &str = "CANARY-R4T2-9c1e";
const FAKE_KEY: &str = "sk-ant-FAKEFAKEFAKEFAKEFAKEFAKE0000";

/// 시험 임시 폴더 가드(R-018) — pcdeck-core 시험 도우미 한 파일을 같이 쓴다.
#[path = "../../pcdeck-core/tests/common/test_dir.rs"]
mod test_dir;

/// `%TEMP%\pcdeck-hook-tests\<이름>-<실행ID>` — 이 시험 묶음이 끝날 때 정리된다.
fn fresh(name: &str) -> PathBuf {
    let d = test_dir::fresh_path("pcdeck-hook-tests", name);
    test_dir::own(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn exe() -> PathBuf {
    std::env::var_os("PCDECK_HOOK_EXE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_pcdeck-hook")))
}

#[derive(Debug, Clone, PartialEq)]
enum Got {
    Accepted(HookSignal),
    Rejected(Reject),
}

#[derive(Clone, Default)]
struct Collect(Arc<Mutex<Vec<Got>>>);

impl Sink for Collect {
    fn accepted(&mut self, sig: HookSignal, _now: i64) {
        self.0.lock().unwrap().push(Got::Accepted(sig));
    }
    fn rejected(&mut self, why: Reject, _now: i64) {
        self.0.lock().unwrap().push(Got::Rejected(why));
    }
}

impl Collect {
    fn settle(&self, want: usize, max: Duration) -> Vec<Got> {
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

enum StdinMode {
    Bytes(Vec<u8>),
    /// 쓰고 나서도 닫지 않음(프로세스가 끝날 때까지 붙잡음)
    HoldOpen,
}

struct Outcome {
    code: Option<i32>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    took: Duration,
}

impl Outcome {
    fn assert_silent_zero(&self, what: &str) {
        assert_eq!(self.code, Some(0), "{what}: 종료 코드 0");
        assert!(self.stdout.is_empty(), "{what}: 표준 출력 0바이트 (받음 {})", self.stdout.len());
        assert!(self.stderr.is_empty(), "{what}: 표준 오류 0바이트 (받음 {})", self.stderr.len());
        // 800 ms 자체 상한 + 프로세스 생성·종료(병렬 시험 부하 포함) 여유
        assert!(self.took < Duration::from_millis(2_500), "{what}: {:?}", self.took);
    }
}

/// 중계기 한 번. `home` = None 이면 PCDECK_HOME 없음(시험 모드인데 폴더 없음).
fn run_hook(args: &[&str], home: Option<&Path>, stdin: StdinMode, extra_env: &[(&str, &str)]) -> Outcome {
    let claude_home = std::env::temp_dir().join("pcdeck-hook-tests").join("fake-claude-home");
    if !claude_home.exists() {
        test_dir::own(&claude_home); // 이 실행이 처음 만들게 될 때만 — 중계기가 혹시 만들면 시험 묶음이 끝날 때 함께 정리(R-018)
    }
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
        v
    });
    let re = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = err.read_to_end(&mut v);
        v
    });
    let mut stdin_pipe = child.stdin.take().unwrap();
    let held = match stdin {
        StdinMode::Bytes(b) => {
            // 큰 입력은 따로 쓴다(자식이 끝나면 쓰기 실패 — 무시)
            let w = std::thread::spawn(move || {
                let _ = stdin_pipe.write_all(&b);
            });
            Some(w)
        }
        StdinMode::HoldOpen => {
            let status = child.wait().unwrap();
            let took = t0.elapsed();
            drop(stdin_pipe);
            return Outcome { code: status.code(), stdout: ro.join().unwrap(), stderr: re.join().unwrap(), took };
        }
    };
    let status = child.wait().unwrap();
    let took = t0.elapsed();
    if let Some(w) = held {
        let _ = w.join();
    }
    Outcome { code: status.code(), stdout: ro.join().unwrap(), stderr: re.join().unwrap(), took }
}

fn hook_json(event: &str, extra: &str) -> Vec<u8> {
    format!(
        "{{\"session_id\":\"5f2d1c9e-aaaa-bbbb-cccc-000000000001\",\"transcript_path\":\"C:\\\\Users\\\\x\\\\.claude\\\\{CANARY}.jsonl\",\
         \"cwd\":\"C:\\\\work\\\\데모 폴더\",\"permission_mode\":\"default\",\"hook_event_name\":\"{event}\",\
         \"prompt\":\"{CANARY} {FAKE_KEY}\",\"tool_input\":{{\"command\":\"echo {CANARY}\",\"k\":[{{\"x\":\"{FAKE_KEY}\"}}]}},\
         \"last_assistant_message\":\"{CANARY}\",\"tool_response\":{{\"stdout\":\"{CANARY}\"}}{extra}}}"
    )
    .into_bytes()
}

/// 데이터 폴더 + 수신기(Collect).
fn live(name: &str, tweak: impl FnOnce(&mut ReceiverConfig)) -> (PathBuf, Receiver, Collect) {
    let home = fresh(name);
    let mut cfg = ReceiverConfig::new(receiver::run_dir(&home));
    tweak(&mut cfg);
    let c = Collect::default();
    let r = Receiver::start(cfg, Box::new(c.clone())).unwrap();
    (home, r, c)
}

#[test]
fn forwards_only_allowed_fields() {
    let (home, r, c) = live("relay-ok", |_| {});
    let o = run_hook(&["--event", "UserPromptSubmit"], Some(&home), StdinMode::Bytes(hook_json("UserPromptSubmit", "")), &[]);
    o.assert_silent_zero("정상");
    let got = c.settle(1, Duration::from_secs(3));
    r.stop();
    assert_eq!(got.len(), 1, "{got:?}");
    let Got::Accepted(sig) = &got[0] else { panic!("{got:?}") };
    assert_eq!(sig.event, HookEvent::UserPromptSubmit);
    assert_eq!(sig.session_id, "5f2d1c9e-aaaa-bbbb-cccc-000000000001");
    assert_eq!(sig.cwd_label.as_deref(), Some("데모 폴더"), "마지막 폴더 이름만, 한글 그대로");
    assert!(!sig.sub_agent);
    let shown = format!("{sig:?}");
    assert!(!shown.contains(CANARY) && !shown.contains("FAKEFAKE") && !shown.contains("Users"), "{shown}");
}

#[test]
fn sub_agent_and_notification_fields() {
    let (home, r, c) = live("relay-sub", |_| {});
    let extra = ",\"agent_id\":\"agent-77\",\"agent_type\":\"general\",\"notification_type\":\"permission_prompt\",\"message\":\"CANARY\"";
    let o = run_hook(&["--event", "Notification"], Some(&home), StdinMode::Bytes(hook_json("Notification", extra)), &[]);
    o.assert_silent_zero("서브에이전트 알림");
    let got = c.settle(1, Duration::from_secs(3));
    r.stop();
    let Some(Got::Accepted(sig)) = got.first() else { panic!("{got:?}") };
    assert!(sig.sub_agent);
    assert_eq!(sig.notification_type.as_deref(), Some("permission_prompt"));
}

#[test]
fn nothing_sent_on_mismatch_or_garbage() {
    let (home, r, c) = live("relay-mismatch", |_| {});
    let cases: Vec<(&[&str], Vec<u8>, &str)> = vec![
        (&["--event", "Stop"], hook_json("UserPromptSubmit", ""), "이벤트 이름 불일치"),
        (&["--event", "Stop"], b"{not json".to_vec(), "깨진 JSON"),
        (&["--event", "Stop"], b"".to_vec(), "빈 입력"),
        (&["--event", "PostToolUse"], hook_json("PostToolUse", ""), "모르는 이벤트 인자"),
        (&[], hook_json("Stop", ""), "인자 없음"),
        (&["--event", "Stop", "--extra"], hook_json("Stop", ""), "여분 인자"),
    ];
    for (args, input, what) in cases {
        run_hook(args, Some(&home), StdinMode::Bytes(input), &[]).assert_silent_zero(what);
    }
    std::thread::sleep(Duration::from_millis(200));
    let stats = r.stop().unwrap();
    assert!(c.0.lock().unwrap().is_empty(), "아무것도 보내지 않음");
    assert_eq!(stats.accepted + stats.rejected, 0);
}

#[test]
fn oversized_stdin_is_drained_and_dropped() {
    let (home, r, c) = live("relay-big", |_| {});
    let mut big = hook_json("Stop", "");
    big.truncate(big.len() - 1);
    big.extend_from_slice(b",\"pad\":\"");
    big.resize(16 * 1024 * 1024 + 10, b'a');
    big.extend_from_slice(b"\"}");
    let o = run_hook(&["--event", "Stop"], Some(&home), StdinMode::Bytes(big), &[]);
    o.assert_silent_zero("16 MiB 초과");
    println!("16MiB+ stdin: {:?}", o.took);
    std::thread::sleep(Duration::from_millis(100));
    r.stop();
    assert!(c.0.lock().unwrap().is_empty());
}

#[test]
fn stdin_never_closed_hits_800ms_deadline() {
    let home = fresh("relay-hang");
    let o = run_hook(&["--event", "Stop"], Some(&home), StdinMode::HoldOpen, &[]);
    o.assert_silent_zero("입력이 닫히지 않음");
    assert!(o.took >= Duration::from_millis(780), "자체 상한까지 기다림 {:?}", o.took);
    // 단독 실행 실측 ≈ 816 ms. 병렬 시험(16 MiB 입력 시험이 같이 돌 때)에서는 프로세스 생성·종료가 늦어 1.3 s 까지
    // 관측 — 800 ms 는 중계기 자기 시계(main 진입부터) 기준이라 생성 지연은 포함하지 않는다. 상한은 그 여유를 둔다.
    assert!(o.took < Duration::from_millis(2_000), "자체 상한에서 끝 {:?}", o.took);
    println!("stdin held open: {:?}", o.took);
}

#[test]
fn panic_still_exits_zero_silently() {
    let home = fresh("relay-panic");
    let o = run_hook(&["--event", "Stop"], Some(&home), StdinMode::Bytes(hook_json("Stop", "")), &[("PCDECK_HOOK_FAULT", "panic")]);
    o.assert_silent_zero("패닉 주입");
}

#[test]
fn environment_failures_are_silent_zero() {
    // 시험 모드인데 데이터 폴더 없음
    run_hook(&["--event", "Stop"], None, StdinMode::Bytes(hook_json("Stop", "")), &[]).assert_silent_zero("홈 없음");
    // 홈은 있는데 연결 정보 없음(코어가 한 번도 안 켜짐)
    let empty = fresh("relay-nohome");
    run_hook(&["--event", "Stop"], Some(&empty), StdinMode::Bytes(hook_json("Stop", "")), &[]).assert_silent_zero("서버 없음");
    // 공지 파일 모양이 틀림
    let bad = fresh("relay-badpipe");
    std::fs::create_dir_all(receiver::run_dir(&bad)).unwrap();
    std::fs::write(receiver::run_dir(&bad).join(receiver::PIPE_FILE), "\\\\.\\pipe\\someone-else\n").unwrap();
    run_hook(&["--event", "Stop"], Some(&bad), StdinMode::Bytes(hook_json("Stop", "")), &[]).assert_silent_zero("공지 모양 틀림");
}

#[test]
fn token_missing_or_foreign_install() {
    let (home, r, c) = live("relay-tok", |_| {});
    // ① 토큰 파일 없는 다른 설치가 같은 파이프 이름을 가리킴 → 보내지 않음
    let no_token = fresh("relay-tok-missing");
    std::fs::create_dir_all(receiver::run_dir(&no_token)).unwrap();
    receiver::write_pipe_name(&receiver::run_dir(&no_token), r.pipe_name()).unwrap();
    run_hook(&["--event", "Stop"], Some(&no_token), StdinMode::Bytes(hook_json("Stop", "")), &[]).assert_silent_zero("토큰 없음");
    // ② 자기 토큰을 가진 다른 설치(시험 홈 ↔ 운영 혼선) → 수신기가 401 로 거부, 상태 불변
    let foreign = fresh("relay-tok-foreign");
    std::fs::create_dir_all(receiver::run_dir(&foreign)).unwrap();
    token::load_or_create(&receiver::run_dir(&foreign)).unwrap();
    receiver::write_pipe_name(&receiver::run_dir(&foreign), r.pipe_name()).unwrap();
    run_hook(&["--event", "Stop"], Some(&foreign), StdinMode::Bytes(hook_json("Stop", "")), &[]).assert_silent_zero("남의 토큰");
    let got = c.settle(1, Duration::from_secs(3));
    r.stop();
    assert_eq!(got, vec![Got::Rejected(Reject::BadToken)]);
    let _ = home;
}

#[test]
fn stale_and_busy_pipes_fail_fast() {
    // 이름 남음: 수신기를 멈춘 뒤의 공지 파일
    let (home, r, _c) = live("relay-stale", |_| {});
    r.stop();
    let o = run_hook(&["--event", "Stop"], Some(&home), StdinMode::Bytes(hook_json("Stop", "")), &[]);
    o.assert_silent_zero("이름 남음");
    println!("stale pipe name: {:?}", o.took);
    // 바쁨: 인스턴스 1개를 붙잡음
    let (home, r, c) = live("relay-busy", |cfg| {
        cfg.instances = 1;
        cfg.read_deadline_ms = 5_000;
    });
    let hold = client::connect(r.pipe_name()).unwrap();
    let o = run_hook(&["--event", "Stop"], Some(&home), StdinMode::Bytes(hook_json("Stop", "")), &[]);
    o.assert_silent_zero("바쁨");
    println!("busy pipe: {:?}", o.took);
    drop(hold);
    std::thread::sleep(Duration::from_millis(100));
    r.stop();
    assert!(c.0.lock().unwrap().is_empty(), "바쁨이면 버린다");
}

// ---------------------------------------------------------------------------------------------------------------------
// 파이프 판정 수치 (보고용) — #[ignore]

fn stats(mut v: Vec<f64>) -> String {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    let mean = v.iter().sum::<f64>() / n as f64;
    let p = |q: f64| v[((n as f64 * q).ceil() as usize).clamp(1, n) - 1];
    format!("n={n} mean={mean:.2}ms p50={:.2} p95={:.2} max={:.2}", p(0.5), p(0.95), v[n - 1])
}

fn time_hook(home: Option<&Path>, n: usize, args: &[&str]) -> Vec<f64> {
    (0..n)
        .map(|_| {
            let o = run_hook(args, home, StdinMode::Bytes(hook_json("Stop", "")), &[]);
            o.assert_silent_zero("측정");
            o.took.as_secs_f64() * 1000.0
        })
        .collect()
}

#[test]
#[ignore]
fn measure_pipe_judgment() {
    let n: usize = std::env::var("PCDECK_MEASURE_N").ok().and_then(|v| v.parse().ok()).unwrap_or(100);
    println!("exe = {} ({} bytes)", exe().display(), std::fs::metadata(exe()).map(|m| m.len()).unwrap_or(0));
    // 바닥: 인자 없음(입력만 읽고 끝 — 홈·파이프·토큰 경로 안 탐)
    println!("[floor: no args]        {}", stats(time_hook(None, n, &[])));
    // 서버 없음: 홈은 있는데 run/hook.pipe 없음
    let none = fresh("m-none");
    println!("[server none]           {}", stats(time_hook(Some(&none), n, &["--event", "Stop"])));
    // 이름 남음
    let (stale, r, _c) = live("m-stale", |_| {});
    r.stop();
    println!("[stale name]            {}", stats(time_hook(Some(&stale), n, &["--event", "Stop"])));
    // 정상 전송
    let (ok, r, c) = live("m-ok", |_| {});
    let v = (0..n)
        .map(|_| {
            let o = run_hook(&["--event", "Stop"], Some(&ok), StdinMode::Bytes(hook_json("Stop", "")), &[]);
            o.assert_silent_zero("정상 측정");
            std::thread::sleep(Duration::from_millis(25)); // 초당 50 제한 아래로
            o.took.as_secs_f64() * 1000.0
        })
        .collect();
    println!("[delivered]             {}", stats(v));
    let got = c.settle(n, Duration::from_secs(5));
    let accepted = got.iter().filter(|g| matches!(g, Got::Accepted(_))).count();
    r.stop();
    println!("  accepted {accepted}/{n}");
    // 바쁨(인스턴스 1개 붙잡음)
    let (busy, r, _c) = live("m-busy", |cfg| {
        cfg.instances = 1;
        cfg.read_deadline_ms = 600_000;
    });
    let hold = client::connect(r.pipe_name()).unwrap();
    println!("[busy]                  {}", stats(time_hook(Some(&busy), n.min(50), &["--event", "Stop"])));
    drop(hold);
    r.stop();
    // 프로세스 밖 비용을 뺀 API 만의 실패 시간
    let stale_name = receiver::new_pipe_name().unwrap();
    let v: Vec<f64> = (0..n)
        .map(|_| {
            let t = Instant::now();
            let _ = client::connect(&stale_name);
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    println!("[api: connect not found] {}", stats(v));
    let (_h, r, _c) = live("m-busy-api", |cfg| {
        cfg.instances = 1;
        cfg.read_deadline_ms = 600_000;
    });
    let hold = client::connect(r.pipe_name()).unwrap();
    let v: Vec<f64> = (0..20)
        .map(|_| {
            let t = Instant::now();
            let _ = client::connect(r.pipe_name());
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    println!("[api: connect busy]      {}", stats(v));
    drop(hold);
    r.stop();
}
