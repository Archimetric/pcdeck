//! R12-T2 예약 작업 — **실제 뒷단 읽기 1회**(이 PC 의 지금 사용자 권한으로 보이는 작업을 열거만 한다). 실행·중지·켜기·끄기·삭제·등록 0:
//! 이 시험은 `enumerate`·`list` 만 부른다(`list` 는 바꾸는 함수를 부르지 않는다). DB 는 시험 임시 폴더의 새 DB(사용자의 DB 아님 — RG5).
//! 출력은 **개수만**(전체·내 작업·버튼·숨김·잠금 이유 분포·삭제 가능·다른 계정·열지 못한 폴더·걸린 시간) — 작업 이름·폴더·경로·명령줄은
//! 찍지 않는다. `--nocapture` 로 줄을 볼 수 있다.

mod common;

use pcdeck_core::tools::tasks::TasksService;
use pcdeck_core::tools::tasks::backend::TasksBackend;
use pcdeck_core::tools::tasks::backend_win::WinTasksBackend;
use pcdeck_core::tools::tasks::model::Owner;
use std::collections::BTreeMap;

#[test]
fn real_backend_enumeration_reads_only_and_prints_counts() {
    let guard = common::fresh_guard("tasks-real");
    let env = pcdeck_core::home::MapEnv::default().with("PCDECK_HOME", guard.path().as_os_str());
    let home = pcdeck_core::home::DataHome::resolve(pcdeck_core::home::RunMode::Test, &env, pcdeck_core::home::ProtectedRoots::from_os().unwrap()).unwrap();
    let db = pcdeck_core::db::Database::open(&home, "0.1.0-test", 1_000).unwrap();
    let backend = WinTasksBackend::new();
    let names = backend.my_names();
    println!("tasks-real my_name_forms={} sid_check_self={:?}", names.len(), backend.sid_matches_me("S-1-5-18"));
    let svc = TasksService::new(backend, home.tasks_vault_dir());
    let t = std::time::Instant::now();
    let v = svc.list(db.conn(), pcdeck_core::now_ms()).expect("열거");
    let took = t.elapsed();
    let mut owner: BTreeMap<&str, usize> = BTreeMap::new();
    let mut locked: BTreeMap<&str, usize> = BTreeMap::new();
    let mut view_only: BTreeMap<&str, usize> = BTreeMap::new();
    let mut delete_block: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, e) in &v.tasks {
        let o = match e.verdict.owner {
            Owner::Mine => "mine",
            Owner::OtherAccount => "other_account",
            Owner::Group => "group",
            Owner::Unknown => "unknown",
        };
        *owner.entry(o).or_default() += 1;
        if let Some(r) = e.verdict.locked() {
            *locked.entry(r.code()).or_default() += 1;
        }
        if let Some(w) = e.verdict.view_only {
            *view_only.entry(w.code()).or_default() += 1;
        }
        if let Some(b) = e.verdict.delete_block {
            *delete_block.entry(b.code()).or_default() += 1;
        }
    }
    let hidden = v.tasks.iter().filter(|(_, e)| e.task.def.as_ref().is_some_and(|d| d.hidden)).count();
    let unreadable = v.tasks.iter().filter(|(_, e)| e.task.def.is_none()).count();
    let actionable = v.tasks.iter().filter(|(_, e)| e.verdict.actionable()).count();
    let deletable = v.tasks.iter().filter(|(_, e)| e.verdict.delete_allowed()).count();
    let microsoft = v.tasks.iter().filter(|(_, e)| pcdeck_core::tools::tasks::model::is_microsoft_path(&e.task.path)).count();
    println!(
        "tasks-real total={} microsoft_folder={microsoft} hidden={hidden} unreadable={unreadable} actionable={actionable} delete_allowed={deletable} \
         truncated={} folders_failed={} list_ms={}",
        v.tasks.len(),
        v.truncated,
        v.folders_failed,
        took.as_millis()
    );
    println!("tasks-real owner={owner:?} locked={locked:?} view_only={view_only:?} delete_block={delete_block:?}");
    assert!(!v.tasks.is_empty(), "Windows 에는 기본 작업이 있다");
    assert!(microsoft > 0, "\\Microsoft\\ 아래 작업이 보인다");
    assert!(
        v.tasks.iter().filter(|(_, e)| pcdeck_core::tools::tasks::model::is_microsoft_path(&e.task.path)).all(|(_, e)| !e.verdict.actionable()),
        "D-4 ③: Windows 기본 작업은 버튼 없음"
    );
    let ids: std::collections::BTreeSet<&String> = v.tasks.iter().map(|(id, _)| id).collect();
    assert_eq!(ids.len(), v.tasks.len(), "식별자 중복 없음");
    let rows: i64 = db.conn().query_row("SELECT count(*) FROM setting_changes", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 0, "열거는 기록을 만들지 않는다");
    assert_eq!(svc.vault().count(), 0, "열거는 보관 파일을 만들지 않는다");
}
