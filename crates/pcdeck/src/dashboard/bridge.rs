//! IF-09 다리 — 웹 페이지가 보낸 문자열 한 건을 코어 명령으로 풀어 처리하고 응답 문자열을 만든다 (03 §5.10).
//!
//! 규칙 (모두 core `ipc` 가 쥔다): 봉투 `{"v":1,"id","cmd","args"}`, 크기 상한 256 KiB, 깊이 상한 8, 모르는 키·명령
//! 거부(`INVALID_REQUEST`·`UNSUPPORTED_TYPE`·`UNSUPPORTED_VERSION`), 결과는 언제나 `ok` 또는 `error`.
//! 이 모듈은 Win32 와 무관하다 — 앱 상태에 닿는 일은 [`Host`] 가 한다(운영 = `host::AppHost`, 시험 = 가짜).
//! 웹 페이지는 DB·파일·네트워크에 직접 접근하지 않는다(규칙 ①): 이 문자열 하나가 페이지가 코어에 닿는 유일한 길이다.
//!
//! ## 모드 명령 (R2-T3b, R2-T3c)
//! `ipc::decode_any` 가 R1 명령과 `modes.*` 로 가른다. 모드 명령은 엔진을 만나므로 몇 초 걸릴 수 있어(프로세스 표본·
//! 보호 판정의 카메라 대기·닫기 대기) 화면 스레드에서 돌리지 않는다. [`route`] 가 길을 셋으로 가른다:
//!
//! | 길 | 명령 | 어디서 |
//! |---|---|---|
//! | [`Routed::Mode`] — 조회·편집 | `list`·`candidates`·`save`·`delete`·`preview`·`runs`·`recovery`·`power_plans` | 대시보드 작업 스레드(`jobs.rs`, 동시 4개) — 끝나면 응답을 화면 스레드로. `save`·`delete` 가 성공하면 막대·패널·트레이가 다시 읽는다(`links::modes_changed_elsewhere`) |
//! | [`Routed::App`] — 상태를 바꾸는 동작 | `apply`·`revert`·`keep`·`mark_done`·`relaunch` | 앱의 모드 작업 스레드(`links::mode_request` — 느린 줄, 한 번에 하나). 웹뷰 다리 스레드가 엔진을 오래 붙잡지 않고, 막대·패널이 "적용 중"·결과를 같이 보인다 |
//! | 거부 | `countdown_cancel` | 카운트다운은 막대의 말풍선에만 있다 — 대시보드에서 취소를 기록하면 일어나지 않은 취소가 남는다 |
//!
//! 대시보드의 `modes.apply` 는 **미리보기 토큰이 있는 수동 적용만** 받는다(`trigger` 가 `manual` 이 아니면 거부) — 카운트다운
//! 자동 적용(`auto`, 토큰 없음)은 막대만 한다. 안전 모드·엔진 없음이면 모든 모드 명령이 `LOCAL_REFUSED`
//! "안전 모드에서는 작업 모드를 쓸 수 없습니다"(조회는 `host::AppHost::mode_engine`, 동작은 `links::mode_request`).
//!
//! ## 일괄 최적화 명령 (R2c-T3b)
//! `decode_any` 는 `optimize.*` 를 풀지 않는다(UNSUPPORTED_TYPE) — 그 오류가 났을 때만 [`OptimizeRequest::decode`] 로 다시
//! 가른다. 대시보드는 **읽기·목록 저장만** 한다: `preview`·`heavy_list`·`heavy_save`·`protected_list`·`runs` 는 작업 스레드
//! 길(`Routed::Mode`)로, `optimize.apply`(①·② 실행)는 엔진을 만나기 전에 거부한다 — 실행은 막대 패널 전용이다(F-18.9).
//! `heavy_save` 가 성공하면 모드 저장과 같이 막대·패널·트레이가 다시 읽는다.
//!
//! ## 저장공간 명령 (R3-T4 — `storage.*`·`quarantine.*`·`cloud.*`, MASTERPLAN-R3 D-10)
//! [`StorageRequest::decode`] 가 `decode_any` 보다 먼저 가른다. 엔진은 앱이 하나만 만든 것(`app::storage_service`)을 쓴다.
//! - `storage.status`·`storage.cancel`: 메모리만 — 화면 스레드에서 바로 답한다(1초 폴링이 스레드를 만들지 않게).
//! - 나머지: 대시보드 작업 스레드(`Routed::Mode` 길, `jobs.rs`). 스캔·실행은 엔진이 작업 스레드 1개를 만들고 곧바로 `{scan_id}`,
//!   복원·비우기·온라인 전용·점검·클라우드 미리보기는 그 작업 스레드에서 끝까지 — **UI 스레드에서 실행·스캔 없음**.
//! - 엔진이 없으면(안전 모드·루트 해석 실패) `storage.status` 는 `available:false` + 이유, 그 밖은 `LOCAL_REFUSED`.
//! - `config.set` 의 `quarantine_root`(+`confirm_removable`)는 엔진이 저장 전에 판정하고 ack 한다(`Command::ConfigSetQuarantineRoot`).
//! - 실행·격리는 페이지가 받은 미리보기 토큰으로만 — 이 다리 밖(막대·패널·원격)에는 저장공간 실행 길이 없다.
//!
//! ## Claude 연결 명령 (R4-T4b — `claude.hook_status`·`hook_preview`·`hook_install`·`hook_remove`, MASTERPLAN-R4 D-8)
//! [`ClaudeRequest::decode`] 가 저장공간 묶음 다음에 가른다. 처리는 `claude_job` 이 쥔 병합 서비스(코어 `claude::hookcfg`)가
//! 하고, 설정 파일을 읽고 쓰므로 모두 작업 스레드(`Routed::Mode`). 서비스가 없으면(Claude 폴더 없음 — F-04.1) 상태는
//! `claude_home_found:false`, 그 밖은 `LOCAL_REFUSED`. 연결·해제는 `claude.hook_preview` 가 준 1회용 토큰으로만 들어간다.
//! `claude.hook_status` 는 화면 스레드에서 [`Host::claude_signal_input`](마지막 훅 신호·연결 시각·세션 활동 + 수신기 동작 여부, R4-T5a)을
//! 읽어 작업에 싣는다 — 응답의 `signal`(코어 `claude::signals` 판정).
//!
//! ## 내 기기 명령 (R5-T7a — `peers.*`·`pairing.*`, IF-09 계약 = 코어 `ipc/peers.rs` 머리말 표)
//! [`PeersRequest::decode`] 가 Claude 묶음 다음에 가른다. 처리기가 네트워크·DB 를 만나므로(발견 약 6초) **모두 작업 스레드**
//! (`Routed::Mode`) — 서비스 자리(`app::with_peers`)도 화면 스레드에서 열지 않는다(`peers_job.rs`). 자리 잠금은 서비스를 꺼내는 동안만
//! 쥐고 명령 처리 중에는 쥐지 않는다(R5-T7c — 명령끼리 서로 기다리지 않음). 서비스가 없으면 작업 스레드에서 `LOCAL_REFUSED`.
//! 대시보드가 받지 않는 것: `peers.events`(막대·패널 알림 대기열 — 비우면 알림이 사라진다, T7b), `peers.set_fast_poll`(창을 열고
//! 닫을 때 본체가 정함) → `UNSUPPORTED_TYPE`. 코드가 든 응답·요청은 기록하지 않는다(I-P1).
//!
//! ## 구글 캘린더 명령 (R7 S4 — `calendar.status`·`set_address`·`clear_address`·`refresh`, 코어 `ipc/calendar.rs`)
//! **봉투는 한 번만 푼다(S4-07)**: [`route`] 가 `request::decode_envelope` 로 (id, cmd, args) 를 한 번 얻고, 이름이 `calendar.*`·
//! `peers.*`/`pairing.*` 면 그 인자를 그대로 `CalendarRequest::from_parts`·`PeersRequest::from_parts` 에 넘긴다 — 비밀(주소·페어링
//! 코드)이 든 원문을 해석기마다 다시 풀어 지우지 못하는 사본을 만들지 않는다. 그 밖의 묶음 인자는 `Args` 로 감싸 버릴 때 지운다(원문은
//! 웹뷰 쪽이 처리 직후 지운다 — `webview.rs`). `calendar.status`·`refresh` 는 화면 스레드에서 바로(잠금 안 복사·메시지 하나),
//! `set_address`·`clear_address` 는 DPAPI·파일 쓰기라 작업 스레드(`Routed::Mode`). 손잡이가 없으면(안전 모드·시작 실패) `LOCAL_REFUSED`.
//! 응답에는 주소·일정 제목이 없다(코어 `status_value` — 시험 `calendar_status_reply_has_no_address`). 이 묶음은 대시보드 다리에만 있다
//! (패널·기기 간 처리기·시험 제어에는 없다 — 요구 3).
//!
//! ## 나의 기록 명령 (R7 S7 — `history.series`·`history.export_csv`, 코어 `ipc/history.rs`, 03 §5.10 "나의 기록" 행)
//! 봉투는 위와 같이 한 번만 풀고 `history.*` 이면 `HistoryRequest::from_parts` 로 넘긴다. 둘 다 작업 스레드(`Routed::Mode` — 자기 DB
//! 연결로 읽는다, 화면 스레드에서 범위 질의 없음). `export_csv` 는 저장 대화상자가 먼저 필요해 `jobs::submit` 이 작업 스레드 대신
//! `history_job::park` 에 맡기고, 대화상자는 웹 메시지 처리 **밖**(대시보드 창 메시지)에서 연다 — `history_job.rs` 머리말. 앱 상태를
//! 읽지 못하면 `LOCAL_REFUSED`("이 실행에서는 기록을 읽을 수 없습니다"). 이 묶음은 대시보드 다리에만 있다.
//!
//! ## 요약 내보내기 명령 (R6 S2 — `summary.preview`·`summary.export`, 코어 `ipc/summary.rs`, 03 §5.10 "요약 내보내기" 행)
//! 같은 방식 — 봉투는 한 번만 풀고 `summary.*` 이면 `SummaryRequest::from_parts`. 둘 다 작업 스레드(`Routed::Mode`, 자기 DB 연결). `summary.export` 는
//! 화면 스레드(`route`)에서 **토큰을 꺼내고**(1회용·5분 만료 — 토큰이 없거나 만료면 그 자리에서 `PREVIEW_EXPIRED`), 보관한 바이트열을 작업에 실어
//! 저장 대화상자 길(`history_job::park` — 나의 기록 CSV 와 같은 길)로 보낸다. 이 묶음은 대시보드 다리에만 있다(`summary_job.rs`).
//!
//! ## Windows 설정·언어 명령 (R9-T4 — `winset.*`·`i18n.table`, 코어 `ipc/winset.rs`, 03 §5.10 "Windows 설정"·"언어" 행)
//! 봉투는 위와 같이 한 번만 풀고 `winset.*`·`i18n.*` 이면 `WinsetRequest::from_parts` 로 넘긴다(기존 묶음 해석보다 먼저). `i18n.table` 은 메모리 표라 화면
//! 스레드에서 바로 답하고, 나머지는 모두 작업 스레드(`Routed::Mode` — 레지스트리·DB 쓰기, 자기 DB 연결). 서비스가 없으면 `LOCAL_REFUSED`. 이 묶음은 대시보드
//! 다리에만 있다(F-00.18 — 패널·기기 간 처리기·작업 모드에 없다). 처리는 `winset_job.rs`.
//!
//! ## 도구 명령 (R12-T4 — `tools.pcinfo.get`·`tools.pcinfo.reveal_serial`, 코어 `ipc/tools.rs`, 03 §5.10 "도구" 행)
//! 봉투를 한 번 풀고 `tools.` 로 시작하면 **가장 먼저** `ToolsRequest::from_parts` 로 가른다(다른 묶음·막대·패널 해석기보다 앞 — 그쪽 해석기는
//! `tools.*` 를 `LOCAL_REFUSED` 로 거부하므로 순서가 바뀌면 시험 `tools_*` 가 깨진다). 발표 모드 여부는 **화면 스레드에서**
//! [`Host::presentation_active`] 로 읽어 작업에 싣고, 조회는 대시보드 작업 스레드(`Routed::Mode`)에서 한다(막대 스레드 0). 모르는 `tools.*`
//! 는 `UNSUPPORTED_TYPE`. 응답의 값은 어디에도 기록하지 않는다(AC-108 — 처리는 `ipc::tools::handle`, DB·로그 손잡이 없음).
//!
//! 시작 프로그램 `tools.startup.*`(R12-T1b — `list`·`set`·`open_location`·`revert`, 코어 `ipc/tools/startup.rs`)는 그보다도 **먼저**
//! `StartupRequest::from_parts` 로 가른다(이 PC 정보 해석기는 `tools.startup.*` 를 `UNSUPPORTED_TYPE` 으로 돌려주므로 순서가 바뀌면 명령이 막힌다).
//! 서비스가 없으면 `LOCAL_REFUSED`, 있으면 모두 작업 스레드(`Routed::Mode`) → `startup_job::run`(자기 DB 연결 + 시간 제한 — 넘으면 `TOOLS_TIMEOUT`).
//! 기본 앱 `tools.apps.*`(R12-T3 — `list`·`confirm_risk`·`remove`·`open_store`, 코어 `ipc/tools/apps.rs`)도 같은 방식으로 이 PC 정보 해석기보다
//! **먼저** `AppsRequest::from_parts` 로 가른다 → 작업 스레드 → `apps_job::run`(자기 DB 연결 + 시간 제한).
//! 예약 작업 `tools.tasks.*`(R12-T2 — `list`·`action`·`revert_preview`·`revert`, 코어 `ipc/tools/tasks.rs`)도 같은 방식으로 이 PC 정보 해석기보다
//! **먼저** `TasksRequest::from_parts` 로 가른다 → 작업 스레드 → `tasks_job::run`(자기 DB 연결 + 시간 제한).
//! 이 PC 정보 화면이 보이기 시작·끝날 때 페이지가 보내는 `dashboard.capture_view{sensitive}`(R12-T6, M-7 ①)는 봉투를 푼 직후 가장 먼저 가른다 —
//! core 명령 표에 없는 호스트 전용 명령이라 [`Host::capture_view`] 가 화면 스레드에서 대시보드 창의 캡처 제외를 맞추고 바로 답한다(`capture_view.rs`).
//!
//! ## 메모리 명령 (R-042 — `memory.claude_sessions`, 코어 `ipc/memory.rs`, 03 §5.10 "메모리" 행)
//! 도구 묶음 바로 다음에 `memory.` 로 시작하면 `MemoryRequest::from_parts` 로 가른다(막대·패널 쪽 해석기보다 **먼저** — 그쪽은 `memory.*` 를
//! `LOCAL_REFUSED` 로 거부한다, 코어 `ipc::tools::gate`). 발표 모드 여부는 화면 스레드에서 [`Host::presentation_active`] 로 읽어 작업에 싣고,
//! 프로세스 읽기는 대시보드 작업 스레드(`Routed::Mode`)에서 한다. 읽기 전용이며 응답 값은 어디에도 기록하지 않는다.
//!
//! ## 문서 명령 (R13 T-P — `docs.get`, 코어 `ipc/docs.rs`, `docs_view.rs`)
//! 메모리 묶음 바로 다음에 `docs.` 로 시작하면 `DocsRequest::from_parts` 로 가른다(막대·패널 쪽 해석기보다 **먼저** — 그쪽은 `docs.*` 를 `LOCAL_REFUSED` 로
//! 거부한다, 코어 `ipc::tools::gate`). 앱 실행 파일에 담긴 글(면책·개인정보·이용 조건·오픈소스 고지)을 일반 글로 주는 메모리 안 일이라 화면 스레드에서 바로 답한다.
//!
//! ## 업데이트 명령 (R6 S6 — `update.status`·`check`·`install`·`restart`, 코어 `ipc/update.rs`, 03 §5.10 "업데이트" 행)
//! 같은 방식 — 봉투는 한 번만 풀고 `update.*` 이면 `UpdateRequest::from_parts`. 모두 화면 스레드에서 바로 답한다(`update_job::reply` — 손잡이 메서드는
//! 잠금·메시지 하나, 레지스트리 값 둘). `update.install` 은 내려받기를 시작하거나(준비가 끝나면 주 창 메시지가 설치기를 띄우고 앱이 정상 종료) 이미 준비된
//! 파일로 설치기를 띄운다. 손잡이가 없으면(안전 모드·시작 실패) `LOCAL_REFUSED`. 이 묶음은 대시보드 다리에만 있다(패널·기기 간 처리기에 없다).

use pcdeck_core::claude::hookcfg::HookService;
use pcdeck_core::error::{CoreError, ErrorCode};
use pcdeck_core::ipc::modes::ScreenTrigger;
use pcdeck_core::ipc::optimize::{OptimizeCommand, OptimizeRequest};
use pcdeck_core::ipc::calendar::{CalendarCommand, CalendarRequest, is_calendar_family};
use pcdeck_core::ipc::history::{HistoryRequest, is_history_family};
use pcdeck_core::ipc::docs::{DocsCommand, DocsRequest, is_docs_family};
use pcdeck_core::ipc::memory::{MemoryCommand, MemoryRequest, is_memory_family};
use pcdeck_core::ipc::summary::{SummaryRequest, is_summary_family};
use pcdeck_core::ipc::tools::apps::{AppsCommand, AppsRequest, is_apps_family};
use pcdeck_core::ipc::tools::tasks::{TasksCommand, TasksRequest, is_tasks_family};
use pcdeck_core::ipc::tools::startup::{StartupCommand, StartupRequest, is_startup_family};
use pcdeck_core::ipc::tools::{ToolsCommand, ToolsRequest, is_tools_family};
use pcdeck_core::ipc::update::{UpdateRequest, is_update_family};
use pcdeck_core::ipc::winset::{WinsetCommand, WinsetRequest, is_winset_family};
use pcdeck_core::ipc::peers::is_peers_family;
use pcdeck_core::ipc::request::{Args, MAX_REQUEST_BYTES, RequestError, decode_envelope};
use pcdeck_core::ipc::storage::{StorageAny, StorageRequest, handler as storage_handler};
use pcdeck_core::ipc::{
    AnyRequest, ClaudeCommand, ClaudeRequest, Command, ModeCommand, Payload, PeersCommand, PeersRequest, Response, decode_any,
};
use pcdeck_core::model::Overview;
use pcdeck_core::modes::optimize::handler as optimize_handler;
use pcdeck_core::modes::{Engine, handler};
use pcdeck_core::settings::SettingEntry;
use pcdeck_core::storage::job::StorageService;
use std::sync::Arc;

/// 명령이 실제로 닿는 앱 쪽 (화면 스레드 하나에서만 불린다).
pub trait Host {
    /// 모드 엔진 핸들 (앱 전체가 한 엔진을 나눠 쓴다 — 복구 대기·진행 중 실행은 엔진 안에 있다).
    fn mode_engine(&mut self) -> Result<Arc<Engine>, CoreError>;
    fn overview(&mut self) -> Result<Overview, CoreError>;
    /// 응답은 [`Payload::ProcessesTop`] (발표 모드면 이름이 가려진 것).
    fn processes_top(&mut self, n: usize) -> Result<Payload, CoreError>;
    fn config_get(&mut self, keys: Option<&[String]>) -> Result<Vec<SettingEntry>, CoreError>;
    fn config_set(&mut self, key: &str, value: &str) -> Result<SettingEntry, CoreError>;
    /// 응답은 [`Payload::Capabilities`].
    fn diagnostics(&mut self) -> Result<Payload, CoreError>;
    /// 반환 = 해제 전에 안전 모드였는가.
    fn safemode_clear(&mut self) -> Result<bool, CoreError>;
    fn subscribe_overview(&mut self);
    /// 저장공간 엔진(앱이 하나만 만든 것). 없으면 이유(`LOCAL_REFUSED`).
    fn storage(&mut self) -> Result<StorageService, CoreError> {
        Err(CoreError::text(ErrorCode::LocalRefused, "host.storage_unavailable"))
    }
    /// WinDirStat 이 설치돼 있는가(`storage.status.windirstat_installed` — 없으면 화면이 버튼을 만들지 않는다).
    fn windirstat_available(&mut self) -> bool {
        false
    }
    /// `config.set quarantine_root` — 엔진이 판정·저장·ack. 저장 뒤 막대 쪽 설정 알림은 호스트가 한다.
    fn storage_set_root(&mut self, value: &str, confirm_removable: bool) -> Result<SettingEntry, CoreError> {
        let s = self.storage()?;
        s.set_quarantine_root(value, confirm_removable, pcdeck_core::now_ms())
    }
    /// Claude Code 설정 병합 서비스(R4-T4b — `claude_job::service`). 없으면(Claude 폴더 없음·시험 모드에 `--claude-home` 없음)
    /// `None` — `claude.hook_status` 는 `claude_home_found:false`, 그 밖의 `claude.*` 는 `LOCAL_REFUSED`.
    fn claude_hooks(&mut self) -> Option<Arc<HookService>> {
        None
    }
    /// `claude.hook_status.signal` 판정에 쓸 사실(R4-T5a — 화면 스레드에서 DB 질의 3번 + 수신기 동작 여부). 없으면 `signal:null`.
    fn claude_signal_input(&mut self) -> Option<super::claude_job::SignalInput> {
        None
    }
    /// 발표 모드가 지금 켜져 있는가(R12-T4 — `tools.pcinfo.*` 의 기기 이름 가림·일련번호 거절). 화면 스레드에서만 읽는다. 모르면 참(가리는 쪽).
    fn presentation_active(&mut self) -> bool {
        true
    }
    /// "도구 → 이 PC 정보" 화면이 보이는가를 받아 대시보드 창의 캡처 제외를 맞춘다(R12-T6 — `dashboard.capture_view`, M-7 ①).
    /// 화면 스레드에서만 불린다. 창이 없거나 시험 호스트면 아무것도 하지 않는다(설정 켜짐·제외 안 됨 = 화면이 "보일 수 있습니다" 를 보인다).
    fn capture_view(&mut self, _sensitive: bool) -> super::capture_view::CaptureView {
        super::capture_view::CaptureView { wanted: true, excluded: false }
    }
}

/// 요청 한 건의 처리 방법.
pub enum Routed {
    /// 화면 스레드에서 이미 끝났다 — 응답 문자열.
    Reply(String),
    /// 대시보드 작업 스레드에서 돌리는 조회·편집 모드 명령.
    Mode(ModeJob),
    /// 앱의 모드 작업 스레드(`links::mode_request`)로 넘기는 동작 — 응답 봉투의 `id` 와 명령.
    App { id: i64, command: ModeCommand },
}

/// 작업 스레드가 낸 응답 한 건.
pub struct JobReply {
    pub text: String,
    /// 모드 목록을 바꿨다(저장·삭제 성공) — 화면 스레드가 막대·패널·트레이를 다시 읽게 한다
    pub presets_changed: bool,
}

/// 작업표에 든 해석이 끝난 명령 — 작업 모드·일괄 최적화(허용 목록을 통과한 것만)·저장공간(R3-T4).
enum JobCommand {
    Mode(Arc<Engine>, ModeCommand),
    Optimize(Arc<Engine>, OptimizeCommand),
    Storage(StorageService, StorageAny),
    /// 세 번째 = `claude.hook_status` 에 붙일 신호 사실(그 밖의 명령은 `None`)
    Claude(Arc<HookService>, ClaudeCommand, Option<super::claude_job::SignalInput>),
    /// 내 기기(R5-T7a) — 서비스는 작업 스레드에서 `app::with_peers` 로 잡는다
    Peers(PeersCommand),
    /// 구글 캘린더 주소 저장·지우기(R7 S4) — 손잡이는 작업 스레드에서 `calendar_ui::with_handle` 로 잡는다
    Calendar(CalendarCommand),
    /// 나의 기록(R7 S7) — 추이 질의·CSV 내보내기(`history_job.rs`)
    History(super::history_job::HistoryJob),
    /// 요약 내보내기(R6 S2) — 미리보기·저장(`summary_job.rs`)
    Summary(super::summary_job::SummaryJob),
    /// Windows 설정(R9-T4) — 서비스는 작업 스레드에서 `winset_job::run` 이 잡는다(`i18n.table` 은 여기까지 오지 않는다)
    Winset(WinsetCommand),
    /// 도구(R12-T4 — `tools.*`). 둘째 = 화면 스레드가 읽어 둔 발표 모드 여부. 조회는 작업 스레드에서(막대 스레드 0)
    Tools(ToolsCommand, bool),
    /// 시작 프로그램(R12-T1b — `tools.startup.*`). 서비스는 작업 스레드에서 `startup_job::run` 이 잡는다
    /// 둘째 = 목록(`list`)일 때 화면 스레드가 떠 둔 메모리 표시와 같은 프로세스 표본(R13 T-C D-12 메모리 칸)
    Startup(StartupCommand, Option<pcdeck_core::model::ProcessSnapshot>),
    /// 기본 앱(R12-T3 — `tools.apps.*`). 서비스는 작업 스레드에서 `apps_job::run` 이 잡는다
    Apps(AppsCommand),
    /// 예약 작업(R12-T2 — `tools.tasks.*`). 서비스는 작업 스레드에서 `tasks_job::run` 이 잡는다
    Tasks(TasksCommand),
    /// 메모리(R-042 — `memory.*`). 둘째 = 화면 스레드가 읽어 둔 발표 모드 여부. 프로세스 읽기는 작업 스레드에서
    Memory(MemoryCommand, bool),
}

/// 작업 스레드로 넘기는 명령 한 건 (엔진 핸들 + 해석이 끝난 명령).
pub struct ModeJob {
    id: i64,
    command: JobCommand,
}

impl ModeJob {
    #[cfg(test)]
    pub fn id(&self) -> i64 {
        self.id
    }

    pub fn command_name(&self) -> &'static str {
        match &self.command {
            JobCommand::Mode(_, c) => c.name(),
            JobCommand::Optimize(_, c) => c.name(),
            JobCommand::Storage(_, c) => c.name(),
            JobCommand::Claude(_, c, _) => c.name(),
            JobCommand::Peers(c) => super::peers_job::name(c),
            JobCommand::Calendar(c) => c.name(),
            JobCommand::History(h) => h.name(),
            JobCommand::Summary(s) => s.name(),
            JobCommand::Winset(c) => c.name(),
            JobCommand::Tools(c, _) => c.name(),
            JobCommand::Startup(c, _) => c.name(),
            JobCommand::Apps(c) => c.name(),
            JobCommand::Tasks(c) => c.name(),
            JobCommand::Memory(c, _) => c.name(),
        }
    }

    /// 응답 봉투의 `id`.
    pub fn id_for_reply(&self) -> i64 {
        self.id
    }

    /// 저장 대화상자가 먼저 필요한 작업인가(`history.export_csv`·`summary.export` — 경로를 고르기 전).
    pub fn needs_save_dialog(&self) -> bool {
        match &self.command {
            JobCommand::History(h) => h.needs_save_dialog(),
            JobCommand::Summary(s) => s.needs_save_dialog(),
            _ => false,
        }
    }

    /// 저장 대화상자의 이름·형식·기본 파일 이름(저장 대화상자가 필요한 작업이 아니면 `None`).
    pub fn save_spec(&self, offset: &super::history_job::LocalOffset) -> Option<super::history_job::SaveSpec> {
        match &self.command {
            JobCommand::History(h) if h.needs_save_dialog() => Some(h.save_spec(offset)),
            JobCommand::Summary(s) => s.save_spec(offset),
            _ => None,
        }
    }

    /// 저장 위치를 정한 같은 작업(저장 대화상자가 필요한 작업이 아니면 그대로).
    pub fn with_save_target(self, path: std::path::PathBuf) -> ModeJob {
        match self.command {
            JobCommand::History(h) => ModeJob { id: self.id, command: JobCommand::History(h.with_target_path(path)) },
            JobCommand::Summary(s) => ModeJob { id: self.id, command: JobCommand::Summary(s.with_target_path(path)) },
            command => ModeJob { id: self.id, command },
        }
    }

    /// 사용자가 저장 대화상자에서 취소했을 때의 응답 문자열.
    pub fn canceled_reply(&self) -> String {
        let value = match &self.command {
            JobCommand::Summary(_) => super::summary_job::SummaryJob::canceled_value(),
            _ => pcdeck_core::ipc::history::export_value(None),
        };
        self_reply(self.id, Ok(value))
    }

    /// 이 작업의 `id` 로 응답 문자열을 만든다(대화상자 취소·실패처럼 작업 스레드 없이 끝날 때).
    pub fn reply_value(&self, r: Result<pcdeck_core::json::Value, CoreError>) -> String {
        self_reply(self.id, r)
    }

    /// 엔진에 넘기고 응답 문자열을 만든다 (몇 초 걸릴 수 있다 — 화면 스레드에서 부르지 않는다).
    pub fn run(self) -> JobReply {
        match self.command {
            JobCommand::Mode(engine, command) => {
                let edits = matches!(command, ModeCommand::Save(_) | ModeCommand::Delete { .. });
                match handler::handle(&engine, command) {
                    Ok(p) => JobReply { text: Response::ok(self.id, Payload::Mode(p)).to_json(), presets_changed: edits },
                    Err(e) => JobReply { text: Response::error(Some(self.id), e).to_json(), presets_changed: false },
                }
            }
            JobCommand::Storage(svc, command) => match storage_handler::handle(&svc, command, pcdeck_core::now_ms()) {
                Ok(v) => JobReply { text: Response::ok(self.id, Payload::Storage(v)).to_json(), presets_changed: false },
                Err(e) => JobReply { text: Response::error(Some(self.id), e).to_json(), presets_changed: false },
            },
            JobCommand::Claude(svc, command, signal) => match super::claude_job::run(&svc, command, signal) {
                // 응답 값은 코어가 만든 그대로(`Payload::Storage` 는 값을 그대로 싣는 통로)
                Ok(v) => JobReply { text: Response::ok(self.id, Payload::Storage(v)).to_json(), presets_changed: false },
                Err(e) => JobReply { text: Response::error(Some(self.id), e).to_json(), presets_changed: false },
            },
            JobCommand::Peers(command) => {
                // 코드가 실리는 응답(`pairing.start_host`·`new_code`·`current_code`)은 직렬화한 뒤 값 사본을 지운다(R5-T8b, T8 발견 1 —
                // 응답 문자열은 페이지로 보낸 뒤 화면 스레드가 지운다, `webview::post_to_page`).
                let secret = pcdeck_core::ipc::peers::carries_code(&command);
                match super::peers_job::run(command) {
                    // 코드가 실린 응답: `Response::to_json` 은 값을 한 번 더 복사(clone)하므로 같은 봉투를 여기서 직접 만들고 쓴 뒤
                    // 지운다(바이트가 같다 — 시험 `peers_code_reply_envelope_matches_response_to_json`).
                    Ok(v) if secret => JobReply { text: peers_secret_reply(self.id, v), presets_changed: false },
                    // 응답 값은 코어가 만든 그대로(`Payload::Storage` 는 값을 그대로 싣는 통로)
                    Ok(v) => JobReply { text: Response::ok(self.id, Payload::Storage(v)).to_json(), presets_changed: false },
                    Err(e) => JobReply { text: Response::error(Some(self.id), e).to_json(), presets_changed: false },
                }
            }
            JobCommand::Calendar(command) => {
                let clear = command == CalendarCommand::ClearAddress;
                let r = calendar_run(command);
                if clear && r.is_err() {
                    // 지우기 실패(S4-15): 화면 스레드가 상태를 다시 읽어 켬 설정도 끈다(`calendar_ui::on_message`)
                    crate::calendar_ui::post_changed();
                }
                match r {
                    Ok(v) => JobReply { text: Response::ok(self.id, Payload::Storage(v)).to_json(), presets_changed: false },
                    Err(e) => JobReply { text: Response::error(Some(self.id), e).to_json(), presets_changed: false },
                }
            }
            JobCommand::History(job) => JobReply { text: self_reply(self.id, job.run()), presets_changed: false },
            JobCommand::Summary(job) => JobReply { text: self_reply(self.id, job.run()), presets_changed: false },
            JobCommand::Winset(command) => JobReply { text: self_reply(self.id, super::winset_job::run(command)), presets_changed: false },
            // 이 PC 정보: 값은 응답으로만 간다(DB·기록 없음 — AC-108). 응답 문자열은 페이지로 보낸 뒤 화면 스레드가 지운다(`post_wiped`)
            JobCommand::Tools(command, presentation) => JobReply {
                text: self_reply(
                    self.id,
                    pcdeck_core::ipc::tools::handle(&pcdeck_core::tools::pcinfo::SystemProbe, command, presentation),
                ),
                presets_changed: false,
            },
            // 시작 프로그램: 목록의 이름·명령줄은 응답으로만 간다(DB 에는 가린 이름과 바이트만 — M-7 ③)
            JobCommand::Startup(command, procs) => JobReply { text: self_reply(self.id, super::startup_job::run(command, procs)), presets_changed: false },
            // 기본 앱: 표시 이름은 응답으로만 간다(DB 에는 가린 패밀리 이름과 전체 이름·버전만 — M-7 ③)
            JobCommand::Apps(command) => JobReply { text: self_reply(self.id, super::apps_job::run(command)), presets_changed: false },
            // 예약 작업: 작업 이름·명령줄은 응답으로만 간다(DB 에는 가린 경로·상태·보관 해시만 — M-7 ③)
            JobCommand::Tasks(command) => JobReply { text: self_reply(self.id, super::tasks_job::run(command)), presets_changed: false },
            // Claude 세션 묶음: 이 PC 를 읽기만 한다. 이름 조각·숫자는 응답으로만 간다(DB·기록 없음)
            JobCommand::Memory(command, masked) => {
                JobReply { text: self_reply(self.id, pcdeck_core::ipc::memory::handle(command, masked)), presets_changed: false }
            }
            JobCommand::Optimize(engine, command) => {
                // ② 목록 저장은 내장 모드를 바꾼다 — 막대·패널이 새 목록을 읽게 한다
                let edits = matches!(command, OptimizeCommand::HeavySave { .. });
                match optimize_handler::handle(&engine, command) {
                    Ok(p) => JobReply { text: Response::ok(self.id, Payload::Optimize(p)).to_json(), presets_changed: edits },
                    Err(e) => JobReply { text: Response::error(Some(self.id), e).to_json(), presets_changed: false },
                }
            }
        }
    }

    /// 작업 스레드를 더 만들 수 없을 때의 응답.
    pub fn busy_reply(&self) -> String {
        Response::error(Some(self.id), busy("host.mode_queue_full")).to_json()
    }

    /// 작업 스레드 오류(만들지 못함·중간에 멈춤)의 응답.
    pub fn failed_reply(&self) -> String {
        Response::error(Some(self.id), CoreError::text(ErrorCode::Internal, "host.mode_request_failed"))
            .to_json()
    }
}

/// 값을 그대로 싣는 응답(`Payload::Storage` 는 값 통로) 또는 오류 응답.
fn self_reply(id: i64, r: Result<pcdeck_core::json::Value, CoreError>) -> String {
    match r {
        Ok(v) => Response::ok(id, Payload::Storage(v)).to_json(),
        Err(e) => Response::error(Some(id), e).to_json(),
    }
}

/// 대시보드가 받는 모드 명령인가 — 카운트다운 취소만 빼고 전부(머리말 표). 카운트다운은 막대의 말풍선에만 있다.
pub fn dashboard_allows(command: &ModeCommand) -> bool {
    !matches!(command, ModeCommand::CountdownCancel { .. })
}

/// 대시보드가 받는 일괄 최적화 명령인가 — 여기 적힌 다섯뿐이다. 실행(`optimize.apply`·`optimize.baseline_apply`)과 기준 상태 명령
/// (R-048)은 막대 패널 전용이다(F-18.9). 새 명령은 적기 전까지 거부된다.
pub fn dashboard_allows_optimize(command: &OptimizeCommand) -> bool {
    matches!(
        command,
        OptimizeCommand::Preview { .. }
            | OptimizeCommand::HeavyList
            | OptimizeCommand::HeavySave { .. }
            | OptimizeCommand::ProtectedList
            | OptimizeCommand::Runs { .. }
    )
}

/// 앱의 모드 작업 스레드(`links::mode_request`)로 넘기는 동작인가 — 상태를 바꾸고 오래 걸릴 수 있는 것.
pub fn goes_to_app(command: &ModeCommand) -> bool {
    matches!(
        command,
        ModeCommand::Apply { .. }
            | ModeCommand::Revert { .. }
            | ModeCommand::Keep { .. }
            | ModeCommand::MarkDone { .. }
            | ModeCommand::Relaunch { .. }
    )
}

/// 요청 한 건을 풀어 처리 방법을 정한다. 어떤 입력에도 응답이나 작업표를 낸다(오류도 `error` 응답).
pub fn route(text: &str, host: &mut dyn Host) -> Routed {
    if text.len() > MAX_REQUEST_BYTES {
        return Routed::Reply(Response::error(None, CoreError::invalid_text("host.request_too_large")).to_json());
    }
    // 봉투를 **한 번만** 푼다(S4-07 — 머리말 "구글 캘린더 명령"). 비밀이 실리는 두 묶음(캘린더 주소·페어링 코드)은 이 인자를 그대로
    // 넘겨 해석한다 — 다른 해석기가 원문을 다시 풀어 지우지 못하는 사본을 만들지 않는다. 봉투 오류는 어느 해석기든 같은 오류다.
    let (id, cmd, args) = match decode_envelope(text) {
        Ok(parts) => parts,
        Err(e) => return Routed::Reply(Response::error(e.id, e.error).to_json()),
    };
    // 이 PC 정보 화면의 캡처 제외(R12-T6 — 머리말 "도구 명령"): 대시보드 호스트 전용, 화면 스레드에서 창 속성 호출 둘로 바로 답한다
    if cmd == super::capture_view::CMD {
        return Routed::Reply(super::capture_view::reply(id, &args, |sensitive| host.capture_view(sensitive)));
    }
    // 시작 프로그램 묶음(R12-T1b) — 머리말 "도구 명령". 이 PC 정보 해석기(`ToolsRequest`)보다 **먼저**(그쪽은 `tools.startup.*` 를 UNSUPPORTED_TYPE 으로 돌려준다)
    if is_startup_family(&cmd) {
        return match StartupRequest::from_parts(id, &cmd, args) {
            Ok(Some(request)) => route_startup(request.id, request.command),
            Ok(None) => Routed::Reply(Response::error(Some(id), CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")).to_json()),
            Err(e) => Routed::Reply(Response::error(e.id, e.error).to_json()),
        };
    }
    // 기본 앱 묶음(R12-T3) — 같은 까닭으로 이 PC 정보 해석기보다 **먼저**
    // 예약 작업 묶음(R12-T2) — 같은 까닭으로 이 PC 정보 해석기보다 **먼저**
    if is_tasks_family(&cmd) {
        return match TasksRequest::from_parts(id, &cmd, args) {
            Ok(Some(request)) => route_tasks(request.id, request.command),
            Ok(None) => Routed::Reply(Response::error(Some(id), CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")).to_json()),
            Err(e) => Routed::Reply(Response::error(e.id, e.error).to_json()),
        };
    }
    if is_apps_family(&cmd) {
        return match AppsRequest::from_parts(id, &cmd, args) {
            Ok(Some(request)) => route_apps(request.id, request.command),
            Ok(None) => Routed::Reply(Response::error(Some(id), CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")).to_json()),
            Err(e) => Routed::Reply(Response::error(e.id, e.error).to_json()),
        };
    }
    // 도구 묶음(R12-T4) — 머리말 "도구 명령". 막대·패널 쪽 해석기보다 **먼저** 가른다(그쪽은 `tools.*` 를 `LOCAL_REFUSED` 로 거부 — 코어 `ipc::tools::gate`)
    if is_tools_family(&cmd) {
        return match ToolsRequest::from_parts(id, &cmd, args) {
            Ok(Some(request)) => Routed::Mode(ModeJob { id, command: JobCommand::Tools(request.command, host.presentation_active()) }),
            Ok(None) => Routed::Reply(Response::error(Some(id), CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")).to_json()),
            Err(e) => Routed::Reply(Response::error(e.id, e.error).to_json()),
        };
    }
    // 메모리 묶음(R-042) — 머리말 "메모리 명령". 막대·패널 쪽 해석기보다 **먼저**(그쪽은 `memory.*` 를 `LOCAL_REFUSED` 로 거부)
    if is_memory_family(&cmd) {
        return match MemoryRequest::from_parts(id, &cmd, args) {
            Ok(Some(request)) => Routed::Mode(ModeJob { id, command: JobCommand::Memory(request.command, host.presentation_active()) }),
            Ok(None) => Routed::Reply(Response::error(Some(id), CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")).to_json()),
            Err(e) => Routed::Reply(Response::error(e.id, e.error).to_json()),
        };
    }
    // 문서 묶음(R13 T-P) — 머리말 "문서 명령". 막대·패널 쪽 해석기보다 **먼저**(그쪽은 `docs.*` 를 `LOCAL_REFUSED` 로 거부). 앱에 담긴 글이라 화면 스레드에서 바로 답한다
    if is_docs_family(&cmd) {
        return match DocsRequest::from_parts(id, &cmd, args) {
            Ok(Some(request)) => {
                let DocsCommand::Get { doc } = request.command;
                Routed::Reply(self_reply(request.id, super::docs_view::get(doc)))
            }
            Ok(None) => Routed::Reply(Response::error(Some(id), CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")).to_json()),
            Err(e) => Routed::Reply(Response::error(e.id, e.error).to_json()),
        };
    }
    if is_calendar_family(&cmd) {
        return match CalendarRequest::from_parts(id, &cmd, args) {
            Ok(Some(request)) => route_calendar(request),
            Ok(None) => Routed::Reply(Response::error(Some(id), CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")).to_json()),
            Err(e) => Routed::Reply(Response::error(e.id, e.error).to_json()),
        };
    }
    // 나의 기록 묶음(R7 S7) — 머리말 "나의 기록 명령"
    if is_history_family(&cmd) {
        return match HistoryRequest::from_parts(id, &cmd, args) {
            Ok(Some(request)) => match super::history_job::route(request) {
                Ok((id, job)) => Routed::Mode(ModeJob { id, command: JobCommand::History(job) }),
                Err(reply) => Routed::Reply(reply),
            },
            Ok(None) => Routed::Reply(Response::error(Some(id), CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")).to_json()),
            Err(e) => Routed::Reply(Response::error(e.id, e.error).to_json()),
        };
    }
    // 요약 내보내기 묶음(R6 S2) — 머리말 "요약 내보내기 명령"
    if is_summary_family(&cmd) {
        return match SummaryRequest::from_parts(id, &cmd, args) {
            Ok(Some(request)) => match super::summary_job::route(request) {
                Ok((id, job)) => Routed::Mode(ModeJob { id, command: JobCommand::Summary(job) }),
                Err(reply) => Routed::Reply(reply),
            },
            Ok(None) => Routed::Reply(Response::error(Some(id), CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")).to_json()),
            Err(e) => Routed::Reply(Response::error(e.id, e.error).to_json()),
        };
    }
    // Windows 설정·언어 묶음(R9-T4) — 머리말 "Windows 설정·언어 명령"
    if is_winset_family(&cmd) {
        return match WinsetRequest::from_parts(id, &cmd, args) {
            Ok(Some(request)) => route_winset(request),
            Ok(None) => Routed::Reply(Response::error(Some(id), CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")).to_json()),
            Err(e) => Routed::Reply(Response::error(e.id, e.error).to_json()),
        };
    }
    // 업데이트 묶음(R6 S6) — 머리말 "업데이트 명령". 상태·확인·설치·다시 시작 모두 화면 스레드에서 바로(손잡이 메서드는 잠금·메시지 하나)
    if is_update_family(&cmd) {
        return match UpdateRequest::from_parts(id, &cmd, args) {
            Ok(Some(request)) => Routed::Reply(super::update_job::reply(request)),
            Ok(None) => Routed::Reply(Response::error(Some(id), CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")).to_json()),
            Err(e) => Routed::Reply(Response::error(e.id, e.error).to_json()),
        };
    }
    // 내 기기 묶음(R5-T7a) — 머리말 "내 기기 명령"(`pairing.enter_code` 에는 코드가 실린다 — R5-T8b, T8 발견 1)
    if is_peers_family(&cmd) {
        return match PeersRequest::from_parts(id, &cmd, args) {
            Ok(Some(request)) => route_peers(request),
            Ok(None) => Routed::Reply(Response::error(Some(id), CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")).to_json()),
            Err(e) => Routed::Reply(Response::error(e.id, e.error).to_json()),
        };
    }
    // 그 밖의 묶음에는 비밀이 없다 — 각 해석기가 원문을 다시 푼다(지금 인자는 버릴 때 지운다)
    drop(Args(args));
    // 대시보드 호스트 전용 조회(보호 이름 표) — core 명령 표에 없어서 decode_any 보다 먼저 본다
    if let Some(reply) = super::protect_names::try_reply(text) {
        return Routed::Reply(reply);
    }
    // 대시보드 호스트 전용 조회(막대를 표시할 모니터 목록, R7 S6) — 같은 방식, 화면 스레드에서 바로 센다
    if let Some(reply) = monitors::try_reply(text) {
        return Routed::Reply(reply);
    }
    // 대시보드 호스트 전용 조회(지금 화면 테마, R13-T-A2a) — 같은 방식. 앱 상태를 짧게 빌려 설정 값만 읽는다
    if let Some(reply) = super::theme_ipc::try_reply(text) {
        return Routed::Reply(reply);
    }
    // 저장공간 묶음(R3-T4) — 머리말 "저장공간 명령"
    match StorageRequest::decode(text) {
        Ok(Some(request)) => return route_storage(request, host),
        Ok(None) => {}
        Err(e) => return Routed::Reply(Response::error(e.id, e.error).to_json()),
    }
    // Claude Code 연결 묶음(R4-T4b) — 머리말 "Claude 연결 명령"
    match ClaudeRequest::decode(text) {
        Ok(Some(request)) => return route_claude(request, host),
        Ok(None) => {}
        Err(e) => return Routed::Reply(Response::error(e.id, e.error).to_json()),
    }
    let request = match decode_any(text) {
        Ok(r) => r,
        // `decode_any` 는 `optimize.*` 를 모른다 — 그 오류일 때만 일괄 최적화 해석기로 다시 본다(봉투 오류·버전 오류는 그대로)
        Err(e) if e.error.code == ErrorCode::UnsupportedType => return route_optimize(text, e, host),
        Err(e) => return Routed::Reply(Response::error(e.id, e.error).to_json()),
    };
    match request {
        AnyRequest::Core(request) => {
            let id = request.id;
            Routed::Reply(match dispatch(request.command, host) {
                Ok(payload) => Response::ok(id, payload).to_json(),
                Err(e) => Response::error(Some(id), e).to_json(),
            })
        }
        AnyRequest::Mode(request) => {
            if !dashboard_allows(&request.command) {
                let e = CoreError::text(ErrorCode::UnsupportedType, "host.countdown_cancel_balloon");
                return Routed::Reply(Response::error(Some(request.id), e).to_json());
            }
            if let ModeCommand::Apply { trigger, preview_token, .. } = &request.command
                && (*trigger != ScreenTrigger::Manual || preview_token.is_none())
            {
                // 대시보드의 적용은 미리보기를 거친 수동 적용만(토큰 필수) — 자동 적용(토큰 없음)은 막대의 카운트다운 몫
                let e = CoreError::invalid_text("host.apply_needs_preview");
                return Routed::Reply(Response::error(Some(request.id), e).to_json());
            }
            if goes_to_app(&request.command) {
                return Routed::App { id: request.id, command: request.command };
            }
            match host.mode_engine() {
                Ok(engine) => Routed::Mode(ModeJob { id: request.id, command: JobCommand::Mode(engine, request.command) }),
                Err(e) => Routed::Reply(Response::error(Some(request.id), e).to_json()),
            }
        }
    }
}

/// `decode_any` 가 `UNSUPPORTED_TYPE` 로 돌려준 요청을 일괄 최적화 해석기로 본다. `first` = 그 첫 오류.
/// 일괄 최적화 명령이 아니면(해석기도 UNSUPPORTED_TYPE) 첫 오류를 그대로 돌려주고, 일괄 최적화 명령인데 인자가 틀리면 그 이유를 준다.
fn route_optimize(text: &str, first: RequestError, host: &mut dyn Host) -> Routed {
    let request = match OptimizeRequest::decode(text) {
        Ok(r) => r,
        Err(e) if e.error.code != ErrorCode::UnsupportedType => {
            return Routed::Reply(Response::error(e.id, e.error).to_json());
        }
        Err(_) => return Routed::Reply(Response::error(first.id, first.error).to_json()),
    };
    // 엔진을 만나기 전에 거른다: 대시보드는 ①·② 를 실행하지 않는다
    if !dashboard_allows_optimize(&request.command) {
        let e = CoreError::text(ErrorCode::LocalRefused, "host.optimize_panel_only");
        return Routed::Reply(Response::error(Some(request.id), e).to_json());
    }
    match host.mode_engine() {
        Ok(engine) => Routed::Mode(ModeJob { id: request.id, command: JobCommand::Optimize(engine, request.command) }),
        Err(e) => Routed::Reply(Response::error(Some(request.id), e).to_json()),
    }
}

/// Windows 설정·언어 명령: `i18n.table` 은 메모리 표라 화면 스레드에서 바로(서비스가 없어도 준다), 나머지는 작업 스레드. 서비스가 없으면 `LOCAL_REFUSED`.
fn route_winset(request: WinsetRequest) -> Routed {
    let id = request.id;
    if let WinsetCommand::I18nTable { lang } = request.command {
        let table = pcdeck_core::ipc::winset::payload::table_value(lang.unwrap_or_else(pcdeck_core::i18n::current));
        return Routed::Reply(self_reply(id, Ok(table)));
    }
    if !super::winset_job::available() {
        return Routed::Reply(Response::error(Some(id), super::winset_job::unavailable()).to_json());
    }
    Routed::Mode(ModeJob { id, command: JobCommand::Winset(request.command) })
}

/// 시작 프로그램 명령: 서비스가 없으면 `LOCAL_REFUSED`, 있으면 모두 작업 스레드(열거·레지스트리·DB — 화면 스레드에서 하지 않는다).
fn route_startup(id: i64, command: StartupCommand) -> Routed {
    if !super::startup_job::available() {
        return Routed::Reply(Response::error(Some(id), super::startup_job::unavailable()).to_json());
    }
    // 목록이면 메모리 칸의 원본(메모리 표시와 같은 수집기 표본)을 화면 스레드에서 떠 둔다 — 작업 스레드는 앱 상태를 빌리지 않는다
    let procs = if command == StartupCommand::List { super::host::memory_snapshot() } else { None };
    Routed::Mode(ModeJob { id, command: JobCommand::Startup(command, procs) })
}

/// 기본 앱 명령: 서비스가 없으면 `LOCAL_REFUSED`, 있으면 모두 작업 스레드(WinRT 열거·제거·DB — 화면 스레드에서 하지 않는다).
fn route_apps(id: i64, command: AppsCommand) -> Routed {
    if !super::apps_job::available() {
        return Routed::Reply(Response::error(Some(id), super::apps_job::unavailable()).to_json());
    }
    Routed::Mode(ModeJob { id, command: JobCommand::Apps(command) })
}

/// 예약 작업 명령: 서비스가 없으면 `LOCAL_REFUSED`, 있으면 모두 작업 스레드(COM 열거·동작·DB — 화면 스레드에서 하지 않는다).
fn route_tasks(id: i64, command: TasksCommand) -> Routed {
    if !super::tasks_job::available() {
        return Routed::Reply(Response::error(Some(id), super::tasks_job::unavailable()).to_json());
    }
    Routed::Mode(ModeJob { id, command: JobCommand::Tasks(command) })
}

/// Claude 연결 명령: 서비스가 있으면 모두 작업 스레드(설정 파일 읽기·해시·쓰기). 없으면 상태는 `claude_home_found:false`(F-04.1 —
/// 화면이 카드를 만들지 않는다), 그 밖은 `LOCAL_REFUSED`.
fn route_claude(request: ClaudeRequest, host: &mut dyn Host) -> Routed {
    let id = request.id;
    match host.claude_hooks() {
        Some(svc) => {
            // 신호 사실은 DB 를 쥔 화면 스레드에서 읽고(질의 3번), 판정은 작업 스레드가 설정 파일 상태와 합쳐 한다
            let signal = if request.command == ClaudeCommand::HookStatus { host.claude_signal_input() } else { None };
            Routed::Mode(ModeJob { id, command: JobCommand::Claude(svc, request.command, signal) })
        }
        None => Routed::Reply(match request.command {
            ClaudeCommand::HookStatus => Response::ok(id, Payload::Storage(super::claude_job::unavailable_status())).to_json(),
            _ => Response::error(Some(id), CoreError::text(ErrorCode::LocalRefused, "hooks.error.no_home"))
                .to_json(),
        }),
    }
}

/// 코드가 실린 내 기기 응답(`pairing.start_host`·`new_code`·`current_code`)의 봉투 `{"id":…,"ok":…}` 를 만들고, 쓴 값(코드 글자
/// 사본)은 지운다(R5-T8b, T8 발견 1). `Response::ok(id, Payload::Storage(v)).to_json()` 과 같은 바이트다(키 순서 `id`·`ok`).
///
/// R5-T8c: 직렬화기(`json::to_string`)는 빈 문자열에서 시작해 자라므로, 코드를 실은 채 직렬화하면 자라며 버린 옛 버퍼(32·64바이트 —
/// `{"id":…,"ok":{"code":"<코드>"` 를 담는다)가 지우지 못한 채 해제된다(덤프의 `"code":"` 문맥 판정 대상). 그래서 코드 글자를 **같은
/// 길이의 자리표시**(`#`)로 바꿔 직렬화하고, 결과와 같은 길이로 한 번에 잡은 새 문자열에 코드를 끼워 넣는다. 코드가 이스케이프가
/// 필요 없는 ASCII 영숫자가 아니거나 자리표시를 찾지 못하면(형식이 바뀐 경우) 예전처럼 그대로 직렬화한다 — 바이트는 같다.
fn peers_secret_reply(id: i64, mut v: pcdeck_core::json::Value) -> String {
    use pcdeck_core::json::{self, Value};
    use pcdeck_core::peers::crypto::wipe_string;
    // 코드 글자를 꺼내고 그 자리에 같은 길이 자리표시.
    let mut secret: Option<String> = None;
    if let Value::Object(o) = &mut v
        && let Some(slot) = o.get_mut("code")
        && let Value::String(s) = slot
        && !s.is_empty()
        && s.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        let placeholder = "#".repeat(s.len());
        secret = Some(std::mem::replace(s, placeholder));
    }
    let mut envelope = Value::object([("id", Value::from(Some(id))), ("ok", v)]);
    let mut shaped = json::to_string(&envelope);
    let out = match secret.as_mut() {
        Some(code) => {
            let marker = format!("\"code\":\"{}\"", "#".repeat(code.len()));
            match shaped.find(&marker) {
                Some(at) => {
                    let start = at + "\"code\":\"".len();
                    let mut text = String::with_capacity(shaped.len());
                    text.push_str(&shaped[..start]);
                    text.push_str(code);
                    text.push_str(&shaped[start + code.len()..]);
                    text
                }
                None => {
                    // 자리표시를 찾지 못함 — 코드를 되돌려 예전 방식(바이트가 같다).
                    if let Value::Object(env) = &mut envelope
                        && let Some(Value::Object(ok)) = env.get_mut("ok")
                        && let Some(Value::String(s)) = ok.get_mut("code")
                    {
                        *s = std::mem::take(code);
                    }
                    json::to_string(&envelope)
                }
            }
        }
        None => std::mem::take(&mut shaped),
    };
    if let Some(code) = secret.as_mut() {
        wipe_string(code);
    }
    wipe_string(&mut shaped);
    pcdeck_core::ipc::peers::wipe_value(&mut envelope);
    out
}

/// 내 기기 명령: 대시보드가 받지 않는 두 명령만 거르고, 나머지는 모두 작업 스레드(네트워크·DB — 서비스 자리 잠금은 꺼낼 때만, R5-T7c).
fn route_peers(request: PeersRequest) -> Routed {
    if let Some(why) = super::peers_job::refused(&request.command) {
        return Routed::Reply(Response::error(Some(request.id), CoreError::text(ErrorCode::UnsupportedType, why)).to_json());
    }
    Routed::Mode(ModeJob { id: request.id, command: JobCommand::Peers(request.command) })
}

/// 캘린더 명령: 상태·새로 고침은 화면 스레드에서 바로, 주소 저장·지우기는 작업 스레드(요구 3 — DPAPI·파일 쓰기를 화면 스레드 밖에서).
fn route_calendar(request: CalendarRequest) -> Routed {
    let id = request.id;
    match request.command {
        CalendarCommand::Status | CalendarCommand::Refresh => Routed::Reply(match calendar_run(request.command) {
            Ok(v) => Response::ok(id, Payload::Storage(v)).to_json(),
            Err(e) => Response::error(Some(id), e).to_json(),
        }),
        command => Routed::Mode(ModeJob { id, command: JobCommand::Calendar(command) }),
    }
}

/// 손잡이를 잡고 코어 처리기로. 없으면 `LOCAL_REFUSED`(안전 모드·시작 실패).
fn calendar_run(command: CalendarCommand) -> Result<pcdeck_core::json::Value, CoreError> {
    let mut command = Some(command);
    crate::calendar_ui::with_handle(|h| pcdeck_core::ipc::calendar::handle(h, command.take().expect("once")))
        .unwrap_or_else(|| Err(CoreError::text(ErrorCode::LocalRefused, CALENDAR_UNAVAILABLE_KEY)))
}

/// 캘린더 손잡이가 없을 때(안전 모드·시작 실패)의 문구 키 (R7 S4 화면 — 03 `[R7 S4 화면]` 의 한국어 문구가 이 키의 한국어).
pub const CALENDAR_UNAVAILABLE_KEY: &str = "host.calendar_unavailable";

/// 저장공간 명령: 상태·취소는 바로(화면 스레드, 메모리만), 그 밖은 작업 스레드. 엔진이 없으면 상태 = `available:false`.
fn route_storage(request: StorageRequest, host: &mut dyn Host) -> Routed {
    let id = request.id;
    let svc = match host.storage() {
        Ok(s) => s,
        Err(e) => {
            if request.command == StorageAny::Storage(pcdeck_core::ipc::storage::StorageCommand::Status) {
                let v = storage_handler::unavailable_status_of(&e);
                return Routed::Reply(Response::ok(id, Payload::Storage(v)).to_json());
            }
            return Routed::Reply(Response::error(Some(id), e).to_json());
        }
    };
    if request.command.is_instant() {
        let reply = if request.command == StorageAny::Storage(pcdeck_core::ipc::storage::StorageCommand::Status) {
            Ok(storage_handler::status_value(&svc, host.windirstat_available()))
        } else {
            storage_handler::handle(&svc, request.command, pcdeck_core::now_ms())
        };
        return Routed::Reply(match reply {
            Ok(v) => Response::ok(id, Payload::Storage(v)).to_json(),
            Err(e) => Response::error(Some(id), e).to_json(),
        });
    }
    Routed::Mode(ModeJob { id, command: JobCommand::Storage(svc, request.command) })
}

/// 요청 한 건 -> 응답 JSON 한 건 (조회·편집 모드 명령도 이 자리에서 끝까지 돌린다 — 시험·동기 호출용. 웹뷰는 [`route`]
/// 를 쓴다). 앱 작업 스레드로 가는 동작은 시험에서 `{"id":..,"routed":"app","cmd":..}` 로 표시만 한다.
#[cfg(test)]
pub fn handle(text: &str, host: &mut dyn Host) -> String {
    match route(text, host) {
        Routed::Reply(r) => r,
        Routed::Mode(job) => job.run().text,
        Routed::App { id, command } => format!(r#"{{"id":{id},"routed":"app","cmd":"{}"}}"#, command.name()),
    }
}

fn dispatch(command: Command, host: &mut dyn Host) -> Result<Payload, CoreError> {
    Ok(match command {
        Command::OverviewGet => Payload::Overview(host.overview()?),
        Command::OverviewSubscribe => {
            host.subscribe_overview();
            Payload::Subscribed { topic: "overview" }
        }
        Command::ProcessesTop { n } => host.processes_top(usize::from(n))?,
        Command::ConfigGet { keys } => Payload::Config(host.config_get(keys.as_deref())?),
        Command::ConfigSet { key, value } => Payload::ConfigSet(host.config_set(&key, &value)?),
        Command::DiagnosticsCapabilities => host.diagnostics()?,
        Command::SafeModeClear => Payload::SafeModeCleared { was_active: host.safemode_clear()? },
        Command::ConfigSetQuarantineRoot { value, confirm_removable } => {
            Payload::ConfigSet(host.storage_set_root(&value, confirm_removable)?)
        }
    })
}

/// 앱 상태를 빌리지 못했거나 값이 아직 없을 때의 `BUSY` 오류 — `key` 는 문구 표 키(응답 `message` 가 응답 언어로 풀린다).
/// 시험 도우미가 아니라 호스트 구현들이 공유한다.
pub fn busy(key: &'static str) -> CoreError {
    CoreError::text(ErrorCode::Busy, key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pcdeck_core::ipc::RuntimeStatus;
    use pcdeck_core::json::{self, Value};
    use pcdeck_core::model::ProcessGroup;
    use pcdeck_core::settings::ApplyState;

    #[derive(Default)]
    struct Fake {
        engine: Option<Arc<Engine>>,
        calls: Vec<String>,
        safe_active: bool,
    }

    fn entry(key: &str, value: &str, state: Option<ApplyState>) -> SettingEntry {
        SettingEntry {
            key: key.into(),
            value: value.into(),
            is_default: state.is_none(),
            consumer: "bar_window".into(),
            updated_at_ms: Some(5),
            state,
        }
    }

    impl Host for Fake {
        fn mode_engine(&mut self) -> Result<Arc<Engine>, CoreError> {
            self.calls.push("mode_engine".into());
            self.engine.clone().ok_or_else(|| busy("host.mode_not_ready"))
        }
        fn overview(&mut self) -> Result<Overview, CoreError> {
            self.calls.push("overview".into());
            Ok(Overview {
                ts_ms: 1,
                commit_used_bytes: 23_085_449_216, // 21.5 GB (2^30)
                commit_limit_bytes: 37_257_367_347, // 34.7 GB
                avail_phys_min_5min_bytes: Some(751_619_276),
                disk_free_bytes: Some(1),
                disk_total_bytes: Some(2),
                open_alert_count: 0,
            })
        }
        fn processes_top(&mut self, n: usize) -> Result<Payload, CoreError> {
            self.calls.push(format!("processes_top({n})"));
            Ok(Payload::ProcessesTop {
                snapshot_ts_ms: 1,
                groups: vec![ProcessGroup {
                    exe_name: "chrome.exe".into(),
                    process_count: 3,
                    commit_bytes: Some(10),
                    working_set_bytes: None,
                    cpu_percent_avg: None,
                }],
                unreadable_count: 47,
            })
        }
        fn config_get(&mut self, keys: Option<&[String]>) -> Result<Vec<SettingEntry>, CoreError> {
            self.calls.push(format!("config_get({keys:?})"));
            Ok(vec![entry("capture_exclude", "1", Some(ApplyState::Pending))])
        }
        fn config_set(&mut self, key: &str, value: &str) -> Result<SettingEntry, CoreError> {
            self.calls.push(format!("config_set({key},{value})"));
            if key == "telemetry_enabled" {
                return Err(CoreError::invalid("이 설정은 바꿀 수 없습니다"));
            }
            Ok(entry(key, value, Some(ApplyState::Pending)))
        }
        fn diagnostics(&mut self) -> Result<Payload, CoreError> {
            self.calls.push("diagnostics".into());
            Ok(Payload::Capabilities {
                items: Vec::new(),
                self_sample: None,
                self_memory_limit_mib: 100,
                runtime: RuntimeStatus::default(),
            })
        }
        fn safemode_clear(&mut self) -> Result<bool, CoreError> {
            self.calls.push("safemode_clear".into());
            Ok(std::mem::take(&mut self.safe_active))
        }
        fn subscribe_overview(&mut self) {
            self.calls.push("subscribe".into());
        }
    }

    fn run(text: &str) -> (Value, Fake) {
        let mut fake = Fake::default();
        let out = handle(text, &mut fake);
        (json::parse(&out).unwrap_or_else(|e| panic!("응답이 JSON 이 아님: {out} ({e:?})")), fake)
    }

    fn error_of(v: &Value) -> (String, String) {
        let e = v.get("error").unwrap_or_else(|| panic!("error 응답이어야 함: {v:?}"));
        (e.get("code").unwrap().as_str().unwrap().to_owned(), e.get("message_ko").unwrap().as_str().unwrap().to_owned())
    }

    #[test]
    fn every_command_gets_an_ok_response_with_its_id() {
        for (text, call) in [
            (r#"{"v":1,"id":1,"cmd":"overview.get"}"#, "overview"),
            (r#"{"v":1,"id":2,"cmd":"processes.top","args":{"n":5}}"#, "processes_top(5)"),
            (r#"{"v":1,"id":3,"cmd":"config.get"}"#, "config_get(None)"),
            (r#"{"v":1,"id":4,"cmd":"config.set","args":{"key":"bar_show_disk","value":"1"}}"#, "config_set(bar_show_disk,1)"),
            (r#"{"v":1,"id":5,"cmd":"diagnostics.capabilities"}"#, "diagnostics"),
            (r#"{"v":1,"id":6,"cmd":"safemode.clear"}"#, "safemode_clear"),
            (r#"{"v":1,"id":7,"cmd":"overview.subscribe"}"#, "subscribe"),
        ] {
            let (v, fake) = run(text);
            assert!(v.get("ok").is_some(), "{text} -> {v:?}");
            assert!(v.get("error").is_none());
            assert_eq!(fake.calls, [call], "{text}");
        }
        let (v, _) = run(r#"{"v":1,"id":9007199254740991,"cmd":"overview.get"}"#);
        assert_eq!(v.get("id").unwrap().as_i64(), Some(9_007_199_254_740_991));
    }

    #[test]
    fn overview_values_reach_the_page_unchanged() {
        let (v, _) = run(r#"{"v":1,"id":1,"cmd":"overview.get"}"#);
        let ok = v.get("ok").unwrap();
        assert_eq!(ok.get("commit_used_bytes").unwrap().as_i64(), Some(23_085_449_216));
        assert_eq!(ok.get("level").unwrap().as_str(), Some("normal"));
        assert_eq!(ok.get("level_ko").unwrap().as_str(), Some("정상"));
        let (v, _) = run(r#"{"v":1,"id":2,"cmd":"processes.top"}"#);
        assert_eq!(v.get("ok").unwrap().get("unreadable_count").unwrap().as_i64(), Some(47));
    }

    /// 잘못된 봉투·모르는 명령은 코어를 건드리지 않고 오류 응답으로 끝난다.
    #[test]
    fn malformed_or_unknown_requests_are_refused_without_touching_the_host() {
        let cases: [(&str, &str, bool); 15] = [
            ("not json at all", "INVALID_REQUEST", false),
            ("", "INVALID_REQUEST", false),
            ("[]", "INVALID_REQUEST", false),
            ("42", "INVALID_REQUEST", false),
            ("null", "INVALID_REQUEST", false),
            (r#"{"v":1,"cmd":"overview.get"}"#, "INVALID_REQUEST", false), // id 없음
            (r#"{"v":1,"id":-1,"cmd":"overview.get"}"#, "INVALID_REQUEST", false),
            (r#"{"v":1,"id":1.5,"cmd":"overview.get"}"#, "INVALID_REQUEST", false),
            (r#"{"v":1,"id":9007199254740992,"cmd":"overview.get"}"#, "INVALID_REQUEST", false), // 2^53
            (r#"{"v":1,"id":3,"cmd":"overview.get","extra":1}"#, "INVALID_REQUEST", true),
            (r#"{"v":1,"id":3,"cmd":"overview.get","args":[]}"#, "INVALID_REQUEST", true),
            (r#"{"v":1,"id":3,"cmd":"overview.get","args":{"x":1}}"#, "INVALID_REQUEST", true),
            (r#"{"v":2,"id":3,"cmd":"overview.get"}"#, "UNSUPPORTED_VERSION", true),
            (r#"{"v":1,"id":3,"cmd":"storage.wipe"}"#, "UNSUPPORTED_TYPE", true),
            (r#"{"v":1,"id":3,"cmd":"processes.kill","args":{"pid":4}}"#, "UNSUPPORTED_TYPE", true),
        ];
        for (text, code, has_id) in cases {
            let (v, fake) = run(text);
            assert_eq!(error_of(&v).0, code, "{text}");
            assert!(v.get("ok").is_none(), "{text}");
            assert!(fake.calls.is_empty(), "{text} -> {:?}", fake.calls);
            let id = v.get("id").unwrap();
            if has_id {
                assert_eq!(id.as_i64(), Some(3), "{text}");
            } else {
                assert!(matches!(id, Value::Null), "{text}");
            }
        }
    }

    #[test]
    fn oversize_and_too_deep_messages_are_rejected() {
        let big = format!(r#"{{"v":1,"id":1,"cmd":"config.set","args":{{"key":"presentation_apps","value":"{}"}}}}"#, "a".repeat(MAX_REQUEST_BYTES));
        assert!(big.len() > MAX_REQUEST_BYTES);
        let (v, fake) = run(&big);
        assert_eq!(error_of(&v), ("INVALID_REQUEST".to_owned(), "요청이 너무 큽니다".to_owned()));
        assert!(fake.calls.is_empty());
        // 상한 안쪽의 큰 메시지는 코어가 보되, 인자 규칙으로 거부된다 (키 이름이 틀림)
        let deep = format!("{}{}", "[".repeat(100), "]".repeat(100));
        let (v, fake) = run(&format!(r#"{{"v":1,"id":2,"cmd":"overview.get","args":{{"a":{deep}}}}}"#));
        assert_eq!(error_of(&v).0, "INVALID_REQUEST");
        assert!(fake.calls.is_empty());
    }

    #[test]
    fn argument_rules_come_from_the_core() {
        for text in [
            r#"{"v":1,"id":1,"cmd":"processes.top","args":{"n":0}}"#,
            r#"{"v":1,"id":1,"cmd":"processes.top","args":{"n":51}}"#,
            r#"{"v":1,"id":1,"cmd":"processes.top","args":{"n":"5"}}"#,
            r#"{"v":1,"id":1,"cmd":"config.get","args":{"keys":["no_such_key"]}}"#,
            r#"{"v":1,"id":1,"cmd":"config.set","args":{"key":"capture_exclude"}}"#,
            r#"{"v":1,"id":1,"cmd":"config.set","args":{"key":"capture_exclude","value":1}}"#,
            r#"{"v":1,"id":1,"cmd":"safemode.clear","args":{"force":true}}"#,
        ] {
            let (v, fake) = run(text);
            assert_eq!(error_of(&v).0, "INVALID_REQUEST", "{text}");
            assert!(fake.calls.is_empty(), "{text}");
        }
    }

    #[test]
    fn host_errors_become_error_responses() {
        let (v, fake) = run(r#"{"v":1,"id":8,"cmd":"config.set","args":{"key":"telemetry_enabled","value":"1"}}"#);
        assert_eq!(error_of(&v), ("INVALID_REQUEST".to_owned(), "이 설정은 바꿀 수 없습니다".to_owned()));
        assert_eq!(v.get("id").unwrap().as_i64(), Some(8));
        assert_eq!(fake.calls.len(), 1);
    }

    /// R4-T4b: 서비스가 없는 호스트(Claude 폴더 없음)에서 `claude.*` — 상태는 "홈 없음", 쓰기 길은 거부, 호스트의 다른 곳은 안 건드린다.
    #[test]
    fn claude_commands_without_a_service_say_no_home_or_refuse() {
        let (v, fake) = run(r#"{"v":1,"id":21,"cmd":"claude.hook_status"}"#);
        let ok = v.get("ok").unwrap();
        assert_eq!(ok.get("claude_home_found").unwrap().as_bool(), Some(false));
        assert_eq!(ok.get("state").unwrap().as_str(), Some("unavailable"));
        assert_eq!(v.get("id").unwrap().as_i64(), Some(21));
        for text in [
            r#"{"v":1,"id":22,"cmd":"claude.hook_preview","args":{"action":"install"}}"#,
            r#"{"v":1,"id":23,"cmd":"claude.hook_install","args":{"token":"hk1-1"}}"#,
            r#"{"v":1,"id":24,"cmd":"claude.hook_remove","args":{"token":"hk1-1"}}"#,
        ] {
            let (v, _) = run(text);
            assert_eq!(error_of(&v).0, "LOCAL_REFUSED", "{text}");
        }
        // 인자 규칙은 코어가 — 모르는 명령·키는 거부
        let (v, _) = run(r#"{"v":1,"id":25,"cmd":"claude.hook_write_raw"}"#);
        assert_eq!(error_of(&v).0, "UNSUPPORTED_TYPE");
        let (v, _) = run(r#"{"v":1,"id":26,"cmd":"claude.hook_install","args":{"token":"t","force":true}}"#);
        assert_eq!(error_of(&v).0, "INVALID_REQUEST");
        assert!(fake.calls.is_empty(), "{:?}", fake.calls);
    }

    /// R5-T7a: 내 기기 명령 — 해석은 코어(모르는 명령·인자 거부), 대시보드가 받지 않는 두 명령은 거부, 나머지는 작업 스레드로 가고
    /// 서비스가 없는 시험 빌드에서는 `LOCAL_REFUSED`. 호스트(앱 상태)는 건드리지 않는다.
    #[test]
    fn peers_commands_go_to_the_worker_and_events_are_not_drained_here() {
        let (v, fake) = run(r#"{"v":1,"id":31,"cmd":"peers.list"}"#);
        assert_eq!(error_of(&v), ("LOCAL_REFUSED".to_owned(), pcdeck_core::i18n::ko(super::super::peers_job::UNAVAILABLE_KEY).to_owned()));
        assert_eq!(v.get("id").unwrap().as_i64(), Some(31));
        assert!(fake.calls.is_empty(), "{:?}", fake.calls);
        let mut fake = Fake::default();
        match route(r#"{"v":1,"id":32,"cmd":"pairing.discover"}"#, &mut fake) {
            Routed::Mode(job) => assert_eq!((job.id(), job.command_name()), (32, "pairing.discover")),
            _ => panic!("작업 스레드로 가야 함"),
        }
        for (text, code) in [
            (r#"{"v":1,"id":33,"cmd":"peers.events"}"#, "UNSUPPORTED_TYPE"),
            (r#"{"v":1,"id":34,"cmd":"peers.set_fast_poll","args":{"on":false}}"#, "UNSUPPORTED_TYPE"),
            (r#"{"v":1,"id":35,"cmd":"peers.remote_power"}"#, "UNSUPPORTED_TYPE"),
            (r#"{"v":1,"id":36,"cmd":"peers.no_such"}"#, "UNSUPPORTED_TYPE"),
            (r#"{"v":1,"id":37,"cmd":"pairing.enter_code","args":{"code":"12a456"}}"#, "INVALID_REQUEST"),
            (r#"{"v":1,"id":38,"cmd":"peers.list","args":{"x":1}}"#, "INVALID_REQUEST"),
        ] {
            let (v, fake) = run(text);
            assert_eq!(error_of(&v).0, code, "{text}");
            assert!(fake.calls.is_empty(), "{text}");
        }
        // 오류 응답에도 코드 값이 실리지 않는다(I-P1)
        let (v, _) = run(r#"{"v":1,"id":39,"cmd":"pairing.enter_code","args":{"code":"987654","x":1}}"#);
        assert!(!json::to_string(&v).contains("987654"));
    }

    /// R7 S7: 나의 기록 명령 — 해석은 코어(모르는 명령·인자 거부, 저장 경로 인자 없음), 앱 상태가 없는 시험 빌드에서는 `LOCAL_REFUSED`
    /// "이 실행에서는 기록을 읽을 수 없습니다". 호스트(앱 상태 trait)는 건드리지 않는다.
    #[test]
    fn history_commands_are_parsed_by_the_core_and_refused_without_an_app() {
        let (v, fake) = run(r#"{"v":1,"id":41,"cmd":"history.series","args":{"range":"7d"}}"#);
        assert_eq!(error_of(&v), ("LOCAL_REFUSED".to_owned(), pcdeck_core::ipc::history::text::UNAVAILABLE.to_owned()));
        assert_eq!(v.get("id").unwrap().as_i64(), Some(41));
        assert!(fake.calls.is_empty(), "{:?}", fake.calls);
        for (text, code) in [
            (r#"{"v":1,"id":42,"cmd":"history.series","args":{"range":"1y"}}"#, "INVALID_REQUEST"),
            (r#"{"v":1,"id":43,"cmd":"history.export_csv","args":{"range":"24h","path":"C:\\x.csv"}}"#, "INVALID_REQUEST"),
            (r#"{"v":1,"id":44,"cmd":"history.export_csv"}"#, "INVALID_REQUEST"),
            (r#"{"v":1,"id":45,"cmd":"history.purge"}"#, "UNSUPPORTED_TYPE"),
        ] {
            let (v, fake) = run(text);
            assert_eq!(error_of(&v).0, code, "{text}");
            assert!(fake.calls.is_empty(), "{text}");
        }
    }

    /// R6 S2: 요약 명령 — 해석은 코어(모르는 명령·별칭 규칙·저장 경로 인자 거부), 앱 상태가 없는 시험 빌드에서는 `LOCAL_REFUSED`
    /// "이 실행에서는 요약을 만들 수 없습니다". 호스트(앱 상태 trait)는 건드리지 않는다.
    #[test]
    fn summary_commands_are_parsed_by_the_core_and_refused_without_an_app() {
        let token = "0123456789abcdef0123456789abcdef";
        for (text, id) in [
            (r#"{"v":1,"id":51,"cmd":"summary.preview","args":{"alias":"pc1"}}"#.to_owned(), 51),
            (format!(r#"{{"v":1,"id":52,"cmd":"summary.export","args":{{"token":"{token}"}}}}"#), 52),
        ] {
            let (v, fake) = run(&text);
            assert_eq!(error_of(&v), ("LOCAL_REFUSED".to_owned(), pcdeck_core::ipc::summary::text::UNAVAILABLE.to_owned()), "{text}");
            assert_eq!(v.get("id").unwrap().as_i64(), Some(id));
            assert!(fake.calls.is_empty(), "{:?}", fake.calls);
        }
        for (text, code) in [
            (r#"{"v":1,"id":53,"cmd":"summary.preview","args":{"alias":"a/b"}}"#.to_owned(), "INVALID_REQUEST"),
            (format!(r#"{{"v":1,"id":54,"cmd":"summary.export","args":{{"token":"{token}","path":"C:\\x.json"}}}}"#), "INVALID_REQUEST"),
            (r#"{"v":1,"id":55,"cmd":"summary.export"}"#.to_owned(), "INVALID_REQUEST"),
            (r#"{"v":1,"id":56,"cmd":"summary.send"}"#.to_owned(), "UNSUPPORTED_TYPE"),
        ] {
            let (v, fake) = run(&text);
            assert_eq!(error_of(&v).0, code, "{text}");
            assert!(fake.calls.is_empty(), "{text}");
        }
    }

    #[test]
    fn safemode_clear_reports_was_active() {
        let mut fake = Fake { safe_active: true, ..Default::default() };
        let first = json::parse(&handle(r#"{"v":1,"id":1,"cmd":"safemode.clear"}"#, &mut fake)).unwrap();
        assert_eq!(first.get("ok").unwrap().get("was_active").unwrap().as_bool(), Some(true));
        let again = json::parse(&handle(r#"{"v":1,"id":2,"cmd":"safemode.clear"}"#, &mut fake)).unwrap();
        assert_eq!(again.get("ok").unwrap().get("was_active").unwrap().as_bool(), Some(false), "멱등");
    }

    /// R5-T8b: 코드가 실린 응답을 직접 만든 봉투가 `Response::to_json` 과 바이트가 같다(화면 계약 그대로).
    #[test]
    fn peers_code_reply_envelope_matches_response_to_json() {
        let v = Value::object([
            ("code", Value::from("012345")),
            ("tag", Value::from("K7QD")),
            ("expires_in_ms", Value::from(119_000i64)),
            ("tailscale", Value::from(false)),
        ]);
        let want = Response::ok(77, Payload::Storage(v.clone())).to_json();
        assert_eq!(peers_secret_reply(77, v), want);
        assert!(want.contains("\"code\":\"012345\""), "{want}");
    }

    /// R5-T8c: 코드를 자리표시로 직렬화한 뒤 끼워 넣는 길 — 바이트는 `Response::to_json` 과 같고, 최종 문자열은 한 번에 잡힌다(용량 =
    /// 길이 — 자라며 버린 옛 버퍼가 없다). 코드가 없거나(`current_code` 대기 없음 = null) 영숫자가 아닌 값은 예전 길로 같은 바이트.
    #[test]
    fn peers_code_reply_splices_code_into_exact_buffer() {
        let shapes = [
            Value::object([
                ("code", Value::from("987654")),
                ("tag", Value::from("K7QD")),
                ("expires_in_ms", Value::from(1i64)),
                ("tailscale", Value::from(true)),
            ]),
            // 자리표시와 같은 글자를 가진 다른 칸이 있어도 코드 칸만 바뀐다(키 순서상 `code` 가 먼저).
            Value::object([("code", Value::from("000111")), ("tag", Value::from("######"))]),
            Value::object([("code", Value::Null), ("tag", Value::from("K7QD"))]),
            Value::object([("code", Value::from("12\"34")), ("tag", Value::from("x"))]),
            Value::object([("code", Value::from(""))]),
            Value::from("not-an-object"),
        ];
        for (i, v) in shapes.into_iter().enumerate() {
            let want = Response::ok(5, Payload::Storage(v.clone())).to_json();
            let got = peers_secret_reply(5, v);
            assert_eq!(got, want, "shape {i}");
            if i < 2 {
                assert_eq!(got.capacity(), got.len(), "shape {i}: 최종 문자열 한 번에(용량 = 길이)");
            }
        }
    }

    #[test]
    fn hostile_text_never_panics() {
        let samples = [
            "\u{0}", "{\"v\":1,\"id\":1,\"cmd\":\"\u{0}\"}", "{\"v\":1,\"id\":1,\"cmd\":\"overview.get\"}garbage", "\u{feff}{}",
            "{\"v\":1,\"id\":1,\"cmd\":\"config.set\",\"args\":{\"key\":\"\\ud800\",\"value\":\"x\"}}", "{\"id\":1e999}",
            "{\"v\":1,\"id\":1,\"cmd\":\"overview.get\",\"cmd\":\"x\"}",
        ];
        for s in samples {
            let (v, _) = run(s);
            assert!(v.get("ok").is_some() || v.get("error").is_some(), "{s:?} -> {v:?}");
        }
    }
}

#[cfg(test)]
mod mode_tests;

#[cfg(test)]
mod calendar_tests;

#[cfg(test)]
mod winset_tests;

#[cfg(test)]
mod update_tests;

#[cfg(test)]
mod tools_tests;

#[cfg(test)]
mod memory_tests;

#[cfg(test)]
mod docs_tests;

/// 다리 전용 `bar.monitors`(R7 S6) — 파일은 `dashboard/monitors.rs`(이 파일과 같은 폴더). `dashboard/mod.rs` 를 건드리지 않으려고 여기서 단다.
#[path = "monitors.rs"]
mod monitors;
