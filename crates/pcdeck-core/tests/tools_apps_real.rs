//! R12-T3 기본 앱 — **실제 뒷단 읽기 1회**(이 PC 의 지금 사용자 패키지를 열거만 한다). 제거·Store 열기 0: 이 시험은 `packages`·
//! `running_package_full_names`·`list` 만 부른다(`list` 는 제거 함수를 부르지 않는다). DB 는 시험 임시 폴더의 새 DB(사용자의 DB 아님 — RG5).
//! 출력은 **개수만**(전체·목록 조건 통과·서명 종류 분포·실행 중 패키지 수·크기를 읽은 수·걸린 시간) — 앱 이름·패밀리 이름·경로는 찍지
//! 않는다. `--nocapture` 로 줄을 볼 수 있다.

mod common;

use pcdeck_core::tools::apps::AppsService;
use pcdeck_core::tools::apps::backend::AppsBackend;
use pcdeck_core::tools::apps::backend_win::WinAppsBackend;
use pcdeck_core::tools::apps::model::eligible;
use std::collections::BTreeMap;

#[test]
fn real_backend_enumeration_reads_only_and_prints_counts() {
    let started = std::time::Instant::now();
    let all = WinAppsBackend.packages().expect("FindPackagesForUser(\"\") 열거");
    let took_enum = started.elapsed();
    let mut by_sig: BTreeMap<&str, usize> = BTreeMap::new();
    for p in &all {
        *by_sig.entry(p.signature.code()).or_default() += 1;
    }
    let framework = all.iter().filter(|p| p.is_framework).count();
    let resource = all.iter().filter(|p| p.is_resource).count();
    let bundle = all.iter().filter(|p| p.is_bundle).count();
    let listed = all.iter().filter(|p| eligible(p)).count();
    let running = WinAppsBackend.running_package_full_names().expect("프로세스 열거");
    println!(
        "apps-real total={} eligible={listed} framework={framework} resource={resource} bundle={bundle} signature={by_sig:?} running_packaged_processes={} enum_ms={}",
        all.len(),
        running.len(),
        took_enum.as_millis()
    );
    // 목록 전체(크기·실행 중·기록 대조 포함) — 시험 DB 에서
    let db = common::open_test_db("apps-real");
    let svc = AppsService::new(WinAppsBackend);
    let t = std::time::Instant::now();
    let v = svc.list(db.conn(), pcdeck_core::now_ms()).expect("목록");
    let took_list = t.elapsed();
    let sized = v.apps.iter().filter(|(_, a)| a.size_bytes.is_some()).count();
    let running_listed = v.apps.iter().filter(|(_, a)| a.running).count();
    println!(
        "apps-real list apps={} sized={sized} running={running_listed} running_checked={} removed={} list_ms={}",
        v.apps.len(),
        v.running_checked,
        v.removed.len(),
        took_list.as_millis()
    );
    assert_eq!(v.apps.len(), listed, "목록 = 목록 조건 통과 수");
    // 재설치 확인 목록(S-14 통과 앱)에 있으면 주의, 없으면 위험 I — 그 밖의 등급은 없다
    assert!(
        v.apps.iter().all(|(_, a)| if a.verified.is_some() { !a.grade.is_risk() } else { a.grade.is_risk() }),
        "확인 앱 = 주의, 미확인 앱 = 위험 I"
    );
    assert!(all.iter().filter(|p| eligible(p)).all(|p| p.signature.code() == "store"), "D-3: Store 서명만");
    let ids: std::collections::BTreeSet<&String> = v.apps.iter().map(|(id, _)| id).collect();
    assert_eq!(ids.len(), v.apps.len(), "식별자 중복 없음");
    let rows: i64 = db.conn().query_row("SELECT count(*) FROM setting_changes", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 0, "열거는 기록을 만들지 않는다");
}
