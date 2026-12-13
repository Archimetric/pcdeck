//! 면책·개인정보·이용 조건 문서와 라이선스 원문 (R-028 Q9 · SPEC-R13 D-15 · R-044) — 설치기 안에 담긴 글자와, 설치 폴더에 풀 파일.
//!
//! 원본 = `docs/r13/legal/{DISCLAIMER,PRIVACY,TERMS}.{ko,en}.md` — **빌드 때 `include_str!` 로 그 파일을 그대로** 읽는다(사본을 두지
//! 않으므로 문안이 바뀌면 다시 빌드할 뿐이다). `F006-MATCH.md`·`QUESTIONS.md` 는 내부용이라 담지 않는다. 설치기는 두 언어 판을 다 담고,
//! **설치할 때의 언어**([`crate::lang::current`] — Windows 표시 언어) 판 세 문서만 설치 폴더에 푼다. 거기에 저장소 루트 `LICENSE`(GPL-3.0 원문)가
//! 넷째 파일 `LICENSE.txt` 로 따라간다([`license_bytes`] — 마크다운이 아니라 변환하지 않는다).
//!
//! 두 가지 쓰임:
//! - **설치 폴더 파일**: `DISCLAIMER.txt`·`PRIVACY.txt`·`TERMS.txt`·`LICENSE.txt`(이름은 언어와 무관 — 설치 목록 `manifest::FILE_NAMES` 가 고정된
//!   이름만 받는다). 확장자가 `.md` 가 아니라 `.txt` 인 이유: `.md` 는 Windows 에 기본 프로그램이 없는 PC 가 많아 열면 "어떤 앱으로 열까요?" 가 뜬다
//!   — `.txt` 는 메모장이 연다. 앞 셋의 내용은 원본 문장 그대로이되 **마크다운 표기는 뺀 일반 글**([`to_plain`] — 제목 기호·`**`·백틱·링크 주소 제거,
//!   목록은 `• `), 줄 끝은 CRLF, 맨 앞에 UTF-8 BOM(옛 메모장도 UTF-8 로 읽게). `LICENSE.txt` 는 머리에 소스 위치 안내(설치 언어 판) 한 줄과 빈 줄을
//!   두고 라이선스 원문을 **글자 그대로**(줄 끝만 CRLF) 잇는다. 설치기가 만들고 제거 때 설치 목록 대조(SHA-256)로 지우는 파일이다.
//!   보기 창은 앞 셋의 같은 일반 글만 보인다(라이선스 원문은 설치 전 보기 창에 넣지 않는다). 원본 `.md` 는 수정하지 않는다(변환은 담을 때 실행 중에 한다 — 새 크레이트·빌드 단계 없음).
//! - **설치 전 화면의 보기 창**(`docview.rs`): 설치 전에는 파일이 없으므로 같은 글자를 설치기 안의 읽기 전용 창으로 보여 준다(임시 폴더에
//!   풀어 외부 프로그램으로 여는 길은 택하지 않았다 — 지울 수 없는 임시 파일이 남고, 설치 전에 디스크에 쓰지 않는다는 약속과 어긋난다).

use crate::lang::Lang;

/// 설치 폴더에 푸는 마크다운 문서 셋의 파일 이름(설치 목록 `manifest::FILE_NAMES` 의 뒤에서 둘째까지의 셋과 같아야 한다 — 시험이 대조).
pub const NAMES: [&str; 3] = ["DISCLAIMER.txt", "PRIVACY.txt", "TERMS.txt"];

/// 설치 폴더에 푸는 라이선스 파일 이름(설치 목록 `manifest::FILE_NAMES` 의 맨 뒤).
pub const LICENSE_NAME: &str = "LICENSE.txt";

/// 저장소 루트 `LICENSE`(GPL-3.0 원문) — 빌드 때 그 파일을 그대로 읽는다. 글자를 바꾸지 않는다.
const LICENSE: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../LICENSE"));

const KO: [&str; 3] = [
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/r13/legal/DISCLAIMER.ko.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/r13/legal/PRIVACY.ko.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/r13/legal/TERMS.ko.md")),
];
const EN: [&str; 3] = [
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/r13/legal/DISCLAIMER.en.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/r13/legal/PRIVACY.en.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/r13/legal/TERMS.en.md")),
];

/// 그 언어 판 문서 `i`(0 = 면책, 1 = 개인정보, 2 = 이용 조건)의 원본 글자.
pub fn source(lang: Lang, i: usize) -> &'static str {
    match lang {
        Lang::Ko => KO[i],
        Lang::En => EN[i],
    }
}

/// 마크다운 → 일반 글(설치 폴더 `.txt` 와 보기 창이 같은 글자를 쓴다). 원본 `.md` 는 바꾸지 않고, 담을 때 이 함수로 바꾼다 — 문장은 그대로다.
///
/// 규칙(줄 단위, 위에서부터):
/// - 인용 `>`(와 뒤 공백 하나)는 지운다 — 인용 안의 글은 그대로 남는다(초안 머리말 `> 시행일: …` 도 마찬가지).
/// - 머리 `#`~`######` + 공백은 지우고 제목은 그대로 한 줄, 바로 뒤에 빈 줄이 없으면 하나 넣는다.
/// - 목록 `- ` 는 `• `(들여쓰기는 그대로). 번호 목록 `1. ` 은 그대로.
/// - 표: 구분 줄(`|---|---|`)은 버리고, 나머지 줄은 바깥 `|` 를 떼고 칸을 ` | ` 로 잇는다.
/// - 가로줄 `---` 는 줄표 한 줄로.
/// - 줄 안: `[글](주소)` → `글`, `**`·백틱은 지운다. 대괄호만 있는 `[적용]` 같은 글은 그대로.
///
/// 맨 끝 교차 링크 줄(`Related:`·`한국어:`·`English:` 로 시작)은 줄째 두고 링크 표기만 지워진다(위 줄 안 규칙).
pub fn to_plain(md: &str) -> String {
    let lines: Vec<&str> = md.lines().map(|l| l.trim_end_matches('\r')).collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + 8);
    for (n, raw) in lines.iter().enumerate() {
        let mut line: &str = raw;
        // 인용 기호
        while let Some(rest) = line.strip_prefix('>') {
            line = rest.strip_prefix(' ').unwrap_or(rest);
        }
        let t = line.trim_end();
        if t.starts_with('|') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
            continue; // 표 구분 줄
        }
        if t.len() >= 3 && t.chars().all(|c| c == '-') {
            out.push("----------------------------------------".to_owned());
            continue;
        }
        let hashes = t.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
            out.push(inline(t[hashes..].trim_start()));
            // 제목 뒤에는 빈 줄 하나
            if lines.get(n + 1).is_some_and(|next| !next.trim().is_empty()) {
                out.push(String::new());
            }
            continue;
        }
        if t.starts_with('|') {
            let cells: Vec<String> = t.trim_matches('|').split('|').map(|c| inline(c.trim())).collect();
            out.push(cells.join(" | "));
            continue;
        }
        let indent = t.len() - t.trim_start().len();
        if let Some(item) = t.trim_start().strip_prefix("- ") {
            out.push(format!("{}• {}", &t[..indent], inline(item)));
            continue;
        }
        out.push(inline(t));
    }
    out.join("\n")
}

/// 줄 안 표기 지우기: `[글](주소)` → `글`, `**`·백틱 제거.
fn inline(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '[' => {
                // `[글](주소)` 만 링크다 — `]` 바로 뒤가 `(` 이고 `)` 가 있을 때
                let close = c[i + 1..].iter().position(|x| *x == ']').map(|p| i + 1 + p);
                let link = close.filter(|j| c.get(j + 1) == Some(&'(')).and_then(|j| {
                    c[j + 2..].iter().position(|x| *x == ')').map(|p| (j, j + 2 + p))
                });
                match link {
                    Some((j, k)) => {
                        out.push_str(&inline(&c[i + 1..j].iter().collect::<String>()));
                        i = k + 1;
                    }
                    None => {
                        out.push('[');
                        i += 1;
                    }
                }
            }
            '`' => i += 1,
            '*' if c.get(i + 1) == Some(&'*') => i += 2,
            ch => {
                out.push(ch);
                i += 1;
            }
        }
    }
    out
}

/// 줄 끝을 모두 CRLF 로(원본 LF·CRLF 어느 쪽이든 같은 결과) — 메모장·읽기 전용 입력 창이 줄을 바꾸는 방식.
fn crlf(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + s.len() / 40);
    for (i, line) in s.split('\n').enumerate() {
        if i > 0 {
            out.push_str("\r\n");
        }
        out.push_str(line.strip_suffix('\r').unwrap_or(line));
    }
    out
}

const BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

/// 그 언어 판 문서 `i` 의 일반 글(마크다운 표기를 뺀 [`to_plain`] 결과, LF).
pub fn plain(lang: Lang, i: usize) -> String {
    to_plain(source(lang, i))
}

/// 설치 폴더에 쓸 파일 바이트(BOM + CRLF 일반 글).
pub fn file_bytes(lang: Lang, i: usize) -> Vec<u8> {
    let text = crlf(&plain(lang, i));
    let mut out = Vec::with_capacity(BOM.len() + text.len());
    out.extend_from_slice(&BOM);
    out.extend_from_slice(text.as_bytes());
    out
}

/// 설치 폴더에 쓸 `LICENSE.txt` 바이트 — BOM + 소스 위치 안내(그 언어 판, 문구 표 `setup.license.note`) + 빈 줄 + 라이선스 원문. 줄 끝은 모두 CRLF.
/// 원문은 마크다운이 아니라 [`to_plain`] 을 거치지 않는다(글자 그대로, 줄 끝만 바뀐다).
pub fn license_bytes(lang: Lang) -> Vec<u8> {
    let text = crlf(&format!("{}\n\n{}", crate::text::LICENSE_NOTE.in_lang(lang), LICENSE));
    let mut out = Vec::with_capacity(BOM.len() + text.len());
    out.extend_from_slice(&BOM);
    out.extend_from_slice(text.as_bytes());
    out
}

/// 설치 폴더에 풀 문서 넷 — (이름, 바이트). 마크다운 문서 셋 다음에 `LICENSE.txt`.
pub fn files(lang: Lang) -> Vec<(&'static str, Vec<u8>)> {
    let mut v: Vec<(&'static str, Vec<u8>)> = NAMES.iter().enumerate().map(|(i, n)| (*n, file_bytes(lang, i))).collect();
    v.push((LICENSE_NAME, license_bytes(lang)));
    v
}

/// 보기 창에 보일 글자 — 마크다운 문서 셋을 구분선으로 이어 붙인 하나(CRLF). 라이선스 원문은 넣지 않는다.
pub fn viewer_text(lang: Lang) -> String {
    let rule = "\r\n\r\n================================================================\r\n\r\n";
    let parts: Vec<String> = (0..NAMES.len()).map(|i| crlf(plain(lang, i).trim_end())).collect();
    parts.join(rule)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 두 언어 × 세 문서가 담겼고 비어 있지 않으며 원본 첫 줄(제목)이 맞다 — 원본 파일을 읽어 대조한다.
    #[test]
    fn all_six_documents_are_embedded_from_the_legal_folder() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/r13/legal/");
        for (lang, ext) in [(Lang::Ko, "ko"), (Lang::En, "en")] {
            for (i, base) in ["DISCLAIMER", "PRIVACY", "TERMS"].iter().enumerate() {
                let on_disk = std::fs::read_to_string(format!("{dir}{base}.{ext}.md")).expect("원본 읽기");
                assert_eq!(source(lang, i), on_disk, "{base}.{ext}");
                assert!(source(lang, i).len() > 1000, "{base}.{ext} 가 너무 짧다");
                assert!(source(lang, i).starts_with("# "), "{base}.{ext} 첫 줄은 제목");
            }
        }
    }

    /// 내부용 문서(F006-MATCH·QUESTIONS)의 글자가 설치기에 새지 않는다.
    #[test]
    fn internal_documents_are_not_embedded() {
        for internal in ["F006-MATCH.md", "QUESTIONS.md"] {
            // 내부용 문서는 공개 소스 트리에 없다 — 내부 설계 문서 폴더가 없으면 건너뛰고, 있으면 반드시 읽힌다(`design_docs`)
            let Some(body) = crate::design_docs::read(&format!("docs/r13/legal/{internal}")) else { return };
            let first = body.lines().find(|l| l.starts_with("# ")).expect("제목");
            for lang in [Lang::Ko, Lang::En] {
                assert!(!viewer_text(lang).contains(first), "{internal} 제목이 보기 글자에 있다");
            }
        }
    }

    #[test]
    fn names_match_the_manifest_list_and_are_plain() {
        let m = &crate::manifest::FILE_NAMES;
        assert_eq!(&m[m.len() - 4..m.len() - 1], &NAMES, "설치 목록의 뒤 넷 중 앞 셋 = 문서 이름");
        assert_eq!(m[m.len() - 1], LICENSE_NAME, "설치 목록의 맨 뒤 = 라이선스 파일 이름");
        for n in NAMES.iter().copied().chain([LICENSE_NAME]) {
            assert!(n.ends_with(".txt") && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '.'), "{n}");
        }
        let written: Vec<&str> = files(Lang::En).iter().map(|(n, _)| *n).collect();
        assert_eq!(written, ["DISCLAIMER.txt", "PRIVACY.txt", "TERMS.txt", "LICENSE.txt"], "설치 폴더에 푸는 문서 = 넷, 이 순서");
    }

    /// `LICENSE.txt`: BOM 으로 시작하고, 소스 위치 안내(설치 언어 판) 뒤 빈 줄, 그다음 루트 `LICENSE` 의 모든 줄이 순서대로 — 글자 그대로. 홑 LF 가 없다(전부 CRLF).
    #[test]
    fn license_file_is_bom_notice_and_verbatim_gpl_in_crlf() {
        let root = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../LICENSE")).expect("루트 LICENSE 읽기");
        assert_eq!(LICENSE, root, "담긴 글 = 디스크의 원본(사본 없음)");
        for lang in [Lang::Ko, Lang::En] {
            let b = license_bytes(lang);
            assert_eq!(&b[..3], &BOM, "맨 앞 BOM");
            let body = std::str::from_utf8(&b[3..]).expect("UTF-8");
            assert!(!body.starts_with('\u{feff}'), "BOM 은 한 번만");
            assert!(!body.as_bytes().windows(2).any(|w| w[1] == b'\n' && w[0] != b'\r'), "홑 LF 가 없다");
            assert!(!body.as_bytes().windows(2).any(|w| w == b"\r\r") && !body.replace("\r\n", "").contains('\r'), "홑 CR 이 없다");
            assert!(body.ends_with("\r\n"), "마지막 줄도 CRLF 로 끝난다");
            assert!(body.contains("GNU GENERAL PUBLIC LICENSE") && body.contains("Version 3"));
            // 머리: 안내 한 줄 + 빈 줄, 그다음 원문
            let note = crate::text::LICENSE_NOTE.in_lang(lang);
            assert!(body.starts_with(&format!("{note}\r\n\r\n")), "{lang:?}: 머리 안내 + 빈 줄");
            // 원문의 모든 줄(줄 끝 제외)이 순서대로 — 머리 뒤에서부터 찾는다
            let mut at = note.len();
            for (n, line) in root.lines().enumerate() {
                let want = format!("{line}\r\n");
                let p = body[at..].find(&want).unwrap_or_else(|| panic!("{lang:?}: 원문 {}줄 {line:?} 가 순서대로 없다", n + 1));
                assert_eq!(p, if n == 0 { 4 } else { 0 }, "{lang:?}: 원문 {}줄이 앞 줄 바로 뒤에 이어진다", n + 1);
                at += p + want.len();
            }
            assert_eq!(at, body.len(), "원문 뒤에 덧붙인 글이 없다");
        }
    }

    /// 두 언어 판은 머리 안내만 다르고 원문 부분은 같다. 안내에는 주소(URL)·계정 이름이 없다.
    #[test]
    fn license_notice_differs_by_language_and_has_no_address() {
        let (ko, en) = (license_bytes(Lang::Ko), license_bytes(Lang::En));
        assert_ne!(ko, en);
        let tail = |b: &[u8]| {
            let s = std::str::from_utf8(&b[3..]).unwrap();
            s[s.find("\r\n\r\n").unwrap()..].to_owned()
        };
        assert_eq!(tail(&ko), tail(&en), "원문 부분은 언어와 무관하게 같다");
        for lang in [Lang::Ko, Lang::En] {
            let note = crate::text::LICENSE_NOTE.in_lang(lang);
            for bad in ["http", "://", "www.", ".com", "github"] {
                assert!(!note.to_ascii_lowercase().contains(bad), "{lang:?}: 안내에 {bad:?}");
            }
        }
    }

    /// 파일 바이트: BOM + CRLF, LF 만 있는 줄이 없다. 보기 글자도 CRLF 만.
    #[test]
    fn bytes_are_bom_and_crlf_only() {
        for lang in [Lang::Ko, Lang::En] {
            for (_, b) in files(lang) {
                assert_eq!(&b[..3], &BOM);
                let body = &b[3..];
                assert!(std::str::from_utf8(body).is_ok());
                assert!(!body.windows(2).any(|w| w[1] == b'\n' && w[0] != b'\r'), "맨 LF");
                assert!(!body.windows(2).any(|w| w == b"\r\r"));
            }
            let v = viewer_text(lang);
            assert!(!v.replace("\r\n", "").contains(['\r', '\n']));
        }
        assert_eq!(crlf("a\nb\r\nc"), "a\r\nb\r\nc");
        assert_eq!(crlf("a\n"), "a\r\n");
        assert_eq!(crlf(""), "");
    }

    /// 영어 판은 한글이 없고(번역 빠짐), 한국어 판에는 한글이 있다. 영어 판 맨 끝 `Related:` 줄의 "한국어: [...]" 교차 링크(언어 이름)만 예외다.
    #[test]
    fn language_versions_differ() {
        let hangul = |s: &str| s.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c));
        for i in 0..3 {
            assert!(hangul(source(Lang::Ko, i)), "ko {i}");
            let en_body: Vec<&str> = source(Lang::En, i).lines().filter(|l| !l.starts_with("Related:")).collect();
            assert!(!en_body.iter().any(|l| hangul(l)), "en {i} 에 한글");
        }
    }

    /// 문장 끝(`.`·`!`·`?`·`。` 뒤가 공백이거나 줄 끝) 수 — 문장이 빠지거나 합쳐졌는지 보는 눈금.
    fn sentence_ends(s: &str) -> usize {
        let c: Vec<char> = s.chars().collect();
        // 문장 부호 바로 뒤의 `**`·백틱은 표기일 뿐이라 건너뛰고 본다(`…합니다.** 다음` 도 한 문장 끝)
        (0..c.len())
            .filter(|&i| {
                matches!(c[i], '.' | '!' | '?' | '。') && c[i + 1..].iter().find(|x| !matches!(x, '*' | '`')).is_none_or(|n| n.is_whitespace())
            })
            .count()
    }

    /// 변환 결과에 마크다운 표기가 없다: `**`·백틱·`](`·줄 머리 `#`·`> `·`- `·표 구분 줄 0. 여섯 문서 모두.
    #[test]
    fn plain_text_has_no_markdown_marks() {
        for lang in [Lang::Ko, Lang::En] {
            for i in 0..3 {
                let p = plain(lang, i);
                for bad in ["**", "`", "](", "|---"] {
                    assert!(!p.contains(bad), "{lang:?} {i}: {bad:?} 가 남음");
                }
                for (n, l) in p.lines().enumerate() {
                    assert!(!l.starts_with('#') && !l.starts_with('>') && !l.starts_with("- ") && !l.trim_start().starts_with("- "), "{lang:?} {i} 줄 {}: {l}", n + 1);
                }
                assert!(!p.contains('\r'));
            }
        }
    }

    /// 문장 수·줄 수가 보존된다: 문장 끝 수는 원본과 같고, 글이 든 줄 수는 원본 − 표 구분 줄(버린 것)과 같다. 제목·본문 줄의 글자는 그대로다.
    #[test]
    fn plain_text_keeps_every_sentence_and_line() {
        for lang in [Lang::Ko, Lang::En] {
            for i in 0..3 {
                let (md, p) = (source(lang, i), plain(lang, i));
                assert_eq!(sentence_ends(md), sentence_ends(&p), "{lang:?} {i} 문장 수");
                let separators = md.lines().filter(|l| l.starts_with('|') && l.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))).count();
                // 인용 기호만 있는 줄(`>`)은 글이 든 줄이 아니다
                let filled = |s: &str| s.lines().filter(|l| !l.trim_start_matches(|c: char| c == '>' || c.is_whitespace()).is_empty()).count();
                assert_eq!(filled(md) - separators, filled(&p), "{lang:?} {i} 글이 든 줄 수");
                // 제목 줄(맨 위)은 `# ` 만 빠지고 글자는 그대로
                assert_eq!(p.lines().next().unwrap(), md.lines().next().unwrap().trim_start_matches("# "));
                // 목록 줄 수 = • 줄 수
                let items = md.lines().filter(|l| l.trim_start().starts_with("- ")).count();
                assert_eq!(items, p.lines().filter(|l| l.trim_start().starts_with("• ")).count(), "{lang:?} {i} 목록");
            }
        }
    }

    /// 변환 예: 제목·강조·링크·인용·목록·표·가로줄·교차 링크 줄.
    #[test]
    fn plain_text_examples() {
        let md = "# Title **x**\nbody\n\n> Effective date: `<first date>` (note)\n> \n> more\n\n- **Bold** item, see [Terms of Use](TERMS.en.md).\n   - nested `code`\n\n| A | B |\n|---|---|\n| one | **two** |\n\n---\n\nRelated: [Disclaimer](DISCLAIMER.en.md) · 한국어: [PRIVACY.ko.md](PRIVACY.ko.md)\n[Apply] stays 1. numbered\n";
        let want = "Title x\n\nbody\n\nEffective date: <first date> (note)\n\nmore\n\n• Bold item, see Terms of Use.\n   • nested code\n\nA | B\none | two\n\n----------------------------------------\n\nRelated: Disclaimer · 한국어: PRIVACY.ko.md\n[Apply] stays 1. numbered";
        assert_eq!(to_plain(md), want);
        // 링크가 아닌 대괄호·닫히지 않는 대괄호·별 하나는 그대로
        assert_eq!(inline("[Settings > Update check] a*b [x"), "[Settings > Update check] a*b [x");
    }

    /// 실제 문서의 줄 전후(원본에 그 줄이 있고, 변환 결과에 바뀐 줄이 있다).
    #[test]
    fn plain_text_real_document_samples() {
        let cases = [
            (Lang::En, 1, "## 1. In one line", "1. In one line"),
            (Lang::Ko, 0, "- **시작 프로그램** — 내 계정으로 Windows 를 켤 때 함께 시작되는 프로그램을 켜고 끕니다.", "• 시작 프로그램 — 내 계정으로 Windows 를 켤 때 함께 시작되는 프로그램을 켜고 끕니다."),
            (Lang::En, 2, "Related: [Disclaimer](DISCLAIMER.en.md) · [Privacy Notice](PRIVACY.en.md) · 한국어: [TERMS.ko.md](TERMS.ko.md)", "Related: Disclaimer · Privacy Notice · 한국어: TERMS.ko.md"),
            (Lang::En, 0, "> Effective date: `<first publication date>` (the day this document is first published in the distribution repository) · Document version: draft 2", "Effective date: <first publication date> (the day this document is first published in the distribution repository) · Document version: draft 2"),
        ];
        for (lang, i, before, after) in cases {
            assert!(source(lang, i).lines().any(|l| l == before), "원본에 없는 줄: {before}");
            assert!(plain(lang, i).lines().any(|l| l == after), "변환 결과에 없는 줄: {after}");
        }
    }

    /// 보기 글자 = 세 문서 전부(각 문서의 제목 줄이 순서대로 들어 있다).
    #[test]
    fn viewer_text_contains_all_three_in_order() {
        for lang in [Lang::Ko, Lang::En] {
            let v = viewer_text(lang);
            let mut at = 0;
            for i in 0..3 {
                let title = source(lang, i).lines().next().unwrap().trim_start_matches("# ");
                let p = v[at..].find(title).unwrap_or_else(|| panic!("{title:?} 가 순서대로 없다"));
                at += p + title.len();
            }
            // 설치 전 보기 창에는 라이선스 원문을 넣지 않는다(R-044 범위 밖)
            assert!(!v.contains("GNU GENERAL PUBLIC LICENSE") && !v.contains(crate::text::LICENSE_NOTE.in_lang(lang)), "{lang:?}: 보기 글자에 라이선스");
        }
    }
}
