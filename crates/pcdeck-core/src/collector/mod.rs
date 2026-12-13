//! 자원 수집기 (R1-T2, F-01.2·F-01.4·F-01.6·F-01.13·F-01.17·F-00.9).
//!
//! # 구성
//!
//! | 파일 | 역할 | OS 호출 |
//! |---|---|---|
//! | [`os`] | OS 오류 값·핸들 닫기 도우미 | - |
//! | [`memory`] | 커밋 차지·가용 물리 메모리 | `GetPerformanceInfo` |
//! | [`disk`] | 시스템 드라이브 여유, 디스크 부족 판정 입력 | `GetSystemWindowsDirectoryW`, `GetDiskFreeSpaceExW` |
//! | [`cpu`] | 시스템 CPU 사용률 (두 시점 차) | `GetSystemTimes` |
//! | [`pdh`] | E1 계측 5종 (영어 카운터 이름 API) | PDH |
//! | [`pdh_agg`] | 위 값의 집계 규칙 (GPU 엔진·디스크 인스턴스·네트워크 어댑터) | 없음(순수) |
//! | [`netif`] | 물리 어댑터 판별 | `GetIfTable2` |
//! | [`power`] | 배터리 사용 여부 | `GetSystemPowerStatus` |
//! | [`avail_window`] | "최근 5분 가용 메모리 최소" — 틱 값 창 (F-01.4) | 없음(순수) |
//! | [`cap_track`] | 능력 상태가 바뀐 것만 골라냄 (`capability_probe` 중복 방지) | 없음(순수) |
//! | [`cpu_track`] | 프로세스별 CPU 시간 증가분 | 없음(순수) |
//! | [`processes`] | 프로세스 목록·묶음·상위 5·"읽을 수 없음 N개" | Toolhelp, `OpenProcess`, `GetProcessMemoryInfo` |
//! | [`selfmem`] | pcdeck 자신 + 자식 합산 (`app_self_samples`) | 위와 같고 `QueryWorkingSet` |
//! | [`sessions`] | Claude Code 세션 묶음·중복 MCP 서버 (R-042, 읽기 전용 — 대시보드 `memory.claude_sessions` 만) | 위와 같고 ntdll 명령줄 조회(이름 조각만, `sessions/os.rs` 대조표) |
//! | [`sampler`] | 한 번의 수집 (읽기 상태 보관) | - |
//! | [`runner`] | 수집 스레드·주기·DB 기록·설정 ack | - |
//!
//! # 스레드 구조와 종료
//!
//! 수집 스레드 **1개**(`pcdeck-collector`)만 만든다. [`runner::spawn`] 이 `Database` 를 받아 그
//! 스레드에 넘긴다 — 수집기가 쓰는 연결이고, 화면 쪽 읽기용 연결은 호출자가 `Database::open`
//! 을 한 번 더 불러 따로 만든다(WAL 이라 읽기는 쓰기를 기다리지 않는다, `db` 모듈 문서).
//! 스레드는 `Mutex` + `Condvar` 위에서 잔다: 다음 5초 틱까지, 또는 핸들이 보낸 신호(설정 변경·
//! 종료)가 올 때까지. 종료는 [`runner::CollectorHandle::stop`]
//! (또는 핸들 drop) — 종료 플래그를 세우고 깨운 뒤 `join` 한다. 한 틱의 작업(수 ms~수십 ms)이
//! 끝나면 곧 빠져나오므로 대기 시간은 한 틱 작업 길이다. 프로세스를 강제로 끊는 호출은 없다.
//!
//! # 값의 의미 (표본 시각 직전 한 틱 구간)
//!
//! 비율 계열 값(CPU, 페이지 입력률, 네트워크, GPU)은 **직전 틱(기본 5초)과 이번 틱 사이 구간**
//! 의 값이다. 표본 간격(`sample_interval_sec`, 기본 60)이 길어도 표본이 간격 평균으로 희석되지
//! 않고 "표본을 쓰는 순간의 5초"를 나타낸다. 간격 평균이 필요하면 표본을 평균하면 된다.
//!
//! # 공식 문서 대조 (개발 규칙 §5 — `evidence`)
//!
//! 2026-11-06, MicrosoftDocs/sdk-api 원문(및 R0 의 S-10 대조)으로 확인한 것. `실측` 은 이 PC 에서 값으로 확인.
//!
//! | # | 항목 | 확인한 내용 |
//! |---|---|---|
//! | 1 | `GetPerformanceInfo` | `CommitTotal`·`CommitLimit`·`Physical*` 는 페이지 수, `PageSize` 곱 (S-10 행 1) |
//! | 2 | `GetProcessMemoryInfo` | `PrivateUsage` = 커밋 차지, 핸들은 `QUERY_LIMITED_INFORMATION` 충분 (S-10 행 2) |
//! | 3 | Toolhelp 스냅샷 | `szExeFile` 와이드, 부모 번호 (S-10 행 12a) |
//! | 4 | `PdhAddEnglishCounterW` | 언어 중립 경로. 와일드카드는 추가 때 펼쳐지지 않는다 -> 읽을 때 배열 API 로 열거 (실측: 영문 카운터 PC 에서 동작, 한글 카운터 이름 PC 는 **미검증**) |
//! | 5 | `PdhGetFormattedCounterArrayW` | 크기 0 으로 먼저 불러 `PDH_MORE_DATA` + 필요 크기, 다음 호출에서 데이터 (2회 호출 규약) |
//! | 6 | `PdhCollectQueryData` / `PdhGetFormattedCounterValue` | 비율 카운터는 수집을 **두 번** 해야 값이 나온다 (그래서 표본 직전 틱과 표본 틱에 수집 — 값은 그 두 수집 사이 구간) |
//! | 7 | `GetSystemTimes` | 커널 시간은 유휴 시간을 포함 -> (커널+사용자−유휴)/(커널+사용자) |
//! | 8 | `GetDiskFreeSpaceExW` | `lpFreeBytesAvailableToCaller` = 호출 사용자 기준 여유(쿼터 반영) |
//! | 9 | `GetSystemWindowsDirectoryW` | 시스템 Windows 폴더 경로(`C:\Windows`) 의 앞 3글자 = 시스템 드라이브 |
//! | 10 | `QueryWorkingSet` | 핸들에 `QUERY_INFORMATION`+`VM_READ`, 작으면 `ERROR_BAD_LENGTH` + `NumberOfEntries` (재시도) |
//! | 11 | `PSAPI_WORKING_SET_BLOCK.Shared` | 1 이면 공유 가능 페이지. Private WS = Shared 0 항목 × 4096. 실측: explorer 231.6 MiB = 성능 카운터 `Working Set - Private` 231.6 MiB |
//! | 12 | `MIB_IF_ROW2` `HardwareInterface` | "하드웨어 인터페이스이면 설정". 실측: 물리 어댑터 이름이 PDH `Network Interface` 인스턴스 이름과 일치 |
//! | 13 | `GetSystemPowerStatus` | `ACLineStatus` 0=꺼짐(배터리) 1=켜짐 255=알 수 없음 |
//! | 14 | `GetActiveProcessorCount` | `ALL_PROCESSOR_GROUPS` = 모든 그룹의 활성 프로세서 수 |
//!
//! # 금지 사항 (F-00)
//!
//! 이 모듈은 다른 프로세스를 건드리지 않는다: 열기 권한은 `PROCESS_QUERY_LIMITED_INFORMATION`
//! (자기 자식의 Private 작업 집합을 셀 때만 `QUERY_INFORMATION | VM_READ`), 읽기 전용이다.
//! pcdeck 자신의 작업 집합을 줄이는 호출은 없다(F-00.1 ③).

pub mod avail_window;
pub mod cap_track;
pub mod cpu;
pub mod cpu_track;
pub mod disk;
pub mod memory;
pub mod netif;
pub mod os;
pub mod pdh;
pub mod pdh_agg;
pub mod power;
pub mod processes;
pub mod runner;
pub mod sampler;
pub mod selfmem;
pub mod sessions;

pub use cpu::{SystemTimes, cpu_percent};
pub use disk::{DISK_LOW_FREE_BYTES, DISK_LOW_FREE_PERCENT, DiskReading, disk_free_ratio, is_disk_low};
pub use memory::MemoryReading;
pub use os::OsError;
pub use pdh::{PdhPaths, PdhReadings, Probe, Unreadable};
pub use runner::{CollectorHandle, CollectorOptions, CollectorStats, Sink, spawn};
pub use sampler::{FullSample, Sampler};
pub use selfmem::SelfTracker;

/// 막대용 값을 읽는 주기 (F-01.2).
pub const BAR_INTERVAL_SEC: u64 = 5;
/// `app_self_samples` 를 쓰는 주기 (F-00.9).
pub const SELF_SAMPLE_INTERVAL_SEC: u64 = 60;
/// "최근 5분 가용 메모리 최소" 의 창 (F-01.4).
pub const AVAIL_MIN_WINDOW_MS: i64 = 5 * 60 * 1000;
