//! 프로세스 트리 스냅샷 — PID·부모 PID·**생성 시각**·이름 (U-41).
//!
//! 공식 문서 대조 (2026-11-09, MicrosoftDocs/sdk-api 원문, R0 S-10 행 12a 재확인):
//! - `PROCESSENTRY32W.th32ParentProcessID` = "The identifier of the process that created this process
//!   (its parent process)". 부모가 끝난 뒤 그 번호가 다른 프로세스에 다시 쓰일 수 있다는 점은 문서에
//!   없으므로 생성 시각으로 가린다.
//! - `GetProcessTimes` 의 `lpCreationTime` = 프로세스 생성 시각(1601 기준 100ns FILETIME).
//!   `PROCESS_QUERY_LIMITED_INFORMATION` 핸들로 충분(S-10 실측).
//!
//! 부모-자식 연결 규칙 ([`Link`]):
//! - 부모 번호의 프로세스가 스냅샷에 있고, 둘의 생성 시각을 모두 읽었고, **부모 생성 시각 ≤ 자식
//!   생성 시각**이면 `Verified`. 같은 시각은 연결로 본다(FILETIME 해상도 안에서 갈 수 없고, 연결로
//!   보는 쪽이 보호가 넓어지는 안전한 쪽이다).
//! - 부모가 자식보다 늦게 생겼으면 그 번호는 재사용된 것 → 연결 없음(`None`, 진짜 부모는 이미 끝남).
//! - 부모 번호의 프로세스가 없으면 고아 → `None`.
//! - 어느 한쪽 생성 시각을 못 읽으면 `Unknown` — 판정 단계에서 그 연결이 결론을 바꿀 수 있을 때만
//!   "판정 실패 = 보호" 로 간다.

use crate::collector::os::{OsError, OwnedHandle, filetime_u64};
use crate::collector::processes;
use std::collections::{BTreeMap, BTreeSet};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

/// 스냅샷의 한 프로세스.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcNode {
    pub pid: u32,
    pub ppid: u32,
    /// 실행 파일 이름 (경로 아님)
    pub exe_name: String,
    /// 생성 시각 FILETIME. 열 수 없는 프로세스(다른 사용자·관리자·보호 프로세스)는 `None`.
    pub created: Option<u64>,
}

/// 자식 → 부모 연결 상태.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Verified(u32),
    /// 부모 번호의 프로세스는 있지만 생성 시각을 비교할 수 없음
    Unknown(u32),
    /// 부모 없음(고아·번호 재사용·자기 자신)
    None,
}

/// 한 시점의 프로세스 트리.
#[derive(Clone, Debug, Default)]
pub struct ProcessTree {
    nodes: BTreeMap<u32, ProcNode>,
    /// 부모 번호 → 그 번호를 부모로 적은 프로세스들 (연결 검증 전)
    by_ppid: BTreeMap<u32, Vec<u32>>,
}

impl ProcessTree {
    pub fn from_nodes(nodes: impl IntoIterator<Item = ProcNode>) -> ProcessTree {
        let mut tree = ProcessTree::default();
        for n in nodes {
            tree.by_ppid.entry(n.ppid).or_default().push(n.pid);
            tree.nodes.insert(n.pid, n);
        }
        tree
    }

    /// 지금 프로세스 트리를 읽는다. 목록(Toolhelp) 자체가 실패하면 `Err` — 판정은 전부 보호가 된다.
    pub fn capture() -> Result<ProcessTree, OsError> {
        let raw = processes::enumerate()?;
        Ok(ProcessTree::from_nodes(raw.into_iter().map(|p| ProcNode {
            created: creation_time(p.pid),
            pid: p.pid,
            ppid: p.ppid,
            exe_name: p.exe_name,
        })))
    }

    pub fn get(&self, pid: u32) -> Option<&ProcNode> {
        self.nodes.get(&pid)
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn nodes(&self) -> impl Iterator<Item = &ProcNode> {
        self.nodes.values()
    }

    /// (pid, 부모 pid) — R1 `ProtectionContext::parent_of` 호환용 (검증 전 값).
    pub fn raw_parent_pairs(&self) -> Vec<(u32, u32)> {
        self.nodes.values().map(|n| (n.pid, n.ppid)).collect()
    }

    /// `pid` 의 부모 연결.
    pub fn parent_link(&self, pid: u32) -> Link {
        let Some(child) = self.nodes.get(&pid) else { return Link::None };
        if child.ppid == child.pid {
            return Link::None;
        }
        let Some(parent) = self.nodes.get(&child.ppid) else { return Link::None };
        match (parent.created, child.created) {
            (Some(p), Some(c)) if p <= c => Link::Verified(parent.pid),
            (Some(_), Some(_)) => Link::None,
            _ => Link::Unknown(parent.pid),
        }
    }

    /// 부모 번호로 적힌 프로세스들 (검증 전).
    pub fn claimed_children(&self, pid: u32) -> &[u32] {
        self.by_ppid.get(&pid).map(Vec::as_slice).unwrap_or(&[])
    }

    /// 검증 없이 부모 번호만 따라 올라간 조상들 (Unknown 연결이 결론을 바꿀 수 있는지 볼 때만 쓴다).
    pub fn naive_ancestors(&self, pid: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::from([pid]);
        let mut cur = pid;
        while let Some(n) = self.nodes.get(&cur) {
            if !seen.insert(n.ppid) || !self.nodes.contains_key(&n.ppid) {
                break;
            }
            out.push(n.ppid);
            cur = n.ppid;
        }
        out
    }

    /// 검증 없이 부모 번호만 따라 내려간 자손들.
    pub fn naive_descendants(&self, pid: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::from([pid]);
        let mut stack = vec![pid];
        while let Some(cur) = stack.pop() {
            for &c in self.claimed_children(cur) {
                if seen.insert(c) {
                    out.push(c);
                    stack.push(c);
                }
            }
        }
        out
    }
}

/// 프로세스 생성 시각 (FILETIME). 열 수 없거나 이미 끝났으면 `None`. 읽기 전용 호출만 한다.
pub fn creation_time(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None; // 유휴 프로세스 — 열 수 없다
    }
    // SAFETY: 인자는 상수·번호, 반환 핸들은 OwnedHandle 이 닫는다.
    let handle = OwnedHandle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    let (mut created, mut exited, mut kernel, mut user) =
        (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: 네 FILETIME 은 유효한 출력 자리, 핸들은 유효.
    unsafe { GetProcessTimes(handle.0, &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
    let c = filetime_u64(created);
    (c != 0).then_some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(pid: u32, ppid: u32, created: Option<u64>) -> ProcNode {
        ProcNode { pid, ppid, exe_name: format!("p{pid}.exe"), created }
    }

    #[test]
    fn link_rules() {
        let t = ProcessTree::from_nodes([
            n(10, 1, Some(100)),
            n(11, 10, Some(150)),  // 정상 자식
            n(12, 10, Some(50)),   // 부모보다 먼저 생김 → 번호 재사용, 연결 없음
            n(13, 99, Some(200)),  // 부모 없음(고아)
            n(14, 15, Some(300)),  // 부모 생성 시각 모름
            n(15, 1, None),
            n(16, 10, Some(100)),  // 같은 시각 → 연결로 본다
            n(17, 17, Some(1)),    // 자기 자신
        ]);
        assert_eq!(t.parent_link(11), Link::Verified(10));
        assert_eq!(t.parent_link(12), Link::None);
        assert_eq!(t.parent_link(13), Link::None);
        assert_eq!(t.parent_link(14), Link::Unknown(15));
        assert_eq!(t.parent_link(16), Link::Verified(10));
        assert_eq!(t.parent_link(17), Link::None);
        assert_eq!(t.parent_link(999), Link::None);
    }

    #[test]
    fn naive_walks_stop_on_cycles() {
        let t = ProcessTree::from_nodes([n(1, 2, None), n(2, 1, None), n(3, 1, None)]);
        assert_eq!(t.naive_ancestors(3), vec![1, 2]);
        let mut d = t.naive_descendants(1);
        d.sort();
        assert_eq!(d, vec![2, 3]);
    }

    #[test]
    fn capture_finds_self_with_creation_time() {
        let t = ProcessTree::capture().unwrap();
        let me = t.get(std::process::id()).expect("자기 프로세스가 스냅샷에 있어야 함");
        assert!(me.created.is_some(), "자기 프로세스 생성 시각은 읽혀야 함");
        assert_eq!(me.created, creation_time(std::process::id()));
    }
}
