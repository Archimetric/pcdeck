//! R6 S4 — 업데이트 WinHTTP 전송자의 **보내지 않는 확인**(시험 기능 `test-keys`): 운영과 같은 함수로 세션·연결(상수 호스트 2개·포트 443)·
//! 요청을 열고 옵션(넘김 정책 never·TLS 1.2/1.3·연결 재시도 1·머리말 시간 제한·쿠키/넘김/자동 인증 끔·자동 로그온 HIGH)을 모두 건 뒤
//! **보내지 않고** 닫는다 — 실제 인터넷 요청 0(이름 풀이·연결은 보내기에서 일어난다 — `calendar/fetch.rs` 머리 주석 대조).
//! 다른 시험 묶음과 세션 수가 섞이지 않게 이 파일 하나에 둔다.

use pcdeck_core::update::fetch;
use pcdeck_core::update::source::Host;

#[test]
fn every_option_is_accepted_without_sending() {
    assert_eq!(fetch::sessions_opened(), 0);
    for h in Host::ALL {
        assert_eq!(fetch::probe_options(h), Ok(()), "{h:?}");
    }
    assert_eq!(fetch::sessions_opened(), 2, "세션 2개를 열고 닫음(보내기 0)");
    assert_eq!(fetch::transports_created(), 0, "운영 전송자(요청하는 쪽)는 만들지 않았다");
    assert!(fetch::PHASE_SUM_MS <= 15_000);
}
