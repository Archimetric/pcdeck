//! DPAPI 감싸기·풀기 한 곳 — 달력 주소(`calendar::secret`)·설치 토큰(`claude::token`)·기기 열쇠(`peers::keys`)가 같이 쓴다.
//!
//! - 범위·플래그: `CryptProtectData`/`CryptUnprotectData` 를 현재 사용자 범위(`CRYPTPROTECT_LOCAL_MACHINE` 아님)와
//!   `CRYPTPROTECT_UI_FORBIDDEN` 하나로만 부른다. 설명 문자열·예약·프롬프트는 없다(`None`). 엔트로피는 부르는 쪽 상수(비밀 아님 —
//!   덩어리끼리 섞이지 않게). 공식 문서 대조는 `claude::token`·`peers::keys` 머리말과 같다(learn.microsoft.com
//!   "CryptProtectData"/"CryptUnprotectData": 출력 `pbData` 는 `LocalFree` 로 푼다).
//! - **비밀 버퍼 규칙(셋 중 가장 엄격한 쪽으로 하나)**: DPAPI 가 준 출력 버퍼는 [`LocalBlob`] 이 쥐고, drop 에서 **언제나**
//!   먼저 0 으로 지운 뒤(`sec::wipe` — volatile 쓰기) `LocalFree` 로 한 번 푼다. 풀린 평문은 [`unprotect_with`] 의 콜백 안에서만
//!   보이고, 콜백이 돌아오든 panic 하든 그 뒤에 지워지고 풀린다. 감싼 덩어리(암호문)도 같은 길로 지운다 — 갈래를 두지 않는다.
//! - 오류 값은 Win32 번호뿐이다(0 = 입력 길이가 `u32` 를 넘음). 평문·덩어리를 오류에 싣지 않는다.

use crate::claude::receiver::sec::{wipe, win32_of};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};

/// DPAPI 가 `LocalAlloc` 으로 준 출력 버퍼 — drop 에서 지우고 한 번 푼다.
struct LocalBlob(CRYPT_INTEGER_BLOB);

impl LocalBlob {
    fn bytes(&mut self) -> &mut [u8] {
        if self.0.pbData.is_null() {
            return &mut [];
        }
        // SAFETY: 성공한 DPAPI 호출이 채운 자리 — pbData 는 cbData 바이트의 LocalAlloc 버퍼이고 이 값만 쥐고 있다.
        unsafe { std::slice::from_raw_parts_mut(self.0.pbData, self.0.cbData as usize) }
    }
}

impl Drop for LocalBlob {
    fn drop(&mut self) {
        if self.0.pbData.is_null() {
            return;
        }
        wipe(self.bytes());
        // SAFETY: DPAPI 가 준 버퍼를 한 번만 푼다(이 뒤로 pbData 를 쓰지 않는다).
        unsafe {
            let _ = LocalFree(Some(HLOCAL(self.0.pbData.cast())));
        }
        self.0.pbData = std::ptr::null_mut();
    }
}

/// 읽기 전용 입력을 DPAPI 입력 구조로(함수가 쓰지 않는다). 길이가 `u32` 를 넘으면 0.
fn input_blob(data: &[u8]) -> Result<CRYPT_INTEGER_BLOB, u32> {
    let len = u32::try_from(data.len()).map_err(|_| 0u32)?;
    Ok(CRYPT_INTEGER_BLOB { cbData: len, pbData: data.as_ptr().cast_mut() })
}

/// `plain` 을 DPAPI(현재 사용자 범위)로 감싼 덩어리. 실패 = Win32 오류 번호(0 = 길이).
pub(crate) fn protect(plain: &[u8], entropy: &[u8]) -> Result<Vec<u8>, u32> {
    let input = input_blob(plain)?;
    let entropy = input_blob(entropy)?;
    let mut out = LocalBlob(CRYPT_INTEGER_BLOB::default());
    // SAFETY: 입력·엔트로피는 함수 동안 살아 있는 읽기 전용 버퍼, 설명·예약·프롬프트 없음, out 은 출력 자리(drop 에서 푼다).
    unsafe { CryptProtectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out.0) }
        .map_err(|e| win32_of(&e))?;
    Ok(out.bytes().to_vec())
}

/// 덩어리를 풀어 평문을 `f` 에게만 보여 준다. `f` 가 돌아온 뒤(또는 panic 으로 풀릴 때) 평문 버퍼를 지우고 푼다.
/// `f` 가 평문을 복사하면 그 사본을 지우는 것은 부르는 쪽 몫이다(`SecretText`·`SecretBytes`·`InstallToken` 이 drop 에서 지운다).
/// 실패 = Win32 오류 번호(0 = 길이) — 변조·손상·다른 사용자·다른 엔트로피.
pub(crate) fn unprotect_with<T>(blob: &[u8], entropy: &[u8], f: impl FnOnce(&[u8]) -> T) -> Result<T, u32> {
    let input = input_blob(blob)?;
    let entropy = input_blob(entropy)?;
    let mut out = LocalBlob(CRYPT_INTEGER_BLOB::default());
    // SAFETY: 위와 같음. 설명 문자열은 받지 않는다(None).
    unsafe { CryptUnprotectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out.0) }
        .map_err(|e| win32_of(&e))?;
    Ok(f(out.bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const E1: &[u8] = b"pcdeck/test/dpapi-1";
    const E2: &[u8] = b"pcdeck/test/dpapi-2";

    #[test]
    fn round_trip_shows_plaintext_only_inside_the_callback() {
        let blob = protect(b"secret-bytes-123", E1).unwrap();
        assert!(!blob.windows(16).any(|w| w == b"secret-bytes-123"), "덩어리에 평문이 그대로 있으면 안 된다");
        let got = unprotect_with(&blob, E1, |p| p.to_vec()).unwrap();
        assert_eq!(got, b"secret-bytes-123");
    }

    #[test]
    fn wrong_entropy_and_tampered_blob_fail_without_calling_back() {
        let blob = protect(b"x", E1).unwrap();
        let mut called = false;
        assert!(unprotect_with(&blob, E2, |_| called = true).is_err());
        let mut bad = blob.clone();
        let mid = bad.len() / 2;
        bad[mid] ^= 0xFF;
        assert!(unprotect_with(&bad, E1, |_| called = true).is_err());
        assert!(unprotect_with(&[], E1, |_| called = true).is_err());
        assert!(!called, "실패면 콜백을 부르지 않는다");
    }

    #[test]
    fn empty_plaintext_round_trips() {
        let blob = protect(&[], E1).unwrap();
        assert_eq!(unprotect_with(&blob, E1, |p| p.len()).unwrap(), 0);
    }

    #[test]
    fn panic_in_callback_still_releases_the_buffer() {
        let blob = protect(b"panic-path", E1).unwrap();
        let r = std::panic::catch_unwind(|| unprotect_with(&blob, E1, |_| panic!("callback")));
        assert!(r.is_err());
        // 같은 덩어리를 다시 풀 수 있다(앞 호출의 버퍼 정리가 아무것도 망가뜨리지 않았다).
        assert_eq!(unprotect_with(&blob, E1, |p| p.to_vec()).unwrap(), b"panic-path");
    }
}
