//! iCal 해석 (SPEC-R7 S4 §4.6) — RFC 5545 의 부분집합을 직접 구현한다(외부 크레이트 0). 입력은 신뢰하지 않는다:
//! 크기·개수 상한, 패닉 없음(인덱스는 `get`, 정수는 checked), 잘못된 줄은 그 일정만 건너뜀, 시간 상한(단계 예산).
//!
//! ## 두 단계
//! 1. [`parse`] — 바이트 → [`Parsed`](압축 모델: 일정마다 제목·시작·끝·반복 규칙·빼는 회차). 원문은 버린다. 자정에 "오늘" 이 바뀌면
//!    다시 받지 않고 이 모델로 [`today`] 를 다시 부른다(받은 일정은 메모리에만 — SPEC §4.4).
//! 2. [`today`] — 이 PC 현지 날짜 하나와 시간대 변환기([`ZoneOps`])로 그날과 **겹치는** 회차를 시작 시각 순 최대 50개.
//!
//! ## RFC 5545 대조 (rfc-editor.org/rfc/rfc5545, 2026-11-19 — 결과 노트 evidence)
//! - §3.1 줄 접기: "a long line can be split … by inserting a CRLF immediately followed by a single linear white-space character
//!   (i.e., SPACE or HTAB)" → 풀 때 CRLF + 공백·탭 한 글자를 지운다. LF 만 쓴 파일도 받는다(너그러움 — 보고 대상). 풀린 줄 상한
//!   64 KiB(SPEC) — 넘는 줄이 든 일정은 건너뛴다.
//! - §3.1 내용 줄 `name *(";" param) ":" value`, 매개변수 값은 `"…"` 로 감쌀 수 있고 그 안의 `:`·`;`·`,` 는 구분자가 아니다.
//! - §3.3.4 DATE `YYYYMMDD`, §3.3.5 DATE-TIME 세 형식: ① 떠 있는 시각(이 PC 현지) ② `Z` = UTC ③ `TZID=` 붙은 현지 시각.
//!   `Z` 가 붙으면 TZID 는 무시. 초 60(윤초)은 59 로.
//! - §3.3.6 DURATION `[+]P(nW | nD[T…] | T(nH)(nM)(nS))` — 일·주는 명목(벽시계 날짜), 시·분·초는 정확한 시간. 음수는 받지 않는다.
//! - §3.3.10 RECUR: FREQ 필수, `UNTIL` 과 `COUNT` 는 함께 오면 안 됨(MUST NOT) → 지원 밖으로 셈. INTERVAL 기본 1. "The COUNT rule part
//!   defines the number of occurrences … The DTSTART property value always counts as the first occurrence." UNTIL 은 포함 경계.
//!   BYDAY 서수(`2TU`·`-1FR`)는 MONTHLY 와 BYMONTH 가 있는 YEARLY 에서만(그 밖은 "MUST NOT"/지원 밖). BYMONTHDAY 는 WEEKLY 에
//!   쓰면 안 됨(MUST NOT). 날짜가 없는 조합(2월 30일 등)은 "ignored and not counted". WKST 기본 MO — WEEKLY 의 주 경계.
//! - §3.8.5.1 EXDATE: 회차를 뺀다(DTSTART 도 뺄 수 있음), 여러 줄·쉼표 목록. 뺀 회차도 COUNT 에는 센다(규칙이 만든 집합에서 빼므로).
//! - §3.8.4.4 RECURRENCE-ID: 같은 UID 의 그 회차를 대신한다 → 원래 회차를 빼고 바뀐 일정을 단독 일정으로 더한다
//!   (`STATUS:CANCELLED` 면 빼기만). `RANGE=THISANDFUTURE` 는 지원 밖 — 그 회차 하나만 대신한다(보고 대상).
//! - §3.8.1.11 STATUS `CANCELLED` 는 뺀다. TRANSP 는 무시.
//! - §3.3.11 TEXT 이스케이프 `\\` `\;` `\,` `\n`/`\N`.
//! - DTEND 가 없을 때: DATE 시작이면 하루, DATE-TIME 시작이면 길이 0(§3.6.1).
//!
//! ## 지원 밖 → DTSTART 당일에만 + 셈
//! `BYSETPOS`·`BYWEEKNO`·`BYYEARDAY`·`BYHOUR`·`BYMINUTE`·`BYSECOND`·`FREQ=HOURLY/MINUTELY/SECONDLY`·`RSCALE`·`SKIP`·모르는 부분·같은
//! 부분 두 번·잘못된 값·위 MUST NOT 조합 → 그 일정은 DTSTART 회차 하나로만 보이고 [`Parsed::unsupported_recurrence`] 에 센다.
//!
//! ## 상한 (SPEC + 보강)
//! `VEVENT` 20,000(넘으면 뒤는 버리고 `truncated`), 일정 하나당 회차 10,000 또는 오늘 끝 지나면 멈춤, 중첩 깊이 16,
//! **한 번의 [`today`] 계산 전체 단계 예산 2,000,000**(보강 — 20,000 개 일정이 모두 1601 년부터의 매일 반복이어도 시간이 묶이게).
//! 상한 때문에 오늘에 닿기 전에 멈춘 일정은 조용히 빼지 않고 [`TodayResult::unparsed`] 로 센다.
//!
//! ## 메모리 상한 (보안 검토 S4-01·02·03 반영)
//! - **흘려 읽기**: 본문 전체의 UTF-8 사본·줄 벡터를 만들지 않는다 — 논리 줄 하나씩([`LineReader`]), 물리 줄 400,000 개까지
//!   (넘으면 `truncated`). 잘못된 UTF-8 은 그 줄 하나만 대체 문자로 커진다(64 KiB 줄 상한 안).
//! - **상주 모델 예산 16 MiB**([`MAX_MODEL_BYTES`]): 일정을 다 읽을 때마다 크기를 더하고 넘으면 그 뒤를 버리고 `truncated`
//!   ("일정이 많아 일부만 읽었습니다"). 제목은 읽는 즉시 정규화(≤120자), UID 는 64비트 해시만, 반복 규칙은 읽는 즉시 해석해 든다.
//! - **시간대 이름 표**: 일정·빼는 회차는 시간대 **색인**(u8)만 든다 — 이름은 파일당 최대 64개, 모양 검사(ASCII 인쇄 문자, 따옴표·
//!   역슬래시 없음). 표가 차면 그 값은 잘못된 값(그 일정 건너뜀). 빼는 회차는 파일 전체 50,000 개까지(넘으면 `truncated`).
//! - **오늘 계산의 모으기 상한**: 줄은 시작 순으로 앞선 50개만 든다(넘는 것은 `more` 로만 센다), 일정 하나가 내는 줄은 4개까지
//!   (그 뒤 겹치는 회차는 `more`). 회차 하나를 놓을 때마다 단계 예산을 쓴다. 빼는 회차 정규화는 창 안 후보가 처음 나올 때만 하고
//!   값 수만큼 예산을 쓴다(S4-04).

use super::tz::Zones;
use crate::modes::schedule::{LocalDate, LocalDateTime};
use std::collections::{BinaryHeap, HashMap};
use std::fmt;

pub const MAX_LINE: usize = 64 * 1024;
pub const MAX_EVENTS: usize = 20_000;
pub const MAX_INSTANCES: u32 = 10_000;
pub const MAX_STEPS: u64 = 2_000_000;
pub const MAX_ITEMS: usize = 50;
pub const MAX_DEPTH: usize = 16;
/// 물리 줄 상한(S4-02).
pub const MAX_PHYSICAL_LINES: usize = 400_000;
/// 상주 모델 크기 예산(S4-03) — 넘으면 그 뒤 일정을 버리고 `truncated`.
pub const MAX_MODEL_BYTES: usize = 16 * 1024 * 1024;
/// 파일 전체 빼는 회차 상한(S4-03).
pub const MAX_TOTAL_EXCLUSIONS: usize = 50_000;
/// 파일당 시간대 이름 수 상한(S4-03).
pub const MAX_ZONES: usize = 64;
/// 일정 하나가 오늘 내는 줄 상한(S4-01).
pub const MAX_LINES_PER_EVENT: usize = 4;
/// 일정 하나의 빼는 회차(EXDATE + RECURRENCE-ID) 상한 — 넘는 값은 버린다.
pub const MAX_EXCLUSIONS: usize = 2_000;
/// 화면용 정규화 전 SUMMARY 바이트 상한(정규화가 120자로 자르지만 메모리를 먼저 묶는다).
const MAX_SUMMARY_BYTES: usize = 4096;
const MAX_UID_BYTES: usize = 1024;
/// 제목이 비었을 때의 문구 키(03 `[R7 S4]` — 문구 표 `resp_calendar.rs`).
pub const UNTITLED_KEY: &str = "calendar.untitled";

/// 제목이 비었을 때 넣는 글자 — 읽을 때의 지금 언어.
pub fn untitled() -> &'static str {
    crate::i18n::tr_static(UNTITLED_KEY)
}

/// 시간대 변환(운영 = ICU [`Zones`], ICU 가 없으면 [`NoZones`]).
pub trait ZoneOps {
    fn wall_to_utc(&mut self, tz: &str, wall: LocalDateTime) -> Option<i64>;
    fn utc_to_wall(&mut self, tz: &str, ms: i64) -> Option<LocalDateTime>;
    fn utc_to_local(&mut self, ms: i64) -> Option<LocalDateTime>;
    fn local_to_utc(&mut self, wall: LocalDateTime) -> Option<i64>;
}

impl ZoneOps for Zones {
    fn wall_to_utc(&mut self, tz: &str, wall: LocalDateTime) -> Option<i64> {
        Zones::wall_to_utc(self, tz, wall)
    }
    fn utc_to_wall(&mut self, tz: &str, ms: i64) -> Option<LocalDateTime> {
        Zones::utc_to_wall(self, tz, ms)
    }
    fn utc_to_local(&mut self, ms: i64) -> Option<LocalDateTime> {
        Zones::utc_to_local(self, ms)
    }
    fn local_to_utc(&mut self, wall: LocalDateTime) -> Option<i64> {
        Zones::local_to_utc(self, wall)
    }
}

/// ICU 를 쓸 수 없을 때 — UTC·TZID 일정은 모두 "해석하지 못함".
#[derive(Clone, Copy, Debug, Default)]
pub struct NoZones;

impl ZoneOps for NoZones {
    fn wall_to_utc(&mut self, _: &str, _: LocalDateTime) -> Option<i64> {
        None
    }
    fn utc_to_wall(&mut self, _: &str, _: i64) -> Option<LocalDateTime> {
        None
    }
    fn utc_to_local(&mut self, _: i64) -> Option<LocalDateTime> {
        None
    }
    fn local_to_utc(&mut self, _: LocalDateTime) -> Option<i64> {
        None
    }
}

// ---------------- 값 ----------------

/// 시각 세 형식 + 날짜(§3.3.4·§3.3.5).
#[derive(Clone, Debug, PartialEq, Eq)]
enum When {
    /// 종일 — 그 날짜의 0시(벽시계)
    Date(LocalDateTime),
    Floating(LocalDateTime),
    Utc(LocalDateTime),
    /// (시간대 이름 표의 색인, 그 시간대의 벽시계)
    Zoned(u8, LocalDateTime),
}

impl When {
    fn wall(&self) -> LocalDateTime {
        match self {
            When::Date(w) | When::Floating(w) | When::Utc(w) | When::Zoned(_, w) => *w,
        }
    }
    fn date(&self) -> LocalDate {
        self.wall().date()
    }
}

/// 명목 날 수 + 정확한 초(§3.3.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Dur {
    days: i64,
    secs: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum EndSpec {
    None,
    End(When),
    Dur(Dur),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RRule {
    freq: Freq,
    interval: u32,
    count: Option<u32>,
    until: Option<When>,
    /// (서수 — 0 은 없음, ISO 요일 1~7)
    by_day: Vec<(i8, u8)>,
    by_month_day: Vec<i8>,
    by_month: Vec<u8>,
    wkst: u8,
}

/// 해석한 일정 하나(메모리 모델). `Debug` 에 제목이 없다.
#[derive(Clone)]
struct Event {
    title: String,
    start: When,
    end: EndSpec,
    rule: Option<RRule>,
    excl: Vec<When>,
}

impl fmt::Debug for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Event")
            .field("title_chars", &self.title.chars().count())
            .field("start", &self.start)
            .field("end", &self.end)
            .field("rule", &self.rule)
            .field("excl", &self.excl.len())
            .finish()
    }
}

/// [`parse`] 결과.
#[derive(Clone, Debug, Default)]
pub struct Parsed {
    events: Vec<Event>,
    zones: ZoneTable,
    model_bytes: usize,
    /// `VEVENT` 가 20,000 을 넘어 뒤를 버렸다("일정이 많아 일부만 읽었습니다").
    pub truncated: bool,
    /// 지원하지 않는 반복 규칙이라 DTSTART 당일에만 보이는 일정 수("해석하지 못한 반복 일정 N개").
    pub unsupported_recurrence: u32,
    /// 잘못된 줄·값이라 건너뛴 일정 수.
    pub skipped: u32,
    /// `VCALENDAR`·`VEVENT` 가 하나도 없다(iCal 이 아님).
    pub not_calendar: bool,
}

impl Parsed {
    /// 메모리에 든 일정 수(RECURRENCE-ID 로 바뀐 회차 포함).
    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    /// 상주 모델의 대략 크기(바이트 — 일정·제목·빼는 회차·규칙·시간대 이름 표). [`MAX_MODEL_BYTES`] 를 넘지 않는다.
    pub fn model_bytes(&self) -> usize {
        self.model_bytes
    }

    /// 시간대 이름 수(≤ [`MAX_ZONES`]).
    pub fn zone_count(&self) -> usize {
        self.zones.names.len()
    }

    /// `day` 보다 이틀 넘게 앞서 끝난 일정(반복 없음·UNTIL 지남)을 버린다 — 날짜는 앞으로만 가므로 다시 필요 없다(메모리 절약).
    pub fn prune_before(&mut self, day: LocalDate) {
        let Some(cut) = day.add_days(-3) else { return };
        self.events.retain(|e| match &e.rule {
            None => {
                let span = span_days(&e.start, &e.end);
                e.start.date().add_days(span).is_none_or(|end| end >= cut)
            }
            Some(r) => r.until.as_ref().is_none_or(|u| u.date() >= cut),
        });
        self.model_bytes = model_size(&self.events, &self.zones);
    }
}

// ---------------- 화면 결과 ----------------

/// 오늘 일정 한 줄(SPEC §4.6 결과 구조). 시각은 이 PC 현지, 오늘 0시부터의 분(겹치는 부분만 — 0~1440).
#[derive(Clone, PartialEq, Eq)]
pub struct CalendarItem {
    pub start_local_min: u16,
    pub end_local_min: u16,
    pub all_day: bool,
    /// 정규화한 제목(≤120자) — 메모리 전용
    pub title: String,
}

impl fmt::Debug for CalendarItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CalendarItem")
            .field("start_local_min", &self.start_local_min)
            .field("end_local_min", &self.end_local_min)
            .field("all_day", &self.all_day)
            .field("title_chars", &self.title.chars().count())
            .finish()
    }
}

/// [`today`] 결과.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TodayResult {
    /// 종일 먼저, 그다음 시작 시각 순, 최대 50개
    pub items: Vec<CalendarItem>,
    /// 50개를 넘어 뺀 수
    pub more: usize,
    /// 시간대를 모르거나 변환·상한 때문에 오늘을 판정하지 못한 일정 수(파일 해석 단계에서 건너뛴 수 포함)
    pub unparsed: u32,
    /// 계산 중 한때 들고 있던 줄 수의 최대(진단·시험 — 늘 `MAX_ITEMS + 1` 이하, S4-01)
    pub peak_collected: usize,
}

// ---------------- 날짜 도우미 ----------------

fn at(d: LocalDate, minute: u16) -> Option<LocalDateTime> {
    LocalDateTime::at_minute(d, minute.min(1439))
}

fn add_secs(w: LocalDateTime, secs: i64) -> Option<LocalDateTime> {
    LocalDateTime::from_local_seconds(w.local_seconds().checked_add(secs)?)
}

fn add_days_wall(w: LocalDateTime, days: i64) -> Option<LocalDateTime> {
    LocalDateTime::new(w.date().add_days(days)?, w.hour(), w.minute(), w.second())
}

/// 벽시계를 UTC 로 읽은 밀리초(UTC 형식 일정용 — 순수 산술).
fn utc_ms(w: LocalDateTime) -> Option<i64> {
    w.local_seconds().checked_mul(1000)
}

fn days_in_month(y: i32, m: u8) -> u8 {
    (28..=31u8).rev().find(|d| LocalDate::new(y, m, *d).is_some()).unwrap_or(0)
}

/// DURATION 의 날 수(명목 날 + 초를 올림한 날).
fn dur_days(d: Dur) -> i64 {
    d.days.saturating_add(d.secs.saturating_add(86_399) / 86_400).max(0)
}

/// 회차 하나가 걸칠 수 있는 날 수(벽시계 날짜 기준, 넉넉히) — 창 밖 판정·모델 정리·과거 회차를 어디서부터 볼지에 쓴다.
/// DTEND 면 끝 날짜 − 시작 날짜 + 1(시간대 차이 여유), DURATION 이면 그 날 수, 없으면 1.
fn span_days(start: &When, end: &EndSpec) -> i64 {
    match end {
        EndSpec::Dur(d) => dur_days(*d),
        EndSpec::End(e) => e.date().day_number().saturating_sub(start.date().day_number()).max(0).saturating_add(1),
        EndSpec::None => 1,
    }
}

/// 반복 일정에서 오늘보다 앞서 시작한 회차를 거슬러 볼 최대 날 수 — 이보다 긴 회차(한 해 넘게 걸치는 반복 일정)는 시작 뒤 366일
/// 안에서만 보인다(시간 상한 — 보고 대상).
const MAX_SPAN_LOOKBACK: i64 = 366;

// ---------------- 줄 읽기 ----------------

struct Line<'a> {
    name: String,
    params: Vec<(String, String)>,
    value: &'a str,
}

/// 본문을 논리 줄 하나씩 흘려 낸다(접기 풀기 — 본문 전체 사본·줄 벡터를 만들지 않는다, S4-02). `Err(())` = 64 KiB 를 넘은 줄.
/// 물리 줄은 [`MAX_PHYSICAL_LINES`] 개까지만 보고 넘으면 [`LineReader::capped`]. 줄마다 따로 UTF-8 로 읽는다(접힌 자리에서 갈린
/// 여러 바이트 글자도 이어 붙인 뒤에 읽으므로 깨지지 않는다).
struct LineReader<'a> {
    bytes: &'a [u8],
    pos: usize,
    physical: usize,
    peeked: Option<&'a [u8]>,
    capped: bool,
}

impl<'a> LineReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        LineReader { bytes, pos: 0, physical: 0, peeked: None, capped: false }
    }

    fn next_physical(&mut self) -> Option<&'a [u8]> {
        if self.pos >= self.bytes.len() {
            return None;
        }
        if self.physical >= MAX_PHYSICAL_LINES {
            self.capped = true;
            return None;
        }
        let rest = self.bytes.get(self.pos..)?;
        let (line, adv) = match rest.iter().position(|b| *b == b'\n') {
            Some(i) => (rest.get(..i)?, i + 1),
            None => (rest, rest.len()),
        };
        self.pos = self.pos.saturating_add(adv);
        self.physical += 1;
        Some(line.strip_suffix(b"\r").unwrap_or(line))
    }
}

fn is_continuation(l: &[u8]) -> bool {
    matches!(l.first(), Some(b' ') | Some(b'\t'))
}

impl Iterator for LineReader<'_> {
    type Item = Result<String, ()>;

    fn next(&mut self) -> Option<Self::Item> {
        // 앞 줄 없이 나온 이어 쓰기 줄은 버린다(앞 동작과 같음)
        let first = loop {
            let l = match self.peeked.take() {
                Some(l) => l,
                None => self.next_physical()?,
            };
            if !is_continuation(l) {
                break l;
            }
        };
        let mut over = first.len() > MAX_LINE;
        let mut buf: Vec<u8> = if over { Vec::new() } else { first.to_vec() };
        loop {
            match self.next_physical() {
                Some(l) if is_continuation(l) => {
                    let rest = l.get(1..).unwrap_or(&[]);
                    if over || buf.len().saturating_add(rest.len()) > MAX_LINE {
                        over = true;
                        buf.clear();
                    } else {
                        buf.extend_from_slice(rest);
                    }
                }
                Some(l) => {
                    self.peeked = Some(l);
                    break;
                }
                None => break,
            }
        }
        Some(if over { Err(()) } else { Ok(String::from_utf8_lossy(&buf).into_owned()) })
    }
}

/// `name *(";" param) ":" value` — 매개변수 값의 따옴표 안 구분자는 무시.
fn split_line(line: &str) -> Option<Line<'_>> {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'-') {
        i += 1;
    }
    if i == 0 {
        return None;
    }
    let name = line.get(..i)?.to_ascii_uppercase();
    let mut params = Vec::new();
    loop {
        match b.get(i) {
            Some(b':') => break,
            Some(b';') => {
                i += 1;
                let ps = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'-') {
                    i += 1;
                }
                let pname = line.get(ps..i)?.to_ascii_uppercase();
                if pname.is_empty() || b.get(i) != Some(&b'=') {
                    return None;
                }
                i += 1;
                let vs = i;
                let mut quoted = false;
                while let Some(&c) = b.get(i) {
                    if c == b'"' {
                        quoted = !quoted;
                    } else if !quoted && (c == b';' || c == b':') {
                        break;
                    }
                    i += 1;
                }
                if quoted {
                    return None;
                }
                let pval = line.get(vs..i)?.trim_matches('"').to_owned();
                if params.len() < 16 {
                    params.push((pname, pval));
                }
            }
            _ => return None,
        }
    }
    Some(Line { name, params, value: line.get(i + 1..)? })
}

fn param<'a>(l: &'a Line<'_>, name: &str) -> Option<&'a str> {
    l.params.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

// ---------------- 값 읽기 ----------------

fn digits(s: &str) -> Option<u32> {
    if s.is_empty() || s.len() > 9 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn parse_date(s: &str) -> Option<LocalDate> {
    if s.len() != 8 {
        return None;
    }
    let y = i32::try_from(digits(s.get(0..4)?)?).ok()?;
    if !(1601..=9999).contains(&y) {
        return None;
    }
    LocalDate::new(y, u8::try_from(digits(s.get(4..6)?)?).ok()?, u8::try_from(digits(s.get(6..8)?)?).ok()?)
}

/// `YYYYMMDDTHHMMSS` → (벽시계, Z 여부)
fn parse_date_time(s: &str) -> Option<(LocalDateTime, bool)> {
    let (body, z) = match s.strip_suffix('Z').or_else(|| s.strip_suffix('z')) {
        Some(b) => (b, true),
        None => (s, false),
    };
    if body.len() != 15 || !matches!(body.as_bytes().get(8), Some(b'T') | Some(b't')) {
        return None;
    }
    let d = parse_date(body.get(0..8)?)?;
    let h = u8::try_from(digits(body.get(9..11)?)?).ok()?;
    let mi = u8::try_from(digits(body.get(11..13)?)?).ok()?;
    let sec = u8::try_from(digits(body.get(13..15)?)?).ok()?;
    let sec = if sec == 60 { 59 } else { sec };
    Some((LocalDateTime::new(d, h, mi, sec)?, z))
}

/// 시간대 이름 표(S4-03) — 일정은 색인만 든다. `Debug` 에 이름이 없다(수만).
#[derive(Clone, Default)]
struct ZoneTable {
    names: Vec<String>,
}

impl fmt::Debug for ZoneTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ZoneTable({} names)", self.names.len())
    }
}

impl ZoneTable {
    /// 모양이 맞는 이름이면 색인(이미 있으면 그 색인). 표가 찼거나 모양이 틀리면 `None`.
    fn intern(&mut self, tz: &str) -> Option<u8> {
        if !super::tz::zone_shape_ok(tz) {
            return None;
        }
        if let Some(i) = self.names.iter().position(|n| n == tz) {
            return u8::try_from(i).ok();
        }
        if self.names.len() >= MAX_ZONES {
            return None;
        }
        self.names.push(tz.to_owned());
        u8::try_from(self.names.len() - 1).ok()
    }

    fn bytes(&self) -> usize {
        self.names.iter().map(|n| n.capacity() + std::mem::size_of::<String>()).sum()
    }
}

/// 시각 값 하나(쉼표 목록이면 호출자가 나눈다). `tz` = 이미 표에 넣은 TZID 색인.
fn parse_when(value: &str, value_param: Option<&str>, tz: Option<u8>) -> Option<When> {
    let v = value.trim();
    let is_date = value_param.is_some_and(|p| p.eq_ignore_ascii_case("DATE")) || v.len() == 8;
    if is_date {
        return parse_date(v).and_then(|d| LocalDateTime::new(d, 0, 0, 0)).map(When::Date);
    }
    let (w, z) = parse_date_time(v)?;
    Some(match (z, tz) {
        (true, _) => When::Utc(w),
        (false, Some(i)) => When::Zoned(i, w),
        (false, None) => When::Floating(w),
    })
}

/// TZID 매개변수 → 색인. 없으면 `Ok(None)`, 모양이 틀리거나 표가 찼으면 `Err(())`(그 값은 잘못된 값).
fn tz_param(l: &Line<'_>, zt: &mut ZoneTable) -> Result<Option<u8>, ()> {
    match param(l, "TZID") {
        None => Ok(None),
        Some(t) => zt.intern(t).map(Some).ok_or(()),
    }
}

fn when_of(l: &Line<'_>, zt: &mut ZoneTable) -> Option<When> {
    let tz = tz_param(l, zt).ok()?;
    parse_when(l.value, param(l, "VALUE"), tz)
}

/// `[+]P…` (음수·빈 값 거부)
fn parse_duration(s: &str) -> Option<Dur> {
    let s = s.trim();
    let s = s.strip_prefix('+').unwrap_or(s);
    let mut rest = s.strip_prefix('P').or_else(|| s.strip_prefix('p'))?;
    let mut dur = Dur::default();
    let mut in_time = false;
    let mut any = false;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('T').or_else(|| rest.strip_prefix('t')) {
            if in_time {
                return None;
            }
            in_time = true;
            rest = r;
            continue;
        }
        let n_len = rest.bytes().take_while(u8::is_ascii_digit).count();
        let n = i64::from(digits(rest.get(..n_len)?)?);
        let unit = rest.as_bytes().get(n_len)?.to_ascii_uppercase();
        rest = rest.get(n_len + 1..)?;
        any = true;
        match (in_time, unit) {
            (false, b'W') => dur.days = dur.days.checked_add(n.checked_mul(7)?)?,
            (false, b'D') => dur.days = dur.days.checked_add(n)?,
            (true, b'H') => dur.secs = dur.secs.checked_add(n.checked_mul(3600)?)?,
            (true, b'M') => dur.secs = dur.secs.checked_add(n.checked_mul(60)?)?,
            (true, b'S') => dur.secs = dur.secs.checked_add(n)?,
            _ => return None,
        }
    }
    // 한 해(366일) 넘는 길이는 받지 않는다 — 회차 판정이 끝없이 넓어지지 않게(보강)
    (any && dur.days <= 366 && dur.secs <= 366 * 86_400).then_some(dur)
}

fn weekday_code(s: &str) -> Option<u8> {
    Some(match s.to_ascii_uppercase().as_str() {
        "MO" => 1,
        "TU" => 2,
        "WE" => 3,
        "TH" => 4,
        "FR" => 5,
        "SA" => 6,
        "SU" => 7,
        _ => return None,
    })
}

fn signed(s: &str) -> Option<i32> {
    let (neg, body) = match s.as_bytes().first() {
        Some(b'-') => (true, s.get(1..)?),
        Some(b'+') => (false, s.get(1..)?),
        _ => (false, s),
    };
    let n = i32::try_from(digits(body)?).ok()?;
    Some(if neg { -n } else { n })
}

/// RRULE 값 → 지원하는 규칙. `None` = 지원 밖(또는 잘못된 값) — DTSTART 당일에만 + 셈.
fn parse_rrule(v: &str) -> Option<RRule> {
    let mut freq = None;
    let mut interval = None;
    let mut count = None;
    let mut until = None;
    let mut by_day = None;
    let mut by_month_day = None;
    let mut by_month = None;
    let mut wkst = None;
    for part in v.trim().split(';').filter(|p| !p.is_empty()) {
        let (k, val) = part.split_once('=')?;
        match k.to_ascii_uppercase().as_str() {
            "FREQ" if freq.is_none() => {
                freq = Some(match val.to_ascii_uppercase().as_str() {
                    "DAILY" => Freq::Daily,
                    "WEEKLY" => Freq::Weekly,
                    "MONTHLY" => Freq::Monthly,
                    "YEARLY" => Freq::Yearly,
                    _ => return None, // HOURLY 등 = 지원 밖
                })
            }
            "INTERVAL" if interval.is_none() => interval = Some(digits(val).filter(|n| (1..=10_000).contains(n))?),
            "COUNT" if count.is_none() => count = Some(digits(val).filter(|n| *n >= 1)?),
            "UNTIL" if until.is_none() => until = Some(parse_when(val, None, None)?),
            "BYDAY" if by_day.is_none() => {
                let mut list = Vec::new();
                for item in val.split(',') {
                    let item = item.trim();
                    let code_at = item.len().checked_sub(2)?;
                    let wd = weekday_code(item.get(code_at..)?)?;
                    let ord = match item.get(..code_at)? {
                        "" => 0,
                        o => {
                            let n = signed(o)?;
                            if n == 0 || n.abs() > 53 {
                                return None;
                            }
                            i8::try_from(n).ok()?
                        }
                    };
                    if !list.contains(&(ord, wd)) {
                        list.push((ord, wd));
                    }
                }
                by_day = Some(list);
            }
            "BYMONTHDAY" if by_month_day.is_none() => {
                let mut list = Vec::new();
                for item in val.split(',') {
                    let n = signed(item.trim())?;
                    if n == 0 || n.abs() > 31 {
                        return None;
                    }
                    list.push(i8::try_from(n).ok()?);
                }
                by_month_day = Some(list);
            }
            "BYMONTH" if by_month.is_none() => {
                let mut list = Vec::new();
                for item in val.split(',') {
                    let n = digits(item.trim()).filter(|n| (1..=12).contains(n))?;
                    list.push(u8::try_from(n).ok()?);
                }
                list.sort_unstable();
                list.dedup();
                by_month = Some(list);
            }
            "WKST" if wkst.is_none() => wkst = Some(weekday_code(val)?),
            _ => return None, // BYSETPOS·BYWEEKNO·BYYEARDAY·BYHOUR·BYMINUTE·BYSECOND·RSCALE·SKIP·모르는 부분·두 번 나온 부분
        }
    }
    let freq = freq?;
    if count.is_some() && until.is_some() {
        return None;
    }
    let rule = RRule {
        freq,
        interval: interval.unwrap_or(1),
        count,
        until,
        by_day: by_day.unwrap_or_default(),
        by_month_day: by_month_day.unwrap_or_default(),
        by_month: by_month.unwrap_or_default(),
        wkst: wkst.unwrap_or(1),
    };
    let ordinals = rule.by_day.iter().any(|(o, _)| *o != 0);
    let ok = match freq {
        Freq::Daily => !ordinals,
        Freq::Weekly => !ordinals && rule.by_month_day.is_empty(),
        Freq::Monthly => true,
        Freq::Yearly => rule.by_day.is_empty() || !rule.by_month.is_empty(),
    };
    ok.then_some(rule)
}

fn unescape_text(v: &str) -> String {
    let mut out = String::with_capacity(v.len().min(MAX_SUMMARY_BYTES));
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if out.len() >= MAX_SUMMARY_BYTES {
            break;
        }
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push(' '),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

// ---------------- 해석 ----------------

#[derive(Default)]
struct Raw {
    /// UID 의 64비트 해시(RECURRENCE-ID 짝 맞추기에만 — 원문은 들지 않는다)
    uid: Option<u64>,
    /// 읽는 즉시 정규화한 제목(≤120자)
    title: Option<String>,
    start: Option<When>,
    end: Option<When>,
    duration: Option<Dur>,
    /// 읽는 즉시 해석한 반복 규칙 — `Some(None)` = 지원 밖
    rrule: Option<Option<RRule>>,
    excl: Vec<When>,
    rid: Option<When>,
    cancelled: bool,
    bad: bool,
}

/// UID 해시 — 해석 한 번마다 새 무작위 키(`RandomState`). 고정 키면 초대를 보낼 수 있는 사람이 충돌하는 UID 를 만들어 남의 일정
/// 회차를 RECURRENCE-ID 로 뺄 수 있다(검토 뒤 보강).
fn uid_key(rs: &std::collections::hash_map::RandomState, s: &str) -> u64 {
    use std::hash::BuildHasher;
    rs.hash_one(s)
}

fn normalized_title(raw: &str) -> String {
    let t = crate::media::text::normalize(&unescape_text(raw));
    if t.is_empty() { untitled().to_owned() } else { t.as_str().to_owned() }
}

fn rule_bytes(r: &RRule) -> usize {
    r.by_day.capacity() * 2 + r.by_month_day.capacity() + r.by_month.capacity()
}

impl Raw {
    fn prop(&mut self, l: &Line<'_>, zt: &mut ZoneTable, rs: &std::collections::hash_map::RandomState) {
        match l.name.as_str() {
            "UID" => {
                if self.uid.is_some() || l.value.len() > MAX_UID_BYTES {
                    self.bad = true;
                } else {
                    self.uid = Some(uid_key(rs, l.value));
                }
            }
            "SUMMARY" => {
                if self.title.is_none() {
                    self.title = Some(normalized_title(l.value));
                }
            }
            "DTSTART" => match (&self.start, when_of(l, zt)) {
                (None, Some(w)) => self.start = Some(w),
                _ => self.bad = true,
            },
            "DTEND" => match (&self.end, when_of(l, zt)) {
                (None, Some(w)) => self.end = Some(w),
                _ => self.bad = true,
            },
            "DURATION" => match (&self.duration, parse_duration(l.value)) {
                (None, Some(d)) => self.duration = Some(d),
                _ => self.bad = true,
            },
            "RRULE" => {
                self.rrule = if self.rrule.is_some() {
                    // 여러 RRULE(RFC 5545 에서 SHOULD NOT) — 지원 밖으로
                    Some(None)
                } else {
                    let text: String = l.value.chars().take(1024).collect();
                    Some(parse_rrule(&text))
                };
            }
            "EXDATE" => {
                let Ok(tz) = tz_param(l, zt) else {
                    self.bad = true;
                    return;
                };
                let vp = param(l, "VALUE");
                for item in l.value.split(',') {
                    match parse_when(item, vp, tz) {
                        Some(w) if self.excl.len() < MAX_EXCLUSIONS => self.excl.push(w),
                        Some(_) => {}
                        None => self.bad = true,
                    }
                }
            }
            "RECURRENCE-ID" => match (&self.rid, when_of(l, zt)) {
                (None, Some(w)) => self.rid = Some(w),
                _ => self.bad = true,
            },
            "STATUS" => self.cancelled = l.value.trim().eq_ignore_ascii_case("CANCELLED"),
            _ => {}
        }
    }

    /// 모델에 들 대략 크기(바이트).
    fn bytes(&self) -> usize {
        std::mem::size_of::<Event>()
            + self.title.as_ref().map_or(0, String::capacity)
            + self.excl.capacity() * std::mem::size_of::<When>()
            + self.rrule.as_ref().and_then(Option::as_ref).map_or(0, rule_bytes)
    }
}

fn event_bytes(e: &Event) -> usize {
    std::mem::size_of::<Event>()
        + e.title.capacity()
        + e.excl.capacity() * std::mem::size_of::<When>()
        + e.rule.as_ref().map_or(0, rule_bytes)
}

fn model_size(events: &[Event], zones: &ZoneTable) -> usize {
    events.iter().map(event_bytes).sum::<usize>() + zones.bytes()
}

/// 바이트 → 압축 모델. 패닉하지 않고, 시간은 입력 길이에 비례한다(줄 하나 ≤ 64 KiB). 추가 메모리는 상주 모델 예산
/// [`MAX_MODEL_BYTES`] + 줄 하나로 묶인다(모듈 머리 "메모리 상한").
pub fn parse(bytes: &[u8]) -> Parsed {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let mut p = Parsed::default();
    let mut zt = ZoneTable::default();
    let uid_hasher = std::collections::hash_map::RandomState::new();
    let mut stack: Vec<String> = Vec::new();
    let mut deep: usize = 0; // MAX_DEPTH 를 넘어 이름을 쌓지 않은 BEGIN 수
    let mut cur: Option<Raw> = None;
    // 지금 일정의 VEVENT 가 스택에서 몇 번째인가(그 바로 안에서만 속성을 받는다)
    let mut cur_at: usize = 0;
    let mut raws: Vec<Raw> = Vec::new();
    let mut seen_vevent = 0usize;
    let mut seen_calendar = false;
    let mut model: usize = 0;
    let mut total_excl: usize = 0;
    let mut reader = LineReader::new(bytes);
    for line in reader.by_ref() {
        let Ok(line) = line else {
            if let Some(r) = cur.as_mut() {
                r.bad = true;
            }
            continue;
        };
        if line.is_empty() {
            continue;
        }
        let Some(l) = split_line(&line) else {
            if let Some(r) = cur.as_mut() {
                r.bad = true;
            }
            continue;
        };
        match l.name.as_str() {
            "BEGIN" => {
                let comp = l.value.trim().to_ascii_uppercase();
                if stack.len() >= MAX_DEPTH {
                    deep = deep.saturating_add(1);
                    continue;
                }
                if comp == "VCALENDAR" {
                    seen_calendar = true;
                }
                if comp == "VEVENT" && cur.is_none() {
                    seen_vevent += 1;
                    if seen_vevent > MAX_EVENTS {
                        p.truncated = true;
                        break;
                    }
                    cur = Some(Raw::default());
                    cur_at = stack.len();
                    stack.push(comp);
                    continue;
                }
                stack.push(comp);
            }
            "END" => {
                if deep > 0 {
                    deep -= 1;
                    continue;
                }
                let comp = l.value.trim().to_ascii_uppercase();
                let Some(pos) = stack.iter().rposition(|c| *c == comp) else { continue };
                // 짝이 안 맞는 안쪽 구성 요소는 함께 닫는다
                let closes_event = cur.is_some() && pos <= cur_at;
                stack.truncate(pos);
                if closes_event {
                    if let Some(r) = cur.take() {
                        // 상주 모델 예산·빼는 회차 전체 상한(S4-03) — 넘으면 이 일정부터 버리고 일부만 읽었다고 알린다
                        let add = r.bytes();
                        total_excl = total_excl.saturating_add(r.excl.len());
                        if model.saturating_add(add).saturating_add(zt.bytes()) > MAX_MODEL_BYTES || total_excl > MAX_TOTAL_EXCLUSIONS {
                            p.truncated = true;
                            break;
                        }
                        model += add;
                        raws.push(r);
                    }
                }
            }
            _ => {
                // 일정의 속성은 그 VEVENT 바로 안에서만(VALARM·중첩 VEVENT 등 안쪽은 무시)
                if let Some(r) = cur.as_mut() {
                    if deep == 0 && stack.len() == cur_at + 1 {
                        r.prop(&l, &mut zt, &uid_hasher);
                    }
                }
            }
        }
    }
    if reader.capped {
        p.truncated = true;
    }
    // 끝나지 않은 VEVENT(잘린 파일)는 버린다
    p.not_calendar = !seen_calendar && seen_vevent == 0;
    p.zones = zt;
    build(raws, &mut p);
    p.model_bytes = model_size(&p.events, &p.zones);
    p
}

/// RECURRENCE-ID 2패스: 원본을 먼저 모으고, 바뀐 회차는 원본에서 빼고 단독 일정으로 더한다(파일 순서 무관).
fn build(raws: Vec<Raw>, p: &mut Parsed) {
    let mut masters: Vec<Event> = Vec::new();
    let mut master_by_uid: HashMap<u64, usize> = HashMap::new();
    let mut overrides: Vec<Raw> = Vec::new();
    for r in raws {
        if r.bad || r.start.is_none() {
            p.skipped = p.skipped.saturating_add(1);
            continue;
        }
        if r.rid.is_some() {
            overrides.push(r);
            continue;
        }
        let uid = r.uid;
        let cancelled = r.cancelled;
        let Some(ev) = to_event(r, None, p) else {
            p.skipped = p.skipped.saturating_add(1);
            continue;
        };
        if cancelled {
            continue;
        }
        if let Some(u) = uid {
            master_by_uid.entry(u).or_insert(masters.len());
        }
        masters.push(ev);
    }
    let mut extra: Vec<Event> = Vec::new();
    for r in overrides {
        let master = r.uid.and_then(|u| master_by_uid.get(&u).copied());
        if let (Some(i), Some(rid)) = (master, r.rid.clone()) {
            if let Some(m) = masters.get_mut(i) {
                if m.excl.len() < MAX_EXCLUSIONS {
                    m.excl.push(rid);
                }
            }
        }
        if r.cancelled {
            continue;
        }
        let inherit = master.and_then(|i| masters.get(i)).map(|m| (m.title.clone(), m.end.clone(), m.start.clone()));
        match to_event(r, inherit, p) {
            Some(mut ev) => {
                ev.rule = None; // 바뀐 회차는 그 한 번
                extra.push(ev);
            }
            None => p.skipped = p.skipped.saturating_add(1),
        }
    }
    masters.extend(extra);
    p.events = masters;
}

fn to_event(r: Raw, inherit: Option<(String, EndSpec, When)>, p: &mut Parsed) -> Option<Event> {
    let start = r.start?;
    let title = match r.title {
        Some(t) => t,
        None => inherit.as_ref().map(|i| i.0.clone()).unwrap_or_else(|| untitled().to_owned()),
    };
    let end = match (r.end, r.duration) {
        (Some(_), Some(_)) => return None, // 둘 다 = MUST NOT
        (Some(e), None) => {
            // 종일 시작에 시각 끝(또는 반대)은 형식 불일치 — 끝을 버리고 기본 길이
            if matches!(start, When::Date(_)) != matches!(e, When::Date(_)) { EndSpec::None } else { EndSpec::End(e) }
        }
        (None, Some(d)) => EndSpec::Dur(d),
        (None, None) => match inherit {
            // 바뀐 회차에 끝이 없으면 원본의 길이를 따른다(원본이 DTEND 면 원본 시작과의 차이)
            Some((_, EndSpec::Dur(d), _)) => EndSpec::Dur(d),
            Some((_, EndSpec::End(me), ms)) => match (&ms, &me) {
                (When::Date(a), When::Date(b)) => {
                    EndSpec::Dur(Dur { days: b.date().day_number() - a.date().day_number(), secs: 0 })
                }
                _ => EndSpec::Dur(Dur { days: 0, secs: me.wall().local_seconds() - ms.wall().local_seconds() }),
            },
            _ => EndSpec::None,
        },
    };
    let rule = match r.rrule {
        None => None,
        Some(Some(rule)) => Some(rule),
        Some(None) => {
            p.unsupported_recurrence = p.unsupported_recurrence.saturating_add(1);
            None
        }
    };
    let mut excl = r.excl;
    excl.shrink_to_fit();
    Some(Event { title, start, end, rule, excl })
}

// ---------------- 오늘 ----------------

/// 시간대 이름 표를 붙인 변환기 — 일정은 시간대 색인만 들므로 여기서 이름으로 바꿔 [`ZoneOps`] 를 부른다.
struct Ctx<'a> {
    names: &'a [String],
    z: &'a mut dyn ZoneOps,
}

impl Ctx<'_> {
    fn wall_to_utc(&mut self, tz: u8, wall: LocalDateTime) -> Option<i64> {
        let names = self.names;
        self.z.wall_to_utc(names.get(usize::from(tz))?, wall)
    }
    fn utc_to_wall(&mut self, tz: u8, ms: i64) -> Option<LocalDateTime> {
        let names = self.names;
        self.z.utc_to_wall(names.get(usize::from(tz))?, ms)
    }
    fn utc_to_local(&mut self, ms: i64) -> Option<LocalDateTime> {
        self.z.utc_to_local(ms)
    }
    fn local_to_utc(&mut self, wall: LocalDateTime) -> Option<i64> {
        self.z.local_to_utc(wall)
    }
}

/// 빼는 회차를 일정의 벽시계 틀로 맞춘 값.
enum Excl {
    At(LocalDateTime),
    Day(LocalDate),
}

/// 시각 값 → UTC 밀리초(종일은 `None`).
fn ms_of(w: &When, z: &mut Ctx<'_>) -> Option<i64> {
    match w {
        When::Utc(t) => utc_ms(*t),
        When::Zoned(tz, t) => z.wall_to_utc(*tz, *t),
        When::Floating(t) => z.local_to_utc(*t),
        When::Date(_) => None,
    }
}

/// 일정 시작 형식의 벽시계로 바꾼다(모듈 머리 EXDATE 규칙). 변환 실패면 `None`(그 값은 무시).
fn normalize_excl(start: &When, x: &When, z: &mut Ctx<'_>) -> Option<Excl> {
    if let When::Date(d) = x {
        return Some(Excl::Day(d.date()));
    }
    Some(match start {
        When::Date(_) => Excl::Day(x.date()),
        When::Floating(_) => match x {
            When::Floating(t) => Excl::At(*t),
            _ => {
                let ms = ms_of(x, z)?;
                Excl::At(z.utc_to_local(ms)?)
            }
        },
        When::Utc(_) => match x {
            When::Utc(t) => Excl::At(*t),
            _ => Excl::At(LocalDateTime::from_local_seconds(ms_of(x, z)?.div_euclid(1000))?),
        },
        When::Zoned(tz, _) => match x {
            When::Zoned(t2, t) if t2 == tz => Excl::At(*t),
            When::Floating(t) => Excl::At(*t), // 떠 있는 값은 일정의 시간대로 읽는다(너그러움)
            _ => {
                let ms = ms_of(x, z)?;
                Excl::At(z.utc_to_wall(*tz, ms)?)
            }
        },
    })
}

/// 일정 시작 형식에 맞춘 UNTIL 벽시계.
fn normalize_until(start: &When, u: &When, z: &mut Ctx<'_>) -> Option<LocalDateTime> {
    Some(match (start, u) {
        (_, When::Date(d)) => LocalDateTime::new(d.date(), 23, 59, 59)?,
        (When::Zoned(tz, _), When::Utc(t)) => z.utc_to_wall(*tz, utc_ms(*t)?)?,
        (When::Floating(_), When::Utc(t)) => z.utc_to_local(utc_ms(*t)?)?,
        (When::Date(_), w) => LocalDateTime::new(w.date(), 23, 59, 59)?,
        (_, w) => w.wall(),
    })
}

struct Window {
    day: LocalDate,
    lo: LocalDate,
    hi: LocalDate,
    day0: LocalDateTime,
    day1: LocalDateTime,
}

/// 계산 상태(단계 예산).
struct Budget {
    steps: u64,
}

impl Budget {
    fn take(&mut self, n: u64) -> bool {
        self.steps = self.steps.saturating_add(n);
        self.steps <= MAX_STEPS
    }
}

enum Stop {
    /// 정상 끝(COUNT·UNTIL·창 지남)
    Done,
    /// 상한(회차 10,000·주기 수·단계 예산)
    Capped,
}

/// 줄 모으기(S4-01) — 시작 순으로 앞선 [`MAX_ITEMS`] 개만 든다. 넘는 줄은 꺼내 버리고 `more` 로만 센다. 그래서 겹치는 회차가
/// 몇 개든 들고 있는 줄은 `MAX_ITEMS + 1` 을 넘지 않는다(정렬 기준: 종일 먼저, 시작·끝 분, 제목).
struct Collector {
    heap: BinaryHeap<Ranked>,
    more: usize,
    peak: usize,
}

struct Ranked(CalendarItem);

impl Ranked {
    fn key(&self) -> (bool, u16, u16, &str) {
        (!self.0.all_day, self.0.start_local_min, self.0.end_local_min, self.0.title.as_str())
    }
}

impl PartialEq for Ranked {
    fn eq(&self, o: &Self) -> bool {
        self.key() == o.key()
    }
}
impl Eq for Ranked {}
impl PartialOrd for Ranked {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Ranked {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.key().cmp(&o.key())
    }
}

impl Collector {
    fn push(&mut self, it: CalendarItem) {
        self.heap.push(Ranked(it));
        self.peak = self.peak.max(self.heap.len());
        if self.heap.len() > MAX_ITEMS {
            self.heap.pop(); // 가장 늦은 줄
            self.more = self.more.saturating_add(1);
        }
    }
}

/// `day`(이 PC 현지 날짜)와 겹치는 회차. 결과는 종일 먼저·시작 순, 최대 50개.
pub fn today(p: &Parsed, day: LocalDate, z: &mut dyn ZoneOps) -> TodayResult {
    let mut res = TodayResult { unparsed: p.skipped, ..TodayResult::default() };
    let (Some(lo), Some(hi), Some(day0), Some(day1)) =
        (day.add_days(-2), day.add_days(2), at(day, 0), day.add_days(1).and_then(|n| at(n, 0)))
    else {
        return res;
    };
    let w = Window { day, lo, hi, day0, day1 };
    let mut cx = Ctx { names: &p.zones.names, z };
    let mut budget = Budget { steps: 0 };
    let mut col = Collector { heap: BinaryHeap::with_capacity(MAX_ITEMS + 1), more: 0, peak: 0 };
    for ev in &p.events {
        if !one_event(ev, &w, &mut cx, &mut budget, &mut col) {
            res.unparsed = res.unparsed.saturating_add(1);
        }
    }
    res.more = col.more;
    res.peak_collected = col.peak;
    res.items = col.heap.into_sorted_vec().into_iter().map(|r| r.0).collect();
    res
}

/// 일정 하나. `false` = 판정하지 못함(시간대 모름·변환 실패·상한).
fn one_event(ev: &Event, w: &Window, z: &mut Ctx<'_>, budget: &mut Budget, col: &mut Collector) -> bool {
    // 시간대를 모르면 아무 회차도 놓을 수 없다
    if let When::Zoned(tz, t) = &ev.start {
        if z.wall_to_utc(*tz, *t).is_none() {
            return false;
        }
    }
    // 빼는 회차는 창 안 후보가 처음 나올 때만 정규화하고, 값 수만큼 단계 예산을 쓴다(S4-04)
    let mut excl: Option<Vec<Excl>> = None;
    let mut dur: Option<Dur> = None;
    let mut ok = true;
    let mut lines = 0usize;
    let span = span_days(&ev.start, &ev.end);
    let mut visit = |cand: LocalDateTime, z: &mut Ctx<'_>, budget: &mut Budget| -> bool {
        let d = cand.date();
        if d.add_days(span.saturating_add(2)).is_some_and(|e| e < w.day) || d > w.hi {
            return true; // 창 밖 — 변환하지 않는다
        }
        if excl.is_none() {
            if !budget.take(ev.excl.len() as u64) {
                return false;
            }
            excl = Some(ev.excl.iter().filter_map(|x| normalize_excl(&ev.start, x, z)).collect());
        }
        if excl.as_ref().is_some_and(|v| {
            v.iter().any(|x| match x {
                Excl::At(t) => *t == cand,
                Excl::Day(dd) => *dd == d,
            })
        }) {
            return true;
        }
        // 회차 하나를 놓는 일도 예산을 쓴다(S4-01)
        if !budget.take(1) {
            return false;
        }
        if dur.is_none() {
            dur = resolve_dur(ev, z);
        }
        let Some(du) = dur else { return false };
        match place(ev, cand, du, w, z) {
            Placed::Item(it) => {
                if lines < MAX_LINES_PER_EVENT {
                    lines += 1;
                    col.push(it);
                } else {
                    col.more = col.more.saturating_add(1); // 한 일정이 오늘 5번 넘게 걸침 — 줄은 4개만
                }
            }
            Placed::Outside => {}
            Placed::Failed => return false,
        }
        true
    };
    let start_wall = ev.start.wall();
    if !budget.take(1) {
        return false;
    }
    if !visit(start_wall, z, budget) {
        ok = false;
    }
    let Some(rule) = &ev.rule else { return ok };
    if rule.count == Some(1) {
        return ok;
    }
    let until = match &rule.until {
        Some(u) => match normalize_until(&ev.start, u, z) {
            Some(t) => Some(t),
            None => return false,
        },
        None => None,
    };
    // 여러 날에 걸친 회차는 오늘보다 앞서 시작했어도 오늘과 겹칠 수 있다 — 그만큼 앞에서부터 낸다
    let emit_from = w.lo.add_days(-span.min(MAX_SPAN_LOOKBACK)).unwrap_or(w.lo);
    let stop = expand(rule, start_wall, until, emit_from, w, budget, |cand, b| {
        if ok && !visit(cand, z, b) {
            ok = false;
        }
    });
    match stop {
        Stop::Done => ok,
        // 상한 때문에 오늘 창을 다 보기 전에 멈췄다(창을 지나면 Done 으로 끝난다) → "판정하지 못함"
        Stop::Capped => false,
    }
}

fn resolve_dur(ev: &Event, z: &mut Ctx<'_>) -> Option<Dur> {
    Some(match (&ev.start, &ev.end) {
        (When::Date(_), EndSpec::None) => Dur { days: 1, secs: 0 },
        (_, EndSpec::None) => Dur::default(),
        (When::Date(a), EndSpec::End(When::Date(b))) => {
            Dur { days: (b.date().day_number() - a.date().day_number()).max(1), secs: 0 }
        }
        (When::Date(_), EndSpec::Dur(d)) => Dur { days: dur_days(*d).max(1), secs: 0 },
        (_, EndSpec::Dur(d)) => *d,
        (When::Floating(a), EndSpec::End(When::Floating(b))) => {
            Dur { days: 0, secs: (b.local_seconds() - a.local_seconds()).max(0) }
        }
        (s, EndSpec::End(e)) => {
            let a = ms_of(s, z)?;
            let b = ms_of(e, z)?;
            Dur { days: 0, secs: (b.saturating_sub(a) / 1000).max(0) }
        }
    })
}

enum Placed {
    Item(CalendarItem),
    Outside,
    Failed,
}

fn minutes_from(t: LocalDateTime, day0: LocalDateTime) -> u16 {
    let m = (t.local_seconds() - day0.local_seconds()).div_euclid(60);
    u16::try_from(m.clamp(0, 1440)).unwrap_or(1440)
}

/// 회차 하나를 이 PC 현지 시각으로 놓고 오늘과 겹치면 줄을 만든다.
fn place(ev: &Event, cand: LocalDateTime, du: Dur, w: &Window, z: &mut Ctx<'_>) -> Placed {
    if let When::Date(_) = ev.start {
        let d = cand.date();
        let days = du.days.max(1);
        let covers = d <= w.day && d.add_days(days).is_some_and(|e| e > w.day);
        return if covers {
            Placed::Item(CalendarItem { start_local_min: 0, end_local_min: 1440, all_day: true, title: ev.title.clone() })
        } else {
            Placed::Outside
        };
    }
    let Some(end_wall_nominal) = add_days_wall(cand, du.days) else { return Placed::Failed };
    let local = match &ev.start {
        When::Floating(_) => add_secs(end_wall_nominal, du.secs).map(|e| (cand, e)),
        When::Utc(_) => (|| {
            let s = utc_ms(cand)?;
            let e = utc_ms(end_wall_nominal)?.checked_add(du.secs.checked_mul(1000)?)?;
            Some((z.utc_to_local(s)?, z.utc_to_local(e)?))
        })(),
        When::Zoned(tz, _) => (|| {
            let s = z.wall_to_utc(*tz, cand)?;
            let e = z.wall_to_utc(*tz, end_wall_nominal)?.checked_add(du.secs.checked_mul(1000)?)?;
            Some((z.utc_to_local(s)?, z.utc_to_local(e)?))
        })(),
        When::Date(_) => None,
    };
    let Some((ls, le)) = local else { return Placed::Failed };
    let le = if le < ls { ls } else { le };
    let overlaps = if le == ls { ls >= w.day0 && ls < w.day1 } else { ls < w.day1 && le > w.day0 };
    if !overlaps {
        return Placed::Outside;
    }
    let start = if ls <= w.day0 { 0 } else { minutes_from(ls, w.day0) };
    let end = if le >= w.day1 { 1440 } else { minutes_from(le, w.day0) };
    Placed::Item(CalendarItem { start_local_min: start, end_local_min: end.max(start), all_day: false, title: ev.title.clone() })
}

// ---------------- 반복 펼치기 ----------------

/// 그 달에서 규칙에 맞는 날(오름차순). `default_day` = BYMONTHDAY·BYDAY 가 없을 때의 날.
fn month_days(y: i32, m: u8, rule: &RRule, default_day: u8) -> Vec<u8> {
    let n = days_in_month(y, m);
    if n == 0 {
        return Vec::new();
    }
    let from_md: Vec<u8> = rule
        .by_month_day
        .iter()
        .filter_map(|v| {
            let v = i16::from(*v);
            let n16 = i16::from(n);
            let d = if v > 0 { v } else { n16 + v + 1 };
            (1..=n16).contains(&d).then_some(d as u8)
        })
        .collect();
    let from_bd: Vec<u8> = if rule.by_day.is_empty() {
        Vec::new()
    } else {
        let Some(first) = LocalDate::new(y, m, 1) else { return Vec::new() };
        let wd1 = first.weekday_iso();
        let mut v = Vec::new();
        for (ord, wd) in &rule.by_day {
            // 그 달의 그 요일들
            let off = (i16::from(*wd) - i16::from(wd1)).rem_euclid(7) as u8;
            let all: Vec<u8> = (0..5u8).map(|k| 1 + off + 7 * k).filter(|d| *d <= n).collect();
            match *ord {
                0 => v.extend(all),
                o if o > 0 => {
                    if let Some(d) = all.get(usize::from(o.unsigned_abs()) - 1) {
                        v.push(*d);
                    }
                }
                o => {
                    let k = usize::from(o.unsigned_abs());
                    if k <= all.len() {
                        if let Some(d) = all.get(all.len() - k) {
                            v.push(*d);
                        }
                    }
                }
            }
        }
        v
    };
    let mut days: Vec<u8> = match (rule.by_month_day.is_empty(), rule.by_day.is_empty()) {
        (false, false) => from_md.into_iter().filter(|d| from_bd.contains(d)).collect(),
        (false, true) => from_md,
        (true, false) => from_bd,
        (true, true) => {
            if default_day <= n {
                vec![default_day]
            } else {
                Vec::new()
            }
        }
    };
    days.sort_unstable();
    days.dedup();
    days
}

/// BYMONTHDAY(음수 = 끝에서) 가 그 날을 가리키는가.
fn month_day_matches(d: LocalDate, list: &[i8]) -> bool {
    let n = i16::from(days_in_month(d.year(), d.month()));
    let day = i16::from(d.day());
    list.iter().any(|v| {
        let v = i16::from(*v);
        (if v > 0 { v } else { n + v + 1 }) == day
    })
}

fn month_allowed(rule: &RRule, m: u8) -> bool {
    rule.by_month.is_empty() || rule.by_month.contains(&m)
}

/// 주기 `k` 의 후보 날짜(오름차순). `None` = 날짜 범위를 벗어남(멈춤).
fn period_dates(rule: &RRule, start: LocalDate, k: u64) -> Option<Vec<LocalDate>> {
    let step = i64::try_from(k.checked_mul(u64::from(rule.interval))?).ok()?;
    match rule.freq {
        Freq::Daily => {
            let d = start.add_days(step)?;
            let wd = d.weekday_iso();
            let day_ok = rule.by_day.is_empty() || rule.by_day.iter().any(|(_, x)| *x == wd);
            let md_ok = rule.by_month_day.is_empty() || month_day_matches(d, &rule.by_month_day);
            Some(if day_ok && md_ok && month_allowed(rule, d.month()) { vec![d] } else { Vec::new() })
        }
        Freq::Weekly => {
            let back = (i64::from(start.weekday_iso()) - i64::from(rule.wkst)).rem_euclid(7);
            let week0 = start.add_days(-back)?.add_days(step.checked_mul(7)?)?;
            let wds: Vec<u8> = if rule.by_day.is_empty() { vec![start.weekday_iso()] } else { rule.by_day.iter().map(|(_, w)| *w).collect() };
            let mut v: Vec<LocalDate> = wds
                .iter()
                .filter_map(|wd| week0.add_days((i64::from(*wd) - i64::from(rule.wkst)).rem_euclid(7)))
                .filter(|d| month_allowed(rule, d.month()))
                .collect();
            v.sort_unstable();
            v.dedup();
            Some(v)
        }
        Freq::Monthly => {
            let total = i64::from(start.year()).checked_mul(12)?.checked_add(i64::from(start.month()) - 1)?.checked_add(step)?;
            let y = i32::try_from(total.div_euclid(12)).ok()?;
            let m = u8::try_from(total.rem_euclid(12) + 1).ok()?;
            if y > 9999 {
                return None;
            }
            if !month_allowed(rule, m) {
                return Some(Vec::new());
            }
            Some(month_days(y, m, rule, start.day()).into_iter().filter_map(|d| LocalDate::new(y, m, d)).collect())
        }
        Freq::Yearly => {
            let y = i32::try_from(i64::from(start.year()).checked_add(step)?).ok()?;
            if y > 9999 {
                return None;
            }
            let months: Vec<u8> = if !rule.by_month.is_empty() {
                rule.by_month.clone()
            } else if !rule.by_month_day.is_empty() {
                (1..=12).collect()
            } else {
                vec![start.month()]
            };
            let mut v = Vec::new();
            for m in months {
                v.extend(month_days(y, m, rule, start.day()).into_iter().filter_map(|d| LocalDate::new(y, m, d)));
            }
            Some(v)
        }
    }
}

/// DTSTART 다음 회차들을 오름차순으로 `emit` 한다(DTSTART 는 호출자가 이미 냈다 — 첫 회차로 센다).
fn expand(
    rule: &RRule,
    start: LocalDateTime,
    until: Option<LocalDateTime>,
    emit_from: LocalDate,
    w: &Window,
    budget: &mut Budget,
    mut emit: impl FnMut(LocalDateTime, &mut Budget),
) -> Stop {
    let mut emitted: u32 = 1;
    let start_date = start.date();
    let mut k: u64 = 0;
    loop {
        let Some(dates) = period_dates(rule, start_date, k) else { return Stop::Done };
        if !budget.take(1 + dates.len() as u64) {
            return Stop::Capped;
        }
        for d in dates {
            let Some(cand) = LocalDateTime::new(d, start.hour(), start.minute(), start.second()) else { continue };
            if cand <= start {
                continue;
            }
            if until.is_some_and(|u| cand > u) {
                return Stop::Done;
            }
            if d > w.hi {
                return Stop::Done;
            }
            emitted = emitted.saturating_add(1);
            if emitted > MAX_INSTANCES {
                return Stop::Capped;
            }
            if d >= emit_from {
                emit(cand, budget);
            }
            if rule.count.is_some_and(|c| emitted >= c) {
                return Stop::Done;
            }
        }
        k = k.saturating_add(1);
        // 회차를 못 만드는 규칙(2월 30일 등)도 끝나게: 주기 수 상한
        if k > u64::from(MAX_INSTANCES) * 4 {
            return Stop::Capped;
        }
    }
}

/// 오늘 결과 → `agenda::CalendarEvent`(오늘 일정 타일 입력). 종일은 0시~다음 날 0시.
pub fn to_agenda(items: &[CalendarItem], day: LocalDate) -> Vec<crate::agenda::CalendarEvent> {
    let Some(next) = day.add_days(1) else { return Vec::new() };
    items
        .iter()
        .filter_map(|it| {
            let start = at(day, it.start_local_min)?;
            let end = if it.end_local_min >= 1440 {
                Some(at(next, 0)?)
            } else if it.end_local_min > it.start_local_min {
                Some(at(day, it.end_local_min)?)
            } else {
                None
            };
            Some(crate::agenda::CalendarEvent { title: it.title.clone(), start, end })
        })
        .collect()
}
