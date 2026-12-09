//! 신뢰 판정 (F-03.15, MASTERPLAN-R3 D-11).
//!
//! - **OneDrive 개인 계정 루트만 `verified`** — R0 S-3 이 실측한 범위(개인 계정 1개, Windows 11 25H2).
//! - OneDrive 업무·학교 계정은 실측 전이라 `experimental`(S-3 "못 한 것"). 그 밖 제공자도 전부 `experimental`.
//! - 판별 근거 = 동기화 루트 ID 의 계정 칸. 공식 문서(`StorageProviderSyncRootInfo.Id`, learn.microsoft.com
//!   2026-11-12): "An identifier in the form: [Storage Provider ID]![Windows SID]![Account ID]", 예시
//!   `"OneDrive!S-1-1234!Personal"`. 그래서 제공자 칸이 `OneDrive` 이고 계정 칸이 `Personal` 이면 개인 계정으로 본다.
//!   계정 칸 뒤에 `|` 로 다른 식별자가 붙는 등록이 있을 수 있어 `|` 앞만 본다(문서 밖 형식 — 관측 전).
//!   업무 계정의 표식(`Business1` 등)은 문서에 없으므로 **`Personal` 이 아닌 모든 값 = experimental**(판별 실패 = 보수 쪽).
//! - `unsupported` 는 이 판정이 만들지 않는다(DDL 값은 남겨 둠 — 실측에서 동작하지 않는다고 확인된 제공자용).

use super::roots::{ProviderKey, SyncRootId};
use crate::storage::types::CloudTrust;

/// 문서 예시의 개인 계정 표식.
pub const PERSONAL_ACCOUNT: &str = "Personal";

/// 동기화 루트 ID 로 신뢰 수준을 정한다.
pub fn trust_of(id: &SyncRootId) -> CloudTrust {
    if id.provider_key() != ProviderKey::OneDrive {
        return CloudTrust::Experimental;
    }
    match id.account.as_deref() {
        Some(account) => {
            let kind = account.split('|').next().unwrap_or("");
            if kind.eq_ignore_ascii_case(PERSONAL_ACCOUNT) {
                CloudTrust::Verified
            } else {
                CloudTrust::Experimental
            }
        }
        None => CloudTrust::Experimental,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: &str) -> CloudTrust {
        trust_of(&SyncRootId::parse(id))
    }

    #[test]
    fn only_onedrive_personal_is_verified() {
        assert_eq!(t("OneDrive!S-1-1234!Personal"), CloudTrust::Verified, "문서 예시 그대로");
        assert_eq!(t("OneDrive!S-1-5-21-1-2-3-1001!Personal|abcdef0123"), CloudTrust::Verified);
        assert_eq!(t("onedrive!S-1-5-21-1-2-3-1001!personal"), CloudTrust::Verified, "대소문자 무시");
        assert_eq!(t("OneDrive!S-1-5-21-1-2-3-1001!Business1"), CloudTrust::Experimental, "업무 계정 = 실측 전");
        assert_eq!(t("OneDrive!S-1-5-21-1-2-3-1001!Business1|{0000}"), CloudTrust::Experimental);
        assert_eq!(t("OneDrive!S-1-5-21-1-2-3-1001!"), CloudTrust::Experimental, "계정 칸 비어 있음 = 판별 실패");
        assert_eq!(t("OneDrive!S-1-5-21-1-2-3-1001"), CloudTrust::Experimental, "칸 모자람 = 판별 실패");
        assert_eq!(t("OneDrive"), CloudTrust::Experimental);
        assert_eq!(t("OneDrivePersonal!S-1-2!Personal"), CloudTrust::Experimental, "제공자 칸은 정확히 OneDrive");
        assert_eq!(t("Dropbox!S-1-5-21-1!Personal"), CloudTrust::Experimental, "다른 제공자는 계정 칸과 무관");
        assert_eq!(t("GoogleDrive!S-1-5-21-1!x@y"), CloudTrust::Experimental);
    }
}
