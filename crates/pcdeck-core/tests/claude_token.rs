//! R4-T2 설치 토큰 (MASTERPLAN-R4 D-3) — DPAPI 감싸기·파일·ACL·상수 시간 비교.
//! 시험 폴더는 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더(RG5). 지우지 않는다(삭제 금지 — %TEMP% 재생성물).
//! 토큰 값은 출력하지 않는다(개발 규칙 §16) — 비교는 바이트로만.

mod common;

use pcdeck_core::claude::receiver::sec;
use pcdeck_core::claude::token::{self, InstallToken, TOKEN_HEX_LEN, TokenError};
use std::path::Path;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{ConvertSecurityDescriptorToStringSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{DACL_SECURITY_INFORMATION, GetFileSecurityW, PSECURITY_DESCRIPTOR};
use windows::core::{HSTRING, PWSTR};

fn hex_of(t: &InstallToken) -> Vec<u8> {
    let mut v = Vec::new();
    t.append_hex(&mut v);
    v
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

fn unhex(h: &[u8]) -> Vec<u8> {
    h.chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap()).collect()
}

/// 파일의 DACL 을 SDDL 로.
fn dacl_sddl(path: &Path) -> String {
    let wide = HSTRING::from(path.as_os_str());
    let mut need = 0u32;
    let _ = unsafe { GetFileSecurityW(&wide, DACL_SECURITY_INFORMATION.0, None, 0, &mut need) };
    assert!(need > 0);
    let mut buf = vec![0u64; (need as usize).div_ceil(8)];
    let sd = PSECURITY_DESCRIPTOR(buf.as_mut_ptr().cast());
    unsafe { GetFileSecurityW(&wide, DACL_SECURITY_INFORMATION.0, Some(sd), need, &mut need) }.ok().unwrap();
    let mut text = PWSTR::null();
    unsafe { ConvertSecurityDescriptorToStringSecurityDescriptorW(sd, SDDL_REVISION_1, DACL_SECURITY_INFORMATION, &mut text, None) }
        .unwrap();
    let s = unsafe { text.to_string() }.unwrap();
    unsafe {
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
    }
    s
}

fn my_sid() -> String {
    sec::current_user().unwrap().sid_string().unwrap()
}

/// 보호된(상속 끊은) DACL 에 ACE 가 정확히 둘: 현재 사용자 FA · SYSTEM FA. 제어 플래그는 `P`(보호) 필수,
/// `AI`(자동 상속 표시 — SetNamedSecurityInfo 가 붙임)는 있어도 된다 — 상속 ACE 는 없어야 한다.
fn assert_private(sddl: &str) {
    let (flags, aces) = sddl.split_at(sddl.find('(').unwrap());
    assert!(flags == "D:P" || flags == "D:PAI", "보호된 DACL: {sddl}");
    assert_eq!(aces, format!("(A;;FA;;;{})(A;;FA;;;SY)", my_sid()), "소유자·SYSTEM 전용: {sddl}");
    assert!(!aces.contains(";ID;"), "상속된 ACE 없음");
}

#[test]
fn generate_is_random_and_debug_hides_value() {
    let a = InstallToken::generate().unwrap();
    let b = InstallToken::generate().unwrap();
    assert_ne!(hex_of(&a), hex_of(&b));
    let shown = format!("{a:?}");
    assert!(!contains(shown.as_bytes(), &hex_of(&a)), "Debug 에 값이 없다");
    assert_eq!(hex_of(&a).len(), TOKEN_HEX_LEN);
    assert!(hex_of(&a).iter().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')));
}

#[test]
fn protect_roundtrip_and_blob_has_no_plain_value() {
    let t = InstallToken::generate().unwrap();
    let blob = t.protect().unwrap();
    let hex = hex_of(&t);
    assert!(!contains(&blob, &hex), "덩어리에 16진 평문 없음");
    assert!(!contains(&blob, &unhex(&hex)), "덩어리에 원 바이트 없음");
    let back = InstallToken::unprotect(&blob).unwrap();
    assert!(back.matches_hex(&hex));
}

#[test]
fn tampered_blob_is_rejected() {
    let t = InstallToken::generate().unwrap();
    let mut blob = t.protect().unwrap();
    let mid = blob.len() / 2;
    blob[mid] ^= 0x40;
    assert!(matches!(InstallToken::unprotect(&blob), Err(TokenError::Unprotect(_))));
    assert!(matches!(InstallToken::unprotect(&[]), Err(TokenError::Unprotect(_))));
}

#[test]
fn matches_hex_rules() {
    let t = InstallToken::generate().unwrap();
    let hex = hex_of(&t);
    assert!(t.matches_hex(&hex));
    let mut one_off = hex.clone();
    one_off[TOKEN_HEX_LEN - 1] = if one_off[TOKEN_HEX_LEN - 1] == b'0' { b'1' } else { b'0' };
    assert!(!t.matches_hex(&one_off));
    assert!(!t.matches_hex(&hex[..TOKEN_HEX_LEN - 1]), "짧음");
    let mut longer = hex.clone();
    longer.push(b'0');
    assert!(!t.matches_hex(&longer), "김");
    assert!(!t.matches_hex(&hex.to_ascii_uppercase()) || hex.iter().all(|c| c.is_ascii_digit()), "대문자는 다른 값");
    assert!(!t.matches_hex(b""));
    assert!(sec::constant_time_eq(b"abc", b"abc"));
    assert!(!sec::constant_time_eq(b"abc", b"abd"));
    assert!(!sec::constant_time_eq(b"abc", b"abcd"));
}

#[test]
fn file_create_load_and_acl() {
    let dir = common::fresh_dir("token-file");
    std::fs::create_dir_all(&dir).unwrap();
    assert!(matches!(token::load(&dir), Err(TokenError::Missing)));
    let (t1, created) = token::load_or_create(&dir).unwrap();
    assert!(created);
    let (t2, created2) = token::load_or_create(&dir).unwrap();
    assert!(!created2, "두 번째는 읽기만");
    assert!(t2.matches_hex(&hex_of(&t1)));
    let loaded = token::load(&dir).unwrap();
    assert!(loaded.matches_hex(&hex_of(&t1)));

    let path = token::token_path(&dir);
    let bytes = std::fs::read(&path).unwrap();
    assert!(!contains(&bytes, &hex_of(&t1)), "파일에 16진 평문 없음");
    assert!(!contains(&bytes, &unhex(&hex_of(&t1))), "파일에 원 바이트 없음");
    assert!(bytes.len() as u64 <= token::TOKEN_FILE_MAX);

    let sddl = dacl_sddl(&path);
    assert_private(&sddl);
}

#[test]
fn corrupt_or_permissive_file_is_replaced_with_private_acl() {
    let dir = common::fresh_dir("token-corrupt");
    std::fs::create_dir_all(&dir).unwrap();
    let path = token::token_path(&dir);
    // 상속 ACL 을 가진 평범한 파일(깨진 내용)
    std::fs::write(&path, b"not a dpapi blob").unwrap();
    assert!(!dacl_sddl(&path).starts_with("D:P"), "평범한 파일은 상속 ACL");
    assert!(matches!(token::load(&dir), Err(TokenError::Unprotect(_))));
    let (t, created) = token::load_or_create(&dir).unwrap();
    assert!(created, "풀리지 않으면 새로 만든다");
    assert!(token::load(&dir).unwrap().matches_hex(&hex_of(&t)));
    assert_private(&dacl_sddl(&path)); // 덮어쓸 때 보호 ACL 을 다시 건다
}

#[test]
fn oversized_file_is_not_read() {
    let dir = common::fresh_dir("token-big");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(token::token_path(&dir), vec![7u8; token::TOKEN_FILE_MAX as usize + 1]).unwrap();
    assert!(matches!(token::load(&dir), Err(TokenError::TooLarge)));
}
