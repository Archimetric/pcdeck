//! 모드 예약 (F-15.1, SPEC-R7 S3 §3.2·§3.3) — `param` 문법, 판정 순수 함수 [`due`], 한 번만 내기 기록 [`ScheduleTracker`],
//! 현지 시계 [`LocalClock`].
//!
//! ## 저장 모양 (§3.2)
//! `triggers_json` 항목 모양 `{type, param}` 은 그대로 두고 예약은 `param` 문자열에 담는다:
//! `{"type":"schedule","param":"days=1,3,5;at=10:00;before=10"}`
//! - `days` = ISO 요일 1(월)~7(일), 1개 이상, 중복 없음. 오름차순이 아니어도 받고 **저장할 때 오름차순으로 정규화**한다
//!   ([`super::store::triggers_to_json`] 한 곳 — 모든 저장 경로가 그 함수를 지난다).
//! - `at` = 이 PC 현지 시각 `HH:MM`(두 자리씩, 00:00~23:59).
//! - `before` = 0~120 분. 생략하면 0. 정규형은 언제나 `before` 를 적는다(`before=0` 포함).
//! - 키 순서 고정(`days;at;before`), 공백·대문자·그 밖의 키·빈 조각·앞자리 0(`before=05`)·64바이트 초과는 거부 — 사용자 문구
//!   [`INVALID_KO`]. 한 모드에 예약은 [`SCHEDULES_MAX`]개까지(트리거 전체 상한 8 과 같다), 같은 예약 두 번은 거부.
//!
//! ## 판정 (§3.3)
//! 알림 시각 = 예약이 있는 날(그 요일)의 `at` − `before`. 자정을 거슬러 넘어가면 전날이 된다 — 요일은 **일정이 있는 날** 기준이다
//! (월요일 00:05 예약, 10분 전 → 일요일 23:55 알림).
//! [`due`] 는 `prev < 알림 시각 <= now` 이고 **아직 `at` 의 분이 끝나지 않은**(now < at + 60초) 예약을 낸다. `prev = None`(앱 시작
//! 직후)이면 왼쪽 끝이 없다 — 알림 시각은 지났지만 아직 `at` 전이면 한 번 낸다(늦은 알림). 절전에서 깬 직후는 `prev` 가 잠들기 전
//! 시각이라 같은 규칙으로 늦은 알림이 된다. `at` 의 분이 지났으면 내지 않는다.
//! **분 단위 비교**: `before=0` 이면 알림 시각 = `at` 이다. 화면의 2초 주기 판정에서 `now` 는 10:00:01 같은 값이 되므로
//! "`at` 이 지났으면 무알림" 을 초 단위로 비교하면 0분 전 예약이 영영 울리지 않는다 — 그래서 `at` 의 **분이 끝날 때까지**(+60초)를
//! 마감으로 둔다.
//!
//! 같은 (모드, 날짜, at) 은 한 번만 낸다 — [`ScheduleTracker`] 가 메모리에 기록한다(시계가 거꾸로 가도 두 번 내지 않는다).
//! 앱을 그 창 안에서 다시 켜면 기록이 없어 한 번 더 날 수 있다(SPEC 수용).
//!
//! 낸 뒤는 기존 트리거 경로를 그대로 탄다: [`super::trigger::TriggerEvent::Schedule`] 로 `decide_apply` 에 넘긴다(새 자동 전환
//! 동작 없음 — F-02.14 와 같이, MASTERPLAN-R7 D-5).
//!
//! ## 현지 시각 `[문서 대조]`
//! 운영 = `GetLocalTime`(learn.microsoft.com `nf-sysinfoapi-getlocaltime` — "receive the current local date and time",
//! kernel32, 기능 `Win32_System_SystemInformation` — 이미 켜져 있다). `SYSTEMTIME` 문서(`ns-minwinbase-systemtime`)의
//! `wDayOfWeek` 는 0 = 일요일 ~ 6 = 토요일이고, 같은 문서가 "does not check to see if the date represented is a real and
//! valid date" · "do not compare system time readings to determine elapsed time" 라 한다 — 그래서 요일은 `wDayOfWeek` 를 쓰지
//! 않고 날짜에서 한 곳([`LocalDate::weekday_iso`])으로 계산하고, 경과 시간 비교에는 쓰지 않는다(연타 방지·주기는 단조 시계).

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Mutex;

/// 한 모드의 예약 상한(§3.2).
pub const SCHEDULES_MAX: usize = 8;
/// `before` 상한(분).
pub const BEFORE_MAX_MIN: u16 = 120;
/// `param` 길이 상한(바이트). 정규형의 최대 길이는 `days=1,2,3,4,5,6,7;at=23:59;before=120` = 40바이트.
pub const PARAM_MAX_BYTES: usize = 64;
/// 잘못된 `param` 의 사용자 문구(03 F-15.1 `[R7 S3]`).
pub const INVALID_KO: &str = crate::i18n::table::resp_modes::SCHEDULE_INVALID.ko;

const MIN_PER_DAY: i64 = 1440;
const SEC_PER_DAY: i64 = 86_400;

// ---------------- 날짜·시각 ----------------

/// 현지 날짜(그레고리력). [`LocalDate::new`] 로만 만든다 — 존재하지 않는 날짜는 없다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalDate {
    year: i32,
    month: u8,
    day: u8,
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i32, m: u8) -> u8 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(y) => 29,
        2 => 28,
        _ => 0,
    }
}

impl LocalDate {
    /// 1601~30827 년(`SYSTEMTIME` 범위), 실제로 있는 날짜만.
    pub fn new(year: i32, month: u8, day: u8) -> Option<LocalDate> {
        if !(1601..=30827).contains(&year) || !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
            return None;
        }
        Some(LocalDate { year, month, day })
    }

    pub fn year(self) -> i32 {
        self.year
    }
    pub fn month(self) -> u8 {
        self.month
    }
    pub fn day(self) -> u8 {
        self.day
    }

    /// 1970-01-01 부터의 날 수(그 이전은 음수). H. Hinnant 의 `days_from_civil`.
    pub fn day_number(self) -> i64 {
        let y = i64::from(self.year) - i64::from(self.month <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = i64::from(self.month);
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(self.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// [`day_number`](Self::day_number) 의 역. 범위 밖이면 `None`.
    pub fn from_day_number(n: i64) -> Option<LocalDate> {
        let z = n + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + i64::from(m <= 2);
        LocalDate::new(i32::try_from(y).ok()?, u8::try_from(m).ok()?, u8::try_from(d).ok()?)
    }

    /// ISO 요일 1(월)~7(일). 요일 계산은 이 함수 한 곳이다(1970-01-01 = 목요일).
    pub fn weekday_iso(self) -> u8 {
        // rem_euclid(7) 은 0..=6 이라 u8 로 넘침이 없다
        (self.day_number() + 3).rem_euclid(7) as u8 + 1
    }

    /// `n` 날 뒤(음수면 앞). 범위 밖이면 `None`.
    pub fn add_days(self, n: i64) -> Option<LocalDate> {
        LocalDate::from_day_number(self.day_number() + n)
    }
}

impl fmt::Display for LocalDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// 현지 날짜·시각(초까지). 필드 순서대로 비교하면 시간 순서다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalDateTime {
    date: LocalDate,
    hour: u8,
    minute: u8,
    second: u8,
}

impl LocalDateTime {
    pub fn new(date: LocalDate, hour: u8, minute: u8, second: u8) -> Option<LocalDateTime> {
        (hour < 24 && minute < 60 && second < 60).then_some(LocalDateTime { date, hour, minute, second })
    }

    /// 편의: 연·월·일·시·분·초.
    pub fn ymd_hms(year: i32, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> Option<LocalDateTime> {
        LocalDateTime::new(LocalDate::new(year, month, day)?, hour, minute, second)
    }

    pub fn date(self) -> LocalDate {
        self.date
    }
    pub fn hour(self) -> u8 {
        self.hour
    }
    pub fn minute(self) -> u8 {
        self.minute
    }
    pub fn second(self) -> u8 {
        self.second
    }

    /// 자정부터의 분(0~1439).
    pub fn minute_of_day(self) -> u16 {
        u16::from(self.hour) * 60 + u16::from(self.minute)
    }

    /// 1970-01-01 00:00:00(현지 달력) 부터의 초 — 현지 달력 위의 산술용(시간대·일광 절약 시간 보정 없음).
    pub fn local_seconds(self) -> i64 {
        self.date.day_number() * SEC_PER_DAY
            + i64::from(self.hour) * 3600
            + i64::from(self.minute) * 60
            + i64::from(self.second)
    }

    /// [`local_seconds`](Self::local_seconds) 의 역.
    pub fn from_local_seconds(s: i64) -> Option<LocalDateTime> {
        let date = LocalDate::from_day_number(s.div_euclid(SEC_PER_DAY))?;
        let r = s.rem_euclid(SEC_PER_DAY);
        LocalDateTime::new(date, (r / 3600) as u8, (r % 3600 / 60) as u8, (r % 60) as u8)
    }

    /// 그 날의 `minute_of_day` 분 0초.
    pub fn at_minute(date: LocalDate, minute_of_day: u16) -> Option<LocalDateTime> {
        LocalDateTime::new(date, u8::try_from(minute_of_day / 60).ok()?, u8::try_from(minute_of_day % 60).ok()?, 0)
    }

    /// 초를 버린 분 시작.
    pub fn floor_minute(self) -> LocalDateTime {
        LocalDateTime { second: 0, ..self }
    }
}

impl fmt::Display for LocalDateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {:02}:{:02}:{:02}", self.date, self.hour, self.minute, self.second)
    }
}

/// `HH:MM`.
pub fn hhmm(minute_of_day: u16) -> String {
    format!("{:02}:{:02}", minute_of_day / 60, minute_of_day % 60)
}

// ---------------- 현지 시계 ----------------

/// 현지 시각을 주는 시계. 운영 = [`SystemLocalClock`], 시험·시험 모드 하네스 = [`ManualLocalClock`].
pub trait LocalClock: Send + Sync {
    fn now_local(&self) -> LocalDateTime;
}

/// 운영 현지 시계 = `GetLocalTime`(모듈 머리 `[문서 대조]`).
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemLocalClock;

/// 이 PC 의 현지 시각(`GetLocalTime`). `SYSTEMTIME` 이 날짜를 검사하지 않는다는 문서 문구에 따라 값을 검사하고, 못 쓰는 값이면
/// 1970-01-01 00:00:00 을 돌려준다(그 날짜에는 예약이 울리지 않고, 다음 판정에서 바로잡힌다 — 패닉하지 않는다).
pub fn system_local_now() -> LocalDateTime {
    // SAFETY: 출력 구조체 하나를 채우는 인자 없는 조회 함수.
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let date = LocalDate::new(i32::from(st.wYear), st.wMonth as u8, st.wDay as u8);
    date.and_then(|d| LocalDateTime::new(d, st.wHour as u8, st.wMinute as u8, st.wSecond as u8))
        .unwrap_or(LocalDateTime { date: LocalDate { year: 1970, month: 1, day: 1 }, hour: 0, minute: 0, second: 0 })
}

impl LocalClock for SystemLocalClock {
    fn now_local(&self) -> LocalDateTime {
        system_local_now()
    }
}

/// 손으로 맞추는 시계 — 단위 시험과 앱의 시험 모드 시각 주입(SPEC §3.6 "기존 하네스 방식 — 시험 모드에서만")용.
/// 운영 경로에서 쓰지 않는다(쓰면 시각이 멈춘다).
#[derive(Debug)]
pub struct ManualLocalClock(Mutex<LocalDateTime>);

impl ManualLocalClock {
    pub fn new(start: LocalDateTime) -> ManualLocalClock {
        ManualLocalClock(Mutex::new(start))
    }

    pub fn set(&self, t: LocalDateTime) {
        *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = t;
    }

    /// `secs` 초 앞으로(음수면 뒤로 — 시계 역행 시험). 범위 밖이면 그대로.
    pub fn advance(&self, secs: i64) {
        let mut g = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(t) = LocalDateTime::from_local_seconds(g.local_seconds() + secs) {
            *g = t;
        }
    }
}

impl LocalClock for ManualLocalClock {
    fn now_local(&self) -> LocalDateTime {
        *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

// ---------------- param 문법 ----------------

/// 예약 하나. [`parse`]·[`Schedule::new`] 로만 만든다 — 값은 언제나 범위 안이다.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Schedule {
    /// 비트 0 = 월(1) … 비트 6 = 일(7)
    days: u8,
    at_min: u16,
    before_min: u16,
}

impl fmt::Debug for Schedule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Schedule({})", self.to_param())
    }
}

/// 거부 이유(시험·기록용 구분). 사용자에게는 언제나 [`INVALID_KO`] 하나다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleError {
    /// 값이 없다(`param` 없음·빈 문자열)
    Empty,
    /// 64바이트 초과
    TooLong,
    /// 공백·대문자·ASCII 밖 글자 등 문법 밖 글자
    BadChar,
    /// 조각 수·키 이름·키 순서가 `days;at[;before]` 가 아님
    Shape,
    /// 요일이 1~7 한 자리가 아니거나 비었다
    BadDays,
    /// 같은 요일이 두 번
    DuplicateDay,
    /// `at` 이 `HH:MM`(00:00~23:59)이 아님
    BadAt,
    /// `before` 가 0~120 정수(앞자리 0 없음)가 아님
    BadBefore,
}

impl ScheduleError {
    pub fn message_ko(self) -> &'static str {
        INVALID_KO
    }
}

impl fmt::Display for ScheduleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(INVALID_KO)
    }
}

impl std::error::Error for ScheduleError {}

impl Schedule {
    /// 요일(ISO 1~7, 순서 무관·중복 거부)·시각(분, 0~1439)·미리 알림(분, 0~120).
    pub fn new(days: &[u8], at_min: u16, before_min: u16) -> Result<Schedule, ScheduleError> {
        if days.is_empty() {
            return Err(ScheduleError::BadDays);
        }
        let mut bits = 0u8;
        for &d in days {
            if !(1..=7).contains(&d) {
                return Err(ScheduleError::BadDays);
            }
            let b = 1u8 << (d - 1);
            if bits & b != 0 {
                return Err(ScheduleError::DuplicateDay);
            }
            bits |= b;
        }
        if at_min >= MIN_PER_DAY as u16 {
            return Err(ScheduleError::BadAt);
        }
        if before_min > BEFORE_MAX_MIN {
            return Err(ScheduleError::BadBefore);
        }
        Ok(Schedule { days: bits, at_min, before_min })
    }

    /// 요일 목록(ISO, 오름차순).
    pub fn days(&self) -> Vec<u8> {
        (1..=7u8).filter(|d| self.has_day(*d)).collect()
    }

    pub fn has_day(&self, iso: u8) -> bool {
        (1..=7).contains(&iso) && self.days & (1 << (iso - 1)) != 0
    }

    /// 시작 시각(자정부터의 분).
    pub fn at_min(&self) -> u16 {
        self.at_min
    }

    /// 몇 분 전에 알릴까.
    pub fn before_min(&self) -> u16 {
        self.before_min
    }

    /// 정규형 `param`(§3.2).
    pub fn to_param(&self) -> String {
        let days: Vec<String> = self.days().iter().map(u8::to_string).collect();
        format!("days={};at={};before={}", days.join(","), hhmm(self.at_min), self.before_min)
    }
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// `param` → 예약. 엄격하다(모듈 머리의 거부 목록). 요일 순서만 너그럽다(정규화 대상).
pub fn parse(param: &str) -> Result<Schedule, ScheduleError> {
    if param.is_empty() {
        return Err(ScheduleError::Empty);
    }
    if param.len() > PARAM_MAX_BYTES {
        return Err(ScheduleError::TooLong);
    }
    if !param.bytes().all(|b| b.is_ascii_digit() || b"dayst=,;:befor".contains(&b)) {
        return Err(ScheduleError::BadChar);
    }
    let parts: Vec<&str> = param.split(';').collect();
    let (days_s, at_s, before_s) = match parts.as_slice() {
        [d, a] => (d, a, None),
        [d, a, b] => (d, a, Some(b)),
        _ => return Err(ScheduleError::Shape),
    };
    let days_v = days_s.strip_prefix("days=").ok_or(ScheduleError::Shape)?;
    let at_v = at_s.strip_prefix("at=").ok_or(ScheduleError::Shape)?;
    let before_v = match before_s {
        None => None,
        Some(b) => Some(b.strip_prefix("before=").ok_or(ScheduleError::Shape)?),
    };

    let mut days = Vec::new();
    for d in days_v.split(',') {
        if d.len() != 1 || !digits(d) {
            return Err(ScheduleError::BadDays);
        }
        days.push(d.as_bytes()[0] - b'0');
    }

    let at_b = at_v.as_bytes();
    if at_b.len() != 5 || at_b[2] != b':' || !digits(&at_v[..2]) || !digits(&at_v[3..]) {
        return Err(ScheduleError::BadAt);
    }
    let (h, m): (u16, u16) = (
        at_v[..2].parse().map_err(|_| ScheduleError::BadAt)?,
        at_v[3..].parse().map_err(|_| ScheduleError::BadAt)?,
    );
    if h > 23 || m > 59 {
        return Err(ScheduleError::BadAt);
    }

    let before = match before_v {
        None => 0,
        Some(b) => {
            if !digits(b) || b.len() > 3 || (b.len() > 1 && b.starts_with('0')) {
                return Err(ScheduleError::BadBefore);
            }
            b.parse::<u16>().map_err(|_| ScheduleError::BadBefore)?
        }
    };
    Schedule::new(&days, h * 60 + m, before)
}

/// 받을 수 있는 `param` 이면 정규형, 아니면 `None`.
pub fn normalize(param: &str) -> Option<String> {
    parse(param).ok().map(|s| s.to_param())
}

// ---------------- 판정 ----------------

/// 판정 입력 한 개 — 어느 모드의 어느 예약.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScheduleEntry {
    pub preset_id: i64,
    pub schedule: Schedule,
}

/// 켜진 모드(일괄 최적화 제외 — F-18.9 수동 전용)의 예약을 모은다. DB 에 잘못된 `param` 이 있으면 그 항목만 건너뛴다
/// (읽기는 관대하게 — `store::triggers_from_json` 과 같은 방침).
pub fn entries_from_presets(presets: &[super::types::Preset]) -> Vec<ScheduleEntry> {
    use super::types::{PresetKind, TriggerKind};
    let mut out = Vec::new();
    for p in presets.iter().filter(|p| p.enabled && p.kind != PresetKind::Optimize) {
        for t in p.triggers.iter().filter(|t| t.kind == TriggerKind::Schedule) {
            if let Some(Ok(s)) = t.param.as_deref().map(parse) {
                let e = ScheduleEntry { preset_id: p.id, schedule: s };
                if !out.contains(&e) {
                    out.push(e);
                }
            }
        }
    }
    out
}

/// 낼 예약 하나.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fired {
    pub preset_id: i64,
    pub schedule: Schedule,
    /// 예약이 있는 날(그 날의 `at` 에 시작)
    pub date: LocalDate,
    /// 시작 시각 = `date` 의 `at`
    pub start: LocalDateTime,
    /// 알림 시각 = `start` − `before`
    pub alert_at: LocalDateTime,
    /// 알림 시각의 분보다 늦게 냈다(앱 시작·절전 해제 직후의 늦은 알림)
    pub late: bool,
}

impl Fired {
    /// 지금부터 시작까지 남은 분(올림, 0 이상, `before` 이하) — 카드 제목의 N.
    pub fn minutes_left(&self, now: LocalDateTime) -> u16 {
        let secs = self.start.local_seconds() - now.local_seconds();
        if secs <= 0 {
            return 0;
        }
        let m = (secs + 59) / 60;
        u16::try_from(m).unwrap_or(u16::MAX).min(self.schedule.before_min)
    }

    /// 카드 제목(03 F-15.1 `[R7 S3]`): "<모드 이름> — 예약 시각 N분 전", 남은 분이 0 이면 "<모드 이름> — 예약 시각입니다".
    /// 늦은 알림이면 N 은 `before` 가 아니라 실제로 남은 분이다.
    pub fn card_title(&self, mode_name: &str, now: LocalDateTime) -> String {
        card_title(mode_name, self.minutes_left(now))
    }
}

/// 카드 제목 모양(03 F-15.1 `[R7 S3]`) — 지금 언어(문구 표 `native.modes.schedule.*`).
pub fn card_title(mode_name: &str, minutes_left: u16) -> String {
    use crate::i18n::table::native_modes as n;
    if minutes_left == 0 {
        n::SCHEDULE_TITLE_NOW.now_with(&[("t", mode_name)])
    } else {
        n::SCHEDULE_TITLE.now_with(&[("t", mode_name), ("n", &minutes_left.to_string())])
    }
}

/// 순수 판정(§3.3): `prev < 알림 시각 <= now` 이고 `now < at + 60초` 인 예약. `prev = None` = 앱 시작 직후(왼쪽 끝 없음 →
/// 늦은 알림). 시계가 거꾸로 갔으면(`prev > now`) 빈 목록. 결과는 알림 시각·모드 번호 순.
///
/// 같은 (모드, 날짜, at) 을 한 번만 내는 것은 이 함수가 아니라 [`ScheduleTracker`] 의 기록이 맡는다.
pub fn due(entries: &[ScheduleEntry], prev: Option<LocalDateTime>, now: LocalDateTime) -> Vec<Fired> {
    let now_s = now.local_seconds();
    let prev_s = prev.map(LocalDateTime::local_seconds);
    let mut out = Vec::new();
    for e in entries {
        // `at` 이 (now − 60초, now + 120분] 안에 있어야 하므로 시작 날짜는 어제·오늘·내일 셋 중 하나다.
        for offset in -1..=1 {
            let Some(date) = now.date.add_days(offset) else { continue };
            if !e.schedule.has_day(date.weekday_iso()) {
                continue;
            }
            let start_s = date.day_number() * SEC_PER_DAY + i64::from(e.schedule.at_min) * 60;
            let alert_s = start_s - i64::from(e.schedule.before_min) * 60;
            if alert_s > now_s || now_s >= start_s + 60 || prev_s.is_some_and(|p| alert_s <= p) {
                continue;
            }
            let (Some(start), Some(alert_at)) =
                (LocalDateTime::from_local_seconds(start_s), LocalDateTime::from_local_seconds(alert_s))
            else {
                continue;
            };
            out.push(Fired { preset_id: e.preset_id, schedule: e.schedule, date, start, alert_at, late: now_s >= alert_s + 60 });
        }
    }
    out.sort_by_key(|f| (f.alert_at, f.preset_id, f.schedule));
    out
}

/// 한 번만 내기 기록 + 지난 판정 시각. 화면(앱)이 주기마다 [`poll`](Self::poll) 한다. 메모리에만 있다.
#[derive(Debug, Default)]
pub struct ScheduleTracker {
    prev: Option<LocalDateTime>,
    fired: BTreeSet<(i64, LocalDate, u16)>,
}

impl ScheduleTracker {
    pub fn new() -> ScheduleTracker {
        ScheduleTracker::default()
    }

    /// 이번 판정: [`due`] 중 아직 안 낸 (모드, 날짜, at) 만 내고 기록한다. `prev` 는 언제나 `now` 로 바뀐다(시계가 거꾸로 가도 —
    /// 그 뒤 같은 시각을 다시 지나도 기록이 막는다). 사흘 지난 기록은 버린다.
    pub fn poll(&mut self, entries: &[ScheduleEntry], now: LocalDateTime) -> Vec<Fired> {
        let out: Vec<Fired> = due(entries, self.prev, now)
            .into_iter()
            .filter(|f| self.fired.insert((f.preset_id, f.date, f.schedule.at_min)))
            .collect();
        self.prev = Some(now);
        if let Some(cut) = now.date.add_days(-3) {
            self.fired.retain(|(_, d, _)| *d >= cut);
        }
        out
    }

    /// 지난 판정 시각(없으면 아직 한 번도 안 함).
    pub fn prev(&self) -> Option<LocalDateTime> {
        self.prev
    }

    /// 기록된 (모드, 날짜, at) 수 — 시험·진단용.
    pub fn fired_count(&self) -> usize {
        self.fired.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_number_roundtrip_and_weekday() {
        let d = LocalDate::new(1970, 1, 1).unwrap();
        assert_eq!((d.day_number(), d.weekday_iso()), (0, 4));
        assert_eq!(LocalDate::new(2026, 11, 19).unwrap().weekday_iso(), 4, "2026-11-19 은 목요일");
        assert_eq!(LocalDate::new(2000, 2, 29).unwrap().weekday_iso(), 2);
        // 1601-01-01 ~ 30827-12-31(SYSTEMTIME 범위) 안에서 왕복, 밖이면 None
        let lo = LocalDate::new(1601, 1, 1).unwrap().day_number();
        let hi = LocalDate::new(30827, 12, 31).unwrap().day_number();
        for n in (lo..=hi).step_by(997).chain([lo, hi]) {
            let d = LocalDate::from_day_number(n).unwrap();
            assert_eq!(d.day_number(), n);
            assert_eq!(d.add_days(1).map(|x| x.day_number()), (n < hi).then_some(n + 1));
        }
        assert!(LocalDate::from_day_number(lo - 1).is_none());
        assert!(LocalDate::from_day_number(hi + 1).is_none());
        assert!(LocalDate::new(2025, 2, 29).is_none());
        assert!(LocalDate::new(2024, 2, 29).is_some());
    }

    #[test]
    fn canonical_param() {
        let s = parse("days=5,1,3;at=09:05").unwrap();
        assert_eq!(s.to_param(), "days=1,3,5;at=09:05;before=0");
        assert_eq!(parse(&s.to_param()).unwrap(), s);
    }
}
