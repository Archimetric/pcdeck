//! Claude 세션 파일 보조 읽기 (IF-02, MASTERPLAN-R4 D-6, 03 F-04.6·F-04.10).
//!
//! **형식은 비공식이다**(DOC-ORACLE 표 끝 "(비공식)" 행·S-9: 공식 문서 언급 0). 관측(docs/plan/00-brief.md, 2.1.318):
//! `<Claude 홈>\sessions\<pid>.json`, 키 `pid`·`sessionId`·`cwd`·`status`·`statusUpdatedAt`·`name`…, `status` =
//! `busy`·`idle`. 형식이 바뀌면 `unknown` 으로 내려갈 뿐 오작동하지 않는 것이 계약이다(AS-2).
//!
//! 시크릿 경계 (F-00.8, AC-21, 개발 규칙 §16)
//! - 폴더 목록은 보되 **이름이 `^[0-9]+\.json$` 인 보통 파일만 연다**. `.key` 등 다른 이름은 목록에서 세기만 한다.
//! - 파일 열기는 이 모듈의 [`open_limited`] **한 곳**뿐이고, 그 함수는 이름 검사를 통과해야만 만들어지는
//!   [`AllowedSessionFile`] 만 받는다(생성자는 모듈 밖에 공개하지 않는다). `tests/claude_sessions.rs` 가 `claude/`
//!   소스 전체에서 열기 호출이 이 한 곳뿐인지 정적으로 센다.
//! - 이름이 맞아도 심볼릭 링크·재분석 지점·폴더면 열지 않는다(`123.json` → `.key` 로 가는 링크 차단). 목록 단계의
//!   종류 검사와 열기 사이에 바꿔치기되는 경우를 막으려고 `FILE_FLAG_OPEN_REPARSE_POINT` 로 열어 링크 자체를 잡고,
//!   연 핸들의 종류를 다시 본다.
//! - 64 KiB 를 넘는 파일은 읽지 않고 `unknown`(크기 먼저, 읽기도 64 KiB+1 에서 끊음).
//! - 읽는 키는 `pid`·`sessionId`·`cwd`(마지막 이름만, 가림 규칙)·`status`·`statusUpdatedAt`·`name`(가림 규칙)뿐.
//!   나머지 값은 꺼내지 않고 버린다. 읽은 바이트 버퍼는 0 으로 덮은 뒤 버린다.
//! - 한계(숨기지 않음): 같은 사용자가 `123.json` 을 `.key` 파일의 **하드 링크**로 만들면 막지 못한다(같은 파일이다).
//!   그래도 허용 키 밖의 값은 꺼내지 않으므로 키 파일 내용이 DB·로그로 가지 않는다.
//!
//! 공유 모드: 표준 라이브러리 기본(읽기·쓰기·삭제 공유)으로 연다 — Claude Code 의 쓰기·삭제를 막지 않는다.
//!
//! 주기: 5초 폴링(`claude_session_poll_sec`, 폴더 변경 감지는 넣지 않음 — CTO 확정 C-4). [`SessionWatcher`] 가 크기·
//! 수정 시각이 그대로인 파일은 다시 열지 않고, 프로세스 확인(F-04.10)만 매번 한다.

use super::mask;
use super::state::{self, SessionStatus};
use crate::event_log::is_identifier;
use crate::json;
use std::collections::BTreeMap;
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Claude 홈 아래 세션 폴더 이름.
pub const SESSIONS_DIR: &str = "sessions";
/// 이보다 큰 세션 파일은 열지 않는다 (D-6).
pub const SESSION_FILE_MAX_BYTES: u64 = 64 * 1024;
/// 한 번에 다루는 허용 이름 파일 수 상한(방어 — 실제 세션 수는 몇 개다).
pub const MAX_FILES_PER_POLL: usize = 256;
/// PID 재사용 판정 여유: 프로세스 생성 시각이 `statusUpdatedAt` 보다 이만큼 넘게 늦어야 다른 프로세스로 본다
/// (두 시계는 같은 PC 의 시스템 시계지만 기록 단위·반올림 차이를 흡수).
pub const PID_REUSE_TOLERANCE_MS: i64 = 2_000;
/// 미대조(A-S2): `statusUpdatedAt` 은 Unix 밀리초라고 가정한다(관측값 모양). 이 범위(2001-09 ~ 5138년) 밖이면
/// 형식이 바뀐 것으로 보고 `unknown`(missing_key).
pub const STATUS_UPDATED_AT_MIN_MS: i64 = 1_000_000_000_000;
pub const STATUS_UPDATED_AT_MAX_MS: i64 = 100_000_000_000_000;
/// `raw_status` 로 DB 에 남길 수 있는 모양(식별자, 32바이트 이하). 밖이면 [`mask::MASKED`].
pub const RAW_STATUS_MAX: usize = 32;

/// `FILE_FLAG_OPEN_REPARSE_POINT` (Win32 `CreateFileW` dwFlagsAndAttributes) — 링크를 따라가지 않고 링크 자체를 연다.
/// 값은 windows 크레이트 상수(이미 켠 `Win32_Storage_FileSystem` 기능, 0x00200000)를 그대로 쓰고 표준 라이브러리의
/// `custom_flags` 로 넘긴다(새 기능·크레이트 없음).
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = windows::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT.0;

/// 이름 규칙 `^[0-9]+\.json$` (대소문자 구분 — `.JSON` 은 규칙 밖).
pub fn is_allowed_name(name: &str) -> bool {
    name.strip_suffix(".json").is_some_and(|stem| !stem.is_empty() && stem.bytes().all(|b| b.is_ascii_digit()))
}

/// 이름 검사를 통과한 세션 파일 경로. 이 모듈 밖에서는 만들 수 없다 → [`open_limited`] 의 입력이 늘 허용 이름이다.
#[derive(Debug)]
pub struct AllowedSessionFile {
    path: PathBuf,
    name: String,
    /// 이름의 숫자(u32 에 들어갈 때만). 파일을 열지 않고도(64 KiB 초과) 세션을 pid 로 찾는 데 쓴다.
    name_pid: Option<u32>,
}

impl AllowedSessionFile {
    /// 이름 규칙을 통과할 때만 만든다. 생성 지점은 이 함수 하나.
    fn admit(dir: &Path, name: &str) -> Option<AllowedSessionFile> {
        if !is_allowed_name(name) {
            return None;
        }
        let name_pid = name.strip_suffix(".json").and_then(|s| s.parse::<u32>().ok());
        Some(AllowedSessionFile { path: dir.join(name), name: name.to_owned(), name_pid })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn name_pid(&self) -> Option<u32> {
        self.name_pid
    }
}

/// [`open_limited`] 실패.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenFail {
    /// 64 KiB 초과 — 읽지 않음
    TooLarge,
    /// 보통 파일이 아님(링크·재분석 지점·폴더)
    NotRegular,
    /// 사라짐·공유 위반 등 — 다음 주기에 다시
    Io,
}

/// 세션 파일 열기 — **`claude/` 의 유일한 파일 열기 지점**. 크기 상한 안의 바이트와 수정 시각(Unix ms)을 돌려준다.
fn open_limited(file: &AllowedSessionFile) -> Result<(Vec<u8>, i64), OpenFail> {
    let handle = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&file.path)
        .map_err(|_| OpenFail::Io)?;
    let meta = handle.metadata().map_err(|_| OpenFail::Io)?;
    let ft = meta.file_type();
    if ft.is_symlink() || !ft.is_file() {
        return Err(OpenFail::NotRegular);
    }
    if meta.len() > SESSION_FILE_MAX_BYTES {
        return Err(OpenFail::TooLarge);
    }
    let mtime_ms = system_time_ms(meta.modified().ok());
    let mut buf = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
    handle.take(SESSION_FILE_MAX_BYTES + 1).read_to_end(&mut buf).map_err(|_| OpenFail::Io)?;
    if buf.len() as u64 > SESSION_FILE_MAX_BYTES {
        buf.fill(0);
        return Err(OpenFail::TooLarge);
    }
    Ok((buf, mtime_ms))
}

fn system_time_ms(t: Option<std::time::SystemTime>) -> i64 {
    t.and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// `claude_signal_unknown.reason` 중 세션 파일이 쓰는 값 (03 §4.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnknownReason {
    /// JSON 아님·객체 아님·64 KiB 초과
    BadJson,
    /// 필수 키(`pid`·`sessionId`·`status`·`statusUpdatedAt`)가 없거나 모양이 다름
    MissingKey,
    /// `status` 가 관측 값(`busy`·`idle`)이 아님
    UnknownStatus,
}

impl UnknownReason {
    pub fn as_str(self) -> &'static str {
        match self {
            UnknownReason::BadJson => "bad_json",
            UnknownReason::MissingKey => "missing_key",
            UnknownReason::UnknownStatus => "unknown_status",
        }
    }
}

/// 세션 파일 한 개를 읽은 결과(허용 키만).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionFileRecord {
    pub pid: u32,
    pub session_id: String,
    /// `cwd` 의 마지막 폴더 이름(가림 규칙 적용). `cwd` 가 없으면 `None`.
    pub cwd_label: Option<String>,
    /// `name`(가림 규칙 적용). 없으면 `None`.
    pub name: Option<String>,
    /// `status` 원문(식별자 모양일 때만, 아니면 "(가림)") — E4 일치율 계산용 `raw_status`.
    pub raw_status: String,
    /// `None` = 관측 값이 아님 → `unknown`
    pub status: Option<SessionStatus>,
    pub status_updated_at_ms: i64,
}

/// 파일 내용 판정.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParsedFile {
    Record(SessionFileRecord),
    /// 형식 밖. 꺼낼 수 있었던 식별 정보만 담는다.
    Unknown { reason: UnknownReason, pid: Option<u32>, session_id: Option<String> },
}

/// `status` 원문 → DB 에 남길 글자.
pub fn sanitize_raw_status(raw: &str) -> String {
    if is_identifier(raw, RAW_STATUS_MAX) { raw.to_owned() } else { mask::MASKED.to_owned() }
}

/// 세션 파일 바이트 → 판정 (순수 함수, 파일 시스템을 보지 않음).
///
/// 필수 키 판정은 D-6 그대로 하되, `cwd`·`name` 은 상태 판정에 쓰지 않으므로 없으면 `None` 으로 둔다(판단 J-2 —
/// 03 F-04.6 "키가 없으면 알 수 없음" 을 상태를 정하는 4개 키에만 적용. CTO 확인 대상).
pub fn parse_session_bytes(bytes: &[u8]) -> ParsedFile {
    let opts = json::ParseOptions {
        max_depth: 32,
        max_bytes: usize::try_from(SESSION_FILE_MAX_BYTES).unwrap_or(usize::MAX),
        allow_bom: true,
    };
    let Ok(value) = json::parse_bytes(bytes, &opts) else {
        return ParsedFile::Unknown { reason: UnknownReason::BadJson, pid: None, session_id: None };
    };
    if value.as_object().is_none() {
        return ParsedFile::Unknown { reason: UnknownReason::BadJson, pid: None, session_id: None };
    }
    let pid = value.get("pid").and_then(json::Value::as_u64).and_then(|p| u32::try_from(p).ok()).filter(|p| *p > 0);
    let session_id = value.get("sessionId").and_then(json::Value::as_str).filter(|s| is_identifier(s, 128)).map(str::to_owned);
    let status_raw = value.get("status").and_then(json::Value::as_str);
    let updated = value
        .get("statusUpdatedAt")
        .and_then(json::Value::as_i64)
        .filter(|t| (STATUS_UPDATED_AT_MIN_MS..STATUS_UPDATED_AT_MAX_MS).contains(t));
    let (Some(pid_v), Some(sid), Some(raw), Some(at)) = (pid, session_id.clone(), status_raw, updated) else {
        return ParsedFile::Unknown { reason: UnknownReason::MissingKey, pid, session_id };
    };
    let cwd_label = value.get("cwd").and_then(json::Value::as_str).and_then(mask::cwd_label);
    let name = mask::mask_opt(value.get("name").and_then(json::Value::as_str));
    ParsedFile::Record(SessionFileRecord {
        pid: pid_v,
        session_id: sid,
        cwd_label,
        name,
        raw_status: sanitize_raw_status(raw),
        status: state::file_status(raw),
        status_updated_at_ms: at,
    })
}

// ---------------------------------------------------------------------------------------------------------------
// 프로세스 확인 (F-04.10)
// ---------------------------------------------------------------------------------------------------------------

/// pid 확인 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcProbe {
    /// 살아 있음. 생성 시각(Unix ms).
    Alive { created_ms: i64 },
    /// 그 번호의 프로세스가 없음(또는 이미 끝남)
    Gone,
    /// 확인할 수 없음(접근 거부 등) — 판정하지 않는다
    Unverifiable,
}

/// pid 확인 방법. 운영 = [`WinProcessProbe`], 시험 = 가짜.
pub trait ProcessProbe {
    fn probe(&self, pid: u32) -> ProcProbe;
}

/// `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE)` + `GetProcessTimes` + `WaitForSingleObject(0)`.
/// 읽기 전용(다른 프로세스를 건드리지 않음). 공식 문서 대조는 modes/win/procs.rs 머리말(2026-11-09) 그대로:
/// 생성 시각으로 번호 재사용을 가르고, 끝난 프로세스 객체는 신호 상태다. `ERROR_INVALID_PARAMETER`(87) = 그 번호 없음.
pub struct WinProcessProbe;

impl ProcessProbe for WinProcessProbe {
    fn probe(&self, pid: u32) -> ProcProbe {
        use crate::collector::os::{OwnedHandle, filetime_u64, win32_code};
        use windows::Win32::Foundation::{FILETIME, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
        };
        const ERROR_INVALID_PARAMETER: i64 = 87;
        if pid == 0 {
            return ProcProbe::Unverifiable;
        }
        // SAFETY: 인자는 상수·번호, 반환 핸들은 OwnedHandle 이 닫는다.
        let h = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid) } {
            Ok(h) => OwnedHandle(h),
            Err(e) if win32_code(e.code().0 as u32) == ERROR_INVALID_PARAMETER => return ProcProbe::Gone,
            Err(_) => return ProcProbe::Unverifiable,
        };
        // SAFETY: SYNCHRONIZE 권한으로 연 유효한 핸들, 대기 0ms.
        if unsafe { WaitForSingleObject(h.0, 0) } == WAIT_OBJECT_0 {
            return ProcProbe::Gone;
        }
        let (mut c, mut x, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        // SAFETY: h 는 QUERY_LIMITED 권한이 있는 유효한 핸들, 네 출력은 올바른 구조체.
        if unsafe { GetProcessTimes(h.0, &mut c, &mut x, &mut k, &mut u) }.is_err() {
            return ProcProbe::Unverifiable;
        }
        ProcProbe::Alive { created_ms: filetime_to_unix_ms(filetime_u64(c)) }
    }
}

/// FILETIME(1601 기준 100ns) → Unix 밀리초. 1970 이전은 0.
pub fn filetime_to_unix_ms(ft: u64) -> i64 {
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
    i64::try_from(ft.saturating_sub(EPOCH_DIFF_100NS) / 10_000).unwrap_or(i64::MAX)
}

/// pid 확인 + 재사용 판정. `Some(원인)` 이면 그 세션은 끝났다.
pub fn end_cause(probe: ProcProbe, status_updated_at_ms: Option<i64>) -> Option<EndCause> {
    match probe {
        ProcProbe::Gone => Some(EndCause::ProcessGone),
        ProcProbe::Alive { created_ms } => match status_updated_at_ms {
            Some(t) if created_ms > t.saturating_add(PID_REUSE_TOLERANCE_MS) => Some(EndCause::PidReused),
            _ => None,
        },
        ProcProbe::Unverifiable => None,
    }
}

// ---------------------------------------------------------------------------------------------------------------
// 폴링
// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndCause {
    ProcessGone,
    PidReused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileSignalKind {
    /// 관측 값 상태(`working`·`idle`)
    Status(SessionStatus),
    /// 형식 밖 → `unknown` + `claude_signal_unknown`
    Unknown(UnknownReason),
    /// 프로세스 없음·번호 재사용 → `ended` (F-04.10)
    Ended(EndCause),
}

/// 세션 파일 쪽 신호 하나 (ingest 입력).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSignal {
    pub session_id: Option<String>,
    pub pid: Option<u32>,
    pub cwd_label: Option<String>,
    pub name: Option<String>,
    pub raw_status: Option<String>,
    pub kind: FileSignalKind,
    /// 신호 시각: 상태 = `statusUpdatedAt`, 형식 밖 = 파일 수정 시각, 끝남 = 확인한 시각
    pub at_ms: i64,
}

/// 한 번 폴링한 결과.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PollReport {
    /// 세션 폴더가 있었는가
    pub dir_present: bool,
    /// 이번에 연 파일 이름(허용 이름만 들어갈 수 있다 — AC-21 관측점)
    pub opened: Vec<String>,
    /// 이름 규칙 밖이라 열지 않은 항목 수(`.key` 등)
    pub unlisted: usize,
    /// 이름은 맞지만 보통 파일이 아니라 열지 않은 항목 수(링크·폴더)
    pub not_regular: usize,
    /// [`MAX_FILES_PER_POLL`] 을 넘어 이번에 보지 않은 허용 이름 수
    pub over_cap: usize,
    pub signals: Vec<FileSignal>,
}

#[derive(Clone, Debug)]
struct Known {
    len: u64,
    mtime_ms: i64,
    pid: Option<u32>,
    session_id: Option<String>,
    status_updated_at_ms: Option<i64>,
    ended_reported: bool,
}

/// 세션 폴더 폴링 상태(메모리만 — 파일 이름·pid·세션 id·시각. 내용은 들고 있지 않다).
#[derive(Debug, Default)]
pub struct SessionWatcher {
    known: BTreeMap<String, Known>,
}

impl SessionWatcher {
    pub fn new() -> SessionWatcher {
        SessionWatcher::default()
    }

    /// `<claude_home>\sessions` 를 한 번 본다. `claude_home` 은 호출자가 정한다(시험 = 가짜 홈만, 실제 홈 결정과
    /// 겹침 거부는 T3 의 `--claude-home` 가드).
    pub fn poll(&mut self, claude_home: &Path, probe: &dyn ProcessProbe, now_ms: i64) -> PollReport {
        let dir = claude_home.join(SESSIONS_DIR);
        let mut report = PollReport::default();
        let Ok(listing) = std::fs::read_dir(&dir) else {
            // 폴더가 없음 → 기억한 세션은 프로세스 확인만
            self.check_vanished(&BTreeMap::new(), probe, now_ms, &mut report);
            return report;
        };
        report.dir_present = true;
        let mut seen: BTreeMap<String, ()> = BTreeMap::new();
        for entry in listing.flatten() {
            let os_name = entry.file_name();
            let Some(name) = os_name.to_str() else {
                report.unlisted += 1;
                continue;
            };
            let Some(file) = AllowedSessionFile::admit(&dir, name) else {
                report.unlisted += 1;
                continue;
            };
            // 링크를 따라가지 않는 종류(Windows 의 DirEntry::file_type/metadata 는 링크 자체를 본다).
            let Ok(meta) = entry.metadata() else { continue };
            if meta.file_type().is_symlink() || !meta.is_file() {
                report.not_regular += 1;
                continue;
            }
            if seen.len() >= MAX_FILES_PER_POLL {
                report.over_cap += 1;
                continue;
            }
            seen.insert(file.name.clone(), ());
            let len = meta.len();
            let mtime_ms = system_time_ms(meta.modified().ok());
            let unchanged = self.known.get(&file.name).is_some_and(|k| k.len == len && k.mtime_ms == mtime_ms);
            if !unchanged {
                self.read_changed(&file, len, mtime_ms, &mut report);
            }
            self.check_alive(&file.name, probe, now_ms, &mut report);
        }
        self.check_vanished(&seen, probe, now_ms, &mut report);
        report
    }

    /// 내용이 바뀐(또는 처음 보는) 파일을 읽어 신호를 만든다.
    fn read_changed(&mut self, file: &AllowedSessionFile, len: u64, mtime_ms: i64, report: &mut PollReport) {
        let parsed = if len > SESSION_FILE_MAX_BYTES {
            // 열지 않는다(D-6 "64 KB 초과면 열지 않고 unknown")
            ParsedFile::Unknown { reason: UnknownReason::BadJson, pid: file.name_pid, session_id: None }
        } else {
            match open_limited(file) {
                Ok((mut bytes, _)) => {
                    report.opened.push(file.name.clone());
                    let p = parse_session_bytes(&bytes);
                    bytes.fill(0);
                    p
                }
                Err(OpenFail::TooLarge) => {
                    report.opened.push(file.name.clone());
                    ParsedFile::Unknown { reason: UnknownReason::BadJson, pid: file.name_pid, session_id: None }
                }
                Err(OpenFail::NotRegular) => {
                    report.not_regular += 1;
                    return;
                }
                Err(OpenFail::Io) => return, // 다음 주기에 다시 (기억을 고치지 않음)
            }
        };
        let known = match parsed {
            ParsedFile::Record(r) => {
                let k = Known {
                    len,
                    mtime_ms,
                    pid: Some(r.pid),
                    session_id: Some(r.session_id.clone()),
                    status_updated_at_ms: Some(r.status_updated_at_ms),
                    ended_reported: false,
                };
                let kind = match r.status {
                    Some(s) => FileSignalKind::Status(s),
                    None => FileSignalKind::Unknown(UnknownReason::UnknownStatus),
                };
                let at_ms = if r.status.is_some() { r.status_updated_at_ms } else { mtime_ms };
                report.signals.push(FileSignal {
                    session_id: Some(r.session_id),
                    pid: Some(r.pid),
                    cwd_label: r.cwd_label,
                    name: r.name,
                    raw_status: Some(r.raw_status),
                    kind,
                    at_ms,
                });
                k
            }
            ParsedFile::Unknown { reason, pid, session_id } => {
                let pid = pid.or(file.name_pid);
                report.signals.push(FileSignal {
                    session_id: session_id.clone(),
                    pid,
                    cwd_label: None,
                    name: None,
                    raw_status: None,
                    kind: FileSignalKind::Unknown(reason),
                    at_ms: mtime_ms,
                });
                Known { len, mtime_ms, pid, session_id, status_updated_at_ms: None, ended_reported: false }
            }
        };
        self.known.insert(file.name.clone(), known);
    }

    /// 기억한 pid 가 아직 살아 있는지(F-04.10). 끝났으면 한 번만 `Ended` 를 낸다.
    fn check_alive(&mut self, name: &str, probe: &dyn ProcessProbe, now_ms: i64, report: &mut PollReport) {
        let Some(k) = self.known.get_mut(name) else { return };
        if k.ended_reported {
            return;
        }
        let Some(pid) = k.pid else { return };
        if let Some(cause) = end_cause(probe.probe(pid), k.status_updated_at_ms) {
            k.ended_reported = true;
            report.signals.push(FileSignal {
                session_id: k.session_id.clone(),
                pid: Some(pid),
                cwd_label: None,
                name: None,
                raw_status: None,
                kind: FileSignalKind::Ended(cause),
                at_ms: now_ms,
            });
        }
    }

    /// 이번 목록에 없는(사라진) 파일: 프로세스가 끝났으면 `Ended` 를 내고 잊는다. 살아 있으면 기억을 둔다.
    fn check_vanished(&mut self, seen: &BTreeMap<String, ()>, probe: &dyn ProcessProbe, now_ms: i64, report: &mut PollReport) {
        let gone: Vec<String> = self.known.keys().filter(|n| !seen.contains_key(*n)).cloned().collect();
        for name in gone {
            self.check_alive(&name, probe, now_ms, report);
            if self.known.get(&name).is_some_and(|k| k.ended_reported || k.pid.is_none()) {
                self.known.remove(&name);
            }
        }
    }

    /// 기억 중인 파일 수(시험·진단용).
    pub fn known_len(&self) -> usize {
        self.known.len()
    }
}
