//! 덱(펼침 패널)의 내용·버튼·접근성 문구 — Win32 호출 없는 순수 계산 (03 §2.2, R7-S1 C안 덱).
//!
//! 타일(배치는 `layout.rs`): **시스템**(링 3개 + 메모리 추이 + "커밋 차지 a / b GB" · "여유 메모리 최근 5분 최소 x GB" · "C: 여유 n GB") /
//! **오늘 일정**(코어 `agenda::view`) / **음악**(코어 `media` 스냅숏) / **타이머**(R2b 위젯 + 링) / **Claude Code**(칩 요약 — 기능이
//! 켜졌을 때만, F-04.1) / **작업 모드**(R2-T3a·R2c) / **가장 많이 쓰는 프로그램**(R1) / **메모**(R2b) / 아래 줄 [대시보드 열기]
//! [끊김 표시] [설정] [고정].
//!
//! 초마다 바뀌는 값(타이머 mm:ss·음악 진행 막대·CPU)은 내용(`PanelContent`)에 넣지 않는다 — 내용이 바뀌면 창 텍스트를 다시 쓰고
//! 덱 전체를 다시 그리기 때문이다. 그것들은 그릴 때 시각으로 계산한다(`panel::tiles`).
//! 내 기기 한 줄은 넣지 않았다: 기기 목록은 작업 스레드에서만 읽는다(`notify::peers` 머리말) — UI 스레드에 값싼 사본이 없다.

pub use super::layout::{PROGRAM_ROWS, PanelLayout, layout, panel_rect};
use crate::claude_ui::model::ClaudeChip;
use crate::feed::UiUpdate;
use crate::modes_ui::model::{ModePanel, ModeSlot};
use crate::text;
use crate::ui_text;
use crate::widgets_ui::model::{self as wmodel, WidgetPanel};
use crate::win::px;
use pcdeck_core::agenda::{self, AgendaView};
use pcdeck_core::media::{MediaAction, MediaSnapshot, PlaybackStatus};
use pcdeck_core::model::{GaugeLevel, Overview};
use windows::Win32::Foundation::{POINT, RECT};

#[derive(Clone, Debug, PartialEq)]
pub struct PanelContent {
    pub commit_line: String,
    pub ratio: Option<f64>,
    pub level: GaugeLevel,
    pub avail_line: String,
    pub disk_line: String,
    /// (이름, "34개 · 4.7 GB") — 발표 모드면 이름 = "●●●"
    pub programs: Vec<(String, String)>,
    pub unreadable_line: Option<String>,
    /// 프로그램 표가 비었을 때의 안내
    pub programs_note: Option<String>,
    pub masked: bool,
    /// 작업 모드 칸 (부르는 쪽이 `ModeUi::panel_view` 로 채운다 — `build` 는 빈 칸)
    pub modes: ModePanel,
    /// 위젯 칸 (부르는 쪽이 `WidgetUi::panel_view` 로 채운다 — `build` 는 빈 칸, R2b)
    pub widgets: WidgetPanel,
    /// 시스템 타일 링 값 (R7-S0). CPU·추이 선은 내용이 아니라 패널 상태가 그릴 때 읽는다.
    pub system: SystemView,
    /// 오늘 일정 (R7-S1 — 부르는 쪽이 `agenda_ui::view` 로 채운다)
    pub agenda: AgendaView,
    /// 오늘 일정 줄마다 출처("구글"/"pcdeck")·종일 여부 (R7 S4 — `agenda.rows` 와 같은 길이, 맞추지 못하면 빈 목록)
    pub agenda_meta: Vec<crate::agenda_ui::RowMeta>,
    /// 음악 (R7-S1 — 부르는 쪽이 `media_ui` 스냅숏으로 채운다)
    pub music: MusicView,
    /// Claude 칩 요약 — 기능이 꺼져 있으면 None(타일 없음, F-04.1)
    pub claude: Option<ClaudeChip>,
}

/// 시스템 타일의 링 두 개 값 (메모리 커밋·디스크 사용). 퍼센트는 반올림 정수, 모르면 None.
#[derive(Clone, Debug, PartialEq)]
pub struct SystemView {
    pub commit_pct: Option<u32>,
    pub commit_level: GaugeLevel,
    pub disk_pct: Option<u32>,
    pub disk_level: GaugeLevel,
}

impl Default for SystemView {
    fn default() -> SystemView {
        SystemView { commit_pct: None, commit_level: GaugeLevel::Unknown, disk_pct: None, disk_level: GaugeLevel::Unknown }
    }
}

/// 음악 타일 상태.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MusicKind {
    /// Windows 재생 정보를 읽을 수 없음(세션 관리자 없음·작업 스레드 시작 실패)
    #[default]
    Unavailable,
    /// 재생 세션 없음 → "재생 중인 음악 없음" + [YouTube Music 열기]
    NoSession,
    Session,
}

/// 음악 타일 값 (곡 제목은 화면에만 — `Debug` 에 글자 수만, F-10.3 ⑤).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct MusicView {
    pub kind: MusicKind,
    /// 화면용 제목 (발표 모드면 "●●●")
    pub title: String,
    /// "아티스트 · 출처" (아티스트가 없으면 출처만)
    pub artist_line: String,
    pub status: PlaybackStatus,
    /// [이전] [재생/일시정지] [다음] 을 지금 쓸 수 있나
    pub can: [bool; 3],
    /// 진행 막대 — 위치·길이를 알 때만. 위치는 `timeline_ms` 시점 값(재생 중이면 그릴 때 지난 시간을 더한다)
    pub position_ms: Option<u64>,
    pub duration_ms: Option<u64>,
    pub timeline_ms: Option<i64>,
}

impl std::fmt::Debug for MusicView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MusicView")
            .field("kind", &self.kind)
            .field("title_chars", &self.title.chars().count())
            .field("artist_line_chars", &self.artist_line.chars().count())
            .field("status", &self.status)
            .field("can", &self.can)
            .field("duration_ms", &self.duration_ms)
            .finish()
    }
}

impl MusicView {
    /// 코어 스냅숏 → 타일 값. `presentation` = 발표 모드(제목·아티스트 가림 — 코어 표시 함수).
    pub fn from_snapshot(s: &MediaSnapshot, presentation: bool) -> MusicView {
        if !s.available {
            return MusicView { kind: MusicKind::Unavailable, ..MusicView::default() };
        }
        if !s.present {
            return MusicView { kind: MusicKind::NoSession, ..MusicView::default() };
        }
        let artist = s.display_artist(presentation);
        // 코어가 출처를 못 만들 때 한국어로 주는 "알 수 없는 앱" 은 지금 언어의 같은 뜻으로(코어 `media::text::UNKNOWN_SOURCE`)
        let source = if s.source_label == pcdeck_core::media::text::UNKNOWN_SOURCE {
            ui_text::text("native.media.unknown_source").to_owned()
        } else {
            s.source_label.clone()
        };
        let artist_line = match (artist.is_empty(), source.is_empty()) {
            (false, false) => format!("{artist} · {source}"),
            (false, true) => artist.to_owned(),
            (true, _) => source,
        };
        MusicView {
            kind: MusicKind::Session,
            title: s.display_title(presentation).to_owned(),
            artist_line,
            status: s.status,
            can: MediaAction::ALL.map(|a| s.can(a)),
            position_ms: s.position_ms,
            duration_ms: s.duration_ms.filter(|d| *d > 0),
            timeline_ms: s.timeline_updated_unix_ms,
        }
    }

    pub fn playing(&self) -> bool {
        self.kind == MusicKind::Session && self.status == PlaybackStatus::Playing
    }

    /// 진행: (지난 ms, 곡 길이 ms) — 둘 다 알 때만. 재생 중이면 `now_unix_ms` 로 외삽(코어 머리말 — 3초 넘는 점프만 알림).
    pub fn progress(&self, now_unix_ms: i64) -> Option<(u64, u64)> {
        let (pos, dur) = (self.position_ms?, self.duration_ms?);
        let extra = match (self.playing(), self.timeline_ms) {
            (true, Some(t)) => u64::try_from(now_unix_ms.saturating_sub(t)).unwrap_or(0),
            _ => 0,
        };
        Some((pos.saturating_add(extra).min(dur), dur))
    }

    /// 버튼 접근성 이름 (지금 상태 기준 — "재생"/"일시정지")
    pub fn button_name(&self, a: MediaAction) -> &'static str {
        text::media_button_name(a, self.status)
    }
}

/// "1:12" (분:초)
pub fn mmss(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

fn pct(r: f64) -> u32 {
    (r.clamp(0.0, 1.0) * 100.0).round() as u32
}

fn system_view(o: &Overview) -> SystemView {
    let disk_pct = match (o.disk_free_bytes, o.disk_total_bytes) {
        (Some(f), Some(t)) if t > 0 => Some(pct((t - f.clamp(0, t)) as f64 / t as f64)),
        _ => None,
    };
    SystemView {
        commit_pct: o.commit_ratio().filter(|r| r.is_finite()).map(pct),
        commit_level: o.level(),
        disk_pct,
        disk_level: text::disk_level(o.disk_free_bytes, o.disk_total_bytes),
    }
}

/// 빈 오늘 일정 (예약도 일정도 없음 — 코어 문구).
pub fn empty_agenda() -> AgendaView {
    AgendaView {
        rows: Vec::new(),
        more: 0,
        empty_text: Some(ui_text::text("native.agenda.empty")),
        empty_hint: Some(ui_text::text("native.agenda.empty_hint")),
    }
}

pub fn build(latest: Option<&UiUpdate>, masked: bool, drive: &str) -> PanelContent {
    // 추이 선 값 기록 (R7-S0 임시 연결 — `trend.rs` 머리말). 같은 개요는 한 번만 적힌다.
    if let Some(u) = latest
        && let Some(r) = u.overview.commit_ratio().filter(|r| r.is_finite())
    {
        super::trend::observe(u.overview.ts_ms, r);
    }
    let base = |commit_line: String, ratio, level, avail_line, disk_line, system| PanelContent {
        commit_line,
        ratio,
        level,
        avail_line,
        disk_line,
        programs: Vec::new(),
        unreadable_line: None,
        programs_note: Some(ui_text::text("native.programs.none_yet").into()),
        masked,
        modes: ModePanel::default(),
        widgets: WidgetPanel::default(),
        system,
        agenda: empty_agenda(),
        agenda_meta: Vec::new(),
        music: MusicView::default(),
        claude: None,
    };
    let Some(u) = latest else {
        return base(
            ui_text::text("native.mem.commit_wait").into(),
            None,
            GaugeLevel::Unknown,
            text::panel_avail_min(None),
            text::panel_disk(drive, None),
            SystemView::default(),
        );
    };
    let o: &Overview = &u.overview;
    let mut c = base(
        format!("{} · {}", text::panel_commit(o), text::level_label(o.level())),
        o.commit_ratio().filter(|r| r.is_finite()),
        o.level(),
        text::panel_avail_min(o.avail_phys_min_5min_bytes),
        text::panel_disk(drive, o.disk_free_bytes),
        system_view(o),
    );
    if let Some(snap) = &u.processes {
        c.programs = snap.top_by_commit(PROGRAM_ROWS).into_iter().map(|g| text::program_row(g, masked)).collect();
        c.programs_note = c.programs.is_empty().then(|| ui_text::text("native.programs.none_read").to_owned());
        c.unreadable_line = (snap.unreadable_count > 0).then(|| text::unreadable(snap.unreadable_count));
    }
    c
}

/// 시스템 타일 글자 (R7 새 문구 — 03 §2.2 `[R7 S1]`) — 전부 지금 언어(R13 T-B1: 상수가 아니라 그릴 때마다 찾는다)
pub fn sys_header() -> &'static str {
    ui_text::text("native.panel.sys_header")
}

pub fn sys_cpu() -> &'static str {
    ui_text::text("native.panel.cpu")
}

pub fn sys_disk() -> &'static str {
    ui_text::text("native.panel.disk")
}

pub fn sys_memory() -> &'static str {
    ui_text::text("native.panel.memory")
}

pub fn sys_trend() -> &'static str {
    ui_text::text("native.panel.mem_trend")
}

/// 값 없음 (막대 "메모리 —" 와 같은 기호)
pub const NO_VALUE: &str = "—";

/// 타일 머리글 (R7 새 문구)
pub fn agenda_header() -> &'static str {
    ui_text::text("native.panel.agenda_header")
}

pub fn music_header() -> &'static str {
    ui_text::text("native.panel.music_header")
}

pub fn session_header() -> &'static str {
    ui_text::text("native.panel.session_header")
}

pub fn programs_header() -> &'static str {
    ui_text::text("native.panel.programs_header")
}

pub fn modes_header() -> &'static str {
    ui_text::text("native.panel.modes_header")
}

pub fn timer_header() -> &'static str {
    ui_text::text("native.panel.timer_header")
}

/// 패널 [일괄 최적화] 글자
pub fn optimize_label() -> &'static str {
    ui_text::text("native.modes.optimize_name")
}

/// 작업 모드 적용 중 표시 기호 (색만으로 알리지 않는다 — "● 수업 모드 12분")
pub const ACTIVE_MARK: &str = "●";

pub fn pin_label() -> &'static str {
    ui_text::text("native.panel.pin")
}

pub fn pinned_label() -> &'static str {
    ui_text::text("native.panel.pinned")
}

pub fn open_dashboard_label() -> &'static str {
    ui_text::text("native.panel.open_dashboard")
}

pub fn glitch_label() -> &'static str {
    ui_text::text("native.panel.glitch")
}

pub fn settings_label() -> &'static str {
    ui_text::text("native.panel.settings")
}

/// 누를 수 없는 단추의 접근성 이름("일괄 최적화(누를 수 없음)").
fn disabled_name(label: &str) -> String {
    text::not_pressable(label)
}

fn pct_text(v: Option<u32>) -> String {
    v.map_or_else(|| NO_VALUE.to_owned(), |v| format!("{v}%"))
}

/// 시스템 타일 접근성 문구: "시스템" · "메모리 62% 정상" · "CPU 18%" · "디스크 사용 66% 정상".
fn system_text(s: &SystemView, cpu: Option<u32>) -> Vec<String> {
    vec![
        sys_header().to_owned(),
        ui_text::format("native.panel.a11y_memory", &[("v", &pct_text(s.commit_pct)), ("level", text::level_label(s.commit_level))]),
        ui_text::format("native.panel.a11y_cpu", &[("v", &pct_text(cpu))]),
        ui_text::format("native.panel.a11y_disk", &[("v", &pct_text(s.disk_pct)), ("level", text::level_label(s.disk_level))]),
    ]
}

/// 작업 모드 칸의 문구 (창 텍스트용 — 그린 글자와 같은 순서).
fn modes_text(m: &ModePanel) -> Vec<String> {
    let mut v = vec![modes_header().to_owned()];
    if m.optimize {
        v.push(if m.enabled { optimize_label().to_owned() } else { disabled_name(optimize_label()) });
    }
    match &m.active {
        Some(a) => {
            v.push(a.clone());
            if let Some(l) = m.revert_label {
                v.push(if m.enabled { l.to_owned() } else { disabled_name(l) });
            }
        }
        None if !m.buttons.is_empty() => {
            let mut labels: Vec<String> = m.buttons.iter().map(|(_, l)| l.clone()).collect();
            labels.push("+".into());
            let joined = labels.join(" · ");
            v.push(if m.enabled { joined } else { disabled_name(&joined) });
        }
        None => {}
    }
    if let Some(l) = &m.line {
        v.push(l.clone());
    }
    v
}

/// 오늘 일정 줄의 시각 자리 — 종일이면 "종일"(R7 S4).
pub fn agenda_time(row: &pcdeck_core::agenda::AgendaRow, meta: Option<&crate::agenda_ui::RowMeta>) -> String {
    if meta.is_some_and(|m| m.all_day) { crate::agenda_ui::all_day_text().to_owned() } else { row.time_text.clone() }
}

/// 오늘 일정 문구: "오늘 일정" · "10:00 수업 42분 뒤 · pcdeck" … 또는 빈 상태 문구. 제목은 `agenda::view` 값 그대로(발표 모드 가림 포함).
fn agenda_text(a: &AgendaView, meta: &[crate::agenda_ui::RowMeta]) -> Vec<String> {
    // 제목 줄 오른쪽 단추 [Google 캘린더 열기] 의 접근성 이름 — 구글 캘린더 연결 여부와 상관없이 늘 있다(R-023)
    let mut v = vec![agenda_header().to_owned(), crate::agenda_ui::open_google_calendar().to_owned()];
    for (i, r) in a.rows.iter().enumerate() {
        let m = meta.get(i);
        let mut s = format!("{} {}", agenda_time(r, m), r.title);
        if r.next {
            s = format!("{} {s}", agenda::text::NEXT_MARK);
        }
        if let Some(m) = &r.mode_name {
            s.push_str(&format!(" · {m}"));
        }
        if let Some(st) = &r.status_text {
            s.push_str(&format!(" · {st}"));
        }
        if let Some(m) = m {
            s.push_str(&format!(" · {}", m.source.label()));
        }
        v.push(s);
    }
    if a.more > 0 {
        v.push(crate::agenda_ui::more_text(a.more));
    }
    v.extend(a.empty_text.map(str::to_owned));
    v.extend(a.empty_hint.map(str::to_owned));
    v
}

/// 음악 문구: "음악" · 제목 · "아티스트 · 출처" · "재생 중" · "이전 곡 · 일시정지 · 다음 곡" / 세션 없음 + [YouTube Music 열기].
fn music_text(m: &MusicView) -> Vec<String> {
    let mut v = vec![music_header().to_owned()];
    match m.kind {
        MusicKind::Session => {
            if !m.title.is_empty() {
                v.push(m.title.clone());
            }
            if !m.artist_line.is_empty() {
                v.push(m.artist_line.clone());
            }
            v.extend(text::playback_label(m.status).map(str::to_owned));
            let names: Vec<String> = MediaAction::ALL
                .iter()
                .zip(m.can)
                .map(|(a, ok)| if ok { m.button_name(*a).to_owned() } else { disabled_name(m.button_name(*a)) })
                .collect();
            v.push(names.join(" · "));
        }
        MusicKind::NoSession | MusicKind::Unavailable => {
            v.push(ui_text::text(if m.kind == MusicKind::NoSession { "native.media.no_session" } else { "native.media.unavailable" }).to_owned());
            v.push(ui_text::text("native.media.open_youtube_music").to_owned());
        }
    }
    v
}

/// 창 텍스트(= 접근성 이름)로 쓰는 전체 문구. 화면에 그린 글자와 같은 내용이다(발표 모드 가림 포함). `cpu` = 시스템 CPU %(패널 상태).
pub fn accessible_text(c: &PanelContent, cpu: Option<u32>) -> String {
    let mut parts = vec![window_title().to_owned(), ui_text::text("native.panel.state").to_owned()];
    parts.extend(system_text(&c.system, cpu));
    parts.extend([c.commit_line.clone(), c.avail_line.clone(), c.disk_line.clone()]);
    parts.push(programs_header().into());
    for (name, detail) in &c.programs {
        parts.push(format!("{name} {detail}"));
    }
    if let Some(n) = &c.programs_note {
        parts.push(n.clone());
    }
    if let Some(u) = &c.unreadable_line {
        parts.push(u.clone());
    }
    parts.extend(modes_text(&c.modes));
    parts.extend(wmodel::accessible_parts(&c.widgets));
    parts.extend(agenda_text(&c.agenda, &c.agenda_meta));
    parts.extend(music_text(&c.music));
    if let Some(ch) = &c.claude {
        parts.push(session_header().to_owned());
        parts.push(ch.accessible.clone());
    }
    parts.push(format!("{} · {} · {}", open_dashboard_label(), glitch_label(), settings_label()));
    parts.join(" | ")
}

/// 덱 창 제목 = 접근성 이름의 머리 — 지금 언어.
pub fn window_title() -> &'static str {
    ui_text::text("native.panel.title")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelButton {
    Dashboard,
    Glitch,
    Settings,
    Pin,
    /// 모드 버튼 → 미리보기 (F-02.3)
    Mode(ModeSlot),
    /// [+] → 대시보드 작업 모드 탭
    ModeAdd,
    /// [되돌리기] (F-02.11)
    ModeRevert,
    /// [일괄 최적화] → 미리보기 카드 (F-18.1 — 아무것도 실행하지 않음, R2c-T3a)
    Optimize,
    /// 타이머 [15분]·[25분]·[50분] — 그 길이로 시작 (F-10.1, R2b)
    TimerStart(u32),
    /// 타이머 [일시정지]
    TimerPause,
    /// 타이머 [재개]
    TimerResume,
    /// 타이머 [취소]
    TimerCancel,
    /// 메모 [저장] (F-10.2 — Enter 와 같은 동작)
    NoteSave,
    /// 음악 [이전]·[재생/일시정지]·[다음] (F-10.3, R7-S2)
    Media(MediaAction),
    /// 음악 [YouTube Music 열기] — 누를 때만 기본 브라우저(F-10.3 ④)
    OpenYouTubeMusic,
    /// 오늘 일정 [Google 캘린더 열기] — 누를 때만 기본 브라우저, 고정 주소 하나(R-023)
    OpenGoogleCalendar,
    /// Claude 타일 — 막대 칩을 누를 때처럼 Claude 카드를 연다/닫는다(R4-T4a D-8)
    ClaudeTile,
}

const MODE_BUILTIN_W_DIP: f64 = 48.0;

/// 내장 모드 버튼 너비(DIP): 한글 버튼은 48 그대로, 영어처럼 글자가 더 긴 이름("Recording")은 글자 수에 맞춰 넓힌다(잘림 없이 — F-36.4).
fn builtin_w_dip(label: &str) -> f64 {
    if label.is_ascii() { (label.len() as f64 * 7.4 + 16.0).max(MODE_BUILTIN_W_DIP) } else { MODE_BUILTIN_W_DIP }
}
const MODE_ADD_W_DIP: f64 = 30.0;
const MODE_REVERT_W_DIP: f64 = 110.0;
const MODE_GAP_DIP: f64 = 6.0;
const TIMER_BTN_W_DIP: f64 = 46.0;
const TIMER_WIDE_BTN_W_DIP: f64 = 70.0;
const TIMER_BTN_GAP_DIP: f64 = 5.0;

/// 위젯 타이머 줄의 버튼들 (창 좌표, 오른쪽 정렬 — 줄이 좁으면 같은 비율로 줄인다) + 메모 [저장].
pub fn widget_buttons(l: &PanelLayout, w: &WidgetPanel) -> Vec<(PanelButton, RECT, String)> {
    if !w.available {
        return Vec::new();
    }
    let p = |v: f64| px(l.dpi, v);
    let row = l.timer.row;
    let gap = p(TIMER_BTN_GAP_DIP);
    let mut widths: Vec<i32> = w
        .timer_buttons
        .iter()
        .map(|(b, _)| if *b == PanelButton::TimerPause { p(TIMER_WIDE_BTN_W_DIP) } else { p(TIMER_BTN_W_DIP) })
        .collect();
    let gaps = gap * (widths.len() as i32 - 1).max(0);
    let total: i32 = widths.iter().sum::<i32>() + gaps;
    let room = row.right - row.left;
    if total > room && total > gaps {
        let scale = f64::from(room - gaps) / f64::from(total - gaps);
        for x in &mut widths {
            *x = (f64::from(*x) * scale).floor() as i32;
        }
    }
    let total: i32 = widths.iter().sum::<i32>() + gaps;
    let mut x = row.right - total;
    let mut out = Vec::with_capacity(widths.len() + 1);
    for ((b, label), bw) in w.timer_buttons.iter().zip(widths) {
        out.push((*b, RECT { left: x, right: x + bw, ..row }, label.clone()));
        x += bw + gap;
    }
    out.push((PanelButton::NoteSave, l.note_save, wmodel::note_save_label().to_owned()));
    out
}

/// 입력 칸(네이티브 EDIT) 자리 — 테두리 상자 안쪽, 글자 높이에 맞춰 세로 가운데. `text_h` = 글꼴 높이(px).
pub fn note_edit_rect(l: &PanelLayout, text_h: i32) -> RECT {
    let b = l.note_box;
    let inset = px(l.dpi, 7.0);
    let h = (text_h + px(l.dpi, 2.0)).min(b.bottom - b.top - 2);
    let top = b.top + ((b.bottom - b.top) - h) / 2;
    RECT { left: b.left + inset, top, right: b.right - inset, bottom: top + h }
}

pub fn widget_hit(l: &PanelLayout, w: &WidgetPanel, pt: POINT) -> Option<PanelButton> {
    widget_buttons(l, w).into_iter().find(|(_, r, _)| crate::win::rect_contains(r, pt)).map(|(b, _, _)| b)
}

/// 작업 모드 줄의 버튼들 (창 좌표). 적용 중이면 [되돌리기] 하나, 아니면 모드 버튼들 + [+].
pub fn mode_buttons(l: &PanelLayout, m: &ModePanel) -> Vec<(PanelButton, RECT, String)> {
    let p = |v: f64| px(l.dpi, v);
    let row = l.mode_row;
    if m.active.is_some() {
        return m
            .revert_label
            .map(|label| {
                (PanelButton::ModeRevert, RECT { left: row.right - p(MODE_REVERT_W_DIP), ..row }, label.to_owned())
            })
            .into_iter()
            .collect();
    }
    if m.buttons.is_empty() {
        return Vec::new();
    }
    let gap = p(MODE_GAP_DIP);
    let builtin = m.buttons.iter().filter(|(s, _)| matches!(s, ModeSlot::Builtin(_))).count() as i32;
    let custom = m.buttons.len() as i32 - builtin;
    let add_w = p(MODE_ADD_W_DIP);
    let builtin_total: i32 = m.buttons.iter().filter(|(s, _)| matches!(s, ModeSlot::Builtin(_))).map(|(_, l)| p(builtin_w_dip(l))).sum();
    let total = row.right - row.left;
    let custom_w = if custom > 0 { ((total - builtin_total - add_w - gap * (builtin + custom)) / custom).max(p(40.0)) } else { 0 };
    let mut x = row.left;
    let mut out = Vec::with_capacity(m.buttons.len() + 1);
    for (slot, label) in &m.buttons {
        let w = if matches!(slot, ModeSlot::Builtin(_)) { p(builtin_w_dip(label)) } else { custom_w };
        out.push((PanelButton::Mode(*slot), RECT { left: x, right: (x + w).min(row.right), ..row }, label.clone()));
        x += w + gap;
    }
    out.push((PanelButton::ModeAdd, RECT { left: x.min(row.right - add_w), right: (x + add_w).min(row.right), ..row }, "+".to_owned()));
    out
}

/// 적용 중 글자 "● 수업 모드 12분" 자리 ([되돌리기] 왼쪽).
pub fn mode_active_rect(l: &PanelLayout) -> RECT {
    RECT { right: l.mode_row.right - px(l.dpi, MODE_REVERT_W_DIP + MODE_GAP_DIP), ..l.mode_row }
}

/// 음악 타일 버튼: 세션이 있으면 [이전]·[재생/일시정지]·[다음](못 쓰는 것도 자리는 있다 — 흐리게), 없으면 [YouTube Music 열기].
pub fn music_buttons(l: &PanelLayout, m: &MusicView) -> Vec<(PanelButton, RECT, bool)> {
    match m.kind {
        MusicKind::Session => MediaAction::ALL.iter().zip(l.music.buttons).zip(m.can).map(|((a, r), ok)| (PanelButton::Media(*a), r, ok)).collect(),
        MusicKind::NoSession | MusicKind::Unavailable => vec![(PanelButton::OpenYouTubeMusic, l.music.open, true)],
    }
}

/// 오늘 일정 칸 단추 (R-023): [Google 캘린더 열기] — 늘 하나, 구글 캘린더 연결 여부와 무관.
pub fn agenda_buttons(l: &PanelLayout) -> Vec<(PanelButton, RECT, &'static str)> {
    vec![(PanelButton::OpenGoogleCalendar, l.agenda.open, crate::agenda_ui::open_google_calendar())]
}

/// 누른 곳의 버튼 (모드 줄·아래 줄·고정). 위젯·음악·Claude 는 [`deck_hit`].
pub fn hit(l: &PanelLayout, m: &ModePanel, pt: POINT) -> Option<PanelButton> {
    if crate::win::rect_contains(&l.pin, pt) {
        return Some(PanelButton::Pin);
    }
    if crate::win::rect_contains(&l.optimize, pt) {
        // 진행 중(적용·되돌리기·일괄 최적화 실행)이면 누를 수 없다 — 엔진이 바쁘다
        return (m.optimize && m.enabled).then_some(PanelButton::Optimize);
    }
    if crate::win::rect_contains(&l.mode_row, pt) {
        // 진행 중이면 모드 버튼은 누를 수 없다([+] 는 편집이라 언제나 된다)
        return mode_buttons(l, m)
            .into_iter()
            .find(|(b, r, _)| crate::win::rect_contains(r, pt) && (m.enabled || *b == PanelButton::ModeAdd))
            .map(|(b, _, _)| b);
    }
    l.buttons.iter().find(|(_, r)| crate::win::rect_contains(r, pt)).map(|(b, _)| *b)
}

/// 덱 전체 누름 판정: 위젯 → 오늘 일정 단추 → 음악 → Claude 타일 → 모드·아래 줄.
pub fn deck_hit(l: &PanelLayout, c: &PanelContent, pt: POINT) -> Option<PanelButton> {
    if let Some(b) = widget_hit(l, &c.widgets, pt) {
        return Some(b);
    }
    if let Some((b, _, _)) = agenda_buttons(l).into_iter().find(|(_, r, _)| crate::win::rect_contains(r, pt)) {
        return Some(b);
    }
    if crate::win::rect_contains(&l.music.tile, pt) {
        // 못 쓰는 음악 버튼은 눌러도 아무것도 하지 않는다
        return music_buttons(l, &c.music).into_iter().find(|(_, r, ok)| *ok && crate::win::rect_contains(r, pt)).map(|(b, _, _)| b);
    }
    if c.claude.is_some()
        && let Some(cl) = &l.claude
        && crate::win::rect_contains(&cl.tile, pt)
    {
        return Some(PanelButton::ClaudeTile);
    }
    hit(l, &c.modes, pt)
}

fn center(r: &RECT) -> POINT {
    POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 }
}

/// 시험 제어: 글자로 위젯 버튼 가운데 지점 찾기 (타이머 줄·[저장]).
pub fn widget_button_center(l: &PanelLayout, w: &WidgetPanel, label: &str) -> Option<POINT> {
    widget_buttons(l, w).into_iter().find(|(_, _, t)| t == label).map(|(_, r, _)| center(&r))
}

/// 시험 제어: 글자로 버튼 가운데 지점 찾기 (모드 줄·아래 줄·고정).
pub fn button_center(l: &PanelLayout, m: &ModePanel, label: &str) -> Option<POINT> {
    if let Some((_, r, _)) = mode_buttons(l, m).into_iter().find(|(_, _, t)| t == label) {
        return Some(center(&r));
    }
    if label == optimize_label() && m.optimize {
        return Some(center(&l.optimize));
    }
    let fixed = [
        (open_dashboard_label(), l.buttons[0].1),
        (glitch_label(), l.buttons[1].1),
        (settings_label(), l.buttons[2].1),
        (pin_label(), l.pin),
    ];
    fixed.iter().find(|(t, _)| *t == label).map(|(_, r)| center(r))
}

/// 시험 제어 `click deck <이름>`: 음악·일정·Claude 버튼 가운데 (`prev`·`toggle`·`next`·`youtube`·`calendar`·`claude`). 지금 없는 버튼이면 None.
pub fn deck_button_center(l: &PanelLayout, c: &PanelContent, name: &str) -> Option<POINT> {
    let want = match name {
        "prev" => PanelButton::Media(MediaAction::Prev),
        "toggle" => PanelButton::Media(MediaAction::Toggle),
        "next" => PanelButton::Media(MediaAction::Next),
        "youtube" => PanelButton::OpenYouTubeMusic,
        "calendar" => return agenda_buttons(l).first().map(|(_, r, _)| center(r)),
        "claude" => {
            return c.claude.as_ref().and(l.claude.as_ref()).map(|t| center(&t.tile));
        }
        _ => return None,
    };
    music_buttons(l, &c.music).into_iter().find(|(b, _, _)| *b == want).map(|(_, r, _)| center(&r))
}

/// 포인터가 막대·패널 밖으로 나가고 이만큼 지나면 패널 창을 파괴한다 (F-01.3).
pub const CLOSE_AFTER_MS: u128 = 1500;
/// 막대 위에 이만큼 올려 두면 패널을 연다 (F-01.3).
pub const HOVER_OPEN_MS: u32 = 400;

/// 닫기 판정 (100 ms 마다). `outside_since` = 처음 밖으로 나간 시각(ms). 반환: 지금 닫아야 하는가.
pub fn should_close(pinned: bool, inside: bool, outside_since: &mut Option<u128>, now_ms: u128) -> bool {
    if pinned || inside {
        *outside_since = None;
        return false;
    }
    let since = *outside_since.get_or_insert(now_ms);
    now_ms.saturating_sub(since) >= CLOSE_AFTER_MS
}

/// 열림 움직임 시간 (시안 `Deck.dc.html` 값). 링 세 개는 120 ms 씩 늦게 시작한다.
pub const FADE_MS: u64 = 480;
pub const RING_MS: u64 = 1100;
pub const RING_STAGGER_MS: u64 = 120;
pub const SPARK_MS: u64 = 1400;
/// 이 시각이 지나면 움직임 타이머를 멈춘다 (가장 늦게 끝나는 것 = 추이 선 1400 ms, 링 셋째 240 + 1100 = 1340 ms)
pub const ANIM_TOTAL_MS: u64 = if SPARK_MS > 2 * RING_STAGGER_MS + RING_MS { SPARK_MS } else { 2 * RING_STAGGER_MS + RING_MS };

/// 열린 뒤 `elapsed_ms` 시점의 진행도 (0~1). `enabled` = Windows "애니메이션 효과" — 꺼져 있으면 곧바로 끝 상태.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    /// 창 불투명도 (계층 창 알파)
    pub fade: f64,
    /// 시스템 링 3개 (타이머 링은 첫째 링과 같이 찬다)
    pub rings: [f64; 3],
    /// 추이 선이 왼쪽부터 그려진 비율
    pub spark: f64,
}

impl Motion {
    pub const DONE: Motion = Motion { fade: 1.0, rings: [1.0; 3], spark: 1.0 };
}

pub fn motion_at(elapsed_ms: u64, enabled: bool) -> Motion {
    if !enabled || elapsed_ms >= ANIM_TOTAL_MS {
        return Motion::DONE;
    }
    let t = |start: u64, dur: u64| (elapsed_ms.saturating_sub(start) as f64 / dur as f64).clamp(0.0, 1.0);
    let bz = crate::gfx::cubic_bezier;
    Motion {
        // 시안: drop 480ms cubic-bezier(.2,.9,.2,1) · ring 1100ms (.2,.8,.2,1) · draw 1400ms (.3,.7,.2,1)
        fade: bz(0.2, 0.9, 0.2, 1.0, t(0, FADE_MS)),
        rings: [0, 1, 2].map(|i| bz(0.2, 0.8, 0.2, 1.0, t(i * RING_STAGGER_MS, RING_MS))),
        spark: bz(0.3, 0.7, 0.2, 1.0, t(0, SPARK_MS)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::FakeScenario;
    use crate::feed::fake_update;

    #[test]
    fn content_has_ac02_lines_and_top5() {
        let u = fake_update(FakeScenario::Normal, 0, 1);
        let c = build(Some(&u), false, "C:");
        assert_eq!(c.commit_line, "커밋 차지 21.5 / 34.7 GB (62%) · 정상");
        assert_eq!(c.avail_line, "여유 메모리 최근 5분 최소 0.7 GB");
        assert_eq!(c.disk_line, "C: 여유 170 GB");
        assert_eq!(c.programs.len(), 5);
        assert_eq!(c.programs[0], ("Chrome".into(), "34개 · 4.7 GB".into()));
        assert_eq!(c.unreadable_line.as_deref(), Some("읽을 수 없음 47개"));
    }

    /// AC-54 일부: 발표 모드면 접근성 문구 어디에도 프로그램 이름이 없다. 끄면 다시 보인다.
    #[test]
    fn presentation_mode_masks_program_names() {
        let u = fake_update(FakeScenario::Normal, 0, 1);
        let names = ["Chrome", "Claude", "VS Code", "WebView2", "Zoom", "chrome", "claude", "Code", "Zoom.exe"];
        let masked = accessible_text(&build(Some(&u), true, "C:"), None);
        for n in names {
            assert!(!masked.contains(n), "가려지지 않음: {n} in {masked}");
        }
        assert!(masked.contains("●●● 34개 · 4.7 GB"));
        let plain = accessible_text(&build(Some(&u), false, "C:"), None);
        assert!(plain.contains("Chrome 34개 · 4.7 GB"));
    }

    fn widgets_idle() -> WidgetPanel {
        wmodel::panel(None, None, None, None, false, 0)
    }

    fn widgets_running() -> WidgetPanel {
        use pcdeck_core::widgets::timer::{Timer, TimerState};
        let t = Timer { id: 1, duration_ms: 1_500_000, started_at_ms: 0, ends_at_ms: 1_500_000, remaining_ms: None, state: TimerState::Running };
        wmodel::panel(Some(&t), None, None, None, false, 0)
    }

    fn modes_idle() -> ModePanel {
        use pcdeck_core::modes::PresetKind;
        ModePanel {
            buttons: vec![
                (ModeSlot::Builtin(PresetKind::Class), "수업".into()),
                (ModeSlot::Builtin(PresetKind::Record), "녹화".into()),
                (ModeSlot::Builtin(PresetKind::Dev), "개발".into()),
                (ModeSlot::Custom(5), "아주 긴 사용자 모드 이름".into()),
                (ModeSlot::Custom(6), "둘째".into()),
            ],
            enabled: true,
            optimize: true,
            ..ModePanel::default()
        }
    }

    fn snap(present: bool, status: PlaybackStatus) -> MediaSnapshot {
        MediaSnapshot {
            available: true,
            present,
            source_label: "시험 앱".into(),
            title: pcdeck_core::media::text::normalize("시험 곡 제목"),
            artist: pcdeck_core::media::text::normalize("시험 아티스트"),
            status,
            can_prev: true,
            can_toggle: true,
            can_next: false,
            position_ms: Some(72_000),
            duration_ms: Some(188_000),
            timeline_updated_unix_ms: Some(1_000_000),
            session_count: u32::from(present),
        }
    }

    fn full_content() -> PanelContent {
        let mut c = build(Some(&fake_update(FakeScenario::Normal, 0, 1)), false, "C:");
        c.modes = modes_idle();
        c.widgets = widgets_running();
        c.music = MusicView::from_snapshot(&snap(true, PlaybackStatus::Playing), false);
        c.claude = Some(crate::claude_ui::model::chip(crate::claude_ui::model::Counts { waiting: 1, working: 1, ..Default::default() }));
        c
    }

    /// 버튼은 겹치지 않고, 각 버튼 가운데를 누르면 그 버튼이다 — 배율 4가지 × (기본·좁은 4칸·2칸).
    #[test]
    fn every_button_hits_itself_at_each_dpi() {
        for dpi in [96, 120, 144, 192] {
            for work in [None, Some(px(dpi, 660.0)), Some(px(dpi, 480.0))] {
                let l = layout(dpi, work, true);
                let c = full_content();
                let m = &c.modes;
                let mut all: Vec<(PanelButton, RECT)> = Vec::new();
                all.extend(mode_buttons(&l, m).into_iter().map(|(b, r, _)| (b, r)));
                all.extend(widget_buttons(&l, &c.widgets).into_iter().map(|(b, r, _)| (b, r)));
                all.extend(music_buttons(&l, &c.music).into_iter().filter(|x| x.2).map(|(b, r, _)| (b, r)));
                all.extend(agenda_buttons(&l).into_iter().map(|(b, r, _)| (b, r)));
                all.extend(l.buttons.iter().copied());
                all.push((PanelButton::Pin, l.pin));
                all.push((PanelButton::Optimize, l.optimize));
                for (i, (b, r)) in all.iter().enumerate() {
                    assert!(r.left >= 0 && r.right <= l.w && r.top >= 0 && r.bottom <= l.h, "dpi {dpi} {work:?}: {b:?} {r:?}");
                    assert!(r.right > r.left && r.bottom > r.top, "dpi {dpi} {work:?}: {b:?} {r:?}");
                    assert_eq!(deck_hit(&l, &c, center(r)), Some(*b), "dpi {dpi} {work:?}");
                    for (b2, r2) in &all[i + 1..] {
                        let ov = r.left < r2.right && r2.left < r.right && r.top < r2.bottom && r2.top < r.bottom;
                        assert!(!ov, "dpi {dpi} {work:?}: {b:?} {r:?} / {b2:?} {r2:?}");
                    }
                }
                // 못 쓰는 [다음] 은 눌러도 없음, Claude 타일은 어디를 눌러도 카드
                let next = l.music.buttons[2];
                assert_eq!(deck_hit(&l, &c, center(&next)), None, "can_next=false");
                let ct = l.claude.as_ref().unwrap().tile;
                assert_eq!(deck_hit(&l, &c, POINT { x: ct.left + 3, y: ct.bottom - 3 }), Some(PanelButton::ClaudeTile));
                // 링·일정·프로그램은 누르는 곳이 아니다 (일정 타일은 가운데 — 제목 줄 오른쪽 [Google 캘린더 열기] 만 단추, R-023)
                for r in l.sys.rings.iter().chain([&l.agenda.tile, &l.programs_tile]) {
                    assert_eq!(deck_hit(&l, &c, center(r)), None, "dpi {dpi}");
                }
                // R-023: 일정 줄·제목·"외 N개" 어디를 눌러도 단추가 아니다(일정 목록을 가리지 않음)
                for r in l.agenda.rows.iter().chain([&l.agenda.header, &l.agenda.more]) {
                    assert_eq!(deck_hit(&l, &c, center(r)), None, "dpi {dpi} {work:?}: {r:?}");
                }
                assert_eq!(deck_hit(&l, &c, POINT { x: l.agenda.open.left - 1, y: center(&l.agenda.open).y }), None);
                assert_eq!(deck_hit(&l, &c, POINT { x: l.agenda.open.right, y: center(&l.agenda.open).y }), None, "오른쪽 끝 밖");
                assert_eq!(deck_hit(&l, &c, POINT { x: 1, y: 1 }), None);
                // 입력 칸은 버튼이 아니다
                let e = note_edit_rect(&l, px(dpi, 16.0));
                assert!(e.left > l.note_box.left && e.right < l.note_box.right && e.top >= l.note_box.top && e.bottom <= l.note_box.bottom);
                assert_eq!(deck_hit(&l, &c, center(&e)), None);
                // 쉬는 타이머(버튼 3개)도 줄 안
                for (_, r, _) in widget_buttons(&l, &widgets_idle()) {
                    assert!(r.left >= l.timer.row.left || r == l.note_save, "dpi {dpi} {work:?}: {r:?}");
                }
            }
        }
    }

    #[test]
    fn claude_off_has_no_tile_and_no_text() {
        let l = layout(96, None, false);
        let mut c = full_content();
        c.claude = None;
        assert!(l.claude.is_none());
        assert!(deck_button_center(&l, &c, "claude").is_none());
        let t = accessible_text(&c, None);
        assert!(!t.contains(session_header()), "F-04.1: 칩이 꺼지면 접근성 요소도 없다: {t}");
        let c = full_content();
        assert!(accessible_text(&c, None).contains("Claude Code | Claude 2 — 입력 대기 1, 작업 중 1"));
    }

    #[test]
    fn system_view_from_overview_and_text() {
        let u = fake_update(FakeScenario::Normal, 0, 1);
        let c = build(Some(&u), false, "C:");
        // 21.5 / 34.7 = 62% · 디스크 (500 - 170) / 500 = 66%
        assert_eq!(c.system, SystemView { commit_pct: Some(62), commit_level: GaugeLevel::Normal, disk_pct: Some(66), disk_level: GaugeLevel::Normal });
        let t = accessible_text(&c, Some(18));
        assert!(t.contains("PC 상태 | 시스템 | 메모리 62% 정상 | CPU 18% | 디스크 사용 66% 정상 | 커밋 차지"), "{t}");
        assert!(accessible_text(&c, None).contains("| CPU — |"));
        let c = build(Some(&fake_update(FakeScenario::Unknown, 0, 2)), false, "C:");
        assert_eq!((c.system.commit_pct, c.system.commit_level), (None, GaugeLevel::Unknown));
        assert_eq!(build(None, false, "C:").system, SystemView::default());
        assert!(accessible_text(&build(None, false, "C:"), None).contains("메모리 — 알 수 없음"));
    }

    #[test]
    fn music_view_and_text_mask() {
        let v = MusicView::from_snapshot(&snap(true, PlaybackStatus::Playing), false);
        assert_eq!((v.kind, v.artist_line.as_str(), v.can), (MusicKind::Session, "시험 아티스트 · 시험 앱", [true, true, false]));
        assert_eq!(v.progress(1_000_000), Some((72_000, 188_000)));
        assert_eq!(v.progress(1_010_000), Some((82_000, 188_000)), "재생 중이면 지난 시간을 더한다");
        let t = music_text(&v).join(" | ");
        assert!(t.contains("시험 곡 제목") && t.contains("재생 중") && t.contains("이전 곡 · 일시정지 · 다음 곡(누를 수 없음)"), "{t}");
        let p = MusicView::from_snapshot(&snap(true, PlaybackStatus::Paused), false);
        assert_eq!(p.progress(9_000_000), Some((72_000, 188_000)), "멈춤이면 외삽하지 않는다");
        assert!(music_text(&p).join(" ").contains("이전 곡 · 재생 · 다음 곡"));
        let m = MusicView::from_snapshot(&snap(true, PlaybackStatus::Playing), true);
        let t = music_text(&m).join(" | ");
        assert!(!t.contains("시험 곡") && !t.contains("시험 아티스트") && t.contains("●●●"), "발표 모드 가림: {t}");
        assert!(!format!("{m:?}").contains("시험"), "Debug 에 제목 없음");
        let none = MusicView::from_snapshot(&snap(false, PlaybackStatus::Unknown), false);
        assert_eq!(music_text(&none), ["음악", "재생 중인 음악 없음", "YouTube Music 열기"]);
        let off = MusicView::from_snapshot(&MediaSnapshot::none(false), false);
        assert_eq!(off.kind, MusicKind::Unavailable);
        assert_eq!(mmss(72_000), "1:12");
        let l = layout(96, None, true);
        assert_eq!(music_buttons(&l, &none), vec![(PanelButton::OpenYouTubeMusic, l.music.open, true)]);
        let mut c = full_content();
        c.music = none;
        assert_eq!(deck_hit(&l, &c, deck_button_center(&l, &c, "youtube").unwrap()), Some(PanelButton::OpenYouTubeMusic));
        assert!(deck_button_center(&l, &c, "toggle").is_none());
    }

    /// R-023: 오늘 일정 칸에 [Google 캘린더 열기] 단추가 늘 있고(일정이 있든 없든), 누르는 곳은 `deck_hit` 이 그 단추로 돌려주며,
    /// 여는 주소는 정확히 첫 화면 하나(경로·쿼리·계정 없음).
    #[test]
    fn agenda_open_button_is_always_there_and_url_is_fixed() {
        assert_eq!(pcdeck_core::calendar::GOOGLE_CALENDAR_URL, "https://calendar.google.com");
        let u = pcdeck_core::calendar::GOOGLE_CALENDAR_URL;
        assert!(!u.contains(['?', '#', '@']) && u.matches('/').count() == 2 && !u.ends_with('/'), "경로·쿼리·계정 없음: {u}");
        assert_eq!(crate::agenda_ui::open_google_calendar(), "Google 캘린더 열기");
        for dpi in [96, 120, 144, 192] {
            for work in [None, Some(px(dpi, 660.0)), Some(px(dpi, 480.0))] {
                for claude in [true, false] {
                    let l = layout(dpi, work, claude);
                    let full = full_content();
                    let mut empty = full_content();
                    empty.agenda = empty_agenda();
                    empty.agenda_meta = Vec::new();
                    for c in [&full, &empty] {
                        assert_eq!(agenda_buttons(&l), vec![(PanelButton::OpenGoogleCalendar, l.agenda.open, "Google 캘린더 열기")]);
                        let at = deck_button_center(&l, c, "calendar").expect("단추 자리");
                        assert_eq!(deck_hit(&l, c, at), Some(PanelButton::OpenGoogleCalendar), "dpi {dpi} {work:?}");
                        assert_eq!(at, center(&l.agenda.open));
                        assert!(accessible_text(c, None).contains("오늘 일정 | Google 캘린더 열기"), "접근성 이름");
                    }
                }
            }
        }
    }

    #[test]
    fn motion_follows_setting_and_ends() {
        assert_eq!(motion_at(0, false), Motion::DONE, "애니메이션 효과가 꺼져 있으면 곧바로 끝 상태");
        assert_eq!(motion_at(ANIM_TOTAL_MS, true), Motion::DONE);
        assert_eq!(ANIM_TOTAL_MS, 1400);
        let m0 = motion_at(0, true);
        assert_eq!((m0.fade, m0.rings, m0.spark), (0.0, [0.0; 3], 0.0));
        let m = motion_at(FADE_MS, true);
        assert_eq!(m.fade, 1.0, "창은 480 ms 에 다 보인다");
        assert!(m.rings[0] > m.rings[1] && m.rings[1] > m.rings[2], "링은 120 ms 씩 늦다: {:?}", m.rings);
        let mut last = motion_at(0, true);
        for ms in (0..=ANIM_TOTAL_MS).step_by(16) {
            let m = motion_at(ms, true);
            assert!(m.fade >= last.fade && m.spark >= last.spark && (0..3).all(|i| m.rings[i] >= last.rings[i]), "{ms}");
            last = m;
        }
    }

    #[test]
    fn busy_disables_mode_buttons_but_not_add_and_active_shows_revert() {
        let l = layout(96, None, true);
        let mut m = modes_idle();
        m.enabled = false;
        assert_eq!(hit(&l, &m, button_center(&l, &m, "수업").unwrap()), None, "진행 중에는 모드 버튼이 안 눌린다");
        assert_eq!(hit(&l, &m, button_center(&l, &m, optimize_label()).unwrap()), None, "진행 중에는 [일괄 최적화] 도 안 눌린다");
        let mut c = build(None, false, "C:");
        c.modes = m.clone();
        assert!(accessible_text(&c, None).contains("작업 모드 | 일괄 최적화(누를 수 없음)"), "{}", accessible_text(&c, None));
        let none = ModePanel { optimize: false, ..ModePanel::default() };
        assert!(button_center(&l, &none, optimize_label()).is_none(), "엔진이 없으면 버튼도 없다");
        assert_eq!(hit(&l, &m, button_center(&l, &m, "+").unwrap()), Some(PanelButton::ModeAdd));
        let active = ModePanel { active: Some("수업 모드 12분".into()), revert_label: Some("되돌리기"), enabled: true, ..ModePanel::default() };
        let p = button_center(&l, &active, "되돌리기").unwrap();
        assert_eq!(hit(&l, &active, p), Some(PanelButton::ModeRevert));
        assert!(mode_active_rect(&l).right <= mode_buttons(&l, &active)[0].1.left);
        c.modes = active;
        assert!(accessible_text(&c, None).contains("작업 모드 | 수업 모드 12분 | 되돌리기"));
        let p = button_center(&l, &modes_idle(), "녹화").unwrap();
        assert_eq!(hit(&l, &modes_idle(), p), Some(PanelButton::Mode(ModeSlot::Builtin(pcdeck_core::modes::PresetKind::Record))));
        assert_eq!(hit(&l, &modes_idle(), button_center(&l, &modes_idle(), pin_label()).unwrap()), Some(PanelButton::Pin));
    }

    #[test]
    fn agenda_text_rows_and_empty() {
        assert_eq!(agenda_text(&empty_agenda(), &[]), ["오늘 일정", "Google 캘린더 열기", "오늘 일정이 없습니다", "작업 모드에 예약을 넣으면 여기에 보입니다"]);
        let v = AgendaView {
            rows: vec![
                agenda::AgendaRow { time_text: "09:00".into(), title: "개발".into(), mode_name: None, past: true, next: false, status_text: Some("끝".into()) },
                agenda::AgendaRow { time_text: "10:00".into(), title: "수업".into(), mode_name: None, past: false, next: true, status_text: Some("42분 뒤".into()) },
            ],
            more: 2,
            empty_text: None,
            empty_hint: None,
        };
        assert_eq!(agenda_text(&v, &[]), ["오늘 일정", "Google 캘린더 열기", "09:00 개발 · 끝", "▶ 10:00 수업 · 42분 뒤", "외 2개"]);
        let meta = [
            crate::agenda_ui::RowMeta { source: crate::agenda_ui::RowSource::Google, all_day: true },
            crate::agenda_ui::RowMeta { source: crate::agenda_ui::RowSource::Pcdeck, all_day: false },
        ];
        assert_eq!(agenda_text(&v, &meta)[2..4], ["종일 개발 · 끝 · 구글", "▶ 10:00 수업 · 42분 뒤 · pcdeck"]);
    }

    /// R7-S1 새 문구는 03(§2.1·§2.2 끝·F-10 `[R7 S1]`)에 글자 그대로 있다 — 문구 SSOT 대조.
    #[test]
    fn r7_s1_strings_are_in_03() {
        // 공개 소스 트리(내부 설계 문서 폴더 없음)에서는 None — 03 원문 대조만 건너뛰고 문구 표 쪽 단언은 그대로 돈다
        let doc = crate::design_docs::read("docs/plan/03-features.md");
        let s1 = doc.as_deref().map(|d| d.split("`[R7 S1]` **덱(C안 Compact Deck)**").nth(1).expect("§2.2 덱 문단"));
        // 한국어 열이 03 원문과 같다(언어 전역을 건드리지 않고 이 스레드만 한국어로 못 박는다)
        ui_text::with_lang(pcdeck_core::i18n::Lang::Ko, || {
            for w in [
                sys_header(),
                sys_cpu(),
                sys_disk(),
                ui_text::text("native.panel.disk_use"), // 디스크 링 접근성 이름 "디스크 사용 66% 정상" 의 앞부분
                sys_trend(),
                NO_VALUE,
                agenda_header(),
                music_header(),
                session_header(),
                programs_header(),
                modes_header(),
                optimize_label(),
                pin_label(),
                pinned_label(),
                "(누를 수 없음)",
                "시스템 | 메모리 62% 정상 | CPU 18% | **디스크 사용** 66% 정상",
                &format!("\"{ACTIVE_MARK} 수업 모드 12분\""),
                pcdeck_core::media::ui_text::NO_SESSION,
                pcdeck_core::media::ui_text::OPEN_YOUTUBE_MUSIC,
                crate::agenda_ui::open_google_calendar(),
                pcdeck_core::calendar::GOOGLE_CALENDAR_URL,
            ] {
                if let Some(s1) = s1 {
                    assert!(s1.contains(w), "03 §2.2 덱 문단에 없음: {w}");
                }
            }
            // 코어의 한국어 문구와 같은 글자(코어는 한국어만 만든다 — 앱이 같은 값을 문구 표에서 다시 낸다)
            assert_eq!(ui_text::text("native.media.no_session"), pcdeck_core::media::ui_text::NO_SESSION);
            assert_eq!(ui_text::text("native.media.unavailable"), pcdeck_core::media::ui_text::UNAVAILABLE);
            assert_eq!(ui_text::text("native.media.open_youtube_music"), pcdeck_core::media::ui_text::OPEN_YOUTUBE_MUSIC);
            assert_eq!(ui_text::text("native.media.prev"), pcdeck_core::media::ui_text::BTN_PREV);
            assert_eq!(ui_text::text("native.media.play"), pcdeck_core::media::ui_text::BTN_PLAY);
            assert_eq!(ui_text::text("native.media.pause"), pcdeck_core::media::ui_text::BTN_PAUSE);
            assert_eq!(ui_text::text("native.media.next"), pcdeck_core::media::ui_text::BTN_NEXT);
            assert_eq!(ui_text::text("native.media.playing"), pcdeck_core::media::ui_text::STATUS_PLAYING);
            assert_eq!(ui_text::text("native.media.paused"), pcdeck_core::media::ui_text::STATUS_PAUSED);
            assert_eq!(ui_text::text("native.agenda.empty"), agenda::text::empty());
            assert_eq!(ui_text::text("native.agenda.empty_hint"), agenda::text::empty_hint());
            assert_eq!(ui_text::text("native.agenda.past"), agenda::text::past());
            assert_eq!(ui_text::text("native.agenda.now"), agenda::text::now());
            assert_eq!(crate::agenda_ui::more_text(3), agenda::text::more(3));
            assert_eq!(crate::agenda_ui::chip_text(12), agenda::text::chip(12));
            assert_eq!(ui_text::format("native.agenda.in_minutes", &[("n", "42")]), agenda::text::in_minutes(42));
            for lv in [GaugeLevel::Normal, GaugeLevel::Caution, GaugeLevel::Danger, GaugeLevel::Unknown] {
                assert_eq!(text::level_label(lv), lv.label_ko());
            }
        });
        let Some(doc) = doc else { return };
        let chip = format!("\"{} 곡 제목\"", crate::media_ui::CHIP_MARK);
        assert!(doc.contains(&format!("**{}**", chip.trim_matches('"'))) || doc.contains(&chip), "03 §2.1 에 곡 칩 없음");
        assert!(doc.contains(&format!("**\"{}\"**", agenda::text::chip(12))), "03 §2.1 에 다음 일정 칩 없음");
        use pcdeck_core::media::ui_text as core_media;
        for name in [core_media::BTN_PREV, core_media::BTN_PLAY, core_media::BTN_PAUSE, core_media::BTN_NEXT, core_media::STATUS_PLAYING] {
            assert!(doc.contains(&format!("\"{name}\"")), "03 에 없음: {name}");
        }
    }

    #[test]
    fn close_after_1500ms_outside_unless_pinned() {
        let mut since = None;
        assert!(!should_close(false, false, &mut since, 1000));
        assert!(!should_close(false, false, &mut since, 2400));
        assert!(should_close(false, false, &mut since, 2500));
        // 다시 들어오면 초기화
        let mut since = Some(0);
        assert!(!should_close(false, true, &mut since, 5000));
        assert_eq!(since, None);
        // 고정이면 닫지 않는다
        let mut since = None;
        assert!(!should_close(true, false, &mut since, 0));
        assert!(!should_close(true, false, &mut since, 10_000));
    }
}
