//! `cwd`·`name` 의 비밀 모양 가림 (MASTERPLAN-R4 §2 R4-T1, F-00.8, 개발 규칙 §16).
//!
//! 세션 파일의 `cwd`(→ 마지막 폴더 이름)와 `name`, 중계기가 보낸 `cwd_label` 은 사용자가 정한 글자라 토큰이 섞여
//! 들어올 수 있다(예: 키를 폴더 이름으로 붙여 넣음). DB·화면에 남기기 전에 아래 규칙에 걸리면 통째로 [`MASKED`]
//! 로 바꾼다. 일부만 가리지 않는다(남은 조각으로 값을 추정할 수 있어서).
//!
//! 규칙 (하나라도 걸리면 가림)
//! 1. 길이: 글자 수(`char`) 64 초과.
//! 2. 제어 문자(줄바꿈·탭·NUL 등)가 있음 — 폴더·세션 이름에 정상적으로 오지 않는다.
//! 3. 알려진 토큰 접두사: [`KNOWN_PREFIXES`] 의 접두사가 **경계**(문자열 처음 또는 바로 앞 글자가 ASCII 영문·숫자가
//!    아님)에서 시작하고, 뒤에 토큰 글자(`A-Z a-z 0-9 _ -`)가 접두사별 최소 개수 이상 이어짐.
//!    경계 조건 때문에 `heyJude` 의 `eyJ` 같은 낱말 속 우연은 걸리지 않는다.
//! 4. 긴 무작위 조각: `A-Z a-z 0-9 + / =` 로만 된 연속 조각이 24자 이상이고 숫자와 영문자를 둘 다 가짐
//!    (base64·16진수 키·커밋 해시 모양). `-`·`_`·`.`·공백·한글 등이 조각을 끊는다.
//! 5. 긴 토큰 줄: `A-Z a-z 0-9 + / = _ -` 로만 된 연속 줄이 40자 이상이고 대문자·소문자·숫자를 모두 가짐
//!    (`-`·`_` 가 섞인 base64url 토큰이 규칙 4 의 조각 길이를 피하는 경우).
//!
//! 정규식 크레이트는 쓰지 않는다(외부 부품 추가 금지 — 메모리 노트 "Own code over deps"). 판정은 아래 손으로 쓴
//! 함수가 전부다.
//!
//! 한계(숨기지 않음): 위 모양이 아닌 비밀(사람이 정한 짧은 비밀번호 등)은 가리지 못한다. 반대로 숫자와 영문이
//! 섞인 24자 이상 낱말(예: 긴 버전 문자열)은 정상 이름이어도 가려진다 — 가림은 표시만 잃고 동작에는 영향이
//! 없으므로 이쪽(과잉 가림)으로 기운다.

/// 가린 자리에 들어가는 글자.
pub const MASKED: &str = "(가림)"; // text-exempt: DB 에 저장되는 가림 표지 값(저장 계약) — 표시 언어화는 D-3(T-B4b)
/// 이보다 긴 이름은 가린다(글자 수).
pub const LABEL_MAX_CHARS: usize = 64;
/// 규칙 4 의 최소 조각 길이.
pub const RANDOM_SEGMENT_MIN: usize = 24;
/// 규칙 5 의 최소 줄 길이.
pub const RANDOM_RUN_MIN: usize = 40;

/// (접두사, 뒤에 이어져야 하는 토큰 글자 최소 개수). 접두사는 대소문자를 구분한다.
pub const KNOWN_PREFIXES: &[(&str, usize)] = &[
    ("sk-ant-", 8),     // Anthropic API 키
    ("sk-proj-", 8),    // OpenAI 프로젝트 키
    ("sk-", 20),        // 그 밖의 sk- 키 (짧은 낱말 `sk-learn` 은 걸리지 않게 20)
    ("ghp_", 16),       // GitHub 개인 토큰
    ("gho_", 16),       // GitHub OAuth
    ("ghu_", 16),       // GitHub 사용자-서버
    ("ghs_", 16),       // GitHub 서버-서버
    ("ghr_", 16),       // GitHub 갱신 토큰
    ("github_pat_", 16), // GitHub 세분화 토큰
    ("glpat-", 16),     // GitLab
    ("xoxb-", 10),      // Slack
    ("xoxp-", 10),
    ("xoxa-", 10),
    ("xoxr-", 10),
    ("xoxs-", 10),
    ("AKIA", 12),       // AWS 액세스 키 ID
    ("ASIA", 12),       // AWS 임시 키 ID
    ("AIza", 20),       // Google API 키
    ("eyJ", 12),        // JWT(base64 `{"`)
    ("-----BEGIN", 0),  // PEM
];

/// 표시용 이름을 가림 규칙에 통과시킨다. 걸리면 [`MASKED`], 아니면 원문 그대로.
pub fn mask(s: &str) -> String {
    if needs_mask(s) { MASKED.to_owned() } else { s.to_owned() }
}

/// 비어 있으면 `None`, 아니면 [`mask`] 결과.
pub fn mask_opt(s: Option<&str>) -> Option<String> {
    s.filter(|v| !v.is_empty()).map(mask)
}

/// 전체 경로(`C:\work\pcdeck` 또는 `/home/a/pcdeck`)의 마지막 폴더 이름만 남기고 가림 규칙을 적용한다.
/// 끝 구분자는 무시한다. 남는 이름이 없으면(`\`·빈 값) `None`. 전체 경로는 어디에도 저장하지 않는다(03 §4.3).
pub fn cwd_label(path: &str) -> Option<String> {
    let last = path.split(['\\', '/']).filter(|seg| !seg.is_empty()).next_back()?;
    Some(mask(last))
}

/// 가림 규칙 1~5 중 하나라도 걸리는가.
pub fn needs_mask(s: &str) -> bool {
    s.chars().count() > LABEL_MAX_CHARS || s.chars().any(char::is_control) || looks_like_secret(s)
}

/// 규칙 3~5 (길이·제어 문자와 무관한 모양 판정).
pub fn looks_like_secret(s: &str) -> bool {
    has_known_prefix(s) || has_random_segment(s) || has_random_run(s)
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn is_b64_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'='
}

/// 규칙 3. 바이트 단위로 보지만 접두사·토큰 글자가 모두 ASCII 라 UTF-8 경계와 무관하다.
fn has_known_prefix(s: &str) -> bool {
    let bytes = s.as_bytes();
    KNOWN_PREFIXES.iter().any(|(prefix, min_tail)| {
        let p = prefix.as_bytes();
        let mut from = 0;
        while let Some(rel) = find(&bytes[from..], p) {
            let at = from + rel;
            let boundary = at == 0 || !bytes[at - 1].is_ascii_alphanumeric();
            if boundary {
                let tail = bytes[at + p.len()..].iter().take_while(|b| is_token_char(**b)).count();
                if tail >= *min_tail {
                    return true;
                }
            }
            from = at + 1;
        }
        false
    })
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

/// 규칙 4.
fn has_random_segment(s: &str) -> bool {
    s.as_bytes().split(|b| !is_b64_char(*b)).any(|seg| {
        seg.len() >= RANDOM_SEGMENT_MIN
            && seg.iter().any(u8::is_ascii_digit)
            && seg.iter().any(u8::is_ascii_alphabetic)
    })
}

/// 규칙 5.
fn has_random_run(s: &str) -> bool {
    s.as_bytes().split(|b| !(is_b64_char(*b) || *b == b'_' || *b == b'-')).any(|run| {
        run.len() >= RANDOM_RUN_MIN
            && run.iter().any(u8::is_ascii_digit)
            && run.iter().any(u8::is_ascii_uppercase)
            && run.iter().any(u8::is_ascii_lowercase)
    })
}
