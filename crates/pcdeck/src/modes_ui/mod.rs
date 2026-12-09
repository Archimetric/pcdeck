//! 작업 모드 화면 (R2-T3a, 03 §2.1 ②·§2.2 ③, F-02.3·.6·.10·.13·.14·.16·.17) — 막대·패널·트레이·미리보기·모드 말풍선.
//! 대시보드 "작업 모드" 탭(편집·후보·트리거 설정)은 R2-T3b 의 `dashboard/` 이고, 그쪽은 `links.rs` 의 연결 지점으로 들어온다.
//!
//! | 파일 | 책임 |
//! |---|---|
//! | `mod.rs` | 화면 쪽 모드 상태 [`ModeUi`](앱 상태 `App::modes`) — 모드 목록·최근 실행·복구 대기·진행 중·직접 확인 대상, 패널·막대용 값 |
//! | `worker.rs` | 엔진(`Engine::production`, 별도 DB 연결)과 작업 스레드 2개, 요청 번호·응답 콜백, 시험 전용 중단 주입 |
//! | `flow.rs` | 화면 흐름: 버튼 → 미리보기 → 적용 → 결과, 되돌리기, 시작 시 복구 안내, 말풍선 줄 세우기, 카운트다운 |
//! | `triggers.rs` | 트리거(F-02.14·F-02.16): 압박 알림·지정 프로그램 시작/종료 판정 → `decide_apply`·`decide_release` |
//! | `card.rs` | 미리보기·모드 말풍선 창(같은 모양, 직접 그림) |
//! | `model.rs` | 문구·패널 버튼 줄(순수 — 단위 시험) |
//! | `optimize.rs` | 일괄 최적화 흐름(R2c-T3a): [일괄 최적화] → 미리보기 카드 → ①·② 실행(느린 줄) → 결과 + 5분 뒤 값 |
//! | `optimize_state.rs` | 일괄 최적화 카드 상태(단계·받은 미리보기) |
//! | `optimize_result.rs` | 일괄 최적화 실행 응답 → 결과 카드 + 5분 뒤 값(실행 명령은 만들지 않음) |
//! | `optimize_model.rs` | 일괄 최적화 미리보기 카드의 글·버튼(순수 — 단위 시험) |
//! | `optimize_result_model.rs` | 일괄 최적화 결과 카드의 글(순수 — 단위 시험) |
//!
//! ## 스레드
//! 엔진 호출은 전부 작업 스레드에서 한다(`worker.rs` 머리말). 화면 스레드는 요청을 넣고, 끝나면 주 창 `WM_APP_MODE` 로
//! 돌아와 콜백 → 상태 갱신 → 막대·패널·트레이 다시 그리기. 앱 상태 빌림 규칙(`app.rs` 머리말)은 그대로 — 창을 만들고
//! 부수고 옮기는 호출은 [`crate::app::with`] 바깥에서 한다.
//!
//! ## 안전 모드
//! 안전 모드에서는 엔진을 만들지 않는다(어디서 죽는지 모르는 상태에서 프로그램을 닫는 기능을 켜지 않는다 — 최소 구성
//! 원칙, F-01.10). 막대·패널이 없어 버튼도 없고, `links::mode_request` 는 `LOCAL_REFUSED` "안전 모드에서는 작업 모드를
//! 쓸 수 없습니다" 로 답한다. 남아 있는 실행의 복구는 안전 모드를 푼 다음 시작에 안내된다(엔진 `recover` 가 그때 돈다).

pub mod card;
pub mod flow;
pub mod model;
pub mod optimize;
pub mod optimize_model;
pub mod optimize_result;
pub mod optimize_result_model;
pub mod optimize_state;
pub mod optimize_text;
pub mod triggers;
pub mod worker;

use card::{CardKind, CardWin};
use model::{BarMode, Busy, ModePanel, ModeSlot};
use pcdeck_core::ipc::modes::ScreenTrigger;
use pcdeck_core::modes::{Preset, RecoveryItem, RunView};
use std::collections::VecDeque;
use windows::Win32::Foundation::HWND;

/// 줄 서는 모드 말풍선.
#[derive(Clone, Debug, PartialEq)]
pub enum BubbleSpec {
    /// 적용·되돌리기 결과 (F-02.17) — [닫기], 30초 뒤 저절로 닫힘
    Result(model::CardText),
    /// 시작 시 복구 (F-02.13) — [되돌리기] [그대로 두기(can_keep 일 때만)]
    Recovery(RecoveryItem),
    /// 복원 정책 `ask` (F-02.12) — [다시 실행] [건너뛰기]
    Ask { action_id: i64, target: String },
    /// 트리거 "알림만" (F-02.14) — [켜기] [나중에]. `sched` = 예약(F-15.1, R7-S3)이 낸 것이면 카드 제목
    /// ("수업 — 예약 시각 10분 전", `model::schedule_title` — 코어 `schedule::card_title` 와 같은 틀을 지금 언어로)
    Trigger { preset_id: i64, name: String, exe: Option<String>, sched: Option<String> },
    /// 해제 제안 (F-02.16) — [해제] [나중에]
    Release { run_id: i64, name: String, exe: String },
    /// `auto_apply=1` 카운트다운 — [취소]. `release_run` 이 있으면 끝날 때 되돌리기, 없으면 적용. `sched` = 예약 카드 제목(이유 줄로)
    Countdown { preset_id: i64, name: String, exe: Option<String>, release_run: Option<i64>, left: u32, sched: Option<String> },
}

impl BubbleSpec {
    pub fn kind_name(&self) -> &'static str {
        match self {
            BubbleSpec::Result(_) => "result",
            BubbleSpec::Recovery(_) => "recovery",
            BubbleSpec::Ask { .. } => "ask",
            BubbleSpec::Trigger { .. } => "trigger",
            BubbleSpec::Release { .. } => "release",
            BubbleSpec::Countdown { .. } => "countdown",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewPhase {
    Loading,
    Ready { token: String, has_work: bool },
    /// 모드가 없거나 할 일이 없음 — "[수업] 모드에 닫을 프로그램이 아직 없습니다" + [고르러 가기]
    Empty,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewCtx {
    pub generation: u64,
    pub slot: Option<ModeSlot>,
    pub preset_id: Option<i64>,
    pub name: String,
    pub trigger: ScreenTrigger,
    pub phase: PreviewPhase,
}

/// 화면 쪽 모드 상태 (`App::modes`). 엔진의 사실(실행 기록)은 `runs` 이고, 나머지는 화면이 쥔 진행 상황이다.
#[derive(Default)]
pub struct ModeUi {
    /// 모드 목록 (`modes.list`)
    pub presets: Vec<Preset>,
    /// 최근 실행 (`modes.runs`) — 막대 "수업 모드 12분" 은 여기의 `applied_at_ms`
    pub runs: Vec<RunView>,
    /// 복구 안내를 기다리는 실행
    pub recovery: Vec<RecoveryItem>,
    /// 이 화면이 보낸 적용·되돌리기가 진행 중
    pub busy: Option<Busy>,
    /// 지금 실행의 "직접 확인" 대상 (F-02.6, AC-06)
    pub attention: Vec<String>,
    /// 패널 결과 한 줄
    pub last_line: Option<String>,
    pub preview: Option<CardWin>,
    pub preview_ctx: Option<PreviewCtx>,
    pub preview_gen: u64,
    pub bubble: Option<CardWin>,
    pub bubble_spec: Option<BubbleSpec>,
    pub queue: VecDeque<BubbleSpec>,
    pub watch: triggers::ProcWatch,
    /// 모드 예약 판정 (R7-S3 — 코어 `ScheduleTracker`, 2초 틱마다)
    pub sched: triggers::SchedWatch,
    /// 처음 목록·기록을 받았는가 (그 전에는 트리거를 보지 않는다)
    pub loaded: bool,
    /// 마지막으로 본 발표 모드 실효값 (`flow::sync_presentation`)
    pub presentation_seen: bool,
    /// 일괄 최적화 카드 (R2c-T3a — 미리보기 카드 자리를 같이 쓴다. 이것이 있으면 `preview_ctx` 는 없다)
    pub optimize: Option<optimize::OptimizeCtx>,
    /// 일괄 최적화 내장 모드 번호 (② 미리보기의 `preset_id` — `modes.list` 에 없어서 따로 기억한다)
    pub optimize_preset_id: Option<i64>,
}

impl ModeUi {
    pub fn card(&self, hwnd: HWND) -> Option<&CardWin> {
        self.preview.as_ref().filter(|c| c.hwnd == hwnd).or_else(|| self.bubble.as_ref().filter(|c| c.hwnd == hwnd))
    }

    pub fn card_mut(&mut self, kind: CardKind) -> &mut Option<CardWin> {
        match kind {
            CardKind::Preview => &mut self.preview,
            CardKind::Bubble => &mut self.bubble,
        }
    }

    pub fn current_run(&self) -> Option<&RunView> {
        model::current_run(&self.runs)
    }

    /// 지금 실행이 일괄 최적화 ② 인가 (막대·패널 "일괄 최적화 ②").
    pub fn current_is_optimize(&self) -> bool {
        self.current_run().is_some_and(|r| model::is_optimize_run(r, &self.presets, self.optimize_preset_id))
    }

    pub fn panel_view(&self, now_ms: i64) -> ModePanel {
        let why = worker::unavailable();
        model::panel_view(
            &self.presets,
            self.current_run(),
            self.busy.as_ref(),
            self.last_line.as_deref(),
            why.map(worker::Unavail::text),
            now_ms,
            self.current_is_optimize(),
        )
    }

    pub fn bar_mode(&self, masked: bool, now_ms: i64) -> Option<BarMode> {
        model::bar_mode(self.current_run(), self.busy.as_ref(), &self.attention, masked, now_ms, self.current_is_optimize())
    }

    /// 트레이 메뉴·툴팁용 한 줄 (적용 중일 때만).
    pub fn tray_line(&self, now_ms: i64) -> Option<String> {
        self.bar_mode(true, now_ms).map(|b| b.text)
    }

    /// 트레이 "모드 되돌리기" 를 보일까 (되돌릴 실행 또는 복구 대기가 있고 진행 중이 아님).
    pub fn can_revert(&self) -> bool {
        self.busy.is_none() && (self.current_run().is_some() || !self.recovery.is_empty())
    }
}

thread_local! {
    static LISTENERS: std::cell::RefCell<Vec<fn()>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// 모드 상태가 바뀔 때마다 부를 함수 (대시보드 푸시용 — `links::on_mode_change`).
#[allow(dead_code)] // links::on_mode_change (R2-T3b 연결 지점)
pub fn add_listener(f: fn()) {
    LISTENERS.with(|l| {
        let mut l = l.borrow_mut();
        if !l.iter().any(|g| std::ptr::fn_addr_eq(*g, f)) {
            l.push(f);
        }
    });
}

pub(crate) fn notify_listeners() {
    let list = LISTENERS.with(|l| l.borrow().clone());
    for f in list {
        f();
    }
}
