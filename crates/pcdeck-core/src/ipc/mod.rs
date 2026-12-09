//! IF-09 — 화면 ↔ 코어 명령 (03 §5.10). 대시보드(WebView2)와 막대가 같이 쓴다.
//!
//! 화면은 DB·파일·네트워크에 직접 접근하지 않고 이 명령만 쓴다(03 §5.10 규칙 ①).
//! 직렬화는 직접 만든 JSON([`crate::json`]). 명령 처리기(디스패처)는 이 타입을 받아
//! 코어 상태를 읽는 쪽(R1-T2·T4)이 만든다. 모드 명령(`modes.*`, R2)은 [`modes`] 가 해석하고
//! [`crate::modes::handler`] 가 처리한다 — 화면 다리는 [`modes::decode_any`] 하나로 두 묶음을 받는다. 일괄 최적화 명령
//! (`optimize.*`, R2c-T2)은 [`optimize`] 가 해석하고 [`crate::modes::optimize::handler`] 가 처리한다.
//! 위젯 명령(`widgets.*`, R2b)은 [`widgets`] 가 해석하고 [`crate::widgets::handler`] 가 처리한다 — 패널·시험 제어만 쓴다
//! (대시보드 다리는 받지 않는다). Claude 연결 명령(`claude.hook_*`, R4-T3)은 [`claude`] 가 해석·처리한다.
//! 구글 캘린더 명령(`calendar.*`, R7 S4)은 [`calendar`] 가 해석·처리한다 — 대시보드 설정 탭만 쓴다.
//! 나의 기록 명령(`history.*`, R7 S7)은 [`history`] 가 해석하고 응답 모양을 만든다 — 대시보드 홈 "나의 기록" 카드만 쓴다.
//! 요약 내보내기 명령(`summary.*`, R6 S2)은 [`summary`] 가 해석하고 응답 모양을 만든다 — 같은 카드의 [요약 내보내기]만 쓴다(기기 간 경로 없음).
//! Windows 설정·언어 명령(`winset.*`·`i18n.table`, R9-T3)은 [`winset`] 이 해석하고 [`winset::service::WinsetService`] 가 엔진을 불러 처리한다 —
//! 대시보드 "Windows 설정" 탭만 쓴다(기기 간·패널·자동·예약 경로 없음). 오류 응답은 `{code, message, message_ko}` 다([`response`]).
//! 업데이트 명령(`update.*`, R6 S6)은 [`update`] 가 해석하고 응답 모양·문구·배너 판정을 만든다 — 대시보드 설정 탭의 "업데이트" 칸과 재시작 배너만 쓴다(기기 간 경로 없음).
//! 도구 명령(`tools.*`, R12-T4)은 [`tools`] 가 해석·처리한다 — 대시보드 "도구" 탭만 쓴다. **대시보드 전용 문지기**([`tools::gate`]): `tools.*` 전부와
//! `risk_token` 이 붙은 `storage.execute` 는 막대·패널·시험 제어 쪽 해석기에서 `LOCAL_REFUSED`(엔진 전).
//! 메모리 명령(`memory.*`, R-042 — `memory.claude_sessions`)은 [`memory`] 가 해석·처리한다 — 대시보드 메모리 화면만 쓰고, 같은 문지기가
//! `memory.*` 전부를 대시보드 전용으로 막는다(읽기 전용, 응답 모양 = `memory.rs` 머리말).
//! 문서 명령(`docs.get`, R13 T-P)은 [`docs`] 가 해석한다 — 대시보드 설정 탭의 "문서" 칸(면책·개인정보·이용 조건·오픈소스 고지)만 쓰고, 같은 문지기가
//! `docs.*` 전부를 대시보드 전용으로 막는다(글은 앱에 든 것 — 응답은 앱의 `dashboard/docs_view.rs` 가 만든다).

pub mod calendar;
pub mod claude;
pub mod cloud;
pub mod docs;
pub mod history;
pub mod memory;
pub mod modes;
pub mod optimize;
pub mod peers;
pub mod quarantine;
pub mod request;
pub mod response;
pub mod storage;
pub mod summary;
pub mod tools;
pub mod update;
pub mod widgets;
pub mod winset;

pub use calendar::{CalendarCommand, CalendarRequest};
pub use claude::{ClaudeCommand, ClaudeRequest};
pub use docs::{DocId, DocsCommand, DocsRequest};
pub use history::{HistoryCommand, HistoryRequest};
pub use memory::{MemoryCommand, MemoryRequest};
pub use modes::{AnyRequest, ModeCommand, ModePayload, ModeRequest, decode_any};
pub use optimize::{OptimizeCommand, OptimizePayload, OptimizeRequest};
pub use peers::{PeersCommand, PeersRequest};
pub use request::{Command, MAX_ID, PROTOCOL_VERSION, Request, RequestError};
pub use response::{Payload, Push, Response, RuntimeStatus};
pub use storage::{StorageAny, StorageRequest};
pub use summary::{SummaryCommand, SummaryRequest};
pub use tools::{ToolsCommand, ToolsRequest};
pub use update::{UpdateCommand, UpdateRequest};
pub use widgets::{WidgetCommand, WidgetPayload, WidgetRequest};
pub use winset::{WinsetCommand, WinsetRequest};
