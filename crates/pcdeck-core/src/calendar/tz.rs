//! 시간대 변환 (SPEC-R7 S4 §4.6 "시간대") — Windows 에 든 ICU(`icu.dll`) 의 `ucal_*` C API.
//!
//! ## 왜 동적 적재인가 (보고 대상)
//! `windows` 크레이트 0.62.2 의 `Win32_Globalization` 바인딩은 `ucal_*` 를 **`icuin.dll`**(1703 의 옛 "i18n" 라이브러리)에 정적으로
//! 묶는다. learn.microsoft.com "International Components for Unicode (ICU)" 문서는 ① 1903 부터 `icu.dll`(합친 라이브러리)이 있고
//! ② "For Win32 apps to use ICU, they need to call CoInitializeEx first. On Windows 10 version 1903 and above, where the combined ICU
//! library (icu.dll/icu.lib) is available, you can omit the CoInitializeEx call by using the combined library" 라고 적는다. 정적 가져오기는
//! 그 DLL 이 없는 PC 에서 pcdeck 전체가 시작하지 못하게 만든다. 그래서 `LoadLibraryExW(시스템 폴더만)` + `GetProcAddress` 로
//! `icu.dll` 에서 찾는다(`protect/camera.rs` 와 같은 방식). 찾지 못하면 [`Zones::open`] 이 `None` — 그때 TZID·UTC 일정은
//! "해석하지 못함"(SPEC "ICU 가 없는 옛 Windows 는 지원 범위 밖").
//!
//! ## ICU 의미 (unicode-org ICU4C `ucal.h`·`icu::Calendar` 문서 대조 2026-11-19)
//! - `ucal_open(zoneID, len, locale, UCAL_GREGORIAN, &status)` — 그레고리력으로 연다(사용자 로캘의 달력 종류에 끌려가지 않게).
//!   **모르는 시간대 이름이어도 실패하지 않고 `Etc/Unknown`(GMT 처럼 동작)으로 열린다**(`UCAL_UNKNOWN_ZONE_ID` 문서) → 열기 전에
//!   `ucal_getCanonicalTimeZoneID` 로 판정한다: "neither a known system time zone ID nor a valid custom timezone ID" 면
//!   `U_ILLEGAL_ARGUMENT_ERROR`. 사용자 정의 ID(`GMT+09:00`)는 받는다(`isSystemID = false`).
//! - 월은 **0 부터**("Note: Calendar month is 0-based", `UCAL_JANUARY` = 0).
//! - `UErrorCode`: 0 = `U_ZERO_ERROR`, 음수 = 경고, 양수 = 실패(`U_FAILURE`).
//! - `ucal_setDateTime` 은 밀리초를 건드리지 않으므로 먼저 `ucal_clear` 한다(그다음 `ucal_getMillis`).
//! - 겹치는 벽시계 시각(가을 서머타임 끝): ICU 기본은 `UCAL_WALLTIME_LAST`. RFC 5545 §3.3.5 "If the local time described occurs
//!   more than once …, the DATE-TIME value refers to the first occurrence" → `UCAL_REPEATED_WALL_TIME = UCAL_WALLTIME_FIRST`.
//! - 없는 벽시계 시각(봄 서머타임 시작): RFC 5545 §3.3.5 "interpreted using the UTC offset before the gap" = ICU 의
//!   `UCAL_WALLTIME_LAST`("2:30 AM … resolved as 3:30 AM EDT") — 명시적으로 건다. 이 선택지는 너그러운(lenient, 기본) 달력에서만
//!   효과가 있다("This option is effective only when this calendar is lenient") — 너그러움을 끄지 않는다.
//! - UTC → 그 시간대 벽시계: `ucal_setMillis` → `ucal_get(UCAL_YEAR/MONTH/DATE/HOUR_OF_DAY/MINUTE/SECOND)`.
//!
//! "이 PC 의 현지 시간대" 는 주입 가능한 인자다([`Zones::open`] 의 `local_zone`). 운영은 [`system_zone_id`]
//! (`ucal_getDefaultTimeZone` — "determined initially by querying the host operating system"), 시험은 `Asia/Seoul`·
//! `America/New_York` 같은 고정 값.
//!
//! 이 모듈의 값은 메모리 밖으로 나가지 않는다. `UCalendar` 핸들은 만든 스레드에서만 쓴다(`Zones` 는 `Send` 가 아니다).

use crate::modes::schedule::{LocalDate, LocalDateTime};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::OnceLock;
use windows::Win32::Globalization::{
    UCAL_DATE, UCAL_GREGORIAN, UCAL_HOUR_OF_DAY, UCAL_MINUTE, UCAL_MONTH, UCAL_REPEATED_WALL_TIME, UCAL_SECOND,
    UCAL_SKIPPED_WALL_TIME, UCAL_WALLTIME_FIRST, UCAL_WALLTIME_LAST, UCAL_YEAR,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{s, w};

/// 시간대 이름 길이 상한(UTF-16 단위). IANA 이름은 30자 안팎.
pub const MAX_ZONE_ID: usize = 64;
/// 열어 둘 달력 수 상한(해석기의 시간대 이름 표 64개 + 여유 — 그 밖은 열고 바로 닫는다).
const CACHE_MAX: usize = 80;
/// 1970 이후 밀리초가 이 범위 밖이면 변환하지 않는다(1601~9999 년 안).
const MS_MIN: f64 = -11_644_473_600_000.0;
const MS_MAX: f64 = 253_402_300_799_000.0;

type UCal = *mut c_void;
type OpenFn = unsafe extern "C" fn(*const u16, i32, *const u8, i32, *mut i32) -> UCal;
type CloseFn = unsafe extern "C" fn(UCal);
type ClearFn = unsafe extern "C" fn(UCal);
type SetAttrFn = unsafe extern "C" fn(UCal, i32, i32);
type SetDateTimeFn = unsafe extern "C" fn(UCal, i32, i32, i32, i32, i32, i32, *mut i32);
type GetMillisFn = unsafe extern "C" fn(UCal, *mut i32) -> f64;
type SetMillisFn = unsafe extern "C" fn(UCal, f64, *mut i32);
type GetFn = unsafe extern "C" fn(UCal, i32, *mut i32) -> i32;
type CanonicalFn = unsafe extern "C" fn(*const u16, i32, *mut u16, i32, *mut i8, *mut i32) -> i32;
type DefaultZoneFn = unsafe extern "C" fn(*mut u16, i32, *mut i32) -> i32;
type WindowsIdFn = unsafe extern "C" fn(*const u16, i32, *const u8, *mut u16, i32, *mut i32) -> i32;

struct IcuFns {
    open: OpenFn,
    close: CloseFn,
    clear: ClearFn,
    set_attr: SetAttrFn,
    set_date_time: SetDateTimeFn,
    get_millis: GetMillisFn,
    set_millis: SetMillisFn,
    get: GetFn,
    canonical: CanonicalFn,
    default_zone: DefaultZoneFn,
    /// `ucal_getHostTimeZone`(ICU 65+ — 옛 icu.dll 에는 없을 수 있어 없어도 나머지는 쓴다)
    host_zone: Option<DefaultZoneFn>,
    /// `ucal_getTimeZoneIDForWindowsID`(ICU 52+) — `host_zone` 이 없을 때 Windows 시간대 키 이름을 IANA 이름으로
    windows_id: Option<WindowsIdFn>,
}

fn load_fns() -> Option<IcuFns> {
    // SAFETY: 시스템 폴더에서만 찾는다(DLL 바꿔치기 방지). 실패는 None. 모듈은 프로세스 끝까지 둔다(FreeLibrary 안 함).
    let module = unsafe { LoadLibraryExW(w!("icu.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.ok()?;
    // SAFETY: 유효한 모듈, NUL 로 끝나는 이름. 서명은 ICU4C ucal.h 그대로(C 호출 규약 — x64 는 하나뿐):
    // UCalendar* ucal_open(const UChar*, int32_t, const char*, UCalendarType, UErrorCode*) · void ucal_close(UCalendar*) ·
    // void ucal_clear(UCalendar*) · void ucal_setAttribute(UCalendar*, UCalendarAttribute, int32_t) ·
    // void ucal_setDateTime(UCalendar*, int32_t ×6, UErrorCode*) · UDate ucal_getMillis(const UCalendar*, UErrorCode*) ·
    // void ucal_setMillis(UCalendar*, UDate, UErrorCode*) · int32_t ucal_get(const UCalendar*, UCalendarDateFields, UErrorCode*) ·
    // int32_t ucal_getCanonicalTimeZoneID(const UChar*, int32_t, UChar*, int32_t, UBool*, UErrorCode*) ·
    // int32_t ucal_getDefaultTimeZone(UChar*, int32_t, UErrorCode*). UDate = double, UBool = int8_t, 열거형 = int.
    unsafe {
        let p = |name| GetProcAddress(module, name);
        Some(IcuFns {
            open: std::mem::transmute::<unsafe extern "system" fn() -> isize, OpenFn>(p(s!("ucal_open"))?),
            close: std::mem::transmute::<unsafe extern "system" fn() -> isize, CloseFn>(p(s!("ucal_close"))?),
            clear: std::mem::transmute::<unsafe extern "system" fn() -> isize, ClearFn>(p(s!("ucal_clear"))?),
            set_attr: std::mem::transmute::<unsafe extern "system" fn() -> isize, SetAttrFn>(p(s!("ucal_setAttribute"))?),
            set_date_time: std::mem::transmute::<unsafe extern "system" fn() -> isize, SetDateTimeFn>(p(s!("ucal_setDateTime"))?),
            get_millis: std::mem::transmute::<unsafe extern "system" fn() -> isize, GetMillisFn>(p(s!("ucal_getMillis"))?),
            set_millis: std::mem::transmute::<unsafe extern "system" fn() -> isize, SetMillisFn>(p(s!("ucal_setMillis"))?),
            get: std::mem::transmute::<unsafe extern "system" fn() -> isize, GetFn>(p(s!("ucal_get"))?),
            canonical: std::mem::transmute::<unsafe extern "system" fn() -> isize, CanonicalFn>(p(s!(
                "ucal_getCanonicalTimeZoneID"
            ))?),
            default_zone: std::mem::transmute::<unsafe extern "system" fn() -> isize, DefaultZoneFn>(p(s!(
                "ucal_getDefaultTimeZone"
            ))?),
            // int32_t ucal_getHostTimeZone(UChar*, int32_t, UErrorCode*) ·
            // int32_t ucal_getTimeZoneIDForWindowsID(const UChar*, int32_t, const char*, UChar*, int32_t, UErrorCode*)
            host_zone: p(s!("ucal_getHostTimeZone"))
                .map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, DefaultZoneFn>(f)),
            windows_id: p(s!("ucal_getTimeZoneIDForWindowsID"))
                .map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, WindowsIdFn>(f)),
        })
    }
}

/// `icu.dll` 함수 표(프로세스당 한 번 찾는다). 없으면 `None`.
fn icu() -> Option<&'static IcuFns> {
    static FNS: OnceLock<Option<IcuFns>> = OnceLock::new();
    FNS.get_or_init(load_fns).as_ref()
}

/// 이 PC 에서 ICU 를 쓸 수 있는가.
pub fn available() -> bool {
    icu().is_some()
}

fn failed(status: i32) -> bool {
    status > 0
}

/// 시간대 이름 모양(ASCII 인쇄 가능 문자, 1~64자, 공백·따옴표 없음) — ICU 에 넘기기 전 거르기.
pub(crate) fn zone_shape_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ZONE_ID && id.bytes().all(|b| b.is_ascii_graphic() && b != b'"' && b != b'\\')
}

/// ICU 가 아는 시간대 이름인가(시스템 ID 또는 올바른 사용자 정의 ID — `ucal_getCanonicalTimeZoneID`).
pub fn known_zone(id: &str) -> bool {
    let Some(f) = icu() else { return false };
    if !zone_shape_ok(id) {
        return false;
    }
    let wide: Vec<u16> = id.encode_utf16().collect();
    let mut out = [0u16; 128];
    let mut is_system: i8 = 0;
    let mut status: i32 = 0;
    // SAFETY: wide 는 len 개의 UTF-16, out 은 128 칸, 출력 자리는 지역 변수.
    let n = unsafe { (f.canonical)(wide.as_ptr(), wide.len() as i32, out.as_mut_ptr(), out.len() as i32, &mut is_system, &mut status) };
    !failed(status) && n > 0
}

/// 이 PC 의 현지 시간대 이름(`ucal_getDefaultTimeZone`). ICU 가 없거나 판정이 `Etc/Unknown` 이면 `None`.
pub fn system_zone_id() -> Option<String> {
    let f = icu()?;
    let mut out = [0u16; 128];
    let mut status: i32 = 0;
    // SAFETY: out 은 128 칸, status 는 출력 자리.
    let n = unsafe { (f.default_zone)(out.as_mut_ptr(), out.len() as i32, &mut status) };
    zone_out(&out, n, status)
}

/// 이 PC 의 **지금** 시간대 이름 — ICU 기본 시간대(프로세스 안에 처음 값으로 남는다)를 거치지 않고 OS 에 다시 묻는다(R-045 #9:
/// 앱이 켜진 채 시간대를 바꿨는지 알아내는 데 쓴다). `ucal_getHostTimeZone`("detected from the current host system configuration by
/// querying the host operating system … does not depend on or update the default time zone")이 있으면 그것, 없으면
/// `GetDynamicTimeZoneInformation` 의 시간대 키 이름(예: "Korea Standard Time")을 `ucal_getTimeZoneIDForWindowsID`(지역 지정 없음 = 대표
/// 이름)로 바꾼다. 알 수 없으면 `None`.
pub fn host_zone_id() -> Option<String> {
    let f = icu()?;
    let from_host = f.host_zone.and_then(|host| {
        let mut out = [0u16; 128];
        let mut status: i32 = 0;
        // SAFETY: out 은 128 칸, status 는 출력 자리. 서명은 ucal.h 그대로.
        let n = unsafe { host(out.as_mut_ptr(), out.len() as i32, &mut status) };
        zone_out(&out, n, status)
    });
    from_host.or_else(|| windows_zone_id(f))
}

fn windows_zone_id(f: &IcuFns) -> Option<String> {
    use windows::Win32::System::Time::{DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation};
    let to_iana = f.windows_id?;
    let mut tzi = DYNAMIC_TIME_ZONE_INFORMATION::default();
    // SAFETY: 출력 구조체 하나를 채운다. 실패 = TIME_ZONE_ID_INVALID(0xFFFFFFFF).
    if unsafe { GetDynamicTimeZoneInformation(&mut tzi) } == u32::MAX {
        return None;
    }
    let key = &tzi.TimeZoneKeyName;
    let len = key.iter().position(|&c| c == 0).unwrap_or(key.len());
    if len == 0 {
        return None;
    }
    let mut out = [0u16; 128];
    let mut status: i32 = 0;
    // SAFETY: key 는 len 개의 UTF-16(길이를 준다), 지역은 NULL(지정 없음), out 은 128 칸.
    let n = unsafe { to_iana(key.as_ptr(), len as i32, std::ptr::null(), out.as_mut_ptr(), out.len() as i32, &mut status) };
    zone_out(&out, n, status)
}

/// ICU 가 채운 시간대 이름 출력 → 알려진 이름(`Etc/Unknown`·빈 값·잘린 값·모르는 이름은 `None`).
fn zone_out(out: &[u16], n: i32, status: i32) -> Option<String> {
    if failed(status) || n <= 0 || n as usize >= out.len() {
        return None;
    }
    let id = String::from_utf16(&out[..n as usize]).ok()?;
    (id != "Etc/Unknown" && known_zone(&id)).then_some(id)
}

/// 열린 ICU 달력 하나 — drop 에서 `ucal_close`.
struct Cal {
    f: &'static IcuFns,
    h: UCal,
}

impl Cal {
    fn open(f: &'static IcuFns, id: &str) -> Option<Cal> {
        let wide: Vec<u16> = id.encode_utf16().collect();
        let mut status: i32 = 0;
        // SAFETY: wide 는 len 개의 UTF-16(NUL 불필요 — 길이를 준다), 로캘은 NUL 로 끝나는 빈 문자열(루트), 그레고리력.
        let h = unsafe { (f.open)(wide.as_ptr(), wide.len() as i32, b"\0".as_ptr(), UCAL_GREGORIAN.0, &mut status) };
        if h.is_null() {
            return None;
        }
        let cal = Cal { f, h };
        if failed(status) {
            return None; // drop 이 닫는다
        }
        // SAFETY: h 는 방금 연 달력. 겹치는 시각 = 처음, 없는 시각 = 틈 앞의 오프셋(모듈 머리).
        unsafe {
            (f.set_attr)(h, UCAL_REPEATED_WALL_TIME.0, UCAL_WALLTIME_FIRST.0);
            (f.set_attr)(h, UCAL_SKIPPED_WALL_TIME.0, UCAL_WALLTIME_LAST.0);
        }
        Some(cal)
    }

    fn wall_to_utc(&self, t: LocalDateTime) -> Option<i64> {
        let mut status: i32 = 0;
        // SAFETY: h 는 열린 달력. 월은 0 부터. clear 로 밀리초 등 남은 필드를 지운 뒤 설정한다.
        let ms = unsafe {
            (self.f.clear)(self.h);
            (self.f.set_date_time)(
                self.h,
                t.date().year(),
                i32::from(t.date().month()) - 1,
                i32::from(t.date().day()),
                i32::from(t.hour()),
                i32::from(t.minute()),
                i32::from(t.second()),
                &mut status,
            );
            if failed(status) {
                return None;
            }
            (self.f.get_millis)(self.h, &mut status)
        };
        if failed(status) || !ms.is_finite() || !(MS_MIN..=MS_MAX).contains(&ms) {
            return None;
        }
        Some(ms as i64)
    }

    fn utc_to_wall(&self, ms: i64) -> Option<LocalDateTime> {
        let msf = ms as f64;
        if !(MS_MIN..=MS_MAX).contains(&msf) {
            return None;
        }
        let mut status: i32 = 0;
        // SAFETY: h 는 열린 달력, 출력은 정수 필드.
        let (y, mo, d, h, mi, s) = unsafe {
            (self.f.set_millis)(self.h, msf, &mut status);
            let g = |field: i32, st: &mut i32| (self.f.get)(self.h, field, st);
            let y = g(UCAL_YEAR.0, &mut status);
            let mo = g(UCAL_MONTH.0, &mut status);
            let d = g(UCAL_DATE.0, &mut status);
            let h = g(UCAL_HOUR_OF_DAY.0, &mut status);
            let mi = g(UCAL_MINUTE.0, &mut status);
            let s = g(UCAL_SECOND.0, &mut status);
            (y, mo, d, h, mi, s)
        };
        if failed(status) {
            return None;
        }
        LocalDateTime::new(
            LocalDate::new(y, u8::try_from(mo + 1).ok()?, u8::try_from(d).ok()?)?,
            u8::try_from(h).ok()?,
            u8::try_from(mi).ok()?,
            u8::try_from(s).ok()?,
        )
    }
}

impl Drop for Cal {
    fn drop(&mut self) {
        // SAFETY: ucal_open 이 준 달력을 한 번 닫는다.
        unsafe { (self.f.close)(self.h) };
    }
}

/// 한 번의 해석(또는 작업 스레드 하나)이 쓰는 시간대 변환기. 달력을 이름별로 열어 둔다(최대 64개).
/// 모르는 이름은 "모름" 으로 기억한다(다시 묻지 않음).
pub struct Zones {
    f: &'static IcuFns,
    local_id: String,
    local: Cal,
    cache: HashMap<String, Option<Cal>>,
}

impl std::fmt::Debug for Zones {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Zones").field("local", &self.local_id).field("cached", &self.cache.len()).finish()
    }
}

impl Zones {
    /// `local_zone` = 이 PC 의 현지 시간대 이름(운영 [`system_zone_id`], 시험은 고정 값). ICU 가 없거나 그 이름을 모르면 `None`.
    pub fn open(local_zone: &str) -> Option<Zones> {
        let f = icu()?;
        if !known_zone(local_zone) {
            return None;
        }
        let local = Cal::open(f, local_zone)?;
        Some(Zones { f, local_id: local_zone.to_owned(), local, cache: HashMap::new() })
    }

    /// 운영: 이 PC 의 시간대로 연다.
    pub fn system() -> Option<Zones> {
        Zones::open(&system_zone_id()?)
    }

    /// 운영 첫 열기(R-045 #9): OS 에 지금 묻은 이름 `host`([`host_zone_id`])로 연다 — 바뀜 비교 기준이 실제로 연 시간대와 같아야
    /// 하므로. 이름이 없거나 열지 못할 때만 ICU 기본 시간대([`Zones::system`])로 연다. 비교 기준은 언제나 결과의 [`Zones::local_zone`].
    pub fn open_host(host: Option<&str>) -> Option<Zones> {
        host.and_then(Zones::open).or_else(Zones::system)
    }

    pub fn local_zone(&self) -> &str {
        &self.local_id
    }

    fn with_zone<T>(&mut self, id: &str, op: impl FnOnce(&Cal) -> Option<T>) -> Option<T> {
        if id == self.local_id {
            return op(&self.local);
        }
        if let Some(entry) = self.cache.get(id) {
            return entry.as_ref().and_then(op);
        }
        let cal = if known_zone(id) { Cal::open(self.f, id) } else { None };
        if self.cache.len() < CACHE_MAX {
            let r = cal.as_ref().and_then(op);
            self.cache.insert(id.to_owned(), cal);
            r
        } else {
            cal.as_ref().and_then(op)
        }
    }

    /// 그 시간대가 알려진 이름인가.
    pub fn knows(&mut self, id: &str) -> bool {
        self.with_zone(id, |_| Some(())).is_some()
    }

    /// 시간대 `id` 의 벽시계 시각 → UTC 밀리초. 모르는 이름이면 `None`.
    pub fn wall_to_utc(&mut self, id: &str, t: LocalDateTime) -> Option<i64> {
        self.with_zone(id, |c| c.wall_to_utc(t))
    }

    /// UTC 밀리초 → 시간대 `id` 의 벽시계 시각.
    pub fn utc_to_wall(&mut self, id: &str, ms: i64) -> Option<LocalDateTime> {
        self.with_zone(id, |c| c.utc_to_wall(ms))
    }

    /// 이 PC 현지 벽시계 → UTC.
    pub fn local_to_utc(&mut self, t: LocalDateTime) -> Option<i64> {
        self.local.wall_to_utc(t)
    }

    /// UTC → 이 PC 현지 벽시계.
    pub fn utc_to_local(&mut self, ms: i64) -> Option<LocalDateTime> {
        self.local.utc_to_wall(ms)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn dt(y: i32, mo: u8, d: u8, h: u8, mi: u8) -> LocalDateTime {
        LocalDateTime::ymd_hms(y, mo, d, h, mi, 0).unwrap()
    }

    #[test]
    fn icu_is_loadable_and_converts() {
        assert!(available(), "icu.dll 의 ucal_* 를 찾을 수 있어야 함(Windows 10 1903+)");
        let mut z = Zones::open("Asia/Seoul").unwrap();
        // 2026-11-19 10:00 KST = 01:00Z
        let ms = z.wall_to_utc("Asia/Seoul", dt(2026, 11, 19, 10, 0)).unwrap();
        assert_eq!(ms, 1_795_050_000_000);
        assert_eq!(z.utc_to_local(ms).unwrap(), dt(2026, 11, 19, 10, 0));
        assert_eq!(z.utc_to_wall("UTC", ms).unwrap(), dt(2026, 11, 19, 1, 0));
    }

    /// R-045 #9: OS 에 다시 묻는 지금 시간대 — 두 경로(ICU 호스트 탐지·Windows 키 이름 변환) 모두 이 PC 에서 알려진 이름을 내고,
    /// 시간대를 바꾸지 않은 지금은 같은 시각을 같은 현지 시각으로 바꾼다(ICU 기본 시간대와 같은 시간대).
    #[test]
    fn host_zone_is_detected_both_ways_and_agrees_with_the_default() {
        let f = icu().unwrap();
        let host = host_zone_id().expect("지금 시간대");
        assert!(known_zone(&host), "{host}");
        let via_windows = windows_zone_id(f).expect("Windows 시간대 키 이름 → IANA");
        assert!(known_zone(&via_windows), "{via_windows}");
        let default = system_zone_id().expect("ICU 기본 시간대");
        let ms = 1_795_050_000_000;
        for id in [&host, &via_windows] {
            let mut a = Zones::open(id).unwrap();
            let mut b = Zones::open(&default).unwrap();
            assert_eq!(a.utc_to_local(ms), b.utc_to_local(ms), "{id} vs {default}");
            assert_eq!(a.utc_to_local(ms + 182 * 86_400_000), b.utc_to_local(ms + 182 * 86_400_000), "{id} vs {default}(반년 뒤 서머타임)");
        }
    }

    /// R-045 #9 후속: 첫 열기는 OS 에 지금 묻은 이름으로 연다(ICU 기본 시간대가 그와 달라도). 이름이 없거나 모르는 이름일 때만
    /// 기본 시간대로 연다 — 어느 쪽이든 바뀜 비교 기준은 실제로 연 시간대(`local_zone`).
    #[test]
    fn open_host_uses_the_asked_zone_and_falls_back_to_the_default() {
        let default = system_zone_id().expect("ICU 기본 시간대");
        // 기본 시간대와 다른 이름을 고른다
        let other = if default == "America/New_York" { "Europe/Berlin" } else { "America/New_York" };
        let z = Zones::open_host(Some(other)).expect("열림");
        assert_eq!(z.local_zone(), other, "기본 시간대({default})가 아니라 물어본 이름으로 연다");
        for host in [None, Some("Mars/Olympus_Mons")] {
            let z = Zones::open_host(host).expect("기본으로 열림");
            assert_eq!(z.local_zone(), default, "{host:?}");
        }
    }

    #[test]
    fn unknown_zone_is_rejected_not_gmt() {
        assert!(!known_zone("Mars/Olympus_Mons"));
        assert!(!known_zone("Korea Standard Time"));
        assert!(!known_zone(""));
        assert!(known_zone("America/New_York"));
        let mut z = Zones::open("UTC").unwrap();
        assert_eq!(z.wall_to_utc("Mars/Olympus_Mons", dt(2026, 1, 1, 0, 0)), None);
        assert!(Zones::open("Nowhere/Else").is_none());
    }

    #[test]
    fn dst_gap_and_overlap_follow_rfc5545() {
        let mut z = Zones::open("America/New_York").unwrap();
        // 2026-03-08 02:30 은 없다 → 틈 앞 오프셋(-5) = 07:30Z = 03:30 EDT
        let gap = z.wall_to_utc("America/New_York", dt(2026, 3, 8, 2, 30)).unwrap();
        assert_eq!(z.utc_to_wall("UTC", gap).unwrap(), dt(2026, 3, 8, 7, 30));
        // 2026-11-01 01:30 은 두 번 → 처음(EDT, -4) = 05:30Z
        let rep = z.wall_to_utc("America/New_York", dt(2026, 11, 1, 1, 30)).unwrap();
        assert_eq!(z.utc_to_wall("UTC", rep).unwrap(), dt(2026, 11, 1, 5, 30));
    }
}
