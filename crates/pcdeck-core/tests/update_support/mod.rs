//! 업데이트 채널 시험 도우미 (R6 S4) — 시험 키 서명(CNG)·`update.json` 만들기·**주입 전송자**([`FakeNet`]).
//!
//! - 실제 인터넷 요청 0: 전송자는 [`FakeNet`] 뿐이다(경로표에 없는 요청은 404). 운영 WinHTTP 전송자는 이 시험들이 만들지 않는다.
//! - 개인 키는 `tests/data/update_vectors/TEST-KEYS-NOT-FOR-RELEASE.txt` 의 **시험 전용 키**만 쓴다(배포물에 없음).

#![allow(dead_code)]

use pcdeck_core::json::{self, Value};
use pcdeck_core::update::b64;
use pcdeck_core::update::keys::{Keyring, PublicKey};
use pcdeck_core::update::manifest::signed_message;
use pcdeck_core::update::source::{Host, Source};
use pcdeck_core::update::transport::{Hop, HopOutcome, NetFail, Transport};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Security::Cryptography::{
    BCRYPT_ALG_HANDLE, BCRYPT_ECCPRIVATE_BLOB, BCRYPT_ECDSA_P256_ALGORITHM, BCRYPT_ECDSA_PRIVATE_P256_MAGIC, BCRYPT_FLAGS,
    BCRYPT_KEY_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCryptCloseAlgorithmProvider, BCryptDestroyKey, BCryptImportKeyPair,
    BCryptOpenAlgorithmProvider, BCryptSignHash,
};
use windows::core::PCWSTR;

/// 시험 배포처(주입 — 운영 상수와 무관).
pub const OWNER: &str = "pcdeck-test";
pub const REPO: &str = "pcdeck-test";

pub fn source() -> Source {
    Source::new(OWNER, REPO).unwrap()
}

pub fn vectors_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/update_vectors")
}

pub fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// 시험 키 한 쌍(개인 `d` + 공개 점).
#[derive(Clone)]
pub struct TestKey {
    pub d: [u8; 32],
    pub public: PublicKey,
}

fn key_file() -> HashMap<String, String> {
    let text = std::fs::read_to_string(vectors_dir().join("TEST-KEYS-NOT-FOR-RELEASE.txt")).unwrap();
    text.lines()
        .filter(|l| !l.starts_with('#') && l.contains('='))
        .map(|l| {
            let (k, v) = l.split_once('=').unwrap();
            (k.trim().to_owned(), v.trim().to_owned())
        })
        .collect()
}

/// `test`(시험 키링에 있는 키) 또는 `other`(어디에도 없는 키).
pub fn test_key(name: &str) -> TestKey {
    let m = key_file();
    let d: [u8; 32] = unhex(&m[&format!("{name}_d")]).try_into().unwrap();
    let public: PublicKey = unhex(&m[&format!("{name}_pub")]).try_into().unwrap();
    TestKey { d, public }
}

/// 시험 키링(시험 키 하나).
pub fn keyring() -> Keyring {
    Keyring::for_test(&[pcdeck_core::update::keys::TEST_PUBLIC_KEY])
}

/// CNG `BCryptSignHash` 로 `message` 의 SHA-256 에 서명 — 반환 = CNG 가 낸 서명 바이트(P-256 이면 64 = r ‖ s, 실측).
pub fn sign_raw(key: &TestKey, message: &[u8]) -> Vec<u8> {
    let mut blob = Vec::with_capacity(8 + 96);
    blob.extend_from_slice(&BCRYPT_ECDSA_PRIVATE_P256_MAGIC.to_le_bytes());
    blob.extend_from_slice(&32u32.to_le_bytes());
    blob.extend_from_slice(&key.public[1..]);
    blob.extend_from_slice(&key.d);
    let digest = pcdeck_core::peers::crypto::cng::sha256(&[message]).unwrap();
    // SAFETY: 시험 — 상수 알고리즘 이름, 쓰기 자리, 블롭·해시 읽기 전용, 서명 버퍼 크기 = 물어본 값.
    unsafe {
        let mut alg = BCRYPT_ALG_HANDLE::default();
        assert!(
            BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_ECDSA_P256_ALGORITHM, PCWSTR::null(), BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0)).0
                >= 0
        );
        let mut k = BCRYPT_KEY_HANDLE::default();
        assert!(BCryptImportKeyPair(alg, None, BCRYPT_ECCPRIVATE_BLOB, &mut k, &blob, 0).0 >= 0, "시험 개인 키 가져오기");
        let mut len = 0u32;
        assert!(BCryptSignHash(k, None, &digest, None, &mut len, BCRYPT_FLAGS(0)).0 >= 0);
        let mut sig = vec![0u8; len as usize];
        assert!(BCryptSignHash(k, None, &digest, Some(&mut sig), &mut len, BCRYPT_FLAGS(0)).0 >= 0);
        sig.truncate(len as usize);
        let _ = BCryptDestroyKey(k);
        let _ = BCryptCloseAlgorithmProvider(alg, 0);
        sig
    }
}

/// P1363 `r ‖ s` → DER `SEQUENCE { INTEGER r, INTEGER s }`.
pub fn to_der(sig: &[u8]) -> Vec<u8> {
    fn int(v: &[u8]) -> Vec<u8> {
        let mut v: Vec<u8> = v.iter().copied().skip_while(|&b| b == 0).collect();
        if v.is_empty() || v[0] & 0x80 != 0 {
            v.insert(0, 0);
        }
        let mut out = vec![0x02, v.len() as u8];
        out.extend(v);
        out
    }
    let (r, s) = sig.split_at(32);
    let body: Vec<u8> = [int(r), int(s)].concat();
    let mut out = vec![0x30, body.len() as u8];
    out.extend(body);
    out
}

/// payload 필드(문자열 그대로 이어 붙여 원문을 만든다 — 순서·공백까지 서명 대상).
#[derive(Clone, Debug)]
pub struct Payload {
    pub version: String,
    pub released_at: String,
    pub notes_ko: String,
    pub url: String,
    pub sha256: String,
    pub size: String,
    pub min_os_build: String,
    /// 끝에 덧붙일 원문(`,"command":"…"` 같은 모르는 필드)
    pub extra: String,
}

impl Payload {
    pub fn new(version: &str, installer: &[u8]) -> Payload {
        Payload {
            version: version.to_owned(),
            released_at: "2026-11-20T09:00:00Z".to_owned(),
            notes_ko: "고친 것: 막대 깜박임".to_owned(),
            url: format!("https://github.com/{OWNER}/{REPO}/releases/download/v{version}/pcdeck-setup-{version}.exe"),
            sha256: hex(&pcdeck_core::storage::fsops::hash::sha256(installer).unwrap()),
            size: installer.len().to_string(),
            min_os_build: "19045".to_owned(),
            extra: String::new(),
        }
    }

    pub fn text(&self) -> String {
        let s = |v: &str| json::to_string(&Value::String(v.to_owned()));
        format!(
            "{{\"version\":{},\"released_at\":{},\"notes_ko\":{},\"url\":{},\"sha256\":{},\"size\":{},\"min_os_build\":{}{}}}",
            s(&self.version),
            s(&self.released_at),
            s(&self.notes_ko),
            s(&self.url),
            s(&self.sha256),
            self.size,
            self.min_os_build,
            self.extra
        )
    }
}

/// `update.json` 바깥 = `{"format":1,"payload":"…","signature":"…"}`.
pub fn outer(payload: &[u8], signature: &[u8]) -> Vec<u8> {
    format!("{{\"format\":1,\"payload\":\"{}\",\"signature\":\"{}\"}}", b64::encode(payload), b64::encode(signature)).into_bytes()
}

/// 시험 키로 서명한 `update.json`.
pub fn signed(payload: &str, key: &TestKey) -> Vec<u8> {
    let sig = sign_raw(key, &signed_message(payload.as_bytes()));
    outer(payload.as_bytes(), &sig)
}

// ---------------------------------------------------------------- 주입 전송자

/// 경로 하나의 응답.
#[derive(Clone, Debug)]
pub enum Resp {
    Ok(Vec<u8>),
    Redirect(u16, Option<String>),
    Status(u16),
    Fail,
    /// 200 + `n` 바이트를 0x5A 로 흘림(메모리에 다 만들지 않음)
    Stream(u64),
}

/// 주입 전송자 — 경로표 (호스트, 경로+쿼리) → 응답. 부른 홉을 모두 적는다. 실제 네트워크 0.
#[derive(Clone, Default)]
pub struct FakeNet {
    pub routes: Arc<Mutex<HashMap<(Host, String), Resp>>>,
    pub calls: Arc<Mutex<Vec<(Host, String)>>>,
    pub created: Arc<AtomicUsize>,
}

impl FakeNet {
    pub fn route(&self, host: Host, path: &str, r: Resp) -> &Self {
        self.routes.lock().unwrap().insert((host, path.to_owned()), r);
        self
    }

    pub fn calls(&self) -> Vec<(Host, String)> {
        self.calls.lock().unwrap().clone()
    }

    pub fn call_count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }

    /// 서비스에 넣는 전송자 생성 함수(만든 수를 센다).
    pub fn factory(&self) -> pcdeck_core::update::service::TransportFactory {
        let me = self.clone();
        Box::new(move || {
            me.created.fetch_add(1, Ordering::SeqCst);
            Box::new(me.clone())
        })
    }

    pub fn created(&self) -> usize {
        self.created.load(Ordering::SeqCst)
    }

    /// 목록 경로(github.com)에 바로 200.
    pub fn serve_list(&self, body: Vec<u8>) -> &Self {
        self.route(Host::GitHub, &source().list_path(), Resp::Ok(body))
    }

    /// GitHub 와 같은 모양: latest/download → 302 → releases/download/vX → 302 → release-assets(쿼리 포함) → 200.
    pub fn serve_list_via_redirects(&self, version: &str, body: Vec<u8>) -> &Self {
        let tag_path = format!("/{OWNER}/{REPO}/releases/download/v{version}/update.json");
        let asset = "/github-production-release-asset/1001?sp=r&sv=2025-01-05&sig=abc%2Bdef".to_owned();
        self.route(Host::GitHub, &source().list_path(), Resp::Redirect(302, Some(format!("https://github.com{tag_path}"))));
        self.route(
            Host::GitHub,
            &tag_path,
            Resp::Redirect(302, Some(format!("https://release-assets.githubusercontent.com{asset}#frag"))),
        );
        self.route(Host::ReleaseAssets, &asset, Resp::Ok(body))
    }

    /// 설치 파일: url 경로 → 302 → release-assets → 200.
    pub fn serve_installer(&self, payload: &Payload, resp: Resp) -> &Self {
        let path = payload.url.strip_prefix("https://github.com").unwrap().to_owned();
        let asset = format!("/github-production-release-asset/2002?v={}", payload.version);
        self.route(Host::GitHub, &path, Resp::Redirect(302, Some(format!("https://release-assets.githubusercontent.com{asset}"))));
        self.route(Host::ReleaseAssets, &asset, resp)
    }
}

impl Transport for FakeNet {
    fn hop(&mut self, hop: &Hop<'_>, body: &mut dyn FnMut(&[u8]) -> bool) -> Result<HopOutcome, NetFail> {
        self.calls.lock().unwrap().push((hop.host, hop.path.to_owned()));
        let r = self.routes.lock().unwrap().get(&(hop.host, hop.path.to_owned())).cloned();
        match r {
            None => Ok(HopOutcome::Status(404)),
            Some(Resp::Fail) => Err(NetFail::Os(12029)),
            Some(Resp::Status(s)) => Ok(HopOutcome::Status(s)),
            Some(Resp::Redirect(status, location)) => Ok(HopOutcome::Redirect { status, location }),
            Some(Resp::Ok(bytes)) => {
                for chunk in bytes.chunks(4096) {
                    if !body(chunk) {
                        return Ok(HopOutcome::Stopped);
                    }
                }
                Ok(HopOutcome::Complete)
            }
            Some(Resp::Stream(n)) => {
                let chunk = vec![0x5Au8; 64 * 1024];
                let mut left = n;
                while left > 0 {
                    let k = left.min(chunk.len() as u64) as usize;
                    if !body(&chunk[..k]) {
                        return Ok(HopOutcome::Stopped);
                    }
                    left -= k as u64;
                }
                Ok(HopOutcome::Complete)
            }
        }
    }
}

/// 조건이 참이 될 때까지(최대 `ms`) 기다린다.
pub fn wait_until(ms: u64, mut f: impl FnMut() -> bool) -> bool {
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    while std::time::Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    f()
}
