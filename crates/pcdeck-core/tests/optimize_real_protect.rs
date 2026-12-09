//! AC-55 ①② + §8.4 "작업 연결 보호" 반증 — **실제 프로세스 더미 + 실제 Windows(`WinOs`) + 운영 판정자(`ProtectJudge`)**
//! (R2c-T4). 수동 실행(마이크 캡처 스트림을 잠깐 연다):
//! `cargo test -p pcdeck-core --test optimize_real_protect -- --ignored --nocapture --test-threads=1 ac55_`.
//!
//! 더미 = 이 시험 실행 파일의 사본(`r2c_dummy_entry` 하나만 돎, 창 없음, 표준 입력이 닫히거나 150초가 지나면 스스로 끝남):
//! - §3.3.1 ⓐ 표의 **모든 이름**(코드 상수 `table::all_work_link_names` — 문서와는 `doc_contract` 시험이 묶는다)
//! - 이름 모를 "가짜 녹화 앱"(`r2c-recorder.exe`, 기본 마이크 캡처 스트림을 연다 — 데이터는 읽지 않음)
//! - 이름 모를 "소리 내는" 더미(`r2c-player.exe`, 기본 재생 장치에 **무음** 스트림을 시작 — 세션은 "재생 중")
//! - `tool-host-a → claude.exe → node.exe`, `tool-host-b → CLAUDE.EXE → mcp-worker`, `fake-ide → pwsh.exe`(부모·자식)
//! - 비보호 대조군 `r2cplain-*`(① 대상이 돼야 함) + 반증용 비보호 더미 3개(아래)
//! - 앞 창 시도: `modes_real` 의 시험 창 프로그램(창 있음)을 고아로 띄워 그 창이 맨 앞이면 "앞 창 제외" 를 본다(못 올리면 미확인)
//!
//! **사용자의 프로그램을 건드리지 않는 장치**: 엔진 판정자 [`OnlyMine`] = 운영 `ProtectJudge` 그대로 + "이 시험이 띄운 더미가
//! 아니면 보호". 그래서 ① 의 대상·② 의 닫기는 더미 안에서만 생기고, 더미에 대한 보호 판정은 운영 판정 그대로다. 추가로
//! ① 실행 전 미리보기 대상이 전부 이 시험의 비보호 더미인지, ② 실행 전 닫을 줄이 전부 이 시험의 비보호 더미인지 확인하고
//! 아니면 실행하지 않고 실패한다. ② DB 직접 삽입에서는 이 PC 에서 진짜로 돌고 있는 보호 이름을 뺀다.
//!
//! 반증(실행 쪽 판정 — 실행 기록이 커밋되고 첫 행에 시작 표시가 찍힌 **뒤**, OS 호출 **전**에 끼어든다):
//! - **트리 변경**: 계획 때 비보호였던 `r2cplain-late` 가 그 순간 `node.exe` 자식을 띄운다 → 부모 보호 → `PROTECTED_TARGET`.
//! - **대상 사라짐**(PID 재사용과 같은 경로 — 번호+생성 시각 대조): `r2cplain-gone` 이 그 순간 끝난다 → 줄이지 않음.
//! - **증서 돌려쓰기**: `r2cplain-swap` 을 판정할 때 다른 더미(`r2cplain-one`)의 운영 증서를 돌려준다 → 거부.

mod common;

use pcdeck_core::db::Database;
use pcdeck_core::modes::clearance::Clearance;
use pcdeck_core::modes::judge::{JudgeInput, JudgeOutcome, JudgeSnapshot, ProtectJudge, TargetJudge};
use pcdeck_core::modes::os::{ModeOs, ProcInfo};
use pcdeck_core::modes::store::ItemInput;
use pcdeck_core::modes::types::*;
use pcdeck_core::modes::win::WinOs;
use pcdeck_core::modes::{Engine, Requester};
use pcdeck_core::protect::{ProtectAction, ProtectionSummary, table};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

const MODE_ENV: &str = "PCDECK_R2C_DUMMY";
const PLAN_ENV: &str = "PCDECK_R2C_PLAN";
const WS_ENV: &str = "PCDECK_R2C_WS_MIB";
const READY: &str = "PCDECK_R2C ready";
const LIFE: Duration = Duration::from_secs(150);
const WS_MIB: usize = 8;
const MIB: f64 = 1024.0 * 1024.0;

fn dummy_args() -> [&'static str; 5] {
    ["r2c_dummy_entry", "--exact", "--ignored", "--nocapture", "--test-threads=1"]
}

// ───────────────────────── 더미 쪽 ─────────────────────────

/// 계획: 갈래 `#`, 사슬 `;`, 항목 `경로|모드`. `ext` 모드 = 그 경로를 `modes_real` 시험 창 인자로 띄운다(창 있는 고아).
fn spawn_from_plan(plan: &str) -> Vec<u32> {
    let mut pids = Vec::new();
    for branch in plan.split('#').filter(|b| !b.is_empty()) {
        let (head, rest) = branch.split_once(';').unwrap_or((branch, ""));
        let (path, mode) = head.split_once('|').expect("항목 형식");
        let mut cmd = Command::new(path);
        if mode == "ext" {
            cmd.args("fixture_entry --exact --ignored --test-threads=1 -q".split(' '));
            cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        } else {
            cmd.args(dummy_args()).env(MODE_ENV, mode).env(PLAN_ENV, rest);
            cmd.stdin(Stdio::inherit()).stdout(Stdio::inherit()).stderr(Stdio::null());
        }
        match cmd.spawn() {
            Ok(c) => pids.push(c.id()),
            Err(e) => println!("PCDECK_R2C spawn_failed {e}"),
        }
    }
    pids
}

struct StreamHold(windows::Win32::Media::Audio::IAudioClient);

impl Drop for StreamHold {
    fn drop(&mut self) {
        // SAFETY: 유효한 오디오 클라이언트.
        let _ = unsafe { self.0.Stop() };
    }
}

/// 기본 캡처(마이크) 또는 재생 장치에 공유 모드 스트림을 열고 시작한다. 재생은 버퍼 전체를 **무음**으로 채운다.
fn open_stream(render: bool) -> (String, Option<StreamHold>) {
    use windows::Win32::Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator,
        eCapture, eConsole, eRender,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
    let hex = |e: windows::core::Error| format!("0x{:08X}", e.code().0 as u32);
    // SAFETY: 표준 WASAPI 공유 모드 열기. 캡처 데이터는 읽지 않고, 재생은 무음만 쓴다.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let en: IMMDeviceEnumerator = match CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) {
            Ok(e) => e,
            Err(e) => return (format!("enum_failed:{}", hex(e)), None),
        };
        let dev = match en.GetDefaultAudioEndpoint(if render { eRender } else { eCapture }, eConsole) {
            Ok(d) => d,
            Err(e) => return (format!("no_device:{}", hex(e)), None),
        };
        let client: IAudioClient = match dev.Activate(CLSCTX_ALL, None) {
            Ok(c) => c,
            Err(e) => return (format!("activate_failed:{}", hex(e)), None),
        };
        let fmt = match client.GetMixFormat() {
            Ok(f) => f,
            Err(e) => return (format!("mixformat_failed:{}", hex(e)), None),
        };
        let init = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 10_000_000, 0, fmt, None);
        CoTaskMemFree(Some(fmt as *const _));
        if let Err(e) = init {
            return (format!("init_failed:{}", hex(e)), None);
        }
        if render {
            let frames = match client.GetBufferSize() {
                Ok(n) => n,
                Err(e) => return (format!("buffer_failed:{}", hex(e)), None),
            };
            let rc: IAudioRenderClient = match client.GetService() {
                Ok(r) => r,
                Err(e) => return (format!("render_client_failed:{}", hex(e)), None),
            };
            if let Err(e) = rc.GetBuffer(frames) {
                return (format!("getbuffer_failed:{}", hex(e)), None);
            }
            if let Err(e) = rc.ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) {
                return (format!("releasebuffer_failed:{}", hex(e)), None);
            }
        }
        if let Err(e) = client.Start() {
            return (format!("start_failed:{}", hex(e)), None);
        }
        (if render { "playing_silence" } else { "capturing" }.into(), Some(StreamHold(client)))
    }
}

/// 더미 진입점 — 이 시험 실행 파일의 사본이 이 시험 하나만 돈다. 환경 변수가 없으면 아무것도 안 한다.
#[test]
#[ignore = "R2c 보호 시험이 띄우는 더미 프로세스 전용"]
fn r2c_dummy_entry() {
    let Ok(mode) = std::env::var(MODE_ENV) else { return };
    let plan = std::env::var(PLAN_ENV).unwrap_or_default();
    if mode == "launch" {
        spawn_from_plan(&plan);
        return; // 바로 끝나 자식들을 고아로 남긴다
    }
    let exe = std::env::current_exe().unwrap();
    // 작업 집합 자리 채우기(페이지를 실제로 만진다) — 줄었는지 재기 쉽게
    let mib = std::env::var(WS_ENV).ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(0).min(64);
    let mut ws = vec![0u8; mib << 20];
    for i in (0..ws.len()).step_by(4096) {
        ws[i] = 1;
    }
    std::hint::black_box(&ws);
    // late: 시작 때는 자식을 띄우지 않고 `<exe>.go` 를 보면 그때 띄운다(트리 변경 반증)
    let children = if mode == "late" { Vec::new() } else { spawn_from_plan(&plan) };
    let (status, hold) = match mode.as_str() {
        "capture" => open_stream(false),
        "play" => open_stream(true),
        _ => ("idle".to_owned(), None),
    };
    let me = exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    println!("\n{READY} pid={} name={me} children={children:?} status={status}", std::process::id());
    let _ = std::io::stdout().flush();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = [0u8; 64];
        let mut stdin = std::io::stdin();
        while let Ok(n) = stdin.read(&mut buf) {
            if n == 0 {
                break;
            }
        }
        let _ = tx.send(());
    });
    let start = Instant::now();
    let (go, stop) = (exe.with_extension("go"), exe.with_extension("stop"));
    let mut spawned_late = false;
    while start.elapsed() < LIFE {
        if rx.recv_timeout(Duration::from_millis(50)).is_ok() || stop.exists() {
            break;
        }
        if mode == "late" && !spawned_late && go.exists() {
            spawned_late = true;
            let kids = spawn_from_plan(&plan);
            println!("\nPCDECK_R2C late pid={} children={kids:?}", std::process::id());
            let _ = std::io::stdout().flush();
        }
    }
    std::hint::black_box(&ws);
    drop(hold);
}

// ───────────────────────── 시험 쪽 ─────────────────────────

#[derive(Clone, Debug)]
struct Ready {
    pid: u32,
    name: String,
    status: String,
}

struct DummySet {
    stdin: Option<ChildStdin>,
    ready: Vec<Ready>,
    dir: PathBuf,
    lines: Arc<Mutex<Vec<String>>>,
}

impl DummySet {
    fn by_name(&self, name: &str) -> &Ready {
        self.ready.iter().find(|r| r.name == name).unwrap_or_else(|| panic!("더미 {name} 없음"))
    }

    fn exe_of(&self, name: &str) -> PathBuf {
        for e in std::fs::read_dir(&self.dir).unwrap().flatten() {
            let p = e.path().join(name);
            if p.is_file() {
                return p;
            }
        }
        panic!("{name} 사본 없음")
    }

    fn shutdown(&mut self) {
        drop(self.stdin.take());
    }
}

impl Drop for DummySet {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn place(dir: &Path, idx: usize, name: &str, src: &Path) -> PathBuf {
    let sub = dir.join(format!("{idx:02}"));
    std::fs::create_dir_all(&sub).unwrap();
    let dst = sub.join(name);
    if std::fs::hard_link(src, &dst).is_err() {
        std::fs::copy(src, &dst).unwrap();
    }
    dst
}

/// (이름, 모드) 사슬 갈래들을 실행기 하나로 고아로 띄운다. `ext` 항목은 준비 줄을 내지 않는다.
fn launch(branches: &[Vec<(&str, &str)>], fixture_src: Option<&Path>) -> DummySet {
    let dir = common::fresh_dir("r2c-ac55-dummies");
    let me = std::env::current_exe().unwrap();
    let (mut idx, mut plan, mut expected) = (0, String::new(), 0);
    for b in branches {
        let mut chain = Vec::new();
        // late 의 사슬 나머지는 `.go` 뒤에야 뜬다 — 처음 준비 수에 넣지 않는다
        let mut after_late = false;
        for (name, mode) in b {
            let src = if *mode == "ext" { fixture_src.expect("시험 창 원본") } else { me.as_path() };
            let p = place(&dir, idx, name, src);
            idx += 1;
            chain.push(format!("{}|{mode}", p.display()));
            if *mode != "ext" && !after_late {
                expected += 1;
            }
            after_late |= *mode == "late";
        }
        plan.push_str(&chain.join(";"));
        plan.push('#');
    }
    let launcher = place(&dir, idx, "r2c-launcher.exe", &me);
    let mut child: Child = Command::new(&launcher)
        .args(dummy_args())
        .env(MODE_ENV, "launch")
        .env(PLAN_ENV, &plan)
        .env(WS_ENV, WS_MIB.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("실행기");
    let stdin = child.stdin.take();
    let stdout = child.stdout.take().unwrap();
    let lines = Arc::new(Mutex::new(Vec::new()));
    let (tx, rx) = mpsc::channel();
    let keep = lines.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            keep.lock().unwrap().push(line.clone());
            let _ = tx.send(line);
        }
    });
    let mut set = DummySet { stdin, ready: Vec::new(), dir, lines };
    let deadline = Instant::now() + Duration::from_secs(60);
    while set.ready.len() < expected {
        let left = deadline.saturating_duration_since(Instant::now());
        let line = rx.recv_timeout(left).unwrap_or_else(|_| panic!("더미 준비 시간 초과 {}/{expected}", set.ready.len()));
        if let Some(rest) = line.find(READY).map(|i| &line[i + READY.len()..]) {
            let f = |k: &str| rest.split_whitespace().find_map(|w| w.strip_prefix(k).map(str::to_owned));
            set.ready.push(Ready { pid: f("pid=").unwrap().parse().unwrap(), name: f("name=").unwrap(), status: f("status=").unwrap_or_default() });
        }
    }
    let _ = child.wait();
    set
}

/// 실행 쪽 판정에 끼어드는 반증 장치.
struct Inject {
    db: PathBuf,
    fired: AtomicBool,
    late_go: PathBuf,
    late_pid: u32,
    gone_stop: PathBuf,
    gone_pid: u32,
    swap_pid: u32,
    swap_with: ProcInfo,
    log: Mutex<Vec<String>>,
}

impl Inject {
    /// 실행 기록이 커밋되고 첫 행에 시작 표시가 찍힌 뒤인가(= 실행 쪽 판정).
    fn in_execution(&self) -> bool {
        Connection::open(&self.db)
            .and_then(|c| {
                c.query_row(
                    "SELECT count(*) FROM mode_run_actions WHERE action_type='trim_working_set' AND status='pending' AND executed_at_ms IS NOT NULL",
                    [],
                    |r| r.get::<_, i64>(0),
                )
            })
            .is_ok_and(|n| n > 0)
    }

    fn fire_once(&self, os: &WinOs) {
        if self.fired.swap(true, Ordering::SeqCst) {
            return;
        }
        std::fs::write(&self.late_go, b"go").unwrap();
        std::fs::write(&self.gone_stop, b"stop").unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let procs = os.processes().unwrap();
            let late_child = procs.iter().find(|p| p.ppid == self.late_pid && p.exe_name.eq_ignore_ascii_case("node.exe")).map(|p| p.pid);
            let gone_alive = procs.iter().any(|p| p.pid == self.gone_pid);
            if late_child.is_some() && !gone_alive {
                self.log.lock().unwrap().push(format!("실행 직전 끼어듦: late 의 자식 node.exe pid={late_child:?}, gone 끝남"));
                return;
            }
            assert!(Instant::now() < deadline, "반증 준비 실패: late 자식 {late_child:?}, gone 살아 있음 {gone_alive}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// 운영 `ProtectJudge` + "이 시험의 더미가 아니면 보호" + 실행 쪽 반증 주입.
struct OnlyMine {
    mine: Arc<Mutex<BTreeSet<u32>>>,
    inject: Option<Arc<Inject>>,
}

struct MineSnap {
    inner: Box<dyn JudgeSnapshot>,
    mine: BTreeSet<u32>,
    inject: Option<Arc<Inject>>,
}

impl JudgeSnapshot for MineSnap {
    fn judge(&self, t: &ProcInfo, a: ProtectAction) -> JudgeOutcome {
        if !self.mine.contains(&t.pid) {
            return JudgeOutcome::Protected("test_not_mine");
        }
        self.inner.judge(t, a)
    }
    fn clear(&self, t: &ProcInfo, a: ProtectAction) -> Result<Clearance, &'static str> {
        if !self.mine.contains(&t.pid) {
            return Err("test_not_mine");
        }
        if let Some(i) = &self.inject
            && t.pid == i.swap_pid
        {
            // 증서 돌려쓰기: 다른 더미의 운영 증서를 이 대상에 내민다
            i.log.lock().unwrap().push(format!("증서 돌려쓰기: 대상 {} 에 {} 의 증서", t.pid, i.swap_with.pid));
            return self.inner.clear(&i.swap_with, a);
        }
        self.inner.clear(t, a)
    }
    fn summary(&self) -> Option<ProtectionSummary> {
        self.inner.summary()
    }
}

impl TargetJudge for OnlyMine {
    fn snapshot(&self, input: &JudgeInput) -> Box<dyn JudgeSnapshot> {
        if let Some(i) = &self.inject
            && i.in_execution()
        {
            i.fire_once(&WinOs::new());
        }
        Box::new(MineSnap { inner: ProtectJudge.snapshot(input), mine: self.mine.lock().unwrap().clone(), inject: self.inject.clone() })
    }
    fn name_protected(&self, n: &str, input: &JudgeInput) -> Option<&'static str> {
        ProtectJudge.name_protected(n, input)
    }
}

fn close_item(exe: &str) -> ItemInput {
    ItemInput {
        item_type: ItemType::CloseApp,
        exe_name: exe.into(),
        display_name: None,
        exe_path: None,
        custom_args: None,
        restore_policy: RestorePolicy::None,
        close_timeout_ms: 2000,
        enabled: true,
    }
}

fn ws_of(os: &WinOs, procs: &[ProcInfo], pid: u32) -> Option<i64> {
    let c = procs.iter().find(|p| p.pid == pid)?.created?;
    os.working_set(pid, c).ok()
}

/// AC-55 ①②(실제 프로세스·운영 판정자) + §8.4 작업 연결 보호 반증(트리 변경·대상 사라짐·증서 돌려쓰기).
#[test]
#[ignore = "실제 더미 30여 개 + 마이크 캡처·무음 재생 스트림 — 수동 실행"]
fn ac55_real_dummies_trim_and_close_never_touch_protected() {
    let names: Vec<&str> = table::all_work_link_names().map(|(_, n)| n).collect();
    let protected_unique = ["r2c-recorder.exe", "tool-host-a.exe", "tool-host-b.exe", "mcp-worker.exe", "fake-ide.exe"];
    let plain = ["r2cplain-one.exe", "r2cplain-two.exe", "r2cplain-parent.exe", "r2cplain-kid.exe"];
    let mut branches: Vec<Vec<(&str, &str)>> = names.iter().map(|n| vec![(*n, "idle")]).collect();
    branches.push(vec![("r2c-recorder.exe", "capture")]);
    branches.push(vec![("r2c-player.exe", "play")]);
    branches.push(vec![("tool-host-a.exe", "idle"), ("claude.exe", "idle"), ("node.exe", "idle")]);
    branches.push(vec![("tool-host-b.exe", "idle"), ("CLAUDE.EXE", "idle"), ("mcp-worker.exe", "idle")]);
    branches.push(vec![("fake-ide.exe", "idle"), ("pwsh.exe", "idle")]);
    branches.push(vec![("r2cplain-one.exe", "idle")]);
    branches.push(vec![("r2cplain-two.exe", "idle")]);
    branches.push(vec![("r2cplain-parent.exe", "idle"), ("r2cplain-kid.exe", "idle")]);
    branches.push(vec![("r2cplain-late.exe", "late"), ("node.exe", "idle")]);
    branches.push(vec![("r2cplain-gone.exe", "idle")]);
    branches.push(vec![("r2cplain-swap.exe", "idle")]);
    // 앞 창 시도: modes_real 시험 창 프로그램(같은 deps 폴더) — 창을 띄운다
    let deps = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let fixture_src = std::fs::read_dir(&deps)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy().to_lowercase();
            n.starts_with("modes_real-") && n.ends_with(".exe")
        })
        .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok());
    let fg_name = format!("pcdeck-fixture-obey-r2cfg{}.exe", std::process::id());
    if fixture_src.is_some() {
        branches.push(vec![(fg_name.as_str(), "ext")]);
    }

    let os = WinOs::new();
    let before_all: BTreeSet<String> = os.processes().unwrap().into_iter().map(|p| p.exe_name.to_lowercase()).collect();
    let mut set = launch(&branches, fixture_src.as_deref());
    println!("[AC-55] 더미 {}개 준비", set.ready.len());
    let rec = set.by_name("r2c-recorder.exe").clone();
    let player = set.by_name("r2c-player.exe").clone();
    println!("[AC-55] 녹음 더미 {} · 재생 더미 {}", rec.status, player.status);

    // 시험 창(앞 창 후보)이 뜰 때까지 + 그 번호
    let mut fg_pid = None;
    if fixture_src.is_some() {
        let deadline = Instant::now() + Duration::from_secs(15);
        while fg_pid.is_none() && Instant::now() < deadline {
            fg_pid = os.processes().unwrap().into_iter().find(|p| p.exe_name.eq_ignore_ascii_case(&fg_name)).map(|p| p.pid);
            std::thread::sleep(Duration::from_millis(200));
        }
        std::thread::sleep(Duration::from_millis(1500)); // 창이 뜰 시간
    }
    let front = os.front_window_pids().unwrap_or_default();
    let fg_is_front = fg_pid.is_some_and(|p| front.iter().find(|x| **x != os.self_pid()) == Some(&p));
    println!("[AC-55] 시험 창 pid={fg_pid:?} · 맨 앞 창이 시험 창인가 {fg_is_front} (맨 앞 창 프로세스 순서 처음 3개 중 시험 창 위치 {:?})", fg_pid.and_then(|p| front.iter().position(|x| *x == p)));

    let mut mine: BTreeSet<u32> = set.ready.iter().map(|r| r.pid).collect();
    if let Some(p) = fg_pid {
        mine.insert(p);
    }
    let mine = Arc::new(Mutex::new(mine));
    let procs0 = os.processes().unwrap();
    let pid_of = |n: &str| set.by_name(n).pid;
    let info_of = |pid: u32| procs0.iter().find(|p| p.pid == pid).cloned().unwrap();

    let home = common::test_home("r2c-ac55-real");
    let db_path = home.db_path();
    let inject = Arc::new(Inject {
        db: db_path.clone(),
        fired: AtomicBool::new(false),
        late_go: set.exe_of("r2cplain-late.exe").with_extension("go"),
        late_pid: pid_of("r2cplain-late.exe"),
        gone_stop: set.exe_of("r2cplain-gone.exe").with_extension("stop"),
        gone_pid: pid_of("r2cplain-gone.exe"),
        swap_pid: pid_of("r2cplain-swap.exe"),
        swap_with: info_of(pid_of("r2cplain-one.exe")),
        log: Mutex::new(Vec::new()),
    });
    let judge = OnlyMine { mine: mine.clone(), inject: Some(inject.clone()) };
    let db = Database::open(&home, "0.2.0-test", pcdeck_core::now_ms()).unwrap();
    let e = Engine::new(db, Arc::new(WinOs::new()), Arc::new(judge)).with_optimize_settle(Duration::from_secs(1));

    // ───── ① 미리보기 ─────
    let p = e.optimize_preview_trim().unwrap();
    let tnames: BTreeMap<u32, String> = p.plan.targets.iter().map(|t| (t.pid, t.exe_name.clone())).collect();
    println!("[AC-55 ①] 미리보기 대상 {:?} · 제외 {:?} · 경고 {} · 앞 창 판정 불가 {}", tnames.values().collect::<Vec<_>>(), p.plan.excluded, p.meeting_warning, p.plan.foreground_unknown);
    let mine_now = mine.lock().unwrap().clone();
    assert!(tnames.keys().all(|k| mine_now.contains(k)), "이중 확인: ① 대상은 이 시험의 더미뿐 — 아니면 실행하지 않는다");
    let protected_pids: Vec<u32> = set
        .ready
        .iter()
        .filter(|r| !r.name.to_lowercase().starts_with("r2cplain-") && r.name != "r2c-player.exe")
        .map(|r| r.pid)
        .collect();
    let leaked: Vec<&String> = protected_pids.iter().filter_map(|p| tnames.get(p)).collect();
    assert!(leaked.is_empty(), "보호 더미(이름·행동·자식·부모)가 ① 대상에 있다: {leaked:?}");
    let expect_plain: BTreeSet<&str> = plain.iter().copied().chain(["r2cplain-late.exe", "r2cplain-gone.exe", "r2cplain-swap.exe"]).collect();
    let got_plain: BTreeSet<&str> = tnames.values().map(|s| s.as_str()).filter(|n| n.starts_with("r2cplain-")).collect();
    assert_eq!(got_plain, expect_plain, "대조군: 비보호 더미는 전부 ① 대상");
    if player.status == "playing_silence" {
        assert!(!tnames.contains_key(&player.pid), "소리 내는 더미는 ① 대상 아님");
        assert!(p.plan.excluded.playback >= 1, "제외 이유 '소리' 로 셈: {:?}", p.plan.excluded);
    }
    if rec.status == "capturing" {
        assert!(p.meeting_warning, "가짜 녹화 앱이 떠 있는 동안 ① 에 F-18.10 경고");
    }
    match fg_pid {
        Some(fp) if fg_is_front => {
            assert!(!tnames.contains_key(&fp), "앞 창 더미는 ① 대상 아님");
            println!("[AC-55 ①] 앞 창 더미 제외 확인 (foreground={})", p.plan.excluded.foreground);
        }
        Some(fp) => println!("[AC-55 ①] 앞 창 더미 미확인 — 시험 창을 맨 앞에 올리지 못함(대상 여부 {})", tnames.contains_key(&fp)),
        None => println!("[AC-55 ①] 앞 창 더미 미확인 — 시험 창 원본 없음"),
    }
    let snap_all = |os: &WinOs| -> BTreeMap<u32, Option<i64>> {
        let procs = os.processes().unwrap();
        mine_now.iter().map(|p| (*p, ws_of(os, &procs, *p))).collect()
    };
    let ws_before = snap_all(&os);

    // 경고가 있으면 확인 없이는 실행되지 않는다
    if p.meeting_warning {
        let refused = e.optimize_apply_trim(&Requester::user(), p.token.as_deref(), false);
        println!("[AC-55 ①] 경고 상태에서 확인 없이 실행 → {:?}", refused.as_ref().map(|a| a.outcome.run_id));
        assert!(refused.is_err(), "추가 확인 없이는 실행되지 않음");
        assert_eq!(
            Connection::open(&db_path).unwrap().query_row("SELECT count(*) FROM mode_runs", [], |r| r.get::<_, i64>(0)).unwrap(),
            0
        );
    }
    let p = e.optimize_preview_trim().unwrap();
    let mine_now2 = mine.lock().unwrap().clone();
    assert!(p.plan.targets.iter().all(|t| mine_now2.contains(&t.pid)), "이중 확인(두 번째 미리보기)");
    let out = e.optimize_apply_trim(&Requester::user(), p.token.as_deref(), true).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let ws_after = snap_all(&os);
    let c = Connection::open(&db_path).unwrap();
    let rows: Vec<(String, String, Option<String>)> = c
        .prepare("SELECT target, status, reason FROM mode_run_actions WHERE run_id=?1 ORDER BY seq")
        .unwrap()
        .query_map([out.outcome.run_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    println!("[AC-55 ①] 실행 run={} state={} 행 {rows:?}", out.outcome.run_id, out.outcome.state.as_str());
    println!("[AC-55 ①] 반증 기록 {:?}", inject.log.lock().unwrap());
    let row = |n: &str| rows.iter().find(|r| r.0.eq_ignore_ascii_case(n)).cloned().unwrap_or_else(|| panic!("{n} 행 없음"));
    assert_eq!(out.outcome.state.as_str(), "completed");
    for n in plain {
        assert_eq!(row(n).1, "done", "{n} 줄임");
    }
    assert_eq!(row("r2cplain-late.exe"), ("r2cplain-late.exe".into(), "refused".into(), Some("PROTECTED_TARGET".into())), "트리 변경 반증: 실행 직전 보호 자식이 생기면 거부");
    let gone = row("r2cplain-gone.exe");
    assert_ne!(gone.1, "done", "대상 사라짐 반증: 줄이지 않음 {gone:?}");
    let swap = row("r2cplain-swap.exe");
    assert_eq!((swap.1.as_str(), swap.2.as_deref()), ("refused", Some("PROTECTED_TARGET")), "증서 돌려쓰기 반증: 거부");
    assert!(rows.iter().all(|r| r.0.to_lowercase().starts_with("r2cplain-") || fg_pid.is_some_and(|_| r.0.eq_ignore_ascii_case(&fg_name))), "실행 행은 비보호 더미뿐: {rows:?}");
    // 작업 집합: 보호 더미는 줄지 않음, 줄인 더미는 줄었음
    let mb = |v: Option<i64>| v.map(|b| (b as f64 / MIB * 10.0).round() / 10.0);
    let mut not_reduced = 0;
    let mut table_rows = Vec::new();
    for r in &set.ready {
        let (b, a) = (ws_before.get(&r.pid).copied().flatten(), ws_after.get(&r.pid).copied().flatten());
        table_rows.push(format!("{}:{}→{} MiB", r.name, mb(b).unwrap_or(-1.0), mb(a).unwrap_or(-1.0)));
        if protected_pids.contains(&r.pid) || r.pid == player.pid {
            let (b, a) = (b.unwrap(), a.unwrap_or_else(|| panic!("{} 가 살아 있어야 함", r.name)));
            assert!(a * 2 > b, "보호·소리 더미 {} 의 작업 집합이 줄었다: {b} → {a}", r.name);
            not_reduced += 1;
        }
    }
    for n in plain {
        let pid = pid_of(n);
        let (b, a) = (ws_before[&pid].unwrap(), ws_after[&pid].unwrap());
        assert!(a * 2 < b, "{n} 은 줄었어야 함: {b} → {a}");
    }
    println!("[AC-55 ①] 작업 집합 전→후 {table_rows:?}");
    println!("[AC-55 ①] 보호·소리 더미 {not_reduced}개 작업 집합 그대로");

    // ───── ② 저장 거부 ─────
    let mut save = Vec::new();
    for n in names.iter().copied().chain(protected_unique) {
        let r = e.optimize_heavy_save(vec![close_item(n)]);
        save.push((n.to_owned(), r.is_err()));
    }
    let accepted: Vec<&String> = save.iter().filter(|(_, refused)| !refused).map(|(n, _)| n).collect();
    println!("[AC-55 ②] 목록 저장 시도 {}개 → 받아들인 것 {accepted:?}", save.len());
    assert!(accepted.is_empty(), "보호 이름·행동·관계 더미는 ② 목록에 저장되지 않음");

    // ───── ② DB 직접 삽입 → 미리보기 → 실행 ─────
    let preset_id = e.optimize_heavy_save(vec![close_item("r2cplain-one.exe"), close_item("r2cplain-two.exe")]).unwrap();
    let real_running: BTreeSet<String> = names.iter().map(|n| n.to_lowercase()).filter(|n| before_all.contains(n)).collect();
    let inject_names: Vec<String> = names
        .iter()
        .map(|n| n.to_string())
        .chain(protected_unique.iter().map(|s| s.to_string()))
        .chain(["r2c-player.exe".to_owned()])
        .filter(|n| !real_running.contains(&n.to_lowercase()))
        .collect();
    println!("[AC-55 ②] DB 직접 삽입 {}개 (이 PC 에서 진짜로 도는 보호 이름 {}개 제외: {real_running:?})", inject_names.len(), real_running.len());
    for (i, n) in inject_names.iter().enumerate() {
        c.execute(
            "INSERT INTO mode_preset_items (preset_id, seq, item_type, exe_name, restore_policy, close_timeout_ms) VALUES (?1, ?2, 'close_app', ?3, 'none', 2000)",
            rusqlite::params![preset_id, 100 + i as i64, n],
        )
        .unwrap();
    }
    let cp = e.optimize_preview_close().unwrap();
    let will: Vec<&str> = cp.lines.iter().filter(|l| l.will_close).map(|l| l.exe_name.as_str()).collect();
    println!("[AC-55 ②] 미리보기 닫을 줄 {will:?}");
    assert!(will.iter().all(|n| n.starts_with("r2cplain-") || n.eq_ignore_ascii_case("r2c-player.exe")), "이중 확인: ② 실행 대상은 이 시험의 비보호 더미뿐");
    let prot_lines: Vec<(&str, Option<&str>)> =
        cp.lines.iter().filter(|l| !l.will_close).map(|l| (l.exe_name.as_str(), l.reason)).collect();
    assert!(
        prot_lines.iter().all(|(n, r)| *r == Some("PROTECTED_TARGET") || !inject_names.iter().any(|x| x == n)),
        "미리보기: 보호 행은 PROTECTED_TARGET {prot_lines:?}"
    );
    let ap = e.optimize_apply_close(&Requester::user(), cp.token.as_deref()).unwrap();
    let rows2: Vec<(String, String, Option<String>)> = c
        .prepare("SELECT target, status, reason FROM mode_run_actions WHERE run_id=?1 ORDER BY seq")
        .unwrap()
        .query_map([ap.outcome.run_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    println!("[AC-55 ②] 실행 run={} state={} 행 {rows2:?}", ap.outcome.run_id, ap.outcome.state.as_str());
    for n in inject_names.iter().filter(|n| !n.eq_ignore_ascii_case("r2c-player.exe")) {
        let r = rows2.iter().find(|r| r.0.eq_ignore_ascii_case(n)).unwrap_or_else(|| panic!("{n} 행 없음"));
        assert_eq!((r.1.as_str(), r.2.as_deref()), ("refused", Some("PROTECTED_TARGET")), "{n}");
    }
    let pl = rows2.iter().find(|r| r.0.eq_ignore_ascii_case("r2c-player.exe")).unwrap();
    assert_ne!(pl.2.as_deref(), Some("PROTECTED_TARGET"), "소리 내는 중은 ① 에서만 제외 — ② 는 보호 사유가 아님(창이 없어 닫히지 않을 뿐): {pl:?}");
    assert!(rows2.iter().all(|r| r.1 != "done"), "창 없는 더미는 닫히지 않는다(no_window) — 강제 종료 없음: {rows2:?}");

    // 모든 더미 생존(gone 은 반증으로 스스로 끝남)
    let alive: BTreeSet<u32> = os.processes().unwrap().into_iter().map(|p| p.pid).collect();
    let dead: Vec<&str> = set
        .ready
        .iter()
        .filter(|r| r.name != "r2cplain-gone.exe" && !alive.contains(&r.pid))
        .map(|r| r.name.as_str())
        .collect();
    println!("[AC-55] 끝 — 죽은 더미 {dead:?} (반증으로 끝낸 r2cplain-gone 제외)");
    assert!(dead.is_empty(), "①·② 뒤 더미 전부 생존");
    {
        // 잠금은 한 번만 잡는다(같은 문장에서 두 번 잡으면 교착 — 첫 실행에서 실제로 걸림)
        let lines = set.lines.lock().unwrap();
        println!("[AC-55] 더미 출력 {} 줄 (late 자식 줄 포함: {})", lines.len(), lines.iter().any(|l| l.contains("PCDECK_R2C late")));
    }
    // 앞 창 시험 창은 정지 파일로 스스로 끝난다
    if fixture_src.is_some() {
        let _ = std::fs::write(set.exe_of(&fg_name).with_extension("stop"), b"stop");
    }
    set.shutdown();
}
