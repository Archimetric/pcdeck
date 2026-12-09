//! Windows 설정 엔진 토대 (R9-T1, 원장 R-024 · SPEC-R9 §1 · 03 F-24 · IF-12).
//!
//! | 모듈 | 책임 |
//! |---|---|
//! | [`catalog`] | IF-12 항목 타입 + 정적 검사([`catalog::check::check_catalog`]) |
//! | [`items`] | 등록부(`ITEMS`·`CATALOG_VERSION`) — R9-T5 실제 항목 13개(SPEC-R9 §5) |
//! | [`backend`] | Windows 접근 경계 trait(HKCU 읽기·쓰기·지우기 + `user_api` 읽기·쓰기 + 방송 + 조건 판정 입력) |
//! | [`backend_win`] | 실제 뒷단(HKCU 만, 다른 루트는 OS 호출 전 거부) |
//! | `backend_fake` | 메모리 레지스트리(시험 빌드·`test-winset` 기능에만) |
//! | [`engine`] | 미리보기 → `pending` 선기록 → 실행 → 다시 읽기 → 확정, 되돌리기(새 묶음), `BUSY`, 시작 때 재확정 |
//! | [`status`] | 상태 다섯 가지·조건 판정 |
//! | [`confirm`] | 위험 확인 토큰(1회용·5분·위험 항목 집합에 묶임) |
//! | [`drift`] | 되돌려짐 점검(R13 T-C) 설정 손잡이·예약 시각 — 본체는 [`Engine::check_drift`](읽기만), [다시 적용]은 [`Engine::reapply`] |
//! | [`store`] | `change_batches`·`setting_changes` 읽기·쓰기 + `setting_change` 기록 |
//! | [`types`] | DB CHECK 값 열거형 |
//! | [`value`] | 변경 값 JSON 규약(경로·이름 금지) |
//!
//! 공개 표면(T3 IPC·T4 화면이 쓰는 것): [`Engine`]([`Engine::new`]·`preview`·`confirm_risk`·`apply`·`revert`·`mark_revert_done`·
//! `statuses`·`recover_pending`), 요청 [`ApplyRequest`]·[`RevertRequest`]·[`Selection`], 결과 [`BatchOutcome`]·[`Preview`],
//! 기록 [`store::recent_changes`]·[`store::revertible_ids`]. 실패는 모두 [`crate::error::CoreError`](03 §5.1 코드).

pub mod backend;
#[cfg(any(test, feature = "test-winset"))]
pub mod backend_fake;
pub mod backend_win;
pub mod catalog;
pub mod confirm;
pub mod drift;
pub mod engine;
pub mod items;
pub mod status;
pub mod store;
pub mod types;
pub mod value;

/// 시험 전용 기능 빌드 표시(`test-winset` — 가짜 뒷단). 켜진 빌드는 늘 링크되는 자리(`settings/defs.rs` 의 `update_check_enabled`
/// 검사 함수)에서 이 문자열을 결과물에 남긴다 — `tools/build_release.py` 의 시험 표식 검사(`TEST_MARKERS`)가 release 산출물에서 찾는다.
#[cfg(feature = "test-winset")]
pub const TEST_WINSET_BUILD_MARKER: &str = "PCDECK_TEST_WINSET_BUILD";

/// 시험 전용 기능 빌드 표시(`test-real-hkcu` — 실측 실행 파일 `examples/winset_roundtrip.rs` 전용 기능). 위와 같은 자리에서 결과물에
/// 남긴다 — `tools/build_release.py` 의 `TEST_MARKERS` 가 release 산출물에서 찾는다(이 기능이 켜진 빌드가 배포되지 않게).
#[cfg(feature = "test-real-hkcu")]
pub const TEST_REAL_HKCU_BUILD_MARKER: &str = "PCDECK_TEST_REAL_HKCU_BUILD";

pub use engine::{
    ApplyRequest, BatchOutcome, Blocked, BusyGuard, DriftReport, Engine, Preview, PreviewItem, PreviewRow, RecoverReport, RevertRequest, RowOutcome,
    Selection,
};
