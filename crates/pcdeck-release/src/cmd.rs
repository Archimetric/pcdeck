//! 명령 — `keygen`·`sign`·`verify`·`build-info`. 화면 출력은 공개 값(공개 키·지문·해시·경로)뿐이다 — 개인 키·암호·감싼 블롭은
//! 어떤 줄에도 싣지 않는다(시험 `secrets_never_printed` 가 stdout·stderr 를 대조).

use crate::check::{self, Verified};
use crate::keyfile::{self, KeyFile};
use crate::payload::{self, Fields, MAX_INSTALLER_BYTES, MAX_NOTES_FILE};
use crate::place::{self, Medium};
use crate::wrap::{self, Method};
use crate::{Fail, console, ecdsa, hexkey};
use pcdeck_core::storage::fsops::hash::{self as sha, Sha256};
use pcdeck_core::update::keys::PublicKey;
use pcdeck_core::update::source::{self, Source};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "\
pcdeck-release — pcdeck 업데이트 서명 도구(개발 전용, 배포물에 없음)

  pcdeck-release keygen --out <키 파일> [--require-removable] [--wrap dpapi|portable]
      ECDSA P-256 키 쌍을 만들어 개인 키를 감싸 <키 파일> 에(새 파일만, 상속 끊은 ACL), 공개 키를 <키 파일>.pub 와 화면에.
      암호는 콘솔에서 두 번(화면에 안 보임). git 저장소 안 경로는 거부.
      --require-removable  내장 고정 디스크면 거부(외장 USB 하드·SSD·USB 메모리만), 판정 못 하면 확인 질문
      --wrap dpapi         (기본) 이 PC·이 Windows 사용자 DPAPI + 암호 — 현재 키
      --wrap portable      암호만(PBKDF2-SHA256 600,000회 + AES-256-GCM) — 다른 PC 에서도 풀림, 다음 키용

  pcdeck-release sign --key <키 파일> --pub <16진|.pub> [--pub <..>] --version x.y.z --url <설치 파일 URL>
                      --setup <설치 파일> --notes <UTF-8 변경 내용 파일> --min-os-build N --out <update.json> [--rotation]
      설치 파일 SHA-256·크기 → payload → 서명 → 주어진 공개 키로 다시 검증해 통과할 때만 <update.json> 을 새로 만든다.
      서명 키는 앱 공개 키 상수(update/keys.rs)에 있어야 한다. --rotation = 키 교체 릴리스(옛 현재 키로 서명 — 상수에 없어도 됨).

  pcdeck-release verify --pub <16진|.pub> [--pub <..>] [--source OWNER/REPO] <update.json>
      앱 검증기와 같은 순서로 검증(배포처는 앱 상수, 상수가 비었으면 --source 필수).

  pcdeck-release build-info
      이 실행 파일이 시험 기능(test-pass) 빌드인지 출력.

종료 코드: 0 통과 · 1 거부 · 2 사용 오류 · 3 OS·CNG 실패";

/// 인자 묶음 — `--이름 값` 과 위치 인자.
struct Args {
    named: Vec<(String, Option<String>)>,
    positional: Vec<String>,
}

const FLAGS: [&str; 2] = ["--require-removable", "--rotation"];

impl Args {
    fn parse(args: &[String]) -> Result<Args, Fail> {
        let mut named = Vec::new();
        let mut positional = Vec::new();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if a.starts_with("--") {
                if FLAGS.contains(&a.as_str()) {
                    named.push((a.clone(), None));
                } else {
                    let v = it.next().ok_or_else(|| Fail::usage(format!("{a} 뒤에 값이 없습니다")))?;
                    named.push((a.clone(), Some(v.clone())));
                }
            } else {
                positional.push(a.clone());
            }
        }
        Ok(Args { named, positional })
    }

    fn allow(&self, known: &[&str]) -> Result<(), Fail> {
        match self.named.iter().find(|(k, _)| !known.contains(&k.as_str())) {
            Some((k, _)) => Err(Fail::usage(format!("모르는 인자: {k}"))),
            None => Ok(()),
        }
    }

    fn all(&self, name: &str) -> Vec<&str> {
        self.named.iter().filter(|(k, _)| k == name).filter_map(|(_, v)| v.as_deref()).collect()
    }

    fn one(&self, name: &str) -> Result<&str, Fail> {
        match self.all(name).as_slice() {
            [v] => Ok(v),
            [] => Err(Fail::usage(format!("{name} 가 필요합니다"))),
            _ => Err(Fail::usage(format!("{name} 는 한 번만"))),
        }
    }

    fn opt(&self, name: &str) -> Result<Option<&str>, Fail> {
        match self.all(name).as_slice() {
            [] => Ok(None),
            [v] => Ok(Some(v)),
            _ => Err(Fail::usage(format!("{name} 는 한 번만"))),
        }
    }

    fn flag(&self, name: &str) -> bool {
        self.named.iter().any(|(k, _)| k == name)
    }
}

/// 진입 — 인자(프로그램 이름 뺌) → 종료 코드.
pub fn run(args: &[String]) -> i32 {
    #[cfg(feature = "test-pass")]
    eprintln!("[시험 빌드 {} — 암호를 환경 변수에서 받고 %TEMP%\\{}\\ 밖에는 쓰지 않는다]", crate::TEST_PASS_BUILD_MARKER, place::TEST_ROOT_NAME);
    let result = match args.split_first() {
        Some((c, rest)) if c == "keygen" => keygen(rest),
        Some((c, rest)) if c == "sign" => sign(rest),
        Some((c, rest)) if c == "verify" => verify(rest),
        Some((c, _)) if c == "build-info" => {
            build_info();
            Ok(())
        }
        Some((c, _)) if c == "--help" || c == "-h" || c == "help" => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(Fail::usage(USAGE)),
    };
    match result {
        Ok(()) => 0,
        Err(f) => {
            eprintln!("오류: {}", f.message);
            f.code
        }
    }
}

fn build_info() {
    println!("pcdeck-release {}", env!("CARGO_PKG_VERSION"));
    #[cfg(feature = "test-pass")]
    println!("test-pass: on ({})", crate::TEST_PASS_BUILD_MARKER);
    #[cfg(not(feature = "test-pass"))]
    println!("test-pass: off");
}

fn pub_path_of(out: &Path) -> PathBuf {
    let mut s = out.as_os_str().to_owned();
    s.push(".pub");
    PathBuf::from(s)
}

// ------------------------------------------------------------------------------------------------ keygen

fn keygen(rest: &[String]) -> Result<(), Fail> {
    let a = Args::parse(rest)?;
    a.allow(&["--out", "--require-removable", "--wrap"])?;
    if !a.positional.is_empty() {
        return Err(Fail::usage("keygen 은 위치 인자를 받지 않습니다"));
    }
    let method = match a.opt("--wrap")? {
        None | Some("dpapi") => Method::Dpapi,
        Some("portable") => Method::Portable,
        Some(o) => return Err(Fail::usage(format!("--wrap 은 dpapi 또는 portable: {o}"))),
    };
    let out = place::check_new_file_place(Path::new(a.one("--out")?), "키 파일")?;
    let pub_out = place::check_new_file_place(&pub_path_of(&out), "공개 키 파일")?;

    if a.flag("--require-removable") {
        match place::medium_of(&out) {
            Medium::Removable(k) => eprintln!("매체 확인: 이동식·외장({}) — 통과", k.as_str()),
            Medium::Internal(k) => {
                return Err(Fail::refused(format!(
                    "--require-removable: 이 위치는 내장 고정 디스크·네트워크({})입니다 — 외장 매체 경로를 주세요. 아무 파일도 만들지 않았습니다",
                    k.as_str()
                )));
            }
            Medium::Unknown(k) => {
                eprintln!(
                    "경고: 이 위치의 매체 종류를 판정하지 못했습니다({}) — 외장 매체가 맞는지 직접 확인하세요.",
                    k.map_or("조회 실패", |k| k.as_str())
                );
                if !console::confirm("외장 매체가 맞습니까?")? {
                    return Err(Fail::refused("취소했습니다 — 아무 파일도 만들지 않았습니다"));
                }
            }
        }
    }

    let password = console::read_new_password()?;
    let (blob, public) = ecdsa::generate()?;
    let kf = KeyFile { public, wrapped: wrap::wrap(method, &blob, &public, &password)? };
    let text = kf.render();

    // 쓰기 전 자기 확인: 다시 읽어 같은 암호로 풀리고, 그 키의 서명이 공개 키로 검증된다
    let back = KeyFile::parse(&text)?.unlock(&password)?;
    if back.expose() != blob.expose() {
        return Err(Fail::os("감싼 키를 다시 풀었더니 값이 다릅니다 — 아무 파일도 만들지 않았습니다"));
    }
    let probe = b"pcdeck-update-v1\nkeygen-self-check";
    let sig = ecdsa::sign(&back, probe)?;
    if !pcdeck_core::update::verify::p256(&public, probe, &sig).unwrap_or(false) {
        return Err(Fail::os("새 키의 서명이 검증되지 않습니다 — 아무 파일도 만들지 않았습니다"));
    }
    drop(back);
    drop(blob);

    keyfile::write_new_private(&out, text.as_bytes())?;
    let user = keyfile::current_user_sid()?;
    let acl = keyfile::acl_report(&out)?;
    if !acl.is_private_to(&user) {
        return Err(Fail::os(format!(
            "키 파일의 ACL 이 예상과 다릅니다(상속 끊음={}, ACE {}개) — 이 파일을 쓰지 말고 CTO 에게 알리세요: {}",
            acl.protected,
            acl.aces.len(),
            out.display()
        )));
    }
    let reread = keyfile::read(&out)?;
    if reread != kf || reread.unlock(&password)?.len() != ecdsa::PRIVATE_BLOB_LEN {
        return Err(Fail::os(format!("키 파일을 다시 읽어 풀지 못했습니다 — 이 파일을 쓰지 마세요: {}", out.display())));
    }
    drop(password);
    let hex = hexkey::to_hex(&public);
    keyfile::write_new_plain(&pub_out, format!("{hex}\n").as_bytes())?;

    println!("키 파일: {}", out.display());
    println!("  감싸기: {}", method.as_str());
    println!("  ACL: 상속 끊음, 허용 3개(현재 사용자·SYSTEM·Administrators) — 확인됨");
    println!("공개 키 파일: {}", pub_out.display());
    println!("공개 키(비밀 아님): {hex}");
    println!("공개 키 지문: {}", hexkey::fingerprint(&public));
    println!("암호를 잊으면 이 키는 다시 풀 수 없습니다. 키 파일을 복사해 두지 마세요(개발 규칙 §16 ④).");
    Ok(())
}

// ------------------------------------------------------------------------------------------------ sign

/// 설치 파일 SHA-256·크기(상한 64 MiB — 넘으면 읽기를 멈춘다).
fn hash_setup(path: &Path) -> Result<([u8; 32], u64), Fail> {
    let mut f = std::fs::File::open(path).map_err(|e| Fail::usage(format!("설치 파일을 열지 못했습니다: {} ({e})", path.display())))?;
    let mut h = Sha256::new().map_err(|e| Fail::os(format!("SHA-256 준비 실패: {e}")))?;
    let mut buf = vec![0u8; 1 << 20];
    let mut size = 0u64;
    loop {
        let n = f.read(&mut buf).map_err(|e| Fail::os(format!("설치 파일 읽기 실패 ({e})")))?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > MAX_INSTALLER_BYTES {
            return Err(Fail::refused(format!("설치 파일이 앱의 받기 상한(64 MiB)을 넘습니다: {}", path.display())));
        }
        h.update(&buf[..n]).map_err(|e| Fail::os(format!("SHA-256 실패: {e}")))?;
    }
    if size == 0 {
        return Err(Fail::usage("설치 파일이 비어 있습니다"));
    }
    Ok((h.finish().map_err(|e| Fail::os(format!("SHA-256 실패: {e}")))?, size))
}

fn read_capped(path: &Path, max: u64, what: &str) -> Result<Vec<u8>, Fail> {
    let f = std::fs::File::open(path).map_err(|e| Fail::usage(format!("{what} 을 열지 못했습니다: {} ({e})", path.display())))?;
    let mut v = Vec::new();
    f.take(max + 1).read_to_end(&mut v).map_err(|e| Fail::usage(format!("{what} 을 읽지 못했습니다 ({e})")))?;
    if v.len() as u64 > max {
        return Err(Fail::usage(format!("{what} 이 너무 큽니다(최대 {max}바이트)")));
    }
    Ok(v)
}

/// 서명 키가 지금 소스의 앱 공개 키 상수(`keys.rs`)에 있는가. 없으면 거부 — 단 **키 교체 릴리스**(`--rotation`)는 예외다: 그 빌드는
/// 새 키 쌍을 싣고 있고, 이미 설치된 앱이 믿는 **옛 현재 키**로 서명해야 하므로 서명 키가 새 상수에 없는 것이 정상이다(SPEC §8 교체).
fn check_signing_key_against_app(app: &[PublicKey], signing: &PublicKey, rotation: bool) -> Result<(), Fail> {
    // app = check::production_keys() (시험은 값을 넣어 본다)
    if app.is_empty() {
        eprintln!("경고: 앱의 공개 키 상수(update/keys.rs CURRENT·NEXT)가 비어 있습니다 — 지금 빌드한 앱은 어떤 목록도 받지 않습니다.");
        return Ok(());
    }
    match (app.contains(signing), rotation) {
        (true, false) => Ok(()),
        (true, true) => Err(Fail::usage("--rotation 인데 서명 키가 새 앱 상수에 그대로 있습니다 — 교체 릴리스가 아니면 --rotation 을 빼세요")),
        (false, true) => {
            eprintln!(
                "주의(--rotation): 서명 키 {} 는 이 빌드의 앱 상수에 없습니다 — 이미 설치된 앱이 믿는 옛 키로 교체 릴리스를 서명합니다.",
                hexkey::fingerprint(signing)
            );
            Ok(())
        }
        (false, false) => Err(Fail::refused(format!(
            "서명 키 {} 는 앱에 들어간 키(update/keys.rs)가 아닙니다 — 키 교체 릴리스면 --rotation",
            hexkey::fingerprint(signing)
        ))),
    }
}

fn sign(rest: &[String]) -> Result<(), Fail> {
    let a = Args::parse(rest)?;
    a.allow(&["--key", "--pub", "--version", "--url", "--setup", "--notes", "--min-os-build", "--out", "--rotation"])?;
    if !a.positional.is_empty() {
        return Err(Fail::usage("sign 은 위치 인자를 받지 않습니다"));
    }
    // 1. 공개 입력 모양(암호를 묻기 전에 전부)
    let version = a.one("--version")?.to_owned();
    payload::check_version(&version)?;
    let url = a.one("--url")?.to_owned();
    let src = payload::source_of_url(&url, &version)?;
    match source::configured() {
        Some(app) if app != src => {
            return Err(Fail::refused(format!("URL 의 배포처가 앱 상수(update/source.rs)와 다릅니다: 앱 = {}", app.release_page())));
        }
        Some(_) => {}
        None => eprintln!("경고: 앱의 배포처 상수(update/source.rs OWNER·REPO)가 비어 있습니다 — 지금 빌드한 앱은 업데이트를 확인하지 않습니다."),
    }
    let min_os_build = payload::check_int("--min-os-build", a.one("--min-os-build")?)?;
    let notes = payload::notes_from_bytes(&read_capped(Path::new(a.one("--notes")?), MAX_NOTES_FILE, "변경 내용 파일")?)?;
    let pubs: Vec<PublicKey> = a.all("--pub").into_iter().map(hexkey::read_public_arg).collect::<Result<_, _>>()?;
    if pubs.is_empty() || pubs.len() > 2 {
        return Err(Fail::usage("--pub 는 1~2개(현재·다음 공개 키)"));
    }
    let out = place::check_new_file_place(Path::new(a.one("--out")?), "목록 파일")?;
    let key_path = place::absolute(Path::new(a.one("--key")?))?;
    if crate::is_test_build() && !key_path.starts_with(place::test_root()) {
        return Err(Fail::refused("시험 기능 빌드는 %TEMP%\\pcdeck-r6-s7\\ 밖의 키 파일을 쓰지 않습니다"));
    }
    let kf = keyfile::read(&key_path)?;
    if !pubs.contains(&kf.public) {
        return Err(Fail::refused(format!(
            "키 파일의 공개 키({})가 --pub 목록에 없습니다 — 다른 키 파일이거나 --pub 가 틀렸습니다",
            hexkey::fingerprint(&kf.public)
        )));
    }
    check_signing_key_against_app(&check::production_keys(), &kf.public, a.flag("--rotation"))?;
    let (digest, size) = hash_setup(Path::new(a.one("--setup")?))?;
    let fields = Fields {
        version: version.clone(),
        released_at: payload::released_at_now(),
        notes_ko: notes,
        url: url.clone(),
        sha256_hex: sha::hex(&digest),
        size,
        min_os_build,
    };
    let payload_text = fields.text();

    // 2. 암호 → 풀기 → 서명 → 키 바이트는 이 블록 끝에서 지운다(SecretBytes drop)
    let sig = {
        let password = console::read_password("서명 암호(화면에 보이지 않음): ")?;
        let key = kf.unlock(&password)?;
        drop(password);
        ecdsa::sign(&key, &pcdeck_core::update::manifest::signed_message(payload_text.as_bytes()))?
    };
    let body = payload::outer(payload_text.as_bytes(), &sig);

    // 3. 쓰기 전 자기 검증(앱 검증기 단계 그대로) + 필드 대조 — 통과하지 못하면 파일을 만들지 않는다
    let v = check::verify_list(&body, &pubs, &src)?;
    expect_fields(&v, &fields, &digest)?;
    keyfile::write_new_plain(&out, &body)?;
    // 4. 쓴 바이트를 다시 읽어 같은지 + 다시 검증
    let disk = read_capped(&out, pcdeck_core::update::manifest::MAX_LIST_BYTES as u64, "목록 파일")?;
    if disk != body || check::verify_list(&disk, &pubs, &src).is_err() {
        return Err(Fail::os(format!("쓴 목록 파일이 검증한 바이트와 다릅니다 — 이 파일을 올리지 마세요: {}", out.display())));
    }

    println!("목록 파일: {}", out.display());
    println!("  version: {}", fields.version);
    println!("  released_at: {}", fields.released_at);
    println!("  url: {}", fields.url);
    println!("  sha256: {}", fields.sha256_hex);
    println!("  size: {}", fields.size);
    println!("  min_os_build: {}", fields.min_os_build);
    println!("  서명 키 지문: {} (자기 검증 통과)", hexkey::fingerprint(&pubs[v.key_index]));
    Ok(())
}

fn expect_fields(v: &Verified, f: &Fields, digest: &[u8; 32]) -> Result<(), Fail> {
    let o = &v.offer;
    let same = o.version.to_string() == f.version
        && o.released_at == f.released_at
        && o.notes_ko == f.notes_ko
        && o.url == f.url
        && &o.sha256 == digest
        && o.size == f.size
        && o.min_os_build == f.min_os_build;
    if same { Ok(()) } else { Err(Fail::os("자기 검증한 목록의 필드가 입력과 다릅니다 — 아무 파일도 만들지 않았습니다")) }
}

// ------------------------------------------------------------------------------------------------ verify

fn verify(rest: &[String]) -> Result<(), Fail> {
    let a = Args::parse(rest)?;
    a.allow(&["--pub", "--source"])?;
    let [file] = a.positional.as_slice() else {
        return Err(Fail::usage("verify 는 update.json 경로 하나를 받습니다"));
    };
    let pubs: Vec<PublicKey> = a.all("--pub").into_iter().map(hexkey::read_public_arg).collect::<Result<_, _>>()?;
    let src = match (a.opt("--source")?, source::configured()) {
        (Some(s), _) => {
            let (o, r) = s.split_once('/').ok_or_else(|| Fail::usage("--source 는 OWNER/REPO"))?;
            Source::new(o, r).ok_or_else(|| Fail::usage("--source 글자 모양"))?
        }
        (None, Some(app)) => app,
        (None, None) => return Err(Fail::usage("앱 배포처 상수가 비어 있습니다 — --source OWNER/REPO 를 주세요")),
    };
    let body = read_capped(Path::new(file), pcdeck_core::update::manifest::MAX_LIST_BYTES as u64, "목록 파일")?;
    let v = check::verify_list(&body, &pubs, &src)?;
    let o = &v.offer;
    println!("통과 — 공개 키 {}번째(지문 {})", v.key_index + 1, hexkey::fingerprint(&pubs[v.key_index]));
    println!("  version: {}", o.version);
    println!("  released_at: {}", o.released_at);
    println!("  url: {}", o.url);
    println!("  sha256: {}", sha::hex(&o.sha256));
    println!("  size: {}", o.size);
    println!("  min_os_build: {}", o.min_os_build);
    println!("  notes_ko(표시용): {}", o.notes_ko.replace('\n', " / "));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signing_key_rules_for_normal_and_rotation_release() {
        let (_, a) = ecdsa::generate().unwrap();
        let (_, b) = ecdsa::generate().unwrap();
        let (_, old) = ecdsa::generate().unwrap();
        // 상수가 비면 경고만(지금 상태)
        assert!(check_signing_key_against_app(&[], &old, false).is_ok());
        // 보통 릴리스: 서명 키가 상수에 있어야 한다
        assert!(check_signing_key_against_app(&[a, b], &a, false).is_ok());
        assert_eq!(check_signing_key_against_app(&[a, b], &old, false).unwrap_err().code, crate::EXIT_REFUSED);
        // 교체 릴리스: 옛 현재 키(새 상수에 없음)로 서명 — 허용, 상수에 있는 키에 --rotation 은 사용 오류
        assert!(check_signing_key_against_app(&[a, b], &old, true).is_ok());
        assert_eq!(check_signing_key_against_app(&[a, b], &a, true).unwrap_err().code, crate::EXIT_USAGE);
    }

    #[test]
    fn args_parse_flags_and_values() {
        let v: Vec<String> = ["--out", "x", "--require-removable", "--rotation", "pos"].iter().map(|s| s.to_string()).collect();
        let a = Args::parse(&v).unwrap();
        assert_eq!(a.one("--out").unwrap(), "x");
        assert!(a.flag("--require-removable") && a.flag("--rotation"));
        assert_eq!(a.positional, vec!["pos".to_owned()]);
        assert!(a.allow(&["--out"]).is_err());
        assert!(Args::parse(&["--out".to_owned()]).is_err());
    }
}
