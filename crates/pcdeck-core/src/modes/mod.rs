//! 작업 모드 엔진 `pcdeck_core::modes` (IF-06, 03 §3.3 F-02, §4.4 상태 머신, R2-T2).
//!
//! | 파일 | 내용 |
//! |---|---|
//! | [`types`] | DDL CHECK 값과 1:1 인 열거형, 행 구조체, 이유 코드·쉬운 말 |
//! | [`state`] | `mode_runs.state` 전이 표(순수) |
//! | [`store`] | 네 테이블 SQL |
//! | [`os`] | 엔진이 쓰는 Windows 기능 trait [`os::ModeOs`] |
//! | [`win`] | 그 Windows 구현 |
//! | [`judge`] | 보호 판정 접점 — 운영 = `protect::judge` |
//! | [`clearance`] | 동작 증서 — 프로세스 대상 동작 함수는 증서가 묶인 대상만 받는다(R2c-T1) |
//! | [`plan`] | 계획(미리보기·적용 공용), 실행 직전 재확인 |
//! | [`engine`] | 미리보기·적용·되돌리기·복구 |
//! | [`validate`] | 모드 저장 검사(AC-09) |
//! | [`summary`] | 결과 요약(F-02.17) |
//! | [`trigger`] | 트리거 판정 입력(F-02.14·F-02.16, R7 부터 예약 F-15.1) |
//! | [`schedule`] | 예약 `param` 문법·판정 순수 함수·한 번만 내기 기록·현지 시계(F-15.1, R7 S3) |
//! | [`fault`] | 시험 전용 중단 주입 지점 |
//! | [`handler`] | IF-09 `modes.*` 명령 처리 |
//! | [`optimize`] | 일괄 최적화 ①② — 문구 상수·① 대상 고르기·IF-09 `optimize.*` 처리 (엔진 쪽은 `engine/optimize_*`, R2c-T2) |
//!
//! 불변식 I1~I8 (03 §5.7) 이 지켜지는 곳: I1 `Engine::apply` 의 한 트랜잭션 · I2 `execute_apply` 의 결과 기록 ·
//! I3 `Engine::revert_action` 이 `before_state_json` 만 읽음 · I4 `execute_revert` 의 `seq` 역순 + `needs_revert` ·
//! I5·I8 강제 종료 호출 없음(금지 호출 검사) · I6 `gate.busy_run`·`gate.planning` + `open_run_for_preset` · I7 `plan::build` 와
//! `plan::recheck` 의 두 번 판정.

pub mod clearance;
pub mod engine;
pub mod fault;
pub mod handler;
pub mod judge;
pub mod optimize;
pub mod os;
pub mod plan;
pub mod schedule;
pub mod state;
pub mod store;
pub mod summary;
pub mod trigger;
pub mod types;
pub mod validate;
pub mod win;

pub use engine::{
    ApplyOutcome, Candidate, Engine, ModeError, PowerPlans, Preview, RecoveryItem, Requester, RevertOutcome, RunView,
    TrimRecheck,
};
pub use types::*;
