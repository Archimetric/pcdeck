//! 다른 프로그램이 준 글자(곡 제목·아티스트·출처 앱 식별자) — 화면용 정규화와 출처 이름.
//!
//! ## 정규화 [`normalize`]
//! 상대 기기가 준 글자 규칙(`peers::text`, PAIRING-SPEC §21)과 같은 단계를 같은 순서로 밟는다:
//! ① 제어 문자(C0·DEL·C1)·방향 제어(U+061C·U+200E·U+200F·U+202A–202E·U+2066–2069)·제로폭·태그 문자 제거 —
//! [`crate::peers::text::is_stripped`] 그대로 ② NFC(`NormalizeString` — 실패하면 이 단계만 건너뜀) ③ 앞뒤 공백 정리
//! ④ **120 글자(char) 상한**(SPEC-R7 §2.2) — 글자 경계에서 자르고 끝 공백을 다시 정리. 상대 글자 규칙과 다른 점: 상한이 64바이트가
//! 아니라 120 글자(한글 곡 제목이 40자에서 잘리지 않게)이고, 비면 "이름 없음" 대신 빈 문자열(화면이 "제목 없음" 처리를 정한다).
//! NFC 호출은 `peers::text` 의 비공개 함수와 같은 방식으로 여기 따로 둔다(그 파일은 이번 범위 밖 — 공개하면 중복을 없앨 수 있다).
//!
//! ## 메모리 전용
//! 정규화한 글자는 [`MediaText`] 로만 들고 다닌다. `Debug` 에는 글자 수만 나온다 — 곡 제목·아티스트가 로그·`event_log`·DB·오류
//! 문구에 들어갈 길을 타입으로 줄인다(F-10.3 ⑤, AC-64). 원문은 [`MediaText::as_str`] 로 화면이 그릴 때만 꺼낸다.
//!
//! ## 출처 이름 [`source_label`] (F-10.3 ② "세션 출처 이름(예: "Chrome")")
//! `SourceAppUserModelId`(AUMID) → 사람이 읽는 이름. 대응표(대소문자 무시, 아래 순서로 처음 맞는 것):
//!
//! | AUMID 모양 | 이름 | 근거 |
//! |---|---|---|
//! | `…_crx_cinhimbnkkaeohfgghhklpknlkffjgod…` | YouTube Music | 크롬 계열 설치형 웹앱의 YouTube Music 앱 식별자 — **미대조(U-37)** |
//! | `chrome…` | Chrome | R0 S-10 실측: Chrome 탭 세션의 AUMID = `Chrome` |
//! | `msedge…` | Microsoft Edge | 미대조(U-37) |
//! | `308046B0AF4A39CB`·`firefox…` | Firefox | 미대조 |
//! | `brave…`·`opera…`·`whale…`·`vivaldi…` | Brave·Opera·Whale·Vivaldi | 미대조 |
//! | `spotify…` | Spotify | 미대조 |
//! | `microsoft.zunemusic_…` | Media Player | Windows 기본 미디어 플레이어 패키지 — 미대조 |
//! | 그 밖 | 읽을 수 있는 꼬리 | 아래 |
//!
//! "읽을 수 있는 꼬리": `!` 뒤(패키지 앱 `가족이름!앱ID`) → 마지막 `\`·`/` 뒤(실행 파일 경로가 오는 경우 — **사용자 경로가 화면·기록에
//! 실리지 않게 경로 부분은 버린다**) → 끝의 `.exe` 제거 → 마지막 `.` 뒤(`Company.App` → `App`) → `_` 앞(`Name_hash` → `Name`) →
//! 정규화, 32 글자 상한. 결과가 비었거나 12자 이상 16진수뿐(해시 모양)이면 [`UNKNOWN_SOURCE`].

use std::fmt;
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, GetLastError};
use windows::Win32::Globalization::{NormalizationC, NormalizeString};

/// 곡 제목·아티스트 글자 상한(글자 수, SPEC-R7 §2.2).
pub const MAX_CHARS: usize = 120;
/// 출처 이름 글자 상한.
pub const LABEL_MAX_CHARS: usize = 32;
/// 출처 이름을 못 만들 때(03 F-10.3 `[R7 S2]`).
pub const UNKNOWN_SOURCE: &str = crate::i18n::table::native_common::MEDIA_UNKNOWN_SOURCE.ko;
const NFC_MAX_TRIES: usize = 10;

/// 정규화를 거친 다른 프로그램의 글자. [`normalize`] 로만 만들어진다. `Debug` 에 원문이 없다.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct MediaText(String);

impl MediaText {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn chars(&self) -> usize {
        self.0.chars().count()
    }
}

impl fmt::Debug for MediaText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "MediaText({} chars)", self.chars())
    }
}

/// 다른 프로그램이 준 글자 → 화면용(모듈 머리 ①~④).
pub fn normalize(s: &str) -> MediaText {
    MediaText(clean(s, MAX_CHARS))
}

fn clean(s: &str, max_chars: usize) -> String {
    let stripped: String = s.chars().filter(|c| !crate::peers::text::is_stripped(*c)).collect();
    let nfc = nfc(&stripped).unwrap_or(stripped);
    let trimmed = nfc.trim();
    let cut: String = trimmed.chars().take(max_chars).collect();
    cut.trim_end().to_owned()
}

/// NFC(`NormalizeString`, learn.microsoft.com `nf-winnls-normalizestring` — 대조는 `peers/text.rs` 머리 주석).
/// 빈 입력은 그대로. 실패하면 `None`(호출자가 이 단계를 건너뛴다).
fn nfc(s: &str) -> Option<String> {
    if s.is_empty() {
        return Some(String::new());
    }
    let src: Vec<u16> = s.encode_utf16().collect();
    if i32::try_from(src.len()).is_err() {
        return None;
    }
    // SAFETY: src 는 유효한 UTF-16 버퍼(길이 명시 — NUL 없음), 출력 없음(크기 추정 요청).
    let mut estimate = unsafe { NormalizeString(NormalizationC, &src, None) };
    for _ in 0..NFC_MAX_TRIES {
        if estimate <= 0 {
            return None;
        }
        let mut dst = vec![0u16; usize::try_from(estimate).ok()?];
        // SAFETY: src 는 위와 같고, dst 는 estimate 글자의 쓰기 버퍼(길이를 함수에 그대로 준다).
        let n = unsafe { NormalizeString(NormalizationC, &src, Some(&mut dst)) };
        if n > 0 {
            dst.truncate(usize::try_from(n).ok()?);
            return String::from_utf16(&dst).ok();
        }
        // SAFETY: 바로 앞 호출의 스레드 오류 값을 읽기만 한다.
        if unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
            return None;
        }
        estimate = n.checked_neg()?;
    }
    None
}

/// 알려진 AUMID 모양 → 이름(모듈 머리 표).
const KNOWN: &[(&str, &str)] = &[
    ("chrome", "Chrome"),
    ("msedge", "Microsoft Edge"),
    ("308046b0af4a39cb", "Firefox"),
    ("firefox", "Firefox"),
    ("brave", "Brave"),
    ("opera", "Opera"),
    ("whale", "Whale"),
    ("vivaldi", "Vivaldi"),
    ("spotify", "Spotify"),
    ("microsoft.zunemusic_", "Media Player"),
];

/// 크롬 계열 설치형 웹앱 YouTube Music 의 앱 식별자(미대조 U-37).
const YTM_PWA_ID: &str = "cinhimbnkkaeohfgghhklpknlkffjgod";

/// `SourceAppUserModelId` → 출처 이름(모듈 머리 표·꼬리 규칙). 언제나 비지 않은 글자를 돌려준다.
pub fn source_label(aumid: &str) -> String {
    let lower = aumid.trim().to_ascii_lowercase();
    if lower.contains(YTM_PWA_ID) {
        return "YouTube Music".to_owned();
    }
    // 경로가 오면 마지막 조각만 본다(앞부분 = 사용자 폴더일 수 있음)
    let last = lower.rsplit(['\\', '/']).next().unwrap_or("");
    for (prefix, name) in KNOWN {
        if last.starts_with(prefix) {
            return (*name).to_owned();
        }
    }
    readable_tail(aumid)
}

fn readable_tail(aumid: &str) -> String {
    let mut s = aumid.trim();
    if let Some((_, app)) = s.rsplit_once('!') {
        s = app;
    }
    if let Some(i) = s.rfind(['\\', '/']) {
        s = &s[i + 1..];
    }
    if s.len() >= 4 && s[s.len() - 4..].eq_ignore_ascii_case(".exe") {
        s = &s[..s.len() - 4];
    }
    if let Some((_, tail)) = s.rsplit_once('.')
        && !tail.is_empty()
    {
        s = tail;
    }
    if let Some((head, _)) = s.split_once('_')
        && !head.is_empty()
    {
        s = head;
    }
    let out = clean(s, LABEL_MAX_CHARS);
    let hashlike = out.len() >= 12 && out.chars().all(|c| c.is_ascii_hexdigit());
    if out.is_empty() || hashlike { UNKNOWN_SOURCE.to_owned() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(source_label("Chrome"), "Chrome");
        assert_eq!(source_label("MSEdge"), "Microsoft Edge");
        assert_eq!(source_label("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"), "Media Player");
        assert_eq!(source_label("Chrome._crx_cinhimbnkkaeohfgghhklpknlkffjgod"), "YouTube Music");
        assert_eq!(source_label("Spotify.exe"), "Spotify");
        assert_eq!(source_label("C:\\Users\\someone\\AppData\\Local\\Foo\\Player.exe"), "Player");
        assert_eq!(source_label("Contoso.MusicBox_abc123!App"), "App");
        assert_eq!(source_label("Contoso.MusicBox"), "MusicBox");
        assert_eq!(source_label("0123456789ABCDEF"), UNKNOWN_SOURCE);
        assert_eq!(source_label(""), UNKNOWN_SOURCE);
        assert_eq!(source_label("\u{202E}\u{0007}"), UNKNOWN_SOURCE);
    }

    #[test]
    fn normalize_rules() {
        assert_eq!(normalize("  a\u{0007}b\u{202E}c  ").as_str(), "abc");
        assert_eq!(normalize("e\u{0301}").as_str(), "\u{00E9}", "NFC");
        let long: String = "가".repeat(200);
        assert_eq!(normalize(&long).chars(), MAX_CHARS);
        assert!(normalize("\u{200B}").is_empty());
        assert_eq!(format!("{:?}", normalize("비밀 제목")), "MediaText(5 chars)");
    }
}
