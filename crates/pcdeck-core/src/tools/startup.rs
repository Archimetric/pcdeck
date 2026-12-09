//! 시작 프로그램 (F-31.1~F-31.3, 원장 R-027, SPEC-R12 §1 D-1 · §3 불변식 2·3·8·9·10 · §10 M-4·M-5·M-9·M-10·H-1·L-4).
//!
//! | 하위 모듈 | 책임 |
//! |---|---|
//! | [`model`] | 자리·`StartupApproved` 대응표·형식 판정(M-4)·쓰기 바이트·변경 값 JSON·경로 지역성(M-9)·`target_ref` 가림 — 순수 함수 |
//! | [`backend`] | Windows 접근 경계 trait(쓰기는 HKCU `StartupApproved` 두 자리뿐) |
//! | [`backend_win`] | 실제 뒷단(레지스트리·알려진 폴더·바로 가기·폴더 열기·버전 정보) |
//! | `backend_fake` | 가짜 뒷단(시험 빌드·`test-winset` 기능에만) |
//! | [`enumerate`] | 열거 — 상태·보호(`protect::judge_static`)·게시자·[파일 위치 열기] 대상 |
//! | [`record`] | 변경 기록(R9 `change_batches`·`setting_changes` 컬럼 그대로 — 컬럼 사용표는 그 파일) |
//! | [`service`] | 목록 식별자·미리보기 토큰·스위치·되돌리기·파일 위치 열기·시작 때 재확정 |
//! | [`payload`] | IF-09 응답 모양(H-1 정규화 글자만) |
//! | [`memory`] | 메모리 칸(R13 T-C D-12) — 메모리 표시와 같은 수집기 표본의 이름 묶음 커밋 + 실행 파일 경로 대조(읽기만) |
//! | [`limits`] | 화면 응답 시간 제한(열거 10초·동작 30초 → `TOOLS_TIMEOUT`, 동작은 끝까지 — M-10, R12-T1b) |
//!
//! ## 범위 (제품 결정 2026-11-30 축소)
//! 끄기/켜기는 **내 계정 몫(HKCU Run·내 시작 폴더)만**. HKLM Run(64·32비트 보기)·모든 사용자 시작 폴더·`Policies\Explorer\Run`·`RunOnce` 는
//! 목록에 보이되 보기만이고 변경 요청은 `ELEVATION_REQUIRED`·변경 0. 보호 목록(§3.3.1 ⓐ)·pcdeck 자신은 자물쇠 + `PROTECTED_TARGET`.
//! 삭제 기능은 없다(끄기만, 되돌리기도 값을 지우지 않는다).
//!
//! ## 스레드·네트워크
//! 열거·쓰기·폴더 열기는 대시보드 작업 스레드(또는 그 작업이 [`limits::run_limited`] 로 띄운 일 스레드)에서 한다 — 막대 스레드에서 부르지 않는다(불변식 8). 네트워크·이동식 경로의
//! 파일은 열지 않는다(불변식 10 — 게시자 '알 수 없음(네트워크·이동식 경로)', [파일 위치 열기] 비활성).
//!
//! `StartupApproved` 는 **공식 문서가 없는 자리**이고 값의 뜻은 S-19 실측(시험 계정·대화형) 대기다 — [`model`] 머리 주석.

pub mod backend;
#[cfg(any(test, feature = "test-winset"))]
pub mod backend_fake;
pub mod backend_win;
pub mod enumerate;
pub mod limits;
pub mod memory;
pub mod model;
pub mod payload;
pub mod record;
pub mod service;

pub use limits::{DbHandle, Limits};
pub use service::{ListView, PREVIEW_TTL_MS, RecoverReport, SetOutcome, StartupService};
