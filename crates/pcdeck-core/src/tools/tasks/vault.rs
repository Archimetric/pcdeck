//! 지운 예약 작업 정의의 보관 파일 (SPEC-R12 불변식 4 · §10 M-1 · L-8).
//!
//! - 자리 = pcdeck 데이터 폴더 `tools-vault\tasks\<sha256>.xml`(이름 = 내용 해시 64소문자). 이 폴더는 진단·요약 내보내기 밖이다(M-7 ③ — 내보내기는
//!   DB 의 허용 목록 필드만 쓴다). ACL 은 데이터 폴더 상속 그대로(그 사용자·SYSTEM·Administrators), 두 폴더 중 하나라도 재분석 지점이면 쓰지도
//!   읽지도 않는다(L-8).
//! - 내용 = `get_Xml` 이 돌려준 글자를 **UTF-16LE + BOM(FF FE)** 바이트로(Windows 가 내보내는 작업 XML 은 `encoding="UTF-16"` 선언을 단다 —
//!   그 선언과 바이트 형식을 맞춘다). 제품은 이 XML 을 해석하지 않는다(L-7) — 되돌리기는 같은 글자를 Windows 에 다시 해석시킨다.
//! - 저장 = `CREATE_NEW`(덮어쓰기 없음) → 쓰기 → 버퍼 비우기 → **다시 열어 읽은 바이트의 해시 = 이름** 확인. 같은 이름 파일이 이미 있으면(같은 정의를
//!   전에 보관함) 쓰지 않고 그 파일의 해시만 확인한다. 해시가 다르면(쓰다 끊긴 반쪽 파일 등) 실패 — 삭제를 하지 않는다(fail-closed). 이 모듈은
//!   파일을 지우거나 옮기지 않는다(정리 경로 검사기 ①②).
//! - 읽기(되돌리기) = 파일을 **한 번 열어 그 핸들로** 읽은 바이트의 해시가 파일 이름과 변경 기록의 `artifact_ref` **둘 다**와 같을 때만 바이트를
//!   돌려준다(M-1). 이 해시는 우발 손상·다른 계정 변조를 막는 장치이고 **같은 계정 악성 코드는 막지 못한다(T5)**.
//! - 보관 파일은 지우지 않는다(삭제 원칙). 보존·정리 정책은 v1.3 원장 줄(L-8) — 화면은 '보관 파일 n개 · 작업 정의 원문이 들어 있습니다'.

use super::model::valid_sha256_hex;
use crate::storage::fsops::hash::{hex, sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// 보관 파일 하나의 크기 상한(작업 XML 은 보통 수 KB — 넘으면 보관하지 않고 삭제도 하지 않는다).
pub const MAX_VAULT_BYTES: usize = 4 * 1024 * 1024;
/// UTF-16LE BOM.
pub const BOM: [u8; 2] = [0xFF, 0xFE];
/// 보관 파일 확장자.
pub const EXT: &str = "xml";

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// 보관 오류(경로·내용 없음).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VaultError {
    /// 폴더 만들기·파일 열기·쓰기·읽기 실패
    Io,
    /// 폴더가 재분석 지점
    Reparse,
    /// 파일이 없다
    Missing,
    /// 읽은 바이트의 해시가 이름 또는 기록과 다르다(`vault_mismatch`)
    Mismatch,
    /// 크기 상한을 넘거나 비었다
    TooLarge,
    /// 해시 계산 실패
    Hash,
}

/// 작업 XML 글자 → 보관 바이트(UTF-16LE + BOM).
pub fn encode(xml: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + xml.len() * 2);
    out.extend_from_slice(&BOM);
    for u in xml.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

/// 보관 바이트 → 글자. BOM 없음·홀수 길이·잘못된 UTF-16·NUL 포함이면 `None`.
pub fn decode(bytes: &[u8]) -> Option<String> {
    let body = bytes.strip_prefix(&BOM)?;
    if body.len() % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = body.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let s = String::from_utf16(&units).ok()?;
    (!s.contains('\0') && !s.is_empty()).then_some(s)
}

/// 바이트의 SHA-256(64소문자).
pub fn digest(bytes: &[u8]) -> Result<String, VaultError> {
    sha256(bytes).map(|d| hex(&d)).map_err(|_| VaultError::Hash)
}

fn is_reparse(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
}

/// 보관 자리(`<데이터 폴더>\tools-vault\tasks`).
#[derive(Clone, Debug)]
pub struct Vault {
    dir: PathBuf,
}

impl Vault {
    pub fn new(dir: PathBuf) -> Vault {
        Vault { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path_of(&self, sha: &str) -> PathBuf {
        self.dir.join(format!("{sha}.{EXT}"))
    }

    /// 보관 폴더와 그 부모(`tools-vault`)가 재분석 지점이 아닌가.
    fn dirs_ok(&self) -> Result<(), VaultError> {
        let parent = self.dir.parent();
        if is_reparse(&self.dir) || parent.is_some_and(is_reparse) {
            return Err(VaultError::Reparse);
        }
        Ok(())
    }

    /// 보관한다 → 해시(64소문자). 머리말의 저장 절차.
    pub fn store(&self, bytes: &[u8]) -> Result<String, VaultError> {
        if bytes.len() <= BOM.len() || bytes.len() > MAX_VAULT_BYTES {
            return Err(VaultError::TooLarge);
        }
        let sha = digest(bytes)?;
        self.dirs_ok()?;
        std::fs::create_dir_all(&self.dir).map_err(|_| VaultError::Io)?;
        self.dirs_ok()?;
        let path = self.path_of(&sha);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                f.write_all(bytes).map_err(|_| VaultError::Io)?;
                f.sync_all().map_err(|_| VaultError::Io)?;
            }
            // 같은 이름 = 같은 내용이어야 한다 — 쓰지 않고 아래에서 해시만 확인한다(덮어쓰기 없음)
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(VaultError::Io),
        }
        let back = self.read_verified(&sha, &sha)?;
        if back != bytes {
            return Err(VaultError::Mismatch);
        }
        Ok(sha)
    }

    /// 파일을 한 번 열어 그 핸들로 읽고, 해시가 파일 이름(`name_sha`)과 기록(`record_sha`) 둘 다와 같을 때만 바이트를 돌려준다(M-1).
    pub fn read_verified(&self, name_sha: &str, record_sha: &str) -> Result<Vec<u8>, VaultError> {
        if !valid_sha256_hex(name_sha) || !valid_sha256_hex(record_sha) {
            return Err(VaultError::Mismatch);
        }
        self.dirs_ok()?;
        let path = self.path_of(name_sha);
        if is_reparse(&path) {
            return Err(VaultError::Reparse);
        }
        let mut f = match std::fs::File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(VaultError::Missing),
            Err(_) => return Err(VaultError::Io),
        };
        let mut bytes = Vec::new();
        (&mut f).take(MAX_VAULT_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|_| VaultError::Io)?;
        if bytes.len() > MAX_VAULT_BYTES {
            return Err(VaultError::TooLarge);
        }
        let got = digest(&bytes)?;
        if got != name_sha || got != record_sha {
            return Err(VaultError::Mismatch);
        }
        Ok(bytes)
    }

    /// 보관 파일 수(`*.xml` — L-8 안내 문구). 폴더가 없으면 0.
    pub fn count(&self) -> usize {
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return 0 };
        rd.flatten()
            .filter(|e| {
                let name = e.file_name().to_string_lossy().to_lowercase();
                name.strip_suffix(".xml").is_some_and(valid_sha256_hex)
            })
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode_round_trip_and_rejects() {
        let xml = "<?xml version=\"1.0\" encoding=\"UTF-16\"?><Task>한글 ✓</Task>";
        let b = encode(xml);
        assert_eq!(&b[..2], &BOM);
        assert_eq!(decode(&b).as_deref(), Some(xml));
        assert_eq!(decode(&b[2..]), None, "BOM 없음");
        assert_eq!(decode(&b[..b.len() - 1]), None, "홀수 길이");
        assert_eq!(decode(&encode("")), None, "빈 글자");
        assert_eq!(decode(&encode("a\0b")), None, "NUL");
        assert_eq!(decode(&[0xFF, 0xFE, 0x00, 0xD8]), None, "짝 없는 대리 글자");
    }

    #[test]
    fn digest_is_lowercase_hex() {
        let d = digest(b"abc").unwrap();
        assert_eq!(d, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
