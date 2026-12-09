//! **시험 전용** 중단 주입 지점 (03 §8.4 "동작 경계마다 강제 종료").
//!
//! 엔진은 각 경계에서 [`FaultHook`] 을 부르고, 훅이 `true` 를 돌려주면 그 자리에서 `Interrupted` 오류로
//! 즉시 빠져나온다 — 열린 트랜잭션은 버려지고(되감기) 그 뒤 기록은 하나도 쓰지 않는다. 그래서 DB 에는
//! 프로세스가 그 순간 죽었을 때와 같은 것만 남는다. 시험은 엔진을 버리고 같은 DB 로 새 엔진을 만들어
//! 복구 경로(`recover`)를 탄다. 실제 프로세스 종료가 필요한 시험은 훅 안에서 **시험 바이너리 자신이**
//! 끝난다(제품 코드에는 종료 호출이 없다).
//!
//! 운영 경로는 훅을 넣지 않는다(`Engine::new` 의 기본값 = 없음).

/// 경계 이름. `seq` 는 `mode_run_actions.seq`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FaultPoint {
    /// `mode_runs`(applying) + 모든 `mode_run_actions` 를 커밋한 직후, 첫 동작 전
    AfterPlanRecorded,
    /// 동작 직전 (실행 시작 표시 전)
    BeforeAction(i64),
    /// 실행 시작 표시를 쓴 뒤, OS 호출 전
    AfterActionStarted(i64),
    /// OS 호출이 끝났고 결과를 아직 기록하지 않음 (가장 위험한 경계)
    AfterActionOs(i64),
    /// 결과 기록 직후
    AfterActionRecorded(i64),
    /// 모든 동작 뒤, active 로 바꾸기 전
    BeforeFinalize,
    /// reverting 으로 바꾼 직후
    AfterRevertStarted,
    /// 되돌리기 동작 직전
    BeforeRevertAction(i64),
    /// 되돌리기 OS 호출 뒤, 기록 전
    AfterRevertOs(i64),
    /// 되돌리기 결과 기록 직후
    AfterRevertRecorded(i64),
    /// 모든 되돌리기 뒤, reverted 로 바꾸기 전
    BeforeRevertFinalize,
}

/// `true` = 여기서 중단.
pub type FaultHook = Box<dyn Fn(FaultPoint) -> bool + Send + Sync>;
