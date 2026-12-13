//! 설치 목록 `install-manifest.json` (SPEC-R6 §1 `[M-4]`) — 읽기(엄격)·쓰기.
//!
//! 형식: `{"format":1,"version":"x.y.z","files":[{"name":"pcdeck.exe","sha256":"<64 소문자 16진>","size":N}, …],"pending_old":["…"]}`
//!
//! 검사 규칙 — **하나라도 어기면 목록 전체를 거부**하고(부르는 쪽은 아무것도 지우지 않는다):
//! - 16 KiB 이하, UTF-8, BOM 없음, JSON 하나(뒤에 다른 글자 없음), 중첩 깊이 8 이하, 중복 키 없음, 알려진 키만.
//! - `format` = 정수 1. `version` = [`Version`] 모양. `size` = 0 이상 2^53 미만 정수(지수·소수·부호 없음).
//! - `files[].name` 은 [`FILE_NAMES`](여덟 — 실행 파일 셋·목록 자신·문서 셋·`LICENSE.txt`) 중 하나와 **대소문자 무시로 같을 때만**(`..\x`·`C:\x`·
//!   `a:b`·`x/y` 는 그 중 어느 것과도 같지 않으므로 거부된다). 같은 이름 두 번 = 거부. `sha256` = 소문자 16진 64글자.
//! - `pending_old[]` 는 그 이름들의 `.<이름>.pcdeck-old` 만(대소문자 무시), 중복 거부.
//!
//! 문서 셋은 R13 T-B5 에서, `LICENSE.txt` 는 R-044 에서 더했다 — 옛 설치(실행 파일 셋 + 목록, 또는 거기에 문서 셋까지)의 목록도 그대로
//! 읽힌다(없는 이름은 목록에 없을 뿐이고, 목록에 없는 파일은 제거 때 건드리지 않는다). 거꾸로 새 목록을 옛 설치기가 읽으면 모르는 이름이라
//! 거부하지만, 설치 폴더의 설치기와 목록은 늘 같은 설치에서 함께 바뀐다.
//!
//! 이 모듈은 파일을 열지 않는다(바이트만 받는다) — 파일 열기는 `fsops`.

use crate::sha256::is_hex64;
use crate::version::Version;

pub const MANIFEST_NAME: &str = "install-manifest.json";
/// 설치 폴더에 넣는 파일 이름(SPEC-R6 §1 의 넷 + R13 T-B5 가 더한 면책·개인정보·이용 조건 문서 셋 + R-044 가 더한 `LICENSE.txt` — 뒤 넷은
/// `docs::NAMES`·`docs::LICENSE_NAME` 과 같다, 시험이 대조). 이 밖의 이름은 만들지도 지우지도 않는다. 앞 넷 = 실행 파일 셋 + 설치 목록 자신.
pub const FILE_NAMES: [&str; 8] = [
    "pcdeck.exe",
    "pcdeck-hook.exe",
    "pcdeck-setup.exe",
    MANIFEST_NAME,
    "DISCLAIMER.txt",
    "PRIVACY.txt",
    "TERMS.txt",
    "LICENSE.txt",
];
pub const MAX_BYTES: usize = 16 * 1024;
const MAX_DEPTH: usize = 8;
const MAX_SIZE: u64 = (1 << 53) - 1;
pub const OLD_SUFFIX: &str = ".pcdeck-old";
pub const NEW_SUFFIX: &str = ".pcdeck-new";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// [`FILE_NAMES`] 의 표기 그대로(목록의 대소문자가 달라도 정규 표기로 바꿔 둔다)
    pub name: &'static str,
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub version: Version,
    pub files: Vec<Entry>,
    /// `.<이름>.pcdeck-old` (정규 표기)
    pub pending_old: Vec<String>,
}

/// 거부 이유(기록에는 이 이름만 — 경로·내용은 남기지 않는다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManifestError {
    TooLarge,
    NotUtf8,
    Syntax,
    TooDeep,
    DuplicateKey,
    UnknownKey,
    MissingKey,
    BadFormat,
    BadVersion,
    BadName,
    DuplicateName,
    BadHash,
    BadSize,
    BadPendingOld,
}

impl ManifestError {
    pub fn code(self) -> &'static str {
        match self {
            ManifestError::TooLarge => "too_large",
            ManifestError::NotUtf8 => "not_utf8",
            ManifestError::Syntax => "syntax",
            ManifestError::TooDeep => "too_deep",
            ManifestError::DuplicateKey => "duplicate_key",
            ManifestError::UnknownKey => "unknown_key",
            ManifestError::MissingKey => "missing_key",
            ManifestError::BadFormat => "bad_format",
            ManifestError::BadVersion => "bad_version",
            ManifestError::BadName => "bad_name",
            ManifestError::DuplicateName => "duplicate_name",
            ManifestError::BadHash => "bad_hash",
            ManifestError::BadSize => "bad_size",
            ManifestError::BadPendingOld => "bad_pending_old",
        }
    }
}

/// [`FILE_NAMES`] 중 하나와 대소문자 무시로 같으면 정규 표기.
pub fn canonical_name(s: &str) -> Option<&'static str> {
    FILE_NAMES.iter().copied().find(|n| n.eq_ignore_ascii_case(s))
}

/// `.<이름>.pcdeck-old`
pub fn old_name(name: &str) -> String {
    format!(".{name}{OLD_SUFFIX}")
}

/// `.<이름>.pcdeck-new`
pub fn new_name(name: &str) -> String {
    format!(".{name}{NEW_SUFFIX}")
}

/// `.<FILE_NAMES 중 하나>.pcdeck-old` 이면 정규 표기.
pub fn canonical_old(s: &str) -> Option<String> {
    FILE_NAMES.iter().map(|n| old_name(n)).find(|o| o.eq_ignore_ascii_case(s))
}

// ---------------------------------------------------------------- 작은 JSON 읽기 (이 형식에 필요한 만큼만)

#[derive(Clone, Debug, PartialEq)]
enum J {
    Null,
    Bool(bool),
    /// 정수 표기 그대로(`0` 또는 `[1-9][0-9]*`). 소수·지수·부호는 구문 단계에서 거부한다.
    Int(String),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

struct P<'a> {
    b: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn ws(&mut self) {
        while let Some(&c) = self.b.get(self.i) {
            if matches!(c, b' ' | b'\t' | b'\n' | b'\r') {
                self.i += 1;
            } else {
                break;
            }
        }
    }

    fn eat(&mut self, c: u8) -> Result<(), ManifestError> {
        self.ws();
        if self.b.get(self.i) == Some(&c) {
            self.i += 1;
            Ok(())
        } else {
            Err(ManifestError::Syntax)
        }
    }

    fn value(&mut self, depth: usize) -> Result<J, ManifestError> {
        if depth > MAX_DEPTH {
            return Err(ManifestError::TooDeep);
        }
        self.ws();
        match self.b.get(self.i).copied() {
            Some(b'{') => {
                self.i += 1;
                let mut out: Vec<(String, J)> = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(J::Obj(out));
                }
                loop {
                    self.ws();
                    let k = self.string()?;
                    if out.iter().any(|(e, _)| *e == k) {
                        return Err(ManifestError::DuplicateKey);
                    }
                    self.eat(b':')?;
                    let v = self.value(depth + 1)?;
                    out.push((k, v));
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(J::Obj(out));
                        }
                        _ => return Err(ManifestError::Syntax),
                    }
                }
            }
            Some(b'[') => {
                self.i += 1;
                let mut out = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(J::Arr(out));
                }
                loop {
                    out.push(self.value(depth + 1)?);
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(J::Arr(out));
                        }
                        _ => return Err(ManifestError::Syntax),
                    }
                }
            }
            Some(b'"') => Ok(J::Str(self.string()?)),
            Some(b't') => self.word(b"true", J::Bool(true)),
            Some(b'f') => self.word(b"false", J::Bool(false)),
            Some(b'n') => self.word(b"null", J::Null),
            Some(c) if c.is_ascii_digit() => {
                let start = self.i;
                while self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                    self.i += 1;
                }
                // 소수·지수는 이 형식에 없다
                if matches!(self.b.get(self.i), Some(b'.' | b'e' | b'E')) {
                    return Err(ManifestError::BadSize);
                }
                let s = std::str::from_utf8(&self.b[start..self.i]).map_err(|_| ManifestError::Syntax)?;
                if s.len() > 1 && s.starts_with('0') {
                    return Err(ManifestError::Syntax);
                }
                Ok(J::Int(s.to_owned()))
            }
            Some(b'-') => Err(ManifestError::BadSize),
            _ => Err(ManifestError::Syntax),
        }
    }

    fn word(&mut self, w: &[u8], v: J) -> Result<J, ManifestError> {
        if self.b.get(self.i..self.i + w.len()) == Some(w) {
            self.i += w.len();
            Ok(v)
        } else {
            Err(ManifestError::Syntax)
        }
    }

    fn hex4(&mut self) -> Result<u32, ManifestError> {
        let s = self.b.get(self.i..self.i + 4).ok_or(ManifestError::Syntax)?;
        let s = std::str::from_utf8(s).map_err(|_| ManifestError::Syntax)?;
        if !s.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(ManifestError::Syntax);
        }
        self.i += 4;
        u32::from_str_radix(s, 16).map_err(|_| ManifestError::Syntax)
    }

    fn string(&mut self) -> Result<String, ManifestError> {
        if self.b.get(self.i) != Some(&b'"') {
            return Err(ManifestError::Syntax);
        }
        self.i += 1;
        let mut out = String::new();
        loop {
            let c = *self.b.get(self.i).ok_or(ManifestError::Syntax)?;
            match c {
                b'"' => {
                    self.i += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.i += 1;
                    let e = *self.b.get(self.i).ok_or(ManifestError::Syntax)?;
                    self.i += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hi = self.hex4()?;
                            let cp = if (0xD800..0xDC00).contains(&hi) {
                                if self.b.get(self.i..self.i + 2) != Some(b"\\u") {
                                    return Err(ManifestError::Syntax);
                                }
                                self.i += 2;
                                let lo = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&lo) {
                                    return Err(ManifestError::Syntax);
                                }
                                0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
                            } else if (0xDC00..0xE000).contains(&hi) {
                                return Err(ManifestError::Syntax);
                            } else {
                                hi
                            };
                            out.push(char::from_u32(cp).ok_or(ManifestError::Syntax)?);
                        }
                        _ => return Err(ManifestError::Syntax),
                    }
                }
                0x00..=0x1f => return Err(ManifestError::Syntax),
                _ => {
                    // UTF-8 한 글자 통째로(입력 전체가 UTF-8 임은 앞에서 확인)
                    let len = match c {
                        0x00..=0x7f => 1,
                        0xc0..=0xdf => 2,
                        0xe0..=0xef => 3,
                        _ => 4,
                    };
                    let s = self.b.get(self.i..self.i + len).ok_or(ManifestError::Syntax)?;
                    out.push_str(std::str::from_utf8(s).map_err(|_| ManifestError::NotUtf8)?);
                    self.i += len;
                }
            }
        }
    }
}

fn object(v: J, allowed: &[&str]) -> Result<Vec<(String, J)>, ManifestError> {
    let J::Obj(o) = v else { return Err(ManifestError::Syntax) };
    if o.iter().any(|(k, _)| !allowed.contains(&k.as_str())) {
        return Err(ManifestError::UnknownKey);
    }
    Ok(o)
}

fn take(o: &mut Vec<(String, J)>, key: &str) -> Result<J, ManifestError> {
    let pos = o.iter().position(|(k, _)| k == key).ok_or(ManifestError::MissingKey)?;
    Ok(o.remove(pos).1)
}

/// 엄격 읽기(머리말 규칙).
pub fn parse(bytes: &[u8]) -> Result<Manifest, ManifestError> {
    if bytes.len() > MAX_BYTES {
        return Err(ManifestError::TooLarge);
    }
    if std::str::from_utf8(bytes).is_err() || bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(ManifestError::NotUtf8);
    }
    let mut p = P { b: bytes, i: 0 };
    let root = p.value(0)?;
    p.ws();
    if p.i != bytes.len() {
        return Err(ManifestError::Syntax);
    }
    let mut o = object(root, &["format", "version", "files", "pending_old"])?;
    match take(&mut o, "format")? {
        J::Int(s) if s == "1" => {}
        _ => return Err(ManifestError::BadFormat),
    }
    let version = match take(&mut o, "version")? {
        J::Str(s) => Version::parse(&s).ok_or(ManifestError::BadVersion)?,
        _ => return Err(ManifestError::BadVersion),
    };
    let J::Arr(files_raw) = take(&mut o, "files")? else { return Err(ManifestError::Syntax) };
    let mut files: Vec<Entry> = Vec::new();
    for f in files_raw {
        let mut fo = object(f, &["name", "sha256", "size"])?;
        let name = match take(&mut fo, "name")? {
            J::Str(s) => canonical_name(&s).ok_or(ManifestError::BadName)?,
            _ => return Err(ManifestError::BadName),
        };
        if files.iter().any(|e| e.name == name) {
            return Err(ManifestError::DuplicateName);
        }
        let sha256 = match take(&mut fo, "sha256")? {
            J::Str(s) if is_hex64(&s) => s,
            _ => return Err(ManifestError::BadHash),
        };
        let size = match take(&mut fo, "size")? {
            J::Int(s) => s.parse::<u64>().ok().filter(|n| *n <= MAX_SIZE).ok_or(ManifestError::BadSize)?,
            _ => return Err(ManifestError::BadSize),
        };
        files.push(Entry { name, sha256, size });
    }
    let J::Arr(old_raw) = take(&mut o, "pending_old")? else { return Err(ManifestError::Syntax) };
    let mut pending_old: Vec<String> = Vec::new();
    for v in old_raw {
        let J::Str(s) = v else { return Err(ManifestError::BadPendingOld) };
        let c = canonical_old(&s).ok_or(ManifestError::BadPendingOld)?;
        if pending_old.contains(&c) {
            return Err(ManifestError::BadPendingOld);
        }
        pending_old.push(c);
    }
    Ok(Manifest { version, files, pending_old })
}

/// 쓰기. 값은 모두 검사를 통과한 모양뿐이라(이름 = 상수, 해시 = 16진, 버전 = 숫자·점) 이스케이프할 글자가 없다.
pub fn to_json(m: &Manifest) -> String {
    let files: Vec<String> = m
        .files
        .iter()
        .map(|e| format!("{{\"name\":\"{}\",\"sha256\":\"{}\",\"size\":{}}}", e.name, e.sha256, e.size))
        .collect();
    let olds: Vec<String> = m.pending_old.iter().map(|o| format!("\"{o}\"")).collect();
    format!(
        "{{\"format\":1,\"version\":\"{}\",\"files\":[{}],\"pending_old\":[{}]}}\n",
        m.version,
        files.join(","),
        olds.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn sample() -> Manifest {
        Manifest {
            version: Version(0, 1, 0),
            files: vec![
                Entry { name: "pcdeck.exe", sha256: H.to_owned(), size: 10 },
                Entry { name: "pcdeck-hook.exe", sha256: H.to_owned(), size: 0 },
            ],
            pending_old: vec![".pcdeck-hook.exe.pcdeck-old".to_owned()],
        }
    }

    fn with_name(name_json: &str) -> String {
        format!(r#"{{"format":1,"version":"0.1.0","files":[{{"name":{name_json},"sha256":"{H}","size":1}}],"pending_old":[]}}"#)
    }

    #[test]
    fn round_trip() {
        let m = sample();
        assert_eq!(parse(to_json(&m).as_bytes()), Ok(m));
    }

    #[test]
    fn names_case_insensitive_to_canonical() {
        let m = parse(with_name("\"PCDECK.EXE\"").as_bytes()).unwrap();
        assert_eq!(m.files[0].name, "pcdeck.exe");
    }

    /// M-4: 목록 밖 이름·경로 꼴·ADS·빈 이름 → 목록 전체 거부
    #[test]
    fn rejects_foreign_names() {
        for bad in [
            r#""..\\x""#,
            r#""..\\pcdeck.exe""#,
            r#""C:\\Windows\\x.exe""#,
            r#""\\\\server\\share\\pcdeck.exe""#,
            r#""pcdeck.exe:ads""#,
            r#""a:b""#,
            r#""sub/pcdeck.exe""#,
            r#""pcdeck.exe ""#,
            r#""pcdeck.exe.""#,
            r#""""#,
            r#""pcdeck.exe\u0000""#,
            "1",
        ] {
            assert_eq!(parse(with_name(bad).as_bytes()), Err(ManifestError::BadName), "{bad}");
        }
    }

    /// R13 T-B5 · R-044: 문서 셋과 `LICENSE.txt` 이름은 받고(대소문자 무시, 정규 표기로), 그 밖의 문서 이름(.md·다른 문서)은 거부한다.
    #[test]
    fn accepts_the_document_and_license_names_only() {
        for (given, canon) in [
            ("DISCLAIMER.txt", "DISCLAIMER.txt"),
            ("privacy.TXT", "PRIVACY.txt"),
            ("Terms.txt", "TERMS.txt"),
            ("LICENSE.txt", "LICENSE.txt"),
            ("license.TXT", "LICENSE.txt"),
        ] {
            let m = parse(with_name(&format!("\"{given}\"")).as_bytes()).unwrap();
            assert_eq!(m.files[0].name, canon);
        }
        for bad in [
            "DISCLAIMER.md",
            "QUESTIONS.txt",
            "F006-MATCH.md",
            "docs\\\\TERMS.txt",
            "TERMS.txt:ads",
            "README.txt",
            "LICENSE",
            "LICENSE.md",
            "LICENSE.txt:ads",
            "..\\\\LICENSE.txt",
            "LICENSE.txt ",
            "THIRD_PARTY_NOTICES.txt",
        ] {
            assert_eq!(parse(with_name(&format!("\"{bad}\"")).as_bytes()), Err(ManifestError::BadName), "{bad}");
        }
        assert_eq!(canonical_old(".privacy.txt.pcdeck-old").as_deref(), Some(".PRIVACY.txt.pcdeck-old"));
        assert_eq!(canonical_old(".license.txt.pcdeck-old").as_deref(), Some(".LICENSE.txt.pcdeck-old"));
        assert_eq!(canonical_old(".LICENSE.pcdeck-old"), None);
        // 옛 설치(문서 없는 셋 + 목록)의 목록도 읽힌다
        assert!(parse(to_json(&sample()).as_bytes()).is_ok());
    }

    /// R-044: 옛 목록(파일 일곱 — `LICENSE.txt` 없음)을 새 설치기가 그대로 읽고, 다시 쓰면 같은 모양으로 돌아간다. 새 목록(여덟)도 왕복한다.
    #[test]
    fn old_seven_file_list_is_still_read() {
        let seven = &FILE_NAMES[..7];
        assert!(!seven.contains(&"LICENSE.txt"));
        let mk = |names: &[&'static str]| Manifest {
            version: Version(0, 1, 0),
            files: names.iter().map(|n| Entry { name: *n, sha256: H.to_owned(), size: 3 }).collect(),
            pending_old: vec![],
        };
        for names in [seven, &FILE_NAMES[..]] {
            let m = mk(names);
            let text = to_json(&m);
            assert_eq!(parse(text.as_bytes()), Ok(m.clone()), "{} 개짜리 목록", names.len());
            assert!(text.len() < MAX_BYTES / 4, "목록 크기 여유 {}", text.len());
        }
        assert_eq!(FILE_NAMES.len(), 8);
    }

    #[test]
    fn rejects_bad_shapes() {
        let ok = to_json(&sample());
        assert!(parse(ok.as_bytes()).is_ok());
        let cases: Vec<(String, ManifestError)> = vec![
            (ok.replace("\"format\":1", "\"format\":2"), ManifestError::BadFormat),
            (ok.replace("\"format\":1", "\"format\":\"1\""), ManifestError::BadFormat),
            (ok.replace("\"0.1.0\"", "\"0.1\""), ManifestError::BadVersion),
            (ok.replace("\"size\":10", "\"size\":1e1"), ManifestError::BadSize),
            (ok.replace("\"size\":10", "\"size\":-1"), ManifestError::BadSize),
            (ok.replace("\"size\":10", "\"size\":10.0"), ManifestError::BadSize),
            (ok.replace("\"size\":10", "\"size\":9007199254740992"), ManifestError::BadSize),
            (ok.replacen(H, &H.to_uppercase(), 1), ManifestError::BadHash),
            (ok.replacen(H, &H[..63], 1), ManifestError::BadHash),
            (ok.replace("\"pending_old\"", "\"extra\":1,\"pending_old\""), ManifestError::UnknownKey),
            (ok.replace("\"format\":1,", "\"format\":1,\"format\":1,"), ManifestError::DuplicateKey),
            (ok.replace(",\"pending_old\":[\".pcdeck-hook.exe.pcdeck-old\"]", ""), ManifestError::MissingKey),
            (ok.replace(".pcdeck-hook.exe.pcdeck-old", "..\\\\x.pcdeck-old"), ManifestError::BadPendingOld),
            (ok.replace(".pcdeck-hook.exe.pcdeck-old", "pcdeck.exe"), ManifestError::BadPendingOld),
            (ok.replace("pcdeck-hook.exe\",\"sha", "pcdeck.exe\",\"sha"), ManifestError::DuplicateName),
            (format!("{ok}x"), ManifestError::Syntax),
            (format!("\u{feff}{ok}"), ManifestError::NotUtf8),
            (ok.replace("\"name\":\"pcdeck.exe\"", "\"name\":\"pcdeck.exe\",\"x\":0"), ManifestError::UnknownKey),
        ];
        for (text, want) in cases {
            assert_eq!(parse(text.as_bytes()), Err(want), "{text}");
        }
        assert_eq!(parse(&[b' '; MAX_BYTES + 1]), Err(ManifestError::TooLarge));
        assert_eq!(parse(&[0xff, 0xfe]), Err(ManifestError::NotUtf8));
        let deep = format!("{}{}", "[".repeat(20), "]".repeat(20));
        assert_eq!(parse(deep.as_bytes()), Err(ManifestError::TooDeep));
    }

    #[test]
    fn escapes_are_decoded_before_name_check() {
        // `\u002e\u002e\u005cx` = `..\x` → 거부, `pcdeck\u002eexe` = `pcdeck.exe` → 허용(정규 표기로)
        assert_eq!(parse(with_name(r#""\u002e\u002e\u005cx""#).as_bytes()), Err(ManifestError::BadName));
        assert_eq!(parse(with_name(r#""pcdeck\u002eexe""#).as_bytes()).unwrap().files[0].name, "pcdeck.exe");
    }

    #[test]
    fn old_and_new_names() {
        assert_eq!(old_name("pcdeck.exe"), ".pcdeck.exe.pcdeck-old");
        assert_eq!(new_name("pcdeck.exe"), ".pcdeck.exe.pcdeck-new");
        assert_eq!(canonical_old(".PCDECK.EXE.PCDECK-OLD").as_deref(), Some(".pcdeck.exe.pcdeck-old"));
        assert_eq!(canonical_old(".x.exe.pcdeck-old"), None);
    }
}
