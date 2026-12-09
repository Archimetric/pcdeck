//! 전송자 계약 — HTTPS 요청 **한 번**(한 홉). 리디렉션을 따라갈지·어디로 갈지는 전송자가 정하지 않는다([`super::redirect`]).
//!
//! 운영 = [`super::fetch`] 의 WinHTTP 전송자(밖으로 나가는 유일한 파일). 시험 = 주입 전송자(`tests/`, cargo 기능 `test-keys` 의
//! 생성자로만 들어감). 전송자는 [`Hop`] 의 **상수 호스트**와 검사를 통과한 경로+쿼리만 받는다 — 호스트 글자를 받을 길이 없다.

use super::source::Host;
use std::time::Instant;

/// 무엇을 받는가(읽기 시간 제한이 다르다 — §4.1 목록 15초, 설치 파일 180초).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    List,
    Installer,
}

/// 한 홉의 요청.
#[derive(Clone, Copy, Debug)]
pub struct Hop<'a> {
    pub host: Host,
    /// `/` 로 시작하는 경로+쿼리(검사 통과 — 보이는 ASCII, `\`·공백·제어 문자 없음, 4 KiB 이하)
    pub path: &'a str,
    /// 전체 마감(리디렉션 전부 포함)
    pub deadline: Instant,
    pub purpose: Purpose,
}

/// 한 홉의 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HopOutcome {
    /// 200 — 본문을 끝까지 `body` 에 넘겼다
    Complete,
    /// 200 — `body` 가 `false` 를 돌려줘 읽기를 멈췄다(상한 초과·쓰기 실패)
    Stopped,
    /// 301·302·303·307·308 — `location` = `Location` 머리말 원문(없거나 두 개 이상이면 `None`)
    Redirect { status: u16, location: Option<String> },
    /// 그 밖의 상태 번호
    Status(u16),
}

/// 연결 실패(사유 `NETWORK`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetFail {
    Timeout,
    /// Win32·WinHTTP 오류 번호
    Os(u32),
}

/// 받는 상태 번호 중 따라가는 것(§4.1 `[M-2]`).
pub const REDIRECT_STATUSES: [u16; 5] = [301, 302, 303, 307, 308];

/// HTTPS 요청 한 번. `body` 는 200 일 때만 불린다(조각마다 — `false` 면 멈춤).
pub trait Transport: Send {
    fn hop(&mut self, hop: &Hop<'_>, body: &mut dyn FnMut(&[u8]) -> bool) -> Result<HopOutcome, NetFail>;
}
