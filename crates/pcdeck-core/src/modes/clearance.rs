//! 동작 증서 — 프로세스를 대상으로 하는 동작 함수(닫기·효율 모드·동기화 앱 끄기, R2c 의 작업 집합 줄이기)는
//! [`Clearance`] 를 그 인스턴스에 묶은 [`ClearedInstance`] 만 받는다 (R2c-T1, MASTERPLAN-R2C D-1).
//!
//! # 만드는 길
//!
//! [`Clearance`] 의 필드는 비공개이고 만드는 길은 둘뿐이다.
//! 1. [`Clearance::from_cleared`] — `protect::judge` 가 만든 [`ClearedTarget`] 에서(운영 판정자 `ProtectJudge`).
//!    `ClearedTarget` 자체를 `protect` 밖에서 만들 수 없으므로 판정을 거치지 않은 증서는 없다.
//! 2. `fake_judge` 하위 모듈 — cargo 기능 `fake-judge` 가 켜졌을 때만 컴파일된다. 이 기능은 `pcdeck-core` 의
//!    `[dev-dependencies]`(자기 자신)로만 켜지므로 시험 빌드에만 있다. release 결과물·비시험 소스에 이 길이 없음은
//!    `tools/check_forbidden_calls.py` 가 확인한다.
//!
//! # 묶기와 꺼내기 (증서 돌려쓰기 방지)
//!
//! - [`ClearedInstance::bind`] 는 증서의 대상(번호 + 생성 시각)과 동작 대상 [`Instance`] 가 다르면 거부한다
//!   (`PROTECTED_TARGET`). 증서는 `Clone` 이 아니고 묶을 때 소비된다.
//! - 동작 함수는 [`ClearedInstance::instance_for`] 로만 인스턴스를 꺼낸다 — 증서의 동작 종류가 다르면(예: 효율 모드
//!   증서로 닫기) 거부한다.

#[cfg(feature = "fake-judge")]
pub mod fake_judge;

use super::os::{ActFail, Instance};
use super::types::reason;
use crate::protect::{ClearedTarget, ProtectAction};

/// 실행 직전 판정을 통과했다는 증서 — 한 프로세스(번호 + 생성 시각) · 한 동작 종류.
#[derive(Debug, PartialEq, Eq)]
pub struct Clearance {
    pid: u32,
    created: u64,
    action: ProtectAction,
}

impl Clearance {
    /// 운영 경로: `protect` 의 판정 통과 증서에서. 생성 시각을 모르는 대상은 동작 대상이 될 수 없으므로 `None`
    /// (`protect::judge` 는 생성 시각이 없으면 이미 보호로 판정한다 — 이중 잠금).
    pub fn from_cleared(t: ClearedTarget) -> Option<Clearance> {
        // 시험 판정자 기능이 켜진 빌드의 표시 — release 결과물 검사가 이 문자열로 그런 빌드를 찾는다(모듈 설명)
        #[cfg(feature = "fake-judge")]
        std::hint::black_box(fake_judge::BUILD_MARKER);
        let id = t.identity();
        Some(Clearance { pid: id.pid, created: id.created_filetime?, action: t.action() })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn created(&self) -> u64 {
        self.created
    }

    pub fn action(&self) -> ProtectAction {
        self.action
    }
}

/// 증서가 확인된 동작 대상 — 필드 비공개, [`ClearedInstance::bind`] 로만 만든다.
#[derive(Debug)]
pub struct ClearedInstance {
    inst: Instance,
    action: ProtectAction,
}

impl ClearedInstance {
    /// 증서를 동작 대상에 묶는다. 증서의 번호·생성 시각이 대상과 다르면 `PROTECTED_TARGET`(다른 프로세스의 증서).
    pub fn bind(inst: Instance, clearance: Clearance) -> Result<ClearedInstance, ActFail> {
        if clearance.pid != inst.pid || clearance.created != inst.created {
            return Err(ActFail::new(reason::PROTECTED_TARGET));
        }
        Ok(ClearedInstance { inst, action: clearance.action })
    }

    /// 동작 함수가 대상을 꺼내는 유일한 길 — 증서의 동작 종류가 `action` 이 아니면 `PROTECTED_TARGET`.
    pub fn instance_for(&self, action: ProtectAction) -> Result<&Instance, ActFail> {
        if self.action != action {
            return Err(ActFail::new(reason::PROTECTED_TARGET));
        }
        Ok(&self.inst)
    }

    /// 여러 대상을 한 번에 꺼낸다(하나라도 동작 종류가 다르면 전체 거부).
    pub fn instances_for(targets: &[ClearedInstance], action: ProtectAction) -> Result<Vec<Instance>, ActFail> {
        targets.iter().map(|t| t.instance_for(action).cloned()).collect()
    }

    /// 기록용 — 이 대상의 번호(동작에는 쓰지 못한다).
    pub fn pid(&self) -> u32 {
        self.inst.pid
    }
}
