//! Claude Code 세션 묶음 보기 (원장 R-042 — 읽기 전용). `claude.exe` 하나 = 세션 하나: 본체 커밋 차지·시작 시각·그 세션이 띄운
//! 자손 프로세스(검증된 부모-자식 연결만)를 종류별로 묶고, 같은 MCP 서버 이름이 **두 세션 이상**에 따로 떠 있으면 중복 목록에 올린다.
//!
//! # 규칙
//! - 자손 귀속은 [`crate::protect::tree`] 의 [`Link::Verified`] 만 따른다(생성 시각으로 번호 재사용을 거른 연결). `Unknown` 연결은 귀속하지
//!   않고 세션마다 `unverified_child_count` 로 세기만 한다(추측 0). 고아·번호 재사용(`Link::None`)은 어디에도 붙지 않는다.
//! - `claude.exe` 안에 또 `claude.exe` 가 있으면(검증된 조상에 `claude.exe` 가 있음) 따로 세션을 만들지 않고 바깥 세션의 자손으로 센다
//!   (`nested_claude_count`). 전체 `claude.exe` 수는 `claude_process_count`.
//! - 종류 이름 = 그 프로세스 명령줄에서 뽑은 이름 조각([`label`]) → 없으면 가장 가까운 조상(세션 본체 아래)의 이름 조각을 물려받음 →
//!   그것도 없으면 실행 파일 이름(소문자). 명령줄은 **실행기 프로그램**([`LABEL_EXES`] — node·cmd·python·uv·bun·deno)만 읽는다.
//!   `claude.exe` 자신의 명령줄(프롬프트가 들 수 있다)과 그 밖의 프로그램(bash·git 등)의 명령줄은 읽지 않는다.
//! - 이름 조각 외에 명령줄의 어떤 글자도 이 모듈 밖으로 나가지 않는다(저장·기록·IPC 0 — [`os`] 머리말).
//! - 아무것도 끄거나 바꾸지 않는다. 열기 권한은 `PROCESS_QUERY_LIMITED_INFORMATION` 하나(관리자 불필요).
//! - 발표 모드(F-01.15)면 응답의 모든 이름(종류·중복)을 `●●●` 로 가린다(개수·바이트는 그대로) — `processes.top` 과 같은 규칙.

pub mod label;
mod os;

pub use os::SystemProbe;

use crate::collector::os::OsError;
use crate::json::Value;
use crate::protect::tree::{Link, ProcNode, ProcessTree};
use std::collections::{BTreeMap, BTreeSet};

/// 세션 본체 실행 파일 이름(대소문자 무시).
pub const CLAUDE_EXE: &str = "claude.exe";
/// 명령줄에서 이름 조각을 읽는 실행 파일(대소문자 무시). 이 밖의 프로그램은 명령줄을 열지 않는다.
pub const LABEL_EXES: [&str; 10] =
    ["node.exe", "cmd.exe", "python.exe", "python3.exe", "pythonw.exe", "py.exe", "uv.exe", "uvx.exe", "bun.exe", "deno.exe"];
/// 발표 모드에서 이름 대신 보이는 글자.
pub const MASK: &str = "●●●";

/// 한 프로세스를 읽은 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inspected {
    /// 커밋 차지(바이트)와, 요청했을 때만 이름 조각
    Read { commit_bytes: i64, label: Option<String> },
    /// 열 수 없음(다른 사용자·보호 프로세스·생성 시각을 확인할 수 없음)
    Unreadable,
    /// 이미 끝났거나 번호가 다른 프로세스에 다시 쓰임 — 세지 않는다
    Gone,
}

/// 프로세스를 읽는 쪽(운영 = [`SystemProbe`], 시험 = 가짜). `want_label` 이 거짓이면 명령줄을 읽지 않아야 한다.
pub trait SessionProbe {
    fn inspect(&self, node: &ProcNode, want_label: bool) -> Inspected;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum KindSource {
    /// 명령줄에서 뽑은(또는 물려받은) 이름 조각
    Label,
    /// 실행 파일 이름
    Exe,
}

impl KindSource {
    pub fn as_str(self) -> &'static str {
        match self {
            KindSource::Label => "label",
            KindSource::Exe => "exe",
        }
    }
}

/// 한 세션 안의 종류 하나.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kind {
    pub name: String,
    pub source: KindSource,
    /// 읽은 것 + 읽을 수 없는 것
    pub process_count: i64,
    /// 읽은 것의 커밋 합
    pub commit_bytes: i64,
    pub unreadable_count: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub pid: u32,
    /// Unix 밀리초 (생성 시각을 못 읽었으면 `None`)
    pub started_ms: Option<i64>,
    /// 본체 커밋 차지 (읽을 수 없으면 `None`)
    pub commit_bytes: Option<i64>,
    pub descendant_count: i64,
    pub descendant_commit_bytes: i64,
    pub descendant_unreadable_count: i64,
    /// 이 세션(본체·자손)을 부모로 적었지만 생성 시각을 비교할 수 없어 귀속하지 않은 프로세스 수
    pub unverified_child_count: i64,
    pub nested_claude_count: i64,
    /// 커밋 큰 순, 같으면 이름 순
    pub kinds: Vec<Kind>,
}

impl Session {
    pub fn total_commit_bytes(&self) -> i64 {
        self.commit_bytes.unwrap_or(0).max(0).saturating_add(self.descendant_commit_bytes)
    }
}

/// 같은 이름 조각이 두 세션 이상에 따로 떠 있음.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Duplicate {
    pub label: String,
    pub process_count: i64,
    pub session_count: i64,
    pub total_commit_bytes: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaudeSessions {
    pub ts_ms: i64,
    /// 스냅샷에 있던 `claude.exe` 전체 수(안쪽 세션 포함)
    pub claude_process_count: i64,
    /// 시작 시각 오래된 순(모르면 뒤), 같으면 번호 순
    pub sessions: Vec<Session>,
    /// 합계 큰 순, 같으면 이름 순
    pub duplicates: Vec<Duplicate>,
}

/// 이름 조각을 읽을 실행 파일인가.
pub fn wants_label(exe_name: &str) -> bool {
    LABEL_EXES.iter().any(|e| exe_name.eq_ignore_ascii_case(e))
}

fn is_claude(n: &ProcNode) -> bool {
    n.exe_name.eq_ignore_ascii_case(CLAUDE_EXE)
}

/// 검증된 부모를 따라 올라가며 `claude.exe` 가 있는가(고리는 멈춘다).
fn has_claude_ancestor(tree: &ProcessTree, pid: u32) -> bool {
    let mut seen = BTreeSet::from([pid]);
    let mut cur = pid;
    while let Link::Verified(p) = tree.parent_link(cur) {
        if !seen.insert(p) {
            return false;
        }
        if tree.get(p).is_some_and(is_claude) {
            return true;
        }
        cur = p;
    }
    false
}

/// FILETIME(1601 기준 100ns) → Unix 밀리초. 1970 이전이면 `None`.
pub fn filetime_to_unix_ms(ft: u64) -> Option<i64> {
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
    ft.checked_sub(EPOCH_DIFF_100NS).and_then(|d| i64::try_from(d / 10_000).ok())
}

struct KindAcc {
    process_count: i64,
    commit_bytes: i64,
    unreadable_count: i64,
}

struct DupAcc {
    sessions: BTreeSet<u32>,
    process_count: i64,
    commit_bytes: i64,
}

/// 순수 묶음 — 트리와 읽는 쪽만 받는다(시험은 가짜 트리·가짜 읽기).
pub fn build(tree: &ProcessTree, probe: &dyn SessionProbe, ts_ms: i64) -> ClaudeSessions {
    let mut kids: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    let mut unknown: BTreeMap<u32, i64> = BTreeMap::new();
    for n in tree.nodes() {
        match tree.parent_link(n.pid) {
            Link::Verified(p) => kids.entry(p).or_default().push(n.pid),
            Link::Unknown(p) => *unknown.entry(p).or_default() += 1,
            Link::None => {}
        }
    }
    let claude_process_count = tree.nodes().filter(|n| is_claude(n)).count() as i64;
    let roots: Vec<&ProcNode> = tree.nodes().filter(|n| is_claude(n) && !has_claude_ancestor(tree, n.pid)).collect();
    let root_pids: BTreeSet<u32> = roots.iter().map(|n| n.pid).collect();

    let mut dups: BTreeMap<String, DupAcc> = BTreeMap::new();
    let mut sessions = Vec::with_capacity(roots.len());
    for root in roots {
        let commit_bytes = match probe.inspect(root, false) {
            Inspected::Gone => continue,
            Inspected::Unreadable => None,
            Inspected::Read { commit_bytes, .. } => Some(commit_bytes.max(0)),
        };
        let mut s = Session {
            pid: root.pid,
            started_ms: root.created.and_then(filetime_to_unix_ms),
            commit_bytes,
            descendant_count: 0,
            descendant_commit_bytes: 0,
            descendant_unreadable_count: 0,
            unverified_child_count: unknown.get(&root.pid).copied().unwrap_or(0),
            nested_claude_count: 0,
            kinds: Vec::new(),
        };
        let mut kinds: BTreeMap<(KindSource, String), KindAcc> = BTreeMap::new();
        let mut seen = BTreeSet::from([root.pid]);
        // (pid, 물려받은 이름 조각)
        let mut stack: Vec<(u32, Option<String>)> = vec![(root.pid, None)];
        while let Some((pid, inherited)) = stack.pop() {
            for &c in kids.get(&pid).map(Vec::as_slice).unwrap_or(&[]) {
                if root_pids.contains(&c) || !seen.insert(c) {
                    continue;
                }
                let Some(node) = tree.get(c) else { continue };
                s.unverified_child_count += unknown.get(&c).copied().unwrap_or(0);
                let nested = is_claude(node);
                // 안쪽 claude.exe 는 명령줄을 읽지 않고, 그 아래로 바깥 이름 조각을 물려주지 않는다
                let read = probe.inspect(node, !nested && wants_label(&node.exe_name));
                let own = match &read {
                    Inspected::Read { label: Some(l), .. } if !nested => Some(l.clone()),
                    _ => None,
                };
                let label = if nested { None } else { own.or_else(|| inherited.clone()) };
                stack.push((c, label.clone()));
                let (commit, unreadable) = match read {
                    Inspected::Gone => continue,
                    Inspected::Unreadable => (0, 1),
                    Inspected::Read { commit_bytes, .. } => (commit_bytes.max(0), 0),
                };
                s.descendant_count += 1;
                s.descendant_commit_bytes = s.descendant_commit_bytes.saturating_add(commit);
                s.descendant_unreadable_count += unreadable;
                s.nested_claude_count += i64::from(nested);
                let key = match &label {
                    Some(l) => (KindSource::Label, l.clone()),
                    None => (KindSource::Exe, node.exe_name.to_lowercase()),
                };
                let k = kinds.entry(key).or_insert(KindAcc { process_count: 0, commit_bytes: 0, unreadable_count: 0 });
                k.process_count += 1;
                k.commit_bytes = k.commit_bytes.saturating_add(commit);
                k.unreadable_count += unreadable;
                if let Some(l) = label {
                    let d = dups.entry(l).or_insert(DupAcc { sessions: BTreeSet::new(), process_count: 0, commit_bytes: 0 });
                    d.sessions.insert(root.pid);
                    d.process_count += 1;
                    d.commit_bytes = d.commit_bytes.saturating_add(commit);
                }
            }
        }
        s.kinds = kinds
            .into_iter()
            .map(|((source, name), a)| Kind {
                name,
                source,
                process_count: a.process_count,
                commit_bytes: a.commit_bytes,
                unreadable_count: a.unreadable_count,
            })
            .collect();
        s.kinds.sort_by(|a, b| b.commit_bytes.cmp(&a.commit_bytes).then_with(|| a.source.cmp(&b.source)).then_with(|| a.name.cmp(&b.name)));
        sessions.push(s);
    }
    sessions.sort_by(|a, b| match (a.started_ms, b.started_ms) {
        (Some(x), Some(y)) => x.cmp(&y).then(a.pid.cmp(&b.pid)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.pid.cmp(&b.pid),
    });
    let mut duplicates: Vec<Duplicate> = dups
        .into_iter()
        .filter(|(_, d)| d.sessions.len() >= 2)
        .map(|(label, d)| Duplicate {
            label,
            process_count: d.process_count,
            session_count: d.sessions.len() as i64,
            total_commit_bytes: d.commit_bytes,
        })
        .collect();
    duplicates.sort_by(|a, b| b.total_commit_bytes.cmp(&a.total_commit_bytes).then_with(|| a.label.cmp(&b.label)));
    ClaudeSessions { ts_ms, claude_process_count, sessions, duplicates }
}

impl ClaudeSessions {
    /// IF-09 `memory.claude_sessions` 응답 `ok` (모양은 `ipc/memory.rs` 머리말 표). `masked` = 발표 모드 — 이름을 [`MASK`] 로.
    pub fn to_value(&self, masked: bool) -> Value {
        let name = |s: &str| Value::from(if masked { MASK } else { s });
        let sessions = self
            .sessions
            .iter()
            .map(|s| {
                let kinds = s
                    .kinds
                    .iter()
                    .map(|k| {
                        Value::object([
                            ("name", name(&k.name)),
                            ("source", Value::from(k.source.as_str())),
                            ("process_count", Value::from(k.process_count)),
                            ("commit_bytes", Value::from(k.commit_bytes)),
                            ("unreadable_count", Value::from(k.unreadable_count)),
                        ])
                    })
                    .collect::<Vec<_>>();
                Value::object([
                    ("pid", Value::from(s.pid)),
                    ("started_ms", Value::from(s.started_ms)),
                    ("commit_bytes", Value::from(s.commit_bytes)),
                    ("total_commit_bytes", Value::from(s.total_commit_bytes())),
                    ("descendant_count", Value::from(s.descendant_count)),
                    ("descendant_commit_bytes", Value::from(s.descendant_commit_bytes)),
                    ("descendant_unreadable_count", Value::from(s.descendant_unreadable_count)),
                    ("unverified_child_count", Value::from(s.unverified_child_count)),
                    ("nested_claude_count", Value::from(s.nested_claude_count)),
                    ("kinds", Value::from(kinds)),
                ])
            })
            .collect::<Vec<_>>();
        let duplicates = self
            .duplicates
            .iter()
            .map(|d| {
                Value::object([
                    ("label", name(&d.label)),
                    ("process_count", Value::from(d.process_count)),
                    ("session_count", Value::from(d.session_count)),
                    ("total_commit_bytes", Value::from(d.total_commit_bytes)),
                ])
            })
            .collect::<Vec<_>>();
        Value::object([
            ("ts_ms", Value::from(self.ts_ms)),
            ("masked", Value::from(masked)),
            ("claude_process_count", Value::from(self.claude_process_count)),
            ("sessions", Value::from(sessions)),
            ("duplicates", Value::from(duplicates)),
        ])
    }
}

/// 지금 이 PC 를 한 번 읽는다(읽기 전용). 프로세스 목록 자체를 못 읽으면 `Err`.
pub fn snapshot_now() -> Result<ClaudeSessions, OsError> {
    let tree = ProcessTree::capture()?;
    Ok(build(&tree, &SystemProbe, crate::now_ms()))
}

#[cfg(test)]
#[path = "sessions/tests.rs"]
mod tests;
