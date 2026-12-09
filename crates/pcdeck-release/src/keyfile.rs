//! 서명 키 파일 (SPEC-R6 §8) — 개발 규칙 §16 ③ 형식 `KEY=value` 줄만(산문 없음):
//!
//! ```text
//! PCDECK_UPDATE_KEY_FORMAT=1
//! PCDECK_UPDATE_KEY_WRAP=dpapi-user+password | pbkdf2-sha256+aes256gcm
//! PCDECK_UPDATE_KEY_PUBLIC=<공개 키 16진 130자 — 비밀 아님>
//! PCDECK_UPDATE_KEY_BLOB=<감싼 개인 키, 표준 base64>
//! PCDECK_UPDATE_KEY_SALT=<base64 16바이트>          (휴대용만)
//! PCDECK_UPDATE_KEY_ITERATIONS=600000               (휴대용만)
//! ```
//!
//! - 쓰기 = **새 파일만**(`CREATE_NEW` — 이미 있으면 거부, 덮어쓰기 없음). 만들 때부터 보호된 DACL(상속 끊음)
//!   `D:P(A;;FA;;;<현재 사용자 SID>)(A;;FA;;;SY)(A;;FA;;;BA)` 를 보안 속성으로 건네고, 같은 핸들에 `SetSecurityInfo`
//!   (`PROTECTED_DACL_SECURITY_INFORMATION`)로 한 번 더 건다. 그 뒤 [`acl_report`] 로 다시 읽어 확인한다.
//! - 공식 문서 대조(learn.microsoft.com, 2026-11-20): `CreateFileW` — "lpSecurityAttributes … If this parameter is NULL, the file …
//!   gets a default security descriptor" · "CREATE_NEW: Creates a new file, only if it does not already exist … fails …
//!   ERROR_FILE_EXISTS". `SetSecurityInfo` — "PROTECTED_DACL_SECURITY_INFORMATION: The DACL cannot inherit ACEs", 핸들은 `WRITE_DAC`.
//!   `GetNamedSecurityInfoW` 결과 보안 기술자는 `LocalFree`. SDDL `D:P` = `SDDL_PROTECTED`, `FA` = `FILE_ALL_ACCESS`,
//!   `SY` = LocalSystem, `BA` = BUILTIN\Administrators(ACE Strings·SID Strings).

use crate::hexkey;
use crate::wrap::{Method, SALT_LEN, Wrapped};
use crate::{Fail, wrap};
use pcdeck_core::claude::receiver::sec::{self, Owned, SecurityDescriptor};
use pcdeck_core::update::b64;
use pcdeck_core::update::keys::PublicKey;
use std::io::Read;
use std::path::Path;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, GetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT, SetSecurityInfo,
};
use windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorControl, GetSecurityDescriptorDacl, PROTECTED_DACL_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, SE_DACL_PROTECTED,
};
use windows::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_WRITE, FILE_SHARE_NONE, FlushFileBuffers, READ_CONTROL, WRITE_DAC,
    WriteFile,
};
use windows::core::{HSTRING, PWSTR};

/// 키 파일 읽기 상한.
pub const MAX_KEY_FILE: u64 = 8 * 1024;

const K_FORMAT: &str = "PCDECK_UPDATE_KEY_FORMAT";
const K_WRAP: &str = "PCDECK_UPDATE_KEY_WRAP";
const K_PUBLIC: &str = "PCDECK_UPDATE_KEY_PUBLIC";
const K_BLOB: &str = "PCDECK_UPDATE_KEY_BLOB";
const K_SALT: &str = "PCDECK_UPDATE_KEY_SALT";
const K_ITER: &str = "PCDECK_UPDATE_KEY_ITERATIONS";

/// 키 파일 내용.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyFile {
    pub public: PublicKey,
    pub wrapped: Wrapped,
}

impl KeyFile {
    /// `KEY=value` 줄(LF).
    pub fn render(&self) -> String {
        let mut s = format!(
            "{K_FORMAT}=1\n{K_WRAP}={}\n{K_PUBLIC}={}\n{K_BLOB}={}\n",
            self.wrapped.method.as_str(),
            hexkey::to_hex(&self.public),
            b64::encode(&self.wrapped.blob)
        );
        if let (Some(salt), Some(it)) = (self.wrapped.salt, self.wrapped.iterations) {
            s.push_str(&format!("{K_SALT}={}\n{K_ITER}={it}\n", b64::encode(&salt)));
        }
        s
    }

    /// 읽기 — 알려진 키만, 중복 키 거부, 형식 1 만.
    pub fn parse(text: &str) -> Result<KeyFile, Fail> {
        let bad = |what: &str| Fail::refused(format!("키 파일 모양이 틀렸습니다: {what}"));
        let mut map: Vec<(&str, &str)> = Vec::new();
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            if line.is_empty() {
                continue;
            }
            let (k, v) = line.split_once('=').ok_or_else(|| bad("KEY=value 가 아닌 줄"))?;
            if ![K_FORMAT, K_WRAP, K_PUBLIC, K_BLOB, K_SALT, K_ITER].contains(&k) {
                return Err(bad("모르는 키"));
            }
            if map.iter().any(|(kk, _)| *kk == k) {
                return Err(bad("중복 키"));
            }
            map.push((k, v));
        }
        let get = |k: &str| map.iter().find(|(kk, _)| *kk == k).map(|(_, v)| *v);
        if get(K_FORMAT) != Some("1") {
            return Err(bad("형식 번호"));
        }
        let method = get(K_WRAP).and_then(Method::parse).ok_or_else(|| bad("감싸기 방식"))?;
        let public = get(K_PUBLIC).and_then(hexkey::parse_public).ok_or_else(|| bad("공개 키"))?;
        let blob = get(K_BLOB).and_then(b64::decode).ok_or_else(|| bad("감싼 블롭"))?;
        let (salt, iterations) = match method {
            Method::Dpapi => {
                if get(K_SALT).is_some() || get(K_ITER).is_some() {
                    return Err(bad("DPAPI 키에 소금·반복 횟수"));
                }
                (None, None)
            }
            Method::Portable => {
                let salt: [u8; SALT_LEN] =
                    get(K_SALT).and_then(b64::decode).and_then(|v| v.try_into().ok()).ok_or_else(|| bad("소금"))?;
                let it: u64 = get(K_ITER).and_then(|v| v.parse().ok()).ok_or_else(|| bad("반복 횟수"))?;
                (Some(salt), Some(it))
            }
        };
        Ok(KeyFile { public, wrapped: Wrapped { method, blob, salt, iterations } })
    }

    /// 암호로 풀기(블롭 모양·공개 키 짝 확인 포함).
    pub fn unlock(&self, password: &pcdeck_core::peers::crypto::SecretBytes) -> Result<pcdeck_core::peers::crypto::SecretBytes, Fail> {
        wrap::unwrap(&self.wrapped, &self.public, password)
    }
}

/// 키 파일 읽기(상한 [`MAX_KEY_FILE`]).
pub fn read(path: &Path) -> Result<KeyFile, Fail> {
    let f = std::fs::File::open(path).map_err(|e| Fail::usage(format!("키 파일을 열지 못했습니다: {} ({e})", path.display())))?;
    let mut text = String::new();
    f.take(MAX_KEY_FILE + 1)
        .read_to_string(&mut text)
        .map_err(|e| Fail::usage(format!("키 파일을 읽지 못했습니다: {} ({e})", path.display())))?;
    if text.len() as u64 > MAX_KEY_FILE {
        return Err(Fail::refused("키 파일이 너무 큽니다"));
    }
    KeyFile::parse(&text)
}

/// 비밀 파일 SDDL: 보호된 DACL(상속 끊음)에 현재 사용자·SYSTEM·Administrators 만 전체 권한.
pub fn private_sddl(user_sid: &str) -> String {
    format!("D:P(A;;FA;;;{user_sid})(A;;FA;;;SY)(A;;FA;;;BA)")
}

/// **새 파일**로 `data` 를 쓴다 — 만들 때부터 보호된 DACL. 이미 있으면 실패(덮어쓰기 없음).
pub fn write_new_private(path: &Path, data: &[u8]) -> Result<(), Fail> {
    let user = sec::current_user().map_err(|c| Fail::os(format!("현재 사용자 SID 를 읽지 못했습니다({c})")))?;
    let sid = user.sid_string().map_err(|c| Fail::os(format!("SID 문자열 변환 실패({c})")))?;
    let sd = SecurityDescriptor::from_sddl(&private_sddl(&sid)).map_err(|c| Fail::os(format!("보안 기술자 만들기 실패({c})")))?;
    let sa = sd.attributes();
    let wide = HSTRING::from(path.as_os_str());
    let access = FILE_GENERIC_WRITE.0 | WRITE_DAC.0 | READ_CONTROL.0;
    // SAFETY: wide 는 NUL 로 끝나는 경로, sa 는 sd 가 사는 동안만 쓴다. CREATE_NEW(있으면 실패), 공유 없음.
    let h = unsafe { CreateFileW(&wide, access, FILE_SHARE_NONE, Some(&sa), CREATE_NEW, FILE_ATTRIBUTE_NORMAL, None) }
        .map_err(|e| Fail::refused(format!("키 파일을 새로 만들지 못했습니다(이미 있거나 폴더가 없음): {} ({e})", path.display())))?;
    let h = Owned(h);
    let mut present = windows::core::BOOL::default();
    let mut defaulted = windows::core::BOOL::default();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    // SAFETY: sd 는 살아 있는 자기 상대 보안 기술자, 출력 자리는 지역 변수. dacl 은 sd 안을 가리킨다.
    unsafe { GetSecurityDescriptorDacl(sd.raw(), &mut present, &mut dacl, &mut defaulted) }
        .map_err(|e| Fail::os(format!("GetSecurityDescriptorDacl 실패 ({e})")))?;
    if !present.as_bool() || dacl.is_null() {
        return Err(Fail::os("보안 기술자에 DACL 이 없습니다"));
    }
    // SAFETY: h 는 WRITE_DAC 를 가진 파일 핸들, dacl 은 위 sd 안의 유효한 ACL.
    let rc = unsafe {
        SetSecurityInfo(
            h.0,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(dacl.cast_const()),
            None,
        )
    };
    if rc.0 != 0 {
        return Err(Fail::os(format!("SetSecurityInfo 실패 ({})", rc.0)));
    }
    let mut written = 0u32;
    // SAFETY: h 는 쓰기 권한 핸들, data 는 유효한 버퍼, 동기 쓰기.
    unsafe { WriteFile(h.0, Some(data), Some(&mut written), None) }.map_err(|e| Fail::os(format!("키 파일 쓰기 실패 ({e})")))?;
    if written as usize != data.len() {
        return Err(Fail::os("키 파일 쓰기가 덜 됐습니다"));
    }
    // SAFETY: h 는 유효한 파일 핸들.
    unsafe { FlushFileBuffers(h.0) }.map_err(|e| Fail::os(format!("키 파일 디스크 반영 실패 ({e})")))?;
    Ok(())
}

/// 비밀이 아닌 새 파일(공개 키·목록) — 이미 있으면 실패.
pub fn write_new_plain(path: &Path, data: &[u8]) -> Result<(), Fail> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| Fail::refused(format!("파일을 새로 만들지 못했습니다(이미 있거나 폴더가 없음): {} ({e})", path.display())))?;
    f.write_all(data).and_then(|_| f.sync_all()).map_err(|e| Fail::os(format!("쓰기 실패: {} ({e})", path.display())))
}

/// 파일 ACL 을 다시 읽은 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AclReport {
    /// `SE_DACL_PROTECTED`(상속 끊음)
    pub protected: bool,
    /// ACE 들(SDDL 표기 그대로 — 예 `A;;FA;;;SY`). SID 가 들어 있으므로 화면에 출력하지 않는다.
    pub aces: Vec<String>,
}

impl AclReport {
    /// 보호됨 + 허용 ACE 정확히 3개(현재 사용자·SYSTEM·Administrators), 모두 `FA`, 거부·상속 ACE 없음.
    pub fn is_private_to(&self, user_sid: &str) -> bool {
        let mut want = [format!("A;;FA;;;{user_sid}"), "A;;FA;;;SY".to_owned(), "A;;FA;;;BA".to_owned()];
        let mut got = self.aces.clone();
        want.sort();
        got.sort();
        self.protected && got == want
    }
}

/// 현재 사용자 SID 문자열.
pub fn current_user_sid() -> Result<String, Fail> {
    let user = sec::current_user().map_err(|c| Fail::os(format!("현재 사용자 SID 를 읽지 못했습니다({c})")))?;
    user.sid_string().map_err(|c| Fail::os(format!("SID 문자열 변환 실패({c})")))
}

/// 파일의 DACL 을 다시 읽는다(`GetNamedSecurityInfoW` → 보호 비트 + SDDL ACE 목록).
pub fn acl_report(path: &Path) -> Result<AclReport, Fail> {
    let wide = HSTRING::from(path.as_os_str());
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: wide 는 NUL 로 끝나는 경로, DACL 만 묻는다, sd 는 출력 자리(LocalFree).
    let rc = unsafe { GetNamedSecurityInfoW(&wide, SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, None, None, None, None, &mut sd) };
    if rc.0 != 0 {
        return Err(Fail::os(format!("GetNamedSecurityInfoW 실패 ({})", rc.0)));
    }
    struct Free(PSECURITY_DESCRIPTOR);
    impl Drop for Free {
        fn drop(&mut self) {
            if !self.0.0.is_null() {
                // SAFETY: GetNamedSecurityInfoW·Convert…W 가 LocalAlloc 으로 준 버퍼를 한 번 푼다.
                unsafe {
                    let _ = LocalFree(Some(HLOCAL(self.0.0)));
                }
            }
        }
    }
    let sd = Free(sd);
    let mut control = 0u16;
    let mut rev = 0u32;
    // SAFETY: sd 는 유효한 보안 기술자, 출력 자리는 지역 변수.
    unsafe { GetSecurityDescriptorControl(sd.0, &mut control, &mut rev) }
        .map_err(|e| Fail::os(format!("GetSecurityDescriptorControl 실패 ({e})")))?;
    let mut text = PWSTR::null();
    // SAFETY: sd 유효, DACL 만 문자열로, text 는 출력 자리(LocalFree).
    unsafe { ConvertSecurityDescriptorToStringSecurityDescriptorW(sd.0, SDDL_REVISION_1, DACL_SECURITY_INFORMATION, &mut text, None) }
        .map_err(|e| Fail::os(format!("ConvertSecurityDescriptorToStringSecurityDescriptorW 실패 ({e})")))?;
    let text_guard = Free(PSECURITY_DESCRIPTOR(text.0.cast()));
    // SAFETY: 성공 — text 는 NUL 로 끝나는 UTF-16.
    let sddl = unsafe { text.to_string() }.map_err(|_| Fail::os("SDDL 문자열 변환 실패"))?;
    drop(text_guard);
    // "D:PAI(A;;FA;;;SY)(…)" → 괄호 안 글자들
    let aces = sddl.split('(').skip(1).filter_map(|s| s.split_once(')').map(|(ace, _)| ace.to_owned())).collect();
    Ok(AclReport { protected: control & SE_DACL_PROTECTED.0 != 0, aces })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_parse_round_trip_and_rejects() {
        let (blob, public) = crate::ecdsa::generate().unwrap();
        let pw = pcdeck_core::peers::crypto::SecretBytes::new(b"pw".to_vec());
        for m in [Method::Dpapi, Method::Portable] {
            let kf = KeyFile { public, wrapped: wrap::wrap(m, &blob, &public, &pw).unwrap() };
            let text = kf.render();
            assert!(text.lines().all(|l| l.starts_with("PCDECK_UPDATE_KEY_") && l.contains('=')), "KEY=value 만");
            assert_eq!(KeyFile::parse(&text).unwrap(), kf);
            assert_eq!(KeyFile::parse(&text).unwrap().unlock(&pw).unwrap().expose(), blob.expose());
            assert!(KeyFile::parse(&format!("{text}{K_FORMAT}=1\n")).is_err(), "중복 키");
            assert!(KeyFile::parse(&format!("{text}OTHER=1\n")).is_err(), "모르는 키");
            assert!(KeyFile::parse(&text.replace(&format!("{K_FORMAT}=1"), &format!("{K_FORMAT}=2"))).is_err());
            assert!(KeyFile::parse(&format!("{text}산문 한 줄\n")).is_err());
        }
    }
}
