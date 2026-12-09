//! 일괄 최적화 ① 의 대상 고르기 (F-18.3, 03 §3.3.1 "소리를 내는 중"·관계 행, R2c-T2) — **읽기만** 한다.
//!
//! 대상 = 아래를 모두 통과한 프로세스. 앞에서 걸린 이유로 센다(미리보기의 "제외 이유별 개수").
//!
//! | 순서 | 조건 | 걸리면 |
//! |---|---|---|
//! | 1 | 열어 읽을 수 있고 생성 시각을 안다 | 세지 않음 — 다른 사용자·보호된 시스템 프로세스(애초에 대상 범위 밖) |
//! | 2 | pcdeck 자신이 아니다 | 보호 |
//! | 3 | 현재 사용자 소유(`ModeOs::same_user`) | 다른 사용자 = 세지 않음, 확인 못 함 = 권한 |
//! | 4 | 보호 판정 통과(`ProtectAction::TrimWorkingSet` — 이름·행동·자식·**부모**·판정 실패) | 소리 재생 = 소리, 그 밖 = 보호 |
//! | 5 | 사용자의 앞 창 프로세스·그 자손이 아니다 | 앞 창 (앞 창 판정 실패면 모두 여기 — fail-closed) |
//! | 6 | 줄이기와 같은 권한으로 작업 집합을 읽을 수 있다 | 권한 + 거부 행(`elevated_process`/`access_denied`) |
//!
//! **앞 창**: [일괄 최적화] 는 pcdeck 의 창에서 누르므로 그 순간의 앞 창은 대개 pcdeck 자신이다. 그래서 Z 순서로
//! pcdeck(자신과 그 자손 — WebView2 등) 의 창을 건너뛴 첫 창을 "사용자의 앞 창" 으로 본다. 그 프로세스의 **자손도**
//! 뺀다(브라우저·IDE 의 탭·도구 프로세스는 본체의 자식이다 — 지금 쓰는 앱을 느리게 하지 않게, 03 보다 넓게 보호).

use super::super::judge::{JudgeOutcome, JudgeSnapshot};
use super::super::os::{ActFail, ModeOs, ProcInfo};
use super::super::types::reason;
use crate::protect::{ProtectAction, ProtectReason};
use std::collections::{BTreeSet, VecDeque};

/// 줄일 대상 한 개(계획 때 값).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrimTarget {
    pub pid: u32,
    pub created: u64,
    pub exe_name: String,
    pub working_set_bytes: i64,
}

/// 줄이려 했지만 열 수 없는 대상 — `refused` 행으로 기록된다(F-18.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrimRefusal {
    pub pid: u32,
    pub created: u64,
    pub exe_name: String,
    pub reason: &'static str,
}

/// 제외 이유별 개수 (F-18.1 미리보기).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Excluded {
    /// 보호 목록(이름·행동·자식·부모·판정 실패)·pcdeck 자신
    pub protected: u32,
    /// 사용자의 앞 창(과 그 자손) 또는 앞 창 판정 실패
    pub foreground: u32,
    /// 지금 소리를 내는 중
    pub playback: u32,
    /// 소유자 확인 못 함 또는 줄이기 권한 없음(관리자 프로세스 등)
    pub permission: u32,
}

/// ① 의 계획.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrimPlan {
    pub targets: Vec<TrimTarget>,
    pub refused: Vec<TrimRefusal>,
    pub excluded: Excluded,
    /// 앞 창을 판정하지 못했다(모든 후보가 "앞 창" 으로 빠짐)
    pub foreground_unknown: bool,
}

impl TrimPlan {
    /// 대상들의 작업 집합 합.
    pub fn working_set_total(&self) -> i64 {
        self.targets.iter().map(|t| t.working_set_bytes).sum()
    }

    /// 기록할 행이 하나도 없다.
    pub fn is_empty(&self) -> bool {
        self.targets.is_empty() && self.refused.is_empty()
    }
}

/// `root` 의 자손(번호). `verified_only` = 부모보다 늦게 생긴 자식만(번호 재사용 연결을 믿지 않음). 거짓이면 생성 시각을
/// 모르는 연결도 따라간다(보호를 넓히는 쪽에서만 쓴다).
fn descendants(procs: &[ProcInfo], root: u32, verified_only: bool) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    let mut queue = VecDeque::from([root]);
    while let Some(cur) = queue.pop_front() {
        let parent_created = procs.iter().find(|p| p.pid == cur).and_then(|p| p.created);
        for c in procs.iter().filter(|p| p.ppid == cur && p.pid != cur && p.pid != root) {
            let linked = match (parent_created, c.created) {
                (Some(pc), Some(cc)) => cc >= pc,
                _ => !verified_only,
            };
            if linked && out.insert(c.pid) {
                queue.push_back(c.pid);
            }
        }
    }
    out
}

/// 사용자의 앞 창 프로세스와 그 자손. `front` = Z 순서의 창 프로세스 번호(앞 창부터). pcdeck 자신(과 확인된 자손)의
/// 창은 건너뛴다. pcdeck 밖의 창이 없으면 빈 집합.
pub fn foreground_set(procs: &[ProcInfo], self_pid: u32, front: &[u32]) -> BTreeSet<u32> {
    let mut mine = descendants(procs, self_pid, true);
    mine.insert(self_pid);
    let Some(fg) = front.iter().copied().find(|p| !mine.contains(p)) else { return BTreeSet::new() };
    let mut set = descendants(procs, fg, false);
    set.insert(fg);
    set
}

/// ① 의 계획 — 모듈 설명의 순서대로. OS 는 읽기만 한다.
pub fn plan(
    procs: &[ProcInfo],
    self_pid: u32,
    front: Result<Vec<u32>, ActFail>,
    snap: &dyn JudgeSnapshot,
    os: &dyn ModeOs,
) -> TrimPlan {
    let playback = ProtectReason::AudioPlayback.code();
    let fg = front.ok().map(|f| foreground_set(procs, self_pid, &f));
    let mut plan = TrimPlan { foreground_unknown: fg.is_none(), ..TrimPlan::default() };
    let ex = &mut plan.excluded;
    for p in procs {
        let Some(created) = p.created.filter(|_| !p.access_denied) else { continue };
        if p.pid == self_pid {
            ex.protected += 1;
            continue;
        }
        match os.same_user(p.pid, created) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(f) if f.reason == reason::TARGET_GONE => continue,
            Err(_) => {
                ex.permission += 1;
                continue;
            }
        }
        if let JudgeOutcome::Protected(label) = snap.judge(p, ProtectAction::TrimWorkingSet) {
            if label == playback {
                ex.playback += 1;
            } else {
                ex.protected += 1;
            }
            continue;
        }
        if fg.as_ref().is_none_or(|set| set.contains(&p.pid)) {
            ex.foreground += 1;
            continue;
        }
        match os.working_set(p.pid, created) {
            Ok(ws) => plan.targets.push(TrimTarget {
                pid: p.pid,
                created,
                exe_name: p.exe_name.clone(),
                working_set_bytes: ws,
            }),
            Err(f) if f.reason == reason::TARGET_GONE => {}
            Err(f) => {
                ex.permission += 1;
                plan.refused.push(TrimRefusal {
                    pid: p.pid,
                    created,
                    exe_name: p.exe_name.clone(),
                    // 같은 사용자의 프로세스를 줄이기 권한으로 못 엶 = 무결성 수준이 높다(관리자 실행)
                    reason: if f.reason == reason::ACCESS_DENIED { reason::ELEVATED_PROCESS } else { reason::ACCESS_DENIED },
                });
            }
        }
    }
    plan
}

/// 실행 직전: 이 프로세스가 지금 사용자의 앞 창(또는 그 자손)인가. 앞 창을 판정하지 못하면 참(건드리지 않음).
pub fn is_foreground_now(procs: &[ProcInfo], self_pid: u32, front: &Result<Vec<u32>, ActFail>, pid: u32) -> bool {
    match front {
        Ok(f) => foreground_set(procs, self_pid, f).contains(&pid),
        Err(_) => true,
    }
}
