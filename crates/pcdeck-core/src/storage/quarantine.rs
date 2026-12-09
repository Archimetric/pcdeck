//! 격리 보관함 — 이동(2방식)·사이드카·볼륨 GUID 경로·원장 상태 머신·복원·영구 비우기·보존·점검·분리·시작 복구·보관함
//! 루트 후보·금지 위치·`quarantine_root` ack (F-03.8~F-03.12·F-03.20, MASTERPLAN-R3 D-8).
//!
//! | 모듈 | 내용 |
//! |---|---|
//! | [`ledger`] | `quarantine_ledger` 행·전이·이동 표(`MoveTicket` — 기록 먼저) |
//! | [`sidecar`] | 항목 폴더의 `pcdeck-item.json` |
//! | [`vault`] | 보관함 루트 해석·금지 위치·후보(F-03.12)·`quarantine_root` ack |
//! | [`r#move`] | 격리 이동(같은 볼륨 이름 바꾸기 / 다른 볼륨 복사 → 해시 → 원본 제거) + 원본 제거 이어하기 |
//! | [`restore`] | 복원(F-03.9 — 덮어쓰지 않음, `이름 (복원 1)`) + 복원 이어하기 |
//! | [`purge`] | 영구 비우기(미리보기 토큰 + 확인 문구) |
//! | [`check`] | 원장 점검(F-03.11)·분리(F-03.20)·목록(`quarantine.list`)·알림 |
//! | [`recover`] | 시작 시 복구(D-8 상태 머신 표) |
//!
//! 자동 삭제는 없다: 시간이 지나도 지우지 않고(보존 30일 = "영구 삭제 후보" 배지만), 판정이 안 되는 행은 "원장 불일치" 로
//! 사람에게 보인다. 지우는 길은 해시가 같은 사본의 한쪽(증서)과 사용자가 확인 문구를 입력한 비우기뿐이다.

pub mod check;
pub mod ledger;
pub mod r#move;
pub mod purge;
pub mod recover;
pub mod restore;
pub mod sidecar;
pub mod vault;

use crate::storage::fault::FaultHook;
use crate::storage::fsops::FsError;
use crate::storage::fsops::remove::ProofError;
use crate::storage::pathguard::PathRefusal;
use std::fmt;

/// 보존 기간 30일(D-8 — 설정 키 없음, 03 정정). 지나면 "영구 삭제 후보" 배지만.
pub const RETENTION_MS: i64 = 30 * 86_400_000;

/// 격리·복원·비우기 공통 선택.
#[derive(Clone, Copy)]
pub struct QuarantineOptions<'a> {
    /// 시험 전용 중단 훅(운영 = 없음)
    pub fault: Option<&'a FaultHook>,
    /// 같은 볼륨이어도 복사 방식으로(시험 주입 — 이 PC 의 다른 볼륨에 시험 파일을 둘 수 없어서. 운영 = `false`).
    /// 복사 방식은 더 보수적이다(복사 → 해시 → 확인된 원본 제거). `same_volume` 칸은 실제 볼륨 비교값 그대로.
    pub force_copy: bool,
    /// 보존 기간(운영 = [`RETENTION_MS`], AC-15 시험 = 1분 주입)
    pub retention_ms: i64,
}

impl Default for QuarantineOptions<'_> {
    fn default() -> Self {
        QuarantineOptions { fault: None, force_copy: false, retention_ms: RETENTION_MS }
    }
}

impl fmt::Debug for QuarantineOptions<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QuarantineOptions")
            .field("fault", &self.fault.is_some())
            .field("force_copy", &self.force_copy)
            .field("retention_ms", &self.retention_ms)
            .finish()
    }
}

/// 격리·복원·비우기 오류(경로 없음).
#[derive(Debug)]
pub enum QuarantineError {
    /// 시험 중단 훅이 멈췄다(DB·파일은 그 순간 상태 그대로 — 재시작 복구가 마감)
    Interrupted,
    Fs(FsError),
    Proof(ProofError),
    Path(PathRefusal),
    Db(rusqlite::Error),
    /// 원장 행이 없다
    NotFound,
    /// 지금 상태에서는 할 수 없다(이미 복원·비움·진행 중 등)
    State,
    /// 보관함 드라이브가 분리되어 있다(F-03.20 — IF-09 `VOLUME_DETACHED`)
    VolumeDetached,
    /// 보관함에 격리본이 없다
    QuarantineFileMissing,
    /// 격리본 해시가 원장과 다르다
    HashMismatch,
    /// C-1 실제 읽기 모드 — OS 변경 금지(`LOCAL_REFUSED`)
    LocalRefused,
    /// 비우기 확인 문구 불일치(`INVALID_REQUEST`)
    ConfirmText,
    /// 비우기 미리보기 토큰 없음·만료(`PREVIEW_EXPIRED`)
    PreviewExpired,
}

impl fmt::Display for QuarantineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            QuarantineError::Interrupted => f.write_str("interrupted"),
            QuarantineError::Fs(e) => write!(f, "{e}"),
            QuarantineError::Proof(e) => write!(f, "{e}"),
            QuarantineError::Path(e) => write!(f, "{e}"),
            QuarantineError::Db(e) => write!(f, "quarantine log record failed: {e}"),
            QuarantineError::NotFound => f.write_str("quarantine log row not found"),
            QuarantineError::State => f.write_str("not allowed in the current state"),
            QuarantineError::VolumeDetached => f.write_str("vault drive is disconnected"),
            QuarantineError::QuarantineFileMissing => f.write_str("quarantined copy missing from the vault"),
            QuarantineError::HashMismatch => f.write_str("quarantined copy differs from the record"),
            QuarantineError::LocalRefused => f.write_str("read-only measuring mode does not change files"),
            QuarantineError::ConfirmText => f.write_str("confirmation text does not match"),
            QuarantineError::PreviewExpired => f.write_str("preview expired"),
        }
    }
}

impl std::error::Error for QuarantineError {}

impl From<rusqlite::Error> for QuarantineError {
    fn from(e: rusqlite::Error) -> Self {
        QuarantineError::Db(e)
    }
}

impl From<FsError> for QuarantineError {
    fn from(e: FsError) -> Self {
        QuarantineError::Fs(e)
    }
}

impl From<ProofError> for QuarantineError {
    fn from(e: ProofError) -> Self {
        QuarantineError::Proof(e)
    }
}

/// 훅이 중단을 요구하면 `Err(Interrupted)`.
pub(crate) fn fault(opts: &QuarantineOptions<'_>, p: crate::storage::fault::FaultPoint) -> Result<(), QuarantineError> {
    if crate::storage::fault::hit(opts.fault, p) { Err(QuarantineError::Interrupted) } else { Ok(()) }
}

/// `quarantine_event` 기록(경로 없음 — 03 §4.5 키: `event`·`same_volume`·`ledger_id`).
pub(crate) fn log_event(conn: &rusqlite::Connection, event: &str, same_volume: bool, ledger_id: i64, now: i64) {
    use crate::event_log::{self, Actor, EventKind, EventRecord, Level};
    let rec = EventRecord::new(EventKind::QuarantineEvent, Level::Info, Actor::User, now)
        .detail("event", event)
        .detail("same_volume", i64::from(same_volume))
        .detail("ledger_id", ledger_id);
    let _ = event_log::write(conn, &rec);
}
