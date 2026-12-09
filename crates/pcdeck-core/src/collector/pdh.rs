//! E1 계측 5종 — PDH(성능 카운터) 로 읽는다 (F-01.17, IF-10 E1 4행, U-35).
//!
//! 공식 문서 대조 (2026-11-06, `evidence` 는 sampler 문서 참조):
//! - `PdhAddEnglishCounterW`: 카운터를 **언어 중립(영어 이름)** 으로 추가한다. `PdhAddCounter` 의 경로는
//!   현지화돼야 해서 한국어 Windows 에서 영어 경로가 실패한다(함정) → 이 모듈은 영어 이름 API 만 쓴다.
//! - 비율 카운터(`Pages Input/sec`, `Bytes .../sec`)는 **두 번 이상 수집**해야 값이 나온다.
//!   그래서 [`PdhSession::collect`] 를 틱마다 부르고, 값은 직전 수집과의 사이 구간이다.
//! - 와일드카드 경로(`(*)`)는 추가 때 펼쳐지지 않고 `PdhGetFormattedCounterArrayW` 때 인스턴스가
//!   열거된다. 이 함수는 "필요한 크기 → 버퍼 확보 → 다시 호출" 2단계다(`PDH_MORE_DATA`).
//! - 값 형식은 `PDH_FMT_DOUBLE`. 항목의 `CStatus` 가 `VALID_DATA`(0)·`NEW_DATA`(1) 인 것만 쓴다.
//!
//! 못 읽는 값은 **`None`(DB NULL)** 이고 이유는 [`Unreadable`] 로 남는다 — 호출자가
//! `CapabilityStatus` → `capability_probe` 이벤트로 바꾼다 (AC-49).

use super::disk;
use super::os::{from_wide, wide};
use super::pdh_agg;
use crate::model::{CapabilityStatus, ProbeResult};
use windows::Win32::System::Performance::{
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_NO_INSTANCE, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W,
    PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PDH_NO_DATA, PdhAddEnglishCounterW, PdhCloseQuery,
    PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhGetFormattedCounterValue, PdhOpenQueryW,
};
use windows::core::PCWSTR;

pub const CAP_PAGE_INPUT: &str = "pdh_page_input";
pub const CAP_DISK_QUEUE: &str = "pdh_disk_queue";
pub const CAP_GPU_UTIL: &str = "pdh_gpu_util";
pub const CAP_NET_RECV: &str = "pdh_net_recv";
pub const CAP_NET_SENT: &str = "pdh_net_sent";
/// 능력 이름 5개 (순서 고정).
pub const CAPABILITIES: [&str; 5] = [CAP_PAGE_INPUT, CAP_DISK_QUEUE, CAP_GPU_UTIL, CAP_NET_RECV, CAP_NET_SENT];

/// 영어 카운터 경로 (S-10 행 18~21). 시험이 잘못된 경로를 넣어 실패를 만든다(AC-49).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdhPaths {
    pub page_input: String,
    pub disk_queue: String,
    pub gpu_util: String,
    pub net_recv: String,
    pub net_sent: String,
}

impl Default for PdhPaths {
    fn default() -> Self {
        PdhPaths {
            page_input: r"\Memory\Pages Input/sec".to_owned(),
            disk_queue: r"\PhysicalDisk(*)\Current Disk Queue Length".to_owned(),
            gpu_util: r"\GPU Engine(*)\Utilization Percentage".to_owned(),
            net_recv: r"\Network Interface(*)\Bytes Received/sec".to_owned(),
            net_sent: r"\Network Interface(*)\Bytes Sent/sec".to_owned(),
        }
    }
}

/// 값을 못 읽은 이유.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unreadable {
    /// `unavailable` = 이 PC 에 없거나 추가할 수 없음, `error` = 있는데 읽다가 실패
    pub result: ProbeResult,
    /// PDH 상태 값(부호 없는 32비트를 `i64` 로). 해당 없으면 `None`.
    pub code: Option<i64>,
}

impl Unreadable {
    fn unavailable(code: Option<u32>) -> Unreadable {
        Unreadable { result: ProbeResult::Unavailable, code: code.map(i64::from) }
    }

    fn error(code: Option<u32>) -> Unreadable {
        Unreadable { result: ProbeResult::Error, code: code.map(i64::from) }
    }
}

/// 값 또는 못 읽은 이유. `Ok` 는 "측정했다"(0 포함), `Err` 는 "측정하지 못했다".
pub type Probe<T> = Result<T, Unreadable>;

#[derive(Clone, Debug, PartialEq)]
pub struct PdhReadings {
    pub page_input: Probe<f64>,
    pub disk_queue: Probe<f64>,
    pub gpu_util: Probe<f64>,
    pub net_recv: Probe<i64>,
    pub net_sent: Probe<i64>,
}

impl PdhReadings {
    pub fn all_failed(why: Unreadable) -> PdhReadings {
        PdhReadings { page_input: Err(why), disk_queue: Err(why), gpu_util: Err(why), net_recv: Err(why), net_sent: Err(why) }
    }

    /// 5종의 능력 상태 (순서는 [`CAPABILITIES`]).
    pub fn statuses(&self) -> Vec<CapabilityStatus> {
        fn one<T>(cap: &str, p: &Probe<T>) -> CapabilityStatus {
            match p {
                Ok(_) => CapabilityStatus { capability: cap.to_owned(), result: ProbeResult::Ok, code: None },
                Err(u) => CapabilityStatus { capability: cap.to_owned(), result: u.result, code: u.code },
            }
        }
        vec![
            one(CAP_PAGE_INPUT, &self.page_input),
            one(CAP_DISK_QUEUE, &self.disk_queue),
            one(CAP_GPU_UTIL, &self.gpu_util),
            one(CAP_NET_RECV, &self.net_recv),
            one(CAP_NET_SENT, &self.net_sent),
        ]
    }
}

pub struct PdhSession {
    query: PDH_HQUERY,
    page_input: Probe<PDH_HCOUNTER>,
    disk_queue: Probe<PDH_HCOUNTER>,
    gpu_util: Probe<PDH_HCOUNTER>,
    net_recv: Probe<PDH_HCOUNTER>,
    net_sent: Probe<PDH_HCOUNTER>,
    /// 질의를 못 열었을 때 이유 (이 경우 위 다섯은 모두 `Err`).
    open_failure: Option<Unreadable>,
}

fn add(query: PDH_HQUERY, path: &str) -> Probe<PDH_HCOUNTER> {
    let w = wide(path);
    let mut counter = PDH_HCOUNTER::default();
    // SAFETY: w 는 NUL 로 끝나는 UTF-16, counter 는 유효한 출력 자리, query 는 열린 질의.
    let status = unsafe { PdhAddEnglishCounterW(query, PCWSTR(w.as_ptr()), 0, &mut counter) };
    if status == 0 { Ok(counter) } else { Err(Unreadable::unavailable(Some(status))) }
}

impl PdhSession {
    /// 질의를 열고 카운터 5개를 추가한다. 실패해도 세션은 만들어지고, 실패한 값은 읽을 때 `Err` 이다.
    pub fn open(paths: &PdhPaths) -> PdhSession {
        let mut query = PDH_HQUERY::default();
        // SAFETY: 데이터 원본 NULL = 실시간 현재 시스템, query 는 유효한 출력 자리.
        let status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) };
        if status != 0 {
            let why = Unreadable::unavailable(Some(status));
            return PdhSession {
                query: PDH_HQUERY::default(),
                page_input: Err(why),
                disk_queue: Err(why),
                gpu_util: Err(why),
                net_recv: Err(why),
                net_sent: Err(why),
                open_failure: Some(why),
            };
        }
        PdhSession {
            query,
            page_input: add(query, &paths.page_input),
            disk_queue: add(query, &paths.disk_queue),
            gpu_util: add(query, &paths.gpu_util),
            net_recv: add(query, &paths.net_recv),
            net_sent: add(query, &paths.net_sent),
            open_failure: None,
        }
    }

    /// 한 번 수집한다 (비율 카운터의 구간 경계). 실패하면 PDH 상태 값.
    pub fn collect(&self) -> Result<(), u32> {
        if self.open_failure.is_some() {
            return Ok(()); // 읽을 것이 없다 — 이유는 read 가 돌려준다
        }
        // SAFETY: query 는 열린 질의.
        let status = unsafe { PdhCollectQueryData(self.query) };
        if status == 0 { Ok(()) } else { Err(status) }
    }

    /// 마지막 두 수집 사이 구간의 값 5종. `hardware` = 물리 어댑터 이름(`pdh_agg::pdh_sanitize` 형).
    pub fn read(&self, drive_letter: Option<char>, hardware: &[String]) -> PdhReadings {
        if let Some(why) = self.open_failure {
            return PdhReadings::all_failed(why);
        }
        let page_input = self.page_input.and_then(read_scalar);
        let disk_queue = self.disk_queue.and_then(|c| {
            let items = read_array(c)?;
            let Some(letter) = drive_letter else {
                return Err(Unreadable::unavailable(None));
            };
            pdh_agg::disk_queue_for_drive(&items, letter).ok_or(Unreadable::unavailable(None))
        });
        let gpu_util = self.gpu_util.and_then(|c| {
            let items = read_array(c)?;
            pdh_agg::gpu_busiest_engine_percent(&items).ok_or(Unreadable::unavailable(None))
        });
        let recv_items = self.net_recv.and_then(read_array);
        let sent_items = self.net_sent.and_then(read_array);
        let net = |items: Probe<Vec<(String, f64)>>| -> Probe<i64> {
            let items = items?;
            let names: Vec<String> = items.iter().map(|(n, _)| n.clone()).collect();
            let chosen = pdh_agg::physical_network_instances(&names, hardware);
            pdh_agg::network_total(&items, &chosen).ok_or(Unreadable::unavailable(None))
        };
        PdhReadings { page_input, disk_queue, gpu_util, net_recv: net(recv_items), net_sent: net(sent_items) }
    }
}

impl Drop for PdhSession {
    fn drop(&mut self) {
        if self.open_failure.is_none() {
            // SAFETY: query 는 이 구조체가 연 질의이고 한 번만 닫는다.
            unsafe {
                let _ = PdhCloseQuery(self.query);
            }
        }
    }
}

fn read_scalar(counter: PDH_HCOUNTER) -> Probe<f64> {
    let mut value = PDH_FMT_COUNTERVALUE::default();
    // SAFETY: counter 는 열린 질의의 카운터, value 는 유효한 출력 자리.
    let status = unsafe { PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, None, &mut value) };
    if status != 0 {
        return Err(Unreadable::error(Some(status)));
    }
    if value.CStatus != PDH_CSTATUS_VALID_DATA && value.CStatus != PDH_CSTATUS_NEW_DATA {
        return Err(Unreadable::error(Some(value.CStatus)));
    }
    // SAFETY: PDH_FMT_DOUBLE 로 요청했으므로 doubleValue 가 유효한 변형이다.
    let d = unsafe { value.Anonymous.doubleValue };
    if d.is_finite() && d >= 0.0 { Ok(d) } else { Err(Unreadable::error(None)) }
}

/// 인스턴스별 값. 인스턴스가 하나도 없으면 빈 목록.
fn read_array(counter: PDH_HCOUNTER) -> Probe<Vec<(String, f64)>> {
    let (mut size, mut count) = (0u32, 0u32);
    // SAFETY: 크기 질의 호출 — 버퍼 없이 size/count 만 받는다.
    let status = unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, None) };
    if status == PDH_NO_DATA || status == PDH_CSTATUS_NO_INSTANCE {
        return Ok(Vec::new());
    }
    if status != PDH_MORE_DATA {
        // 성공(0)인데 크기 질의라면 인스턴스 0개, 그 밖은 오류
        return if status == 0 { Ok(Vec::new()) } else { Err(Unreadable::error(Some(status))) };
    }
    // 인스턴스가 호출 사이에 늘 수 있어 몇 번 다시 시도한다.
    for _ in 0..4 {
        // 항목 구조체는 8바이트 정렬이 필요하다 -> u64 버퍼
        let mut buf = vec![0u64; (size as usize).div_ceil(8).max(1)];
        let ptr = buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        // SAFETY: buf 는 size 바이트 이상이며 항목 정렬을 만족한다.
        let status = unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, Some(ptr)) };
        if status == PDH_MORE_DATA {
            continue;
        }
        if status != 0 {
            return Err(Unreadable::error(Some(status)));
        }
        let mut out = Vec::with_capacity(count as usize);
        // SAFETY: PDH 가 count 개의 항목을 buf 앞쪽에 채웠고, szName 은 같은 buf 안을 가리킨다.
        unsafe {
            for item in std::slice::from_raw_parts(ptr, count as usize) {
                if item.FmtValue.CStatus != PDH_CSTATUS_VALID_DATA && item.FmtValue.CStatus != PDH_CSTATUS_NEW_DATA {
                    continue;
                }
                if item.szName.is_null() {
                    continue;
                }
                let name = from_wide(item.szName.as_wide());
                out.push((name, item.FmtValue.Anonymous.doubleValue));
            }
        }
        return Ok(out);
    }
    Err(Unreadable::error(Some(PDH_MORE_DATA)))
}

/// 시스템 드라이브 문자 (질의 대상 인스턴스를 고를 때). 못 얻으면 `None`.
pub fn system_drive_letter() -> Option<char> {
    disk::system_drive().ok().and_then(|(_, l)| l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_paths_are_english_and_cover_five_counters() {
        let p = PdhPaths::default();
        assert!(p.page_input.starts_with(r"\Memory\"));
        assert!(p.disk_queue.contains("PhysicalDisk"));
        assert!(p.gpu_util.contains("GPU Engine"));
        assert!(p.net_recv.contains("Network Interface") && p.net_recv.contains("Received"));
        assert!(p.net_sent.contains("Sent"));
    }

    #[test]
    fn statuses_follow_probe_results() {
        let r = PdhReadings {
            page_input: Ok(0.0),
            disk_queue: Err(Unreadable::unavailable(Some(0xC000_0BB8))),
            gpu_util: Err(Unreadable::error(None)),
            net_recv: Ok(5),
            net_sent: Ok(6),
        };
        let s = r.statuses();
        assert_eq!(s.len(), 5);
        assert_eq!(s[0].capability, CAP_PAGE_INPUT);
        assert_eq!(s[0].result, ProbeResult::Ok);
        assert_eq!(s[1].result, ProbeResult::Unavailable);
        assert_eq!(s[1].code, Some(0xC000_0BB8));
        assert_eq!(s[2].result, ProbeResult::Error);
        assert_eq!(s[2].code, None);
        assert!(s.iter().all(|c| CAPABILITIES.contains(&c.capability.as_str())));
    }

    #[test]
    fn bad_path_fails_to_add_with_status_code() {
        let mut paths = PdhPaths::default();
        paths.page_input = r"\NoSuchObject(*)\NoSuchCounter".to_owned();
        let session = PdhSession::open(&paths);
        let why = session.page_input.expect_err("추가 실패여야 한다");
        assert_eq!(why.result, ProbeResult::Unavailable);
        assert!(why.code.is_some());
        // 나머지는 영향 없이 추가됨
        assert!(session.net_recv.is_ok());
    }

    #[test]
    fn real_session_reads_after_two_collects() {
        let session = PdhSession::open(&PdhPaths::default());
        session.collect().expect("첫 수집");
        std::thread::sleep(std::time::Duration::from_millis(1100));
        session.collect().expect("두 번째 수집");
        let (_, letter) = disk::system_drive().expect("drive");
        let r = session.read(letter, &[]);
        // 영어 이름 API 라 한국어 Windows 에서도 메모리 카운터는 읽혀야 한다
        let v = r.page_input.expect("Pages Input/sec");
        assert!(v >= 0.0);
    }
}
