//! 경로 비교용 정규화 — "이 경로가 보호 폴더 안(또는 그 조상)인가" 를 판정한다.
//!
//! 두 단계로 비교한다.
//! 1. 글자 단위 정규화: `/`→`\`, `.`·`..` 정리, `\\?\` 접두 제거, 소문자화(Windows 는 대소문자 무시)
//! 2. 실제 위치: 존재하는 가장 가까운 조상을 `canonicalize` 해(정션·심볼릭 링크 해석) 나머지를 붙인다
//!
//! 어느 한쪽이라도 겹치면 겹친다고 본다(실패 시 안전한 쪽).

use std::path::{Component, Path, PathBuf};

/// 글자 단위 정규화 결과(비교 전용 문자열). 상대 경로는 `None`.
pub fn lexical_key(path: &Path) -> Option<String> {
    if !path.is_absolute() {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    let mut prefix = String::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => {
                let raw = p.as_os_str().to_string_lossy().replace('/', "\\");
                prefix = strip_verbatim(&raw).to_lowercase();
            }
            Component::RootDir => {}
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop();
            }
            Component::Normal(s) => parts.push(s.to_string_lossy().to_lowercase()),
        }
    }
    let mut key = prefix;
    key.push('\\');
    key.push_str(&parts.join("\\"));
    Some(key.trim_end_matches('\\').to_owned())
}

fn strip_verbatim(raw: &str) -> &str {
    if let Some(rest) = raw.strip_prefix("\\\\?\\UNC\\") {
        // \\?\UNC\server\share -> server\share (UNC 비교용으로 충분)
        return rest;
    }
    raw.strip_prefix("\\\\?\\").unwrap_or(raw)
}

/// 존재하는 가장 가까운 조상을 실제 위치로 풀고 나머지를 붙인 경로.
pub fn resolved(path: &Path) -> PathBuf {
    let mut existing = path.to_path_buf();
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Ok(real) = std::fs::canonicalize(&existing) {
            let mut out = real;
            for part in rest.iter().rev() {
                out.push(part);
            }
            return out;
        }
        match (existing.file_name().map(|n| n.to_os_string()), existing.parent()) {
            (Some(name), Some(parent)) => {
                rest.push(name);
                existing = parent.to_path_buf();
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// `a` 가 `b` 와 같거나 `b` 안에 있으면 true (글자 키 기준).
fn key_within(a: &str, b: &str) -> bool {
    a == b || a.strip_prefix(b).is_some_and(|rest| rest.starts_with('\\'))
}

/// 두 경로가 같거나 한쪽이 다른 쪽 안에 있는가 (두 단계 비교).
pub fn overlaps(a: &Path, b: &Path) -> bool {
    let pairs = [
        (lexical_key(a), lexical_key(b)),
        (lexical_key(&resolved(a)), lexical_key(&resolved(b))),
    ];
    pairs.iter().any(|pair| match pair {
        (Some(x), Some(y)) => key_within(x, y) || key_within(y, x),
        _ => false,
    })
}

/// `inner` 가 `outer` 와 같거나 그 안에 있는가 (두 단계 비교).
pub fn within(inner: &Path, outer: &Path) -> bool {
    let pairs = [
        (lexical_key(inner), lexical_key(outer)),
        (lexical_key(&resolved(inner)), lexical_key(&resolved(outer))),
    ];
    pairs.iter().any(|pair| match pair {
        (Some(x), Some(y)) => key_within(x, y),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexical_normalizes_case_slash_dots() {
        let a = lexical_key(Path::new(r"C:\Users\A\AppData\Local\pcdeck\")).unwrap();
        let b = lexical_key(Path::new(r"c:/users/a/appdata/local/x/../PCDECK")).unwrap();
        assert_eq!(a, b);
        assert_eq!(
            lexical_key(Path::new(r"\\?\C:\Users\A")).unwrap(),
            lexical_key(Path::new(r"C:\users\a")).unwrap()
        );
    }

    #[test]
    fn relative_has_no_key() {
        assert!(lexical_key(Path::new(r"..\x")).is_none());
    }

    #[test]
    fn within_and_overlap() {
        let root = Path::new(r"C:\Users\A\AppData\Local\pcdeck");
        assert!(within(Path::new(r"C:\Users\A\AppData\Local\pcdeck\db"), root));
        assert!(!within(Path::new(r"C:\Users\A\AppData\Local\pcdeck2"), root));
        assert!(overlaps(Path::new(r"C:\Users\A\AppData"), root));
        assert!(!overlaps(Path::new(r"C:\Temp\x"), root));
    }

    /// 옛 `history::export::within` 이 지키던 네 경우(그 함수는 이것으로 바뀌었다).
    #[test]
    fn within_is_case_insensitive_and_component_bounded() {
        assert!(within(Path::new(r"C:\Data\PcDeck\sub"), Path::new(r"c:\data\pcdeck")));
        assert!(within(Path::new(r"C:\Data\PcDeck"), Path::new(r"c:\data\pcdeck\")));
        assert!(!within(Path::new(r"C:\Data\PcDeck2"), Path::new(r"c:\data\pcdeck")));
        assert!(!within(Path::new(r"C:\Data"), Path::new(r"c:\data\pcdeck")));
    }
}
