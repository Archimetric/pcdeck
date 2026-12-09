//! 오늘 일정 (F-15, SPEC-R7 S3 §3.4) — 덱 "오늘 일정" 타일과 막대 "다음 일정 N분" 칩의 **논리**(그리기는 앱).
//!
//! | 함수 | 내용 |
//! |---|---|
//! | [`today`] | 오늘 요일의 모드 예약(제목 = 모드 이름, 시각 = `at`) + 캘린더 일정(S4, 지금은 빈 목록)을 시각 순으로 |
//! | [`view`] | 타일 줄(최대 4줄 + "외 N개"), 지난 일정 "끝", 다음 일정 하나만 "▶ N분 뒤", 빈 타일 문구, 발표 모드 가림 |
//! | [`next_within`] | 막대 칩 — 다음 일정이 N분 안일 때만 |
//! | [`next_refresh`] | 다음에 다시 그릴 시각(분이 바뀔 때만 — 1초 타이머 금지) |
//!
//! **한 줄로 합치기**(해석 — 보고 대상): 캘린더 일정과 모드 예약이 **같은 분**에 시작하면 한 줄로 합친다 — 제목은 캘린더 일정,
//! 오른쪽 모드 이름(§3.4 "예약이 걸린 모드는 오른쪽에 모드 이름"). 캘린더 일정이 없는 예약은 제목이 모드 이름이고
//! 오른쪽 모드 이름은 비운다(같은 글자를 두 번 쓰지 않는다).
//!
//! **발표 모드**: 캘린더 일정 제목(밖에서 온 글자)만 [`MASK`] 로 가린다. 모드 이름은 사용자가 pcdeck 안에서 지은 이름이라
//! 그대로 둔다(§3.4).
//!
//! 이 모듈은 메모리 값만 다룬다 — DB·`event_log`·로그에 일정 제목을 쓰지 않는다. `Debug` 에도 제목 대신 글자 수만 나온다.

use crate::modes::schedule::{self, LocalDateTime};
use crate::modes::types::{Preset, PresetKind, TriggerKind};
use std::fmt;

/// 발표 모드 가림 문자(03 F-01.15 "●●●").
pub const MASK: &str = "●●●";
/// 타일 최대 줄 수(§3.4).
pub const MAX_ROWS: usize = 4;
/// 막대 칩을 보이는 범위(분, §3.4 "60분 안일 때만").
pub const CHIP_WITHIN_MIN: u32 = 60;

/// 문구(03 F-15.1 `[R7 S3]` 원문) — 원본은 문구 표 `native_common.rs` 의 `native.agenda.*`(지금 언어로 푼다).
pub mod text {
    use crate::i18n::{tr_static, tr_with};

    pub const NEXT_MARK: &str = "▶";

    /// "오늘 일정이 없습니다"
    pub fn empty() -> &'static str {
        tr_static("native.agenda.empty")
    }

    /// 예약이 하나도 없을 때의 안내
    pub fn empty_hint() -> &'static str {
        tr_static("native.agenda.empty_hint")
    }

    /// 지난 일정 "끝"
    pub fn past() -> &'static str {
        tr_static("native.agenda.past")
    }

    /// "지금"
    pub fn now() -> &'static str {
        tr_static("native.agenda.now")
    }

    /// "외 N개"
    pub fn more(n: usize) -> String {
        tr_with("native.agenda.more", &[("n", &n.to_string())])
    }

    /// "N분 뒤" (0 이면 "지금")
    pub fn in_minutes(n: u32) -> String {
        if n == 0 { now().to_owned() } else { tr_with("native.agenda.in_minutes", &[("n", &n.to_string())]) }
    }

    /// 막대 칩 "다음 일정 N분"
    pub fn chip(n: u32) -> String {
        tr_with("native.agenda.chip", &[("n", &n.to_string())])
    }
}

/// 캘린더 일정 한 개(S4 가 채운다 — 제목은 밖에서 온 글자라 S4 가 정규화해 넣는다).
#[derive(Clone, PartialEq, Eq)]
pub struct CalendarEvent {
    pub title: String,
    pub start: LocalDateTime,
    /// 끝 시각(없으면 시작 분이 끝나면 지난 일정)
    pub end: Option<LocalDateTime>,
}

impl fmt::Debug for CalendarEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CalendarEvent")
            .field("title_chars", &self.title.chars().count())
            .field("start", &self.start)
            .field("end", &self.end)
            .finish()
    }
}

/// 일정 출처.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgendaSource {
    /// pcdeck 모드 예약(제목 = 모드 이름)
    Mode { preset_id: i64 },
    /// 캘린더(S4). 같은 분에 모드 예약이 있으면 `preset_id` 가 그 모드
    Calendar { preset_id: Option<i64> },
}

/// 오늘 일정 한 줄의 값(시각 순).
#[derive(Clone, PartialEq, Eq)]
pub struct AgendaItem {
    pub start: LocalDateTime,
    pub end: Option<LocalDateTime>,
    /// 모드 예약이면 모드 이름, 캘린더면 일정 제목
    pub title: String,
    /// 오른쪽에 보일 모드 이름 — 캘린더 일정과 같은 분의 예약이 있을 때만
    pub mode_name: Option<String>,
    pub source: AgendaSource,
}

impl AgendaItem {
    /// 제목이 밖에서 온 글자인가(발표 모드에서 가릴 대상).
    pub fn external(&self) -> bool {
        matches!(self.source, AgendaSource::Calendar { .. })
    }

    /// 지난 일정인가: 끝 시각이 있으면 그때, 없으면 시작 분이 끝났을 때.
    pub fn is_past(&self, now: LocalDateTime) -> bool {
        match self.end {
            Some(e) if e > self.start => now >= e,
            _ => now.local_seconds() >= self.start.local_seconds() + 60,
        }
    }
}

impl fmt::Debug for AgendaItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut d = f.debug_struct("AgendaItem");
        d.field("start", &self.start).field("end", &self.end).field("source", &self.source);
        if self.external() {
            d.field("title_chars", &self.title.chars().count());
        } else {
            d.field("title", &self.title);
        }
        d.field("mode_name", &self.mode_name).finish()
    }
}

/// 오늘(= `now` 의 날짜) 일정: 켜진 모드(일괄 최적화 제외)의 오늘 요일 예약 + 오늘 시작하는 캘린더 일정, 시각 순.
/// 같은 모드에 같은 `at` 예약이 여럿이면(미리 알림 분만 다름) 한 줄. 캘린더 일정과 같은 분의 예약은 그 일정 줄에 합친다.
pub fn today(now: LocalDateTime, presets: &[Preset], calendar: &[CalendarEvent]) -> Vec<AgendaItem> {
    let date = now.date();
    let wd = date.weekday_iso();
    // (분, 모드 번호, 모드 이름)
    let mut mode_rows: Vec<(u16, i64, &str)> = Vec::new();
    for p in presets.iter().filter(|p| p.enabled && p.kind != PresetKind::Optimize) {
        for t in p.triggers.iter().filter(|t| t.kind == TriggerKind::Schedule) {
            let Some(Ok(s)) = t.param.as_deref().map(schedule::parse) else { continue };
            if s.has_day(wd) && !mode_rows.iter().any(|(m, id, _)| *m == s.at_min() && *id == p.id) {
                mode_rows.push((s.at_min(), p.id, p.name.as_str()));
            }
        }
    }
    mode_rows.sort();

    let mut items: Vec<AgendaItem> = Vec::new();
    let mut merged: Vec<bool> = vec![false; mode_rows.len()];
    for ev in calendar.iter().filter(|e| e.start.date() == date) {
        let minute = ev.start.minute_of_day();
        let hit = mode_rows.iter().position(|(m, _, _)| *m == minute);
        if let Some(i) = hit {
            merged[i] = true;
        }
        items.push(AgendaItem {
            start: ev.start,
            end: ev.end,
            title: ev.title.clone(),
            mode_name: hit.map(|i| mode_rows[i].2.to_owned()),
            source: AgendaSource::Calendar { preset_id: hit.map(|i| mode_rows[i].1) },
        });
    }
    for (i, (minute, id, name)) in mode_rows.iter().enumerate() {
        if merged[i] {
            continue;
        }
        let Some(start) = LocalDateTime::at_minute(date, *minute) else { continue };
        items.push(AgendaItem {
            start,
            end: None,
            title: (*name).to_owned(),
            mode_name: None,
            source: AgendaSource::Mode { preset_id: *id },
        });
    }
    // 시각 순, 같은 시각이면 캘린더 먼저, 그다음 제목
    items.sort_by(|a, b| {
        (a.start, !a.external(), &a.title).cmp(&(b.start, !b.external(), &b.title))
    });
    items
}

/// 다음 일정의 위치: 아직 지나지 않았고 시작이 지금 분 이후(같은 분 포함)인 첫 줄.
pub fn next_index(items: &[AgendaItem], now: LocalDateTime) -> Option<usize> {
    let floor = now.floor_minute();
    items.iter().position(|i| !i.is_past(now) && i.start >= floor)
}

/// 시작까지 남은 분(올림, 0 이상).
pub fn minutes_until(start: LocalDateTime, now: LocalDateTime) -> u32 {
    let secs = start.local_seconds() - now.local_seconds();
    if secs <= 0 { 0 } else { u32::try_from((secs + 59) / 60).unwrap_or(u32::MAX) }
}

/// 막대 칩: 다음 일정이 `within_min` 분 안이면 (위치, 남은 분).
pub fn next_within(items: &[AgendaItem], now: LocalDateTime, within_min: u32) -> Option<(usize, u32)> {
    let i = next_index(items, now)?;
    let m = minutes_until(items[i].start, now);
    (m <= within_min).then_some((i, m))
}

/// 타일 한 줄의 표시값.
#[derive(Clone, PartialEq, Eq)]
pub struct AgendaRow {
    /// "HH:MM"
    pub time_text: String,
    /// 표시 제목(발표 모드면 캘린더 제목은 [`MASK`])
    pub title: String,
    pub mode_name: Option<String>,
    /// 흐리게 + "끝"
    pub past: bool,
    /// 강조(▶ + "N분 뒤") — 한 줄만
    pub next: bool,
    /// 오른쪽 상태 글자: 지난 일정 "끝", 다음 일정 "N분 뒤"/"지금", 그 밖 없음
    pub status_text: Option<String>,
}

impl fmt::Debug for AgendaRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgendaRow")
            .field("time_text", &self.time_text)
            .field("title_chars", &self.title.chars().count())
            .field("mode_name", &self.mode_name)
            .field("past", &self.past)
            .field("next", &self.next)
            .field("status_text", &self.status_text)
            .finish()
    }
}

/// 타일 전체의 표시값.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgendaView {
    pub rows: Vec<AgendaRow>,
    /// 줄에 못 넣은 일정 수 — 0 보다 크면 "외 N개"([`text::more`])
    pub more: usize,
    /// 일정이 없을 때 "오늘 일정이 없습니다"
    pub empty_text: Option<&'static str>,
    /// 일정이 없고 **예약이 하나도 없을 때만** 안내 문구
    pub empty_hint: Option<&'static str>,
}

/// 타일 표시값. `any_schedule` = 켜진 모드 중 예약이 하나라도 있는가(오늘이 아니어도). `presentation` = 발표 모드.
/// 줄이 넘치면 다음 일정이 보이도록 오래된 지난 일정부터 뺀다(그다음 뒤쪽을 자른다) — 뺀 수가 "외 N개".
pub fn view(items: &[AgendaItem], now: LocalDateTime, presentation: bool, any_schedule: bool) -> AgendaView {
    if items.is_empty() {
        return AgendaView {
            rows: Vec::new(),
            more: 0,
            empty_text: Some(text::empty()),
            empty_hint: (!any_schedule).then(text::empty_hint),
        };
    }
    let next = next_index(items, now);
    let start = next.unwrap_or(items.len()).min(items.len().saturating_sub(MAX_ROWS));
    let end = (start + MAX_ROWS).min(items.len());
    let rows = items[start..end]
        .iter()
        .enumerate()
        .map(|(k, it)| {
            let past = it.is_past(now);
            let is_next = next == Some(start + k);
            let status_text = if past {
                Some(text::past().to_owned())
            } else if is_next {
                Some(text::in_minutes(minutes_until(it.start, now)))
            } else {
                None
            };
            AgendaRow {
                time_text: schedule::hhmm(it.start.minute_of_day()),
                title: if presentation && it.external() { MASK.to_owned() } else { it.title.clone() },
                mode_name: it.mode_name.clone(),
                past,
                next: is_next,
                status_text,
            }
        })
        .collect();
    AgendaView { rows, more: items.len() - (end - start), empty_text: None, empty_hint: None }
}

/// 켜진 모드(일괄 최적화 제외) 중 예약이 하나라도 있는가 — [`view`] 의 `any_schedule`.
pub fn any_schedule(presets: &[Preset]) -> bool {
    presets.iter().any(|p| {
        p.enabled
            && p.kind != PresetKind::Optimize
            && p.triggers.iter().any(|t| t.kind == TriggerKind::Schedule && t.param.as_deref().is_some_and(|x| schedule::parse(x).is_ok()))
    })
}

/// 다음에 다시 그릴 시각: 아직 안 지난 일정이 있으면 다음 분 0초("N분 뒤"·"끝" 이 분마다 바뀐다), 없으면 다음 날 0시(날짜가
/// 바뀌면 오늘 목록이 바뀐다). 앱은 이 시각까지 남은 초로 한 번짜리 타이머를 건다(1초 타이머 금지 — §3.4).
pub fn next_refresh(items: &[AgendaItem], now: LocalDateTime) -> LocalDateTime {
    let midnight = now
        .date()
        .add_days(1)
        .and_then(|d| LocalDateTime::at_minute(d, 0))
        .unwrap_or(now);
    if items.iter().any(|i| !i.is_past(now)) {
        LocalDateTime::from_local_seconds(now.floor_minute().local_seconds() + 60).unwrap_or(midnight).min(midnight)
    } else {
        midnight
    }
}

/// `to` 까지 남은 초(지났으면 0).
pub fn seconds_until(to: LocalDateTime, now: LocalDateTime) -> u64 {
    u64::try_from(to.local_seconds() - now.local_seconds()).unwrap_or(0)
}
