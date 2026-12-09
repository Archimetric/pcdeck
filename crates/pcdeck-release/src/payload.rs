//! payload 원문과 바깥 `update.json` (SPEC-R6 §4.2 `[M-1]`).
//!
//! payload = `{"version","released_at","notes_ko","url","sha256","size","min_os_build"}` — 이 순서, 공백 없음, 문자열은 저장소 JSON
//! 직렬화기(`pcdeck_core::json::to_string` — `"`·`\`·제어 문자만 이스케이프, 한글은 UTF-8 그대로), 정수는 원문 숫자. S4 시험 벡터 3개가
//! 같은 규칙으로 만들어졌다(시험 `vectors_reproduced` 가 바이트 단위로 같음을 확인).
//! 바깥 = `{"format":1,"payload":"<표준 base64>","signature":"<표준 base64 64바이트>"}`(끝 줄바꿈 없음).

use crate::Fail;
use pcdeck_core::json::{self, Value};
use pcdeck_core::update::b64;
use pcdeck_core::update::keys::SIGNATURE_LEN;
use pcdeck_core::update::manifest::{self, NOTES_MAX_CHARS};
use pcdeck_core::update::source::Source;
use pcdeck_core::update::version::Version;

/// 설치 파일 상한(앱의 받기 상한과 같음 — SPEC §4.1 "설치 파일 64 MiB").
pub const MAX_INSTALLER_BYTES: u64 = 64 * 1024 * 1024;
/// `notes` 파일 읽기 상한(500자 × UTF-8 최대 4바이트 + 여유).
pub const MAX_NOTES_FILE: u64 = 4 * 1024;
/// 릴리스 자산 이름(고정 — `tools/publish_release.py` 와 같음).
pub const SETUP_ASSET: &str = "pcdeck-setup.exe";

/// payload 필드(모양 검사를 마친 값).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fields {
    pub version: String,
    pub released_at: String,
    pub notes_ko: String,
    pub url: String,
    pub sha256_hex: String,
    pub size: u64,
    pub min_os_build: u64,
}

impl Fields {
    /// payload 원문(서명 대상의 뒤쪽).
    pub fn text(&self) -> String {
        let s = |v: &str| json::to_string(&Value::String(v.to_owned()));
        format!(
            "{{\"version\":{},\"released_at\":{},\"notes_ko\":{},\"url\":{},\"sha256\":{},\"size\":{},\"min_os_build\":{}}}",
            s(&self.version),
            s(&self.released_at),
            s(&self.notes_ko),
            s(&self.url),
            s(&self.sha256_hex),
            self.size,
            self.min_os_build
        )
    }
}

/// 바깥 `update.json` 바이트.
pub fn outer(payload: &[u8], signature: &[u8; SIGNATURE_LEN]) -> Vec<u8> {
    format!("{{\"format\":1,\"payload\":\"{}\",\"signature\":\"{}\"}}", b64::encode(payload), b64::encode(signature)).into_bytes()
}

/// `version` 모양(`x.y.z`, 각 0~9999, 앞자리 0 없음 — SPEC §4.2-3 정규식).
pub fn check_version(v: &str) -> Result<Version, Fail> {
    Version::parse(v).ok_or_else(|| Fail::usage(format!("버전 모양이 틀렸습니다(x.y.z, 각 0~9999, 앞자리 0 없음): {v}")))
}

/// `min_os_build` — 정수 `^(0|[1-9][0-9]{0,15})$`.
pub fn check_int(name: &str, v: &str) -> Result<u64, Fail> {
    let b = v.as_bytes();
    let ok = match b {
        [b'0'] => true,
        [first, rest @ ..] => (b'1'..=b'9').contains(first) && rest.len() < 16 && rest.iter().all(u8::is_ascii_digit),
        [] => false,
    };
    ok.then(|| v.parse().ok()).flatten().ok_or_else(|| Fail::usage(format!("{name} 는 0 또는 0 으로 시작하지 않는 정수(16자리 이하)여야 합니다: {v}")))
}

/// 설치 파일 URL → 배포처. `https://github.com/<OWNER>/<REPO>/releases/download/v<version>/<자산>` 꼴만(태그 = `v` + 버전).
pub fn source_of_url(url: &str, version: &str) -> Result<Source, Fail> {
    let bad = |why: &str| Fail::usage(format!("설치 파일 URL 모양이 틀렸습니다({why}) — https://github.com/<OWNER>/<REPO>/releases/download/v<버전>/{SETUP_ASSET}"));
    let rest = url.strip_prefix("https://github.com/").ok_or_else(|| bad("https://github.com/ 로 시작"))?;
    let parts: Vec<&str> = rest.split('/').collect();
    let [owner, repo, "releases", "download", tag, asset] = parts.as_slice() else {
        return Err(bad("경로 조각"));
    };
    if *tag != format!("v{version}") {
        return Err(bad("태그가 v<버전> 과 다름"));
    }
    if asset.is_empty() {
        return Err(bad("자산 이름 없음"));
    }
    Source::new(owner, repo).ok_or_else(|| bad("OWNER/REPO 글자"))
}

/// `notes` 파일 바이트 → `notes_ko`. UTF-8(BOM 은 뗌)·CRLF/CR → LF·앞뒤 공백 줄 정리. 앱이 표시 때 지울 글자(LF 밖의 제어 문자·
/// 서식 문자 Cf — 양방향 재정의·제로폭 등)가 있으면 **거부**(조용히 다르게 보이지 않게), 500자 넘으면 거부(앱이 자른다), 비면 거부.
pub fn notes_from_bytes(bytes: &[u8]) -> Result<String, Fail> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).map_err(|_| Fail::usage("변경 내용 파일이 UTF-8 이 아닙니다"))?;
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim().to_owned();
    if text.is_empty() {
        return Err(Fail::usage("변경 내용 파일이 비어 있습니다"));
    }
    let shown = manifest::clean_notes(&text);
    if shown != text {
        let bad: Vec<String> = text
            .chars()
            .filter(|&c| c != '\n' && (c.is_control() || manifest::is_format_char(c)))
            .map(|c| format!("U+{:04X}", c as u32))
            .take(5)
            .collect();
        if bad.is_empty() {
            return Err(Fail::usage(format!("변경 내용이 {NOTES_MAX_CHARS}자를 넘습니다({}자)", text.chars().count())));
        }
        return Err(Fail::usage(format!(
            "변경 내용에 앱이 지울 글자가 있습니다({}) — 탭·제어 문자·보이지 않는 서식 문자를 빼 주세요",
            bad.join(", ")
        )));
    }
    if text.chars().count() > NOTES_MAX_CHARS {
        return Err(Fail::usage(format!("변경 내용이 {NOTES_MAX_CHARS}자를 넘습니다({}자)", text.chars().count())));
    }
    Ok(text)
}

/// 지금 UTC → `YYYY-MM-DDTHH:MM:SSZ`.
pub fn released_at_now() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    utc_text(secs)
}

/// 유닉스 초 → `YYYY-MM-DDTHH:MM:SSZ`(그레고리력, days-from-civil 역산 — H. Hinnant `civil_from_days`).
pub fn utc_text(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_known_values() {
        assert_eq!(utc_text(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_text(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(utc_text(1_795_165_200), "2026-11-20T09:00:00Z");
        assert_eq!(utc_text(4_102_444_799), "2099-12-31T23:59:59Z");
        assert_eq!(released_at_now().len(), 20);
    }

    #[test]
    fn notes_rules() {
        assert_eq!(notes_from_bytes("\u{FEFF}첫 줄\r\n둘째 줄\r\n\r\n".as_bytes()).unwrap(), "첫 줄\n둘째 줄");
        assert_eq!(notes_from_bytes("역슬래시 \\ 따옴표 \"".as_bytes()).unwrap(), "역슬래시 \\ 따옴표 \"");
        assert!(notes_from_bytes(b"\xff").is_err());
        assert!(notes_from_bytes(b"  \r\n ").is_err());
        assert!(notes_from_bytes("탭\t".as_bytes()).is_ok(), "끝 공백은 정리된다");
        assert!(notes_from_bytes("가운데\t탭".as_bytes()).is_err());
        assert!(notes_from_bytes("뒤집기\u{202E}".as_bytes()).is_err());
        assert!(notes_from_bytes("제로\u{200B}폭".as_bytes()).is_err());
        assert!(notes_from_bytes("가".repeat(500).as_bytes()).is_ok());
        assert!(notes_from_bytes("가".repeat(501).as_bytes()).is_err());
    }

    #[test]
    fn url_and_ints() {
        let s = source_of_url("https://github.com/org-x/pcdeck/releases/download/v1.2.3/pcdeck-setup.exe", "1.2.3").unwrap();
        assert_eq!(s.download_prefix(), "https://github.com/org-x/pcdeck/releases/download/");
        for bad in [
            "http://github.com/o/r/releases/download/v1.2.3/a.exe",
            "https://github.com/o/r/releases/download/v1.2.4/a.exe",
            "https://github.com/o/r/releases/download/1.2.3/a.exe",
            "https://github.com/o/r/releases/latest/download/a.exe",
            "https://github.com/o/r/releases/download/v1.2.3/",
            "https://github.com/o/r/releases/download/v1.2.3/a/b.exe",
            "https://github.com/../r/releases/download/v1.2.3/a.exe",
        ] {
            assert!(source_of_url(bad, "1.2.3").is_err(), "{bad}");
        }
        assert_eq!(check_int("n", "0").unwrap(), 0);
        assert_eq!(check_int("n", "19045").unwrap(), 19045);
        for bad in ["", "-1", "01", "1e3", "1.0", "+1", "12345678901234567"] {
            assert!(check_int("n", bad).is_err(), "{bad}");
        }
        assert!(check_version("1.2.3").is_ok());
        assert!(check_version("1.02.3").is_err());
    }
}
