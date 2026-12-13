//! pcdeck-core — 화면과 무관한 코어 (MASTERPLAN-R1 §1).
//!
//! | 모듈 | 내용 | 회차 |
//! |---|---|---|
//! | [`json`] | 직접 만든 JSON 파서·직렬화 (보안 경계) | T1 |
//! | [`error`] | 공통 에러 코드 (03 §5.1) | T1 |
//! | [`home`] | 데이터 폴더·시험 격리 (03 §4.1, §8.2) | T1 |
//! | [`db`] | SQLite 열기·스키마·마이그레이션·표본 쓰기 (03 §4.3) | T1 |
//! | [`settings`] | 설정 키·검사·IF-08 ack (03 §4.6, §5.9) | T1 |
//! | [`event_log`] | 행위자 필수 기록, 어휘 고정 (03 §4.5, F-00.13) | T1 |
//! | [`ipc`] | IF-09 명령·응답 타입 (03 §5.10) | T1 |
//! | [`model`] | 수집 결과·막대 표시값·다시 그리기 신호 | T1 (값은 T2 가 채움) |
//! | [`protect`] | 보호 목록 판정 자리 (AP-4) | T1 자리, R2 구현 |
//! | [`modes`] | 작업 모드 엔진 (IF-06) — 미리보기·적용·되돌리기·시작 시 복구, IF-09 `modes.*` 처리 | R2-T2 |
//! | [`collector`] | 자원 수집기 (스레드·DB 기록·개요 신호) | T2 |
//! | [`alerts`] | 알림 규칙 `pressure_commit`·`disk_low` + `alerts` 테이블 | T4 |
//! | [`safemode`] | 안전 모드 판정·탈출구 (`run-state.txt`) | T4 |
//! | [`widgets`] | 위젯 타이머·메모 (`widget_timers`·`widget_notes`, IF-09 `widgets.*`) | R2b |
//! | [`storage`] | 저장공간 정리·격리 보관함 — T0 = 열거형·OS 읽기 접점(열거·볼륨·SHA-256·자리표시자 노출) | R3 |
//! | [`claude`] | Claude Code 상태 칩 코어 — 상태 머신·세션 파일 읽기·신호 기록·가림 (F-04, IF-02) | R4-T1 |
//! | [`cloud`] | 클라우드 온라인 전용 — 동기화 루트 열거·신뢰·미리보기·적용(속성만)·재측정·기록 (IF-05) | R3-T2 |
//! | [`peers`] | 내 기기 — 페어링·연결. T3 = 암호 기반(CNG 래퍼·Noise XX/IK·`K_loc`)·코드 확인 상태 기계 | R5-T3 |
//! | [`agenda`] | 오늘 일정 — 모드 예약 + 캘린더(S4)를 시각 순으로, 타일 줄·막대 칩·다시 그릴 시각 (F-15) | R7 S3 |
//! | [`media`] | 음악 — Windows 미디어 세션(GSMTC) 작업 스레드·스냅숏·이전/재생/다음 (F-10.3) | R7 S2 |
//! | [`calendar`] | 구글 캘린더 읽기 — 비공개 iCal 주소(DPAPI)·HTTPS GET 한 곳·iCal 해석·ICU 시간대·작업 스레드 (F-15.2) | R7 S4 |
//! | [`history`] | 나의 기록 — `resource_samples` 칸별 추이·기록 없음 구간·모드 실행 구간·끊김 표시, CSV 내보내기 (F-11.1·F-11.2) | R7 S7 |
//! | [`summary`] | 요약 내보내기 — 04 §8.2 허용 목록 상수 표·닫힌 어휘·별칭·미리보기 토큰(1회용·5분)·저장·`summary_exported` (F-17) | R6 S2 |
//! | [`winset`] | Windows 설정 엔진 토대 — IF-12 카탈로그·HKCU 뒷단·미리보기·`pending` 선기록·다시 읽기·되돌리기(새 묶음)·위험 확인 토큰 (F-24) | R9-T1 |
//! | [`i18n`] | 문구 표(키 → 한국어·영어 코드 상수)·언어 결정(`ui_language`)·자리 표시자 — v1.2 공통 문구만, 기존 화면 이전은 R13 (IF-13, F-36) | R9-T2 |
//! | [`ui_theme`] | 화면 테마 결정(`ui_theme` + Windows 고대비·앱 모드 → 지금 테마, 고대비 우선 CQ-12)·`ui_theme_changed` — 색 표는 앱 크레이트 (F-39.2) | R13-T-A2a |
//! | [`update`] | 업데이트 채널 — 배포처 상수·원문 바이트 서명(CNG ECDSA P-256)·리디렉션 직접 해석·WinHTTP 한 곳·`.part`→재대조→핸들 쥔 준비 파일·작업 스레드 (IF-07) | R6 S4 |

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod agenda;
pub mod alerts;
pub mod calendar;
pub mod claude;
pub mod cloud;
pub mod db;
pub mod collector;
/// DPAPI 감싸기·풀기 한 곳(비밀 버퍼 지우기 규칙 하나).
pub(crate) mod dpapi;
pub mod error;
pub mod event_log;
pub mod history;
pub mod home;
pub mod i18n;
pub mod ipc;
pub mod json;
pub mod media;
pub mod model;
pub mod modes;
pub mod peers;
pub mod protect;
pub mod safemode;
pub mod settings;
pub mod storage;
pub mod summary;
pub mod tools;
pub mod ui_theme;
pub mod update;
pub mod widgets;
pub mod winset;

/// 시험 임시 폴더 가드(R-018) — `tests/common/test_dir.rs` 한 파일을 단위 시험도 같이 쓴다(시험 빌드에만 있다).
#[cfg(test)]
#[path = "../tests/common/test_dir.rs"]
mod test_dir;

/// 앱 버전 (`schema_meta.app_version`, `app_self_samples.app_version`).
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 현재 시각, Unix epoch 밀리초 UTC (03 §4.1). 시계가 1970 이전이면 0.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
