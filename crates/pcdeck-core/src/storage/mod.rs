//! 저장공간 정리·격리 보관함 (R3, 원장 R-005 · MASTERPLAN-R3).
//!
//! 파일을 지우거나 옮기거나 속성을 바꾸는 코드는 R3-T3 이 `fsops/remove.rs`·`fsops/move.rs`·`fsops/attrs.rs` 세 파일에만
//! 둔다(MASTERPLAN-R3 §0 "삭제 호출 위치", D-9 정리 경로 검사기가 강제). T0·T1 이 놓은 것은 전부 **읽기 전용**이다.
//!
//! | 모듈 | 내용 | 회차 |
//! |---|---|---|
//! | [`types`] | 03 §4.3 DDL CHECK 값과 1:1 인 열거 + D-6 `error_detail` 어휘 | T0 |
//! | [`fsops`] | OS 접점: 열거·속성(`read`), 볼륨(`volume`), SHA-256(`hash`), 자리표시자 노출 모드(`placeholder`) | T0 |
//! | [`roots`] | 허용 루트·규칙 루트 해석(운영 = 알려진 폴더 / 시험 = 주입 / C-1 실제 읽기 전용), 항상 제외 목록 | T1 |
//! | [`pathguard`] | 글자 정규화·허용 루트 안·네트워크 드라이브·이름 대리 재분석 지점 사슬 거부·`\\?\` 변환 | T1 |
//! | [`rules`] | §3.4.1 내장 규칙 상수(v1 13개 → R12-T5 15개)·`DIRECT_DELETE_APPROVED`·`cleanup_rules` 동기화·사용자 규칙·직접 삭제 증서 | T1·R12-T5 |
//! | [`risk`] | 되돌릴 수 없는 정리 항목의 위험 확인 토큰(R9 `ConfirmStore` 재사용)·증서 | R12-T5 |
//! | [`remote`] | 원격 정리 허용 판정 — v1.1 규칙 고정 목록 AND 속성(M-6), 읽기만 | R12-T5 |
//! | [`scan`] | 분할 걷기 엔진·분류(D 순서 + ②′)·상위 N·상한·취소·진행·배경 우선순위·기록 | T1 |
//! | [`preview`] | 미리보기(처분·되돌리기·같은 볼륨·합계·경고) + 1회용 토큰 장부 | T3 |
//! | [`exec`] | 실행(의도 먼저·재검증·잠금 탐침·순차)·재시작 복구 · 휴지통 실행기(`exec::recycle`, R12-T5) | T3·R12-T5 |
//! | [`quarantine`] | 격리 보관함(이동 2방식·사이드카·원장 상태 머신·복원·비우기·점검·분리·후보·ack) | T3 |
//! | `fsops/{remove,move,attrs}` | 파일을 바꾸는 OS 호출의 유일한 위치(D-9) | T3 |
//! | [`fault`] | 시험 전용 중단 지점 | T3 |
//! | [`job`] | F-03.18 단일 잠금·작업 스레드·시작 순서·느린 예약(`StorageService`) | T4 |
//!
//! 클라우드 쪽(`cloud/` — 동기화 루트 열거·신뢰·온라인 전용)은 R3-T2 몫이다. 자리표시자 노출 모드는 스캔(T1)과
//! 클라우드(T2)가 함께 쓰므로 T0 이 [`fsops::placeholder`] 에 먼저 둔다(계획서 D-1 은 `cloud/placeholder.rs` 로
//! 적었으나 T0 작업 범위에 `cloud/` 가 없어 OS 접점 모음인 `fsops/` 에 두었다 — T2 가 `cloud/` 에서 다시 내보내면 된다).
//! 스캔은 `cloud_roots` 표를 **읽기만** 한다([`rules::load_cloud_roots`]) — 쓰는 것은 T2.

pub mod exec;
pub mod explain;
pub mod fault;
pub mod fsops;
pub mod job;
pub mod pathguard;
pub mod preview;
pub mod quarantine;
pub mod remote;
pub mod risk;
pub mod roots;
pub mod rules;
pub mod scan;
pub mod types;
