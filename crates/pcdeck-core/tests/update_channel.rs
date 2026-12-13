//! R6 S4 — 업데이트 목록 검증 (SPEC-R6 §4.2·§4.3, AC-32·AC-63). 고정 시험 벡터 3개 + 서명·base64·payload·리디렉션·버전·OS 빌드·
//! 크기 거부를 [`check::check_list`] 와 [`manifest::verify`] 로 본다(설치 단계 0 — 확인은 목록만 받는다). 주입 전송자만 — 실제 인터넷 0.
//!
//! 시험 벡터 다시 만들기(시험 키·서명이 바뀔 때만): `PCDECK_REGEN_UPDATE_VECTORS=1 cargo test -p pcdeck-core --features test-keys
//! --test update_channel -- --ignored regenerate_update_vectors`. ECDSA 서명은 매번 달라지므로 다시 만들면 파일이 바뀐다(S7 은 그 파일을 쓴다).

mod update_support;
#[path = "common/design_docs.rs"]
mod design_docs;

use pcdeck_core::json::{self, Value};
use pcdeck_core::update::check::{self, CheckOutcome};
use pcdeck_core::update::keys::{Keyring, TEST_PUBLIC_KEY};
use pcdeck_core::update::manifest::{self, MAX_LIST_BYTES, signed_message};
use pcdeck_core::update::source::Host;
use pcdeck_core::update::state::Reason;
use pcdeck_core::update::version::Version;
use update_support::*;

const CURRENT: Version = Version(1, 2, 0);
const OS: u32 = 26100;

// ---------------------------------------------------------------- 고정 시험 벡터 3개 (§4.2 6)

/// 벡터 payload 원문(이 바이트가 그대로 서명 대상). LF·역슬래시·한글을 `notes_ko` 에 — 원문 바이트 서명이라 이스케이프 표기·공백·키
/// 순서가 그대로 보존돼야 검증된다.
fn vector_payloads() -> Vec<&'static str> {
    vec![
        // 1: LF(\n) + 한글, 촘촘한 표기
        r#"{"version":"1.2.3","released_at":"2026-11-20T09:00:00Z","notes_ko":"첫 줄\n둘째 줄 — 업데이트 확인을 고쳤습니다","url":"https://github.com/pcdeck-test/pcdeck-test/releases/download/v1.2.3/pcdeck-setup-1.2.3.exe","sha256":"3f1c5e0a9b7d2c4e6f8a0b1c2d3e4f5061728394a5b6c7d8e9f0a1b2c3d4e5f6","size":1048576,"min_os_build":19045}"#,
        // 2: 역슬래시·따옴표 이스케이프 + 줄바꿈·들여쓰기 있는 표기(공백도 서명 대상)
        "{\n  \"notes_ko\": \"설치 위치: C:\\\\Users\\\\<이름>\\\\AppData\\\\Local\\\\Programs\\\\pcdeck\\\\ — 역슬래시 \\\\ 와 따옴표 \\\" 그대로\",\n  \"version\": \"2.0.0\",\n  \"released_at\": \"2026-12-01T00:00:00Z\",\n  \"url\": \"https://github.com/pcdeck-test/pcdeck-test/releases/download/v2.0.0/pcdeck-setup-2.0.0.exe\",\n  \"sha256\": \"0000000000000000000000000000000000000000000000000000000000000000\",\n  \"size\": 0,\n  \"min_os_build\": 0\n}\n",
        // 3: \u 이스케이프 한글·LF·CR·탭·양방향 재정의(Cf)·제로폭 + 모르는 필드(AC-63 "command") + 중첩 값
        r#"{"command":"rm -rf / && restart","version":"10.20.30","x":{"a":[1,2,{"b":"}"}]},"released_at":"2027-01-02T03:04:05Z","notes_ko":"\uD55C\uAE00 이스케이프\r\n\t탭 \u202E뒤집기\u202C 제로폭\u200B끝 \\ 역슬래시","url":"https://github.com/pcdeck-test/pcdeck-test/releases/download/v10.20.30/pcdeck-setup-10.20.30.exe","sha256":"ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff","size":67108864,"min_os_build":22631,"future":null}"#,
    ]
}

fn expected_for(payload: &str, file: &str) -> Value {
    let offer = manifest::parse_payload(payload.as_bytes(), &source()).expect("벡터 payload 는 모양 검사를 통과해야 함");
    let raw_notes = json::parse(payload).unwrap().get("notes_ko").unwrap().as_str().unwrap().to_owned();
    let msg = signed_message(payload.as_bytes());
    Value::object([
        ("file", Value::String(file.to_owned())),
        ("signed_message_sha256", Value::String(hex(&pcdeck_core::peers::crypto::cng::sha256(&[&msg]).unwrap()))),
        ("result", Value::String("valid".to_owned())),
        ("version", Value::String(offer.version.to_string())),
        ("released_at", Value::String(offer.released_at.clone())),
        ("notes_ko", Value::String(raw_notes)),
        ("notes_display", Value::String(offer.notes_ko.clone())),
        ("url", Value::String(offer.url.clone())),
        ("sha256", Value::String(hex(&offer.sha256))),
        ("size", Value::from(offer.size as i64)),
        ("min_os_build", Value::from(offer.min_os_build as i64)),
    ])
}

#[test]
#[ignore = "시험 벡터를 다시 만들 때만(PCDECK_REGEN_UPDATE_VECTORS=1)"]
fn regenerate_update_vectors() {
    if std::env::var("PCDECK_REGEN_UPDATE_VECTORS").ok().as_deref() != Some("1") {
        return;
    }
    let key = test_key("test");
    assert_eq!(key.public, TEST_PUBLIC_KEY, "키 파일의 test_pub = keys.rs 의 TEST_PUBLIC_KEY");
    let mut list = Vec::new();
    for (i, p) in vector_payloads().into_iter().enumerate() {
        let file = format!("vector-{}.update.json", i + 1);
        std::fs::write(vectors_dir().join(&file), signed(p, &key)).unwrap();
        list.push(expected_for(p, &file));
    }
    let doc = Value::object([
        ("comment", Value::String("시험 전용 — 배포물에 없음. SPEC-R6 §4.2 6 고정 시험 벡터(S4 가 만들고 S7 서명 도구가 같은 벡터로 시험). 서명 키 = TEST-KEYS-NOT-FOR-RELEASE.txt 의 test_*. 서명 대상 = \"pcdeck-update-v1\\n\" ‖ payload 원문 바이트 → SHA-256 → ECDSA P-256(P1363 r‖s 64바이트)".to_owned())),
        ("public_key", Value::String(hex(&TEST_PUBLIC_KEY))),
        ("source", Value::String(format!("{OWNER}/{REPO}"))),
        ("vectors", Value::Array(list)),
    ]);
    std::fs::write(vectors_dir().join("expected.json"), escape_format_chars(&json::to_string_pretty(&doc)) + "\n").unwrap();
}

/// 직렬화한 JSON 안의 Cf 글자(양방향 재정의·제로폭)를 `\uXXXX` 로 — 저장소 파일에 보이지 않는 글자를 그대로 두지 않는다(같은 값으로 해독됨).
fn escape_format_chars(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if manifest::is_format_char(c) {
            let mut units = [0u16; 2];
            for u in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{u:04X}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[test]
fn three_fixed_vectors_verify_and_parse_as_expected() {
    let expected = json::parse(&std::fs::read_to_string(vectors_dir().join("expected.json")).unwrap()).unwrap();
    assert_eq!(expected.get("public_key").unwrap().as_str().unwrap(), hex(&TEST_PUBLIC_KEY));
    let vectors = expected.get("vectors").unwrap().as_array().unwrap();
    assert_eq!(vectors.len(), 3, "§4.2 6 벡터 3개");
    let payloads = vector_payloads();
    let keys = keyring();
    for (i, v) in vectors.iter().enumerate() {
        let file = v.get("file").unwrap().as_str().unwrap();
        let body = std::fs::read(vectors_dir().join(file)).unwrap();
        // 파일의 payload 원문 = 이 시험의 원문(바이트 그대로)
        let (payload, sig) = manifest::unwrap_outer(&body).unwrap();
        assert_eq!(payload, payloads[i].as_bytes(), "{file} payload 원문");
        assert_eq!(sig.len(), 64);
        let offer = manifest::verify(&body, &keys, &source()).unwrap_or_else(|e| panic!("{file}: {e:?}"));
        let s = |k: &str| v.get(k).unwrap().as_str().unwrap().to_owned();
        assert_eq!(offer.version.to_string(), s("version"), "{file}");
        assert_eq!(offer.released_at, s("released_at"));
        assert_eq!(offer.notes_ko, s("notes_display"));
        assert_eq!(offer.url, s("url"));
        assert_eq!(hex(&offer.sha256), s("sha256"));
        assert_eq!(offer.size, v.get("size").unwrap().as_u64().unwrap());
        assert_eq!(offer.min_os_build, v.get("min_os_build").unwrap().as_u64().unwrap());
        let msg = signed_message(&payload);
        assert_eq!(hex(&pcdeck_core::peers::crypto::cng::sha256(&[&msg]).unwrap()), s("signed_message_sha256"));
        // 원문 notes 와 표시용 notes
        assert_eq!(json::parse(payloads[i]).unwrap().get("notes_ko").unwrap().as_str().unwrap(), s("notes_ko"));
        // 운영 키링(S7 전 = 비어 있음)으로는 거부
        assert!(manifest::verify(&body, &Keyring::production(), &source()).is_err(), "{file}: 운영 키링은 시험 키를 모른다");
    }
    // 벡터별 특징이 실제로 들어 있다(LF·역슬래시·한글)
    let notes: Vec<String> = vectors.iter().map(|v| v.get("notes_ko").unwrap().as_str().unwrap().to_owned()).collect();
    assert!(notes[0].contains('\n') && notes[0].contains("첫 줄"));
    assert!(notes[1].contains('\\') && notes[1].contains("역슬래시"));
    assert!(notes[2].contains("한글") && notes[2].contains('\u{202E}') && notes[2].contains("\r\n"));
    let disp: Vec<String> = vectors.iter().map(|v| v.get("notes_display").unwrap().as_str().unwrap().to_owned()).collect();
    // v3: LF 는 남는다(여러 줄 변경 내용). 그 밖의 제어 문자와 Cf 는 없다
    assert!(
        disp.iter().all(|d| !d.chars().any(|c| (c.is_control() && c != '\n') || manifest::is_format_char(c))),
        "표시 글에 LF 밖의 제어·Cf 없음"
    );
    assert!(disp[0].contains('\n') && disp[2].contains('\n'), "LF 는 표시 글에 남는다");
}

/// CNG ECDSA 서명 형식 실측(§4.2 1 — 문서에 없음): `BCryptSignHash` P-256 = 64바이트(r ‖ s), 그 서명이 검증을 통과하고 DER 은 거부.
#[test]
fn cng_signature_is_p1363_64_bytes_and_der_is_rejected() {
    let key = test_key("test");
    let payload = Payload::new("1.3.0", b"x").text();
    let raw = sign_raw(&key, &signed_message(payload.as_bytes()));
    assert_eq!(raw.len(), 64, "CNG P-256 서명 길이");
    assert!(manifest::verify(&outer(payload.as_bytes(), &raw), &keyring(), &source()).is_ok());
    let der = to_der(&raw);
    assert!((70..=72).contains(&der.len()) && der[0] == 0x30, "DER 모양");
    let r = manifest::verify(&outer(payload.as_bytes(), &der), &keyring(), &source()).unwrap_err();
    assert_eq!(r.detail, "signature_length");
}

/// 03 IF-07 "사용자 문구 `[R6 S4]`" 행·§4.5 `update_rejected` 사유 목록 = 코어 상수(같은 글자).
#[test]
fn user_texts_and_reason_codes_match_03() {
    use pcdeck_core::update::state::text;
    // 공개 소스 트리(내부 설계 문서 폴더 없음)에서는 건너뛴다(`common/design_docs.rs`).
    let Some(doc) = design_docs::read("docs/plan/03-features.md") else { return };
    let row = doc.lines().find(|l| l.starts_with("| 사용자 문구 `[R6 S4]`")).expect("03 IF-07 사용자 문구 행");
    for r in Reason::ALL {
        assert!(row.contains(&format!("`{}` \"{}\"", r.code(), r.text_ko())), "{r:?}");
    }
    assert!(row.contains(text::STREAK) && row.contains(text::DISK));
    let kinds = doc.lines().find(|l| l.starts_with("| `update_rejected` |")).expect("§4.5 update_rejected 행");
    for r in Reason::ALL {
        assert!(kinds.contains(&format!("`{}`", r.code())), "{r:?}");
    }
}

// ---------------------------------------------------------------- 목록 거부(AC-32) — check_list 경유, 설치 단계 0

fn run(net: &FakeNet, highest: Option<Version>, os: u32) -> check::CheckReport {
    let mut t = net.clone();
    check::check_list(&mut t, &keyring(), &source(), CURRENT, highest, os)
}

fn rejected(r: &check::CheckReport) -> (Reason, Option<Version>) {
    match &r.outcome {
        CheckOutcome::Rejected { reason, offered, .. } => (*reason, *offered),
        other => panic!("거부여야 함: {other:?}"),
    }
}

fn good_payload() -> Payload {
    Payload::new("1.3.0", &[0x5A; 1000])
}

/// 받은 홉에 설치 파일 경로가 없다(설치 단계 0).
fn no_install_hop(net: &FakeNet) {
    assert!(net.calls().iter().all(|(_, p)| !p.contains("pcdeck-setup-")), "확인은 목록만 — 설치 파일 요청 0: {:?}", net.calls());
}

#[test]
fn good_list_via_github_redirect_chain_is_available() {
    let net = FakeNet::default();
    let p = good_payload();
    net.serve_list_via_redirects("1.3.0", signed(&p.text(), &test_key("test")));
    let r = run(&net, None, OS);
    match r.outcome {
        CheckOutcome::Available(o) => assert_eq!(o.version, Version(1, 3, 0)),
        other => panic!("{other:?}"),
    }
    assert_eq!(r.verified, Some(Version(1, 3, 0)));
    let hosts: Vec<Host> = net.calls().iter().map(|c| c.0).collect();
    assert_eq!(hosts, vec![Host::GitHub, Host::GitHub, Host::ReleaseAssets], "302 두 번 직접 따라감");
    assert_eq!(net.calls()[2].1, "/github-production-release-asset/1001?sp=r&sv=2025-01-05&sig=abc%2Bdef", "조각(#) 버림·쿼리 유지");
    no_install_hop(&net);
}

#[test]
fn tampered_payload_signature_der_base64_other_key_are_signature_invalid() {
    let key = test_key("test");
    let p = good_payload().text();
    let sig = sign_raw(&key, &signed_message(p.as_bytes()));
    let mut cases: Vec<(&str, Vec<u8>)> = Vec::new();
    // 변조 payload: 서명 뒤에 버전 한 글자를 바꿈
    let tampered = p.replace("1.3.0", "1.9.0");
    cases.push(("변조 payload", outer(tampered.as_bytes(), &sig)));
    // 변조 서명: 마지막 바이트 뒤집기
    let mut bad_sig = sig.clone();
    bad_sig[63] ^= 0x01;
    cases.push(("변조 서명", outer(p.as_bytes(), &bad_sig)));
    // DER 서명
    cases.push(("DER 서명", outer(p.as_bytes(), &to_der(&sig))));
    // 비정규 base64: 서명 끝 글자의 쓰이지 않는 비트를 1 로(같은 바이트로 해독되는 다른 글자열). 64바이트 = 패딩 `==`(남는 4비트)
    let canonical = pcdeck_core::update::b64::encode(&sig);
    let pad = canonical.bytes().rev().take_while(|&c| c == b'=').count();
    assert_eq!(pad, 2, "64바이트 base64 = 패딩 2개");
    let at = canonical.len() - pad - 1;
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let idx = alphabet.iter().position(|&c| c == canonical.as_bytes()[at]).unwrap();
    assert_eq!(idx & 0x0F, 0, "정규 인코딩의 남는 비트는 0");
    let mut noncanon = canonical.clone().into_bytes();
    noncanon[at] = alphabet[idx | 0x01];
    let nc = String::from_utf8(noncanon).unwrap();
    assert_ne!(nc, canonical);
    let body = format!("{{\"format\":1,\"payload\":\"{}\",\"signature\":\"{nc}\"}}", pcdeck_core::update::b64::encode(p.as_bytes()));
    cases.push(("비정규 base64(서명)", body.into_bytes()));
    let body = format!(
        "{{\"format\":1,\"payload\":\"{}\",\"signature\":\"{}\"}}",
        pcdeck_core::update::b64::encode(p.as_bytes()),
        canonical.trim_end_matches('=')
    );
    cases.push(("패딩 없는 base64(서명)", body.into_bytes()));
    let mut wrapped = pcdeck_core::update::b64::encode(p.as_bytes());
    wrapped.insert_str(8, "\\n");
    let body = format!("{{\"format\":1,\"payload\":\"{wrapped}\",\"signature\":\"{canonical}\"}}");
    cases.push(("줄바꿈 든 base64(payload)", body.into_bytes()));
    let url_safe = canonical.replace('+', "-").replace('/', "_");
    if url_safe != canonical {
        let body = format!("{{\"format\":1,\"payload\":\"{}\",\"signature\":\"{url_safe}\"}}", pcdeck_core::update::b64::encode(p.as_bytes()));
        cases.push(("URL 안전 base64", body.into_bytes()));
    }
    // 다른 키
    cases.push(("다른 키", signed(&p, &test_key("other"))));
    // 바깥 모양
    cases.push(("format 2", String::from_utf8(signed(&p, &key)).unwrap().replace("\"format\":1", "\"format\":2").into_bytes()));
    cases.push(("format 1.0", String::from_utf8(signed(&p, &key)).unwrap().replace("\"format\":1", "\"format\":1.0").into_bytes()));
    cases.push(("바깥 중복 키", String::from_utf8(signed(&p, &key)).unwrap().replacen("{", "{\"format\":1,", 1).into_bytes()));
    cases.push(("JSON 아님", b"<html>rate limited</html>".to_vec()));
    for (name, body) in cases {
        let net = FakeNet::default();
        net.serve_list(body);
        let r = run(&net, None, OS);
        assert!(matches!(r.outcome, CheckOutcome::Rejected { .. }), "{name}: {:?}", r.outcome);
        assert_eq!(rejected(&r), (Reason::SignatureInvalid, None), "{name}");
        assert_eq!(r.verified, None, "{name}");
        no_install_hop(&net);
    }
}

#[test]
fn signed_payload_shape_violations_are_signature_invalid() {
    let key = test_key("test");
    let base = good_payload();
    let mut cases: Vec<(&str, String)> = Vec::new();
    let with = |f: &dyn Fn(&mut Payload)| {
        let mut p = base.clone();
        f(&mut p);
        p.text()
    };
    cases.push(("버전 앞자리 0", with(&|p| p.version = "01.3.0".into())));
    cases.push(("버전 4조각", with(&|p| p.version = "1.3.0.1".into())));
    cases.push(("released_at 모양", with(&|p| p.released_at = "2026-11-20 09:00:00".into())));
    cases.push(("sha256 대문자", with(&|p| p.sha256 = p.sha256.to_uppercase())));
    cases.push(("size 지수", with(&|p| p.size = "1e3".into())));
    cases.push(("size 소수", with(&|p| p.size = "1000.0".into())));
    cases.push(("size 음수 0", with(&|p| p.size = "-0".into())));
    cases.push(("size 17자리", with(&|p| p.size = "10000000000000000".into())));
    cases.push(("min_os_build 문자열", with(&|p| p.min_os_build = "\"19045\"".into())));
    cases.push(("url 다른 저장소", with(&|p| p.url = "https://github.com/someone/else/releases/download/v1/x.exe".into())));
    cases.push(("url 쿼리", with(&|p| p.url.push_str("?x=1"))));
    cases.push(("url 퍼센트", with(&|p| p.url = p.url.replace("pcdeck-setup", "pcdeck%2Dsetup"))));
    cases.push(("url ..", with(&|p| p.url = p.url.replace("/v1.3.0/", "/../"))));
    cases.push(("url http", with(&|p| p.url = p.url.replace("https://", "http://"))));
    cases.push(("duplicate key", with(&|p| p.extra = ",\"version\":\"9.9.9\"".into())));
    cases.push(("필드 없음", base.text().replace(",\"min_os_build\":19045", "")));
    cases.push(("배열", format!("[{}]", base.text())));
    for (name, text) in cases {
        let net = FakeNet::default();
        net.serve_list(signed(&text, &key));
        let r = run(&net, None, OS);
        assert!(matches!(r.outcome, CheckOutcome::Rejected { .. }), "{name}: {:?}", r.outcome);
        assert_eq!(rejected(&r).0, Reason::SignatureInvalid, "{name}");
        no_install_hop(&net);
    }
}

#[test]
fn unknown_fields_are_ignored_and_never_acted_on_ac63() {
    let key = test_key("test");
    let mut p = good_payload();
    p.extra = r#","command":"restart","settings":{"update_check_enabled":"0"},"peer":"10.0.0.1:46410","cleanup":["C:\\"]"#.into();
    let net = FakeNet::default();
    net.serve_list(signed(&p.text(), &key));
    let r = run(&net, None, OS);
    assert!(matches!(r.outcome, CheckOutcome::Available(_)), "{:?}", r.outcome);
    assert_eq!(net.call_count(), 1, "목록 한 번 외 요청 0");
    no_install_hop(&net);
}

#[test]
fn version_rules_downgrade_same_and_below_remembered_highest() {
    let key = test_key("test");
    let cases: [(&str, Option<Version>, Option<Reason>, bool); 6] = [
        ("1.1.9", None, Some(Reason::Downgrade), false),               // 낮은 버전
        ("1.2.0", None, None, false),                                   // 같은 버전 = 최신(거부 기록 없음 — §4.3)
        ("1.3.0", Some(Version(1, 4, 0)), Some(Reason::Downgrade), false), // 기억한 최고보다 낮음
        ("1.2.0", Some(Version(1, 4, 0)), Some(Reason::Downgrade), false), // 옛 목록(현재와 같지만 최고는 더 높음)
        ("1.4.0", Some(Version(1, 4, 0)), None, true),                  // 같은 최고 버전(아직 설치 안 함) = 다시 제안
        ("2.0.0", Some(Version(1, 4, 0)), None, true),
    ];
    for (v, highest, want, available) in cases {
        let net = FakeNet::default();
        net.serve_list(signed(&Payload::new(v, b"x").text(), &key));
        let r = run(&net, highest, OS);
        match want {
            Some(reason) => assert_eq!(rejected(&r), (reason, Version::parse(v)), "{v} / {highest:?}"),
            None if available => assert!(matches!(r.outcome, CheckOutcome::Available(_)), "{v}"),
            None => assert_eq!(r.outcome, CheckOutcome::UpToDate, "{v}"),
        }
        no_install_hop(&net);
    }
}

#[test]
fn os_build_too_old_is_rejected_with_version() {
    let mut p = good_payload();
    p.min_os_build = "26200".into();
    let net = FakeNet::default();
    net.serve_list(signed(&p.text(), &test_key("test")));
    let r = run(&net, None, 26100);
    assert_eq!(rejected(&r), (Reason::OsTooOld, Some(Version(1, 3, 0))));
    assert_eq!(r.verified, Some(Version(1, 3, 0)), "서명·버전은 통과 — 최고 버전으로 기억");
    let r = run(&net, None, 26200);
    assert!(matches!(r.outcome, CheckOutcome::Available(_)), "같은 빌드는 통과");
}

#[test]
fn list_over_64_kib_is_rejected_while_reading() {
    let net = FakeNet::default();
    net.route(Host::GitHub, &source().list_path(), Resp::Stream(MAX_LIST_BYTES as u64 + 1));
    assert_eq!(rejected(&run(&net, None, OS)), (Reason::SignatureInvalid, None));
    // 정확히 64 KiB 는 상한 안(그 뒤 JSON 이 아니라 거부되는 것은 같은 사유)
    let net = FakeNet::default();
    net.route(Host::GitHub, &source().list_path(), Resp::Stream(MAX_LIST_BYTES as u64));
    assert_eq!(rejected(&run(&net, None, OS)).0, Reason::SignatureInvalid);
}

#[test]
fn redirects_outside_allowed_hosts_are_host_mismatch() {
    let list = source().list_path();
    let locations = [
        "//evil.example/update.json",
        "https:\\\\evil.example\\update.json",
        "https://github.com@evil.example/update.json",
        "https://github.com./x/update.json",
        "HTTPS://github.com/x/update.json",
        "https://github.com:8443/x/update.json",
        "/pcdeck-test/pcdeck-test/releases/download/v1/update.json",
        "update.json",
        "https://evil.example/update.json",
        "https://objects.githubusercontent.com/x",
        "http://github.com/x/update.json",
        "https://release-assets.githubusercontent.com.evil.example/x",
        "https://gith%75b.com/x",
    ];
    for loc in locations {
        let net = FakeNet::default();
        net.route(Host::GitHub, &list, Resp::Redirect(302, Some(loc.to_owned())));
        let r = run(&net, None, OS);
        assert_eq!(rejected(&r), (Reason::HostMismatch, None), "{loc}");
        assert_eq!(net.call_count(), 1, "{loc}: 허용 밖으로는 연결하지 않는다");
    }
    // 대문자 호스트는 소문자로 바꿔 비교(§4.1) — 같은 호스트로 따라간다
    let net = FakeNet::default();
    net.route(Host::GitHub, &list, Resp::Redirect(301, Some("https://GITHUB.COM/a".to_owned())));
    net.route(Host::GitHub, "/a", Resp::Ok(signed(&good_payload().text(), &test_key("test"))));
    assert!(matches!(run(&net, None, OS).outcome, CheckOutcome::Available(_)));
}

#[test]
fn fifth_redirect_missing_location_bad_status_and_failure_are_network() {
    let list = source().list_path();
    // 3xx 다섯 번: /h0 → /h1 → … → 다섯 번째에서 NETWORK
    let net = FakeNet::default();
    net.route(Host::GitHub, &list, Resp::Redirect(302, Some("https://github.com/h1".into())));
    for i in 1..=4 {
        net.route(Host::GitHub, &format!("/h{i}"), Resp::Redirect(307, Some(format!("https://github.com/h{}", i + 1))));
    }
    net.route(Host::GitHub, "/h5", Resp::Ok(signed(&good_payload().text(), &test_key("test"))));
    assert_eq!(rejected(&run(&net, None, OS)), (Reason::Network, None));
    assert_eq!(net.call_count(), 5, "다섯 번째 3xx 에서 멈춤(여섯 번째 요청 없음)");
    // 3xx 네 번은 따라간다
    let net = FakeNet::default();
    net.route(Host::GitHub, &list, Resp::Redirect(302, Some("https://github.com/h2".into())));
    for i in 2..=4 {
        net.route(Host::GitHub, &format!("/h{i}"), Resp::Redirect(308, Some(format!("https://github.com/h{}", i + 1))));
    }
    net.route(Host::GitHub, "/h5", Resp::Ok(signed(&good_payload().text(), &test_key("test"))));
    assert!(matches!(run(&net, None, OS).outcome, CheckOutcome::Available(_)));
    for (name, resp) in [
        ("Location 없음", Resp::Redirect(302, None)),
        ("300", Resp::Redirect(300, Some("https://github.com/x".into()))),
        ("304", Resp::Status(304)),
        ("404", Resp::Status(404)),
        ("500", Resp::Status(500)),
        ("연결 실패", Resp::Fail),
    ] {
        let net = FakeNet::default();
        net.route(Host::GitHub, &list, resp);
        assert_eq!(rejected(&run(&net, None, OS)), (Reason::Network, None), "{name}");
    }
}
