//! Claude Code 사용자 설정 파일 병합·원복 (원장 R-006, MASTERPLAN-R4 R4-T3 — D-5, 03 F-04.2·F-04.3·IF-01 등록).
//!
//! 사용자가 미리보기로 차이를 본 뒤 동의하면(1회용 토큰) Claude Code 사용자 설정 파일(`settings.json`)에 pcdeck 훅
//! 조각을 **원문 조각 단위로** 끼워 넣고, [연결 해제] 때 우리 조각만 뺀다. 파일 전체를 다시 직렬화하지 않는다 — 코어
//! `json` 은 키를 정렬하고 숫자를 바꾸므로(D-5) 검증에만 쓰고, 편집은 위치 보존 스캐너로 한다.
//!
//! | 모듈 | 내용 |
//! |---|---|
//! | [`scan`] | 위치 보존 토큰 스캐너(원문 바이트 위치가 달린 나무) |
//! | [`frag`] | 우리 조각의 글자 만들기 — 원문 서식(CRLF·들여쓰기·한 줄·`\u`) 감지 |
//! | [`ident`] | 등록 모양([`HookPlan`] — `type`·`command`·`args`·`timeout`, `onFailure` 없음)·"우리 것" 정확 일치 식별·내용 동치 정규화 |
//! | [`edit`] | 원문 편집(덧붙이기·빼기)과 되돌림 |
//! | [`doc`] | 바이트 → 검사 통과 문서(BOM 보존, UTF-16·깨진 JSON·중복 키 거부)·연결 상태 |
//! | [`engine`] | 병합·원복 순수 계산 + 검증(원복 두 갈래 — 바이트 동일 / 내용 동치) |
//! | [`undo`] | 되돌림 기록(원본 사본 없음 — 해시 + 우리가 바꾼 범위, C-2) |
//! | [`home`] | Claude 홈 결정(A-1)·시험 가드(실제 `~/.claude` 겹침 거부) |
//! | [`fileio`] | **유일한 파일 열기·교체 지점**(`ReplaceFileW`) |
//! | [`service`] | 미리보기 토큰·쓰기 절차·재검증·즉시 복구·IF-09 처리 대상 |
//!
//! 외부 의미 근거 = `docs/r4/DOC-ORACLE.md`(A-1·A-2·A-4·A-5·A-6·A-8·A-12) + `ReplaceFileW` 문서(fileio 머리말).
//! 미대조 가정(코드에 표시): H-A3 빈 이벤트 배열·빈 `hooks` = 없음과 같음 · H-W1 `ReplaceFileW` 원자성 문구 없음 ·
//! H-M1 관리 정책 파일 위치(부르는 쪽이 줌) · H-P1 프로젝트·로컬 설정의 `disableAllHooks` 는 보지 않음.

pub mod doc;
pub mod edit;
pub mod engine;
pub mod fileio;
pub mod frag;
pub mod home;
pub mod ident;
pub mod scan;
pub mod service;
pub mod undo;

pub use home::{ARG_CLAUDE_HOME, ClaudeHome, ClaudeHomeError, RealClaudeRoots};
pub use ident::{HookPlan, PlannedEvent};
pub use service::{HookAction, HookError, HookPreview, HookService, HookServiceConfig, HookStatus, WriteOutcome};
