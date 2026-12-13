//! 앱 안에서 문서·고지 열기 (R13 T-P — R-028 Q6, 명령 `docs.get` · 코어 `ipc/docs.rs`).
//!
//! 글은 **앱 실행 파일에 담겨 있다**(`include_str!` — 빌드 때 파일을 그대로 읽는다, 사본을 두지 않는다):
//! - 면책·개인정보·이용 조건 = `docs/r13/legal/{DISCLAIMER,PRIVACY,TERMS}.{ko,en}.md` 두 언어 판. 지금 화면 언어 판을 [`super::docs_plain::to_plain`]
//!   (설치기 `pcdeck-setup/src/docs.rs` 와 같은 변환)으로 일반 글로 바꿔 준다. 내부용 `F006-MATCH.md`·`QUESTIONS.md` 는 담지 않는다(시험이 확인).
//! - 오픈소스 고지 = 저장소 루트 `THIRD_PARTY_NOTICES`(`tools/check_licenses.py` 가 만드는 일반 글 — 변환하지 않고 그대로, 언어와 무관한 한 벌).
//! - 라이선스 = 소스 위치 안내(문구 표 `host.docs_license_source`, 지금 화면 언어 판 한 줄) + 빈 줄 + 저장소 루트 `LICENSE`(GPL-3.0 원문 — 마크다운이
//!   아니라 변환하지 않고 그대로, 줄 끝만 LF). 오픈소스 고지와 같은 "마크다운 아님" 갈래다. 안내에는 주소(URL)·계정 이름이 없다.
//!
//! 네트워크·파일·DB 를 읽지 않는다 — 메모리의 글을 JSON 으로 감쌀 뿐이라 화면 스레드에서 바로 답한다(`i18n.table` 과 같은 방식).
//! 이 명령은 대시보드 다리에만 있다(막대·패널·시험 제어는 `LOCAL_REFUSED` — 코어 `ipc::tools::gate`).

use super::docs_plain::to_plain;
use pcdeck_core::error::CoreError;
use pcdeck_core::i18n::{self, Lang};
use pcdeck_core::ipc::docs::DocId;
use pcdeck_core::json::Value;

macro_rules! legal {
    ($file:literal) => {
        include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/r13/legal/", $file))
    };
}

/// 오픈소스 고지 원문(저장소 루트).
const NOTICES: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../THIRD_PARTY_NOTICES"));

/// 라이선스 원문(저장소 루트 `LICENSE` — GPL-3.0). 글자를 바꾸지 않는다.
const LICENSE: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../LICENSE"));

/// 라이선스 머리 안내의 문구 키(문구 표 `resp_dashboard.rs`).
const LICENSE_SOURCE_KEY: &str = "host.docs_license_source";

/// 마크다운 원본(면책·개인정보·이용 조건) — 그 언어 판. 오픈소스 고지·라이선스는 마크다운이 아니라 `None`.
fn legal_source(doc: DocId, lang: Lang) -> Option<&'static str> {
    Some(match (doc, lang) {
        (DocId::Disclaimer, Lang::Ko) => legal!("DISCLAIMER.ko.md"),
        (DocId::Disclaimer, Lang::En) => legal!("DISCLAIMER.en.md"),
        (DocId::Privacy, Lang::Ko) => legal!("PRIVACY.ko.md"),
        (DocId::Privacy, Lang::En) => legal!("PRIVACY.en.md"),
        (DocId::Terms, Lang::Ko) => legal!("TERMS.ko.md"),
        (DocId::Terms, Lang::En) => legal!("TERMS.en.md"),
        (DocId::Notices | DocId::License, _) => return None,
    })
}

/// 그 문서의 일반 글(LF). 오픈소스 고지는 원문 그대로(줄 끝만 LF 로). 라이선스는 머리 안내(그 언어 판) + 빈 줄 + 원문 그대로.
pub fn plain_text(doc: DocId, lang: Lang) -> String {
    match legal_source(doc, lang) {
        Some(md) => to_plain(md),
        None if doc == DocId::License => {
            format!("{}\n\n{}", i18n::text_or_key(LICENSE_SOURCE_KEY, lang), LICENSE.replace("\r\n", "\n"))
        }
        None => NOTICES.replace("\r\n", "\n"),
    }
}

/// `docs.get` 응답 값 `{ doc, lang, text }`. `lang` = 그 글의 언어(오픈소스 고지는 한국어 머리글 한 벌).
pub fn get(doc: DocId) -> Result<Value, CoreError> {
    Ok(reply(doc, i18n::current()))
}

/// 위의 값 모양 — 언어를 인자로 받는다(시험이 프로세스 전체의 지금 언어를 건드리지 않게).
fn reply(doc: DocId, lang: Lang) -> Value {
    let shown = if doc == DocId::Notices { Lang::Ko } else { lang };
    Value::object([
        ("doc", Value::from(doc.as_str())),
        ("lang", Value::from(shown.as_str())),
        ("text", Value::from(plain_text(doc, lang).as_str())),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEGAL: [DocId; 3] = [DocId::Disclaimer, DocId::Privacy, DocId::Terms];

    /// 여섯 문서가 모두 담겼고 비어 있지 않으며, 변환 글에 마크다운 표기가 없다.
    #[test]
    fn six_documents_are_embedded_and_plain() {
        for lang in [Lang::Ko, Lang::En] {
            for d in LEGAL {
                let src = legal_source(d, lang).expect("마크다운 원본");
                assert!(src.len() > 1000 && src.starts_with("# "), "{d:?} {lang:?}");
                let p = plain_text(d, lang);
                for bad in ["**", "`", "](", "|---"] {
                    assert!(!p.contains(bad), "{d:?} {lang:?}: {bad:?} 가 남음");
                }
                assert!(!p.contains('\r'), "LF 만");
                assert_eq!(p.lines().next().unwrap(), src.lines().next().unwrap().trim_start_matches("# "), "제목 줄");
            }
        }
    }

    /// 원본 파일과 담긴 글이 같다(사본을 두지 않았다) — 디스크의 원본을 읽어 대조한다.
    #[test]
    fn embedded_text_is_the_file_on_disk() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/r13/legal/");
        for (lang, ext) in [(Lang::Ko, "ko"), (Lang::En, "en")] {
            for (d, base) in LEGAL.iter().zip(["DISCLAIMER", "PRIVACY", "TERMS"]) {
                let on_disk = std::fs::read_to_string(format!("{dir}{base}.{ext}.md")).expect("원본 읽기");
                assert_eq!(legal_source(*d, lang), Some(on_disk.as_str()), "{base}.{ext}");
            }
        }
        let notices = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../THIRD_PARTY_NOTICES")).expect("고지 읽기");
        assert_eq!(NOTICES, notices);
        let license = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../LICENSE")).expect("라이선스 읽기");
        assert_eq!(LICENSE, license);
    }

    /// 두 쪽(설치기·앱)이 같은 글을 준다: 설치기가 담는 일반 글의 대표 줄이 앱 결과에도 그대로 있다(변환 소스 동일은 `docs_plain` 시험).
    #[test]
    fn plain_text_matches_the_installer_samples() {
        let cases = [
            (Lang::En, DocId::Privacy, "1. In one line"),
            (Lang::Ko, DocId::Disclaimer, "• 시작 프로그램 — 내 계정으로 Windows 를 켤 때 함께 시작되는 프로그램을 켜고 끕니다."),
            (Lang::En, DocId::Terms, "Related: Disclaimer · Privacy Notice · 한국어: TERMS.ko.md"),
            (
                Lang::En,
                DocId::Disclaimer,
                "Effective date: <first publication date> (the day this document is first published in the distribution repository) · Document version: draft 2",
            ),
        ];
        for (lang, d, line) in cases {
            assert!(plain_text(d, lang).lines().any(|l| l == line), "{d:?} {lang:?}: {line}");
        }
    }

    /// 내부용 문서(F006-MATCH·QUESTIONS)의 글자가 새지 않는다.
    #[test]
    fn internal_documents_do_not_leak() {
        for internal in ["F006-MATCH.md", "QUESTIONS.md"] {
            // 내부용 문서는 공개 소스 트리에 없다 — 내부 설계 문서 폴더가 없으면 건너뛰고, 있으면 반드시 읽힌다(`design_docs`)
            let Some(body) = crate::design_docs::read(&format!("docs/r13/legal/{internal}")) else { return };
            let first = body.lines().find(|l| l.starts_with("# ")).expect("제목");
            for lang in [Lang::Ko, Lang::En] {
                for d in DocId::ALL {
                    assert!(!plain_text(d, lang).contains(first), "{internal} 제목이 {d:?} {lang:?} 에 있다");
                }
            }
        }
    }

    /// 오픈소스 고지: 변환하지 않은 원문(첫 줄·구분선 `====` 그대로), 언어와 무관한 같은 글.
    #[test]
    fn notices_are_verbatim_and_language_independent() {
        let ko = plain_text(DocId::Notices, Lang::Ko);
        assert_eq!(ko, plain_text(DocId::Notices, Lang::En));
        assert!(ko.starts_with("THIRD_PARTY_NOTICES - pcdeck"));
        assert!(ko.contains("=========="), "구분선이 그대로(변환하면 가로줄로 바뀐다)");
        assert!(ko.len() > 10_000);
    }

    /// 라이선스: 마크다운 갈래가 아니고, 글 = 머리 안내(지금 화면 언어 판 — 문구 표) + 빈 줄 + 루트 `LICENSE` 원문 그대로(줄 끝만 LF).
    /// 원문의 모든 줄이 순서대로 있고 `to_plain` 을 거치지 않았다(들여쓰기·`---`·`**` 같은 글자가 그대로 — 변환하면 달라질 글자).
    #[test]
    fn license_is_the_notice_then_the_verbatim_gpl() {
        assert!(legal_source(DocId::License, Lang::Ko).is_none() && legal_source(DocId::License, Lang::En).is_none(), "마크다운 아님");
        let root = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../LICENSE")).expect("루트 LICENSE 읽기");
        let root = root.replace("\r\n", "\n");
        for lang in [Lang::Ko, Lang::En] {
            let text = plain_text(DocId::License, lang);
            let note = i18n::text(LICENSE_SOURCE_KEY, lang).expect("머리 안내 문구 표에 있음");
            assert!(!note.is_empty() && !note.contains('\n'));
            assert_eq!(text, format!("{note}\n\n{root}"), "{lang:?}: 머리 안내 + 빈 줄 + 원문 그대로");
            assert!(!text.contains('\r'), "LF 만");
            assert!(text.contains("GNU GENERAL PUBLIC LICENSE") && text.contains("Version 3"));
            // 원문의 줄이 순서대로(머리 뒤에서부터)
            let mut at = note.len();
            for line in root.lines() {
                let p = text[at..].find(&format!("{line}\n")).unwrap_or_else(|| panic!("{lang:?}: 원문 줄 {line:?} 가 순서대로 없다"));
                at += p + line.len() + 1;
            }
            // 주소(URL)·계정 이름을 머리 안내에 넣지 않는다
            for bad in ["http", "://", "www.", ".com", "github"] {
                assert!(!note.to_ascii_lowercase().contains(bad), "{lang:?}: 안내에 {bad:?}");
            }
        }
        // 두 언어 판은 머리 안내만 다르다
        let (ko, en) = (plain_text(DocId::License, Lang::Ko), plain_text(DocId::License, Lang::En));
        assert_ne!(ko, en);
        assert_eq!(ko[ko.find("\n\n").unwrap()..], en[en.find("\n\n").unwrap()..]);
    }

    /// `docs.get` 응답 모양 `{doc, lang, text}`.
    #[test]
    fn reply_shape() {
        let v = reply(DocId::Terms, Lang::En);
        assert_eq!(v.get("doc").and_then(Value::as_str), Some("terms"));
        assert_eq!(v.get("lang").and_then(Value::as_str), Some("en"));
        let text = v.get("text").and_then(Value::as_str).expect("text");
        assert_eq!(text, plain_text(DocId::Terms, Lang::En));
        assert!(text.len() > 1000);
        let ko = reply(DocId::Terms, Lang::Ko);
        assert_eq!(ko.get("lang").and_then(Value::as_str), Some("ko"));
        assert_ne!(ko.get("text"), v.get("text"), "언어마다 다른 판");
        let n = reply(DocId::Notices, Lang::En);
        assert_eq!(n.get("lang").and_then(Value::as_str), Some("ko"), "오픈소스 고지는 언어와 무관한 한 벌");
        // 라이선스: 머리 안내가 그 언어 판이라 `lang` 도 그 언어(오픈소스 고지처럼 한국어로 고정하지 않는다)
        for (lang, name) in [(Lang::En, "en"), (Lang::Ko, "ko")] {
            let l = reply(DocId::License, lang);
            assert_eq!(l.get("doc").and_then(Value::as_str), Some("license"));
            assert_eq!(l.get("lang").and_then(Value::as_str), Some(name));
            assert_eq!(l.get("text").and_then(Value::as_str), Some(plain_text(DocId::License, lang).as_str()));
        }
        assert!(get(DocId::Privacy).is_ok());
    }
}
