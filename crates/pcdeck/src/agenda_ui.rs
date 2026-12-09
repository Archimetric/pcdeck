//! 오늘 일정 화면 쪽 (R7-S3 의 UI 절반, F-15) — 덱 "오늘 일정" 타일 + 막대 "다음 일정 N분" 칩 + 현지 시계(시험 모드 주입).
//!
//! - 일정 = 코어 `agenda::today(지금, 모드 목록, 캘린더 일정)` — 지금은 캘린더 일정이 없다(S4 가 더한다). 계산은 값싸서(모드 몇 개의
//!   예약 문자열 해석) `app::view::refresh_views` 가 그때마다 한다.
//! - 다시 그리기: 코어 `agenda::next_refresh` 가 말하는 시각(다음 분 경계 또는 자정)에 **한 번** 울리는 주 창 타이머
//!   [`AGENDA_TIMER`] 하나 — 1초 타이머는 없다(기존 위젯 타이머와 같은 방식). 내용이 바뀌지 않으면 덱은 다시 그리지 않는다
//!   (`PanelContent` 비교).
//! - 현지 시계: 운영 = 코어 `SystemLocalClock`(`GetLocalTime`). **시험 모드만** 시험 명령 `clock set|advance|off` 로 코어
//!   `ManualLocalClock` 을 끼운다(시험 제어 파일은 시험 모드에만 있다 — 사용자가 켤 수 있는 스위치가 아니다). 같은 시계를 예약 판정
//!   (`modes_ui::triggers`)도 쓰고, 시험 기능 빌드(`test-calendar`)의 캘린더 시계(`calendar_ui`)도 쓴다 — 그래서 UI 스레드 전용이
//!   아니라 프로세스 하나에 하나(잠금)다.

use crate::app::{log, with};
use crate::ui_text;
use pcdeck_core::agenda::{self, AgendaItem, AgendaView};
use pcdeck_core::modes::Preset;
use pcdeck_core::modes::schedule::{LocalClock, LocalDateTime, ManualLocalClock, system_local_now};
use std::sync::{Mutex, PoisonError};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

/// 주 창 타이머 번호 (다음 표시 변화 시각에 한 번)
pub const AGENDA_TIMER: usize = 7;
/// 분 경계를 확실히 넘긴 뒤 울리도록 더하는 여유(ms)
const WAKE_SLACK_MS: u64 = 300;

/// 시험 모드 시계. None = 운영 시계.
static TEST_CLOCK: Mutex<Option<ManualLocalClock>> = Mutex::new(None);

fn test_clock() -> std::sync::MutexGuard<'static, Option<ManualLocalClock>> {
    TEST_CLOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 지금 현지 시각 — 예약 판정·오늘 일정(·시험 기능 빌드의 캘린더 시계)이 같이 쓴다. 어느 스레드에서 불러도 된다.
pub fn now_local() -> LocalDateTime {
    let manual = test_clock().as_ref().map(LocalClock::now_local);
    manual.unwrap_or_else(system_local_now)
}

/// 시험 모드 시계를 끼운다(`None` = 운영 시계로). 반환: 지금 시각.
pub fn set_test_clock(t: Option<LocalDateTime>) -> LocalDateTime {
    *test_clock() = t.map(ManualLocalClock::new);
    now_local()
}

/// 시험 모드 시계를 `secs` 초 옮긴다(끼운 시계가 없으면 아무것도 안 함). 반환: 옮겼는가.
pub fn advance_test_clock(secs: i64) -> bool {
    test_clock().as_ref().map(|m| m.advance(secs)).is_some()
}

pub fn test_clock_active() -> bool {
    test_clock().is_some()
}

/// `YYYY-MM-DD HH:MM:SS` 해석 (시험 명령).
pub fn parse_local(s: &str) -> Option<LocalDateTime> {
    let (d, t) = s.trim().split_once(' ')?;
    let mut dp = d.split('-').map(str::parse::<i64>);
    let mut tp = t.split(':').map(str::parse::<i64>);
    let (y, mo, da) = (dp.next()?.ok()?, dp.next()?.ok()?, dp.next()?.ok()?);
    let (h, mi, se) = (tp.next()?.ok()?, tp.next()?.ok()?, tp.next().unwrap_or(Ok(0)).ok()?);
    LocalDateTime::ymd_hms(i32::try_from(y).ok()?, u8::try_from(mo).ok()?, u8::try_from(da).ok()?, u8::try_from(h).ok()?, u8::try_from(mi).ok()?, u8::try_from(se).ok()?)
}

/// 화면 쪽 오늘 일정 상태 (`App::agenda`).
#[derive(Default)]
pub struct AgendaUi {
    /// 마지막으로 건 타이머의 목표 시각
    pub armed_for: Option<LocalDateTime>,
    pub wakes: u64,
}

/// 덱 오늘 일정 줄의 출처(R7 S4 — SPEC §4.1 "구글" / "pcdeck"). 글자는 보일 때 지금 언어로 찾는다(R13 T-B1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowSource {
    Google,
    Pcdeck,
}

impl RowSource {
    /// 출처 이름표 — 지금 언어.
    pub fn label(self) -> &'static str {
        ui_text::text(match self {
            RowSource::Google => "native.agenda.source_google",
            RowSource::Pcdeck => "native.agenda.source_pcdeck",
        })
    }
}

/// 종일 일정의 시각 자리(R7 S4).
pub fn all_day_text() -> &'static str {
    ui_text::text("native.agenda.all_day")
}

/// 덱 오늘 일정 칸 단추 글자·접근성 이름(R-023 — 03 §2.2 덱 문단이 문구 SSOT, `panel::model` 시험이 대조).
pub fn open_google_calendar() -> &'static str {
    ui_text::text("native.agenda.open_google")
}

/// "외 N개" — 줄에 못 넣은 일정 수(코어 `agenda::text::more` 의 지금 언어판).
pub fn more_text(n: usize) -> String {
    ui_text::format("native.agenda.more", &[("n", &n.to_string())])
}

/// 막대 칩 "다음 일정 N분"(코어 `agenda::text::chip` 의 지금 언어판).
pub fn chip_text(n: u32) -> String {
    ui_text::format("native.agenda.chip", &[("n", &n.to_string())])
}

/// 줄 오른쪽 상태 글자: 지난 일정 "끝", 다음 일정 "N분 뒤"(0 이면 "지금"). 코어 `agenda::view` 가 한국어로 만든 값 대신 같은 규칙으로 다시 만든다.
fn status_text(row: &agenda::AgendaRow, now: LocalDateTime) -> Option<String> {
    if row.past {
        return Some(ui_text::text("native.agenda.past").to_owned());
    }
    if !row.next {
        return None;
    }
    // 다음 일정의 시작 = 오늘 날짜의 그 분("HH:MM" — 오늘 일정이라 날짜가 같다). 읽지 못하면 코어가 만든 글자를 그대로 둔다
    let minutes = row.time_text.split_once(':').and_then(|(h, m)| {
        let (h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
        let start = LocalDateTime::at_minute(now.date(), u16::try_from(h * 60 + m).ok()?)?;
        Some(agenda::minutes_until(start, now))
    })?;
    Some(if minutes == 0 {
        ui_text::text("native.agenda.now").to_owned()
    } else {
        ui_text::format("native.agenda.in_minutes", &[("n", &minutes.to_string())])
    })
}

/// 코어 `agenda::view` 의 한국어 글자(상태·빈 문구)를 지금 언어로 바꾼다. 줄·시각·제목·순서는 그대로다.
fn localize_view(view: &mut AgendaView, now: LocalDateTime) {
    for row in &mut view.rows {
        if let Some(s) = status_text(row, now) {
            row.status_text = Some(s);
        }
    }
    if view.empty_text.is_some() {
        view.empty_text = Some(ui_text::text("native.agenda.empty"));
    }
    if view.empty_hint.is_some() {
        view.empty_hint = Some(ui_text::text("native.agenda.empty_hint"));
    }
}

/// `AgendaView` 의 한 줄에 붙이는 표시 값 — 출처 이름표와 종일 여부. 코어 `agenda::view` 는 이 값을 주지 않으므로(코어 범위) 같은 창
/// 계산(다음 일정부터 최대 4줄, 끝을 넘지 않게)으로 줄 ↔ 항목을 맞춘다. 줄의 시각 글자가 항목과 하나라도 다르면(코어 규칙이 바뀐 경우)
/// 표시 값을 붙이지 않는다 — 틀린 출처를 그리지 않는다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowMeta {
    pub source: RowSource,
    pub all_day: bool,
}

/// 오늘 일정 계산 결과 (한 번의 화면 갱신 동안).
pub struct Today {
    pub now: LocalDateTime,
    pub items: Vec<AgendaItem>,
    pub view: AgendaView,
    /// `view.rows` 와 같은 길이(맞추지 못하면 빈 목록)
    pub meta: Vec<RowMeta>,
    /// 막대 칩 "다음 일정 N분" (60분 안일 때만 — 제목 없음)
    pub chip: Option<String>,
}

/// 오늘 일정. `with_calendar` = 구글 캘린더 오늘 일정을 합칠까(`calendar_ui` — 스냅숏 날짜가 오늘일 때만). 발표 모드 값은 코어
/// `agenda::view` 가 캘린더 제목을 가리는 데 쓴다(요구 6).
pub fn today(presets: &[Preset], presentation: bool, with_calendar: bool) -> Today {
    let now = now_local();
    let events = if with_calendar { crate::calendar_ui::events_for(now) } else { Vec::new() };
    today_with(presets, presentation, &events, now)
}

pub fn today_with(presets: &[Preset], presentation: bool, events: &[agenda::CalendarEvent], now: LocalDateTime) -> Today {
    let items = agenda::today(now, presets, events);
    let mut view = agenda::view(&items, now, presentation, agenda::any_schedule(presets));
    localize_view(&mut view, now);
    let chip = agenda::next_within(&items, now, agenda::CHIP_WITHIN_MIN).map(|(_, n)| chip_text(n));
    let meta = row_meta(&items, &view, now);
    Today { now, items, view, meta, chip }
}

fn is_all_day(it: &AgendaItem) -> bool {
    it.external()
        && it.start.minute_of_day() == 0
        && it.end.is_some_and(|e| it.start.date().add_days(1) == Some(e.date()) && e.minute_of_day() == 0)
}

fn row_meta(items: &[AgendaItem], view: &AgendaView, now: LocalDateTime) -> Vec<RowMeta> {
    if view.rows.is_empty() {
        return Vec::new();
    }
    let start = agenda::next_index(items, now).unwrap_or(items.len()).min(items.len().saturating_sub(agenda::MAX_ROWS));
    let window = items.get(start..start + view.rows.len()).unwrap_or(&[]);
    if window.len() != view.rows.len() {
        return Vec::new();
    }
    let same = window
        .iter()
        .zip(&view.rows)
        .all(|(it, row)| pcdeck_core::modes::schedule::hhmm(it.start.minute_of_day()) == row.time_text && it.title.is_empty() == row.title.is_empty());
    if !same {
        return Vec::new();
    }
    window
        .iter()
        .map(|it| RowMeta { source: if it.external() { RowSource::Google } else { RowSource::Pcdeck }, all_day: is_all_day(it) })
        .collect()
}

impl AgendaUi {
    /// 다음 변화 시각에 한 번 울리게 건다(같은 목표면 다시 걸지 않는다). 주 창 타이머는 동기 메시지를 보내지 않아 상태를 빌린 채로 불러도 된다.
    pub fn arm(&mut self, main: HWND, t: &Today) {
        let at = agenda::next_refresh(&t.items, t.now);
        if self.armed_for == Some(at) {
            return;
        }
        self.armed_for = Some(at);
        let ms = agenda::seconds_until(at, t.now).saturating_mul(1000).saturating_add(WAKE_SLACK_MS).max(1000);
        let delay = u32::try_from(ms).unwrap_or(u32::MAX);
        unsafe {
            SetTimer(Some(main), AGENDA_TIMER, delay, None);
        }
        log(&format!("agenda-armed at={at} delay_ms={delay} items={}", t.items.len()));
    }
}

/// 주 창 `AGENDA_TIMER` — 한 번 울리면 멈추고, 다시 계산하면서 다음 시각에 다시 건다(`refresh_views`).
pub fn on_timer(main: HWND) {
    unsafe {
        let _ = KillTimer(Some(main), AGENDA_TIMER);
    }
    with(|a| {
        a.agenda.armed_for = None;
        a.agenda.wakes += 1;
    });
    crate::app::refresh();
}

#[cfg(test)]
mod tests {
    use super::*;
    use pcdeck_core::modes::{Preset, PresetKind, Trigger, TriggerKind};

    fn preset(id: i64, name: &str, param: &str) -> Preset {
        Preset {
            id,
            name: name.into(),
            kind: PresetKind::Custom,
            enabled: true,
            triggers: vec![Trigger { kind: TriggerKind::Schedule, param: Some(param.into()) }],
            auto_apply: false,
            countdown_sec: 10,
            power_plan_guid: None,
            keep_awake: false,
            pause_cloud: false,
            created_at_ms: 0,
            updated_at_ms: 0,
            items: Vec::new(),
        }
    }

    /// 시계가 프로세스 하나에 하나라 두 시험을 한 함수에서 차례로 돈다(병렬 시험끼리 시계를 바꾸지 않게).
    #[test]
    fn test_clock_and_today_view() {
        test_clock_parse_set_advance();
        today_view_and_chip_follow_clock();
    }

    fn test_clock_parse_set_advance() {
        let t = parse_local("2026-11-19 09:49:50").unwrap();
        assert_eq!((t.hour(), t.minute(), t.second()), (9, 49, 50));
        assert!(parse_local("2026-02-30 00:00:00").is_none());
        assert!(parse_local("nonsense").is_none());
        assert_eq!(parse_local("2026-11-19 10:00").unwrap().minute(), 0);
        assert_eq!(set_test_clock(Some(t)), t);
        assert!(test_clock_active() && advance_test_clock(20));
        assert_eq!(now_local().minute(), 50);
        set_test_clock(None);
        assert!(!test_clock_active() && !advance_test_clock(1));
    }

    fn today_view_and_chip_follow_clock() {
        // 2026-11-19 = 목요일(4)
        let presets = vec![preset(1, "수업", "days=4;at=10:00;before=10"), preset(2, "개발", "days=1;at=09:00;before=0")];
        set_test_clock(parse_local("2026-11-19 09:18:00"));
        let t = today(&presets, false, false);
        assert_eq!(t.view.rows.len(), 1, "월요일 예약은 오늘(목) 없음");
        assert_eq!(t.chip.as_deref(), Some("다음 일정 42분"));
        assert_eq!(t.view.rows[0].status_text.as_deref(), Some("42분 뒤"));
        set_test_clock(parse_local("2026-11-19 08:00:00"));
        assert_eq!(today(&presets, false, false).chip, None, "60분 밖이면 칩 없음");
        set_test_clock(None);
        assert!(today(&[], false, false).view.empty_hint.is_some());
    }

    /// R13 T-B1: 코어 `agenda::view` 가 한국어로 만든 상태·빈 문구·칩을 영어로 다시 만든다(줄·시각·제목·순서는 그대로).
    #[test]
    fn english_status_chip_and_empty_texts() {
        use crate::ui_text::with_lang;
        use pcdeck_core::i18n::Lang;
        let presets = vec![preset(1, "Class", "days=4;at=10:00;before=10")];
        let at = |h, m| LocalDateTime::ymd_hms(2026, 11, 19, h, m, 0).unwrap();
        let ev = agenda::CalendarEvent { title: "Standup".into(), start: at(8, 0), end: Some(at(8, 30)) };
        with_lang(Lang::En, || {
            let t = today_with(&presets, false, std::slice::from_ref(&ev), at(9, 18));
            let rows: Vec<(&str, Option<&str>)> = t.view.rows.iter().map(|r| (r.title.as_str(), r.status_text.as_deref())).collect();
            assert_eq!(rows, [("Standup", Some("Done")), ("Class", Some("in 42 min"))]);
            assert_eq!(t.chip.as_deref(), Some("Next event 42 min"));
            assert_eq!(today_with(&presets, false, &[], at(10, 0)).view.rows[0].status_text.as_deref(), Some("Now"));
            let empty = today_with(&[], false, &[], at(9, 18));
            assert_eq!((empty.view.empty_text, empty.view.empty_hint), (Some("No events today"), Some("Schedule a work mode and it will show up here")));
            assert_eq!(more_text(3), "+3 more");
            assert_eq!(all_day_text(), "All day");
            assert_eq!(RowSource::Google.label(), "Google");
            assert_eq!(open_google_calendar(), "Open Calendar");
        });
        with_lang(Lang::Ko, || {
            let t = today_with(&presets, false, std::slice::from_ref(&ev), at(9, 18));
            assert_eq!(t.view.rows[1].status_text.as_deref(), Some("42분 뒤"));
        });
    }

    /// R7 S4: 구글 일정이 pcdeck 예약과 시각순으로 섞이고, 종일은 맨 위 "종일"·출처 이름표, 발표 모드면 구글 제목만 가림.
    #[test]
    fn calendar_rows_merge_with_source_and_all_day() {
        let presets = vec![preset(1, "수업", "days=4;at=10:00;before=10")];
        let at = |h, m| LocalDateTime::ymd_hms(2026, 11, 19, h, m, 0).unwrap();
        let ev = |t: &str, s, e| agenda::CalendarEvent { title: t.into(), start: s, end: e };
        let events = vec![
            ev("시험 종일 일정", at(0, 0), LocalDateTime::ymd_hms(2026, 11, 20, 0, 0, 0)),
            ev("시험 회의", at(9, 30), Some(at(10, 0))),
        ];
        let t = today_with(&presets, false, &events, at(9, 0));
        let rows: Vec<(&str, &str)> = t.view.rows.iter().map(|r| (r.time_text.as_str(), r.title.as_str())).collect();
        assert_eq!(rows, [("00:00", "시험 종일 일정"), ("09:30", "시험 회의"), ("10:00", "수업")]);
        assert_eq!(
            t.meta,
            [
                RowMeta { source: RowSource::Google, all_day: true },
                RowMeta { source: RowSource::Google, all_day: false },
                RowMeta { source: RowSource::Pcdeck, all_day: false }
            ]
        );
        let m = today_with(&presets, true, &events, at(9, 0));
        let titles: Vec<&str> = m.view.rows.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(titles, ["●●●", "●●●", "수업"], "발표 모드: 구글 제목만 가림");
        assert_eq!(m.chip.as_deref(), Some("다음 일정 30분"), "칩에는 제목이 없다");
    }
}
