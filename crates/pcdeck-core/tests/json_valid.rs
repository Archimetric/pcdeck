//! 직접 만든 JSON — 정상·경계 입력.

use pcdeck_core::json::{self, Number, ParseOptions, Value, parse, parse_with};

fn ok(text: &str) -> Value {
    match parse(text) {
        Ok(v) => v,
        Err(e) => panic!("{text:?} 는 받아야 함: {e}"),
    }
}

fn s(text: &str) -> String {
    ok(text).as_str().unwrap().to_owned()
}

#[test]
fn scalars() {
    assert_eq!(ok("null"), Value::Null);
    assert_eq!(ok("true"), Value::Bool(true));
    assert_eq!(ok("false"), Value::Bool(false));
    assert_eq!(ok("0").as_i64(), Some(0));
    assert_eq!(ok("-0").as_i64(), Some(0));
    assert_eq!(ok("42").as_i64(), Some(42));
    assert_eq!(ok("-17").as_i64(), Some(-17));
    assert_eq!(s(r#""abc""#), "abc");
    assert_eq!(s(r#""""#), "");
}

#[test]
fn whitespace_all_four_kinds() {
    assert_eq!(ok(" \t\n\r 1 \r\n\t ").as_i64(), Some(1));
    assert_eq!(ok("[ 1 ,\n 2 ]").as_array().unwrap().len(), 2);
    assert_eq!(ok("{ \"a\" :\t1 }").get("a").unwrap().as_i64(), Some(1));
}

#[test]
fn integer_bounds() {
    assert_eq!(ok("9223372036854775807").as_i64(), Some(i64::MAX));
    assert_eq!(ok("-9223372036854775808").as_i64(), Some(i64::MIN));
    assert_eq!(ok("9007199254740993").as_i64(), Some(9_007_199_254_740_993)); // 2^53+1 정확
}

#[test]
fn floats() {
    assert_eq!(ok("1.5").as_f64(), Some(1.5));
    assert_eq!(ok("-0.25").as_f64(), Some(-0.25));
    assert_eq!(ok("1e3").as_f64(), Some(1000.0));
    assert_eq!(ok("1E+3").as_f64(), Some(1000.0));
    assert_eq!(ok("2.5e-3").as_f64(), Some(0.0025));
    assert_eq!(ok("0.0").as_f64(), Some(0.0));
    assert_eq!(ok("1.7976931348623157e308").as_f64(), Some(f64::MAX));
    assert_eq!(ok("5e-324").as_f64(), Some(5e-324)); // 가장 작은 비정규수
    assert_eq!(ok("1e-400").as_f64(), Some(0.0)); // 아래로 넘침은 0 (유한) — 받는다
    assert!(ok("1.0").as_i64().is_none(), "실수로 쓴 값은 정수로 읽지 않는다(엄격)");
    assert!(!ok("1.0").as_number().unwrap().is_integer());
}

#[test]
fn number_length_boundary() {
    let ninety_nine = format!("0.{}", "1".repeat(98)); // 100 글자
    assert_eq!(ninety_nine.len(), json::MAX_NUMBER_LEN);
    assert!(parse(&ninety_nine).is_ok());
}

#[test]
fn simple_escapes() {
    assert_eq!(s(r#""\" \\ \/ \b \f \n \r \t""#), "\" \\ / \u{8} \u{c} \n \r \t");
}

#[test]
fn unicode_escapes_bmp() {
    assert_eq!(s(r#""\u0041""#), "A");
    assert_eq!(s(r#""\u00e9""#), "é");
    assert_eq!(s(r#""\uD55C\uAE00""#), "한글");
    assert_eq!(s(r#""\uffff""#), "\u{ffff}");
    assert_eq!(s(r#""\u0000""#), "\u{0}"); // 이스케이프한 NUL 은 RFC 상 허용
    assert_eq!(s(r#""\u001F""#), "\u{1f}");
}

#[test]
fn surrogate_pairs() {
    assert_eq!(s(r#""\uD83D\uDE00""#), "😀");
    assert_eq!(s(r#""\ud83d\ude00""#), "😀", "소문자 16진수");
    assert_eq!(s(r#""\uD800\uDC00""#), "\u{10000}");
    assert_eq!(s(r#""\uDBFF\uDFFF""#), "\u{10FFFF}");
}

#[test]
fn raw_korean_and_emoji() {
    assert_eq!(s("\"메모리 62%\""), "메모리 62%");
    assert_eq!(s("\"가😀나\""), "가😀나");
    assert_eq!(s("\"\u{2028}\u{2029}\""), "\u{2028}\u{2029}");
    let v = ok("{\"프로그램\":\"카카오톡.exe\"}");
    assert_eq!(v.get("프로그램").unwrap().as_str(), Some("카카오톡.exe"));
}

#[test]
fn del_and_high_controls_are_allowed() {
    // RFC 8259 는 U+0000~U+001F 만 이스케이프를 요구한다. DEL·C1 은 그대로 허용.
    assert_eq!(s("\"\u{7f}\u{85}\""), "\u{7f}\u{85}");
}

#[test]
fn containers() {
    assert_eq!(ok("[]"), Value::Array(vec![]));
    assert_eq!(ok("{}"), Value::Object(Default::default()));
    let v = ok(r#"{"a":[1,{"b":null}],"c":"d"}"#);
    assert_eq!(v.get("a").unwrap().as_array().unwrap().len(), 2);
    assert!(v.get("a").unwrap().as_array().unwrap()[1].get("b").unwrap().is_null());
    assert!(v.get("zz").is_none());
}

#[test]
fn depth_exactly_at_limit_is_ok() {
    let opts = ParseOptions::default();
    let deep = "[".repeat(opts.max_depth) + &"]".repeat(opts.max_depth);
    assert!(parse(&deep).is_ok());
    let deep_obj = "{\"k\":".repeat(opts.max_depth) + "1" + &"}".repeat(opts.max_depth);
    assert!(parse(&deep_obj).is_ok());
}

#[test]
fn depth_zero_option_allows_scalars_only() {
    let opts = ParseOptions { max_depth: 0, ..ParseOptions::default() };
    assert!(parse_with("1", &opts).is_ok());
    assert!(parse_with("[]", &opts).is_err());
}

#[test]
fn size_exactly_at_limit_is_ok() {
    let opts = ParseOptions { max_bytes: 10, ..ParseOptions::default() };
    assert!(parse_with("\"12345678\"", &opts).is_ok()); // 10 바이트
}

#[test]
fn bom_allowed_with_option() {
    let opts = ParseOptions { allow_bom: true, ..ParseOptions::default() };
    assert_eq!(parse_with("\u{FEFF}{\"a\":1}", &opts).unwrap().get("a").unwrap().as_i64(), Some(1));
    let bytes = b"\xEF\xBB\xBF[1]";
    assert!(json::parse_bytes(bytes, &opts).is_ok());
}

#[test]
fn parse_bytes_utf8() {
    let opts = ParseOptions::default();
    let v = json::parse_bytes("\"한\"".as_bytes(), &opts).unwrap();
    assert_eq!(v.as_str(), Some("한"));
}

#[test]
fn number_constructors() {
    assert!(Number::from_f64(f64::NAN).is_none());
    assert!(Number::from_f64(f64::INFINITY).is_none());
    assert!(Number::from_u64(u64::MAX).is_none());
    assert_eq!(Number::from_u64(5).unwrap().as_u64(), Some(5));
    assert_eq!(Number::from_i64(-1).as_u64(), None);
}

#[test]
fn many_keys_and_long_strings() {
    let mut text = String::from("{");
    for i in 0..1000 {
        if i > 0 {
            text.push(',');
        }
        text.push_str(&format!("\"k{i}\":{i}"));
    }
    text.push('}');
    assert_eq!(ok(&text).as_object().unwrap().len(), 1000);
    let long = format!("\"{}\"", "가".repeat(100_000));
    assert_eq!(s(&long).chars().count(), 100_000);
}
