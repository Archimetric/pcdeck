//! Claude Code 상태 칩·카드 화면 (원장 R-006, MASTERPLAN-R4 R4-T4a — D-7 칩·D-8 카드, 03 F-04.1·F-04.7·F-04.8·F-04.10).
//!
//! | 파일 | 책임 |
//! |---|---|
//! | `mod.rs` | 화면 쪽 상태 [`ClaudeUi`](앱 상태 `App::claude`) — 켜짐 판정(F-04.1), 세션 행 읽기 → 막대 ③ 칩, 카드 열기/닫기, 시험 제어 |
//! | `home.rs` | Claude 홈 = 코어 `claude::hookcfg::home::ClaudeHome`(운영 `CLAUDE_CONFIG_DIR`·`~\.claude`, 시험 `--claude-home` 만) + 폴더 있음 검사. 앱 시작 때 한 번 정한 결정(`ClaudeStart`)을 막대 쪽과 대시보드 연결 카드가 같이 쓴다(R4-T5a) |
//! | `model.rs` | 칩 글자·색·접근성 이름, 카드 글 (순수 — 단위 시험) |
//! | `poller.rs` | 세션 파일 5초 폴링·시간 전환·7일 정리 스레드(자기 DB 연결) |
//! | `card.rs` | Claude 카드 창(R2c 카드 틀 재사용) |
//!
//! ## 켜짐 조건 (F-04.1 + R4-T2 ⑤ 결정)
//! **안전 모드 아님 AND `claude_chip_enabled`=1 AND Claude 홈 폴더 있음** 일 때만 ① 막대 ③ 칩 조각 ② 카드 창(클래스 등록 포함)
//! ③ 훅 수신기(`app::startup`) ④ 세션 폴링 스레드를 만든다. 아니면 이 기능의 창·접근성 요소·스레드·파이프가 **아예 없다**(숨김이 아님).
//! (대시보드 "Claude Code 연결" 카드는 이 조건이 아니라 **Claude 홈 있음** 하나로 존재한다 — D-8, R4-T5a. 칩을 꺼도 [연결 해제] 길은 남는다.)
//! 조건은 시작할 때 한 번 정한다 — `claude_chip_enabled` 를 바꾸면 **다음 시작에 반영**(그때까지 IF-08 ack 는 실제 실행 값으로만
//! 보내므로 설정은 "적용 대기"로 남는다). 나머지 Claude 설정(폴링 주기·`done→idle`·stale·추정 표시)은 바로 반영하고 ack 한다.
//!
//! ## 스레드·메시지
//! 카드의 두 출처 값은 코어 질의 한 번(`claude::signals::last_by_source`)으로 읽는다(세션마다 신호 기록을 훑지 않는다 — R4-T5a).
//! 수신 스레드(훅)·폴링 스레드(세션 파일)는 DB 에 쓰고 [`notify`] 로 주 창에 `WM_APP_CLAUDE` 를 게시한다(같은 알림은 하나로 합침 —
//! 초당 50건이 와도 화면 다시 읽기는 한 번). 화면 스레드는 자기 DB 연결로 `claude_sessions` 를 읽어 칩을 다시 그린다.
//! F-04.8: 적용 결과에 `flash`(작업 중 → 완료·입력 대기)가 하나라도 있으면 칩을 3초 강조한다(`bar::claude_flash`). 소리는 없다
//! (`claude_chip_sound` 기본 0 — 1 로 바꿔도 소리 기능이 없어 ack 하지 않는다).
//!
//! Claude Code 에 아무것도 보내지 않는다(F-04.9 — 표시까지만). 카드 버튼은 [닫기]·[연결 설정 열기] 둘뿐.

pub mod card;
pub mod home;
pub mod model;
pub mod poller;

use crate::app::{self, App, log, with};
use crate::links::{self, DashboardTab};
use crate::modes_ui::card::{Card, CardLayout};
use crate::win;
use card::ClaudeCardWin;
use home::ClaudeHome;
use model::CardRow;
use pcdeck_core::claude::ingest::{self, SessionRow};
use pcdeck_core::claude::receiver::AppliedHook;
use pcdeck_core::claude::{ClaudeSettings, SessionStatus, signals};
use pcdeck_core::db::Database;
use pcdeck_core::home::DataHome;
use pcdeck_core::settings::defs::CONSUMER_CLAUDE;
use pcdeck_core::settings::store;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, IsWindow, IsWindowVisible, PostMessageW, SetWindowTextW};
use windows::core::PCWSTR;

/// `WM_APP_CLAUDE` wParam: 세션 행이 바뀜(다시 읽기)
pub const MSG_CHANGED: usize = 1;
/// `WM_APP_CLAUDE` wParam: 카드 버튼 = 이 값 | 버튼 번호
pub const MSG_CARD_BASE: usize = 0x100;

static PENDING: AtomicBool = AtomicBool::new(false);
static FLASH: AtomicBool = AtomicBool::new(false);

/// 화면 쪽 Claude 상태 (`App::claude`). 기본값 = 꺼짐(안전 모드·시작 전).
#[derive(Default)]
pub struct ClaudeUi {
    /// 이 실행에서 기능이 켜졌는가 (F-04.1 조건 — 시작 때 한 번)
    pub enabled: bool,
    /// 결정 이유(기록용 — 경로 글자 없음)
    pub reason: &'static str,
    pub settings: ClaudeSettings,
    /// 시작 때의 `claude_chip_enabled` (ack 의 실제 실행 값)
    chip_enabled_at_start: bool,
    poller: Option<poller::Poller>,
    /// `ended` 가 아닌 세션 행(마지막으로 읽은 것)
    pub rows: Vec<SessionRow>,
    /// 카드에 보일 두 출처 값 (세션 행 id → (훅, 세션 파일)) — 카드가 열려 있을 때만 채운다
    sources: Vec<(i64, SessionStatus, SessionStatus)>,
    pub card: Option<ClaudeCardWin>,
    pub reloads: u64,
    pub last_error: Option<String>,
}

impl ClaudeUi {
    pub fn card_hwnd(&self) -> Option<HWND> {
        self.card.as_ref().map(|c| c.hwnd)
    }
}

/// 수신·폴링 스레드 → 화면 스레드 알림(합침). 어느 스레드에서 불러도 된다.
pub fn notify(flash: bool) {
    if flash {
        FLASH.store(true, Ordering::SeqCst);
    }
    if !PENDING.swap(true, Ordering::SeqCst) {
        let main = app::main_hwnd();
        if !main.is_invalid() {
            unsafe {
                let _ = PostMessageW(Some(main), app::WM_APP_CLAUDE, WPARAM(MSG_CHANGED), LPARAM(0));
            }
        } else {
            PENDING.store(false, Ordering::SeqCst);
        }
    }
}

/// 훅 수신기(`DbSink`)의 적용 알림 — 상태가 바뀌었든 아니든 다시 읽는다(카드의 "N분 전"), 강조는 `flash` 일 때만.
pub fn applied_hook() -> AppliedHook {
    Box::new(|a: &ingest::Applied| notify(a.flash))
}

/// 훅 수신기가 이 실행에서 돌고 있는가 (`app::startup` 이 시작·멈춤 때 적는다). 대시보드 연결 카드의 신호 판정이 읽는다 —
/// 수신기가 없으면 신호가 올 수 없으므로 "연결했지만 신호 없음" 을 판정하지 않는다(`claude::signals`).
static RECEIVING: AtomicBool = AtomicBool::new(false);

/// `app::startup`: 수신기를 시작했으면 `true`, 멈췄으면 `false`.
pub fn set_receiving(on: bool) {
    RECEIVING.store(on, Ordering::SeqCst);
}

pub fn receiving() -> bool {
    RECEIVING.load(Ordering::SeqCst)
}

/// 시작(막대를 만든 뒤, 수신기 전). 반환 = 기능이 켜졌는가 = 수신기·세션 폴링을 시작해도 되는가.
/// `start` = 앱 시작 때 한 번 정한 Claude 홈 결정(대시보드 연결 카드와 같은 값 — [`home::ClaudeStart`]).
/// `safe_mode` 면 아무것도 만들지 않는다.
pub fn init(data_home: &DataHome, start: &home::ClaudeStart, safe_mode: bool) -> bool {
    let settings = with(|a| ClaudeSettings::load(a.db.conn()).unwrap_or_default()).unwrap_or_default();
    let decided = if safe_mode { ClaudeHome::Absent("safe_mode") } else { start.home.clone() };
    let enabled = !safe_mode && settings.chip_enabled && decided.path().is_some();
    let reason = match (&decided, settings.chip_enabled) {
        (ClaudeHome::Present(_), false) => "chip_disabled_setting",
        (d, _) => d.reason(),
    };
    log(&format!(
        "claude-ui init enabled={enabled} reason={reason} chip_enabled_setting={} safe_mode={safe_mode}",
        settings.chip_enabled
    ));
    let poller = match (enabled, decided.path()) {
        (true, Some(p)) => match Database::open(data_home, pcdeck_core::APP_VERSION, pcdeck_core::now_ms()) {
            Ok(db) => {
                let live = Arc::new(poller::Live::new(&settings));
                let p = poller::Poller::start(db, p.to_path_buf(), live);
                log(&format!("claude-poll started={}", p.is_some()));
                p
            }
            Err(e) => {
                log(&format!("claude-poll db-open-failed {e} - continuing without session files (hook signals only)"));
                None
            }
        },
        _ => None,
    };
    with(|a| {
        a.claude.enabled = enabled;
        a.claude.reason = reason;
        a.claude.settings = settings;
        a.claude.chip_enabled_at_start = settings.chip_enabled;
        a.claude.poller = poller;
        ack(a, decided.path().is_some() && !safe_mode);
    });
    if enabled {
        reload("init", false);
    }
    enabled
}

/// IF-08 ack — 실제 실행 값으로만. Claude 홈이 없거나 안전 모드면 보내지 않는다(아무 값도 쓰이지 않음).
fn ack(a: &mut App, home_present: bool) {
    if !home_present {
        return;
    }
    let now = pcdeck_core::now_ms();
    let mut eff = a.claude.settings;
    eff.chip_enabled = a.claude.chip_enabled_at_start;
    eff.chip_sound = false; // 소리 기능 없음
    if a.claude.enabled {
        match pcdeck_core::claude::ack_pending(a.db.conn_mut(), &eff, now) {
            Ok(n) if n > 0 => log(&format!("claude-settings-ack n={n}")),
            Ok(_) => {}
            Err(e) => log(&format!("claude-settings-ack-failed {e}")),
        }
    } else {
        // 칩을 설정으로 끈 채 시작: 그 키 하나만 실제 값(0)으로 확인한다(다른 값은 쓰이지 않으므로 대기로 둔다)
        let key = pcdeck_core::claude::KEY_CHIP_ENABLED;
        if let Some(v) = eff.effective(key)
            && let Ok(entry) = store::entry(a.db.conn(), key)
            && entry.state == Some(store::ApplyState::Pending)
        {
            let r = store::ack(a.db.conn_mut(), key, &v, CONSUMER_CLAUDE, now);
            log(&format!("claude-settings-ack key={key} effective={v} outcome={r:?}"));
        }
    }
}

/// 설정 다시 읽기(`app::apply_settings` 안 — 상태를 빌린 채). 폴링 주기·시간 규칙·추정 표시는 바로, 칩 켜기/끄기는 다음 시작.
pub fn apply_settings(a: &mut App) {
    let s = match ClaudeSettings::load(a.db.conn()) {
        Ok(s) => s,
        Err(e) => {
            log(&format!("claude-settings-load-failed {e}"));
            return;
        }
    };
    if s != a.claude.settings {
        log(&format!(
            "claude-settings changed chip_enabled={}(running value {} - applies at the next start) estimate={} poll_sec={} done_to_idle_sec={} stale_min={}",
            s.chip_enabled, a.claude.chip_enabled_at_start, s.chip_estimate, s.session_poll_sec, s.done_to_idle_sec, s.working_stale_min
        ));
    }
    a.claude.settings = s;
    if let Some(p) = a.claude.poller.as_ref() {
        p.live.apply(&s);
    }
    let home_present = a.claude.enabled || a.claude.reason == "chip_disabled_setting";
    ack(a, home_present);
}

/// 두 출처의 마지막 값 (F-04.7): 훅 = 마지막 훅 신호 적용 뒤 상태, 세션 파일 = 마지막 세션 파일 원래 값(`busy`/`idle` → 상태).
/// 코어 질의 한 번(`claude::signals::last_by_source` — 열린 세션 전부). 두 출처가 다 있는 세션만 (행 id, 훅, 세션 파일).
fn source_values(db: &Database) -> Vec<(i64, SessionStatus, SessionStatus)> {
    match signals::last_by_source(db.conn()) {
        Ok(v) => v.iter().filter_map(|s| s.pair().map(|(h, f)| (s.session_pk, h, f))).collect(),
        Err(e) => {
            log(&format!("claude-ui last-by-source-failed {e}"));
            Vec::new()
        }
    }
}

/// 세션 행을 다시 읽어 칩(그리고 열린 카드)을 갱신한다. 반환 없음 — 창 텍스트·다시 그리기는 빌림 밖에서 한다.
fn reload(reason: &str, flash: bool) {
    let r = with(|a| {
        if !a.claude.enabled {
            return None;
        }
        a.claude.reloads += 1;
        let rows = match ingest::load_sessions(a.db.conn()) {
            Ok(r) => r,
            Err(e) => {
                a.claude.last_error = Some(e.to_string());
                log(&format!("claude-ui load-failed {e}"));
                return None;
            }
        };
        let open: Vec<SessionRow> = rows.into_iter().filter(|r| r.status != SessionStatus::Ended).collect();
        let chip = model::chip(model::Counts::from_statuses(open.iter().map(|r| r.status)));
        a.claude.sources = if a.claude.card.is_some() {
            source_values(&a.db)
        } else {
            Vec::new()
        };
        a.claude.rows = open;
        let b = a.bar.as_mut()?;
        let changed = b.claude.as_ref() != Some(&chip);
        if changed {
            log(&format!("claude-chip reason={reason} text={:?} tone={:?} counts={:?}", chip.text, chip.tone, chip.counts));
            b.claude = Some(chip);
            b.redraws += 1;
        }
        Some((b.hwnd, b.accessible_text(), changed, b.claude.is_some()))
    })
    .flatten();
    if let Some((hwnd, text, changed, has_chip)) = r {
        if changed {
            crate::bar::set_text_and_redraw(hwnd, &text);
            crate::app::refresh(); // 덱 Claude 타일(R7-S1)도 같은 칩 값
        }
        if flash && has_chip {
            crate::bar::claude_flash();
        }
    }
    sync_card();
}

/// `WM_APP_CLAUDE` (주 창).
/// 언어가 바뀌면 막대 칩의 글자(접근성 이름)를 같은 개수로 새 언어로 다시 만든다(다음 폴링을 기다리지 않는다 — SPEC-R13 D-4).
pub fn on_language_changed() {
    with(|a| {
        if let Some(c) = a.bar.as_mut().and_then(|b| b.claude.as_mut()) {
            *c = model::chip(c.counts);
        }
    });
}

pub fn on_message(wparam: usize) {
    if wparam == MSG_CHANGED {
        PENDING.store(false, Ordering::SeqCst);
        let flash = FLASH.swap(false, Ordering::SeqCst);
        reload("signal", flash);
        return;
    }
    if wparam & MSG_CARD_BASE != 0 {
        let id = (wparam & 0xff) as u8;
        log(&format!("claude-card-action button={id}"));
        match id {
            card::BTN_CLOSE => close_card("button"),
            card::BTN_SETTINGS => {
                close_card("open_settings");
                app::close_panel("open_dashboard_settings");
                links::open_dashboard(DashboardTab::Settings);
            }
            card::BTN_DPI => close_card("dpi_changed"),
            _ => {}
        }
    }
}

fn card_rows(a: &App) -> Vec<CardRow> {
    a.claude
        .rows
        .iter()
        .map(|r| CardRow {
            label: r.cwd_label.clone().or_else(|| r.session_name.clone()),
            status: r.status,
            last_seen_ms: r.last_seen_at_ms,
            sources: a.claude.sources.iter().find(|(id, _, _)| *id == r.id).map(|(_, h, f)| (*h, *f)),
        })
        .collect()
}

fn build_card(a: &App, now_ms: i64) -> Card {
    let text = model::card_text(&card_rows(a), a.claude.settings.chip_estimate, a.presentation_active, now_ms);
    Card::new(text, &card::buttons())
}

/// 카드 자리: 막대 아래 — 알림 말풍선·패널·작업 모드 카드보다 아래, 넘치면 패널 옆(R2c `stack_rects` 그대로), 작업 영역 안.
fn card_rect(a: &App, l: &CardLayout) -> Option<RECT> {
    let b = a.bar.as_ref()?;
    let pill = b.geometry.pill_rect();
    let gap = win::px(b.geometry.dpi, 6.0);
    let mut below = pill.bottom;
    if let Some(n) = &a.bubble {
        below = below.max(win::window_rect(n.hwnd).bottom);
    }
    let panel = a.panel.as_ref().map(|p| win::window_rect(p.hwnd));
    if let Some(p) = panel {
        below = below.max(p.bottom);
    }
    for c in [a.modes.preview.as_ref(), a.modes.bubble.as_ref()].into_iter().flatten() {
        let r = win::window_rect(c.hwnd);
        if panel.is_none_or(|p| r.top >= p.bottom) {
            below = below.max(r.bottom);
        }
    }
    // R7 S6: 막대가 놓인 모니터의 작업 영역
    let work = crate::bar::monitor_of(Some(b.geometry.bar_rect())).map(|m| m.2);
    crate::modes_ui::card::stack_rects(pill, below, panel, work, gap, &[(l.w, l.h)]).into_iter().next()
}

pub fn card_open() -> bool {
    with(|a| a.claude.card.is_some()) == Some(true)
}

/// 패널 자동 닫기 판정용: 포인터가 카드 위인가 (`panel::on_poll` — 상태를 빌린 채).
pub fn card_contains(a: &App, pt: windows::Win32::Foundation::POINT) -> bool {
    a.claude.card.as_ref().is_some_and(|c| win::rect_contains(&win::window_rect(c.hwnd), pt))
}

/// 칩 클릭(D-8) — 카드를 연다. 기능이 꺼졌거나 막대가 안 보이면 아무것도 만들지 않는다.
pub fn open_card(reason: &str) {
    let plan = with(|a| {
        if !a.claude.enabled || a.claude.card.is_some() || a.quitting {
            return None;
        }
        let b = a.bar.as_ref()?;
        if !unsafe { IsWindowVisible(b.hwnd) }.as_bool() {
            return None;
        }
        let dpi = b.geometry.dpi;
        let w = b.geometry.width();
        Some((a.hinst, dpi, w))
    })
    .flatten();
    let Some((hinst, dpi, w)) = plan else {
        log(&format!("claude-card-open-skipped reason={reason}"));
        return;
    };
    // 두 출처 값까지 채워 다시 읽은 뒤 만든다
    with(|a| {
        a.claude.sources = source_values(&a.db);
    });
    let Some(Some((card, layout, rect))) = with(|a| {
        let card = build_card(a, pcdeck_core::now_ms());
        let layout = crate::modes_ui::card::layout_measured(dpi, w, &card);
        let rect = card_rect(a, &layout)?;
        Some((card, layout, rect))
    }) else {
        return;
    };
    let hwnd = match card::create(hinst, &rect, &layout) {
        Ok(h) => h,
        Err(e) => {
            log(&format!("claude-card-create-failed {e}"));
            return;
        }
    };
    let aff = app::capture_exclude_for_new_window(hwnd);
    let text = card::accessible_text(&card);
    with(|a| a.claude.card = Some(ClaudeCardWin::new(hwnd, dpi, card, layout)));
    set_text(hwnd, &text);
    card::show(hwnd);
    let (kind, rbox) = win::region_box(hwnd);
    log(&format!(
        "claude-card-open reason={reason} hwnd=0x{:x} rect={} rgn_type={kind} rgn_box={} {} {}",
        win::raw(hwnd),
        win::rect_str(&win::window_rect(hwnd)),
        win::rect_str(&rbox),
        win::describe_styles(hwnd),
        aff.describe()
    ));
}

/// 카드를 닫는다(숨기지 않고 파괴 — 오버레이 플레이북). 없으면 아무것도 안 함.
pub fn close_card(reason: &str) {
    let Some(Some(c)) = with(|a| a.claude.card.take()) else { return };
    let hwnd = c.hwnd;
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    let alive = unsafe { IsWindow(Some(hwnd)) }.as_bool();
    log(&format!("claude-card-destroyed reason={reason} hwnd=0x{:x} is_window_after={alive}", win::raw(hwnd)));
    drop(c);
}

/// 덱 Claude 타일(R7-S1): 막대 칩을 누를 때와 같은 카드 — 열려 있으면 닫고, 아니면 연다(덱은 그대로 둔다).
pub fn toggle_card(reason: &str) {
    if card_open() {
        close_card(reason);
    } else {
        open_card(reason);
    }
}

/// 패널이 닫힐 때(막대 숨김·전체 화면·DPI·종료 포함) 카드도 닫는다.
pub fn on_panel_closed(reason: &str) {
    close_card(&format!("panel_closed:{reason}"));
}

fn set_text(hwnd: HWND, text: &str) {
    let w = win::wide(text);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(w.as_ptr()));
    }
}

/// 열린 카드의 글(발표 모드 가림·"N분 전"·세션 변화)을 다시 맞춘다. 바뀐 게 없으면 아무것도 안 함.
pub fn sync_card() {
    let plan = with(|a| {
        let c = a.claude.card.as_ref()?;
        let card = build_card(a, pcdeck_core::now_ms());
        if card == c.card {
            return None;
        }
        let (dpi, w) = (c.dpi, c.layout.w);
        let layout = crate::modes_ui::card::layout_measured(dpi, w, &card);
        let rect = card_rect(a, &layout)?;
        let hwnd = c.hwnd;
        let text = card::accessible_text(&card);
        if let Some(c) = a.claude.card.as_mut() {
            c.card = card;
            c.layout = layout.clone();
        }
        Some((hwnd, rect, layout, text))
    })
    .flatten();
    if let Some((hwnd, rect, layout, text)) = plan {
        card::place(hwnd, &rect, &layout);
        set_text(hwnd, &text);
        log(&format!("claude-card-updated rect={}", win::rect_str(&rect)));
    }
}

/// 시험 제어 `claude …`:
/// - `claude dump` — 켜짐·이유·설정·세션 행(상태·폴더 이름)·칩·카드·폴링 진단
/// - `claude card open|close` — 칩 클릭과 같은 동작 / [닫기]와 같은 닫기
/// - `claude chipclick` — 막대 칩 가운데에 왼쪽 버튼 누름을 게시(막대 창 프로시저의 칩 판정 경로)
/// - `claude reload` — 세션 행 다시 읽기(신호 없이)
pub fn test_command(rest: &str) {
    match rest {
        "dump" => dump(),
        "card open" => app::perform(app::Action::ClaudeChip),
        "card close" => close_card("command"),
        "chipclick" => {
            if !crate::bar::post_chip_click() {
                log("command-error claude chipclick (no chip)");
            }
        }
        "reload" => reload("command", false),
        // R13 T-B1 캡처용: 막대 칩을 그 상태로 넣는다(세션 파일·훅 없이 — 시험 모드 전용 제어 파일에서만 온다)
        "chip waiting" | "chip working" | "chip quiet" | "chip none" => set_test_chip(rest.trim_start_matches("chip ")),
        _ => log("command-error claude dump|card open|card close|chipclick|reload|chip waiting|working|quiet|none"),
    }
}

fn set_test_chip(kind: &str) {
    let counts = match kind {
        "waiting" => model::Counts { waiting: 1, working: 1, ..model::Counts::default() },
        "working" => model::Counts { working: 2, ..model::Counts::default() },
        _ => model::Counts::default(),
    };
    let shown = with(|a| {
        let b = a.bar.as_mut()?;
        b.claude = (kind != "none").then(|| model::chip(counts));
        b.redraws += 1;
        Some((b.hwnd, b.accessible_text()))
    })
    .flatten();
    if let Some((hwnd, text)) = shown {
        crate::bar::set_text_and_redraw(hwnd, &text);
        crate::bar::relayout(None, "test_chip");
    }
}

pub fn dump() {
    let lines = with(|a| {
        let c = &a.claude;
        let mut out = vec![format!(
            "dump claude enabled={} reason={} settings={:?} chip_enabled_at_start={} reloads={} last_error={:?} poller={}",
            c.enabled,
            c.reason,
            c.settings,
            c.chip_enabled_at_start,
            c.reloads,
            c.last_error,
            c.poller.as_ref().map_or("none".to_owned(), |p| format!(
                "polls={} last_opened={} last_unlisted={} errors={}",
                p.live.polls.load(Ordering::Relaxed),
                p.live.last_opened.load(Ordering::Relaxed),
                p.live.last_unlisted.load(Ordering::Relaxed),
                p.live.errors.load(Ordering::Relaxed)
            ))
        )];
        out.push(format!(
            "dump claude rows={:?}",
            c.rows.iter().map(|r| (r.status.as_str(), r.cwd_label.clone(), r.status_source.clone())).collect::<Vec<_>>()
        ));
        match &c.card {
            Some(k) => {
                let (kind, rbox) = win::region_box(k.hwnd);
                out.push(format!(
                    "dump claude-card hwnd=0x{:x} hwnd_dec={} visible={} rect={} rgn_type={kind} rgn_box={} {} affinity_readback={:?} wintext={:?}",
                    win::raw(k.hwnd),
                    win::raw(k.hwnd),
                    unsafe { IsWindowVisible(k.hwnd) }.as_bool(),
                    win::rect_str(&win::window_rect(k.hwnd)),
                    win::rect_str(&rbox),
                    win::describe_styles(k.hwnd),
                    win::affinity_readback(k.hwnd),
                    crate::bar::window_text(k.hwnd)
                ));
            }
            None => out.push("dump claude-card none".to_owned()),
        }
        out
    });
    for l in lines.unwrap_or_default() {
        log(&l);
    }
}

/// 시험 제어 `click claude <버튼 글자>` 용: 카드 버튼 가운데 (창, 지점).
pub fn button_target(a: &App, label: &str) -> Option<(HWND, windows::Win32::Foundation::POINT)> {
    let c = a.claude.card.as_ref()?;
    crate::modes_ui::card::button_center(&c.layout, &c.card, label).map(|pt| (c.hwnd, pt))
}
