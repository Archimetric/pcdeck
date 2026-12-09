//! 도구(R12 — 03 §3.9.4 F-31~F-35, SPEC-R12): 대시보드 "도구" 탭의 코어. 다음 회차들이 예약 작업·기본 앱을 이 아래에 더한다.
//!
//! | 하위 모듈 | 기능 | IPC |
//! |---|---|---|
//! | [`pcinfo`] | 이 PC 정보(F-34, R12-T4 — 읽기만) | `tools.pcinfo.get`·`tools.pcinfo.reveal_serial` |
//! | [`startup`] | 시작 프로그램(F-31, R12-T1 — 내 계정 몫 끄기/켜기, 나머지 보기만) | `tools.startup.list`·`tools.startup.set`·`tools.startup.open_location` |
//! | [`apps`] | 기본 앱 제거(F-33, R12-T3 — 지금 사용자 몫의 Store 서명 앱만, 실행 중이면 제거하지 않음) | `tools.apps.list`·`tools.apps.confirm_risk`·`tools.apps.remove`·`tools.apps.open_store` |
//! | [`tasks`] | 예약 작업(F-32, R12-T2 — 내 계정이 만든 작업만 실행·중지·켜기·끄기·삭제, 삭제 전 정의 보관, 되돌리기 = 다시 등록) | `tools.tasks.list`·`tools.tasks.action`·`tools.tasks.revert_preview`·`tools.tasks.revert` |
//! | [`lock`] | 도구 공용 "변경 중" 잠금(R12-T2 — 한 도구가 바꾸는 동안 다른 도구의 변경은 `BUSY`) | — |
//!
//! **`tools.*` 는 대시보드 다리에서만 들어온다**(F-00.18 · SPEC-R12 §10 M-6): 막대·패널·기기 간 메시지 처리기·시험 제어 해석기에는 대응
//! 경로가 없고, 앞으로 생길 `tools.*` 를 포함해 그쪽에서 들어오면 엔진 전에 `LOCAL_REFUSED` 다([`crate::ipc::tools`] 의 문지기). 기기 간
//! 메시지 처리기(`peers`)는 이 모듈을 가져오지 않는다(시험 `tools_pcinfo_gate.rs` 가 소스로 고정).

pub mod apps;
pub mod lock;
pub mod pcinfo;
pub mod startup;
pub mod tasks;
