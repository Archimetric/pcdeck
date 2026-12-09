//! 직접 만든 JSON — 직렬화(안정된 키 순서·이스케이프·한글 그대로)와 왕복.

use pcdeck_core::json::{Number, Object, Value, parse, to_string, to_string_pretty};

#[test]
fn key_order_is_stable_and_sorted() {
    let a = parse(r#"{"b":1,"a":2,"가":3,"A":4}"#).unwrap();
    let b = parse(r#"{"가":3,"A":4,"a":2,"b":1}"#).unwrap();
    assert_eq!(to_string(&a), to_string(&b));
    assert_eq!(to_string(&a), r#"{"A":4,"a":2,"b":1,"가":3}"#);
}

#[test]
fn korean_and_emoji_stay_raw_utf8() {
    let v = Value::from("메모리 62% 😀");
    assert_eq!(to_string(&v), "\"메모리 62% 😀\"");
}

#[test]
fn required_escapes() {
    let v = Value::from("\" \\ \n \r \t \u{8} \u{c} \u{0} \u{1f} / \u{7f}");
    let want = "\"\\\" \\\\ \\n \\r \\t \\b \\f \\u0000 \\u001f / \u{7f}\"";
    assert_eq!(to_string(&v), want);
    assert_eq!(parse(want).unwrap(), v);
}

#[test]
fn line_separators_escaped_for_javascript() {
    let want = "\"a\\u2028b\\u2029c\"";
    assert_eq!(to_string(&Value::from("a\u{2028}b\u{2029}c")), want);
}

#[test]
fn numbers_serialize_as_valid_json() {
    let cases: [(Value, &str); 9] = [
        (Value::from(0i64), "0"),
        (Value::from(-17i64), "-17"),
        (Value::from(i64::MAX), "9223372036854775807"),
        (Value::from(i64::MIN), "-9223372036854775808"),
        (Value::Number(Number::from_f64(1.0).unwrap()), "1.0"),
        (Value::Number(Number::from_f64(0.1).unwrap()), "0.1"),
        (Value::Number(Number::from_f64(1e300).unwrap()), "1e300"),
        (Value::Number(Number::from_f64(-2.5e-7).unwrap()), "-2.5e-7"),
        (Value::Number(Number::from_f64(-0.0).unwrap()), "-0.0"),
    ];
    for (v, want) in cases {
        let text = to_string(&v);
        assert_eq!(text, want);
        assert_eq!(parse(&text).unwrap(), v, "왕복 {want}");
    }
}

#[test]
fn null_from_none_and_nonfinite() {
    assert_eq!(to_string(&Value::from(None::<i64>)), "null");
    assert_eq!(to_string(&Value::from(Number::from_f64(f64::NAN))), "null");
}

#[test]
fn empty_containers_and_pretty() {
    assert_eq!(to_string(&parse("[ ]").unwrap()), "[]");
    assert_eq!(to_string(&parse("{ }").unwrap()), "{}");
    let v = parse(r#"{"b":[1,{}],"a":"x"}"#).unwrap();
    assert_eq!(to_string_pretty(&v), "{\n  \"a\": \"x\",\n  \"b\": [\n    1,\n    {}\n  ]\n}");
    assert_eq!(parse(&to_string_pretty(&v)).unwrap(), v);
}

#[test]
fn object_builder() {
    let v = Value::object([("z", Value::from(1i64)), ("a", Value::Null)]);
    assert_eq!(to_string(&v), r#"{"a":null,"z":1}"#);
}

/// 만들어 낸 값들이 직렬화 → 파싱 → 같은 값으로 돌아오는지.
#[test]
fn generated_roundtrip() {
    let mut state: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    fn make_value(next: &mut dyn FnMut() -> u64, depth: usize) -> Value {
        let alphabet = ['a', '한', '😀', '"', '\\', '\n', '\u{0}', '\u{1f}', '\u{2028}', '/', ' ', '\u{ffff}', '\u{10ffff}'];
        match next() % if depth >= 4 { 5 } else { 7 } {
            0 => Value::Null,
            1 => Value::Bool(next() % 2 == 0),
            2 => Value::from(next() as i64),
            3 => {
                let f = f64::from_bits(next());
                Value::from(Number::from_f64(f))
            }
            4 => Value::String((0..next() % 12).map(|_| alphabet[(next() as usize) % alphabet.len()]).collect()),
            5 => Value::Array((0..next() % 5).map(|_| make_value(next, depth + 1)).collect()),
            _ => {
                let mut o = Object::new();
                for _ in 0..next() % 5 {
                    let key: String = (0..1 + next() % 6).map(|_| alphabet[(next() as usize) % alphabet.len()]).collect();
                    o.insert(key, make_value(next, depth + 1));
                }
                Value::Object(o)
            }
        }
    }
    for _ in 0..3000 {
        let v = make_value(&mut next, 0);
        let compact = to_string(&v);
        assert_eq!(parse(&compact).unwrap(), v, "{compact}");
        assert_eq!(parse(&to_string_pretty(&v)).unwrap(), v);
        assert_eq!(to_string(&parse(&compact).unwrap()), compact, "두 번째 직렬화도 같은 문자열");
    }
}
