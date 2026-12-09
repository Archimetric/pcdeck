//! 기본 앱 제거 (F-33.1~F-33.7 — F-33.4 취소, 원장 R-025, SPEC-R12 §1 D-2·D-3·D-9 · §3 불변식 3·5·8·9·10 · §10 H-1·M-7 ③·M-10·L-1·L-3).
//!
//! | 하위 모듈 | 책임 |
//! |---|---|
//! | [`model`] | 목록 조건(D-3 — Store 서명 주 패키지만)·등급·패밀리 이름 모양·Store 링크 만들기(L-3)·변경 값 JSON — 순수 함수 |
//! | [`verified`] | 재설치 확인 목록 `verified_reinstall`(코드 상수 — S-14 전이라 비어 있음, 증거 파일 대조는 시험) |
//! | [`backend`] | Windows 접근 경계 trait(바꾸는 함수는 옵션 없는 제거 하나) |
//! | [`backend_win`] | 실제 뒷단(WinRT `PackageManager`·`Launcher`, 프로세스 열거·`GetPackageFullName`) |
//! | `backend_fake` | 가짜 뒷단(시험 빌드·`test-winset` 기능에만 — 제거·링크 호출을 기록) |
//! | [`record`] | 변경 기록(R9 `change_batches`·`setting_changes` 컬럼 그대로 — 컬럼 사용표는 그 파일) |
//! | [`service`] | 목록 식별자·미리보기 토큰·위험 확인 토큰·제거·Store 열기·재설치 감지·재확정 |
//! | [`payload`] | IF-09 응답 모양(H-1 정규화 글자만) |
//!
//! ## 범위 (제품 결정 2026-11-30 축소)
//! **지금 사용자 몫만** 제거한다(`RemovePackageAsync(fullName)` — 옵션 없음, 모든 사용자 제거는 만들지 않는다: 불변식 5). 관리자 권한을
//! 요청하지 않는다. 실행 중인 앱은 제거하지 않는다(D-2 `APP_RUNNING` — 제거 API 는 실행 중인 앱을 저장 확인 없이 닫는다). 되돌리기는
//! Store 화면 열기까지(F-33.6 — pcdeck 은 내려받지 않는다), 다시 설치된 것이 보이면 그 행을 `reverted` 로.
//!
//! ## 스레드·네트워크
//! 열거·제거·링크 실행은 대시보드 작업 스레드가 띄운 일 스레드에서 한다(불변식 8 — 막대 스레드 0, 화면 응답은 열거 10초·동작 30초까지).
//! 고정 드라이브가 아닌 설치 폴더는 열지 않는다(불변식 10 — 크기 모름).

pub mod backend;
#[cfg(any(test, feature = "test-winset"))]
pub mod backend_fake;
pub mod backend_win;
pub mod model;
pub mod payload;
pub mod record;
pub mod service;
pub mod verified;

pub use service::{AppEntry, AppsService, ItemOutcome, ListView, PREVIEW_TTL_MS, RecoverReport, RemoveReport, RemovedEntry};
