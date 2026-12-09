//! 설정 `protected_extra_json`(03 §4.6, 기본 `[]`) — 사용자가 **더한** 보호 프로그램 이름 목록.
//!
//! 내장 목록(코드 상수)은 이 키로 뺄 수 없다 — 판정은 내장 목록을 먼저 보고, 이 목록은 거기에
//! 더하기만 한다. 값이 규칙에 맞지 않으면 **목록 전체를 오류**로 돌려준다 — 판정은 그동안 모든 대상을
//! 보호한다(fail-closed, 사용자가 무엇을 보호하려 했는지 모르므로). 설정 검사(`settings::defs`)가 같은
//! 함수로 저장 전에 거르면 이 경로는 DB 를 손으로 고친 경우에만 탄다.
//!
//! 규칙: JSON 배열, 원소는 문자열, 최대 200개, 각 1~260자, 경로 구분자(`\` `/` `:`) 없음.
//! 확장자가 없으면 `.exe` 를 붙인다(`Code` → `Code.exe`). 중복은 하나로.

use super::table;
use crate::json::{self, Value};

pub const MAX_ENTRIES: usize = 200;
pub const MAX_NAME_CHARS: usize = 260;

/// 목록을 읽어 정규화한 이름들(표시용 원래 대소문자 유지, 확장자 보충)을 돌려준다.
pub fn parse(text: &str) -> Result<Vec<String>, String> {
    let value = json::parse(text).map_err(|e| format!("not JSON: {}", e.kind.key()))?;
    let Value::Array(items) = value else { return Err("not an array".into()) };
    if items.len() > MAX_ENTRIES {
        return Err(format!("more than {MAX_ENTRIES} entries"));
    }
    let mut out: Vec<String> = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let Some(s) = item.as_str() else { return Err(format!("entry {} is not a string", i + 1)) };
        let name = s.trim();
        let chars = name.chars().count();
        if chars == 0 || chars > MAX_NAME_CHARS {
            return Err(format!("entry {} length is not 1 to {MAX_NAME_CHARS} characters", i + 1));
        }
        if name.contains(['\\', '/', ':']) || name.chars().any(char::is_control) {
            return Err(format!("entry {} is not an executable name (path or control characters)", i + 1));
        }
        let name = if name.contains('.') { name.to_owned() } else { format!("{name}.exe") };
        if !out.iter().any(|x| table::normalize(x) == table::normalize(&name)) {
            out.push(name);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_and_normalizes() {
        assert_eq!(parse("[]").unwrap(), Vec::<String>::new());
        assert_eq!(parse(r#"["Code", " cursor.exe ", "CODE.exe"]"#).unwrap(), vec!["Code.exe", "cursor.exe"]);
        assert_eq!(parse(r#"["한글앱"]"#).unwrap(), vec!["한글앱.exe"]);
    }

    #[test]
    fn rejects_bad_values() {
        for bad in ["", "{}", "\"x\"", "[1]", r#"[""]"#, r#"["C:\\a.exe"]"#, r#"["a/b.exe"]"#, r#"["a\u0001.exe"]"#] {
            assert!(parse(bad).is_err(), "거부해야 함: {bad}");
        }
        let many = format!("[{}]", vec!["\"a.exe\""; MAX_ENTRIES + 1].join(","));
        assert!(parse(&many).is_err());
    }
}
