//! 판정 본체 — OS 를 부르지 않는다(입력은 [`ProtectionContext`] 스냅샷뿐). 순수 함수라 시험이 트리를
//! 손으로 만들어 모든 갈래를 반증한다.
//!
//! 순서 (먼저 걸린 것이 이유가 된다):
//! 1. 스냅샷 없음·사용자 목록 깨짐 → 판정 실패(보호)
//! 2. 대상 확인: 스냅샷에 그 PID 가 있고, 이름이 같고, **생성 시각이 호출자가 준 값과 같아야** 한다.
//!    다르면 고른 뒤 번호가 재사용된 것 → 판정 실패(보호). 생성 시각을 못 읽는 프로세스(다른 사용자·
//!    관리자)도 판정 실패(보호) — 어차피 다룰 수 없다.
//! 3. 대상 자신: pcdeck 자신 → 시스템·보안 → 모드 트리거 → ⓐ 이름 → 사용자 추가 이름
//! 4. 대상 자신의 ⓑ 행동: 카메라 → 오디오 캡처 → (작업 집합 줄이기·원격 요청만) 소리 재생.
//!    갈래가 `Failed`/`NotRun` 이면 판정 실패(보호), `Unavailable` 이면 건너뜀(F-18.10 경고가 대신).
//! 5. 관계: 조상 중 "뿌리"가 있으면 자식 보호, 자손 중 뿌리가 있으면 부모 보호. 뿌리 = pcdeck 자신·
//!    ⓐ 이름·사용자 이름·카메라·오디오 캡처. (시스템 이름은 뿌리가 아니다 — explorer 의 자식은 사용자가
//!    시작 메뉴로 연 모든 앱이다. 소리 재생도 뿌리가 아니다 — 03 은 "브라우저의 오디오 프로세스" 자체만
//!    ①에서 뺀다.) 검증 못 한 연결(`Link::Unknown`)은 그 너머에 뿌리가 있을 때만 판정 실패(보호).

use super::behavior::{BranchHit, Probe};
use super::table::{self, NameCategory};
use super::tree::{Link, ProcessTree};
use super::{ProcessIdentity, ProtectAction, ProtectDetail, ProtectReason, ProtectionContext};
use std::collections::BTreeSet;

pub(crate) fn decide(target: &ProcessIdentity, action: ProtectAction, ctx: &ProtectionContext) -> Result<(), ProtectDetail> {
    let fail = |note: &str| Err(ProtectDetail::failed(note));

    let Some(tree) = ctx.tree.as_ref() else { return fail("no process snapshot") };
    if let Some(e) = &ctx.user_list_error {
        return Err(ProtectDetail::failed(&format!("could not read the user protected list: {e}")));
    }

    // 2. 대상 확인
    let Some(node) = tree.get(target.pid) else { return fail("target process not in the snapshot (ended or unreadable)") };
    if table::normalize(&node.exe_name) != table::normalize(&target.exe_name) {
        return fail("target name differs from the snapshot (pid reused)");
    }
    let Some(node_created) = node.created else { return fail("could not read the target creation time (other user or elevated process)") };
    match target.created_filetime {
        Some(c) if c == node_created => {}
        Some(_) => return fail("target creation time differs from the snapshot (pid reused)"),
        None => return fail("caller did not give the target creation time"),
    }

    // 3. 대상 자신의 이름
    if ctx.self_pid == Some(target.pid) {
        return Err(ProtectDetail::new(ProtectReason::SelfProcess));
    }
    if table::is_system_name(&node.exe_name) {
        return Err(ProtectDetail::new(ProtectReason::SystemProcess));
    }
    let name = table::normalize(&node.exe_name);
    if ctx.trigger_names.iter().any(|t| table::normalize(t) == name) {
        return Err(ProtectDetail::new(ProtectReason::TriggerProgram));
    }
    if let Some(cat) = table::work_link_category(&node.exe_name) {
        return Err(ProtectDetail { category: Some(cat), ..ProtectDetail::new(ProtectReason::BuiltinName) });
    }
    if ctx.user_names.iter().any(|u| table::normalize(u) == name) {
        return Err(ProtectDetail::new(ProtectReason::UserName));
    }

    // 4. 대상 자신의 행동
    for (probe, reason) in behavior_branches(ctx, action) {
        match probe.hit(target.pid) {
            BranchHit::Yes => return Err(ProtectDetail::new(reason)),
            BranchHit::Unknown => {
                let why = probe.problem().unwrap_or("probe failed");
                return Err(ProtectDetail::failed(&format!("{} probe failed: {why}", reason.code())));
            }
            BranchHit::No | BranchHit::Unavailable => {}
        }
    }

    // 5. 관계
    let roots = Roots::new(ctx, tree);
    relation(target.pid, tree, &roots)
}

/// 용도에 걸리는 ⓑ 갈래.
fn behavior_branches(ctx: &ProtectionContext, action: ProtectAction) -> Vec<(&Probe, ProtectReason)> {
    let b = &ctx.behavior;
    let mut v = vec![(&b.camera, ProtectReason::MicOrCamera), (&b.audio_capture, ProtectReason::AudioCapture)];
    if action.includes_playback() {
        v.push((&b.audio_playback, ProtectReason::AudioPlayback));
    }
    v
}

/// 관계 판정의 뿌리 (자식·부모로 보호가 번지는 프로세스).
struct Roots<'a> {
    ctx: &'a ProtectionContext,
    tree: &'a ProcessTree,
    behavior: BTreeSet<u32>,
}

impl<'a> Roots<'a> {
    fn new(ctx: &'a ProtectionContext, tree: &'a ProcessTree) -> Roots<'a> {
        let mut behavior = BTreeSet::new();
        for p in [&ctx.behavior.camera, &ctx.behavior.audio_capture] {
            if let Some(s) = p.pids() {
                behavior.extend(s.iter().copied());
            }
        }
        Roots { ctx, tree, behavior }
    }

    /// 뿌리면 (이유 범주, 이름).
    fn root(&self, pid: u32) -> Option<(Option<NameCategory>, String)> {
        let node = self.tree.get(pid)?;
        if self.ctx.self_pid == Some(pid) || self.behavior.contains(&pid) {
            return Some((None, node.exe_name.clone()));
        }
        if let Some(cat) = table::work_link_category(&node.exe_name) {
            return Some((Some(cat), node.exe_name.clone()));
        }
        let name = table::normalize(&node.exe_name);
        if self.ctx.user_names.iter().any(|u| table::normalize(u) == name) {
            return Some((None, node.exe_name.clone()));
        }
        None
    }

    fn any_root(&self, pids: impl IntoIterator<Item = u32>) -> bool {
        pids.into_iter().any(|p| self.root(p).is_some())
    }
}

fn relation(pid: u32, tree: &ProcessTree, roots: &Roots<'_>) -> Result<(), ProtectDetail> {
    // 조상 방향: 가장 가까운 뿌리 조상
    let mut seen = BTreeSet::from([pid]);
    let mut cur = pid;
    loop {
        match tree.parent_link(cur) {
            Link::Verified(p) => {
                if !seen.insert(p) {
                    break;
                }
                if let Some((cat, name)) = roots.root(p) {
                    return Err(ProtectDetail::related(ProtectReason::ChildOfProtected, cat, p, name));
                }
                cur = p;
            }
            Link::Unknown(p) => {
                if roots.root(p).is_some() || roots.any_root(tree.naive_ancestors(p)) {
                    return Err(ProtectDetail::failed("parent link unknown and a protected target is above it"));
                }
                break;
            }
            Link::None => break,
        }
    }

    // 자손 방향: 너비 우선(가까운 뿌리를 이유로)
    let mut seen = BTreeSet::from([pid]);
    let mut queue = std::collections::VecDeque::from([pid]);
    while let Some(cur) = queue.pop_front() {
        for &c in tree.claimed_children(cur) {
            if !seen.insert(c) {
                continue;
            }
            match tree.parent_link(c) {
                Link::Verified(p) if p == cur => {
                    if let Some((cat, name)) = roots.root(c) {
                        return Err(ProtectDetail::related(ProtectReason::ParentOfProtected, cat, c, name));
                    }
                    queue.push_back(c);
                }
                Link::Unknown(_) => {
                    if roots.root(c).is_some() || roots.any_root(tree.naive_descendants(c)) {
                        return Err(ProtectDetail::failed("child link unknown and a protected target is below it"));
                    }
                }
                // 자식보다 늦게 생긴 "부모" = 번호 재사용 — 진짜 자식이 아님
                _ => {}
            }
        }
    }
    Ok(())
}
