//! 직접 만든 JSON — 악성·잘못된 입력. 모두 패닉 없이 정해진 오류로 끝나야 한다.

use pcdeck_core::json::{ParseErrorKind as K, ParseOptions, parse, parse_bytes, parse_with};

fn kind(text: &str) -> K {
    match parse(text) {
        Ok(v) => panic!("{text:?} 는 거부해야 함, 받은 값 {v:?}"),
        Err(e) => e.kind,
    }
}

#[test]
fn empty_and_whitespace_only() {
    assert_eq!(kind(""), K::UnexpectedEnd);
    assert_eq!(kind("   \n"), K::UnexpectedEnd);
}

#[test]
fn trailing_garbage() {
    assert_eq!(kind("1 2"), K::TrailingData);
    assert_eq!(kind("{} x"), K::TrailingData);
    assert_eq!(kind("[1]]"), K::TrailingData);
    assert_eq!(kind("null\u{0}"), K::TrailingData);
    assert_eq!(kind("\"a\"\"b\""), K::TrailingData);
    assert_eq!(kind("truex"), K::TrailingData);
}

#[test]
fn truncated_inputs() {
    for text in [
        "{", "[", "\"", "\"abc", "{\"a\"", "{\"a\":", "{\"a\":1", "{\"a\":1,", "[1,", "[1", "tru", "fals", "n",
        "\"\\", "\"\\u", "\"\\u12", "\"\\uD83D", "\"\\uD83D\\", "\"\\uD83D\\uDE", "-",
    ] {
        let k = kind(text);
        assert!(
            matches!(k, K::UnexpectedEnd | K::InvalidNumber),
            "{text:?} 잘린 입력인데 {k:?}"
        );
    }
}

#[test]
fn bad_literals() {
    assert_eq!(kind("True"), K::UnexpectedChar);
    assert_eq!(kind("nul1"), K::InvalidLiteral);
    assert_eq!(kind("undefined"), K::UnexpectedChar);
    assert_eq!(kind("NaN"), K::UnexpectedChar);
    assert_eq!(kind("Infinity"), K::UnexpectedChar);
    assert_eq!(kind("-Infinity"), K::InvalidNumber);
}

#[test]
fn bad_number_syntax() {
    for text in ["01", "-01", "+1", ".5", "1.", "1.e3", "1e", "1e+", "1E-", "--1", "0x10", "1_000", "- 1", "00"] {
        let k = kind(text);
        assert!(
            matches!(k, K::InvalidNumber | K::UnexpectedChar | K::TrailingData),
            "{text:?} → {k:?}"
        );
    }
}

#[test]
fn huge_numbers() {
    assert_eq!(kind("9223372036854775808"), K::NumberOutOfRange); // i64::MAX + 1
    assert_eq!(kind("-9223372036854775809"), K::NumberOutOfRange);
    assert_eq!(kind("1e309"), K::NumberOutOfRange); // 무한대
    assert_eq!(kind("-1e99999"), K::NumberOutOfRange);
    assert_eq!(kind(&"9".repeat(101)), K::NumberTooLong);
    assert_eq!(kind(&format!("0.{}", "1".repeat(99))), K::NumberTooLong); // 101 글자
    assert_eq!(kind(&"1".repeat(10_000)), K::NumberTooLong);
    assert_eq!(kind(&format!("[{}]", "9".repeat(50))), K::NumberOutOfRange);
}

#[test]
fn raw_control_characters_in_strings() {
    for c in 0u8..0x20 {
        let text = format!("\"a{}b\"", c as char);
        assert_eq!(kind(&text), K::ControlCharInString, "제어 문자 0x{c:02x}");
    }
}

#[test]
fn bad_escapes() {
    for text in [r#""\a""#, r#""\x41""#, r#""\'""#, r#""\0""#, r#""\U0041""#, "\"\\\u{00e9}\""] {
        assert_eq!(kind(text), K::InvalidEscape, "{text:?}");
    }
    for text in [r#""\u12G4""#, r#""\u-123""#, r#""\u 123""#, r#""\u{41}""#] {
        assert_eq!(kind(text), K::InvalidUnicodeEscape, "{text:?}");
    }
}

#[test]
fn lone_and_misordered_surrogates() {
    for text in [
        r#""\uD800""#,
        r#""\uDBFF x""#,
        r#""\uDC00""#,
        r#""\uDFFF\uD800""#,
        r#""\uD800\u0041""#,
        r#""\uD800\uD800""#,
        r#""\uD83D\n""#,
        r#""\uD83Dx""#,
    ] {
        assert_eq!(kind(text), K::LoneSurrogate, "{text:?}");
    }
}

#[test]
fn structural_errors() {
    assert_eq!(kind("[1,]"), K::UnexpectedChar);
    assert_eq!(kind("[,1]"), K::UnexpectedChar);
    assert_eq!(kind("[1 2]"), K::ExpectedCommaOrEnd);
    assert_eq!(kind("{\"a\":1,}"), K::ExpectedKey);
    assert_eq!(kind("{a:1}"), K::ExpectedKey);
    assert_eq!(kind("{'a':1}"), K::ExpectedKey);
    assert_eq!(kind("{1:1}"), K::ExpectedKey);
    assert_eq!(kind("{\"a\" 1}"), K::ExpectedColon);
    assert_eq!(kind("{\"a\"=1}"), K::ExpectedColon);
    assert_eq!(kind("{\"a\":1 \"b\":2}"), K::ExpectedCommaOrEnd);
    assert_eq!(kind("[1}"), K::ExpectedCommaOrEnd);
    assert_eq!(kind("{\"a\":1]"), K::ExpectedCommaOrEnd);
    assert_eq!(kind("]"), K::UnexpectedChar);
    assert_eq!(kind("/* c */ 1"), K::UnexpectedChar);
    assert_eq!(kind("1 // c"), K::TrailingData);
}

#[test]
fn duplicate_keys_rejected() {
    assert_eq!(kind(r#"{"a":1,"a":2}"#), K::DuplicateKey);
    assert_eq!(kind(r#"{"a":1,"b":{"c":1,"c":1}}"#), K::DuplicateKey);
    // 이스케이프로 같은 키를 다르게 쓴 경우도 같은 키다
    assert_eq!(kind(r#"{"a":1,"\u0061":2}"#), K::DuplicateKey);
    assert_eq!(kind("{\"한\":1,\"\\uD55C\":2}"), K::DuplicateKey);
    let e = parse(r#"{"a":1, "a":2}"#).unwrap_err();
    assert_eq!(e.offset, 8, "오류 위치 = 두 번째 키의 따옴표");
}

#[test]
fn non_rfc_whitespace_rejected() {
    for ws in ['\u{0B}', '\u{0C}', '\u{A0}', '\u{3000}', '\u{FEFF}'] {
        let text = format!("[1,{ws}2]");
        assert_eq!(kind(&text), K::UnexpectedChar, "공백 아님: U+{:04X}", ws as u32);
    }
}

#[test]
fn deep_nesting_rejected_without_stack_overflow() {
    let d = ParseOptions::default().max_depth;
    assert_eq!(kind(&("[".repeat(d + 1) + &"]".repeat(d + 1))), K::TooDeep);
    assert_eq!(kind(&"[".repeat(1_000_000)), K::TooDeep);
    assert_eq!(kind(&"{\"a\":".repeat(100_000)), K::TooDeep);
    // 옵션으로 깊이를 아무리 올려도 하드 상한 512 에서 막힌다
    let opts = ParseOptions { max_depth: usize::MAX, max_bytes: 4 << 20, allow_bom: false };
    let e = parse_with(&"[".repeat(600), &opts).unwrap_err();
    assert_eq!(e.kind, K::TooDeep);
}

#[test]
fn too_large_rejected_before_parsing() {
    let opts = ParseOptions { max_bytes: 10, ..ParseOptions::default() };
    assert_eq!(parse_with("\"123456789\"", &opts).unwrap_err().kind, K::TooLarge);
    let big = " ".repeat(pcdeck_core::json::DEFAULT_MAX_BYTES + 1);
    assert_eq!(kind(&big), K::TooLarge);
    assert_eq!(parse_bytes(big.as_bytes(), &ParseOptions::default()).unwrap_err().kind, K::TooLarge);
}

#[test]
fn bom_rejected_by_default() {
    assert_eq!(kind("\u{FEFF}{}"), K::Bom);
    assert_eq!(parse_bytes(b"\xEF\xBB\xBF{}", &ParseOptions::default()).unwrap_err().kind, K::Bom);
    let opts = ParseOptions { allow_bom: true, ..ParseOptions::default() };
    // BOM 은 맨 앞 하나만 건너뛴다
    assert_eq!(parse_with("\u{FEFF}\u{FEFF}1", &opts).unwrap_err().kind, K::UnexpectedChar);
}

#[test]
fn invalid_utf8_bytes() {
    let opts = ParseOptions::default();
    for bytes in [
        &b"\"\xff\""[..],
        b"\"\xc3\"",           // 잘린 2바이트 시퀀스
        b"\"\xed\xa0\x80\"",   // UTF-8 로 쓴 서로게이트 (CESU)
        b"\"\xc0\xaf\"",       // 과잉 길이 '/'
        b"[1,\xe2\x82]",
    ] {
        assert_eq!(parse_bytes(bytes, &opts).unwrap_err().kind, K::InvalidUtf8, "{bytes:?}");
    }
    assert_eq!(parse_bytes(b"\"a\xff\"", &opts).unwrap_err().offset, 2);
}

/// 결정론적 변이 퍼즈: 정상 문서를 바이트 단위로 망가뜨려도 패닉하지 않는다.
#[test]
fn mutation_fuzz_never_panics() {
    let seeds: [&[u8]; 6] = [
        br#"{"a":[1,2.5e-3,{"b":"\uD83D\uDE00"}],"c":null,"d":true}"#,
        "{\"한글\":\"메모리 62%\",\"n\":-9223372036854775808}".as_bytes(),
        br#"[[[[[[[[[[]]]]]]]]]]"#,
        br#""\"\\\/\b\f\n\r\t\u0000""#,
        br#"{"v":1,"id":7,"cmd":"config.set","args":{"key":"capture_exclude","value":"1"}}"#,
        br#"[1e308,-0,0.0,123456789012345678]"#,
    ];
    let interesting = [b'"', b'\\', b'{', b'}', b'[', b']', b',', b':', b'u', b'e', b'-', b'0', 0x00, 0x1f, 0x80, 0xff, 0xed];
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let opts = ParseOptions::default();
    let mut outcomes = [0u32; 2];
    for round in 0..20_000 {
        let seed = seeds[round % seeds.len()];
        let mut doc = seed.to_vec();
        let edits = 1 + (next() % 4) as usize;
        for _ in 0..edits {
            let r = next();
            let pos = (r as usize >> 8) % (doc.len() + 1);
            match r % 4 {
                0 if !doc.is_empty() && pos < doc.len() => doc[pos] = interesting[(r >> 32) as usize % interesting.len()],
                1 if pos < doc.len() => {
                    doc.remove(pos);
                }
                2 => doc.insert(pos, interesting[(r >> 40) as usize % interesting.len()]),
                _ => doc.truncate(pos),
            }
        }
        let result = parse_bytes(&doc, &opts);
        outcomes[usize::from(result.is_ok())] += 1;
    }
    assert!(outcomes[0] > 1000 && outcomes[1] > 0, "변이가 고르게 퍼졌는지: {outcomes:?}");
}
