//! 주소 검사 (SPEC-R7 S4 §4.3) — **저장할 때와 요청할 때 둘 다** 이 함수 하나로 본다. 순수 함수(입출력 없음).
//!
//! | 규칙 | 값 |
//! |---|---|
//! | 스킴 | `https` 만(대소문자 무시) |
//! | 호스트 | 정확히 `calendar.google.com`(소문자로 바꿔 비교), 포트 없음 또는 `:443`, 사용자 정보(`user@`) 없음 — IP 리터럴·끝 점(`.`)·다른 호스트는 거부 |
//! | 경로 | `/calendar/ical/` 로 시작하고 `.ics` 로 끝남 |
//! | 길이 | 전체 2048 바이트 이하, ASCII 만(제어 문자·공백 없음) |
//! | 쿼리·조각 | 없음(`?`·`#` 가 있으면 거부) |
//!
//! SPEC 표보다 좁힌 것(보고 대상): 경로 글자는 RFC 3986 의 비예약 글자(`A-Z a-z 0-9 - . _ ~`)와 `/`·`@`·`+`, 그리고 퍼센트 인코딩은 `%40`(@)·`%23`(#) 두 가지만(대소문자 무관 — 보안 검토 S4-10: `%2e%2e`·`%2f`·`%00` 처럼 서버가 풀어 정규화하면 검사한 경로와 다른 자원을 가리킬 수 있는 값을 막는다) —
//! 구글이 주는 비공개 주소(`/calendar/ical/<이메일 %40 인코딩>/private-<16진>/basic.ics`)는 이 안에 든다. 빈 조각(`//`)과
//! `.`·`..` 조각, 역슬래시도 거부한다(서버 쪽 경로 정규화로 다른 자원을 가리키는 길을 막는다).
//!
//! 거부 사유는 사용자 문구 하나([`REJECT_KEY`]). 주소 원문은 오류·로그·`event_log` 에 넣지 않는다 — 이 모듈의 값은 [`Address`]
//! 로만 들고 다니고 `Debug` 에 원문이 없으며 버릴 때 지운다(`peers::crypto::wipe_string`).

use std::fmt;

/// 허용 호스트(소문자).
pub const HOST: &str = "calendar.google.com";
/// 경로 머리.
pub const PATH_PREFIX: &str = "/calendar/ical/";
/// 경로 꼬리.
pub const PATH_SUFFIX: &str = ".ics";
/// 전체 길이 상한(바이트).
pub const MAX_LEN: usize = 2048;
/// 거부 문구 키(03 `[R7 S4]` — 문구 표 `resp_calendar.rs`, 한국어 열이 03 원문).
pub const REJECT_KEY: &str = "calendar.address_rejected";

/// 거부 문구(한국어).
pub fn reject_ko() -> &'static str {
    crate::i18n::ko(REJECT_KEY)
}

/// 버릴 때 지우는 비밀 글자. `Debug`·`Display` 에 값이 없다.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct SecretText(String);

impl SecretText {
    pub fn new(s: String) -> SecretText {
        SecretText(s)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl fmt::Debug for SecretText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretText(…)")
    }
}

impl Drop for SecretText {
    fn drop(&mut self) {
        crate::peers::crypto::wipe_string(&mut self.0);
    }
}

/// 검사를 통과한 주소(정규화: 스킴·호스트 소문자, `:443` 제거). 원문은 비밀이다.
#[derive(Clone, PartialEq, Eq)]
pub struct Address {
    full: SecretText,
    path: SecretText,
}

impl Address {
    /// 정규화한 전체 주소(`https://calendar.google.com/…`). 저장·요청에만 쓴다.
    pub fn expose(&self) -> &str {
        self.full.expose()
    }

    /// 경로(`/calendar/ical/…​.ics`) — 요청 대상.
    pub fn path(&self) -> &str {
        self.path.expose()
    }

    /// 호스트(늘 [`HOST`]).
    pub fn host(&self) -> &'static str {
        HOST
    }
}

impl fmt::Debug for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Address(…)")
    }
}

/// 거부 이유(시험·진단용 — 화면에는 [`REJECT_KEY`] 하나만).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reject {
    Empty,
    TooLong,
    NotAscii,
    Scheme,
    UserInfo,
    Host,
    Port,
    QueryOrFragment,
    Path,
}

impl Reject {
    pub fn message_ko(self) -> &'static str {
        reject_ko()
    }
}

fn pchar_ok(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/' | b'@' | b'+' | b'%')
}

fn path_ok(path: &str) -> bool {
    let b = path.as_bytes();
    if !path.starts_with(PATH_PREFIX) || !path.ends_with(PATH_SUFFIX) || path.len() <= PATH_PREFIX.len() + PATH_SUFFIX.len() {
        return false;
    }
    if !b.iter().all(|c| pchar_ok(*c)) {
        return false;
    }
    // %XX — `%40`·`%23` 만(S4-10)
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = (b.get(i + 1).copied(), b.get(i + 2).map(u8::to_ascii_uppercase));
            let ok = matches!(hex, (Some(b'4'), Some(b'0')) | (Some(b'2'), Some(b'3')));
            if !ok {
                return false;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    // 첫 '/' 뒤 조각들: 빈 조각·`.`·`..` 거부
    path[1..].split('/').all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

/// 주소 검사. 통과하면 정규화한 [`Address`], 아니면 [`Reject`]. 입력 글자는 이 함수가 지우지 않는다(호출자 몫).
pub fn check(input: &str) -> Result<Address, Reject> {
    if input.is_empty() {
        return Err(Reject::Empty);
    }
    if input.len() > MAX_LEN {
        return Err(Reject::TooLong);
    }
    if !input.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Reject::NotAscii);
    }
    if input.contains('?') || input.contains('#') {
        return Err(Reject::QueryOrFragment);
    }
    if input.contains('\\') {
        return Err(Reject::Path);
    }
    let Some(sep) = input.find("://") else { return Err(Reject::Scheme) };
    if !input[..sep].eq_ignore_ascii_case("https") {
        return Err(Reject::Scheme);
    }
    let rest = &input[sep + 3..];
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    if authority.contains('@') {
        return Err(Reject::UserInfo);
    }
    let (host, port) = match authority.rfind(':') {
        // IPv6 리터럴(`[…]`)은 호스트 비교에서 떨어지지만, 콜론 판정이 그 안을 포트로 읽지 않게 먼저 거른다
        _ if authority.starts_with('[') => return Err(Reject::Host),
        Some(i) => (&authority[..i], Some(&authority[i + 1..])),
        None => (authority, None),
    };
    if !host.eq_ignore_ascii_case(HOST) {
        return Err(Reject::Host);
    }
    if let Some(p) = port {
        if p != "443" {
            return Err(Reject::Port);
        }
    }
    if !path_ok(path) {
        return Err(Reject::Path);
    }
    let mut full = String::with_capacity(8 + HOST.len() + path.len());
    full.push_str("https://");
    full.push_str(HOST);
    full.push_str(path);
    Ok(Address { full: SecretText(full), path: SecretText(path.to_owned()) })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const OK: &str = "https://calendar.google.com/calendar/ical/example%40example.invalid/private-0000/basic.ics";

    #[test]
    fn accepts_the_private_ical_shape() {
        let a = check(OK).unwrap();
        assert_eq!(a.expose(), OK);
        assert_eq!(a.path(), "/calendar/ical/example%40example.invalid/private-0000/basic.ics");
        assert_eq!(format!("{a:?}"), "Address(…)");
        // 대문자 스킴·호스트·:443 은 정규화해서 받는다
        let b = check("HTTPS://Calendar.Google.COM:443/calendar/ical/x%40group.calendar.google.com/private-ab12/basic.ics").unwrap();
        assert_eq!(b.expose(), "https://calendar.google.com/calendar/ical/x%40group.calendar.google.com/private-ab12/basic.ics");
        // 공휴일 캘린더 모양(`%23`)·소문자 16진도 받는다
        assert!(check("https://calendar.google.com/calendar/ical/ko.south_korea%23holiday%40group.v.calendar.google.com/public/basic.ics").is_ok());
        assert!(check("https://calendar.google.com/calendar/ical/a%40b/private-1/basic.ics").is_ok());
    }

    #[test]
    fn rejects_every_row_of_the_table() {
        let long_path = format!("https://calendar.google.com/calendar/ical/{}/basic.ics", "a".repeat(MAX_LEN));
        let cases: Vec<(String, Reject)> = vec![
            (String::new(), Reject::Empty),
            (long_path, Reject::TooLong),
            ("http://calendar.google.com/calendar/ical/a/basic.ics".into(), Reject::Scheme),
            ("ftp://calendar.google.com/calendar/ical/a/basic.ics".into(), Reject::Scheme),
            ("calendar.google.com/calendar/ical/a/basic.ics".into(), Reject::Scheme),
            ("https://calendar.google.com.evil.example/calendar/ical/a/basic.ics".into(), Reject::Host),
            ("https://evil.example/calendar/ical/a/basic.ics".into(), Reject::Host),
            ("https://xcalendar.google.com/calendar/ical/a/basic.ics".into(), Reject::Host),
            ("https://calendar.google.com./calendar/ical/a/basic.ics".into(), Reject::Host),
            ("https://142.250.0.1/calendar/ical/a/basic.ics".into(), Reject::Host),
            ("https://[2001:db8::1]/calendar/ical/a/basic.ics".into(), Reject::Host),
            ("https://user@calendar.google.com/calendar/ical/a/basic.ics".into(), Reject::UserInfo),
            ("https://user:pw@calendar.google.com/calendar/ical/a/basic.ics".into(), Reject::UserInfo),
            ("https://calendar.google.com@evil.example/calendar/ical/a/basic.ics".into(), Reject::UserInfo),
            ("https://calendar.google.com:8443/calendar/ical/a/basic.ics".into(), Reject::Port),
            ("https://calendar.google.com:/calendar/ical/a/basic.ics".into(), Reject::Port),
            ("https://calendar.google.com/calendar/ical/a/basic.ics?x=1".into(), Reject::QueryOrFragment),
            ("https://calendar.google.com/calendar/ical/a/basic.ics#f".into(), Reject::QueryOrFragment),
            ("https://calendar.google.com/calendar/ical/a/basic.ics?".into(), Reject::QueryOrFragment),
            ("https://calendar.google.com/calendar/ical/ä/basic.ics".into(), Reject::NotAscii),
            ("https://calendar.google.com/calendar/ical/a b/basic.ics".into(), Reject::NotAscii),
            ("https://calendar.google.com/calendar/ical/a\tb/basic.ics".into(), Reject::NotAscii),
            ("https://calendar.google.com/calendar/feeds/a/basic.ics".into(), Reject::Path),
            ("https://calendar.google.com/calendar/ical/a/basic.ical".into(), Reject::Path),
            ("https://calendar.google.com/calendar/ical/.ics".into(), Reject::Path),
            ("https://calendar.google.com".into(), Reject::Path),
            ("https://calendar.google.com/calendar/ical/../../x.ics".into(), Reject::Path),
            ("https://calendar.google.com/calendar/ical/a//basic.ics".into(), Reject::Path),
            ("https://calendar.google.com/calendar/ical/a/./basic.ics".into(), Reject::Path),
            ("https://calendar.google.com/calendar/ical/a%4/basic.ics".into(), Reject::Path),
            ("https://calendar.google.com/calendar/ical/a%zz/basic.ics".into(), Reject::Path),
            ("https://calendar.google.com/calendar/ical/%2e%2e/%2e%2e/basic.ics".into(), Reject::Path),
            ("https://calendar.google.com/calendar/ical/a%2fb/basic.ics".into(), Reject::Path),
            ("https://calendar.google.com/calendar/ical/a%2Fb/basic.ics".into(), Reject::Path),
            ("https://calendar.google.com/calendar/ical/a%00/basic.ics".into(), Reject::Path),
            ("https://calendar.google.com/calendar/ical/a%20b/basic.ics".into(), Reject::Path),
            ("https://calendar.google.com/calendar/ical/a%5c/basic.ics".into(), Reject::Path),
            ("https://calendar.google.com/calendar/ical/a;b/basic.ics".into(), Reject::Path),
            ("https://calendar.google.com/calendar/ical\\a/basic.ics".into(), Reject::Path),
        ];
        for (input, want) in cases {
            assert_eq!(check(&input).map(|_| ()), Err(want), "{input}");
            assert_eq!(want.message_ko(), reject_ko());
        }
    }

    #[test]
    fn length_boundary() {
        let head = "https://calendar.google.com/calendar/ical/";
        let fill = MAX_LEN - head.len() - "/basic.ics".len();
        let exact = format!("{head}{}/basic.ics", "a".repeat(fill));
        assert_eq!(exact.len(), MAX_LEN);
        assert!(check(&exact).is_ok());
        let over = format!("{head}{}/basic.ics", "a".repeat(fill + 1));
        assert_eq!(check(&over).map(|_| ()), Err(Reject::TooLong));
    }

    #[test]
    fn secret_text_debug_has_no_value() {
        let s = SecretText::new("private-0000".into());
        assert_eq!(format!("{s:?}"), "SecretText(…)");
        assert_eq!(s.expose(), "private-0000");
    }
}
