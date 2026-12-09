//! 온라인 전용 미리보기·적용·재측정 (IF-05 `preview_online_only`·`apply_online_only`·`verify`, F-03.14,
//! MASTERPLAN-R3 D-11). **이 파일이 클라우드 쪽 속성 쓰기의 유일한 위치다**(D-9 3번 — [`write_attributes`]).
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-12 — 보고서 표):
//! - "File Attribute Constants": `FILE_ATTRIBUTE_PINNED` 0x00080000 = "로컬에 완전히 유지할 사용자 의도",
//!   `FILE_ATTRIBUTE_UNPINNED` 0x00100000 = "활성 접근 때를 빼고 로컬에 완전히 유지하지 않을 의도"(둘 다 계층형 저장소
//!   소프트웨어용), `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS` 0x00400000 = "로컬에 다 있지 않다 … **커널 모드 호출자만 설정**",
//!   `FILE_ATTRIBUTE_RECALL_ON_OPEN` 0x00040000 = 디렉터리 열거에서만 보임, 열면 원격에서 가져온다.
//! - 속성 쓰기 함수 문서(`fileapi.h`, 파일 속성 설정 W 판): 지원 값 = ARCHIVE·HIDDEN·NORMAL(단독)·NOT_CONTENT_INDEXED·
//!   OFFLINE·READONLY·SYSTEM·TEMPORARY. 압축·장치·디렉터리·암호화·재분석 지점·희소는 "이 함수로 설정할 수 없음"(별도 API).
//!   PINNED·UNPINNED 는 표에 없다 → R0 S-3 실측(8/8 반영, 1초)으로 보강.
//! - 그래서 쓰는 값 = **읽은 속성 중 [`SETTABLE_MASK`] 비트 + `UNPINNED`**(S-3 발견 3: 읽은 값을 그대로 넘기면
//!   REPARSE_POINT·RECALL_*·OFFLINE·SPARSE 가 섞인다). OFFLINE 은 문서상 설정 가능하지만 동기화 엔진이 관리하는
//!   표시라(S-3 지워진 뒤 속성 `0x501620` 에 들어 있음) 넘기지 않는다. `PINNED` 파일은 건너뛰므로 PINNED 를 끄는 쓰기는 없다.
//!
//! 읽기 쪽 약속(S-4): 파일은 속성 읽기 권한 + 재분석 지점 자신으로만 연다 — **데이터를 읽지 않는다**(읽기 시도만으로
//! UNPINNED 가 지워지고, 제공자가 꺼져 있으면 오류 362). `RECALL_ON_OPEN` 항목은 열지도 않는다(로컬 실체 없음).
//! 폴더에는 쓰지 않는다(S-3 미시험). 이름 대리 재분석 지점(정션·심볼릭 링크)은 따라가지 않는다.

use super::fs::{ClientProbe, CloudFs};
use super::record::{self, ApplyFinish, VERIFY_GIVE_UP_MS, VERIFY_RETRY_MS};
use super::roots::{self, RootRow};
use super::{CloudError, placeholder};
use crate::event_log::Actor;
use crate::storage::fsops::read::{HandleInfo, Visit, WalkEvent};
use crate::storage::fsops::{
    ATTR_ARCHIVE, ATTR_HIDDEN, ATTR_PINNED, ATTR_READONLY, ATTR_SYSTEM, ATTR_UNPINNED,
    ERROR_CLOUD_FILE_PROVIDER_NOT_RUNNING, FsError, verbatim_path, verbatim_wide,
};
use crate::storage::types::{CloudActionResult, CloudTrust};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Storage::FileSystem::{FILE_FLAGS_AND_ATTRIBUTES, SetFileAttributesW};
use windows::core::PCWSTR;

/// `FILE_ATTRIBUTE_TEMPORARY`(문서 값 0x100).
pub const ATTR_TEMPORARY: u32 = 0x0000_0100;
/// `FILE_ATTRIBUTE_NOT_CONTENT_INDEXED`(문서 값 0x2000).
pub const ATTR_NOT_CONTENT_INDEXED: u32 = 0x0000_2000;

/// 읽은 속성에서 그대로 다시 넘겨도 되는 비트(문서의 "지원 값" 중 OFFLINE·NORMAL 을 뺀 것).
pub const SETTABLE_MASK: u32 = ATTR_READONLY | ATTR_HIDDEN | ATTR_SYSTEM | ATTR_ARCHIVE | ATTR_TEMPORARY | ATTR_NOT_CONTENT_INDEXED;

/// 온라인 전용으로 바꿀 때 쓸 값.
pub const fn attributes_to_write(current: u32) -> u32 {
    (current & SETTABLE_MASK) | ATTR_UNPINNED
}

/// 클라우드 쪽 속성 쓰기 **유일 호출**. 경로는 `\\?\` 형식으로 넘긴다(긴 경로). 호출자는 [`attributes_to_write`] 값만 준다.
pub(super) fn write_attributes(path: &Path, attributes: u32) -> Result<(), FsError> {
    let wide = verbatim_wide(path)?;
    // SAFETY: wide 는 NUL 로 끝나는 UTF-16 경로.
    unsafe { SetFileAttributesW(PCWSTR(wide.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(attributes)) }
        .map_err(|e| FsError::from_win("SetFileAttributesW", &e))
}

/// 경로 조각(대문자) — `\\?\` 접두를 떼고 `\` 로 나눈다. 정규화는 [`verbatim_path`] 가 먼저 확인한다.
fn components_upper(p: &Path) -> Vec<String> {
    let s = p.to_string_lossy();
    let body = s.strip_prefix(r"\\?\").unwrap_or(&s);
    body.split('\\').filter(|c| !c.is_empty()).map(|c| c.to_uppercase()).collect()
}

/// `path` 가 `root` 와 같거나 그 아래인가(조각 단위·대소문자 무시 — `OneDrive2` 는 `OneDrive` 아래가 아니다).
pub fn is_under_root(root: &Path, path: &Path) -> bool {
    let r = components_upper(root);
    let p = components_upper(path);
    !r.is_empty() && p.len() >= r.len() && p[..r.len()] == r[..]
}

/// 미리보기 결과(쓰기 없음). `files_matched`·`bytes_local` = 이번에 온라인 전용으로 바꿀 대상(PINNED 제외)의 수와
/// `AllocationSize` 합.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub root_id: i64,
    pub target_path: PathBuf,
    pub files_matched: u64,
    pub bytes_local: u64,
    pub skipped_pinned: u64,
    /// 이미 온라인 전용 의도가 붙은 파일(대상에 포함 — 다시 쓰지 않는다).
    pub already_unpinned: u64,
    /// `RECALL_ON_OPEN`(로컬 실체 없음) — 열지 않고 건너뜀.
    pub not_local: u64,
    /// 열거·속성 읽기를 못 한 폴더·파일 수.
    pub unreadable: u64,
    /// 동기화 앱 실행 여부. 실행 파일 이름을 모르거나 프로세스 목록을 못 읽으면 `None`.
    pub client_running: Option<bool>,
    pub trust: CloudTrust,
    /// `trust != verified` — 화면이 확인을 한 번 더 받는다(F-03.15).
    pub experimental: bool,
}

/// 적용 요청. T4 가 미리보기 토큰에서 꺼내 넘긴다.
#[derive(Clone, Copy, Debug)]
pub struct ApplyRequest<'a> {
    pub root_id: i64,
    pub path: &'a Path,
    /// 실험적 클라이언트의 두 번째 확인(IF-09 `cloud.apply` 의 `confirm_experimental`).
    pub confirm_experimental: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyOutcome {
    pub action_id: i64,
    pub files_matched: u64,
    /// 온라인 전용 의도가 붙은 파일 수(이번에 쓴 것 + 이미 붙어 있던 것) — IF-05 `files_requested`.
    pub files_requested: u64,
    pub files_failed: u64,
    pub skipped_pinned: u64,
    pub already_unpinned: u64,
    pub not_local: u64,
    pub unreadable: u64,
    pub bytes_before: u64,
    pub bytes_estimated_freed: u64,
    pub result: CloudActionResult,
    pub cancelled: bool,
}

/// 재측정 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerifyOutcome {
    /// 아직 예약 시각 전 — 아무것도 쓰지 않았다.
    Pending { due_at_ms: i64 },
    /// 동기화 앱이 꺼져 있어 잴 수 없었다 — 다음 시도 시각으로 미뤘다.
    Postponed { due_at_ms: i64 },
    /// 재측정 끝(또는 이미 끝나 있던 값). `result` = `verified`/`no_effect`/`partial`/`failed`.
    Done { verified_freed_bytes: u64, result: CloudActionResult },
}

/// 걷기 집계.
#[derive(Clone, Copy, Debug, Default)]
struct Tally {
    matched: u64,
    bytes: u64,
    pinned: u64,
    already: u64,
    not_local: u64,
    unreadable: u64,
    links: u64,
    set_ok: u64,
    set_failed: u64,
    set_denied: u64,
    bytes_requested: u64,
    provider_not_running: bool,
    cancelled: bool,
}

/// 스레드 단위 노출이 안 돼 프로세스 단위로 바꾼 것을 한 번만 기록하기 위한 표시.
static PROCESS_FALLBACK_LOGGED: AtomicBool = AtomicBool::new(false);

/// 이 스레드에서 자리표시자 노출을 켠다(D-11). 반환값을 함수 끝까지 쥐고 있어야 한다(버리면 이전 모드로 돌아감).
fn expose(conn: &Connection, now_ms: i64) -> Result<placeholder::Exposure, CloudError> {
    match placeholder::expose_thread_or_process() {
        Ok(e @ placeholder::Exposure::Thread(_)) => Ok(e),
        Ok(e @ placeholder::Exposure::ProcessFallback { thread_error, .. }) => {
            if !PROCESS_FALLBACK_LOGGED.swap(true, Ordering::SeqCst) {
                let (result, code) = match thread_error {
                    placeholder::PlaceholderError::Unavailable(_) => ("unavailable", None),
                    placeholder::PlaceholderError::Failed { code, .. } => ("error", Some(i64::from(code))),
                };
                record::capability(conn, "online_only_expose_thread", result, code, now_ms);
            }
            Ok(e)
        }
        Err(err) => {
            let code = match err {
                placeholder::PlaceholderError::Failed { code, .. } => Some(i64::from(code)),
                placeholder::PlaceholderError::Unavailable(_) => None,
            };
            record::capability(conn, "online_only_expose", "error", code, now_ms);
            Err(CloudError::PlaceholderUnavailable)
        }
    }
}

/// 루트를 찾고 대상 폴더가 그 안의 진짜 폴더인지 확인한다.
fn resolve_target(conn: &Connection, fs: &dyn CloudFs, root_id: i64, path: &Path) -> Result<RootRow, CloudError> {
    let root = roots::get_visible(conn, root_id)?;
    verbatim_path(path).map_err(|e| match e {
        FsError::BadPath(why) => CloudError::InvalidPath(why),
        other => CloudError::Fs(other),
    })?;
    if !is_under_root(&root.root_path, path) {
        return Err(CloudError::NotUnderRoot);
    }
    let info = fs.stat(path).map_err(|e| if e.is_not_found() { CloudError::InvalidPath("not_found") } else { CloudError::Fs(e) })?;
    if info.is_name_surrogate() {
        // 정션·심볼릭 링크 — 루트 밖을 가리킬 수 있다
        return Err(CloudError::NotUnderRoot);
    }
    if !info.is_directory {
        return Err(CloudError::InvalidPath("not_a_folder"));
    }
    Ok(root)
}

fn walk_error(e: FsError) -> CloudError {
    match e {
        FsError::Refused("root_is_name_surrogate") => CloudError::NotUnderRoot,
        FsError::Refused(_) => CloudError::InvalidPath("not_a_folder"),
        e if e.is_not_found() => CloudError::InvalidPath("not_found"),
        FsError::Cancelled => CloudError::Cancelled,
        e => CloudError::Fs(e),
    }
}

/// 대상 폴더 아래 파일을 하나씩 본다. 대상이 되는 파일(PINNED 아님)마다 `act` 를 부른다.
fn survey(
    fs: &dyn CloudFs,
    root: &Path,
    target: &Path,
    cancel: &dyn Fn() -> bool,
    act: &mut dyn FnMut(&Path, &HandleInfo, &mut Tally),
) -> Result<Tally, CloudError> {
    let mut t = Tally::default();
    let note_error = |t: &mut Tally, e: &FsError| {
        t.unreadable += 1;
        if e.code() == Some(ERROR_CLOUD_FILE_PROVIDER_NOT_RUNNING) {
            t.provider_not_running = true;
        }
    };
    let walked = fs.walk(target, &mut |ev| {
        if cancel() {
            t.cancelled = true;
            return Visit::Stop;
        }
        match ev {
            WalkEvent::DirError { error, .. } => {
                note_error(&mut t, &error);
                Visit::Skip
            }
            WalkEvent::Entry { path, entry, .. } => {
                if entry.is_name_surrogate() {
                    t.links += 1;
                    return Visit::Skip;
                }
                if entry.is_dir() {
                    return Visit::Descend;
                }
                if entry.open_would_recall() {
                    t.not_local += 1;
                    return Visit::Skip;
                }
                if !is_under_root(root, path) {
                    // 걷기는 이름 대리를 따라가지 않으므로 여기 올 수 없다 — 그래도 루트 밖에는 아무것도 하지 않는다
                    t.links += 1;
                    return Visit::Skip;
                }
                match fs.stat(path) {
                    Err(e) => note_error(&mut t, &e),
                    Ok(info) if info.is_directory || info.is_name_surrogate() => t.links += 1,
                    Ok(info) if info.attributes & ATTR_PINNED != 0 => t.pinned += 1,
                    Ok(info) => {
                        t.matched += 1;
                        t.bytes = t.bytes.saturating_add(info.allocation_size);
                        if info.attributes & ATTR_UNPINNED != 0 {
                            t.already += 1;
                        }
                        act(path, &info, &mut t);
                    }
                }
                Visit::Skip
            }
        }
    });
    walked.map_err(walk_error)?;
    Ok(t)
}

fn client_state(probe: &dyn ClientProbe, root: &RootRow) -> Option<bool> {
    root.client_exe_name.as_deref().and_then(|exe| probe.is_running(exe).ok())
}

/// 미리보기 — 쓰기 없음(파일 속성도 DB 도. 노출 모드 대체 기록만 예외). IF-05 오류: `NOT_UNDER_ROOT`·`ROOT_NOT_FOUND`.
pub fn preview(
    conn: &Connection,
    fs: &dyn CloudFs,
    probe: &dyn ClientProbe,
    root_id: i64,
    path: &Path,
    cancel: &dyn Fn() -> bool,
    now_ms: i64,
) -> Result<Preview, CloudError> {
    let root = resolve_target(conn, fs, root_id, path)?;
    let _exposure = expose(conn, now_ms)?;
    let t = survey(fs, &root.root_path, path, cancel, &mut |_, _, _| {})?;
    if t.cancelled {
        return Err(CloudError::Cancelled);
    }
    Ok(Preview {
        root_id,
        target_path: path.to_path_buf(),
        files_matched: t.matched,
        bytes_local: t.bytes,
        skipped_pinned: t.pinned,
        already_unpinned: t.already,
        not_local: t.not_local,
        unreadable: t.unreadable,
        client_running: client_state(probe, &root),
        trust: root.trust_level,
        experimental: !root.is_verified(),
    })
}

fn note_of(t: &Tally) -> String {
    let mut s = format!(
        "set={};already={};failed={};denied={};pinned={};not_local={};unreadable={};links={}",
        t.set_ok, t.already, t.set_failed, t.set_denied, t.pinned, t.not_local, t.unreadable, t.links
    );
    if t.cancelled {
        s.push_str(";cancelled");
    }
    s
}

/// 적용 — 파일마다 설정 가능 비트 + `UNPINNED` 를 쓴다(PINNED 건너뜀, 폴더·루트 밖 0, 삭제·이동 0).
///
/// 순서: 루트·경로 확인 → 실험적 확인 → 동기화 앱 확인(꺼짐 = `CLIENT_NOT_RUNNING`, 쓰기·행 0) → 노출 모드 →
/// **`cloud_actions` 행 먼저 커밋**(`requested`, 5분 뒤 재측정 예약) → 걷으며 쓰기 → 건수·결과 갱신 → `cloud_event`.
pub fn apply(
    conn: &Connection,
    fs: &dyn CloudFs,
    probe: &dyn ClientProbe,
    req: ApplyRequest<'_>,
    actor: Actor,
    cancel: &dyn Fn() -> bool,
    now_ms: i64,
) -> Result<ApplyOutcome, CloudError> {
    let root = resolve_target(conn, fs, req.root_id, req.path)?;
    if !root.is_verified() && !req.confirm_experimental {
        return Err(CloudError::ExperimentalNotConfirmed);
    }
    if client_state(probe, &root) == Some(false) {
        record::cloud_event(conn, actor, false, "client_not_running", now_ms);
        return Err(CloudError::ClientNotRunning);
    }
    let Some(target_text) = req.path.to_str() else {
        return Err(CloudError::InvalidPath("not_unicode"));
    };
    let _exposure = expose(conn, now_ms)?;
    // 적용 전 크기를 먼저 잰다(속성 읽기만 — 미리보기와 같은 걷기) → 행과 함께 커밋(R3-D5 — 기록 먼저). 마감이 같은 칸을
    // 쓰기 직전 값으로 다시 쓰지만, 도중에 끝나도 재측정이 기댈 값이 행에 이미 있다. 이 걷기는 취소를 보지 않는다 — 취소는
    // 쓰는 걷기가 보고 `partial`·`;cancelled` 로 남긴다(취소 결과의 모양을 하나로 둔다).
    let before = survey(fs, &root.root_path, req.path, &|| false, &mut |_, _, _| {})?;
    let action_id = record::insert_requested(conn, root.id, target_text, before.bytes, now_ms)?;

    let root_path = root.root_path.clone();
    let walked = survey(fs, &root_path, req.path, cancel, &mut |path, info, t| {
        if info.attributes & ATTR_UNPINNED != 0 {
            t.bytes_requested = t.bytes_requested.saturating_add(info.allocation_size);
            return;
        }
        if !is_under_root(&root_path, path) || info.attributes & ATTR_PINNED != 0 || info.is_directory {
            return;
        }
        match fs.set_attributes(path, attributes_to_write(info.attributes)) {
            Ok(()) => {
                t.set_ok += 1;
                t.bytes_requested = t.bytes_requested.saturating_add(info.allocation_size);
            }
            Err(e) => {
                t.set_failed += 1;
                if e.is_access_denied() {
                    t.set_denied += 1;
                }
            }
        }
    });
    let t = match walked {
        Ok(t) => t,
        Err(e) => {
            // 대상 폴더 자체를 걷지 못함(그 사이 사라짐 등) — 쓴 파일 0. 행은 실패로 마감한다.
            let _ = record::finish_apply(
                conn,
                action_id,
                &ApplyFinish {
                    files_matched: 0,
                    bytes_before: 0,
                    bytes_estimated_freed: 0,
                    result: CloudActionResult::Failed,
                    verify_due_at_ms: None,
                    note: "walk_failed",
                },
            );
            record::cloud_event(conn, actor, false, "failed", now_ms);
            return Err(e);
        }
    };
    let requested = t.set_ok + t.already;
    let (result, verify_due) = if t.matched == 0 {
        (CloudActionResult::NoEffect, None)
    } else if requested == 0 {
        (CloudActionResult::Failed, None)
    } else if t.set_failed > 0 || t.cancelled {
        (CloudActionResult::Partial, Some(now_ms.saturating_add(record::VERIFY_DELAY_MS)))
    } else {
        (CloudActionResult::Requested, Some(now_ms.saturating_add(record::VERIFY_DELAY_MS)))
    };
    let note = note_of(&t);
    record::finish_apply(
        conn,
        action_id,
        &ApplyFinish {
            files_matched: t.matched,
            bytes_before: t.bytes,
            bytes_estimated_freed: t.bytes_requested,
            result,
            verify_due_at_ms: verify_due,
            note: &note,
        },
    )?;
    let ok = matches!(result, CloudActionResult::Requested);
    record::cloud_event(conn, actor, ok, result.as_str(), now_ms);
    Ok(ApplyOutcome {
        action_id,
        files_matched: t.matched,
        files_requested: requested,
        files_failed: t.set_failed,
        skipped_pinned: t.pinned,
        already_unpinned: t.already,
        not_local: t.not_local,
        unreadable: t.unreadable,
        bytes_before: t.bytes,
        bytes_estimated_freed: t.bytes_requested,
        result,
        cancelled: t.cancelled,
    })
}

/// 재측정 — 같은 폴더의 같은 규칙(PINNED 제외 파일)의 `AllocationSize` 합을 다시 재어 `verified_freed_bytes`
/// = 적용 전 합 − 지금 합(0 아래면 0). 0 이면 `no_effect`("효과 없음"). 예약 시각 전이면 아무것도 쓰지 않는다.
/// 동기화 앱이 꺼져 재지 못하면(오류 362) 5분 뒤로 미루고, 7일이 지나면 `failed` 로 마감한다(끝없는 재시도 없음).
/// 이미 잰 행은 그 값을 그대로 돌려준다(멱등).
pub fn verify(conn: &Connection, fs: &dyn CloudFs, action_id: i64, actor: Actor, now_ms: i64) -> Result<VerifyOutcome, CloudError> {
    let row = record::get_action(conn, action_id)?.ok_or(CloudError::ActionNotFound)?;
    let done_now = |row: &record::ActionRow| VerifyOutcome::Done {
        verified_freed_bytes: row.verified_freed_bytes.and_then(|v| u64::try_from(v).ok()).unwrap_or(0),
        result: row.result.unwrap_or(CloudActionResult::Failed),
    };
    if row.verified_at_ms.is_some() || !matches!(row.result, Some(CloudActionResult::Requested | CloudActionResult::Partial)) {
        return Ok(done_now(&row));
    }
    let Some(due) = row.verify_due_at_ms else {
        return Ok(done_now(&row));
    };
    if now_ms < due {
        return Ok(VerifyOutcome::Pending { due_at_ms: due });
    }
    let give_up = now_ms.saturating_sub(row.requested_at_ms) > VERIFY_GIVE_UP_MS;
    let finish_failed = |note: &str| -> Result<VerifyOutcome, CloudError> {
        record::finish_verify(conn, action_id, None, CloudActionResult::Failed, now_ms, Some(note))?;
        record::cloud_event(conn, actor, false, "failed", now_ms);
        Ok(VerifyOutcome::Done { verified_freed_bytes: 0, result: CloudActionResult::Failed })
    };
    // 적용 전 크기가 없는 행(R3-D5 이전 판이 적용 도중 끊긴 행 — 그 판은 마감 때만 이 칸을 썼다): 효과를 계산할 기준이
    // 없다. `0 − 지금 = 0` 으로 "효과 없음" 이라 말하지 않고 판정 불가로 닫는다. `cloud_actions.result` 어휘(03 §4.3 CHECK)에
    // "알 수 없음" 이 없어 `failed` + note `verify_no_baseline`(다른 판정 불가 마감 `verify_no_target` 등과 같은 꼴).
    // 0 은 판정 불가가 아니다 — 지금 판은 0 을 실제로 잰 값으로만 쓴다(대상 파일이 로컬에 차지한 바이트가 없었음).
    if row.bytes_before.is_none() {
        return finish_failed("verify_no_baseline");
    }
    let Some(target) = row.target_path.clone() else {
        return finish_failed("verify_no_target");
    };
    let root_path = match roots::get(conn, row.cloud_root_id)? {
        Some(r) => r.root_path,
        None => return finish_failed("verify_no_root"),
    };
    let _exposure = expose(conn, now_ms)?;
    let measured = survey(fs, &root_path, &target, &|| false, &mut |_, _, _| {});
    if is_provider_off(&measured) {
        // 꺼진 제공자의 온라인 전용 폴더는 열거·속성 읽기가 실패해 합이 작게 나온다 — 그 값으로 "효과" 를 말하지 않는다
        if give_up {
            return finish_failed("verify_provider_off");
        }
        let next = now_ms.saturating_add(VERIFY_RETRY_MS);
        record::postpone_verify(conn, action_id, next)?;
        return Ok(VerifyOutcome::Postponed { due_at_ms: next });
    }
    let t = match measured {
        Ok(t) => t,
        Err(CloudError::InvalidPath("not_found")) => return finish_failed("verify_target_missing"),
        Err(_) => return finish_failed("verify_error"),
    };
    let before = row.bytes_before.and_then(|v| u64::try_from(v).ok()).unwrap_or(0);
    let freed = before.saturating_sub(t.bytes);
    let result = if freed == 0 {
        CloudActionResult::NoEffect
    } else if row.result == Some(CloudActionResult::Partial) {
        CloudActionResult::Partial
    } else {
        CloudActionResult::Verified
    };
    record::finish_verify(conn, action_id, Some(freed), result, now_ms, None)?;
    record::cloud_event(conn, actor, result != CloudActionResult::NoEffect, result.as_str(), now_ms);
    Ok(VerifyOutcome::Done { verified_freed_bytes: freed, result })
}

fn is_provider_off(measured: &Result<Tally, CloudError>) -> bool {
    match measured {
        Ok(t) => t.provider_not_running,
        Err(CloudError::Fs(e)) => e.code() == Some(ERROR_CLOUD_FILE_PROVIDER_NOT_RUNNING),
        Err(_) => false,
    }
}

/// 예약 시각이 된 재측정을 전부 돈다(시작 시 보충 + 느린 큐 — T4 가 부른다). 행마다 결과를 돌려준다.
pub fn run_due(conn: &Connection, fs: &dyn CloudFs, now_ms: i64) -> Result<Vec<(i64, Result<VerifyOutcome, CloudError>)>, CloudError> {
    let ids = record::due_actions(conn, now_ms)?;
    Ok(ids.into_iter().map(|id| (id, verify(conn, fs, id, Actor::Auto, now_ms))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::fsops::{ATTR_OFFLINE, ATTR_RECALL_ON_DATA_ACCESS, ATTR_REPARSE_POINT, ATTR_SPARSE_FILE};

    #[test]
    fn written_value_keeps_only_settable_bits_plus_unpinned() {
        // S-3 이 본 내려간 뒤 속성 0x501620 = ARCHIVE|SPARSE|REPARSE|OFFLINE|UNPINNED|RECALL_ON_DATA_ACCESS
        assert_eq!(attributes_to_write(0x0050_1620), ATTR_ARCHIVE | ATTR_UNPINNED);
        // 내려받아진 자리표시자(ARCHIVE|REPARSE_POINT = S-3 노출 모드 관측 0x420)
        assert_eq!(attributes_to_write(0x420), 0x0010_0020);
        let all_bad = ATTR_REPARSE_POINT | ATTR_SPARSE_FILE | ATTR_OFFLINE | ATTR_RECALL_ON_DATA_ACCESS | ATTR_PINNED | 0x10 | 0x800 | 0x4000;
        assert_eq!(attributes_to_write(all_bad), ATTR_UNPINNED, "재분석·희소·오프라인·회수·PINNED·폴더·압축·암호화는 넘기지 않음");
        assert_eq!(
            attributes_to_write(ATTR_READONLY | ATTR_HIDDEN | ATTR_SYSTEM | ATTR_TEMPORARY | ATTR_NOT_CONTENT_INDEXED),
            SETTABLE_MASK & !ATTR_ARCHIVE | ATTR_UNPINNED
        );
    }

    #[test]
    fn settable_constants_match_windows_crate() {
        use windows::Win32::Storage::FileSystem as f;
        assert_eq!(ATTR_TEMPORARY, f::FILE_ATTRIBUTE_TEMPORARY.0);
        assert_eq!(ATTR_NOT_CONTENT_INDEXED, f::FILE_ATTRIBUTE_NOT_CONTENT_INDEXED.0);
        assert_eq!(ATTR_PINNED, 0x0008_0000, "문서 524288");
        assert_eq!(ATTR_UNPINNED, 0x0010_0000, "문서 1048576");
        assert_eq!(ATTR_RECALL_ON_DATA_ACCESS, 0x0040_0000, "문서 4194304");
    }

    /// R3-D5: 적용 전 크기가 없는 옛 행(적용 도중 끊김)은 `no_effect` 가 아니라 판정 불가(`failed` + `verify_no_baseline`)로
    /// 닫힌다 — 그 행은 재지도 않는다(가짜 계층이 불리면 패닉).
    #[test]
    fn verify_closes_a_row_without_baseline_as_undecidable_not_no_effect() {
        struct NoFs;
        impl CloudFs for NoFs {
            fn walk(&self, _: &Path, _: &mut dyn FnMut(WalkEvent<'_>) -> Visit) -> Result<crate::storage::fsops::read::WalkSummary, FsError> {
                panic!("기준 없는 행은 걷지 않는다")
            }
            fn stat(&self, _: &Path) -> Result<HandleInfo, FsError> {
                panic!("기준 없는 행은 재지 않는다")
            }
            fn set_attributes(&self, _: &Path, _: u32) -> Result<(), FsError> {
                panic!("재측정은 쓰지 않는다")
            }
        }
        let mut conn = Connection::open_in_memory().unwrap();
        let tx = conn.transaction().unwrap();
        crate::db::migrate::apply_pending(&tx, 0, "0.1.0-test", 1).unwrap();
        tx.commit().unwrap();
        conn.execute(
            "INSERT INTO cloud_roots (provider_key, display_name, root_path, sync_root_id, detected_at_ms, last_seen_at_ms) \
             VALUES ('onedrive', 'OneDrive', 'C:\\pcdeck-test-root', 'OneDrive!test', 1, 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO cloud_actions (cloud_root_id, action_type, target_path, requested_at_ms, verify_due_at_ms, result) \
             VALUES (1, 'set_online_only', 'C:\\pcdeck-test-root', 10, 20, 'requested')",
            [],
        )
        .unwrap();
        let out = verify(&conn, &NoFs, 1, Actor::Auto, 1_000).unwrap();
        assert_eq!(out, VerifyOutcome::Done { verified_freed_bytes: 0, result: CloudActionResult::Failed });
        let row = record::get_action(&conn, 1).unwrap().unwrap();
        assert_eq!((row.result, row.note.as_deref(), row.verified_at_ms), (Some(CloudActionResult::Failed), Some("verify_no_baseline"), Some(1_000)));
        assert_eq!(record::due_actions(&conn, 10_000).unwrap(), Vec::<i64>::new(), "닫힌 행은 다시 재지 않는다");
        // 멱등: 다시 불러도 같은 값, 여전히 재지 않는다
        assert_eq!(verify(&conn, &NoFs, 1, Actor::Auto, 2_000).unwrap(), out);
    }

    #[test]
    fn under_root_is_component_wise_and_case_insensitive() {
        let root = Path::new(r"C:\Users\a\OneDrive");
        assert!(is_under_root(root, Path::new(r"C:\Users\a\OneDrive")));
        assert!(is_under_root(root, Path::new(r"c:\users\A\onedrive\사진\2024")));
        assert!(is_under_root(root, Path::new(r"\\?\C:\Users\a\OneDrive\x")));
        assert!(!is_under_root(root, Path::new(r"C:\Users\a\OneDrive2\x")), "이름 앞부분만 같은 형제");
        assert!(!is_under_root(root, Path::new(r"C:\Users\a")));
        assert!(!is_under_root(root, Path::new(r"D:\Users\a\OneDrive\x")));
        assert!(!is_under_root(Path::new(""), Path::new(r"C:\x")), "빈 루트는 아무것도 품지 않음");
    }
}
