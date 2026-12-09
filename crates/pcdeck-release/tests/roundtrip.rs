//! S7 서명 도구 시험 (SPEC-R6 §9 S7 행) — 시험 기능 `test-pass` 로만 돈다:
//! `cargo test -j 1 -p pcdeck-release --features test-pass`
//!
//! - 시험 키·시험 암호만, 시험 폴더 `%TEMP%\pcdeck-r6-s7\…`(저장소 공용 시험 폴더 가드 — 성공·실패와 관계없이 끝나면 정리). 실제 키·외장 매체·
//!   사용자의 데이터 폴더 무접촉. 실제 인터넷 요청 0 — 앱 검증·받기는 **주입 전송자**([`Serve`])로만.
//! - 실행 파일(`CARGO_BIN_EXE_pcdeck-release`)은 같은 시험 기능 빌드다(암호 = 환경 변수).

#![cfg(feature = "test-pass")]

#[path = "../../pcdeck-core/tests/common/test_dir.rs"]
mod test_dir;

use pcdeck_core::json::{self, ParseOptions, Value};
use pcdeck_core::peers::crypto::SecretBytes;
use pcdeck_core::update::b64;
use pcdeck_core::update::check::{self, CheckOutcome, DownloadFail};
use pcdeck_core::update::keys::{Keyring, PublicKey, TEST_PUBLIC_KEY};
use pcdeck_core::update::manifest;
use pcdeck_core::update::source::{self, Host, Source};
use pcdeck_core::update::state::Reason;
use pcdeck_core::update::transport::{Hop, HopOutcome, NetFail, Transport};
use pcdeck_core::update::version::Version;
use pcdeck_release::console::{TEST_CONFIRM_ENV, TEST_PASS_CONFIRM_ENV, TEST_PASS_ENV};
use pcdeck_release::keyfile;
use pcdeck_release::payload::Fields;
use pcdeck_release::{check as tool_check, ecdsa, hexkey, wrap};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use test_dir::TestDir;

const GROUP: &str = "pcdeck-r6-s7";
const PASS: &str = "시험용 암호 S7-roundtrip ①②";
const BIN: &str = env!("CARGO_BIN_EXE_pcdeck-release");

/// 도구 실행 결과 + 출력 모음(비밀 대조용).
struct Run {
    out: Output,
}

impl Run {
    fn code(&self) -> i32 {
        self.out.status.code().unwrap_or(-1)
    }
    fn text(&self) -> String {
        format!("{}{}", String::from_utf8_lossy(&self.out.stdout), String::from_utf8_lossy(&self.out.stderr))
    }
}

/// 도구 실행. `pass` = 암호 환경 변수(None = 지움), 표준 입력은 파이프(콘솔 아님).
fn run(args: &[&str], pass: Option<&str>, extra: &[(&str, &str)]) -> Run {
    let mut c = Command::new(BIN);
    c.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for k in [TEST_PASS_ENV, TEST_PASS_CONFIRM_ENV, TEST_CONFIRM_ENV] {
        c.env_remove(k);
    }
    if let Some(p) = pass {
        c.env(TEST_PASS_ENV, p);
    }
    for (k, v) in extra {
        c.env(k, v);
    }
    Run { out: c.output().expect("도구 실행") }
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

/// 키 만들기(시험 폴더) → (키 파일, 공개 키, 출력).
fn keygen(dir: &Path, name: &str, wrap: &str, all: &mut String) -> (PathBuf, PublicKey) {
    let key = dir.join(format!("{name}.key"));
    let r = run(&["keygen", "--out", s(&key), "--wrap", wrap], Some(PASS), &[]);
    all.push_str(&r.text());
    assert_eq!(r.code(), 0, "keygen {name}: {}", r.text());
    let pub_text = std::fs::read_to_string(dir.join(format!("{name}.key.pub"))).unwrap();
    let public = hexkey::parse_public(&pub_text).unwrap();
    assert!(r.text().contains(&hexkey::to_hex(&public)), "공개 키는 화면에 나온다");
    (key, public)
}

fn app_source() -> Source {
    source::configured().expect("S7: 배포처 상수가 채워져 있다")
}

fn release_url(version: &str) -> String {
    format!("{}v{version}/pcdeck-setup.exe", app_source().download_prefix())
}

/// 결정적 의사 난수 바이트(설치 파일 대역).
fn installer_bytes(n: usize, seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2_654_435_761).max(1);
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn sign(key: &Path, pubs: &[&Path], version: &str, setup: &Path, notes: &Path, out: &Path, pass: Option<&str>, url: Option<&str>) -> Run {
    let url = url.map(str::to_owned).unwrap_or_else(|| release_url(version));
    // 시험 키는 앱 상수(update/keys.rs)에 없다 — 실제 공개 키가 상수에 들어간 뒤(c924d0c)로는 `--rotation`(서명 키가 상수에 없어도 허용)
    // 없이는 거부된다. 그 거부 규칙 자체는 cmd.rs 단위 시험(`signing_key_rules_for_normal_and_rotation_release`)이 본다.
    let mut args = vec!["sign", "--key", s(key), "--rotation"];
    for p in pubs {
        args.push("--pub");
        args.push(s(p));
    }
    let tail = ["--version", version, "--url", &url, "--setup", s(setup), "--notes", s(notes), "--min-os-build", "19045", "--out", s(out)];
    args.extend_from_slice(&tail);
    run(&args, pass, &[])
}

/// 주입 전송자 — (호스트 github.com, 경로) → 200 본문. 그 밖은 404. 실제 네트워크 0.
struct Serve(HashMap<String, Vec<u8>>);

impl Transport for Serve {
    fn hop(&mut self, hop: &Hop<'_>, body: &mut dyn FnMut(&[u8]) -> bool) -> Result<HopOutcome, NetFail> {
        if hop.host != Host::GitHub {
            return Ok(HopOutcome::Status(404));
        }
        match self.0.get(hop.path) {
            Some(b) => Ok(if body(b) { HopOutcome::Complete } else { HopOutcome::Stopped }),
            None => Ok(HopOutcome::Status(404)),
        }
    }
}

// ------------------------------------------------------------------------------------------------ 왕복

#[test]
fn keygen_sign_app_check_download_roundtrip_and_no_secret_output() {
    let dir = TestDir::new(GROUP, "roundtrip");
    let mut all = String::new();
    let (cur_key, cur_pub) = keygen(&dir, "current", "dpapi", &mut all);
    let (next_key, next_pub) = keygen(&dir, "next", "portable", &mut all);
    assert_ne!(cur_pub, next_pub);
    let cur_pub_file = dir.join("current.key.pub");
    let next_pub_file = dir.join("next.key.pub");

    // 키 파일: ACL(상속 끊음 + 현재 사용자·SYSTEM·Administrators), KEY=value 줄만, 감싸기 방식
    let sid = keyfile::current_user_sid().unwrap();
    for (k, m) in [(&cur_key, wrap::Method::Dpapi), (&next_key, wrap::Method::Portable)] {
        let acl = keyfile::acl_report(k).unwrap();
        assert!(acl.is_private_to(&sid), "{}: {acl:?}", k.display());
        let text = std::fs::read_to_string(k).unwrap();
        assert!(text.lines().all(|l| l.starts_with("PCDECK_UPDATE_KEY_") && l.contains('=')), "KEY=value 만");
        assert_eq!(keyfile::read(k).unwrap().wrapped.method, m);
    }
    // .pub 은 비밀 아님 — 일반 ACL(상속) 그대로
    assert!(!keyfile::acl_report(&cur_pub_file).unwrap().protected);

    let setup = dir.join("pcdeck-setup.exe");
    let bytes = installer_bytes(300_000, 7);
    std::fs::write(&setup, &bytes).unwrap();
    let notes = dir.join("notes.txt");
    std::fs::write(&notes, "\u{FEFF}고친 것: 막대 깜박임\r\n둘째 줄 — 역슬래시 \\ 와 따옴표 \"\r\n").unwrap();

    // 현재 키로 서명 → 앱 검증기(manifest::verify + 키링) 통과
    let list = dir.join("update.json");
    let r = sign(&cur_key, &[&cur_pub_file, &next_pub_file], "1.2.3", &setup, &notes, &list, Some(PASS), None);
    all.push_str(&r.text());
    assert_eq!(r.code(), 0, "{}", r.text());
    let body = std::fs::read(&list).unwrap();
    let keys = Keyring::for_test(&[cur_pub, next_pub]);
    let offer = manifest::verify(&body, &keys, &app_source()).expect("앱 검증기 통과");
    assert_eq!(offer.version, Version(1, 2, 3));
    assert_eq!(offer.size, bytes.len() as u64);
    assert_eq!(offer.sha256, pcdeck_core::storage::fsops::hash::sha256(&bytes).unwrap());
    assert_eq!(offer.notes_ko, "고친 것: 막대 깜박임\n둘째 줄 — 역슬래시 \\ 와 따옴표 \"");
    assert_eq!(offer.url, release_url("1.2.3"));
    assert_eq!(offer.min_os_build, 19045);
    // 다른 키만 든 키링은 거부(SIGNATURE_INVALID)
    assert!(manifest::verify(&body, &Keyring::for_test(&[next_pub]), &app_source()).is_err());
    assert!(manifest::verify(&body, &Keyring::for_test(&[TEST_PUBLIC_KEY]), &app_source()).is_err());

    // 앱 확인 순서 전체(주입 전송자): 목록 → 사용 가능 → [지금 설치] → 받기 → 크기·해시 대조 통과
    let mut net = Serve(HashMap::from([(app_source().list_path(), body.clone()), (offer.download_path().to_owned(), bytes.clone())]));
    let report = check::check_list(&mut net, &keys, &app_source(), Version(1, 2, 0), None, 22631);
    assert_eq!(report.outcome, CheckOutcome::Available(offer.clone()));
    let updates = dir.join("updates");
    let ready = check::download(&mut net, &offer, &updates).expect("원본 설치 파일은 통과");
    drop(ready);

    // 변조된 설치 파일 → HASH_MISMATCH(같은 크기 1바이트 변조·크기 다름 둘 다)
    let mut tampered = bytes.clone();
    tampered[1234] ^= 0x01;
    let mut bad_net = Serve(HashMap::from([(offer.download_path().to_owned(), tampered)]));
    let bad_dir = dir.join("updates-bad");
    match check::download(&mut bad_net, &offer, &bad_dir) {
        Err(DownloadFail::Rejected(Reason::HashMismatch, d)) => assert_eq!(d, "sha256"),
        other => panic!("변조 설치 파일은 HASH_MISMATCH 여야 한다: {:?}", other.map(|_| ())),
    }
    let mut short_net = Serve(HashMap::from([(offer.download_path().to_owned(), bytes[..bytes.len() - 1].to_vec())]));
    assert!(matches!(check::download(&mut short_net, &offer, &bad_dir), Err(DownloadFail::Rejected(Reason::HashMismatch, _))));

    // 다음 키로 서명한 목록도 통과(교체·유출 대비 — SPEC §8)
    let list2 = dir.join("update-next.json");
    let r = sign(&next_key, &[&cur_pub_file, &next_pub_file], "1.2.4", &setup, &notes, &list2, Some(PASS), None);
    all.push_str(&r.text());
    assert_eq!(r.code(), 0, "{}", r.text());
    let body2 = std::fs::read(&list2).unwrap();
    assert!(manifest::verify(&body2, &keys, &app_source()).is_ok());

    // 사람용 verify 명령
    let r = run(&["verify", "--pub", s(&cur_pub_file), s(&list)], None, &[]);
    all.push_str(&r.text());
    assert_eq!(r.code(), 0, "{}", r.text());
    assert!(r.text().contains("통과"));
    let r = run(&["verify", "--pub", s(&next_pub_file), s(&list)], None, &[]);
    all.push_str(&r.text());
    assert_eq!(r.code(), 1, "다른 공개 키로는 거부: {}", r.text());

    // 비밀 값 출력 0: 개인 값 d(16진·base64)·암호·키 파일의 감싼 블롭 줄
    for k in [&cur_key, &next_key] {
        let kf = keyfile::read(k).unwrap();
        let blob = kf.unlock(&SecretBytes::new(PASS.as_bytes().to_vec())).unwrap();
        let d = &blob.expose()[72..104];
        for needle in [hexkey::to_hex(d), hexkey::to_hex(d).to_uppercase(), b64::encode(d), b64::encode(&kf.wrapped.blob)] {
            assert!(!all.contains(&needle), "비밀 값이 화면에 나왔다");
        }
        let file_text = std::fs::read_to_string(k).unwrap();
        let blob_line = file_text.lines().find(|l| l.starts_with("PCDECK_UPDATE_KEY_BLOB=")).unwrap();
        assert!(!all.contains(&blob_line["PCDECK_UPDATE_KEY_BLOB=".len()..]), "키 파일 블롭이 화면에 나왔다");
    }
    assert!(!all.contains(PASS), "암호가 화면에 나왔다");
}

// ------------------------------------------------------------------------------------------------ S4 시험 벡터

fn vector_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../pcdeck-core/tests/data/update_vectors")
}

/// S4 시험 개인 키(`test_d`·`test_pub`) → CNG 개인 블롭.
fn s4_test_blob() -> (SecretBytes, PublicKey) {
    let text = std::fs::read_to_string(vector_dir().join("TEST-KEYS-NOT-FOR-RELEASE.txt")).unwrap();
    let get = |k: &str| {
        text.lines().find_map(|l| l.split_once('=').filter(|(kk, _)| kk.trim() == k).map(|(_, v)| v.trim().to_owned())).unwrap()
    };
    let d = hexkey::from_hex(&get("test_d")).unwrap();
    let public: PublicKey = hexkey::from_hex(&get("test_pub")).unwrap().try_into().unwrap();
    assert_eq!(public, TEST_PUBLIC_KEY);
    let mut blob = Vec::with_capacity(ecdsa::PRIVATE_BLOB_LEN);
    blob.extend_from_slice(&windows_magic().to_le_bytes());
    blob.extend_from_slice(&32u32.to_le_bytes());
    blob.extend_from_slice(&public[1..]);
    blob.extend_from_slice(&d);
    (SecretBytes::new(blob), public)
}

/// S4 의 "다른 키"(`other_pub` — 어떤 키링에도 없음).
fn other_public() -> PublicKey {
    let text = std::fs::read_to_string(vector_dir().join("TEST-KEYS-NOT-FOR-RELEASE.txt")).unwrap();
    let v = text.lines().find_map(|l| l.split_once('=').filter(|(k, _)| k.trim() == "other_pub").map(|(_, v)| v.trim().to_owned())).unwrap();
    hexkey::from_hex(&v).unwrap().try_into().unwrap()
}

fn windows_magic() -> u32 {
    0x3253_4345 // BCRYPT_ECDSA_PRIVATE_P256_MAGIC 'ECS2'
}

#[test]
fn s4_vectors_reproduced_by_signing_tool() {
    let expected = std::fs::read(vector_dir().join("expected.json")).unwrap();
    let opts = ParseOptions { max_depth: 16, max_bytes: 1 << 20, allow_bom: false };
    let doc = json::parse_bytes(&expected, &opts).unwrap();
    let vectors = doc.as_object().unwrap().get("vectors").unwrap();
    let Value::Array(vectors) = vectors else { panic!("vectors") };
    let src = Source::new("pcdeck-test", "pcdeck-test").unwrap();

    // 시험 키를 도구의 키 파일 형식으로 감싸 시험 폴더에 저장 → 다시 읽어 풀어서 쓴다(저장 경로까지 같은 코드)
    let dir = TestDir::new(GROUP, "vectors");
    let (blob, public) = s4_test_blob();
    let pw = SecretBytes::new(PASS.as_bytes().to_vec());
    let kf = keyfile::KeyFile { public, wrapped: wrap::wrap(wrap::Method::Dpapi, &blob, &public, &pw).unwrap() };
    let key_path = dir.join("s4-test.key");
    keyfile::write_new_private(&key_path, kf.render().as_bytes()).unwrap();
    let key = keyfile::read(&key_path).unwrap().unlock(&pw).unwrap();

    assert_eq!(vectors.len(), 3);
    let mut same_bytes = 0;
    for v in vectors {
        let o = v.as_object().unwrap();
        let st = |k: &str| o.get(k).and_then(Value::as_str).unwrap().to_owned();
        let int = |k: &str| o.get(k).and_then(Value::as_number).and_then(|n| n.as_i64()).unwrap() as u64;
        let file = st("file");
        let original = std::fs::read(vector_dir().join(&file)).unwrap();
        let (payload, _) = manifest::unwrap_outer(&original).unwrap();
        // ① 도구의 payload 직렬화 — 벡터 1 은 S4 도우미와 같은 압축 형식이라 바이트 단위로 같아야 한다. 벡터 2·3 은 일부러 다른
        //    원문(2: 들여쓰기·키 순서·끝 줄바꿈, 3: 모르는 필드·\u 이스케이프 — "원문 바이트에 서명" 확인용)이라 바이트는 다르고,
        //    도구가 만든 압축 원문도 같은 Offer 로 풀리는지를 본다(③).
        let fields = Fields {
            version: st("version"),
            released_at: st("released_at"),
            notes_ko: st("notes_ko"),
            url: st("url"),
            sha256_hex: st("sha256"),
            size: int("size"),
            min_os_build: int("min_os_build"),
        };
        let canonical = fields.text().into_bytes();
        if canonical == payload {
            same_bytes += 1;
        } else {
            assert!(file != "vector-1.update.json", "압축 형식 벡터(1)는 바이트가 같아야 한다");
        }
        // ② 같은 원문(벡터의 payload 바이트 그대로)에 도구로 서명 → 앱 검증기 통과, 원래 벡터와 같은 Offer
        //    (ECDSA 는 무작위라 서명 바이트는 다르다 — 검증 통과가 기준)
        let keys = Keyring::for_test(&[TEST_PUBLIC_KEY]);
        let theirs = manifest::verify(&original, &keys, &src).unwrap();
        for raw in [payload.clone(), canonical] {
            let sig = ecdsa::sign(&key, &manifest::signed_message(&raw)).unwrap();
            let body = pcdeck_release::payload::outer(&raw, &sig);
            assert_ne!(body, original, "{file}: 서명은 새로 만든 것");
            // ③ 앱 검증기 = 도구 검증과 같은 결과
            let ours = manifest::verify(&body, &keys, &src).unwrap_or_else(|r| panic!("{file}: {r:?}"));
            assert_eq!(ours, theirs, "{file}");
            assert_eq!(tool_check::verify_list(&body, &[TEST_PUBLIC_KEY], &src).unwrap().offer, theirs);
            // 다른 키(other)로는 거부
            assert!(manifest::verify(&body, &Keyring::for_test(&[other_public()]), &src).is_err());
        }
    }
    assert_eq!(same_bytes, 1, "벡터 1 바이트 일치");
}

// ------------------------------------------------------------------------------------------------ 거부

#[test]
fn wrong_password_fails_and_creates_no_list() {
    let dir = TestDir::new(GROUP, "wrongpass");
    let mut all = String::new();
    let (key, _) = keygen(&dir, "k", "dpapi", &mut all);
    let (pkey, _) = keygen(&dir, "p", "portable", &mut all);
    let setup = dir.join("pcdeck-setup.exe");
    std::fs::write(&setup, installer_bytes(1000, 3)).unwrap();
    let notes = dir.join("notes.txt");
    std::fs::write(&notes, "고침").unwrap();
    for (k, pubf) in [(&key, dir.join("k.key.pub")), (&pkey, dir.join("p.key.pub"))] {
        let out = dir.join("update.json");
        let r = sign(k, &[&pubf], "1.0.1", &setup, &notes, &out, Some("틀린 암호 wrong-password"), None);
        assert_eq!(r.code(), 1, "{}", r.text());
        assert!(r.text().contains("키를 풀지 못했습니다"), "{}", r.text());
        assert!(!out.exists(), "암호가 틀리면 목록 파일 0");
    }
}

#[test]
fn keygen_refusals_create_nothing() {
    let dir = TestDir::new(GROUP, "refuse");
    let mut all = String::new();

    // ① 파이프 입력(암호 환경 변수 없음 → 콘솔 경로) 거부
    let k = dir.join("pipe.key");
    let r = run(&["keygen", "--out", s(&k)], None, &[]);
    assert_eq!(r.code(), 1, "{}", r.text());
    assert!(r.text().contains("콘솔이 아닙니다"), "{}", r.text());
    assert!(!k.exists() && !dir.join("pipe.key.pub").exists());

    // ② 두 번 입력이 다름 / 짧은 암호
    let k = dir.join("mismatch.key");
    let r = run(&["keygen", "--out", s(&k)], Some(PASS), &[(TEST_PASS_CONFIRM_ENV, "다른 암호 different-1")]);
    assert_eq!(r.code(), 1, "{}", r.text());
    assert!(!k.exists());
    let r = run(&["keygen", "--out", s(&k)], Some("짧은암호"), &[]);
    assert_eq!(r.code(), 1, "{}", r.text());
    assert!(!k.exists());

    // ③ git 저장소 안 거부 — 시험 폴더 안에 `.git` 표시를 둔 가짜 저장소, 그리고 이 저장소 자체(판정 함수)
    let repo = dir.join("fake-repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::create_dir_all(repo.join("sub")).unwrap();
    let k = repo.join("sub").join("in-repo.key");
    let r = run(&["keygen", "--out", s(&k)], Some(PASS), &[]);
    assert_eq!(r.code(), 1, "{}", r.text());
    assert!(r.text().contains("git 저장소 안"), "{}", r.text());
    assert!(!k.exists());
    let real = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("target").join("s7-should-not-exist.key");
    let real = pcdeck_release::place::absolute(&real).unwrap();
    assert!(pcdeck_release::place::enclosing_git_repo(&real).is_some(), "이 저장소 안 경로는 저장소 안으로 판정");
    let r = run(&["keygen", "--out", s(&real)], Some(PASS), &[]);
    assert_eq!(r.code(), 1, "{}", r.text());
    assert!(!real.exists());

    // ④ 시험 빌드는 시험 폴더 밖에 쓰지 않는다
    let outside = std::env::temp_dir().join("pcdeck-r6-s7-outside-should-not-exist.key");
    let r = run(&["keygen", "--out", s(&outside)], Some(PASS), &[]);
    assert_eq!(r.code(), 1, "{}", r.text());
    assert!(!outside.exists());

    // ⑤ 이미 있는 파일은 덮어쓰지 않는다
    let (k, _) = keygen(&dir, "exists", "dpapi", &mut all);
    let before = std::fs::read(&k).unwrap();
    let r = run(&["keygen", "--out", s(&k)], Some(PASS), &[]);
    assert_eq!(r.code(), 1, "{}", r.text());
    assert_eq!(std::fs::read(&k).unwrap(), before);

    // ⑥ --require-removable: 이 PC 의 %TEMP%(내장 디스크)는 거부, 판정 못 하는 경우도 확인 답이 yes 가 아니면 거부
    let k = dir.join("removable.key");
    let r = run(&["keygen", "--out", s(&k), "--require-removable"], Some(PASS), &[(TEST_CONFIRM_ENV, "no")]);
    assert_eq!(r.code(), 1, "{}", r.text());
    assert!(!k.exists() && !dir.join("removable.key.pub").exists());
    eprintln!("--require-removable 출력(%TEMP%): {}", r.text().lines().last().unwrap_or(""));
}

/// 보안 검토 발견 6: 동기화 폴더(OneDrive 환경 변수 세 개가 가리키는 폴더) 아래에는 키를 만들지 않는다 — 가짜 시험 폴더를 환경 변수로 준다.
/// 실제 OneDrive 폴더는 건드리지 않는다. 같은 환경에서 비슷한 이름의 형제 폴더·밖 폴더는 통과(과잉 거부 없음).
#[test]
fn keygen_refuses_synced_folders_but_not_look_alikes() {
    let dir = TestDir::new(GROUP, "synced");
    let sync = dir.join("OneDrive");
    let sibling = dir.join("OneDrive2");
    std::fs::create_dir_all(sync.join("keys")).unwrap();
    std::fs::create_dir_all(&sibling).unwrap();

    for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        let env = [(var, s(&sync))];
        // 바로 아래·하위 폴더·대소문자 다른 경로·`..` 로 돌아 들어온 경로
        // (시험 폴더 앞부분은 그대로 — 시험 빌드의 "시험 폴더 안" 확인이 먼저 걸리지 않게 마지막 조각만 바꾼다)
        let lower = dir.join("onedrive").join("keys").join("lower.key");
        let dotdot = sibling.join("..").join("OneDrive").join("dotdot.key");
        for k in [sync.join("direct.key"), sync.join("keys").join("sub.key"), lower, dotdot] {
            let r = run(&["keygen", "--out", s(&k), "--wrap", "dpapi"], Some(PASS), &env);
            assert_eq!(r.code(), 1, "{var} {}: {}", k.display(), r.text());
            assert!(r.text().contains("동기화 폴더") && r.text().contains("서명 키"), "{}", r.text());
            assert!(!k.exists() && !PathBuf::from(format!("{}.pub", k.display())).exists(), "아무것도 만들지 않는다");
        }
    }
    assert_eq!(std::fs::read_dir(&sync).unwrap().flatten().filter(|e| e.path().is_file()).count(), 0);

    // 정션(폴더 별명)으로 동기화 폴더를 가리키는 경로 — 실제 위치를 풀어 대조한다
    let alias = dir.join("alias");
    let made = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&alias).arg(&sync).output().is_ok_and(|o| o.status.success());
    if made {
        let k = alias.join("via-junction.key");
        let r = run(&["keygen", "--out", s(&k), "--wrap", "dpapi"], Some(PASS), &[("OneDrive", s(&sync))]);
        assert_eq!(r.code(), 1, "{}", r.text());
        assert!(!sync.join("via-junction.key").exists());
    } else {
        eprintln!("정션을 만들지 못해 정션 경유 확인은 건너뜀");
    }

    // 같은 환경에서도 형제 폴더(OneDrive2)는 통과하고, 환경 변수가 없으면 막지 않는다
    let ok = sibling.join("fine.key");
    let r = run(&["keygen", "--out", s(&ok), "--wrap", "dpapi"], Some(PASS), &[("OneDrive", s(&sync))]);
    assert_eq!(r.code(), 0, "{}", r.text());
    assert!(ok.exists());
    let fine_cleared = sibling.join("fine-none.key");
    let mut c = Command::new(BIN);
    c.args(["keygen", "--out", s(&fine_cleared), "--wrap", "dpapi"]).env(TEST_PASS_ENV, PASS).stdin(Stdio::piped());
    for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        c.env_remove(var);
    }
    let out = c.output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn sign_refusals_create_nothing() {
    let dir = TestDir::new(GROUP, "signrefuse");
    let mut all = String::new();
    let (key, _) = keygen(&dir, "k", "dpapi", &mut all);
    let (_, _) = keygen(&dir, "other", "dpapi", &mut all);
    let pubf = dir.join("k.key.pub");
    let other_pub = dir.join("other.key.pub");
    let setup = dir.join("pcdeck-setup.exe");
    std::fs::write(&setup, installer_bytes(1000, 5)).unwrap();
    let notes = dir.join("notes.txt");
    std::fs::write(&notes, "고침").unwrap();
    let out = dir.join("update.json");

    // 키 파일의 공개 키가 --pub 에 없음(암호를 묻기 전에 거부)
    let r = sign(&key, &[&other_pub], "1.0.1", &setup, &notes, &out, Some(PASS), None);
    assert_eq!(r.code(), 1, "{}", r.text());
    // 앱 상수와 다른 배포처
    let r = sign(&key, &[&pubf], "1.0.1", &setup, &notes, &out, Some(PASS), Some("https://github.com/someone-else/pcdeck-app/releases/download/v1.0.1/pcdeck-setup.exe"));
    assert_eq!(r.code(), 1, "{}", r.text());
    // 태그 ≠ 버전
    let r = sign(&key, &[&pubf], "1.0.1", &setup, &notes, &out, Some(PASS), Some(&release_url("1.0.2")));
    assert_eq!(r.code(), 2, "{}", r.text());
    // 앱이 지울 글자(양방향 재정의)가 든 변경 내용
    let bad_notes = dir.join("bad-notes.txt");
    std::fs::write(&bad_notes, "뒤집기\u{202E}끝").unwrap();
    let r = sign(&key, &[&pubf], "1.0.1", &setup, &bad_notes, &out, Some(PASS), None);
    assert_eq!(r.code(), 2, "{}", r.text());
    // 버전 모양
    let r = sign(&key, &[&pubf], "1.0.01", &setup, &notes, &out, Some(PASS), Some(&release_url("1.0.01")));
    assert_eq!(r.code(), 2, "{}", r.text());
    // 이미 있는 목록 파일은 덮어쓰지 않는다
    std::fs::write(&out, b"old").unwrap();
    let r = sign(&key, &[&pubf], "1.0.1", &setup, &notes, &out, Some(PASS), None);
    assert_eq!(r.code(), 1, "{}", r.text());
    assert_eq!(std::fs::read(&out).unwrap(), b"old");
}

#[test]
fn build_info_reports_test_build_marker() {
    let r = run(&["build-info"], None, &[]);
    assert_eq!(r.code(), 0);
    assert!(r.text().contains("test-pass: on"));
    assert!(r.text().contains(pcdeck_release::TEST_PASS_BUILD_MARKER));
}
