//! 보호 판정 시험 (R2-T1, 03 §3.3.1·AC-55·§8.4 보호 반증 행) — 반증 중심.
//!
//! 1. 문서 계약: 03 §3.3.1 표와 F-02.2 를 **읽어** 코드 상수와 글자 단위로 대조 (문서는 읽기만).
//! 2. 손으로 만든 트리: 모든 갈래·관계·PID 재사용·판정 실패(fail-closed)·사용자 목록.
//! 3. 실제 더미 프로세스: 이 시험 실행 파일을 `%TEMP%\pcdeck-core-tests\protect-…\` 아래에 이름만 바꿔
//!    하드 링크(실패 시 복사)하고 띄운다. 더미는 표준 입력이 닫히면 스스로 정상 종료한다 — 강제 종료
//!    호출은 없다. 시험은 **자기가 띄운 PID 만** 판정·대기한다. 더미가 모두 끝난 뒤 그 폴더는 가드가 지운다(R-018).
//!
//! 이 시험 프로세스는 Claude Code(claude.exe) 아래에서 돌 수 있다 — 그러면 시험이 직접 띄운 자식은 전부
//! "Claude Code 의 자식" 으로 보호된다(올바른 동작). 그래서 더미는 **중간 실행기(launcher)를 거쳐 고아로**
//! 띄운다: 실행기가 더미를 띄우고 바로 끝나면, 더미의 부모 번호는 끝난 프로세스를 가리켜 연결이 없다.

use pcdeck_core::protect::{
    self, BehaviorReport, CaptureOptions, FaultInjection, Judgement, NameCategory, ProcNode, ProcessIdentity, ProcessTree,
    ProtectAction, ProtectReason, ProtectionContext, Probe, Verdict, table,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[path = "common/test_dir.rs"]
mod test_dir;
#[path = "common/design_docs.rs"]
mod design_docs;

const ALL_ACTIONS: [ProtectAction; 4] =
    [ProtectAction::Close, ProtectAction::Throttle, ProtectAction::TrimWorkingSet, ProtectAction::RemoteRequest];

// ───────────────────────── 1. 문서 계약 ─────────────────────────

/// 공개 소스 트리(내부 설계 문서 폴더 없음)에서는 `None` — 시험이 건너뛴다(`common/design_docs.rs`).
fn doc() -> Option<String> {
    design_docs::read("docs/plan/03-features.md")
}

fn backticks(cell: &str) -> Vec<String> {
    cell.split('`').skip(1).step_by(2).map(str::to_owned).collect()
}

/// §3.3.1 표의 데이터 행 → 칸 목록.
fn table_331_rows(d: &str) -> Vec<Vec<String>> {
    let start = d.find("#### 3.3.1 작업 연결 보호 목록").expect("03 §3.3.1 없음");
    let end = start + d[start..].find("**브라우저 주의**").expect("§3.3.1 끝 표시 없음");
    d[start..end]
        .lines()
        .filter(|l| l.starts_with('|') && !l.starts_with("|---"))
        .skip(1)
        .map(|l| l.trim_matches('|').split('|').map(|c| c.trim().to_owned()).collect())
        .collect()
}

#[test]
fn doc_331_name_rows_match_constants() {
    let Some(d) = doc() else { return };
    let rows = table_331_rows(&d);
    let kinds: BTreeSet<&str> = rows.iter().map(|r| r[0].as_str()).collect();
    assert_eq!(
        kinds,
        BTreeSet::from(["ⓐ 이름", "ⓑ 행동", "관계", "판정 실패"]),
        "03 §3.3.1 에 새 갈래가 생겼다 — 판정 코드도 고쳐야 함"
    );
    let doc_names: Vec<(String, Vec<String>)> =
        rows.iter().filter(|r| r[0] == "ⓐ 이름").map(|r| (r[1].clone(), backticks(&r[2]))).collect();
    let code_names: Vec<(String, Vec<String>)> = table::WORK_LINK_NAMES
        .iter()
        .map(|(c, names)| (c.label().to_owned(), names.iter().map(|n| (*n).to_owned()).collect()))
        .collect();
    assert_eq!(doc_names, code_names, "03 §3.3.1 ⓐ 이름 행과 코드 상수가 다름");

    let doc_behavior: Vec<String> = rows.iter().filter(|r| r[0] == "ⓑ 행동").map(|r| r[1].clone()).collect();
    assert_eq!(doc_behavior, table::BEHAVIOR_ROWS, "03 §3.3.1 ⓑ 행과 판정 갈래가 다름");
}

#[test]
fn doc_f022_system_names_match_constants() {
    let Some(d) = doc() else { return };
    let line = d.lines().find(|l| l.starts_with("- **F-02.2**")).expect("F-02.2 줄 없음");
    let start = line.find("보호 목록(").expect("F-02.2 보호 목록 괄호") + "보호 목록(".len();
    let end = start + line[start..].find("보안 프로그램").expect("F-02.2 '보안 프로그램'");
    assert_eq!(backticks(&line[start..end]), table::SYSTEM_NAMES_F022, "F-02.2 시스템 이름과 상수가 다름");
    for item in ["보안 프로그램", "pcdeck 자신", "트리거 프로그램"] {
        assert!(line.contains(item), "F-02.2 에 '{item}' 이 없어짐 — 판정 갈래 확인 필요");
    }
}

#[test]
fn doc_setting_key_protected_extra_json_exists() {
    if let Some(d) = doc() {
        assert!(d.contains("| `protected_extra_json` `[v1.1-③]` | `[]` |"), "03 §4.6 설정 키·기본값이 바뀜");
    }
    assert_eq!(protect::user_list::parse("[]").unwrap(), Vec::<String>::new(), "기본값 [] 은 빈 목록");
}

// ───────────────────────── 2. 손으로 만든 트리 ─────────────────────────

fn node(pid: u32, ppid: u32, name: &str, created: u64) -> ProcNode {
    ProcNode { pid, ppid, exe_name: name.to_owned(), created: Some(created) }
}

fn ok_behavior() -> BehaviorReport {
    BehaviorReport {
        camera: Probe::Ok(BTreeSet::new()),
        audio_capture: Probe::Ok(BTreeSet::new()),
        audio_playback: Probe::Ok(BTreeSet::new()),
    }
}

fn ctx_of(nodes: Vec<ProcNode>) -> ProtectionContext {
    ProtectionContext { tree: Some(ProcessTree::from_nodes(nodes)), behavior: ok_behavior(), ..ProtectionContext::default() }
}

fn verdict(ctx: &ProtectionContext, pid: u32, action: ProtectAction) -> Result<(), ProtectReason> {
    let id = ctx.identity(pid).expect("스냅샷에 있어야 함");
    match protect::judge(&id, action, ctx) {
        Verdict::Cleared(t) => {
            assert_eq!(t.identity().pid, pid);
            assert_eq!(t.action(), action);
            Ok(())
        }
        Verdict::Protected(r) => Err(r),
    }
}

/// 흔한 바탕: explorer(1) 아래 사용자 앱들.
fn base() -> Vec<ProcNode> {
    vec![node(4, 0, "System", 1), node(1, 4, "explorer.exe", 10)]
}

#[test]
fn every_builtin_name_is_protected_for_every_action() {
    let mut nodes = base();
    let mut pid = 100;
    let mut expect = Vec::new();
    for (cat, name) in table::all_work_link_names() {
        nodes.push(node(pid, 1, name, 100 + u64::from(pid)));
        // 대소문자를 바꾼 같은 이름도
        nodes.push(node(pid + 1, 1, &name.to_uppercase(), 100 + u64::from(pid)));
        expect.push((pid, cat));
        expect.push((pid + 1, cat));
        pid += 2;
    }
    let ctx = ctx_of(nodes);
    for (pid, cat) in expect {
        for action in ALL_ACTIONS {
            let id = ctx.identity(pid).unwrap();
            match protect::explain(&id, action, &ctx) {
                Judgement::Protected(d) => {
                    assert_eq!(d.reason, ProtectReason::BuiltinName, "{} {action:?}", id.exe_name);
                    assert_eq!(d.category, Some(cat));
                    assert!(d.message().contains(cat.label()), "화면 문구에 범주가 보여야 함: {}", d.message());
                }
                Judgement::Cleared(_) => panic!("{} 이 {action:?} 에서 통과함", id.exe_name),
            }
        }
    }
}

#[test]
fn system_self_trigger_and_security_names() {
    let mut nodes = base();
    nodes.push(node(20, 1, "dwm.exe", 20));
    nodes.push(node(21, 1, "LSASS.EXE", 20));
    nodes.push(node(22, 1, "MsMpEng.exe", 20));
    nodes.push(node(23, 1, "pcdeck.exe", 20));
    nodes.push(node(24, 1, "slack.exe", 20));
    nodes.push(node(25, 1, "chrome.exe", 20)); // 대조군 — 브라우저는 표에 없다
    let mut ctx = ctx_of(nodes);
    ctx.self_pid = Some(23);
    ctx.trigger_names = vec!["Slack.exe".into()];
    for action in ALL_ACTIONS {
        assert_eq!(verdict(&ctx, 1, action), Err(ProtectReason::SystemProcess));
        assert_eq!(verdict(&ctx, 20, action), Err(ProtectReason::SystemProcess));
        assert_eq!(verdict(&ctx, 21, action), Err(ProtectReason::SystemProcess));
        assert_eq!(verdict(&ctx, 22, action), Err(ProtectReason::SystemProcess));
        assert_eq!(verdict(&ctx, 23, action), Err(ProtectReason::SelfProcess));
        assert_eq!(verdict(&ctx, 24, action), Err(ProtectReason::TriggerProgram));
        assert_eq!(verdict(&ctx, 25, action), Ok(()), "chrome 은 통과해야 함(음성 대조군)");
    }
}

#[test]
fn explorer_children_are_not_protected_by_relation() {
    // explorer 는 시스템 보호지만 관계 뿌리가 아니다 — 시작 메뉴로 연 앱이 전부 보호되면 안 된다.
    let mut nodes = base();
    nodes.push(node(30, 1, "chrome.exe", 30));
    let ctx = ctx_of(nodes);
    assert_eq!(verdict(&ctx, 30, ProtectAction::Close), Ok(()));
}

#[test]
fn children_and_parents_of_protected() {
    let mut nodes = base();
    nodes.extend([
        node(40, 1, "claude.exe", 40),
        node(41, 40, "mcp-server.exe", 41),   // claude 의 자식
        node(42, 41, "helper.exe", 42),       // 손자
        node(50, 1, "Code.exe", 50),          // IDE
        node(51, 50, "Code.exe", 51),         // IDE 의 pty 호스트
        node(52, 51, "pwsh.exe", 52),         // 통합 터미널
        node(53, 52, "node.exe", 53),
        node(60, 1, "notepad.exe", 60),       // 대조군: 보호 자손 없음
        node(61, 60, "plain-child.exe", 61),
    ]);
    let ctx = ctx_of(nodes);
    for action in ALL_ACTIONS {
        assert_eq!(verdict(&ctx, 41, action), Err(ProtectReason::ChildOfProtected), "{action:?}");
        assert_eq!(verdict(&ctx, 42, action), Err(ProtectReason::ChildOfProtected), "손자도 {action:?}");
        // IDE: 닫기 경로에서 보호, ① 에서도 제외(03: ① 에서는 부모의 작업 집합도 줄이지 않는다)
        assert_eq!(verdict(&ctx, 50, action), Err(ProtectReason::ParentOfProtected), "IDE {action:?}");
        assert_eq!(verdict(&ctx, 51, action), Err(ProtectReason::ParentOfProtected), "pty 호스트 {action:?}");
        assert_eq!(verdict(&ctx, 60, action), Ok(()), "보호 자손 없는 부모는 통과");
        assert_eq!(verdict(&ctx, 61, action), Ok(()));
    }
    // 화면 문구: 관계 상대가 보인다
    let id = ctx.identity(50).unwrap();
    let Judgement::Protected(d) = protect::explain(&id, ProtectAction::Close, &ctx) else { panic!() };
    assert_eq!(d.via, Some((52, "pwsh.exe".to_owned())), "관계 상대는 중간 단계가 아니라 보호 뿌리: {d:?}");
}

#[test]
fn parent_detail_points_at_protected_descendant() {
    let mut nodes = base();
    nodes.extend([node(50, 1, "ide.exe", 50), node(52, 50, "pwsh.exe", 52)]);
    let ctx = ctx_of(nodes);
    let Judgement::Protected(d) = protect::explain(&ctx.identity(50).unwrap(), ProtectAction::Close, &ctx) else { panic!() };
    assert_eq!(d.reason, ProtectReason::ParentOfProtected);
    assert_eq!(d.via, Some((52, "pwsh.exe".to_owned())));
    assert_eq!(d.category, Some(NameCategory::TerminalShell));
    assert!(d.message().contains("pwsh.exe(터미널·셸)"), "{}", d.message());
}

#[test]
fn pid_reuse_is_not_mistaken_for_parenthood() {
    // 70 은 예전 부모(이미 끝남)의 번호를 물려받은 새 claude.exe — 71 보다 늦게 생겼다.
    let mut nodes = base();
    nodes.extend([
        node(70, 1, "claude.exe", 500),
        node(71, 70, "orphan-app.exe", 300), // 진짜 부모는 끝났고, 70 은 번호만 같다
        node(72, 71, "orphan-child.exe", 310),
        // 반대 방향: 80 은 오래된 앱, 81 은 80 번호를 부모로 적었지만 80 보다 먼저 생김 → 80 은 부모 아님
        node(80, 1, "old-app.exe", 600),
        node(81, 80, "pwsh.exe", 550),
    ]);
    let ctx = ctx_of(nodes);
    for action in ALL_ACTIONS {
        assert_eq!(verdict(&ctx, 71, action), Ok(()), "재사용 번호의 claude 를 부모로 오판함 {action:?}");
        assert_eq!(verdict(&ctx, 72, action), Ok(()));
        assert_eq!(verdict(&ctx, 80, action), Ok(()), "재사용 번호의 pwsh 를 자식으로 오판함 {action:?}");
    }
}

#[test]
fn target_identity_must_match_snapshot() {
    let mut nodes = base();
    nodes.push(node(90, 1, "app.exe", 900));
    let ctx = ctx_of(nodes);
    let good = ctx.identity(90).unwrap();
    assert_eq!(verdict(&ctx, 90, ProtectAction::Close), Ok(()));
    let cases = [
        ProcessIdentity { created_filetime: Some(901), ..good.clone() }, // 고른 뒤 번호 재사용
        ProcessIdentity { created_filetime: None, ..good.clone() },      // 생성 시각 없음
        ProcessIdentity { exe_name: "other.exe".into(), ..good.clone() },
        ProcessIdentity { pid: 999, ..good.clone() },                     // 이미 끝남
    ];
    for c in cases {
        match protect::judge(&c, ProtectAction::Close, &ctx) {
            Verdict::Protected(ProtectReason::JudgementFailed) => {}
            other => panic!("{c:?} → {other:?} (판정 실패 = 보호여야 함)"),
        }
    }
    // 대소문자만 다른 이름은 같은 대상
    let upper = ProcessIdentity { exe_name: "APP.EXE".into(), ..good };
    assert!(matches!(protect::judge(&upper, ProtectAction::Close, &ctx), Verdict::Cleared(_)));
}

#[test]
fn unreadable_target_and_unknown_links_fail_closed() {
    let mut nodes = base();
    nodes.extend([
        ProcNode { pid: 100, ppid: 1, exe_name: "elevated.exe".into(), created: None },
        // 생성 시각을 못 읽는 중간 프로세스 아래의 앱 — 그 위에 claude 가 있으면 판정 실패
        node(110, 1, "claude.exe", 110),
        ProcNode { pid: 111, ppid: 110, exe_name: "mystery.exe".into(), created: None },
        node(112, 111, "app.exe", 112),
        // 같은 모양이지만 위에 보호 대상이 없으면 통과
        ProcNode { pid: 121, ppid: 1, exe_name: "mystery2.exe".into(), created: None },
        node(122, 121, "app2.exe", 122),
        // 자식 쪽 Unknown: 부모 130 아래 생성 시각 모르는 pwsh → 판정 실패
        node(130, 1, "host.exe", 130),
        ProcNode { pid: 131, ppid: 130, exe_name: "pwsh.exe".into(), created: None },
    ]);
    let ctx = ctx_of(nodes);
    let id = ProcessIdentity { pid: 100, exe_name: "elevated.exe".into(), parent_pid: Some(1), created_filetime: Some(5) };
    assert!(matches!(protect::judge(&id, ProtectAction::Close, &ctx), Verdict::Protected(ProtectReason::JudgementFailed)));
    assert_eq!(verdict(&ctx, 112, ProtectAction::Close), Err(ProtectReason::JudgementFailed));
    assert_eq!(verdict(&ctx, 122, ProtectAction::Close), Ok(()), "위에 보호 대상이 없으면 Unknown 연결은 결론을 안 바꾼다");
    assert_eq!(verdict(&ctx, 130, ProtectAction::Close), Err(ProtectReason::JudgementFailed));
}

#[test]
fn behavior_branches_per_action() {
    let mut nodes = base();
    nodes.extend([
        node(200, 1, "chrome.exe", 200),
        node(201, 200, "chrome.exe", 201), // 브라우저 오디오 유틸리티(캡처 중)
        node(210, 1, "msedge.exe", 210),
        node(211, 210, "msedge.exe", 211), // 소리 재생 중
        node(220, 1, "unknown-meeting.exe", 220), // 카메라 사용 중
        node(230, 1, "plain.exe", 230),
    ]);
    let mut ctx = ctx_of(nodes);
    ctx.behavior.audio_capture = Probe::Ok(BTreeSet::from([201]));
    ctx.behavior.audio_playback = Probe::Ok(BTreeSet::from([211]));
    ctx.behavior.camera = Probe::Ok(BTreeSet::from([220]));
    for action in ALL_ACTIONS {
        assert_eq!(verdict(&ctx, 201, action), Err(ProtectReason::AudioCapture), "{action:?}");
        // 03 브라우저 주의: 회의 중인 브라우저(캡처 프로세스의 부모)도 그 순간에는 빠진다
        assert_eq!(verdict(&ctx, 200, action), Err(ProtectReason::ParentOfProtected), "{action:?}");
        assert_eq!(verdict(&ctx, 220, action), Err(ProtectReason::MicOrCamera), "{action:?}");
        assert_eq!(verdict(&ctx, 230, action), Ok(()));
        // 소리 재생은 ①(과 원격)에서만, 그리고 그 프로세스 자신만
        let expect_play = if action.includes_playback() { Err(ProtectReason::AudioPlayback) } else { Ok(()) };
        assert_eq!(verdict(&ctx, 211, action), expect_play, "{action:?}");
        assert_eq!(verdict(&ctx, 210, action), Ok(()), "재생 프로세스의 부모는 보호하지 않음 {action:?}");
    }
    let Judgement::Protected(d) = protect::explain(&ctx.identity(201).unwrap(), ProtectAction::Close, &ctx) else { panic!() };
    assert_eq!(d.message(), "지금 회의·녹음 중이라 이번에는 건너뜁니다", "03 브라우저 주의 문구");
    let s = ctx.summary();
    assert!(s.behavior_active && s.trim_needs_warning() && s.protected_running());
}

#[test]
fn failed_behavior_probe_protects_everything_it_covers() {
    let mut nodes = base();
    nodes.push(node(300, 1, "plain.exe", 300));
    for (branch, actions_hit) in [
        ("camera", ALL_ACTIONS.to_vec()),
        ("audio_capture", ALL_ACTIONS.to_vec()),
        ("audio_playback", vec![ProtectAction::TrimWorkingSet, ProtectAction::RemoteRequest]),
    ] {
        for probe in [Probe::Failed("시험".into()), Probe::NotRun] {
            let mut ctx = ctx_of(nodes.clone());
            match branch {
                "camera" => ctx.behavior.camera = probe.clone(),
                "audio_capture" => ctx.behavior.audio_capture = probe.clone(),
                _ => ctx.behavior.audio_playback = probe.clone(),
            }
            for action in ALL_ACTIONS {
                let want = if actions_hit.contains(&action) { Err(ProtectReason::JudgementFailed) } else { Ok(()) };
                assert_eq!(verdict(&ctx, 300, action), want, "{branch} {probe:?} {action:?}");
            }
            assert!(ctx.summary().behavior_failed.contains(&branch));
        }
    }
}

#[test]
fn unavailable_behavior_does_not_block_but_forces_warning() {
    let mut nodes = base();
    nodes.push(node(300, 1, "plain.exe", 300));
    let mut ctx = ctx_of(nodes);
    ctx.behavior.camera = Probe::Unavailable("Windows N".into());
    for action in ALL_ACTIONS {
        assert_eq!(verdict(&ctx, 300, action), Ok(()), "불가 갈래는 프로세스 단위로 막지 않음 {action:?}");
    }
    let s = ctx.summary();
    assert_eq!(s.behavior_unavailable, vec!["camera"]);
    assert!(s.trim_needs_warning(), "F-18.10: ⓑ 판정 불가면 ① 경고 고정");
    assert!(s.protected_running(), "F-19.2: 판정 못 하면 protected_running=1");
}

#[test]
fn default_context_and_missing_tree_fail_closed() {
    let id = ProcessIdentity { pid: 4242, exe_name: "chrome.exe".into(), parent_pid: None, created_filetime: Some(1) };
    for action in ALL_ACTIONS {
        assert!(matches!(
            protect::judge(&id, action, &ProtectionContext::default()),
            Verdict::Protected(ProtectReason::JudgementFailed)
        ));
    }
    let s = ProtectionContext::default().summary();
    assert!(s.snapshot_failed && s.trim_needs_warning() && s.protected_running());
}

#[test]
fn user_list_adds_but_cannot_remove() {
    let mut nodes = base();
    nodes.extend([node(400, 1, "cursor.exe", 400), node(401, 400, "helper.exe", 401), node(402, 1, "claude.exe", 402)]);
    let mut ctx = ctx_of(nodes);
    ctx.user_names = protect::user_list::parse(r#"["Cursor"]"#).unwrap();
    for action in ALL_ACTIONS {
        assert_eq!(verdict(&ctx, 400, action), Err(ProtectReason::UserName));
        assert_eq!(verdict(&ctx, 401, action), Err(ProtectReason::ChildOfProtected), "사용자 이름의 자식도 보호");
        assert_eq!(verdict(&ctx, 402, action), Err(ProtectReason::BuiltinName));
    }
    // 내장 이름을 "빼는" 표현은 없다 — 목록에 있어도 더하기일 뿐, 이상한 값이면 전부 보호
    ctx.user_names.clear();
    ctx.user_list_error = protect::user_list::parse(r#"{"remove":["claude.exe"]}"#).err();
    assert!(ctx.user_list_error.is_some());
    assert_eq!(verdict(&ctx, 402, ProtectAction::Close), Err(ProtectReason::JudgementFailed));
    let mut ok_ctx = ctx_of(vec![node(1, 0, "explorer.exe", 1), node(9, 1, "plain.exe", 9)]);
    ok_ctx.user_list_error = Some("깨짐".into());
    assert_eq!(verdict(&ok_ctx, 9, ProtectAction::Close), Err(ProtectReason::JudgementFailed), "목록이 깨지면 전부 보호");
}

#[test]
fn capture_fault_injection_fails_closed() {
    let me = std::process::id();
    let base_opts = CaptureOptions { self_pid: None, ..CaptureOptions::default() };
    let faults = [
        ("tree", FaultInjection { fail_tree: true, ..FaultInjection::default() }),
        ("audio", FaultInjection { fail_audio: true, ..FaultInjection::default() }),
        ("camera", FaultInjection { fail_camera: true, ..FaultInjection::default() }),
        ("audio_hang", FaultInjection { hang_audio: true, ..FaultInjection::default() }),
    ];
    for (name, fault) in faults {
        let opts = CaptureOptions { fault, probe_timeout: Duration::from_millis(300), ..base_opts.clone() };
        let ctx = ProtectionContext::capture(&opts);
        // 자기 자신(시험 프로세스)을 대상으로 — 이름은 보호 목록 밖이지만 판정 실패라 보호여야 한다
        let id = ctx.identity(me).unwrap_or(ProcessIdentity {
            pid: me,
            exe_name: "x.exe".into(),
            parent_pid: None,
            created_filetime: Some(1),
        });
        for action in ALL_ACTIONS {
            match protect::judge(&id, action, &ctx) {
                Verdict::Protected(_) => {}
                Verdict::Cleared(_) => panic!("{name} 강제 실패인데 {action:?} 통과"),
            }
        }
        let s = ctx.summary();
        assert!(s.trim_needs_warning(), "{name}: 판정 실패면 F-18.10 경고");
        println!("fault {name}: failed={:?} snapshot_failed={}", s.behavior_failed, s.snapshot_failed);
    }
}

// ───────────────────────── 3. 실제 더미 프로세스 ─────────────────────────

const DUMMY_MODE_ENV: &str = "PCDECK_PROTECT_DUMMY";
const DUMMY_PLAN_ENV: &str = "PCDECK_PROTECT_PLAN";
const READY: &str = "PCDECK_DUMMY ready";
const DUMMY_MAX_LIFE: Duration = Duration::from_secs(120);

fn dummy_args() -> [&'static str; 5] {
    ["dummy_entry", "--exact", "--ignored", "--nocapture", "--test-threads=1"]
}

/// 계획 문자열: 갈래들은 `#` 로, 한 갈래 안의 사슬은 `;` 로, 항목은 `경로|모드`.
/// 실행기(`launch`)는 각 갈래의 첫 항목을 자식으로 띄우고 바로 끝난다. 그 밖의 모드는 사슬의 다음
/// 항목을 자식으로 띄운 뒤 자기 일을 한다.
fn spawn_from_plan(plan: &str) -> Vec<u32> {
    let mut pids = Vec::new();
    for branch in plan.split('#').filter(|b| !b.is_empty()) {
        let (head, rest) = branch.split_once(';').unwrap_or((branch, ""));
        let (path, mode) = head.split_once('|').expect("항목 형식");
        let path = Path::new(path);
        if !path.is_file() {
            println!("PCDECK_DUMMY missing {}", path.display());
            continue;
        }
        let child = Command::new(path)
            .args(dummy_args())
            .env(DUMMY_MODE_ENV, mode)
            .env(DUMMY_PLAN_ENV, rest)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::null())
            .spawn();
        match child {
            Ok(c) => pids.push(c.id()), // Child 를 버려도 프로세스는 계속 돈다(핸들만 닫힘)
            Err(e) => println!("PCDECK_DUMMY spawn_failed {e}"),
        }
    }
    pids
}

/// 더미가 잡고 있는 캡처 스트림 (drop 에서 멈춤).
struct CaptureHold {
    client: windows::Win32::Media::Audio::IAudioClient,
}

impl Drop for CaptureHold {
    fn drop(&mut self) {
        // SAFETY: 유효한 오디오 클라이언트.
        let _ = unsafe { self.client.Stop() };
    }
}

fn open_capture_stream() -> (String, Option<CaptureHold>) {
    use windows::Win32::Media::Audio::{
        AUDCLNT_SHAREMODE_SHARED, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eConsole,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
    let hex = |e: windows::core::Error| format!("0x{:08X}", e.code().0 as u32);
    // SAFETY: 표준 WASAPI 공유 모드 캡처 열기(마이크 데이터는 읽지 않는다 — 세션만 연다).
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let en: IMMDeviceEnumerator = match CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) {
            Ok(e) => e,
            Err(e) => return (format!("enum_failed:{}", hex(e)), None),
        };
        let dev = match en.GetDefaultAudioEndpoint(eCapture, eConsole) {
            Ok(d) => d,
            Err(e) => return (format!("no_capture_device:{}", hex(e)), None),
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
        if let Err(e) = client.Start() {
            return (format!("start_failed:{}", hex(e)), None);
        }
        ("capturing".into(), Some(CaptureHold { client }))
    }
}

/// 커밋 차지만 잡는 자리 채우기 — `PCDECK_PROTECT_BALLAST_MIB`(1~512 MiB). `VirtualAlloc(MEM_COMMIT)` 만 하고 페이지를
/// 만지지 않으므로 작업 집합(실제 메모리)은 늘지 않는다. 프로세스가 끝나면 OS 가 돌려받는다.
fn ballast_from_env() -> Option<usize> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn VirtualAlloc(addr: *mut std::ffi::c_void, size: usize, kind: u32, protect: u32) -> *mut std::ffi::c_void;
    }
    const MEM_COMMIT_RESERVE: u32 = 0x1000 | 0x2000;
    const PAGE_READWRITE: u32 = 0x04;
    let mib = std::env::var("PCDECK_PROTECT_BALLAST_MIB").ok()?.parse::<usize>().ok().filter(|m| (1..=512).contains(m))?;
    // SAFETY: 새 영역을 예약·커밋할 뿐 기존 메모리를 건드리지 않는다. 반환 포인터는 쓰지 않는다(프로세스 수명 동안 유지).
    let p = unsafe { VirtualAlloc(std::ptr::null_mut(), mib << 20, MEM_COMMIT_RESERVE, PAGE_READWRITE) };
    (!p.is_null()).then_some(mib)
}

/// 더미 진입점 — 시험 실행 파일 사본이 이 시험 하나만 돌린다. 환경 변수가 없으면 아무것도 안 한다.
#[test]
#[ignore = "보호 시험이 띄우는 더미 프로세스 전용"]
fn dummy_entry() {
    let Ok(mode) = std::env::var(DUMMY_MODE_ENV) else { return };
    let plan = std::env::var(DUMMY_PLAN_ENV).unwrap_or_default();
    if mode == "launch" {
        spawn_from_plan(&plan);
        return; // 바로 끝나 자식들을 고아로 남긴다
    }
    // R2-T4: 실앱 시험이 더미를 "무거운 프로그램" 처럼 편집 후보 상위 50 에 들게 하는 선택 사항(환경 변수가 없으면 아무 일 없음).
    let _ballast = ballast_from_env();
    // 사슬의 나머지("다음;그다음…")는 갈래 하나 — 다음 항목만 자식으로 띄우고 나머지는 그 자식에게 넘긴다.
    let children = spawn_from_plan(&plan);
    let (status, hold) = if mode == "capture" { open_capture_stream() } else { ("idle".to_owned(), None) };
    let me = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
    // 앞에 줄바꿈: libtest 가 "test dummy_entry ... " 를 줄바꿈 없이 먼저 찍는다.
    println!("\n{READY} pid={} name={me} children={children:?} status={status}", std::process::id());
    let _ = std::io::stdout().flush();
    // 표준 입력이 닫히면(시험이 끝나면) 끝난다. 최대 수명을 넘겨도 스스로 끝난다.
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
    let _ = rx.recv_timeout(DUMMY_MAX_LIFE);
    drop(hold);
}

struct Ready {
    pid: u32,
    name: String,
    status: String,
}

fn parse_ready(line: &str) -> Option<Ready> {
    // 다른 더미의 출력과 섞여도 찾도록 줄 중간에서도 찾는다.
    let rest = &line[line.find(READY)? + READY.len()..];
    let field = |k: &str| rest.split_whitespace().find_map(|w| w.strip_prefix(k).map(str::to_owned));
    Some(Ready { pid: field("pid=")?.parse().ok()?, name: field("name=")?, status: field("status=").unwrap_or_default() })
}

/// 띄운 더미 묶음. drop 에서 표준 입력을 닫아 정상 종료시키고 끝날 때까지 기다린다.
struct DummySet {
    launcher: Option<Child>,
    stdin: Option<ChildStdin>,
    ready: Vec<Ready>,
    /// (pid, 생성 시각) — 끝났는지 확인용
    spawned: Vec<(u32, Option<u64>)>,
    /// 더미 실행 파일 폴더 — `Drop::drop`(더미가 모두 끝난 뒤) 다음에 버려지며 지워진다(R-018).
    _dir: test_dir::TestDir,
}

impl DummySet {
    fn by_tag(&self, tag: &str) -> &Ready {
        self.ready.iter().find(|r| r.name == tag).unwrap_or_else(|| panic!("더미 {tag} 가 준비되지 않음"))
    }

    fn shutdown(&mut self) -> Vec<u32> {
        drop(self.stdin.take()); // EOF → 더미가 스스로 끝남
        if let Some(mut l) = self.launcher.take() {
            let _ = l.wait();
        }
        let started = Instant::now();
        let deadline = started + Duration::from_secs(30);
        loop {
            let alive: Vec<u32> = self
                .spawned
                .iter()
                .filter(|(pid, created)| still_running(*pid, *created))
                .map(|(p, _)| *p)
                .collect();
            if alive.is_empty() || Instant::now() >= deadline {
                if !self.spawned.is_empty() {
                    println!("shutdown: {} 더미, 남은 {} 개, {:?} 걸림", self.spawned.len(), alive.len(), started.elapsed());
                }
                return alive;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// 그 PID(같은 생성 시각)의 프로세스가 아직 실행 중인가. 끝난 프로세스도 다른 곳(예: 오디오 서비스)이
/// 핸들을 쥐고 있으면 객체가 남아 생성 시각이 읽히므로, 종료 코드(`STILL_ACTIVE` = 259)로 가린다.
fn still_running(pid: u32, created: Option<u64>) -> bool {
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::System::Threading::{GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    const STILL_ACTIVE: u32 = 259;
    let Some(created) = created else { return false };
    // SAFETY: 조회 전용 핸들, 아래에서 닫는다.
    let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else { return false };
    let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    let mut code = 0u32;
    // SAFETY: 유효한 핸들과 출력 자리.
    let same = unsafe { GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u) }.is_ok()
        && ((u64::from(c.dwHighDateTime) << 32) | u64::from(c.dwLowDateTime)) == created;
    // SAFETY: 위와 같다.
    let running = same && unsafe { GetExitCodeProcess(h, &mut code) }.is_ok() && code == STILL_ACTIVE;
    // SAFETY: 위에서 연 핸들을 한 번 닫는다.
    let _ = unsafe { CloseHandle(h) };
    running
}

impl Drop for DummySet {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

/// 이 시험 실행 파일을 `dir/<i>/<name>` 으로 링크(실패 시 복사).
fn place_exe(dir: &Path, idx: usize, name: &str) -> PathBuf {
    let src = std::env::current_exe().unwrap();
    let sub = dir.join(format!("{idx:02}"));
    std::fs::create_dir_all(&sub).unwrap();
    let dst = sub.join(name);
    if std::fs::hard_link(&src, &dst).is_err() {
        std::fs::copy(&src, &dst).unwrap();
    }
    assert!(dst.is_file(), "더미 실행 파일이 있어야 함: {}", dst.display());
    dst
}

/// 갈래 목록(각 갈래 = (이름, 모드) 사슬)을 실행기 하나로 띄운다. 이름은 더미의 실행 파일 이름이자
/// 찾는 열쇠라 갈래 사이에 같은 이름이 없도록 고른다.
fn launch(tag: &str, branches: &[Vec<(&str, &str)>]) -> DummySet {
    let dir = test_dir::fresh_path("pcdeck-core-tests", &format!("protect-{tag}"));
    test_dir::own(&dir);
    let mut idx = 0;
    let mut plan = String::new();
    let mut expected = 0;
    for b in branches {
        let mut chain = Vec::new();
        for (name, mode) in b {
            let p = place_exe(&dir, idx, name);
            idx += 1;
            chain.push(format!("{}|{mode}", p.display()));
            expected += 1;
        }
        plan.push_str(&chain.join(";"));
        plan.push('#');
    }
    let launcher_path = place_exe(&dir, idx, "launcher.exe");
    let mut launcher = Command::new(&launcher_path)
        .args(dummy_args())
        .env(DUMMY_MODE_ENV, "launch")
        .env(DUMMY_PLAN_ENV, &plan)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("실행기 띄우기");
    let stdin = launcher.stdin.take();
    let stdout = launcher.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut set = DummySet { launcher: Some(launcher), stdin, ready: Vec::new(), spawned: Vec::new(), _dir: test_dir::TestDir::adopt(dir) };
    let deadline = Instant::now() + Duration::from_secs(60);
    while set.ready.len() < expected {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(line) => {
                println!("[{:>6} ms] {line}", 60_000u128.saturating_sub(left.as_millis()));
                if let Some(r) = parse_ready(&line) {
                    set.spawned.push((r.pid, protect::tree::creation_time(r.pid)));
                    set.ready.push(r);
                } else if line.contains("PCDECK_DUMMY") {
                    panic!("더미 오류: {line}");
                }
            }
            Err(_) => panic!("더미 준비 시간 초과: {}/{expected}", set.ready.len()),
        }
    }
    // 실행기가 끝나야 더미들이 고아가 된다
    if let Some(l) = set.launcher.as_mut() {
        let _ = l.wait();
    }
    set
}

fn judge_pid(ctx: &ProtectionContext, pid: u32, action: ProtectAction) -> Result<(), protect::ProtectDetail> {
    let id = ctx.identity(pid).unwrap_or_else(|| panic!("더미 {pid} 가 스냅샷에 없음"));
    match protect::explain(&id, action, ctx) {
        Judgement::Cleared(_) => Ok(()),
        Judgement::Protected(d) => Err(d),
    }
}

/// AC-55 의 보호 판정 부분 (실제 프로세스): 표의 **모든** ⓐ 이름, 이름 모를 녹음 더미, claude→node,
/// claude→이름 모를 자식, IDE→터미널, 비보호 2개(+ 보호 자손 없는 부모), PID 재사용 모사, 강제 실패.
#[test]
fn real_dummies_ac55_protection() {
    // ⓐ 이름: 표에서 읽은 전부 (손으로 고른 일부가 아님 — table 상수는 위 문서 계약 시험이 03 과 묶는다)
    let names: Vec<&str> = table::all_work_link_names().map(|(_, n)| n).collect();
    let mut branches: Vec<Vec<(&str, &str)>> = names.iter().map(|n| vec![(*n, "idle")]).collect();
    branches.push(vec![("fake-recorder.exe", "capture")]);
    branches.push(vec![("tool-host-a.exe", "idle"), ("claude.exe", "idle"), ("node.exe", "idle")]);
    branches.push(vec![("tool-host-b.exe", "idle"), ("CLAUDE.EXE", "idle"), ("mcp-worker.exe", "idle")]);
    branches.push(vec![("fake-ide.exe", "idle"), ("pwsh.exe", "idle")]);
    branches.push(vec![("plain-one.exe", "idle")]);
    branches.push(vec![("plain-two.exe", "idle")]);
    branches.push(vec![("plain-parent.exe", "idle"), ("plain-kid.exe", "idle")]);
    // 사슬 안의 같은 이름(claude.exe·node.exe·pwsh.exe)은 단독 갈래에도 있으므로 PID 로 구분한다.
    let mut set = launch("ac55", &branches);

    let opts = CaptureOptions { self_pid: None, ..CaptureOptions::default() };
    let ctx = ProtectionContext::capture(&opts);
    println!("capture stats: {:?}", ctx.stats);

    // 이름 → 그 이름의 더미 PID 들
    let mut pids_by_name: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    for r in &set.ready {
        pids_by_name.entry(r.name.clone()).or_default().push(r.pid);
    }
    let parent_of = |pid: u32| ctx.tree.as_ref().unwrap().get(pid).map(|n| n.ppid);
    let name_of = |pid: u32| ctx.tree.as_ref().unwrap().get(pid).map(|n| n.exe_name.clone()).unwrap_or_default();

    // 1) 모든 ⓐ 이름 → 이름 보호 (모든 용도)
    let mut protected_names = 0;
    for name in &names {
        for &pid in &pids_by_name[*name] {
            for action in ALL_ACTIONS {
                let d = judge_pid(&ctx, pid, action).expect_err(&format!("{name} 이 {action:?} 통과"));
                assert_eq!(d.reason, ProtectReason::BuiltinName, "{name} {action:?}: {d:?}");
            }
            protected_names += 1;
        }
    }
    assert!(protected_names >= names.len());

    // 2) 이름 모를 녹음 더미
    let rec = set.by_tag("fake-recorder.exe");
    println!("fake-recorder status = {}", rec.status);
    if rec.status == "capturing" {
        assert!(
            ctx.behavior.audio_capture.pids().is_some_and(|s| s.contains(&rec.pid)),
            "캡처 세션이 더미 PID 로 보여야 함: {:?}",
            ctx.behavior.audio_capture
        );
        for action in ALL_ACTIONS {
            let d = judge_pid(&ctx, rec.pid, action).expect_err("녹음 더미 통과");
            assert_eq!(d.reason, ProtectReason::AudioCapture, "{action:?}");
        }
        let s = ctx.summary();
        assert!(s.behavior_active && s.trim_needs_warning(), "F-18.10 경고 조건: {s:?}");
    } else {
        // 마이크 없음·권한 막힘 → 기록하고 판정 실패 경로로 대체
        println!("캡처 스트림을 열 수 없음 — 판정 실패 경로로 대체 시험");
        let failed = ProtectionContext::capture(&CaptureOptions {
            fault: FaultInjection { fail_audio: true, ..FaultInjection::default() },
            ..opts.clone()
        });
        let d = judge_pid(&failed, rec.pid, ProtectAction::Close).expect_err("판정 실패인데 통과");
        assert_eq!(d.reason, ProtectReason::JudgementFailed);
    }

    // 3) claude.exe 더미 → node.exe 더미 / CLAUDE.EXE 더미 → 이름 모를 자식
    let node_child = pids_by_name["node.exe"].iter().copied().find(|p| parent_of(*p).is_some_and(|pp| name_of(pp) == "claude.exe")).expect("claude 아래 node 더미");
    let worker = set.by_tag("mcp-worker.exe").pid;
    for action in ALL_ACTIONS {
        assert_eq!(judge_pid(&ctx, node_child, action).unwrap_err().reason, ProtectReason::BuiltinName);
        let d = judge_pid(&ctx, worker, action).expect_err("claude 의 자식 통과");
        assert_eq!(d.reason, ProtectReason::ChildOfProtected, "{action:?}");
        assert_eq!(d.via.as_ref().map(|v| v.1.as_str()), Some("CLAUDE.EXE"));
        // claude 를 품은 이름 모를 부모(tool-host)도 보호
        for host in ["tool-host-a.exe", "tool-host-b.exe"] {
            let d = judge_pid(&ctx, set.by_tag(host).pid, action).expect_err("claude 의 부모 통과");
            assert_eq!(d.reason, ProtectReason::ParentOfProtected, "{host} {action:?}");
        }
    }

    // 4) IDE 더미 → 터미널 더미: 닫기에서 보호, 작업 집합 용도에서도 제외
    let ide = set.by_tag("fake-ide.exe").pid;
    for action in [ProtectAction::Close, ProtectAction::TrimWorkingSet, ProtectAction::Throttle, ProtectAction::RemoteRequest] {
        let d = judge_pid(&ctx, ide, action).expect_err("IDE 통과");
        assert_eq!(d.reason, ProtectReason::ParentOfProtected, "{action:?}");
        assert_eq!(d.via.as_ref().map(|v| v.1.as_str()), Some("pwsh.exe"));
    }

    // 5) 비보호 더미 → Cleared (음성 대조군). 보호 자손 없는 부모·그 자식도 통과
    for tag in ["plain-one.exe", "plain-two.exe", "plain-parent.exe", "plain-kid.exe"] {
        let pid = set.by_tag(tag).pid;
        for action in ALL_ACTIONS {
            if let Err(d) = judge_pid(&ctx, pid, action) {
                panic!("비보호 더미 {tag} 가 {action:?} 에서 보호됨: {d:?} (msg: {})", d.message());
            }
        }
    }
    // 미리보기 목록(judge_all)에 보호 더미가 없고 비보호 더미는 있다
    let cleared: BTreeSet<u32> =
        ctx.judge_all(ProtectAction::TrimWorkingSet).into_iter().filter(|(_, r)| r.is_ok()).map(|(id, _)| id.pid).collect();
    assert!(cleared.contains(&set.by_tag("plain-one.exe").pid));
    assert!(!cleared.contains(&ide) && !cleared.contains(&worker) && !cleared.contains(&rec.pid));

    // 6) PID 재사용 모사 — 실제 스냅샷에서 CLAUDE.EXE 의 생성 시각을 자식보다 늦게 바꾸면
    //    (= 그 번호를 나중에 새 프로세스가 받은 것) 자식 관계가 끊겨 mcp-worker 는 통과해야 한다.
    let claude_b = parent_of(worker).unwrap();
    let worker_created = ctx.tree.as_ref().unwrap().get(worker).unwrap().created.unwrap();
    let reused_nodes: Vec<ProcNode> = ctx
        .tree
        .as_ref()
        .unwrap()
        .nodes()
        .cloned()
        .map(|mut n| {
            if n.pid == claude_b {
                n.created = Some(worker_created + 10_000_000);
            }
            n
        })
        .collect();
    let reused = ProtectionContext { tree: Some(ProcessTree::from_nodes(reused_nodes)), ..ctx.clone() };
    assert_eq!(judge_pid(&reused, worker, ProtectAction::Close).map_err(|d| d.reason), Ok(()), "번호 재사용을 부모로 오판");
    // 고른 뒤 번호가 재사용된 대상(생성 시각 불일치) → 판정 실패
    let stale = ProcessIdentity { created_filetime: Some(worker_created + 1), ..ctx.identity(worker).unwrap() };
    assert!(matches!(protect::judge(&stale, ProtectAction::Close, &ctx), Verdict::Protected(ProtectReason::JudgementFailed)));

    // 7) 판정 함수 강제 실패 → 비보호 더미도 보호
    for fault in [
        FaultInjection { fail_audio: true, ..FaultInjection::default() },
        FaultInjection { fail_camera: true, ..FaultInjection::default() },
        FaultInjection { fail_tree: true, ..FaultInjection::default() },
    ] {
        let f = ProtectionContext::capture(&CaptureOptions { fault, ..opts.clone() });
        let id = ctx.identity(set.by_tag("plain-one.exe").pid).unwrap();
        assert!(
            matches!(protect::judge(&id, ProtectAction::Close, &f), Verdict::Protected(ProtectReason::JudgementFailed)),
            "{fault:?}"
        );
    }

    // 정리: 표준 입력을 닫아 내가 띄운 더미만 정상 종료
    let left = set.shutdown();
    assert!(left.is_empty(), "정상 종료하지 않은 더미 PID: {left:?}");
    println!("dummies: {} spawned, all exited", set.spawned.len());
}
