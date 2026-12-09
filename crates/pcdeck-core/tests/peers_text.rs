//! R5-T4 상대가 준 글자 정규화 (PAIRING-SPEC v0.2.3 §21, MASTERPLAN-R5 AC-73·R-23의 코어 쪽). 순수 함수 시험.

use pcdeck_core::peers::text::{EMPTY_NAME, MAX_BYTES, TextError, UNVERIFIED_TAG, is_stripped, normalize, normalize_str, unverified_label};

fn n(s: &str) -> String {
    normalize_str(s).into_string()
}

/// §21 ③ 목록(+ U+061C) 전부 지워지고, 각 범위 바로 바깥 글자는 남는다.
#[test]
fn strip_set_and_its_boundaries() {
    let stripped: &[u32] = &[
        0x0000, 0x0009, 0x000A, 0x001F, 0x007F, 0x0080, 0x009F, 0x061C, 0x200B, 0x200C, 0x200D, 0x200E, 0x200F, 0x202A, 0x202B,
        0x202C, 0x202D, 0x202E, 0x2060, 0x2066, 0x2067, 0x2068, 0x2069, 0xFEFF, 0xE0000, 0xE0001, 0xE0041, 0xE007F,
    ];
    for cp in stripped {
        let c = char::from_u32(*cp).unwrap();
        assert!(is_stripped(c), "U+{cp:04X} 는 지운다");
        assert_eq!(n(&format!("a{c}b")), "ab", "U+{cp:04X}");
    }
    let kept: &[u32] = &[0x0020, 0x007E, 0x00A0, 0x061B, 0x061D, 0x200A, 0x2010, 0x2029, 0x202F, 0x2061, 0x206A, 0xFEFE, 0xE0080];
    for cp in kept {
        let c = char::from_u32(*cp).unwrap();
        assert!(!is_stripped(c), "U+{cp:04X} 는 남긴다");
    }
    assert_eq!(n("a\u{A0}b"), "a\u{A0}b", "가운데 공백류는 남긴다(앞뒤만 정리)");
}

/// AC-73·R-23 입력: RLO·LRI·제로폭·BOM·태그 문자·C0/C1·`<img onerror>`·65바이트 이상 한글.
#[test]
fn ac73_inputs() {
    assert_eq!(n("pay\u{202E}gpj.exe"), "paygpj.exe", "RLO 로 뒤집힌 표시 없음");
    assert_eq!(n("\u{2066}이름\u{2069}"), "이름");
    assert_eq!(n("test\u{200B}-pc"), "test-pc");
    assert_eq!(n("\u{FEFF}노트북"), "노트북");
    assert_eq!(n("PC\u{E0041}\u{E0042}\u{E007F}"), "PC");
    assert_eq!(n("a\u{0007}\u{001B}[31mb\u{0085}c"), "a[31mbc", "제어 문자만 지운다(나머지 글자는 표시용 문자열로 남음)");
    // HTML 은 코어가 해석하지 않는다 — 글자 그대로 남고, 화면이 textContent 로만 넣는다(§21 화면 행)
    assert_eq!(n("<img src=x onerror=alert(1)>"), "<img src=x onerror=alert(1)>");
    // 65바이트 이상 한글: 22글자 × 3바이트 = 66 → 글자 경계 21글자(63바이트)
    let long = "가".repeat(22);
    let out = n(&long);
    assert_eq!(out, "가".repeat(21));
    assert!(out.len() <= MAX_BYTES);
}

#[test]
fn cut_at_64_bytes_on_char_boundary() {
    assert_eq!(n(&"a".repeat(64)), "a".repeat(64));
    assert_eq!(n(&"a".repeat(65)), "a".repeat(64));
    // 4바이트 글자가 경계에 걸리면 그 글자 전체를 뺀다
    assert_eq!(n(&format!("{}😀", "a".repeat(62))), "a".repeat(62));
    assert_eq!(n(&format!("{}😀", "a".repeat(60))), format!("{}😀", "a".repeat(60)));
    // 자른 뒤 끝 공백 정리
    assert_eq!(n(&format!("{} {}", "a".repeat(63), "b".repeat(10))), "a".repeat(63));
}

#[test]
fn empty_and_whitespace_become_placeholder() {
    for s in ["", "   ", "\u{200B}\u{200B}", "\t\n", "\u{202E}", "\u{3000}"] {
        assert_eq!(n(s), EMPTY_NAME, "{s:?}");
    }
    assert_eq!(n("  test-pc  "), "test-pc");
}

#[test]
fn invalid_utf8_is_an_error() {
    assert_eq!(normalize(b"\xff\xfe"), Err(TextError::InvalidUtf8));
    assert_eq!(normalize(b"ab\xc3"), Err(TextError::InvalidUtf8), "잘린 다바이트");
    assert_eq!(normalize(b"\xed\xa0\x80"), Err(TextError::InvalidUtf8), "UTF-8 로 적은 서로게이트");
    assert_eq!(normalize("정상".as_bytes()).unwrap().as_str(), "정상");
}

/// NFC — `NormalizeString(NormalizationC)` 실측(이 PC).
#[test]
fn nfc_composes() {
    let t = normalize_str("e\u{0301}");
    assert!(t.nfc_applied());
    assert_eq!(t.as_str(), "\u{E9}");
    assert_eq!(n("\u{1100}\u{1161}\u{11A8}"), "각", "한글 자모 → 완성형");
    assert_eq!(n("\u{212B}"), "\u{C5}", "옹스트롬 기호 → Å(정준 동치)");
    assert_eq!(n("\u{FB01}"), "\u{FB01}", "NFC 는 호환 분해를 하지 않는다(NFKC 아님)");
}

/// 사양 순서(NFC → 제거)는 이 입력에서 결과가 NFC 가 아니게 된다 — 제거 → NFC 로 둔 이유(text.rs 머리말).
#[test]
fn strip_before_nfc_fixed_point() {
    assert_eq!(n("e\u{200B}\u{0301}"), "\u{E9}");
    let corpus = [
        "e\u{200B}\u{0301}",
        "A\u{202E}\u{030A}",
        "test-pc",
        "  가\u{200D}나  ",
        "\u{1100}\u{200B}\u{1161}",
        "<b>x</b>",
        "가나다라마바사아자차카타파하가나다라마바사아자차카타",
        "😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀",
        "",
        "\u{0378}",
    ];
    for s in corpus {
        let once = n(s);
        assert_eq!(n(&once), once, "고정점이 아님: {s:?}");
        assert!(once.len() <= MAX_BYTES || once == EMPTY_NAME);
        assert!(!once.chars().any(is_stripped));
    }
}

/// `NormalizeString` 이 실패하는 입력이 있는지 이 PC 에서 기록한다(실패하면 NFC 만 건너뛰고 나머지 단계는 적용 — §21 ②).
#[test]
fn nfc_failure_fallback_is_recorded() {
    for (label, s) in [("미할당 U+0378", "a\u{0378}\u{202E}b"), ("비문자 U+FFFF", "a\u{FFFF}\u{202E}b"), ("사용자 영역 U+E000", "a\u{E000}\u{202E}b")] {
        let t = normalize_str(s);
        println!("NormalizeString {label}: nfc_applied={} 결과={:?}", t.nfc_applied(), t.as_str());
        assert!(!t.as_str().contains('\u{202E}'), "NFC 성패와 관계없이 제거는 적용");
    }
}

#[test]
fn unverified_tag() {
    let t = normalize_str("test\u{202E}-pc");
    assert_eq!(unverified_label(&t), format!("{UNVERIFIED_TAG} test-pc"));
    assert_eq!(UNVERIFIED_TAG, "(확인 안 된 이름)");
}
