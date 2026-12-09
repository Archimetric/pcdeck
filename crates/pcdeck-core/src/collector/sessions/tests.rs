//! 세션 묶음 시험 — 가짜 트리·가짜 읽기(원장 R-042 ④): 번호 재사용·고아·생성 시각 모름·claude→cmd→node→node 사슬·이름 못 뽑음·
//! 두 세션이 같은 이름·claude 0개·안쪽 claude. 그리고 명령줄 비밀이 응답 JSON 에 0(③).

use super::label::label_from_command_line;
use super::*;
use crate::json;
use std::cell::RefCell;
use std::collections::HashMap;

/// 가짜 읽기: 번호 → (상태, 명령줄). 명령줄 요청을 기록한다.
#[derive(Default)]
struct Fake {
    commit: HashMap<u32, i64>,
    unreadable: BTreeSet<u32>,
    gone: BTreeSet<u32>,
    cmdline: HashMap<u32, String>,
    asked_label: RefCell<Vec<u32>>,
    inspected: RefCell<Vec<u32>>,
}

impl SessionProbe for Fake {
    fn inspect(&self, node: &ProcNode, want_label: bool) -> Inspected {
        self.inspected.borrow_mut().push(node.pid);
        if self.gone.contains(&node.pid) {
            return Inspected::Gone;
        }
        if self.unreadable.contains(&node.pid) {
            return Inspected::Unreadable;
        }
        if want_label {
            self.asked_label.borrow_mut().push(node.pid);
        }
        // 운영과 같은 추출 함수 — 명령줄은 이 안에서만 쓰인다
        let label = if want_label { self.cmdline.get(&node.pid).and_then(|c| label_from_command_line(c)) } else { None };
        Inspected::Read { commit_bytes: self.commit.get(&node.pid).copied().unwrap_or(1_000), label }
    }
}

fn n(pid: u32, ppid: u32, exe: &str, created: Option<u64>) -> ProcNode {
    ProcNode { pid, ppid, exe_name: exe.to_owned(), created }
}

/// 1970-01-01 이후 FILETIME(초 단위로 쉽게)
fn ft(sec: u64) -> Option<u64> {
    Some(116_444_736_000_000_000 + sec * 10_000_000)
}

fn tree(nodes: Vec<ProcNode>) -> ProcessTree {
    ProcessTree::from_nodes(nodes)
}

fn kind<'a>(s: &'a Session, name: &str) -> &'a Kind {
    s.kinds.iter().find(|k| k.name == name).unwrap_or_else(|| panic!("{name} 없음: {:?}", s.kinds))
}

#[test]
fn zero_claude_processes_give_empty_lists() {
    let t = tree(vec![n(1, 0, "explorer.exe", ft(1)), n(2, 1, "node.exe", ft(2))]);
    let fake = Fake::default();
    let r = build(&t, &fake, 5);
    assert_eq!((r.ts_ms, r.claude_process_count, r.sessions.len(), r.duplicates.len()), (5, 0, 0, 0));
    assert!(fake.inspected.borrow().is_empty(), "세션이 없으면 아무 프로세스도 읽지 않는다");
    let v = r.to_value(false);
    assert_eq!(json::to_string(&v), r#"{"claude_process_count":0,"duplicates":[],"masked":false,"sessions":[],"ts_ms":5}"#);
}

#[test]
fn nested_chain_inherits_the_mcp_label_and_two_sessions_share_it() {
    let t = tree(vec![
        n(1, 0, "explorer.exe", ft(1)),
        // 세션 A (오래됨): claude → cmd(npx figma) → node(npx-cli) → cmd(bin) → node(server) + conhost
        n(10, 1, "claude.exe", ft(100)),
        n(11, 10, "cmd.exe", ft(101)),
        n(12, 11, "node.exe", ft(102)),
        n(13, 12, "cmd.exe", ft(103)),
        n(14, 13, "node.exe", ft(104)),
        n(15, 11, "conhost.exe", ft(101)),
        n(16, 10, "bash.exe", ft(105)), // 이름 조각을 읽지 않는 프로그램
        // 세션 B (새것): claude → node(figma 직접)
        n(20, 1, "Claude.EXE", ft(200)),
        n(21, 20, "node.exe", ft(201)),
        n(22, 20, "node.exe", ft(202)), // 이름을 못 뽑음 → 실행 파일 이름
    ]);
    let mut fake = Fake::default();
    fake.cmdline.insert(11, r#"C:\WINDOWS\system32\cmd.exe /d /s /c "npx -y figma-console-mcp@latest""#.into());
    fake.cmdline.insert(12, r#""C:\Program Files\nodejs\node.exe" "C:\Program Files\nodejs\node_modules\npm\bin\npx-cli.js" -y figma-console-mcp@latest"#.into());
    fake.cmdline.insert(13, r#"cmd /d /s /c "set X=1""#.into()); // 못 뽑음 → 물려받음
    fake.cmdline.insert(14, r"node C:\c\_npx\ab\node_modules\figma-console-mcp\dist\index.js".into());
    fake.cmdline.insert(21, "npx -y figma-console-mcp".into());
    fake.cmdline.insert(22, r#"node -e "1""#.into());
    fake.cmdline.insert(16, "bash -c 'secret stuff'".into());
    for (pid, c) in [(10, 500), (11, 10), (12, 40), (13, 10), (14, 300), (15, 5), (16, 7), (20, 200), (21, 100), (22, 50)] {
        fake.commit.insert(pid, c);
    }
    let r = build(&t, &fake, 9);
    assert_eq!(r.claude_process_count, 2);
    assert_eq!(r.sessions.iter().map(|s| s.pid).collect::<Vec<_>>(), [10, 20], "오래된 순");
    let a = &r.sessions[0];
    assert_eq!((a.commit_bytes, a.descendant_count, a.descendant_commit_bytes), (Some(500), 6, 372));
    assert_eq!(a.total_commit_bytes(), 872);
    assert_eq!(a.started_ms, Some(100_000));
    let fig = kind(a, "figma-console-mcp");
    assert_eq!((fig.source, fig.process_count, fig.commit_bytes), (KindSource::Label, 5, 365), "cmd·node·cmd·node·conhost 모두 같은 서버");
    assert_eq!(kind(a, "bash.exe").source, KindSource::Exe);
    assert_eq!(a.kinds[0].name, "figma-console-mcp", "커밋 큰 순");
    let b = &r.sessions[1];
    assert_eq!(kind(b, "figma-console-mcp").process_count, 1);
    assert_eq!(kind(b, "node.exe").source, KindSource::Exe);
    assert_eq!(r.duplicates, vec![Duplicate { label: "figma-console-mcp".into(), process_count: 6, session_count: 2, total_commit_bytes: 465 }]);
    // bash·claude 의 명령줄은 요청하지 않았다
    let asked = fake.asked_label.borrow();
    assert!(!asked.contains(&16) && !asked.contains(&10) && !asked.contains(&20) && !asked.contains(&15), "{asked:?}");
    assert!(!fake.inspected.borrow().contains(&1), "세션 밖 프로세스는 읽지 않는다");
}

#[test]
fn label_under_one_session_only_is_not_a_duplicate() {
    let t = tree(vec![
        n(10, 0, "claude.exe", ft(10)),
        n(11, 10, "node.exe", ft(11)),
        n(12, 10, "node.exe", ft(12)),
        n(20, 0, "claude.exe", ft(20)),
    ]);
    let mut fake = Fake::default();
    fake.cmdline.insert(11, "npx -y tradingview-mcp".into());
    fake.cmdline.insert(12, "npx -y tradingview-mcp".into());
    let r = build(&t, &fake, 0);
    assert_eq!(kind(&r.sessions[0], "tradingview-mcp").process_count, 2);
    assert!(r.duplicates.is_empty(), "한 세션 안의 둘은 중복 알림 대상이 아니다");
    assert!(r.sessions[1].kinds.is_empty());
}

#[test]
fn pid_reuse_orphans_and_unknown_creation_times_are_not_attributed() {
    let t = tree(vec![
        n(10, 0, "claude.exe", ft(100)),
        n(11, 10, "node.exe", ft(50)),   // 세션보다 먼저 생김 → 번호 재사용, 연결 없음
        n(12, 99, "node.exe", ft(150)),  // 부모 없음(고아)
        n(13, 10, "node.exe", None),     // 생성 시각 모름 → Unknown, 귀속하지 않고 센다
        n(14, 13, "node.exe", ft(160)),  // 그 아래도 Unknown 이라 귀속 안 됨
        n(15, 10, "cmd.exe", ft(110)),   // 정상
        n(16, 15, "node.exe", ft(105)),  // 부모(cmd)보다 먼저 생김 → 재사용
        n(17, 15, "node.exe", ft(120)),  // 정상(사슬)
    ]);
    let fake = Fake::default();
    let r = build(&t, &fake, 0);
    let s = &r.sessions[0];
    assert_eq!(s.descendant_count, 2, "{:?}", s.kinds);
    assert_eq!(s.unverified_child_count, 1);
    let seen: BTreeSet<u32> = fake.inspected.borrow().iter().copied().collect();
    assert_eq!(seen, BTreeSet::from([10, 15, 17]));
}

#[test]
fn unreadable_and_gone_descendants() {
    let t = tree(vec![
        n(10, 0, "claude.exe", ft(1)),
        n(11, 10, "node.exe", ft(2)),
        n(12, 11, "node.exe", ft(3)),
        n(13, 10, "cmd.exe", ft(4)),
        n(14, 13, "node.exe", ft(5)),
    ]);
    let mut fake = Fake::default();
    fake.unreadable.insert(11);
    fake.gone.insert(13); // 끝났지만 자식(14)은 아직 트리에 있다 → 자식은 센다
    fake.cmdline.insert(12, "npx -y a-mcp".into());
    fake.commit.insert(12, 70);
    fake.commit.insert(14, 30);
    let r = build(&t, &fake, 0);
    let s = &r.sessions[0];
    assert_eq!((s.descendant_count, s.descendant_unreadable_count, s.descendant_commit_bytes), (3, 1, 100));
    let node = kind(s, "node.exe");
    assert_eq!((node.process_count, node.unreadable_count, node.commit_bytes), (2, 1, 30));
    assert_eq!(kind(s, "a-mcp").commit_bytes, 70);
}

#[test]
fn unreadable_session_body_and_gone_session() {
    let t = tree(vec![n(10, 0, "claude.exe", None), n(20, 0, "claude.exe", ft(5)), n(30, 0, "claude.exe", ft(6))]);
    let mut fake = Fake::default();
    fake.unreadable.insert(10);
    fake.gone.insert(30);
    let r = build(&t, &fake, 0);
    assert_eq!(r.claude_process_count, 3);
    assert_eq!(r.sessions.iter().map(|s| (s.pid, s.commit_bytes, s.started_ms)).collect::<Vec<_>>(), [(20, Some(1_000), Some(5_000)), (10, None, None)], "시작 시각 모름은 뒤");
    let v = r.to_value(false);
    let s = v.get("sessions").unwrap().as_array().unwrap();
    assert!(s[1].get("commit_bytes").unwrap().is_null() && s[1].get("started_ms").unwrap().is_null());
    assert_eq!(s[1].get("total_commit_bytes").unwrap().as_i64(), Some(0));
}

#[test]
fn nested_claude_folds_into_the_outer_session() {
    let t = tree(vec![
        n(10, 0, "claude.exe", ft(1)),
        n(11, 10, "bash.exe", ft(2)),
        n(12, 11, "claude.exe", ft(3)), // `claude -p` 를 도구가 띄움
        n(13, 12, "node.exe", ft(4)),
    ]);
    let mut fake = Fake::default();
    fake.cmdline.insert(13, "npx -y inner-mcp".into());
    fake.cmdline.insert(12, "claude -p \"my private prompt\"".into());
    let r = build(&t, &fake, 0);
    assert_eq!((r.claude_process_count, r.sessions.len()), (2, 1));
    let s = &r.sessions[0];
    assert_eq!((s.nested_claude_count, s.descendant_count), (1, 3));
    assert_eq!(kind(s, "claude.exe").source, KindSource::Exe);
    assert_eq!(kind(s, "inner-mcp").process_count, 1);
    assert!(!fake.asked_label.borrow().contains(&12), "claude.exe 명령줄은 읽지 않는다");
}

#[test]
fn parent_cycles_do_not_loop() {
    // 같은 생성 시각으로 서로를 부모로 적은 두 claude (실제로는 없음) — 끝나기만 하면 된다
    let t = tree(vec![n(10, 11, "claude.exe", ft(1)), n(11, 10, "claude.exe", ft(1)), n(12, 10, "node.exe", ft(2))]);
    let r = build(&t, &Fake::default(), 0);
    assert_eq!(r.claude_process_count, 2);
    assert!(r.sessions.len() <= 2);
}

#[test]
fn presentation_masks_every_name_but_keeps_numbers() {
    let t = tree(vec![
        n(10, 0, "claude.exe", ft(1)),
        n(11, 10, "node.exe", ft(2)),
        n(20, 0, "claude.exe", ft(3)),
        n(21, 20, "node.exe", ft(4)),
        n(22, 20, "git.exe", ft(5)),
    ]);
    let mut fake = Fake::default();
    fake.cmdline.insert(11, "npx -y figma-console-mcp".into());
    fake.cmdline.insert(21, "npx -y figma-console-mcp".into());
    let r = build(&t, &fake, 0);
    let text = json::to_string(&r.to_value(true));
    assert!(!text.contains("figma") && !text.contains("git.exe"), "{text}");
    assert!(text.contains("\"masked\":true") && text.contains(MASK));
    let v = r.to_value(true);
    let d = &v.get("duplicates").unwrap().as_array().unwrap()[0];
    assert_eq!((d.get("session_count").unwrap().as_i64(), d.get("process_count").unwrap().as_i64()), (Some(2), Some(2)));
}

/// 원장 R-042 ③: 비밀이 든 명령줄을 가진 자손이 있어도 응답 JSON 에 비밀 조각·명령줄 원문이 0.
#[test]
fn secrets_in_command_lines_never_reach_the_json() {
    use super::label::tests::{SECRET_NEEDLES, secret_command_lines};
    let lines = secret_command_lines();
    let mut nodes = vec![n(10, 0, "claude.exe", ft(1)), n(20, 0, "claude.exe", ft(2))];
    let mut fake = Fake::default();
    for (i, line) in lines.iter().enumerate() {
        for (session, base) in [(10u32, 100u32), (20, 200)] {
            let pid = base + i as u32;
            nodes.push(n(pid, session, if i % 2 == 0 { "node.exe" } else { "cmd.exe" }, ft(10 + u64::from(pid))));
            fake.cmdline.insert(pid, line.clone());
        }
    }
    let r = build(&tree(nodes), &fake, 0);
    assert!(!r.duplicates.is_empty(), "안전한 이름(figma-developer-mcp 등)은 중복으로 잡힌다");
    let text = json::to_string(&r.to_value(false)).to_ascii_lowercase();
    for needle in SECRET_NEEDLES {
        assert!(!text.contains(needle), "응답에 {needle}: {text}");
    }
    for line in &lines {
        assert!(!text.contains(&line.to_ascii_lowercase()), "명령줄 원문");
        // 명령줄의 공백 들어간 조각(옵션·경로)도 없다
        assert!(!text.contains("--"), "{text}");
        assert!(!text.contains("\\\\") && !text.contains("c:"), "경로 조각: {text}");
    }
    // `Debug` 출력(오류·기록에 쓰일 수 있는 모양)에도 없다
    let dbg = format!("{r:?}").to_ascii_lowercase();
    for needle in SECRET_NEEDLES {
        assert!(!dbg.contains(needle), "Debug 에 {needle}");
    }
}

#[test]
fn filetime_conversion() {
    assert_eq!(filetime_to_unix_ms(116_444_736_000_000_000), Some(0));
    assert_eq!(filetime_to_unix_ms(116_444_736_000_000_000 + 12_345_678), Some(1_234));
    assert_eq!(filetime_to_unix_ms(1), None);
}

#[test]
fn wants_label_is_the_runner_list_only() {
    for yes in ["node.exe", "NODE.EXE", "cmd.exe", "python.exe", "uvx.exe"] {
        assert!(wants_label(yes), "{yes}");
    }
    for no in ["claude.exe", "bash.exe", "git.exe", "powershell.exe", "conhost.exe", "node", ""] {
        assert!(!wants_label(no), "{no}");
    }
}

/// 이 PC 읽기만 — Claude Code 가 없어도 통과(모양만 본다).
#[test]
fn real_machine_snapshot_has_the_documented_shape() {
    let r = snapshot_now().expect("프로세스 목록");
    assert!(r.sessions.len() as i64 <= r.claude_process_count);
    for s in &r.sessions {
        assert!(s.total_commit_bytes() >= s.descendant_commit_bytes);
        assert!(s.descendant_unreadable_count <= s.descendant_count);
        assert_eq!(s.kinds.iter().map(|k| k.process_count).sum::<i64>(), s.descendant_count);
        for k in &s.kinds {
            assert!(k.source == KindSource::Exe || label::check_label(&k.name).as_deref() == Some(k.name.as_str()), "{}", k.name);
        }
    }
    for d in &r.duplicates {
        assert!(d.session_count >= 2 && d.process_count >= d.session_count);
    }
    let v = r.to_value(false);
    for key in ["ts_ms", "masked", "claude_process_count", "sessions", "duplicates"] {
        assert!(v.get(key).is_some(), "{key}");
    }
    // 증거용 요약(숫자와 이미 검사를 통과한 이름만)
    eprintln!(
        "R-042 실측: claude.exe {} · 세션 {} · 중복 {:?}",
        r.claude_process_count,
        r.sessions.len(),
        r.duplicates.iter().map(|d| (d.label.as_str(), d.process_count, d.session_count, d.total_commit_bytes)).collect::<Vec<_>>()
    );
    // 세션별 내역 — 이름 조각을 실제로 뽑았는지(제한 권한 핸들로 명령줄이 읽히는지) 보는 증거. 이름은 위 check_label 을 통과한 것만
    for s in &r.sessions {
        let kinds: Vec<String> = s.kinds.iter().map(|k| format!("{}({:?})x{}", k.name, k.source, k.process_count)).collect();
        eprintln!("R-042 세션: 자식 {} · 못 읽음 {} · 미확인 {} · {}", s.descendant_count, s.descendant_unreadable_count, s.unverified_child_count, kinds.join(", "));
    }
}
