//! 마크다운 → 일반 글 변환 (R13 T-P — 앱 안 문서 열기). **설치기 `crates/pcdeck-setup/src/docs.rs` 의 `to_plain`·`inline` 과 같은 규칙·같은 소스다.**
//!
//! 왜 복사본인가: 설치기는 `pcdeck-core` 에 기대지 않는 별도 실행 파일이고(SPEC-R6 §1 — 데이터 폴더·DB 를 읽지도 쓰지도 않는다), 앱은 설치기
//! 크레이트에 기대지 않는다. 공용 크레이트를 새로 만들거나 설치기가 코어에 기대게 하면 두 약속이 흐려지고, 이 변환은 90줄 남짓이라 복사본을 둔다.
//! **둘이 갈라지지 않게 시험이 설치기 소스의 변환 구간을 읽어 이 파일의 같은 구간과 글자까지 같은지 대조한다**(아래 `same_source_as_the_installer`) —
//! 소스가 같으면 결과도 같으므로, 한쪽만 고치면 시험이 실패한다. 설치기 쪽을 고치면 이 구간을 똑같이 옮긴다.
//!
//! 원본 `.md` 는 고치지 않는다(변환은 앱이 글을 줄 때 실행 중에 한다 — 새 크레이트·빌드 단계 없음).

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

#[cfg(test)]
mod tests {
    use super::*;

    /// 설치기 소스(`pcdeck-setup/src/docs.rs`)의 변환 구간(첫 문서 주석 `/// 마크다운 → 일반 글` 부터 `inline` 끝까지)을 글자까지 같게 가져온다.
    fn region(src: &str, file: &str) -> String {
        let start = src.find("/// 마크다운 → 일반 글").unwrap_or_else(|| panic!("{file}: 변환 구간 시작 없음"));
        // 구간 끝 = `inline` 함수를 닫는 줄(`    out\n}\n`) — 그 뒤는 설치기 전용(CRLF 등)이다
        let tail = &src[start..];
        let end = tail.find("    out\n}\n").unwrap_or_else(|| panic!("{file}: 변환 구간 끝 없음")) + "    out\n}\n".len();
        tail[..end].replace("\r\n", "\n")
    }

    /// 두 복사본이 같은 소스다 — 한쪽만 고치면 실패한다(결과가 같다는 가장 센 증거).
    #[test]
    fn same_source_as_the_installer() {
        let installer = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../pcdeck-setup/src/docs.rs"));
        let mine = include_str!("docs_plain.rs");
        let (a, b) = (region(installer, "pcdeck-setup/src/docs.rs"), region(mine, "docs_plain.rs"));
        assert!(a.len() > 2000, "구간이 너무 짧다: {}", a.len());
        assert_eq!(a, b, "설치기의 to_plain·inline 과 앱의 복사본이 달라졌다");
    }

    /// 변환 예(설치기 시험과 같은 입력·기대값).
    #[test]
    fn plain_text_examples() {
        let md = "# Title **x**\nbody\n\n> Effective date: `<first date>` (note)\n> \n> more\n\n- **Bold** item, see [Terms of Use](TERMS.en.md).\n   - nested `code`\n\n| A | B |\n|---|---|\n| one | **two** |\n\n---\n\nRelated: [Disclaimer](DISCLAIMER.en.md) · 한국어: [PRIVACY.ko.md](PRIVACY.ko.md)\n[Apply] stays 1. numbered\n";
        let want = "Title x\n\nbody\n\nEffective date: <first date> (note)\n\nmore\n\n• Bold item, see Terms of Use.\n   • nested code\n\nA | B\none | two\n\n----------------------------------------\n\nRelated: Disclaimer · 한국어: PRIVACY.ko.md\n[Apply] stays 1. numbered";
        assert_eq!(to_plain(md), want);
        assert_eq!(inline("[Settings > Update check] a*b [x"), "[Settings > Update check] a*b [x");
    }
}
