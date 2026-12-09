//! 예약 작업 (F-32.1~F-32.5, 원장 R-032, SPEC-R12 §1 D-4·D-5 · §3 불변식 2·3·4·7·8·9·10 · §10 H-1·M-1·M-2·M-3·M-5·M-7·M-9·M-10·L-2·L-6·L-7·L-8).
//!
//! | 하위 모듈 | 책임 |
//! |---|---|
//! | [`model`] | 내 작업 판정(D-4 = M-2)·[삭제] 조건(M-3 ⓐⓑⓒ)·보호 후보(모든 Exec)·정의 비교(L-7)·변경 값 JSON — 순수 함수 |
//! | [`backend`] | Windows 접근 경계 trait(바꾸는 함수 = 실행·중지·켜기/끄기·삭제·되돌리기 등록) |
//! | [`backend_win`] | 실제 뒷단(작업 스케줄러 2.0 COM — 전용 MTA 작업 스레드 하나) |
//! | `backend_fake` | 가짜 뒷단(시험 빌드·`test-winset` 기능에만 — 바꾸는 호출을 기록) |
//! | [`vault`] | 지운 작업 정의의 보관 파일(`tools-vault\tasks\<sha256>.xml` — CREATE_NEW·해시 두 곳 대조) |
//! | [`record`] | 변경 기록(R9 `change_batches`·`setting_changes` 컬럼 그대로 — 컬럼 사용표는 그 파일) |
//! | [`service`] | 목록 식별자·미리보기 토큰·동작·재확정 |
//! | [`revert`] | 되돌리기(켜기·끄기 = 반대 동작, 삭제 = 보관 파일 → Windows 가 해석한 정의 재검사 → 미리보기 → 같은 바이트로 다시 등록) |
//! | [`payload`] | IF-09 응답 모양(H-1 정규화 글자만) |
//!
//! ## 범위 (제품 결정 2026-11-30 축소)
//! **내 계정이 만든 작업만** 버튼이 있다(D-4 = M-2 판정 — `Author` 는 표시만). Microsoft·다른 계정·SYSTEM·그룹·가장 높은 권한 작업은 보기만
//! (`ELEVATION_REQUIRED`·변경 0), pcdeck 자신·보호 목록 앱의 작업은 자물쇠(`PROTECTED_TARGET`). 관리자 권한을 요청하지 않는다. 판정을 통과해도
//! 실제 권한은 Windows 가 마지막으로 막는다(접근 거부 → `ELEVATION_REQUIRED` 로 바꿔 기록).
//!
//! ## 스레드·네트워크
//! COM 호출은 전용 작업 스레드에서만(불변식 8 — 막대 스레드 0, 화면 응답은 열거 10초·동작 30초까지). 계정 이름은 로컬 비교만
//! (`LookupAccountNameW` 금지 — M-2·M-9), 작업의 실행 파일을 열지 않는다(게시자·아이콘 읽기 없음 — 네트워크 경로를 건드릴 일이 없다).

pub mod backend;
#[cfg(any(test, feature = "test-winset"))]
pub mod backend_fake;
pub mod backend_win;
pub mod model;
pub mod payload;
pub mod record;
pub mod revert;
pub mod service;
pub mod vault;

pub use revert::{PreviewResult, RevertPreview};
pub use service::{ActionOutcome, ListView, PREVIEW_TTL_MS, RecoverReport, TaskAction, TaskEntry, TasksService};
