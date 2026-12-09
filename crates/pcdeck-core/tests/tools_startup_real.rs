//! R12-T1 시작 프로그램 — **실제 뒷단 읽기 1회**(이 PC 의 실제 레지스트리·시작 폴더를 열거만 한다). 쓰기 0: `list` 는 쓰기 함수를
//! 부르지 않고, 이 시험은 DB 도 열지 않는다(RG5 — 실제 시작 항목·레지스트리를 바꾸지 않는다). 출력은 **개수만**(자리별 개수·잠김·스위치·
//! 형식 모름) — 이름·명령줄·게시자·경로는 찍지 않는다(배포본·로그에 사용자 값이 남지 않게). `--nocapture` 로 줄을 볼 수 있다.

use pcdeck_core::tools::startup::StartupService;
use pcdeck_core::tools::startup::backend_win::WinStartupBackend;
use pcdeck_core::tools::startup::model::State;

#[test]
fn real_backend_enumeration_reads_only_and_prints_counts() {
    let svc = StartupService::new(WinStartupBackend);
    let before = std::time::Instant::now();
    let v = svc.list(pcdeck_core::now_ms()).unwrap();
    let took = before.elapsed();
    for s in &v.sources {
        println!("startup-real location={} available={} reason={} count={}", s.location.code(), s.available, s.reason.unwrap_or("-"), s.count);
    }
    let locked = v.items.iter().filter(|(_, e)| e.verdict.is_protected()).count();
    let switchable = v.items.iter().filter(|(_, e)| e.switchable()).count();
    let unknown = v.items.iter().filter(|(_, e)| e.state == State::Unknown).count();
    let off = v.items.iter().filter(|(_, e)| e.state == State::Off).count();
    let remote = v.items.iter().filter(|(_, e)| e.remote_target).count();
    let publisher = v.items.iter().filter(|(_, e)| e.publisher.is_some()).count();
    println!(
        "startup-real total={} locked={locked} switchable={switchable} off={off} state_unknown={unknown} publisher_known={publisher} remote_target={remote} took_ms={}",
        v.items.len(),
        took.as_millis()
    );
    assert_eq!(v.sources.len(), 9, "자리 9곳 모두 시도");
    assert!(v.sources.iter().filter(|s| !s.location.is_folder()).all(|s| s.available || s.reason == Some("read_failed")));
    assert_eq!(v.items.iter().map(|(id, _)| id.clone()).collect::<std::collections::BTreeSet<_>>().len(), v.items.len(), "식별자 중복 없음");
}
