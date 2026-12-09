//! 격리 항목 폴더의 사이드카 `pcdeck-item.json` (MASTERPLAN-R3 D-8) — DB 를 잃어도 사람이 되돌릴 수 있게, 그리고 점검의
//! "파일은 있는데 장부 없음" 판정용. **이동 전에** 쓴다(내용 해시는 아직 없음), 해시를 안 뒤 새 파일을 쓰고 디스크에
//! 반영한 다음 `fsops::r#move::commit_sidecar`(ReplaceFileW)로 바꿔 넣는다.
//!
//! 내용(손으로 만든 JSON 모듈): `format`(1) · `ledger_id` · `original_path` · `moved_at_ms` · `hash_kind` · `content_hash`
//! (없으면 null) · `volume_id` · `method`(`rename`/`copy`) · `is_directory`. 이 파일은 로컬 디스크에만 있다(밖으로 보내지 않음).

use super::QuarantineError;
use crate::json::{self, Value};
use crate::storage::fsops::r#move::{SIDECAR_NAME, SIDECAR_NEW_NAME, commit_sidecar};
use crate::storage::fsops::{FsError, verbatim_path};
use std::io::Write;
use std::path::Path;

/// 옮기는 방식.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// 같은 볼륨 이름 바꾸기
    Rename,
    /// 복사 → 해시 확인 → 원본 제거
    Copy,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Rename => "rename",
            Method::Copy => "copy",
        }
    }
}

/// 사이드카 내용.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sidecar {
    pub ledger_id: i64,
    pub original_path: String,
    pub moved_at_ms: i64,
    pub hash_kind: String,
    pub content_hash: Option<String>,
    pub volume_id: String,
    pub method: Option<Method>,
    pub is_directory: bool,
}

impl Sidecar {
    fn to_json(&self) -> String {
        let v = Value::object([
            ("format", Value::from(1i64)),
            ("ledger_id", Value::from(self.ledger_id)),
            ("original_path", Value::from(self.original_path.as_str())),
            ("moved_at_ms", Value::from(self.moved_at_ms)),
            ("hash_kind", Value::from(self.hash_kind.as_str())),
            ("content_hash", self.content_hash.as_deref().map_or(Value::Null, Value::from)),
            ("volume_id", Value::from(self.volume_id.as_str())),
            ("method", self.method.map_or(Value::Null, |m| Value::from(m.as_str()))),
            ("is_directory", Value::from(self.is_directory)),
        ]);
        json::to_string_pretty(&v)
    }
}

fn io(api: &'static str, e: &std::io::Error) -> QuarantineError {
    QuarantineError::Fs(FsError::os(api, i64::from(e.raw_os_error().unwrap_or(0))))
}

/// 새 사이드카(이미 있으면 실패 — 덮어쓰지 않는다). 디스크 반영까지.
pub fn write_new(item_dir: &Path, s: &Sidecar) -> Result<(), QuarantineError> {
    let path = verbatim_path(&item_dir.join(SIDECAR_NAME)).map_err(QuarantineError::Fs)?;
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| io("CreateFileW(sidecar)", &e))?;
    f.write_all(s.to_json().as_bytes()).map_err(|e| io("WriteFile(sidecar)", &e))?;
    f.sync_all().map_err(|e| io("FlushFileBuffers(sidecar)", &e))
}

/// 해시를 넣어 갱신: `.new` 를 쓰고 디스크에 반영한 뒤 바꿔 넣는다. `.new` 가 남아 있으면(이전 중단) 그 우리 임시 파일을
/// 새로 쓴다.
pub fn update(item_dir: &Path, s: &Sidecar) -> Result<(), QuarantineError> {
    let path = verbatim_path(&item_dir.join(SIDECAR_NEW_NAME)).map_err(QuarantineError::Fs)?;
    let mut f =
        std::fs::OpenOptions::new().write(true).create(true).truncate(true).open(&path).map_err(|e| io("CreateFileW(sidecar.new)", &e))?;
    f.write_all(s.to_json().as_bytes()).map_err(|e| io("WriteFile(sidecar.new)", &e))?;
    f.sync_all().map_err(|e| io("FlushFileBuffers(sidecar.new)", &e))?;
    drop(f);
    commit_sidecar(item_dir).map_err(QuarantineError::Fs)
}

/// 읽기. 없거나 모양이 틀리면 `None`.
pub fn read(item_dir: &Path) -> Option<Sidecar> {
    let path = verbatim_path(&item_dir.join(SIDECAR_NAME)).ok()?;
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > 256 * 1024 {
        return None;
    }
    let v = json::parse(std::str::from_utf8(&bytes).ok()?).ok()?;
    Some(Sidecar {
        ledger_id: v.get("ledger_id")?.as_i64()?,
        original_path: v.get("original_path")?.as_str()?.to_owned(),
        moved_at_ms: v.get("moved_at_ms")?.as_i64()?,
        hash_kind: v.get("hash_kind")?.as_str()?.to_owned(),
        content_hash: v.get("content_hash").and_then(Value::as_str).map(str::to_owned),
        volume_id: v.get("volume_id")?.as_str()?.to_owned(),
        method: match v.get("method").and_then(Value::as_str) {
            Some("rename") => Some(Method::Rename),
            Some("copy") => Some(Method::Copy),
            _ => None,
        },
        is_directory: v.get("is_directory").and_then(Value::as_bool).unwrap_or(false),
    })
}
