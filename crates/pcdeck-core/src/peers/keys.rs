//! 기기 키 파일 (R5-T4 — PAIRING-SPEC v0.2.3 §3.1·§12.3, SECURITY-REVIEW-1b N-04 수용, 03 정정 P-26).
//!
//! 저장(§3.1 저장 행): CNG 가 내보낸 `BCRYPT_ECCPRIVATE_BLOB` 104바이트(T3 `X25519KeyPair::export_private_blob`) →
//! `CryptProtectData`(현재 사용자 범위, `CRYPTPROTECT_UI_FORBIDDEN`, `CRYPTPROTECT_LOCAL_MACHINE` 아님, 엔트로피 = 상수
//! `pcdeck/1/device-key`, `pPromptStruct` NULL) → `<데이터 폴더>\keys\device.key`, SDDL `D:P(A;;FA;;;<사용자>)(A;;FA;;;SY)`.
//! 데이터 폴더 = `DataHome`(비로밍 `FOLDERID_LocalAppData` — §3.1 O-#24; 시험은 `PCDECK_HOME` 시험 홈, 운영 경로 거부는
//! `DataHome::guard_path`). 백업 사본을 만들지 않는다(개발 규칙 §16 ④). 복호한 블롭은 [`SecretBytes`] 로 들고 가져오기 직후 지운다.
//! DPAPI 의미는 R4 `claude::token` 머리말의 공식 문서 대조(2026-11-12)와 같다 — 같은 함수·같은 플래그(엔트로피만 다름).
//!
//! **"읽을 수 없음" 상태와 조용한 재생성 금지**(§3.1 "파일이 풀리지 않음" 행 + N-04): [`load`] 는 키를 만들지 않는다.
//! {파일: 없음 / 손상(복호 실패·블롭 형식·크기) / 정상} × {자기 행: 없음 / 공개 키 일치 / 불일치} 9칸 판정:
//!
//! | 파일 \ 자기 행 | 없음 | 일치 | 불일치 |
//! |---|---|---|---|
//! | 없음 | [`KeyState::NotCreated`](기능을 아직 안 씀 — §3.1 P-1) | 읽을 수 없음 `FileMissing` | 읽을 수 없음 `FileMissing` |
//! | 손상 | 읽을 수 없음(사유) | 읽을 수 없음(사유) | 읽을 수 없음(사유) |
//! | 정상 | [`KeyState::OrphanFile`] — 첫 생성 중 끊김(파일만 씀) 또는 DB 를 잃음 | [`KeyState::Ready`] | 읽을 수 없음 `Mismatch`(N-04) |
//!
//! - "정상 파일 + 자기 행 없음" 은 사양이 이름 붙이지 않은 칸이다. 키를 버리지 않고 [`adopt_orphan`] 으로 자기 행을 다시 만든다
//!   (상대들은 이 키를 아직 안다 — 버리면 오히려 신원을 잃는다). 자기 행 말고 다른 행을 고치지 않는다.
//! - "풀렸지만 자기 행 공개 키와 다름"(N-04 — 같은 Windows 사용자의 다른 시험 홈 키 파일, 데이터 폴더 일부 복원)은 DB 를 조용히
//!   고치지 않고 "읽을 수 없음" 과 같은 상태로 둔다.
//! - 손상된 파일은 자기 행이 없어도 "읽을 수 없음" 이다(§3.1 — 풀리지 않는 파일이면 새 키를 조용히 만들지 않는다).
//! - 파일 입출력 오류(공유 위반 등 일시 오류)는 상태가 아니라 [`KeyError::Io`] — 호출자가 다시 시도한다(래치 아님).
//!
//! [새 열쇠 만들기]는 "읽을 수 없음" 상태에서만 동작한다([`replace_unreadable`] — 상태를 다시 판정한 뒤). 새 키 파일을 쓰고
//! 나서 DB 를 한 트랜잭션으로 바꾼다(모든 연결 기기 `revoked` + 자기 행 새 키 + `peer_event{event:'key_replaced'}`). 둘 사이에
//! 끊기면 다음 판정이 "불일치" 로 다시 읽을 수 없음 상태가 되어 버튼을 다시 누를 수 있다(출구 없는 래치 없음).
//! **옛 키 파일 처리(사양 §20 O-6, T6 전 CTO 결정 대기)**: 지금은 같은 이름에 덮어쓴다(옛 내용은 이 사용자도 풀 수 없는 덩어리) —
//! O-6 이 "옆 이름으로 남김" 으로 정해지면 [`replace_unreadable`] 의 파일 쓰기 한 줄을 바꾼다.
//!
//! 파일 열기 지점: 읽기 = `claude::receiver::runfiles::read_capped`(R4 와 같은 함수), 쓰기 = 이 파일의 [`write_key_file`] 하나
//! (`CreateFileW` — 첫 생성은 `CREATE_NEW` 로 이미 있는 파일을 덮지 않는다). `peers/` 의 다른 파일에는 열기 호출이 없다
//! (정적 시험 `peers_keys.rs`).

use std::fmt;
use std::path::PathBuf;

use rusqlite::Connection;
use windows::Win32::Foundation::{ERROR_FILE_EXISTS, GENERIC_WRITE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{SE_FILE_OBJECT, SetNamedSecurityInfoW};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::Win32::Security::{ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, PROTECTED_DACL_SECURITY_INFORMATION};
use windows::Win32::Storage::FileSystem::{
    CREATE_ALWAYS, CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_CREATION_DISPOSITION, FILE_SHARE_NONE,
    FlushFileBuffers, WriteFile,
};
use windows::core::HSTRING;

use super::crypto::cng::X25519KeyPair;
use super::crypto::{CryptoError, SecretBytes, wipe};
use super::store::{self, KeyReplaced, StoreError};
use crate::claude::receiver::runfiles;
use crate::claude::receiver::sec::{self, Owned, SecurityDescriptor, win32_of};
use crate::home::{DataHome, HomeError};

/// 데이터 폴더 아래 키 폴더.
pub const KEYS_DIR: &str = "keys";
/// 키 파일 이름(자기 행 `key_ref = 'file:keys/device.key'`).
pub const KEY_FILE: &str = "device.key";
/// 키 파일 크기 상한(DPAPI 덩어리는 수백 바이트). 넘으면 읽지 않고 "읽을 수 없음".
pub const KEY_FILE_MAX: u64 = 4096;
/// CNG 개인 블롭 길이(magic 4 · cbKey 4 · X 32 · Y 32 · d 32 — 사양 §2.2 ①).
pub const PRIVATE_BLOB_LEN: usize = 104;
/// DPAPI 추가 엔트로피(비밀 아님 — 다른 프로그램의 같은 사용자 범위 덩어리와 섞이지 않게, 사양 §3.1).
const ENTROPY: &[u8] = b"pcdeck/1/device-key";

/// "읽을 수 없음" 사유(화면 문구는 하나 — 사유는 진단용).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// 자기 행이 있는데 키 파일이 없다.
    FileMissing,
    /// 키 파일이 상한보다 크다.
    TooLarge,
    /// DPAPI 가 풀지 못했다(변조·손상·다른 사용자·다른 PC·사용자 암호 재설정 — Win32 오류).
    Decrypt(u32),
    /// 풀렸지만 104바이트 CNG 블롭이 아니거나 `X25519(d, 9) ≠ X`.
    BadBlob,
    /// 풀린 키의 공개 값 ≠ `devices` 자기 행 `public_key`(N-04).
    Mismatch,
}

/// 쓸 수 있는 기기 키. 개인 키는 CNG 핸들 안에 있다(서비스는 이와 별도로 한 번 푼 개인 블롭을 [`CachedKey`] 로 들고 있다 — 버릴 때
/// 지움, R5-T8b F-4). `Debug` 에 값이 없다.
pub struct DeviceKey {
    pair: X25519KeyPair,
    device_id: String,
}

impl DeviceKey {
    pub fn pair(&self) -> &X25519KeyPair {
        &self.pair
    }

    pub fn public_key(&self) -> &[u8; 32] {
        self.pair.public_key()
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }
}

impl fmt::Debug for DeviceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceKey({}, …)", self.device_id)
    }
}

impl DeviceKey {
    /// 메모리에 둘 복호 사본을 만든다(CNG 내보내기 — R5-T8b, T10 F-4).
    pub(crate) fn to_cached(&self) -> Result<CachedKey, CryptoError> {
        Ok(CachedKey { blob: self.pair.export_private_blob()?, device_id: self.device_id.clone() })
    }
}

/// 서비스가 들고 있는 기기 키 사본(R5-T8b, T10 F-4): DPAPI 로 **한 번** 푼 CNG 개인 블롭. 버릴 때 지운다([`SecretBytes`]).
/// CNG 키 핸들은 스레드 사이로 옮길 수 없으므로 핸들이 아니라 블롭을 두고, 쓸 때마다 [`CachedKey::open`] 으로 가져온다(CNG
/// 가져오기 + `X25519(d,9) == X` 확인뿐 — 파일 읽기·DPAPI·DB 잠금 없음). `Debug` 에 값이 없다.
pub struct CachedKey {
    blob: SecretBytes,
    device_id: String,
}

impl CachedKey {
    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    /// 쓸 수 있는 키로 가져온다.
    pub(crate) fn open(&self) -> Result<DeviceKey, CryptoError> {
        let pair = X25519KeyPair::from_private_blob(self.blob.expose())?;
        Ok(DeviceKey { pair, device_id: self.device_id.clone() })
    }
}

impl fmt::Debug for CachedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CachedKey({}, …)", self.device_id)
    }
}

/// [`load`] 판정(머리말 9칸 표).
#[derive(Debug)]
pub enum KeyState {
    /// 키 파일도 자기 행도 없다 — "내 기기" 를 아직 쓰지 않음. 키는 [`create_first`] 가 첫 사용 때 만든다.
    NotCreated,
    Ready(DeviceKey),
    /// 정상 키 파일이 있는데 자기 행이 없다 — [`adopt_orphan`].
    OrphanFile(DeviceKey),
    /// "기기 열쇠를 읽을 수 없습니다" + [새 열쇠 만들기]. 수신 소켓을 열지 않는다(§4.1).
    Unreadable(Unreadable),
}

impl KeyState {
    /// [새 열쇠 만들기] 를 보이는 상태인가(이 상태에서만 — §3.1).
    pub fn offers_replace(&self) -> bool {
        matches!(self, KeyState::Unreadable(_))
    }
}

#[derive(Debug)]
pub enum KeyError {
    Home(HomeError),
    /// 파일 입출력 실패(Win32 오류, 0 = 덜 씀) — 일시 오류일 수 있다. 상태 아님.
    Io(u32),
    /// 첫 생성인데 키 파일이 이미 있다(덮어쓰지 않음).
    AlreadyExists,
    /// 사용자 SID·보안 기술자·ACL 실패.
    Security(u32),
    /// `CryptProtectData` 실패.
    Protect(u32),
    Crypto(CryptoError),
    Store(StoreError),
    /// 그 동작을 할 수 없는 상태다(첫 생성은 `NotCreated` 에서만, [새 열쇠 만들기]는 `Unreadable` 에서만).
    WrongState,
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyError::Home(e) => write!(f, "{e}"),
            KeyError::Io(c) => write!(f, "device key file I/O failed ({c})"),
            KeyError::AlreadyExists => f.write_str("device key file already exists"),
            KeyError::Security(c) => write!(f, "device key file security setup failed ({c})"),
            KeyError::Protect(c) => write!(f, "device key protect failed ({c})"),
            KeyError::Crypto(e) => write!(f, "{e}"),
            KeyError::Store(e) => write!(f, "{e}"),
            KeyError::WrongState => f.write_str("not allowed in the current state"),
        }
    }
}

impl std::error::Error for KeyError {}

impl From<HomeError> for KeyError {
    fn from(e: HomeError) -> Self {
        KeyError::Home(e)
    }
}

impl From<CryptoError> for KeyError {
    fn from(e: CryptoError) -> Self {
        KeyError::Crypto(e)
    }
}

impl From<StoreError> for KeyError {
    fn from(e: StoreError) -> Self {
        KeyError::Store(e)
    }
}

impl From<rusqlite::Error> for KeyError {
    fn from(e: rusqlite::Error) -> Self {
        KeyError::Store(StoreError::Sqlite(e))
    }
}

/// `<데이터 폴더>\keys\device.key` — 시험 모드면 운영 경로를 거부한다(`guard_path`).
pub fn key_path(home: &DataHome) -> Result<PathBuf, KeyError> {
    let p = home.root().join(KEYS_DIR).join(KEY_FILE);
    home.guard_path(&p)?;
    Ok(p)
}

/// 상태 판정 — 키를 만들거나 DB 를 고치지 않는다(머리말 9칸 표).
pub fn load(home: &DataHome, conn: &Connection) -> Result<KeyState, KeyError> {
    let self_row = store::load_self(conn)?;
    judge(home, self_row.as_ref())
}

/// [`load`] 의 DB 밖 부분 — 이미 읽은 자기 행으로 판정한다(파일 읽기·DPAPI·CNG 가져오기). 서비스는 DB 잠금을 자기 행 읽기에만
/// 쥐고 이 함수는 잠금 밖에서 부른다(R5-T8b, T10 F-4).
pub fn judge(home: &DataHome, self_row: Option<&store::DeviceRow>) -> Result<KeyState, KeyError> {
    let path = key_path(home)?;
    let blob = match runfiles::read_capped(&path, KEY_FILE_MAX) {
        Ok(b) => b,
        Err(runfiles::FileError::Missing) => {
            return Ok(if self_row.is_none() { KeyState::NotCreated } else { KeyState::Unreadable(Unreadable::FileMissing) });
        }
        Err(runfiles::FileError::TooLarge) => return Ok(KeyState::Unreadable(Unreadable::TooLarge)),
        Err(runfiles::FileError::Io(c)) => return Err(KeyError::Io(c)),
        Err(runfiles::FileError::Security(c)) => return Err(KeyError::Security(c)),
    };
    let plain = match unprotect(&blob) {
        Ok(p) => p,
        Err(code) => return Ok(KeyState::Unreadable(Unreadable::Decrypt(code))),
    };
    if plain.len() != PRIVATE_BLOB_LEN {
        return Ok(KeyState::Unreadable(Unreadable::BadBlob));
    }
    let pair = match X25519KeyPair::from_private_blob(plain.expose()) {
        Ok(p) => p,
        Err(_) => return Ok(KeyState::Unreadable(Unreadable::BadBlob)),
    };
    drop(plain);
    let device_id = store::device_id_of(pair.public_key())?;
    let key = DeviceKey { pair, device_id };
    Ok(match self_row {
        None => KeyState::OrphanFile(key),
        Some(row) if row.public_key == *key.public_key() && row.device_id == key.device_id => KeyState::Ready(key),
        Some(_) => KeyState::Unreadable(Unreadable::Mismatch),
    })
}

/// 첫 키 생성("내 기기" 를 처음 쓸 때 — §3.1 P-1). [`load`] 가 `NotCreated` 일 때만. 키 파일을 **새 파일로만** 쓰고(이미 있으면
/// [`KeyError::AlreadyExists`]) 그다음 자기 행을 만든다. `display_name` = 이 PC 의 이름.
pub fn create_first(home: &DataHome, conn: &Connection, display_name: &str) -> Result<DeviceKey, KeyError> {
    if !matches!(load(home, conn)?, KeyState::NotCreated) {
        return Err(KeyError::WrongState);
    }
    let pair = X25519KeyPair::generate()?;
    write_new_key(home, &pair, FileMode::CreateNew)?;
    let device_id = store::insert_self_row(conn, pair.public_key(), display_name)?;
    Ok(DeviceKey { pair, device_id })
}

/// "정상 키 파일 + 자기 행 없음" 에서 자기 행을 다시 만든다(키는 그대로). [`load`] 가 `OrphanFile` 일 때만.
pub fn adopt_orphan(home: &DataHome, conn: &Connection, display_name: &str) -> Result<DeviceKey, KeyError> {
    match load(home, conn)? {
        KeyState::OrphanFile(key) => {
            store::insert_self_row(conn, key.public_key(), display_name)?;
            Ok(key)
        }
        _ => Err(KeyError::WrongState),
    }
}

/// [새 열쇠 만들기] — "읽을 수 없음" 상태에서만(다시 판정한다). 새 키 파일을 쓴 뒤 DB 를 한 트랜잭션으로 바꾼다
/// (`store::replace_self_key` — 모든 연결 기기 `revoked`·자기 행 새 키·`peer_event{event:'key_replaced'}`).
/// `display_name_if_missing` = 자기 행이 없을 때 쓸 이 PC 의 이름.
pub fn replace_unreadable(
    home: &DataHome,
    conn: &mut Connection,
    display_name_if_missing: &str,
    now_ms: i64,
) -> Result<(DeviceKey, KeyReplaced), KeyError> {
    if !load(home, conn)?.offers_replace() {
        return Err(KeyError::WrongState);
    }
    let pair = X25519KeyPair::generate()?;
    // O-6 미결 — 지금은 같은 이름에 덮어쓴다(모듈 머리말).
    write_new_key(home, &pair, FileMode::Replace)?;
    let replaced = store::replace_self_key(conn, pair.public_key(), display_name_if_missing, now_ms)?;
    let device_id = replaced.new_device_id.clone();
    Ok((DeviceKey { pair, device_id }, replaced))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileMode {
    CreateNew,
    Replace,
}

fn write_new_key(home: &DataHome, pair: &X25519KeyPair, mode: FileMode) -> Result<(), KeyError> {
    let path = key_path(home)?;
    if let Some(dir) = path.parent() {
        home.guard_path(dir)?;
        std::fs::create_dir_all(dir).map_err(|e| KeyError::Io(e.raw_os_error().map_or(0, |c| c as u32)))?;
    }
    let blob = pair.export_private_blob()?;
    let protected = protect(blob.expose())?;
    drop(blob);
    let disposition = match mode {
        FileMode::CreateNew => CREATE_NEW,
        FileMode::Replace => CREATE_ALWAYS,
    };
    write_key_file(&path, &protected, disposition)
}

/// DPAPI(현재 사용자 범위)로 감싼다.
fn protect(plain: &[u8]) -> Result<Vec<u8>, KeyError> {
    let len = u32::try_from(plain.len()).map_err(|_| KeyError::Protect(0))?;
    let input = CRYPT_INTEGER_BLOB { cbData: len, pbData: plain.as_ptr().cast_mut() };
    let entropy = CRYPT_INTEGER_BLOB { cbData: ENTROPY.len() as u32, pbData: ENTROPY.as_ptr().cast_mut() };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: 입력·엔트로피는 함수 동안 살아 있는 읽기 전용 버퍼(함수가 쓰지 않는다), 설명·예약·프롬프트 없음,
    // out 은 출력 자리(LocalFree 로 푼다). 플래그 = UI 금지만(LOCAL_MACHINE 아님 — 현재 사용자 범위).
    unsafe { CryptProtectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out) }
        .map_err(|e| KeyError::Protect(win32_of(&e)))?;
    // SAFETY: 성공했으므로 out.pbData 는 cbData 바이트의 LocalAlloc 버퍼.
    let blob = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
    // SAFETY: CryptProtectData 가 준 버퍼를 한 번 푼다.
    unsafe {
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
    }
    Ok(blob)
}

/// 감싼 덩어리를 푼다. 실패 = Win32 오류 번호(변조·손상·다른 사용자·다른 엔트로피). 결과는 drop 에서 지워진다.
fn unprotect(blob: &[u8]) -> Result<SecretBytes, u32> {
    if blob.is_empty() {
        return Err(0);
    }
    let len = u32::try_from(blob.len()).map_err(|_| 0u32)?;
    let input = CRYPT_INTEGER_BLOB { cbData: len, pbData: blob.as_ptr().cast_mut() };
    let entropy = CRYPT_INTEGER_BLOB { cbData: ENTROPY.len() as u32, pbData: ENTROPY.as_ptr().cast_mut() };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: 위와 같음. 설명 문자열은 받지 않는다(None).
    unsafe { CryptUnprotectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out) }
        .map_err(|e| win32_of(&e))?;
    // SAFETY: 성공했으므로 out.pbData 는 cbData 바이트의 LocalAlloc 버퍼 — 복사한 뒤 지우고 푼다.
    let plain = unsafe { std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize) };
    let mut copy = SecretBytes::with_capacity(plain.len());
    copy.extend_from_slice(plain);
    wipe(plain);
    // SAFETY: CryptUnprotectData 가 준 버퍼를 한 번 푼다.
    unsafe {
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
    }
    Ok(copy)
}

/// 키 파일 쓰기 — **peers 의 유일한 파일 쓰기 열기 지점**. 소유자·SYSTEM 만 접근하는 보호된 DACL 을 만들 때 걸고
/// (`CreateFileW` 의 보안 속성), 덮어쓰기(`CREATE_ALWAYS`)면 이미 있던 파일에는 그 속성이 무시되므로("CreateFile ignores the
/// lpSecurityDescriptor member when opening an existing file" — R4 `runfiles` 머리말) `SetNamedSecurityInfoW` 로 다시 건다.
/// `CREATE_NEW` 인데 파일이 있으면 [`KeyError::AlreadyExists`].
fn write_key_file(path: &std::path::Path, data: &[u8], disposition: FILE_CREATION_DISPOSITION) -> Result<(), KeyError> {
    let user = sec::current_user().map_err(KeyError::Security)?;
    let sid = user.sid_string().map_err(KeyError::Security)?;
    let sd = SecurityDescriptor::from_sddl(&sec::private_file_sddl(&sid)).map_err(KeyError::Security)?;
    let sa = sd.attributes();
    let wide = HSTRING::from(path.as_os_str());
    // SAFETY: wide 는 NUL 로 끝나는 경로, sa 는 sd 가 살아 있는 동안만 쓴다. 공유 없음.
    let h = unsafe { CreateFileW(&wide, GENERIC_WRITE.0, FILE_SHARE_NONE, Some(&sa), disposition, FILE_ATTRIBUTE_NORMAL, None) }
        .map_err(|e| {
            let c = win32_of(&e);
            if c == ERROR_FILE_EXISTS.0 { KeyError::AlreadyExists } else { KeyError::Io(c) }
        })?;
    let h = Owned(h);
    let mut present = windows::core::BOOL::default();
    let mut defaulted = windows::core::BOOL::default();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    // SAFETY: sd 는 살아 있는 자기 상대 보안 기술자, 출력 자리는 지역 변수. dacl 은 sd 안을 가리킨다.
    unsafe { GetSecurityDescriptorDacl(sd.raw(), &mut present, &mut dacl, &mut defaulted) }
        .map_err(|e| KeyError::Security(win32_of(&e)))?;
    if !present.as_bool() || dacl.is_null() {
        return Err(KeyError::Security(0));
    }
    // SAFETY: wide 는 NUL 로 끝나는 경로, dacl 은 위 sd 안의 유효한 ACL.
    let rc = unsafe {
        SetNamedSecurityInfoW(
            &wide,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(dacl.cast_const()),
            None,
        )
    };
    if rc.0 != 0 {
        return Err(KeyError::Security(rc.0));
    }
    let mut written = 0u32;
    // SAFETY: h 는 쓰기 권한 핸들, data 는 유효한 버퍼, 동기 쓰기.
    unsafe { WriteFile(h.0, Some(data), Some(&mut written), None) }.map_err(|e| KeyError::Io(win32_of(&e)))?;
    if written as usize != data.len() {
        return Err(KeyError::Io(0));
    }
    // SAFETY: h 는 유효한 파일 핸들.
    unsafe { FlushFileBuffers(h.0) }.map_err(|e| KeyError::Io(win32_of(&e)))?;
    Ok(())
}
