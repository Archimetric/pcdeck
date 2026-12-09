//! 확인·내려받기 한 번의 검증 순서 (SPEC-R6 §4.3) — 스레드·DB 없이 순서만. 작업 스레드(`service.rs`)가 부르고 결과를 기록한다.
//!
//! ```text
//! 호스트(HOST_MISMATCH) → 크기·바깥 JSON·base64(SIGNATURE_INVALID) → 서명(SIGNATURE_INVALID) → payload 모양(SIGNATURE_INVALID)
//!   → 버전 > 현재 그리고 ≥ 검증 통과 최고(DOWNGRADE · 같은 최고 버전이면 "최신" — 거부 기록 없음) → OS 빌드(OS_TOO_OLD)
//!   → [지금 설치] 뒤에만 내려받기 → 크기·SHA-256(HASH_MISMATCH). 연결 실패 = NETWORK.
//! ```

use super::files::{FileError, MAX_INSTALLER_BYTES, PartFile, ReadyInstaller};
use super::keys::Keyring;
use super::manifest::{self, MAX_LIST_BYTES, Offer};
use super::redirect::{self, GetError, Limits, Target};
use super::source::{Host, Source};
use super::state::Reason;
use super::transport::{Purpose, Transport};
use super::version::Version;
use std::path::Path;
use std::time::Duration;

/// 목록 받기 전체 시간(§4.1).
pub const LIST_TOTAL: Duration = Duration::from_secs(15);
/// 설치 파일 받기 전체 시간(§4.1).
pub const INSTALLER_TOTAL: Duration = Duration::from_secs(180);

/// 확인 한 번의 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckOutcome {
    /// 새 버전 — 설치는 사용자가 누를 때만
    Available(Offer),
    /// 지금 버전이 최신(같은 최고 버전 — 거부 기록 없음)
    UpToDate,
    /// 거부. `offered` = 서명이 맞았을 때의 버전(서명 전 실패면 `None`), `detail` = 진단 식별자
    Rejected { reason: Reason, offered: Option<Version>, detail: &'static str },
}

/// 확인 결과 + 기억할 "검증 통과 최고 버전"(버전 단계를 통과했을 때만).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckReport {
    pub outcome: CheckOutcome,
    pub verified: Option<Version>,
}

fn rejected(reason: Reason, offered: Option<Version>, detail: &'static str) -> CheckReport {
    CheckReport { outcome: CheckOutcome::Rejected { reason, offered, detail }, verified: None }
}

/// 버전 판정(§4.3 `[R-1]`). `highest` = 지금까지 검증을 통과한 가장 높은 버전(없으면 현재 버전으로 본다).
pub fn version_decision(offered: Version, current: Version, highest: Option<Version>) -> Result<bool, ()> {
    let floor = highest.map_or(current, |h| h.max(current));
    if offered > current && offered >= floor {
        Ok(true)
    } else if offered == current && floor == current {
        Ok(false) // 최신 — 조용히 끝
    } else {
        Err(()) // DOWNGRADE
    }
}

/// 목록을 받아 검증한다(설치 단계 0 — 내려받기는 [`download`] 따로).
pub fn check_list(
    transport: &mut dyn Transport,
    keys: &Keyring,
    source: &Source,
    current: Version,
    highest: Option<Version>,
    os_build: u32,
) -> CheckReport {
    let Some(start) = Target::new(Host::GitHub, &source.list_path()) else {
        return rejected(Reason::HostMismatch, None, "list_path");
    };
    let mut body: Vec<u8> = Vec::new();
    let limits = Limits { max_body: MAX_LIST_BYTES as u64, total: LIST_TOTAL };
    let got = redirect::get(transport, start, Purpose::List, limits, &mut |chunk| {
        body.extend_from_slice(chunk);
        true
    });
    match got {
        Ok(()) => {}
        Err(GetError::HostMismatch) => return rejected(Reason::HostMismatch, None, "location"),
        Err(GetError::TooLarge) => return rejected(Reason::SignatureInvalid, None, "too_large"),
        Err(GetError::Network | GetError::SinkStopped) => return rejected(Reason::Network, None, "network"),
    }
    let offer = match manifest::verify(&body, keys, source) {
        Ok(o) => o,
        Err(r) => return rejected(Reason::SignatureInvalid, None, r.detail),
    };
    match version_decision(offer.version, current, highest) {
        Err(()) => return rejected(Reason::Downgrade, Some(offer.version), "downgrade"),
        Ok(false) => return CheckReport { outcome: CheckOutcome::UpToDate, verified: None },
        Ok(true) => {}
    }
    let verified = Some(offer.version);
    if u64::from(os_build) < offer.min_os_build {
        return CheckReport {
            outcome: CheckOutcome::Rejected { reason: Reason::OsTooOld, offered: Some(offer.version), detail: "os_build" },
            verified,
        };
    }
    CheckReport { outcome: CheckOutcome::Available(offer), verified }
}

/// 내려받기 실패.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadFail {
    Rejected(Reason, &'static str),
    /// 디스크 쓰기 실패(거부 사유 아님)
    Disk(FileError),
}

/// [지금 설치] 뒤 설치 파일 받기 → 크기·해시 대조 → 핸들을 쥔 준비 파일.
pub fn download(transport: &mut dyn Transport, offer: &Offer, dir: &Path) -> Result<ReadyInstaller, DownloadFail> {
    if offer.size > MAX_INSTALLER_BYTES {
        return Err(DownloadFail::Rejected(Reason::HashMismatch, "size_over_limit"));
    }
    let Some(start) = Target::new(Host::GitHub, offer.download_path()) else {
        return Err(DownloadFail::Rejected(Reason::HostMismatch, "download_path"));
    };
    let mut part = PartFile::create(dir, offer.version, offer.size).map_err(DownloadFail::Disk)?;
    let limits = Limits { max_body: offer.size, total: INSTALLER_TOTAL };
    let got = redirect::get(transport, start, Purpose::Installer, limits, &mut |chunk| part.write(chunk));
    match got {
        Ok(()) => {}
        Err(GetError::HostMismatch) => return Err(DownloadFail::Rejected(Reason::HostMismatch, "location")),
        Err(GetError::TooLarge) => return Err(DownloadFail::Rejected(Reason::HashMismatch, "too_large")),
        Err(GetError::Network) => return Err(DownloadFail::Rejected(Reason::Network, "network")),
        Err(GetError::SinkStopped) => {
            return Err(match part.error() {
                Some(FileError::Size) | None => DownloadFail::Rejected(Reason::HashMismatch, "size"),
                Some(e) => DownloadFail::Disk(e),
            });
        }
    }
    part.finish(offer.size, &offer.sha256).map_err(|e| match e {
        FileError::Size => DownloadFail::Rejected(Reason::HashMismatch, "size"),
        FileError::Hash => DownloadFail::Rejected(Reason::HashMismatch, "sha256"),
        other => DownloadFail::Disk(other),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_rules() {
        let v = |a, b, c| Version(a, b, c);
        let cur = v(1, 2, 0);
        assert_eq!(version_decision(v(1, 3, 0), cur, None), Ok(true));
        assert_eq!(version_decision(v(1, 3, 0), cur, Some(v(1, 3, 0))), Ok(true), "같은 최고 버전(아직 설치 안 함)은 다시 제안");
        assert_eq!(version_decision(v(1, 2, 0), cur, None), Ok(false), "같은 버전 = 최신");
        assert_eq!(version_decision(v(1, 2, 0), cur, Some(v(1, 2, 0))), Ok(false));
        assert_eq!(version_decision(v(1, 1, 9), cur, None), Err(()), "낮은 버전");
        assert_eq!(version_decision(v(1, 3, 0), cur, Some(v(1, 4, 0))), Err(()), "기억한 최고보다 낮음");
        assert_eq!(version_decision(v(1, 2, 0), cur, Some(v(1, 4, 0))), Err(()), "옛 목록(현재 = 제안, 최고는 더 높음)");
        assert_eq!(version_decision(v(1, 3, 0), cur, Some(v(1, 0, 0))), Ok(true), "기억 값이 현재보다 낮으면 현재가 바닥");
    }
}
