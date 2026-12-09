//! 한 번의 수집 — 읽기 상태(CPU 이전 시각·PDH 질의·프로세스 CPU 기준)를 가진 [`Sampler`].
//!
//! 두 단계다.
//! - [`Sampler::tick`]: 5초마다. 메모리·디스크(막대용 값)를 읽고, CPU 구간을 닫고, PDH 를 한 번 수집한다
//!   (비율 카운터의 구간 경계). 가볍다.
//! - [`Sampler::full_sample`]: 표본 간격마다. 위 틱 값 + PDH 5종 값 + 프로세스 묶음으로 `resource_samples` 한
//!   행과 `process_snapshots` 묶음을 만든다.
//!
//! 값이 없는 칸은 `None` — 0 으로 채우지 않는다 (03 §4.1 "측정 실패"). `pagefile_used_bytes` 는 항상 `None`
//! 이다(pagefile 사용량 출처 미정). `active_run_id` 도 여기서는 `None` 이다 — 읽기(Windows)가 아니라 DB 의 모드
//! 실행 상태에서 오므로 표본을 쓰는 쪽([`super::runner`])이 쓰는 순간 채운다(R2-T4b D1).

use super::cpu::{self, SystemTimes};
use super::disk::{self, DiskReading};
use super::memory::{self, MemoryReading};
use super::netif;
use super::os::OsError;
use super::pdh::{PdhPaths, PdhReadings, PdhSession};
use super::power;
use super::processes::ProcessCollector;
use crate::model::{CapabilityStatus, ProcessSnapshot, ResourceSample};
use std::time::Instant;

/// 틱 한 번의 읽기.
#[derive(Clone, Debug)]
pub struct TickReading {
    pub ts_ms: i64,
    pub memory: Result<MemoryReading, OsError>,
    pub disk: Result<DiskReading, OsError>,
    /// 직전 틱과 이번 틱 사이 시스템 CPU 사용률. 첫 틱이거나 읽지 못하면 `None`.
    pub cpu_percent: Option<f64>,
    /// PDH 수집이 실패했으면 상태 값.
    pub pdh_collect_error: Option<u32>,
    /// 이 틱을 읽는 데 걸린 시간(마이크로초).
    pub micros: u64,
}

/// 표본 한 번의 결과.
#[derive(Clone, Debug)]
pub struct FullSample {
    pub sample: ResourceSample,
    /// 프로세스 목록을 못 만들었으면 `None` (이유는 `process_error`).
    pub processes: Option<ProcessSnapshot>,
    pub process_error: Option<OsError>,
    pub pdh: PdhReadings,
    /// PDH 5종의 능력 상태 — 호출자가 변화가 있을 때 `capability_probe` 로 남긴다.
    pub capabilities: Vec<CapabilityStatus>,
    /// 표본을 만드는 데 걸린 시간(마이크로초).
    pub micros: u64,
}

pub struct Sampler {
    pdh: PdhSession,
    drive_letter: Option<char>,
    prev_times: Option<SystemTimes>,
    procs: ProcessCollector,
    pdh_collect_error: Option<u32>,
}

impl Sampler {
    /// PDH 질의를 열고 첫 수집과 CPU 기준 시각을 잡는다(이후 한 틱 뒤부터 비율 값이 나온다).
    pub fn new(paths: &PdhPaths) -> Sampler {
        let pdh = PdhSession::open(paths);
        let pdh_collect_error = pdh.collect().err();
        Sampler {
            pdh,
            drive_letter: disk::system_drive().ok().and_then(|(_, l)| l),
            prev_times: cpu::read_system_times().ok(),
            procs: ProcessCollector::new(),
            pdh_collect_error,
        }
    }

    pub fn tick(&mut self) -> TickReading {
        let started = Instant::now();
        let ts_ms = crate::now_ms();
        let memory = memory::read_memory();
        let disk = disk::read_disk();
        let cpu_percent = match cpu::read_system_times() {
            Ok(cur) => {
                let pct = self.prev_times.and_then(|prev| cpu::cpu_percent(prev, cur));
                self.prev_times = Some(cur);
                pct
            }
            Err(_) => None,
        };
        self.pdh_collect_error = self.pdh.collect().err();
        TickReading {
            ts_ms,
            memory,
            disk,
            cpu_percent,
            pdh_collect_error: self.pdh_collect_error,
            micros: started.elapsed().as_micros() as u64,
        }
    }

    /// 틱 값에 PDH·프로세스를 더해 표본을 만든다. 메모리를 못 읽었으면(NOT NULL 칸이라 행을 못 만든다) 오류.
    pub fn full_sample(&mut self, tick: &TickReading) -> Result<FullSample, OsError> {
        let started = Instant::now();
        let mem = tick.memory?;
        let hardware = netif::hardware_adapter_names().unwrap_or_default();
        let pdh = self.pdh.read(self.drive_letter, &hardware);
        let (processes, process_error) = match self.procs.snapshot(tick.ts_ms) {
            Ok(s) => (Some(s), None),
            Err(e) => (None, Some(e)),
        };
        let disk = tick.disk.ok();
        let sample = ResourceSample {
            ts_ms: tick.ts_ms,
            commit_used_bytes: mem.commit_used_bytes,
            commit_limit_bytes: mem.commit_limit_bytes,
            avail_phys_bytes: mem.avail_phys_bytes,
            total_phys_bytes: mem.total_phys_bytes,
            pagefile_used_bytes: None,
            cpu_percent: tick.cpu_percent,
            disk_free_bytes: disk.map(|d| d.free_bytes),
            disk_total_bytes: disk.map(|d| d.total_bytes),
            on_battery: power::read_on_battery().ok().flatten(),
            active_run_id: None, // 쓰는 쪽(runner)이 DB 에서 채운다 — 머리말
            page_input_per_sec: pdh.page_input.ok(),
            disk_queue_length: pdh.disk_queue.ok(),
            gpu_util_percent: pdh.gpu_util.ok(),
            net_recv_bytes_per_sec: pdh.net_recv.ok(),
            net_sent_bytes_per_sec: pdh.net_sent.ok(),
        };
        let capabilities = pdh.statuses();
        Ok(FullSample { sample, processes, process_error, pdh, capabilities, micros: started.elapsed().as_micros() as u64 })
    }
}
