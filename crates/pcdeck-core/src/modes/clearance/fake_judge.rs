//! 시험 판정자용 증서 — cargo 기능 `fake-judge` 가 켜졌을 때만 컴파일된다(`pcdeck-core` 의 `[dev-dependencies]`
//! 자기 자신으로만 켜짐). 주입 판정자가 "통과" 라고 한 대상에 증서를 만들어 엔진 반증 시험이 진짜 동작 경로를
//! 지나게 한다. release 결과물에는 없어야 한다 — `tools/check_forbidden_calls.py` 가 [`BUILD_MARKER`] 와 이 모듈
//! 이름으로 확인한다.

use super::Clearance;
use crate::modes::os::ProcInfo;
use crate::protect::{ProtectAction, ProtectReason};

/// 이 기능이 켜진 빌드의 표시 문자열(결과물 검사용). 값을 바꾸면 검사 스크립트도 함께 바꾼다.
pub const BUILD_MARKER: &str = "PCDECK_FAKE_JUDGE_BUILD";

/// 시험 생성자 — 아무 번호·생성 시각·동작으로 증서를 만든다(반증 시험: 다른 프로세스의 증서).
pub fn fake_judge_clearance(pid: u32, created: u64, action: ProtectAction) -> Clearance {
    std::hint::black_box(BUILD_MARKER);
    Clearance { pid, created, action }
}

/// 주입 판정자가 통과시킨 대상의 증서(`JudgeSnapshot::clear` 의 기본 구현이 부른다). 생성 시각을 모르면 판정 실패.
pub fn fake_judge_from_outcome(target: &ProcInfo, action: ProtectAction) -> Result<Clearance, &'static str> {
    let created = target.created.ok_or(ProtectReason::JudgementFailed.code())?;
    Ok(fake_judge_clearance(target.pid, created, action))
}
