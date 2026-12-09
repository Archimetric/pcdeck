//! 업데이트 목록 `update.json` (SPEC-R6 §4.2 `[M-1]`) — **원문 바이트에 서명**, 서명이 맞은 뒤에만 payload 를 해석한다.
//!
//! ```text
//! update.json = {"format":1,"payload":"<표준 base64 — UTF-8 JSON 원문>","signature":"<표준 base64 — 64바이트>"}
//! 서명 대상  = "pcdeck-update-v1\n" ‖ payload 원문 바이트 → SHA-256 → ECDSA P-256 (현재·다음 키 중 하나)
//! payload    = {"version","released_at","notes_ko","url","sha256","size","min_os_build"} (+ 모르는 필드는 무시)
//! ```
//!
//! 순서(§4.3): 크기(64 KiB) → 바깥 JSON(중첩 16) → base64(표준·패딩·정규) → 서명 길이 64(DER 거부) → 서명 → payload JSON(중복 키 거부·
//! 중첩 16) → 필드 모양. 어느 단계든 실패 = `SIGNATURE_INVALID`(상세 [`Reject::detail`] 은 진단 줄에만 — 사용자 문구에 넣지 않는다).
//! JSON 파서 = 저장소의 직접 만든 파서(`crate::json`, 중복 키 거부). 숫자 필드는 그 파서가 정수/실수만 구분하므로 **원문 글자**로 다시
//! 본다([`top_level_raw`]) — `-0`·`1e3`·`1.0`·`+1`·`00` 이 정수 모양으로 새지 않게.
//!
//! **어떤 필드도 앱 동작(설정·연결·정리·재시작)으로 해석하지 않는다**(F-00.15·AC-63) — [`Offer`] 에는 위 7개 필드만 있고, 모르는
//! 필드(`"command"` 등)는 읽지 않고 버린다.

use super::b64;
use super::keys::{Keyring, SIGNATURE_LEN};
use super::source::Source;
use super::version::Version;
use crate::json::{self, ParseOptions, Value};

/// 목록 크기 상한(§4.1 "목록 64 KiB").
pub const MAX_LIST_BYTES: usize = 64 * 1024;
/// JSON 중첩 상한(§4.1).
pub const MAX_DEPTH: usize = 16;
/// 서명 문맥 접두(§4.2 2).
pub const SIGN_CONTEXT: &[u8] = b"pcdeck-update-v1\n";
/// `notes_ko` 표시 상한(글자 수, §4.2 4).
pub const NOTES_MAX_CHARS: usize = 500;
/// 정수 필드(`size`·`min_os_build`) 최대 자릿수(`^(0|[1-9][0-9]{0,15})$`).
const INT_MAX_DIGITS: usize = 16;

/// 서명·모양을 통과한 목록 — 앱이 쓰는 값은 이것뿐이다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub version: Version,
    /// `YYYY-MM-DDTHH:MM:SSZ`
    pub released_at: String,
    /// 화면 표시용으로 거른 글(C0·DEL·C1·Cf 제거, 500자) — 화면은 `textContent` 로만(§4.2 4 `[R-6]`).
    pub notes_ko: String,
    /// 설치 파일 주소(`https://github.com/<OWNER>/<REPO>/releases/download/…`) — 모양 검사 통과 값.
    pub url: String,
    pub sha256: [u8; 32],
    pub size: u64,
    pub min_os_build: u64,
}

impl Offer {
    /// 설치 파일 요청 경로(호스트 `github.com` 뒤) — `url` 에서 `https://github.com` 을 뗀 것.
    pub fn download_path(&self) -> &str {
        self.url.strip_prefix("https://github.com").unwrap_or("/")
    }
}

/// 거부(사유 코드는 늘 `SIGNATURE_INVALID`). `detail` = 진단용 짧은 식별자.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reject {
    pub detail: &'static str,
    /// 서명은 맞았는가(맞았으면 `offered_version` 을 남길 수 있다 — 모양 위반 때는 버전 모양도 틀렸을 수 있어 `None`).
    pub signed: bool,
}

fn reject(detail: &'static str, signed: bool) -> Reject {
    Reject { detail, signed }
}

fn opts() -> ParseOptions {
    ParseOptions { max_depth: MAX_DEPTH, max_bytes: MAX_LIST_BYTES, allow_bom: false }
}

/// 서명 대상 바이트열 = 문맥 ‖ payload 원문.
pub fn signed_message(payload: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(SIGN_CONTEXT.len() + payload.len());
    m.extend_from_slice(SIGN_CONTEXT);
    m.extend_from_slice(payload);
    m
}

/// 바깥 JSON → (payload 원문, 서명 64바이트). 서명 검증 전 단계.
pub fn unwrap_outer(body: &[u8]) -> Result<(Vec<u8>, [u8; SIGNATURE_LEN]), Reject> {
    if body.len() > MAX_LIST_BYTES {
        return Err(reject("too_large", false));
    }
    let outer = json::parse_bytes(body, &opts()).map_err(|_| reject("outer_json", false))?;
    let obj = outer.as_object().ok_or(reject("outer_not_object", false))?;
    let format_ok = obj.get("format").and_then(Value::as_number).is_some_and(|n| n.is_integer() && n.as_i64() == Some(1));
    if !format_ok {
        return Err(reject("format", false));
    }
    let payload_text = obj.get("payload").and_then(Value::as_str).ok_or(reject("payload_missing", false))?;
    let sig_text = obj.get("signature").and_then(Value::as_str).ok_or(reject("signature_missing", false))?;
    let payload = b64::decode(payload_text).ok_or(reject("payload_base64", false))?;
    let sig = b64::decode(sig_text).ok_or(reject("signature_base64", false))?;
    let sig: [u8; SIGNATURE_LEN] = sig.try_into().map_err(|_| reject("signature_length", false))?;
    Ok((payload, sig))
}

/// 전체 검증: 바깥 → 서명(키링) → payload 해석·모양. `source` = 이 빌드(또는 시험 주입)의 배포처 — `url` 접두 검사.
pub fn verify(body: &[u8], keys: &Keyring, source: &Source) -> Result<Offer, Reject> {
    let (payload, sig) = unwrap_outer(body)?;
    if !keys.verify(&signed_message(&payload), &sig) {
        return Err(reject("signature", false));
    }
    parse_payload(&payload, source)
}

/// 서명이 맞은 payload 의 해석·모양 검사(§4.2 3). 서명 검증 **뒤에만** 부른다.
pub fn parse_payload(payload: &[u8], source: &Source) -> Result<Offer, Reject> {
    let bad = |d: &'static str| reject(d, true);
    let value = json::parse_bytes(payload, &opts()).map_err(|_| bad("payload_json"))?;
    let obj = value.as_object().ok_or(bad("payload_not_object"))?;
    let text = std::str::from_utf8(payload).map_err(|_| bad("payload_utf8"))?;
    let raw = top_level_raw(text).ok_or(bad("payload_raw"))?;
    let s = |k: &'static str| obj.get(k).and_then(Value::as_str).ok_or(bad(k));
    let version = Version::parse(s("version")?).ok_or(bad("version"))?;
    let released_at = s("released_at")?;
    if !released_at_ok(released_at) {
        return Err(bad("released_at"));
    }
    let notes_ko = clean_notes(s("notes_ko")?);
    let url = s("url")?;
    if !url_ok(url, source) {
        return Err(bad("url"));
    }
    let sha256 = sha256_hex(s("sha256")?).ok_or(bad("sha256"))?;
    let int = |k: &'static str| -> Result<u64, Reject> {
        let r = raw.iter().find(|(key, _)| key == k).map(|(_, r)| *r).ok_or(bad(k))?;
        int_text(r).ok_or(bad(k))
    };
    let size = int("size")?;
    let min_os_build = int("min_os_build")?;
    Ok(Offer { version, released_at: released_at.to_owned(), notes_ko, url: url.to_owned(), sha256, size, min_os_build })
}

/// `^(0|[1-9][0-9]{0,15})$` — 지수·소수·부호 거부.
fn int_text(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    let ok = match b {
        [b'0'] => true,
        [first, rest @ ..] => (b'1'..=b'9').contains(first) && rest.len() < INT_MAX_DIGITS && rest.iter().all(u8::is_ascii_digit),
        [] => false,
    };
    if ok { s.parse().ok() } else { None }
}

/// `^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$`(ASCII 숫자).
fn released_at_ok(s: &str) -> bool {
    const SHAPE: &[u8; 20] = b"dddd-dd-ddTdd:dd:ddZ";
    let b = s.as_bytes();
    b.len() == SHAPE.len() && b.iter().zip(SHAPE).all(|(c, p)| if *p == b'd' { c.is_ascii_digit() } else { c == p })
}

/// `^[0-9a-f]{64}$` → 32바이트.
fn sha256_hex(s: &str) -> Option<[u8; 32]> {
    let b = s.as_bytes();
    if b.len() != 64 || !b.iter().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c)) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, pair) in b.chunks_exact(2).enumerate() {
        let hi = (pair.first()?.to_ascii_lowercase() as char).to_digit(16)?;
        let lo = (pair.get(1)?.to_ascii_lowercase() as char).to_digit(16)?;
        *out.get_mut(i)? = (hi * 16 + lo) as u8;
    }
    Some(out)
}

/// `url`: ASCII 0x21–0x7E 만 · `%`·`\`·`?`·`#`·`..` 없음 · 배포처의 `releases/download/` 로 시작(§4.2 3).
fn url_ok(url: &str, source: &Source) -> bool {
    let prefix = source.download_prefix();
    url.len() > prefix.len()
        && url.len() <= 2048
        && url.bytes().all(|b| (0x21..=0x7E).contains(&b) && !matches!(b, b'%' | b'\\' | b'?' | b'#'))
        && !url.contains("..")
        && url.starts_with(&prefix)
}

/// 표시용 글 거르기(§4.2 4, v3): **LF(U+000A)만 남기고** 그 밖의 제어 문자(C0·DEL·C1)와 Cf 범주(양방향 재정의·제로폭 등)를 지운 뒤
/// 500자에서 자른다. 여러 줄 변경 내용이 줄바꿈으로 보이게 하려는 것 — 화면은 `textContent` + `white-space: pre-line` 으로만 넣는다
/// (CR·탭은 지운다).
pub fn clean_notes(s: &str) -> String {
    s.chars().filter(|&c| c == '\n' || (!c.is_control() && !is_format_char(c))).take(NOTES_MAX_CHARS).collect()
}

/// 유니코드 일반 범주 Cf(Format) — Unicode 15.1 `DerivedGeneralCategory.txt` 의 Cf 목록 전부(표준 라이브러리에 범주 표가 없어 상수로 둔다).
pub fn is_format_char(c: char) -> bool {
    matches!(c as u32,
        0x00AD | 0x0600..=0x0605 | 0x061C | 0x06DD | 0x070F | 0x0890..=0x0891 | 0x08E2 | 0x180E | 0x200B..=0x200F | 0x202A..=0x202E
        | 0x2060..=0x2064 | 0x2066..=0x206F | 0xFEFF | 0xFFF9..=0xFFFB | 0x110BD | 0x110CD | 0x13430..=0x1343F | 0x1BCA0..=0x1BCA3
        | 0x1D173..=0x1D17A | 0xE0001 | 0xE0020..=0xE007F)
}

/// 최상위 객체의 (키, 값 원문) 목록. 입력은 이미 파서를 통과한 JSON 이라는 전제(모양이 어긋나면 `None`). 키는 파서로 해독한 값
/// (`"\u0073ize"` = `size`).
pub fn top_level_raw(text: &str) -> Option<Vec<(String, &str)>> {
    let b = text.as_bytes();
    let mut i = skip_ws(b, 0);
    if b.get(i) != Some(&b'{') {
        return None;
    }
    i = skip_ws(b, i + 1);
    let mut out = Vec::new();
    if b.get(i) == Some(&b'}') {
        return Some(out);
    }
    loop {
        let key_end = skip_string(b, i)?;
        let key = json::parse(text.get(i..key_end)?).ok()?.as_str()?.to_owned();
        i = skip_ws(b, key_end);
        if b.get(i) != Some(&b':') {
            return None;
        }
        let start = skip_ws(b, i + 1);
        let end = skip_value(b, start)?;
        out.push((key, text.get(start..end)?));
        i = skip_ws(b, end);
        match b.get(i) {
            Some(b',') => i = skip_ws(b, i + 1),
            Some(b'}') => return Some(out),
            _ => return None,
        }
    }
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while matches!(b.get(i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
        i += 1;
    }
    i
}

/// `b[i] == '"'` 인 문자열의 끝(닫는 따옴표 다음) 위치.
fn skip_string(b: &[u8], i: usize) -> Option<usize> {
    if b.get(i) != Some(&b'"') {
        return None;
    }
    let mut j = i + 1;
    loop {
        match b.get(j)? {
            b'\\' => j += 2,
            b'"' => return Some(j + 1),
            _ => j += 1,
        }
    }
}

/// 값 하나의 끝 위치(문자열·객체·배열·숫자·낱말).
fn skip_value(b: &[u8], i: usize) -> Option<usize> {
    match b.get(i)? {
        b'"' => skip_string(b, i),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut j = i;
            loop {
                match b.get(j)? {
                    b'"' => {
                        j = skip_string(b, j)?;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth = depth.checked_sub(1)?;
                        if depth == 0 {
                            return Some(j + 1);
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
        }
        _ => {
            let mut j = i;
            while let Some(c) = b.get(j) {
                if matches!(c, b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r') {
                    break;
                }
                j += 1;
            }
            (j > i).then_some(j)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_text_shape() {
        for (t, v) in [("0", 0u64), ("1", 1), ("9999999999999999", 9_999_999_999_999_999)] {
            assert_eq!(int_text(t), Some(v), "{t}");
        }
        for bad in ["", "-0", "-1", "+1", "00", "01", "1e3", "1.0", "1E3", "10000000000000000", " 1", "0x1"] {
            assert_eq!(int_text(bad), None, "{bad}");
        }
    }

    #[test]
    fn raw_scanner_finds_top_level_values() {
        let t = r#" { "a" : [1,{"x":"}"}], "\u0073ize":12 ,"n":-0,"s":"q\"}","o":{"size":1e3}} "#;
        let raw = top_level_raw(t).unwrap();
        let get = |k: &str| raw.iter().find(|(key, _)| key == k).map(|(_, r)| *r);
        assert_eq!(get("size"), Some("12"));
        assert_eq!(get("n"), Some("-0"));
        assert_eq!(get("s"), Some(r#""q\"}""#));
        assert_eq!(get("o"), Some(r#"{"size":1e3}"#));
        assert_eq!(get("a"), Some(r#"[1,{"x":"}"}]"#));
    }

    #[test]
    fn notes_cleaning() {
        let s = "첫 줄\n둘째\r\t줄\u{0}\u{7F}\u{85}\u{202E}뒤집기\u{200B}폭\u{FEFF}\u{E0041}끝";
        // LF 는 남고(v3) CR·탭·NUL·DEL·C1·Cf 는 지워진다
        assert_eq!(clean_notes(s), "첫 줄\n둘째줄뒤집기폭끝");
        assert_eq!(clean_notes("a\n\nb\r\nc"), "a\n\nb\nc");
        // 500자 상한은 LF 도 한 글자로 센다
        let many: String = std::iter::repeat_n('\n', 600).collect();
        assert_eq!(clean_notes(&many).chars().count(), NOTES_MAX_CHARS);
        let long: String = std::iter::repeat_n('가', 600).collect();
        assert_eq!(clean_notes(&long).chars().count(), NOTES_MAX_CHARS);
        assert_eq!(clean_notes("C:\\경로\\파일"), "C:\\경로\\파일");
    }

    #[test]
    fn released_at_and_hash_shape() {
        assert!(released_at_ok("2026-11-20T09:30:00Z"));
        for bad in ["2026-11-20T09:30:00", "2026-11-20 09:30:00Z", "2026-11-20T09:30:00z", "２026-11-20T09:30:00Z", "2026-1-20T09:30:00Z"] {
            assert!(!released_at_ok(bad), "{bad}");
        }
        assert!(sha256_hex(&"ab".repeat(32)).is_some());
        assert!(sha256_hex(&"AB".repeat(32)).is_none());
        assert!(sha256_hex(&"ab".repeat(31)).is_none());
        assert!(sha256_hex(&"gg".repeat(32)).is_none());
    }

    #[test]
    fn url_shape() {
        let src = Source::new("o", "r").unwrap();
        let ok = "https://github.com/o/r/releases/download/v1.2.3/pcdeck-setup-1.2.3.exe";
        assert!(url_ok(ok, &src));
        for bad in [
            "https://github.com/o/r/releases/download/",
            "https://github.com/o/r/releases/download/v1/a?b",
            "https://github.com/o/r/releases/download/v1/a#b",
            "https://github.com/o/r/releases/download/v1/%2e",
            "https://github.com/o/r/releases/download/../x",
            "https://github.com/o/r/releases/download/v1\\a",
            "https://github.com/o/r/releases/download/v1/a b",
            "https://github.com/o/r/releases/download/v1/가",
            "https://github.com/x/r/releases/download/v1/a",
            "http://github.com/o/r/releases/download/v1/a",
            "https://evil.com/o/r/releases/download/v1/a",
        ] {
            assert!(!url_ok(bad, &src), "{bad}");
        }
    }
}
