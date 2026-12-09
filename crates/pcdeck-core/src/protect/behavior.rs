//! ⓑ 행동 판정 결과 묶음 (03 §3.3.1 ⓑ 세 행) — OS 를 부르지 않는 값 타입.
//!
//! 갈래마다 [`Probe`] 하나:
//! - `Ok(pids)` — 판정함. 그 프로세스들이 해당 행동 중이다(빈 집합 = 아무도 없음).
//! - `Unavailable` — **이 PC 에서 그 판정 자체가 불가능**(예: 미디어 구성 요소가 없는 Windows N).
//!   03 §3.3.1 마지막 행: 이 경우 프로세스별로 보호하지 않고, ① 을 F-18.10 경고·추가 확인 상태로
//!   고정한다([`BehaviorReport::unavailable_branches`]).
//! - `Failed` — 판정하려 했지만 이번에 실패(COM 오류·시간 초과). 그 갈래가 걸리는 모든 대상은
//!   **보호**(fail-closed).
//! - `NotRun` — 아직 안 함. `Failed` 와 같게 취급한다(기본값이 보호 쪽이 되게).

use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Probe {
    Ok(BTreeSet<u32>),
    Unavailable(String),
    Failed(String),
    #[default]
    NotRun,
}

/// 한 대상에 대한 갈래 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchHit {
    Yes,
    No,
    /// 판정 실패 → 보호
    Unknown,
    /// 이 PC 에서 불가 → 프로세스 단위로는 보호하지 않음(F-18.10 경고로 대신)
    Unavailable,
}

impl Probe {
    pub fn hit(&self, pid: u32) -> BranchHit {
        match self {
            Probe::Ok(set) if set.contains(&pid) => BranchHit::Yes,
            Probe::Ok(_) => BranchHit::No,
            Probe::Unavailable(_) => BranchHit::Unavailable,
            Probe::Failed(_) | Probe::NotRun => BranchHit::Unknown,
        }
    }

    pub fn pids(&self) -> Option<&BTreeSet<u32>> {
        match self {
            Probe::Ok(s) => Some(s),
            _ => None,
        }
    }

    pub fn is_failed(&self) -> bool {
        matches!(self, Probe::Failed(_) | Probe::NotRun)
    }

    /// 실패·불가 사유 (기록용 — 경로·이름 없음).
    pub fn problem(&self) -> Option<&str> {
        match self {
            Probe::Ok(_) => None,
            Probe::Unavailable(s) | Probe::Failed(s) => Some(s),
            Probe::NotRun => Some("not probed"),
        }
    }
}

/// ⓑ 행동 판정 묶음.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BehaviorReport {
    /// 카메라 스트리밍 중 (Media Foundation 센서 활동 모니터)
    pub camera: Probe,
    /// 오디오 캡처 세션을 연 프로세스 (WASAPI, 캡처 장치 쪽 세션 — 마이크 "사용 중" 포함)
    pub audio_capture: Probe,
    /// 활성 오디오 재생 세션의 프로세스 (WASAPI, 재생 장치 쪽) — ① 전용
    pub audio_playback: Probe,
}

impl BehaviorReport {
    /// 이 PC 에서 불가능한 갈래 이름 (F-18.10 경고 고정 근거).
    pub fn unavailable_branches(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        for (name, p) in self.named() {
            if matches!(p, Probe::Unavailable(_)) {
                out.push(name);
            }
        }
        out
    }

    /// 이번 판정에 실패한 갈래 이름.
    pub fn failed_branches(&self) -> Vec<&'static str> {
        self.named().into_iter().filter(|(_, p)| p.is_failed()).map(|(n, _)| n).collect()
    }

    fn named(&self) -> [(&'static str, &Probe); 3] {
        [("camera", &self.camera), ("audio_capture", &self.audio_capture), ("audio_playback", &self.audio_playback)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_fail_closed() {
        let r = BehaviorReport::default();
        assert_eq!(r.camera.hit(1), BranchHit::Unknown);
        assert_eq!(r.failed_branches().len(), 3);
    }

    #[test]
    fn hits() {
        let p = Probe::Ok(BTreeSet::from([5]));
        assert_eq!(p.hit(5), BranchHit::Yes);
        assert_eq!(p.hit(6), BranchHit::No);
        assert_eq!(Probe::Unavailable("x".into()).hit(5), BranchHit::Unavailable);
        assert_eq!(Probe::Failed("x".into()).hit(5), BranchHit::Unknown);
    }
}
