//! 프로세스 스냅샷 (F-01.6) — 실행 파일 이름(대소문자 무시)별 묶음, 개수·커밋 합계, 상위 5,
//! 읽을 수 없는 프로세스 수.
//!
//! 공식 문서 대조 (S-10 행 2, 12a): `GetProcessMemoryInfo` 는 핸들에 `PROCESS_QUERY_INFORMATION` **또는
//! `PROCESS_QUERY_LIMITED_INFORMATION`** 이 있으면 되고, `PROCESS_MEMORY_COUNTERS_EX.PrivateUsage` 는
//! 프로세스의 **커밋 차지**(`PagefileUsage` 와 같은 값)다. 다른 사용자·관리자 프로세스는 `OpenProcess` 가
//! 접근 거부(5)로 실패한다 — 이 PC 실측 47% — 이들은 "읽을 수 없음 N개" 로 따로 센다. 프로세스 목록은
//! Toolhelp 스냅샷(`th32ParentProcessID` 는 선택 사항으로 여기서는 쓰지 않는다), 이름은 와이드 문자
//! (`szExeFile`, UTF-16)라 한글 이름이 깨지지 않는다 (F-00.14).
//!
//! 열기 권한은 `PROCESS_QUERY_LIMITED_INFORMATION` 하나뿐이고 모든 호출이 읽기 전용이다.

use super::cpu;
use super::cpu_track::{CpuTracker, percent_of_all_cpus};
use super::os::{OsError, OwnedHandle, filetime_u64, from_wide, unix_ms_to_filetime, win32_code};
use crate::model::{ProcessGroup, ProcessSnapshot};
use std::collections::HashMap;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

const ERROR_ACCESS_DENIED: i64 = 5;
const ERROR_INVALID_PARAMETER: i64 = 87;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawProcess {
    pub pid: u32,
    pub ppid: u32,
    pub exe_name: String,
}

/// 모든 프로세스 (번호·부모 번호·실행 파일 이름).
pub fn enumerate() -> Result<Vec<RawProcess>, OsError> {
    // SAFETY: 인자는 상수, 반환 핸들은 OwnedHandle 이 닫는다.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }
        .map_err(|e| OsError::from_win("CreateToolhelp32Snapshot", &e))?;
    let snap = OwnedHandle(snap);
    let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut out = Vec::with_capacity(512);
    // SAFETY: entry.dwSize 를 채웠고 snap 은 유효한 스냅샷 핸들이다.
    let mut more = unsafe { Process32FirstW(snap.0, &mut entry) }.is_ok();
    while more {
        out.push(RawProcess { pid: entry.th32ProcessID, ppid: entry.th32ParentProcessID, exe_name: from_wide(&entry.szExeFile) });
        // SAFETY: 위와 같다. 더 없으면 ERROR_NO_MORE_FILES 로 Err.
        more = unsafe { Process32NextW(snap.0, &mut entry) }.is_ok();
    }
    Ok(out)
}

/// 읽은 프로세스의 값.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcDetail {
    /// `PrivateUsage` (커밋 차지)
    pub commit_bytes: i64,
    /// `WorkingSetSize` (공유분 포함)
    pub working_set_bytes: i64,
    /// 커널+사용자 누적 CPU 시간 (100ns)
    pub cpu_100ns: u64,
    /// 생성 시각 (FILETIME). `GetProcessTimes` 가 실패하면 `None`.
    pub created: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcState {
    Read(ProcDetail),
    /// 접근 거부 등으로 읽지 못함 -> "읽을 수 없음 N개"
    Unreadable,
    /// 목록을 만든 뒤 끝난 프로세스 -> 세지 않는다
    Gone,
}

/// `OpenProcess` 오류 번호로 분류: 5 = 읽을 수 없음, 87(그 번호가 없음) = 끝남, 그 밖은 읽을 수 없음.
pub fn classify_open_error(code: i64) -> ProcState {
    match code {
        ERROR_INVALID_PARAMETER => ProcState::Gone,
        ERROR_ACCESS_DENIED => ProcState::Unreadable,
        _ => ProcState::Unreadable,
    }
}

pub fn read_process(pid: u32) -> ProcState {
    if pid == 0 {
        return ProcState::Unreadable; // 시스템 유휴 프로세스 — 열 수 없다
    }
    // SAFETY: 인자는 상수·번호이고 반환 핸들은 OwnedHandle 이 닫는다.
    let handle = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(h) => OwnedHandle(h),
        Err(e) => return classify_open_error(win32_code(e.code().0 as u32)),
    };
    let mut counters = PROCESS_MEMORY_COUNTERS_EX { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    // SAFETY: EX 구조체는 PROCESS_MEMORY_COUNTERS 로 시작하고 cb 에 EX 크기를 넣었다(문서가 허용하는 사용법).
    let got = unsafe {
        GetProcessMemoryInfo(handle.0, (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(), counters.cb)
    };
    if got.is_err() {
        return ProcState::Unreadable;
    }
    let (mut created, mut exited, mut kernel, mut user) =
        (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: 네 FILETIME 은 유효한 출력 자리.
    let times = unsafe { GetProcessTimes(handle.0, &mut created, &mut exited, &mut kernel, &mut user) };
    let (created, cpu_100ns) = match times {
        Ok(()) => (Some(filetime_u64(created)), filetime_u64(kernel).saturating_add(filetime_u64(user))),
        Err(_) => (None, 0),
    };
    ProcState::Read(ProcDetail {
        commit_bytes: i64::try_from(counters.PrivateUsage).unwrap_or(i64::MAX),
        working_set_bytes: i64::try_from(counters.WorkingSetSize).unwrap_or(i64::MAX),
        cpu_100ns,
        created,
    })
}

/// 묶기 전의 한 프로세스.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcEntry {
    pub exe_name: String,
    pub state: ProcEntryState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcEntryState {
    Read { commit_bytes: i64, working_set_bytes: i64, cpu_delta_100ns: Option<u64> },
    Unreadable,
    Gone,
}

/// CPU 사용률 계산에 쓰는 구간 (없으면 묶음의 `cpu_percent_avg` 는 `None`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuWindow {
    pub window_100ns: u64,
    pub logical_cpus: u32,
}

struct Acc {
    name: String,
    count: i64,
    commit: i64,
    working_set: i64,
    cpu_delta: Option<u64>,
}

/// 실행 파일 이름(대소문자 무시)으로 묶는다. 읽을 수 있는 프로세스만 묶음에 들어가고, 읽을 수 없는
/// 것은 `unreadable_count` 로만 센다, 끝난 것은 세지 않는다. 묶음 이름의 대소문자는 변형 중 바이트
/// 순서가 가장 앞선 것(목록 순서와 무관하게 같은 결과). 묶음은 커밋 큰 순, 같으면 이름 순.
pub fn build_snapshot(ts_ms: i64, entries: &[ProcEntry], window: Option<CpuWindow>) -> ProcessSnapshot {
    let mut accs: HashMap<String, Acc> = HashMap::new();
    let mut unreadable = 0i64;
    for e in entries {
        match e.state {
            ProcEntryState::Gone => {}
            ProcEntryState::Unreadable => unreadable += 1,
            ProcEntryState::Read { commit_bytes, working_set_bytes, cpu_delta_100ns } => {
                let acc = accs.entry(e.exe_name.to_lowercase()).or_insert_with(|| Acc {
                    name: e.exe_name.clone(),
                    count: 0,
                    commit: 0,
                    working_set: 0,
                    cpu_delta: None,
                });
                if e.exe_name < acc.name {
                    acc.name = e.exe_name.clone();
                }
                acc.count += 1;
                acc.commit = acc.commit.saturating_add(commit_bytes.max(0));
                acc.working_set = acc.working_set.saturating_add(working_set_bytes.max(0));
                if let Some(d) = cpu_delta_100ns {
                    acc.cpu_delta = Some(acc.cpu_delta.unwrap_or(0).saturating_add(d));
                }
            }
        }
    }
    let mut groups: Vec<ProcessGroup> = accs
        .into_values()
        .map(|a| ProcessGroup {
            exe_name: a.name,
            process_count: a.count,
            commit_bytes: Some(a.commit),
            working_set_bytes: Some(a.working_set),
            cpu_percent_avg: match (a.cpu_delta, window) {
                (Some(d), Some(w)) => percent_of_all_cpus(d, w.window_100ns, w.logical_cpus),
                _ => None,
            },
        })
        .collect();
    groups.sort_by(|a, b| b.commit_bytes.cmp(&a.commit_bytes).then_with(|| a.exe_name.cmp(&b.exe_name)));
    ProcessSnapshot { ts_ms, groups, unreadable_count: unreadable }
}

/// 상태를 가진 수집기: 직전 스냅샷과의 사이 CPU 증가분으로 묶음 CPU 를 낸다.
pub struct ProcessCollector {
    tracker: CpuTracker,
    logical_cpus: u32,
}

impl Default for ProcessCollector {
    fn default() -> Self {
        ProcessCollector::new()
    }
}

impl ProcessCollector {
    pub fn new() -> ProcessCollector {
        ProcessCollector { tracker: CpuTracker::new(), logical_cpus: cpu::logical_processors() }
    }

    pub fn snapshot(&mut self, ts_ms: i64) -> Result<ProcessSnapshot, OsError> {
        let now_ft = unix_ms_to_filetime(ts_ms);
        let raw = enumerate()?;
        let mut entries = Vec::with_capacity(raw.len());
        for p in &raw {
            let state = match read_process(p.pid) {
                ProcState::Gone => ProcEntryState::Gone,
                ProcState::Unreadable => ProcEntryState::Unreadable,
                ProcState::Read(d) => ProcEntryState::Read {
                    commit_bytes: d.commit_bytes,
                    working_set_bytes: d.working_set_bytes,
                    cpu_delta_100ns: d.created.and_then(|c| self.tracker.delta(p.pid, c, d.cpu_100ns)),
                },
            };
            entries.push(ProcEntry { exe_name: p.exe_name.clone(), state });
        }
        let window = self.tracker.window(now_ft).map(|w| CpuWindow { window_100ns: w, logical_cpus: self.logical_cpus });
        self.tracker.finish_epoch(now_ft);
        Ok(build_snapshot(ts_ms, &entries, window))
    }
}

/// 상태 없이 지금 한 번 (패널이 열렸을 때 최신 표를 보여 주는 용도). CPU 칸은 `None`.
pub fn snapshot_now() -> Result<ProcessSnapshot, OsError> {
    ProcessCollector::new().snapshot(crate::now_ms())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str, commit: i64, ws: i64) -> ProcEntry {
        ProcEntry {
            exe_name: name.to_owned(),
            state: ProcEntryState::Read { commit_bytes: commit, working_set_bytes: ws, cpu_delta_100ns: None },
        }
    }

    fn unread(name: &str) -> ProcEntry {
        ProcEntry { exe_name: name.to_owned(), state: ProcEntryState::Unreadable }
    }

    #[test]
    fn groups_by_name_ignoring_case_and_sums() {
        let entries = vec![read("Chrome.exe", 100, 10), read("chrome.exe", 300, 30), read("CHROME.EXE", 50, 5), read("code.exe", 120, 12)];
        let snap = build_snapshot(7, &entries, None);
        assert_eq!(snap.ts_ms, 7);
        assert_eq!(snap.groups.len(), 2);
        let chrome = &snap.groups[0];
        assert_eq!(chrome.process_count, 3);
        assert_eq!(chrome.commit_bytes, Some(450));
        assert_eq!(chrome.working_set_bytes, Some(45));
        assert_eq!(chrome.exe_name, "CHROME.EXE"); // 대문자가 바이트 순서로 앞 -> 목록 순서와 무관
        assert_eq!(snap.groups[1].exe_name, "code.exe");
    }

    #[test]
    fn display_name_is_independent_of_list_order() {
        let a = build_snapshot(0, &[read("Abc.exe", 1, 1), read("abc.exe", 1, 1)], None);
        let b = build_snapshot(0, &[read("abc.exe", 1, 1), read("Abc.exe", 1, 1)], None);
        assert_eq!(a.groups[0].exe_name, b.groups[0].exe_name);
    }

    #[test]
    fn top_five_by_commit_with_ties_by_name() {
        let mut entries = Vec::new();
        for (i, n) in ["a", "b", "c", "d", "e", "f", "g"].iter().enumerate() {
            entries.push(read(&format!("{n}.exe"), (i as i64 % 3) * 100, 0));
        }
        let snap = build_snapshot(0, &entries, None);
        let top = snap.top_by_commit(5);
        assert_eq!(top.len(), 5);
        let commits: Vec<i64> = top.iter().map(|g| g.commit_bytes.unwrap()).collect();
        assert!(commits.windows(2).all(|w| w[0] >= w[1]), "{commits:?}");
        // 동률은 이름 순: 커밋 200 인 것은 c(2), f(5)
        assert_eq!(top[0].exe_name, "c.exe");
        assert_eq!(top[1].exe_name, "f.exe");
    }

    #[test]
    fn unreadable_are_counted_not_grouped_and_gone_ignored() {
        let entries = vec![
            read("a.exe", 10, 1),
            unread("svchost.exe"),
            unread("System"),
            unread("svchost.exe"),
            ProcEntry { exe_name: "ghost.exe".to_owned(), state: ProcEntryState::Gone },
        ];
        let snap = build_snapshot(0, &entries, None);
        assert_eq!(snap.unreadable_count, 3);
        assert_eq!(snap.groups.len(), 1);
        assert!(snap.groups.iter().all(|g| g.exe_name != crate::model::UNREADABLE_EXE));
        // DB 행: 묶음 1개 + "(unreadable)" 1행(개수 3)
        let rows = snap.db_rows();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].exe_name, crate::model::UNREADABLE_EXE);
        assert_eq!(rows[1].process_count, 3);
        assert_eq!(rows[1].commit_bytes, None);
    }

    #[test]
    fn empty_and_all_unreadable() {
        let snap = build_snapshot(0, &[], None);
        assert!(snap.groups.is_empty() && snap.unreadable_count == 0);
        assert!(snap.db_rows().is_empty());
        let snap = build_snapshot(0, &[unread("x")], None);
        assert!(snap.groups.is_empty() && snap.unreadable_count == 1);
    }

    #[test]
    fn hangul_names_survive() {
        let snap = build_snapshot(0, &[read("메모장.exe", 5, 5), read("메모장.EXE", 5, 5)], None);
        assert_eq!(snap.groups.len(), 1);
        assert_eq!(snap.groups[0].process_count, 2);
        assert!(snap.groups[0].exe_name.starts_with("메모장."));
    }

    #[test]
    fn group_cpu_uses_window_and_none_without() {
        let mk = |d| ProcEntry {
            exe_name: "a.exe".to_owned(),
            state: ProcEntryState::Read { commit_bytes: 1, working_set_bytes: 1, cpu_delta_100ns: d },
        };
        let w = Some(CpuWindow { window_100ns: 100_000_000, logical_cpus: 4 });
        // 두 프로세스 증가분 합 1e8 + 1e8 = 2e8 -> 2e8 / (1e8*4) = 50%
        let snap = build_snapshot(0, &[mk(Some(100_000_000)), mk(Some(100_000_000))], w);
        assert_eq!(snap.groups[0].cpu_percent_avg, Some(50.0));
        // 증가분을 모르는 프로세스뿐이면 None
        let snap = build_snapshot(0, &[mk(None)], w);
        assert_eq!(snap.groups[0].cpu_percent_avg, None);
        // 구간이 없으면 None
        let snap = build_snapshot(0, &[mk(Some(5))], None);
        assert_eq!(snap.groups[0].cpu_percent_avg, None);
    }

    #[test]
    fn open_error_classification() {
        assert_eq!(classify_open_error(5), ProcState::Unreadable);
        assert_eq!(classify_open_error(87), ProcState::Gone);
        assert_eq!(classify_open_error(31), ProcState::Unreadable);
    }

    #[test]
    fn real_machine_snapshot_has_readable_and_unreadable() {
        let mut c = ProcessCollector::new();
        let a = c.snapshot(crate::now_ms()).expect("첫 스냅샷");
        assert!(!a.groups.is_empty());
        assert!(a.groups.iter().all(|g| g.cpu_percent_avg.is_none()), "첫 구간은 CPU 를 모른다");
        // 이 시험 프로세스 자신은 읽을 수 있는 묶음에 있다
        let me = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
        if let Some(me) = me {
            assert!(a.groups.iter().any(|g| g.exe_name.to_lowercase() == me), "자기 자신 묶음");
        }
        // 시스템 프로세스(0, 4)는 읽을 수 없다
        assert!(a.unreadable_count >= 1);
        std::thread::sleep(std::time::Duration::from_millis(300));
        let b = c.snapshot(crate::now_ms()).expect("두 번째 스냅샷");
        assert!(b.groups.iter().any(|g| g.cpu_percent_avg.is_some()), "두 번째부터 CPU");
        let total: i64 = b.groups.iter().map(|g| g.process_count).sum::<i64>() + b.unreadable_count;
        assert!(total > 20);
    }
}
