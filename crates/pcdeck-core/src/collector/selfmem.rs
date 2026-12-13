//! pcdeck 자신 + 자식 프로세스 메모리 (`app_self_samples`, AC-30, F-00.9).
//!
//! 상한 B(100 MiB)에 견주는 값은 **Private 작업 집합**(`private_working_set_bytes`)이다: 프로세스 트리
//! (코어 + 대시보드 웹뷰 등 자식·손자)의 작업 집합 중 **공유 페이지가 아닌 것**만 센다. 방법은
//! `QueryWorkingSet` — `PSAPI_WORKING_SET_BLOCK` 의 `Shared` 비트(비트 8)가 0 인 항목 수 × 4096.
//! (측정 하네스 `spikes/harness/winproc.py` 와 같은 방식 — 04 §3 의 "둘이 10% 넘게 다르면 이쪽을 고친다".)
//! `QueryWorkingSet` 은 읽기 전용이다. **자기 작업 집합을 줄이는 호출은 없다** (F-00.1 ③).
//!
//! 트리 판정 (하네스 `proctree.py` 와 같은 규칙):
//! - 자식 = `th32ParentProcessID` 가 멤버인 프로세스. 부모 번호가 재사용돼 자식의 생성 시각이 부모보다
//!   이르면 부모 관계를 버린다.
//! - 부모가 먼저 끝나 고아가 된 이전 멤버(웹뷰 잔여 프로세스)는 같은 번호·같은 생성 시각이면 계속 센다.
//!   그때 생성 시각을 못 읽은 이전 멤버는 번호만으로 이어받지 않는다(번호 재사용 시 남의 트리를 셀 수 있다).

use super::cpu;
use super::cpu_track::{CpuTracker, percent_of_all_cpus};
use super::os::{OsError, OwnedHandle, filetime_u64, unix_ms_to_filetime, win32_code};
use super::processes::{self, RawProcess};
use crate::model::AppSelfSample;
use std::collections::{HashMap, HashSet};
use std::time::Instant;
use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX, QueryWorkingSet};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetProcessHandleCount, GetProcessTimes, OpenProcess, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};

const PAGE_SIZE: u64 = 4096;
/// `PSAPI_WORKING_SET_BLOCK` 에서 `Shared` 비트 위치 (Protection:5, ShareCount:3, Shared:1).
const SHARED_BIT: u32 = 8;
const ERROR_BAD_LENGTH: i64 = 24;
/// 한 프로세스의 작업 집합 항목 수 상한 (1600만 = 64 GiB). 넘으면 못 읽은 것으로 친다.
const MAX_WS_ENTRIES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeProc {
    pub pid: u32,
    pub ppid: u32,
}

/// 트리 멤버 (번호, 생성 시각).
pub type Members = Vec<(u32, Option<u64>)>;

/// 루트와 그 자손(+ 아직 살아 있는 이전 고아 멤버)을 구한다 — 순수 로직.
/// `created_of(pid)` = 생성 시각(못 읽으면 `None`). 이전 멤버는 `known`(번호 -> 그때 생성 시각).
pub fn tree_members(
    root_pid: u32,
    procs: &[TreeProc],
    known: &HashMap<u32, Option<u64>>,
    created_of: &mut dyn FnMut(u32) -> Option<u64>,
) -> Members {
    let present: HashSet<u32> = procs.iter().map(|p| p.pid).collect();
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for p in procs {
        if p.pid != p.ppid {
            children.entry(p.ppid).or_default().push(p.pid);
        }
    }
    let mut created_cache: HashMap<u32, Option<u64>> = HashMap::new();
    let mut created = |pid: u32, f: &mut dyn FnMut(u32) -> Option<u64>| -> Option<u64> {
        *created_cache.entry(pid).or_insert_with(|| f(pid))
    };

    let mut queue: Vec<u32> = Vec::new();
    if present.contains(&root_pid) {
        queue.push(root_pid);
    }
    for (&pid, &old_created) in known {
        if pid == root_pid || !present.contains(&pid) {
            continue;
        }
        // 생성 시각을 몰랐던 이전 멤버는 번호만으로 이어받지 않는다 — 번호가 재사용됐으면 남의 트리를 센다.
        // 정말 우리 자식이면 아래 부모 관계로 다시 들어온다(고아면 이번 표본에서 빠진다 — 덜 세는 쪽이 안전).
        if old_created.is_some() && created(pid, created_of) == old_created {
            queue.push(pid);
        }
    }
    let mut members: HashMap<u32, Option<u64>> = HashMap::new();
    while let Some(pid) = queue.pop() {
        if pid == 0 || members.contains_key(&pid) {
            continue;
        }
        let parent_created = created(pid, created_of);
        members.insert(pid, parent_created);
        for &child in children.get(&pid).map(Vec::as_slice).unwrap_or(&[]) {
            let child_created = created(child, created_of);
            if let (Some(cp), Some(cc)) = (parent_created, child_created)
                && cc < cp
            {
                continue; // 부모 번호 재사용 — 거짓 부모 관계
            }
            queue.push(child);
        }
    }
    let mut out: Members = members.into_iter().collect();
    out.sort_by_key(|(pid, _)| *pid);
    out
}

/// 작업 집합 항목 목록(`NumberOfEntries` 다음의 블록들)에서 Private 페이지 수.
pub fn count_private_pages(blocks: &[usize]) -> u64 {
    blocks.iter().filter(|&&w| (w >> SHARED_BIT) & 1 == 0).count() as u64
}

struct Measure {
    private_usage: u64,
    private_ws: Option<u64>,
    cpu_100ns: u64,
    created: Option<u64>,
    handles: Option<u32>,
}

fn process_times(h: HANDLE) -> (Option<u64>, u64) {
    let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: 네 FILETIME 은 유효한 출력 자리, h 는 유효한 핸들.
    match unsafe { GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u) } {
        Ok(()) => (Some(filetime_u64(c)), filetime_u64(k).saturating_add(filetime_u64(u))),
        Err(_) => (None, 0),
    }
}

/// 핸들이 `QUERY_INFORMATION | VM_READ`(또는 자기 자신의 가짜 핸들)일 때 Private 작업 집합 바이트.
fn private_ws_bytes(h: HANDLE, working_set_hint: u64) -> Option<u64> {
    let mut entries = ((working_set_hint / PAGE_SIZE) as usize).saturating_add(2048).max(4096);
    for _ in 0..6 {
        if entries > MAX_WS_ENTRIES {
            return None;
        }
        // buf[0] = NumberOfEntries, 그 뒤 PSAPI_WORKING_SET_BLOCK (usize 크기)
        let mut buf = vec![0usize; entries + 1];
        let cb = u32::try_from(buf.len() * std::mem::size_of::<usize>()).ok()?;
        // SAFETY: buf 는 cb 바이트의 쓰기 가능한 버퍼.
        match unsafe { QueryWorkingSet(h, buf.as_mut_ptr().cast(), cb) } {
            Ok(()) => {
                let n = buf[0].min(entries);
                return Some(count_private_pages(&buf[1..=n]) * PAGE_SIZE);
            }
            Err(e) => {
                if win32_code(e.code().0 as u32) != ERROR_BAD_LENGTH {
                    return None;
                }
                // 작업 집합이 호출 사이에 커졌다: 필요한 수가 buf[0] 에 들어온다 -> 키워서 다시
                entries = buf[0].max(entries).saturating_mul(5) / 4 + 1024;
            }
        }
    }
    None
}

fn measure(h: HANDLE, want_private_ws: bool) -> Option<Measure> {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    // SAFETY: EX 는 PROCESS_MEMORY_COUNTERS 로 시작하고 cb 에 EX 크기를 넣었다.
    unsafe { GetProcessMemoryInfo(h, (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(), counters.cb) }
        .ok()?;
    let (created, cpu_100ns) = process_times(h);
    let mut handle_count = 0u32;
    // SAFETY: handle_count 는 유효한 출력 자리.
    let handles = unsafe { GetProcessHandleCount(h, &mut handle_count) }.ok().map(|_| handle_count);
    let working_set = counters.WorkingSetSize as u64;
    let private_ws = if want_private_ws { private_ws_bytes(h, working_set) } else { None };
    Some(Measure { private_usage: counters.PrivateUsage as u64, private_ws, cpu_100ns, created, handles })
}

fn created_via_limited(pid: u32) -> Option<u64> {
    // SAFETY: 읽기 전용 열기, 핸들은 OwnedHandle 이 닫는다.
    let h = OwnedHandle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    process_times(h.0).0
}

/// 60초마다 `app_self_samples` 행을 만든다. 한 스레드(수집 스레드)에서만 쓴다.
pub struct SelfTracker {
    own_pid: u32,
    started: Instant,
    cpu: CpuTracker,
    known: HashMap<u32, Option<u64>>,
    logical_cpus: u32,
}

impl Default for SelfTracker {
    fn default() -> Self {
        SelfTracker::new()
    }
}

impl SelfTracker {
    pub fn new() -> SelfTracker {
        // SAFETY: 부작용 없는 조회.
        let own_pid = unsafe { GetCurrentProcessId() };
        SelfTracker { own_pid, started: Instant::now(), cpu: CpuTracker::new(), known: HashMap::new(), logical_cpus: cpu::logical_processors() }
    }

    /// 지금 트리의 메모리·CPU 를 읽어 한 행을 만든다. 처음 부를 때 CPU 는 `None`(비교 대상 없음).
    /// 자기 자신의 값을 못 읽으면 오류, 자식이 끝나서 못 읽는 것은 건너뛴다. 자식의 Private 작업 집합을
    /// 접근 거부로 못 읽으면 `private_working_set_bytes` 를 `None` 으로 둔다(일부만 더한 값을 내지 않는다).
    pub fn sample(&mut self, ts_ms: i64, dashboard_open: bool, app_version: &str) -> Result<AppSelfSample, OsError> {
        let now_ft = unix_ms_to_filetime(ts_ms);
        let raw: Vec<RawProcess> = processes::enumerate()?;
        let procs: Vec<TreeProc> = raw.iter().map(|p| TreeProc { pid: p.pid, ppid: p.ppid }).collect();
        let members = tree_members(self.own_pid, &procs, &self.known, &mut created_via_limited);
        self.known = members.iter().map(|(pid, c)| (*pid, *c)).collect();

        // SAFETY: 자기 프로세스 가짜 핸들(닫지 않는다, 모든 접근 권한).
        let own_handle = unsafe { GetCurrentProcess() };
        let own = measure(own_handle, true).ok_or(OsError::new("GetProcessMemoryInfo(self)", 0))?;

        let (mut child_private, mut child_ws_ok) = (0u64, true);
        let mut private_ws_sum: Option<u64> = own.private_ws;
        let (mut handle_sum, mut handle_known) = (own.handles.map_or(0, u64::from), own.handles.is_some());
        let mut cpu_delta_sum: Option<u64> = None;
        let mut add_cpu = |tracker: &mut CpuTracker, pid: u32, m: &Measure| {
            if let Some(c) = m.created
                && let Some(d) = tracker.delta(pid, c, m.cpu_100ns)
            {
                cpu_delta_sum = Some(cpu_delta_sum.unwrap_or(0).saturating_add(d));
            }
        };
        add_cpu(&mut self.cpu, self.own_pid, &own);

        let own_pid = self.own_pid;
        for (pid, _) in members.iter().filter(|(pid, _)| *pid != own_pid) {
            // SAFETY: 읽기 전용 열기 — 핸들은 OwnedHandle 이 닫는다.
            let full = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, *pid) };
            let (handle, can_query_ws) = match full {
                Ok(h) => (OwnedHandle(h), true),
                // SAFETY: 위와 같다.
                Err(_) => match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, *pid) } {
                    Ok(h) => (OwnedHandle(h), false),
                    Err(e) => {
                        // 그 사이 끝난 프로세스(87)는 건너뛰고, 접근 거부 등은 합계가 불완전하다는 표시
                        if win32_code(e.code().0 as u32) != 87 {
                            child_ws_ok = false;
                        }
                        continue;
                    }
                },
            };
            let Some(m) = measure(handle.0, can_query_ws) else { continue };
            child_private = child_private.saturating_add(m.private_usage);
            match (m.private_ws, private_ws_sum) {
                (Some(w), Some(s)) => private_ws_sum = Some(s.saturating_add(w)),
                _ => child_ws_ok = false,
            }
            match m.handles {
                Some(h) => handle_sum += u64::from(h),
                None => handle_known = false,
            }
            add_cpu(&mut self.cpu, *pid, &m);
        }

        let cpu_percent = self.cpu.window(now_ft).zip(cpu_delta_sum).and_then(|(w, d)| percent_of_all_cpus(d, w, self.logical_cpus));
        self.cpu.finish_epoch(now_ft);

        let uptime_ms = match own.created {
            Some(c) => i64::try_from(now_ft.saturating_sub(c) / 10_000).unwrap_or(i64::MAX),
            None => i64::try_from(self.started.elapsed().as_millis()).unwrap_or(i64::MAX),
        };
        let core_private = i64::try_from(own.private_usage).unwrap_or(i64::MAX);
        let child_private = i64::try_from(child_private).unwrap_or(i64::MAX);
        Ok(AppSelfSample {
            ts_ms,
            core_private_bytes: core_private,
            child_private_bytes: child_private,
            total_private_bytes: core_private.saturating_add(child_private),
            private_working_set_bytes: if child_ws_ok { private_ws_sum.and_then(|v| i64::try_from(v).ok()) } else { None },
            cpu_percent,
            handle_count: if handle_known { i64::try_from(handle_sum).ok() } else { None },
            uptime_ms,
            dashboard_open,
            app_version: app_version.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, ppid: u32) -> TreeProc {
        TreeProc { pid, ppid }
    }

    fn pids(m: &Members) -> Vec<u32> {
        m.iter().map(|(p, _)| *p).collect()
    }

    #[test]
    fn collects_descendants_not_siblings() {
        // 100 = 우리, 101/102 자식, 103 손자, 200 무관, 201 은 200 의 자식
        let procs = [p(100, 1), p(101, 100), p(102, 100), p(103, 101), p(200, 1), p(201, 200)];
        let m = tree_members(100, &procs, &HashMap::new(), &mut |_| Some(10));
        assert_eq!(pids(&m), vec![100, 101, 102, 103]);
    }

    #[test]
    fn reused_parent_pid_is_rejected_by_creation_time() {
        // 101 은 자기를 100 의 자식이라 하지만 100 보다 먼저 만들어졌다 -> 번호 재사용
        let procs = [p(100, 1), p(101, 100), p(102, 100)];
        let mut created = |pid: u32| match pid {
            100 => Some(5_000),
            101 => Some(1_000),
            102 => Some(6_000),
            _ => None,
        };
        let m = tree_members(100, &procs, &HashMap::new(), &mut created);
        assert_eq!(pids(&m), vec![100, 102]);
    }

    #[test]
    fn orphan_from_previous_sample_stays_while_same_process() {
        // 101(웹뷰 브라우저 프로세스)의 부모가 사라졌지만 이전 멤버 -> 계속 센다, 그 자식 103 도
        let procs = [p(100, 1), p(101, 999), p(103, 101)];
        let mut known = HashMap::new();
        known.insert(101, Some(7_000));
        let m = tree_members(100, &procs, &known, &mut |_| Some(7_000));
        assert_eq!(pids(&m), vec![100, 101, 103]);
        // 같은 번호를 다른 프로세스가 받았다(생성 시각이 다름) -> 제외
        let m = tree_members(100, &procs, &known, &mut |pid| if pid == 101 { Some(9_999) } else { Some(7_000) });
        assert_eq!(pids(&m), vec![100]);
    }

    #[test]
    fn orphan_with_unknown_creation_time_is_not_carried_over_by_number_alone() {
        // 101 은 지난 표본에서 생성 시각을 못 읽은 멤버(None). 그 번호를 지금은 남의 프로세스(부모 999)가
        // 쓰고 있을 수 있다 -> 번호만으로 이어받지 않는다(그 자식 103 도 들어오지 않는다).
        let procs = [p(100, 1), p(101, 999), p(103, 101)];
        let mut known = HashMap::new();
        known.insert(101, None);
        let m = tree_members(100, &procs, &known, &mut |pid| if pid == 101 { Some(9_999) } else { Some(7_000) });
        assert_eq!(pids(&m), vec![100]);
        // 지금 생성 시각도 못 읽으면(None == None) 역시 이어받지 않는다
        let m = tree_members(100, &procs, &known, &mut |_| None);
        assert_eq!(pids(&m), vec![100]);
        // 현재 멤버의 자식이면 부모 관계로 다시 들어온다
        let procs = [p(100, 1), p(101, 100)];
        let m = tree_members(100, &procs, &known, &mut |_| None);
        assert_eq!(pids(&m), vec![100, 101]);
    }

    #[test]
    fn self_parent_loop_and_pid_zero_do_not_hang() {
        let procs = [p(100, 100), p(0, 0), p(101, 100)];
        let m = tree_members(100, &procs, &HashMap::new(), &mut |_| None);
        assert_eq!(pids(&m), vec![100, 101]);
    }

    #[test]
    fn private_pages_count_respects_shared_bit() {
        // 비트 8 = Shared. 0x100 이 켜진 항목은 공유 페이지
        let blocks = [0x0001usize, 0x0101, 0x0200, 0x0105, 0x0000, 0x0100];
        // 공유: 0x0101, 0x0105, 0x0100 -> 3개, 개인: 0x0001, 0x0200, 0x0000 -> 3개
        assert_eq!(count_private_pages(&blocks), 3);
        assert_eq!(count_private_pages(&[]), 0);
    }

    #[test]
    fn real_own_process_sample() {
        let mut t = SelfTracker::new();
        let a = t.sample(crate::now_ms(), false, "t").expect("자기 자신");
        assert!(a.core_private_bytes > 1_000_000);
        assert!(a.child_private_bytes >= 0);
        assert_eq!(a.total_private_bytes, a.core_private_bytes + a.child_private_bytes);
        let ws = a.private_working_set_bytes.expect("자기 Private WS");
        assert!(ws > 100_000, "{ws}");
        // 작업 집합(공유 포함)보다 클 수 없다 — 대략 커밋 이하 수준
        assert!(ws < a.core_private_bytes * 4 + 64 * 1024 * 1024);
        assert_eq!(a.cpu_percent, None, "첫 표본은 CPU 비교 대상이 없다");
        assert!(a.handle_count.unwrap_or(0) > 0);
        assert!(a.uptime_ms >= 0);
        std::thread::sleep(std::time::Duration::from_millis(250));
        let b = t.sample(crate::now_ms(), true, "t").expect("두 번째");
        assert!(b.dashboard_open);
        assert!(b.cpu_percent.is_some());
    }
}
