//! R9-T1 엔진 — AC-71(사용자 몫 레지스트리 동작 부분)·AC-76(왕복 바이트 일치)·AC-78(쓰기 성공·값 그대로 / Home 무시)·미리보기·상태·
//! BUSY·혼합 항목. 가짜 뒷단만 쓴다(RG5). DB 는 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더(끝나면 정리).

mod common;
mod winset_support;

use pcdeck_core::error::ErrorCode;
use pcdeck_core::winset::backend::{Backend, Edition, RegValue};
use pcdeck_core::winset::status::State;
use pcdeck_core::winset::types::{ChangeResult, ChangeState, Scope};
use pcdeck_core::winset::{Blocked, Selection, store};
use winset_support::*;

/// AC-71(사용자 몫 레지스트리 종류): 적용하면 `setting_changes` 행(전 값·바꾼 값·결과)과 `setting_change` 기록이 있고, 되돌릴 수 있는
/// 행은 [되돌리기] 가 가능하다. 항목 키·값은 event detail 에 없다.
#[test]
fn ac71_apply_leaves_change_rows_and_one_setting_change_event() {
    let db = common::open_test_db("winset-ac71");
    let (e, fake) = engine();
    fake.put(&LOC_CAUTION, Some(RegValue::Sz("Light".to_owned())));
    let out = e.apply(db.conn(), &apply_req(vec![sel("fake.safe", "on"), sel("fake.caution", "on")]), 10).unwrap();
    assert_eq!(out.counts.ok_count, 2);
    assert!(out.rows.iter().all(|r| r.result == ChangeResult::Ok && r.state == ChangeState::Applied));
    let rows = store::recent_changes(db.conn(), 10).unwrap();
    let safe = rows.iter().find(|r| r.catalog_key == "fake.safe").unwrap();
    assert_eq!(safe.before_json.as_deref(), Some(r#"{"absent":true}"#));
    assert_eq!(safe.after_json, r#"{"dword":1}"#);
    assert_eq!(safe.verified_json.as_deref(), Some(r#"{"dword":1}"#));
    let caution = rows.iter().find(|r| r.catalog_key == "fake.caution").unwrap();
    assert_eq!(caution.before_json.as_deref(), Some(r#"{"sz":"Light"}"#));
    assert_eq!(fake.peek(&LOC_SAFE), Some(RegValue::Dword(1)));

    let (n, detail): (i64, String) = db
        .conn()
        .query_row("SELECT count(*), max(detail_json) FROM event_log WHERE kind = 'setting_change' AND actor = 'user'", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(n, 1, "묶음당 1행");
    assert!(detail.contains(&format!("\"batch_id\":{}", out.batch_id)) && detail.contains("\"ok_count\":2"), "{detail}");
    assert!(!detail.contains("fake.") && !detail.contains("Light"), "항목 키·값은 detail 에 없다: {detail}");
    let finished = count(db.conn(), &format!("SELECT count(*) FROM change_batches WHERE id = {} AND finished_at_ms = 10", out.batch_id));
    assert_eq!(finished, 1);

    let ids = store::revertible_ids(db.conn()).unwrap();
    assert_eq!(ids.len(), 2, "되돌릴 수 있는 행 2개");
}

/// AC-76: 되돌릴 수 있는 카탈로그 동작 전부(가짜 카탈로그 덤프에서 생성) × 시작 값 3종(없음·다른 값·같은 값) — 적용 → 되돌리기
/// 왕복 뒤 값이 전 값과 바이트 일치(값이 없던 자리는 다시 없음). 위험 되돌리기는 토큰을 거친다.
#[test]
fn ac76_every_reversible_direction_round_trips_exactly() {
    let db = common::open_test_db("winset-ac76");
    let mut checked = 0;
    for item in FAKE {
        for d in item.directions.iter().filter(|d| !d.irreversible) {
            let user_actions = item.actions_of(Scope::User);
            let loc = match user_actions[0].target {
                pcdeck_core::winset::catalog::Target::Registry(l) => l,
                _ => unreachable!(),
            };
            let starts: [Option<RegValue>; 3] = match item.value {
                pcdeck_core::winset::catalog::ValueSpec::Enum { .. } => {
                    [None, Some(RegValue::Sz("Light".to_owned())), Some(RegValue::Sz("Dark".to_owned()))]
                }
                _ => [None, Some(RegValue::Dword(7)), Some(RegValue::Dword(1))],
            };
            for start in starts {
                let (e, fake) = engine();
                fake.put(&loc, start.clone());
                let number = (d.name == "set").then_some(35);
                let mut req = apply_req(vec![Selection { key: item.key.to_owned(), direction: d.name.to_owned(), number }]);
                if d.grade == pcdeck_core::winset::types::Grade::Risk {
                    req.confirm_token = Some(e.confirm_risk(&[pick(item.key, d.name)], 1).unwrap());
                }
                let out = e.apply(db.conn(), &req, 1).unwrap();
                let user_row = out.rows.iter().find(|r| r.scope == Scope::User).unwrap();
                assert_eq!(user_row.result, ChangeResult::Ok, "{}:{} 적용", item.key, d.name);
                let mut rr = revert_req(vec![user_row.change_id]);
                let rdir = item.direction(d.revert.unwrap()).unwrap();
                if rdir.grade == pcdeck_core::winset::types::Grade::Risk {
                    rr.confirm_token = Some(e.confirm_risk(&[pick(item.key, rdir.name)], 2).unwrap());
                }
                let back = e.revert(db.conn(), &rr, 2).unwrap();
                assert_eq!(back.counts.ok_count, back.rows.iter().filter(|r| r.scope == Scope::User).count() as i64);
                assert_eq!(fake.peek(&loc), start, "{}:{} 시작 {:?} — 왕복 뒤 바이트 일치", item.key, d.name, start);
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 3 * (2 + 2 + 2 + 2 + 1), "가짜 카탈로그의 되돌릴 수 있는 방향 전부 × 3");
}

fn pick(key: &str, direction: &str) -> pcdeck_core::winset::confirm::RiskPick {
    pcdeck_core::winset::confirm::RiskPick { key: key.to_owned(), direction: direction.to_owned() }
}

/// AC-78: 가짜 뒷단이 "쓰기 성공, 값 그대로" → `not_applied`, 성공 수 0, `state='not_applied'`. Home 판 흉내(무시 조건) →
/// `unsupported_here`, 쓰기 0. GR17 질의: `result='ok'` 인데 다시 읽은 값 ≠ 바꾼 값인 행 0.
#[test]
fn ac78_write_success_but_unchanged_is_never_ok() {
    let db = common::open_test_db("winset-ac78");
    let (e, fake) = engine();
    fake.no_effect("SafeValue");
    let out = e.apply(db.conn(), &apply_req(vec![sel("fake.safe", "on")]), 5).unwrap();
    assert_eq!(out.counts.ok_count, 0);
    assert_eq!(out.counts.not_applied_count, 1);
    assert_eq!((out.rows[0].result, out.rows[0].state), (ChangeResult::NotApplied, ChangeState::NotApplied));
    assert_eq!(fake.writes().len(), 1, "쓰기는 호출됐다(성공 응답)");
    let row = store::load_change(db.conn(), out.rows[0].change_id).unwrap().unwrap();
    assert_eq!(row.verified_json.as_deref(), Some(r#"{"absent":true}"#), "다시 읽은 값이 남는다");
    let level: String = db.conn().query_row("SELECT level FROM event_log WHERE kind = 'setting_change'", [], |r| r.get(0)).unwrap();
    assert_eq!(level, "warn", "적용 안 됨이 있으면 warn");

    fake.clear_faults();
    let mut sys = e.backend().system_info();
    sys.edition = Edition::Home;
    fake.set_system(sys);
    let before = fake.writes().len();
    let out = e.apply(db.conn(), &apply_req(vec![sel("fake.caution", "on")]), 6).unwrap();
    assert_eq!(out.rows[0].result, ChangeResult::UnsupportedHere);
    assert_eq!(out.rows[0].error_code.as_deref(), Some("UNSUPPORTED_HERE"));
    assert_eq!(out.counts.ok_count, 0);
    assert_eq!(fake.writes().len(), before, "무시되는 판에서는 쓰지 않는다");

    let gr17 = count(db.conn(), "SELECT count(*) FROM setting_changes WHERE result = 'ok' AND (verified_json IS NULL OR verified_json <> after_json)");
    assert_eq!(gr17, 0);
}

/// 쓰기 실패(OS 오류) → `failed`·OS 오류 번호, 읽기 실패 → 실행하지 않고 `failed`(되돌릴 값 없이 바꾸지 않음).
#[test]
fn write_and_read_failures_are_recorded_without_paths() {
    let db = common::open_test_db("winset-fail");
    let (e, fake) = engine();
    fake.fail_set("SafeValue", 5);
    let out = e.apply(db.conn(), &apply_req(vec![sel("fake.safe", "on")]), 1).unwrap();
    assert_eq!((out.rows[0].result, out.rows[0].error_code.as_deref()), (ChangeResult::Failed, Some("5")));
    fake.clear_faults();
    fake.fail_read("Theme", 1018);
    let out = e.apply(db.conn(), &apply_req(vec![sel("fake.caution", "on")]), 2).unwrap();
    assert_eq!((out.rows[0].result, out.rows[0].error_code.as_deref()), (ChangeResult::Failed, Some("1018")));
    assert!(fake.writes().iter().all(|w| !format!("{w:?}").contains("Theme")), "읽기 실패 행은 쓰지 않는다");
}

/// 지금 값이 카탈로그 밖 문자열(예: 경로)이면 기록하지 않고 바꾸지도 않는다(F-24.18 — 되돌릴 값을 안전하게 남길 수 없음).
#[test]
fn unrecordable_current_value_blocks_the_row() {
    let db = common::open_test_db("winset-unrec");
    let (e, fake) = engine();
    fake.put(&LOC_CAUTION, Some(RegValue::Sz("C:\\Users\\someone\\x".to_owned())));
    let p = e.preview(&[sel("fake.caution", "on")]).unwrap();
    assert_eq!(p.items[0].rows[0].blocked, Some(Blocked::BeforeUnrecordable));
    assert_eq!(p.items[0].rows[0].current_json, None);
    let out = e.apply(db.conn(), &apply_req(vec![sel("fake.caution", "on")]), 1).unwrap();
    assert_eq!(out.rows[0].result, ChangeResult::UnsupportedHere);
    assert!(fake.writes().is_empty());
    assert_eq!(count(db.conn(), "SELECT count(*) FROM setting_changes WHERE before_json IS NOT NULL"), 0);
}

/// 혼합 항목: 사용자 몫만 실행, PC 전체 몫 행은 `skipped`·`ELEVATION_REQUIRED`, HKLM 쓰기 0, 묶음 `needs_elevation=0`.
#[test]
fn mixed_item_runs_only_the_user_part() {
    let db = common::open_test_db("winset-mixed");
    let (e, fake) = engine();
    let out = e.apply(db.conn(), &apply_req(vec![sel("fake.mixed", "on")]), 1).unwrap();
    assert_eq!(out.rows.len(), 2, "몫마다 1행");
    let user = out.rows.iter().find(|r| r.scope == Scope::User).unwrap();
    let machine = out.rows.iter().find(|r| r.scope == Scope::Machine).unwrap();
    assert_eq!(user.result, ChangeResult::Ok);
    assert_eq!((machine.result, machine.error_code.as_deref()), (ChangeResult::Skipped, Some("ELEVATION_REQUIRED")));
    assert!(fake.writes().iter().all(|w| !format!("{w:?}").contains("MixMachine")));
    assert_eq!(count(db.conn(), "SELECT count(*) FROM change_batches WHERE needs_elevation = 0 AND elevation_result = 'not_needed'"), 1);
    let st = e.statuses(&["fake.mixed"]).unwrap();
    assert_eq!(st[0].state, State::Applied);
    assert!(st[0].machine_unread);
}

/// 상태 다섯 가지 중 R9 가 만드는 것(적용됨·안 됨·이 PC 에서 적용 안 됨·읽지 못함) + 미리보기 내용(F-24.4).
#[test]
fn statuses_and_preview() {
    let (e, fake) = engine();
    let st = e.statuses(&["fake.safe"]).unwrap();
    assert_eq!((st[0].state, st[0].current_direction), (State::NotApplied, Some("off")));
    fake.put(&LOC_SAFE, Some(RegValue::Dword(1)));
    assert_eq!(e.statuses(&["fake.safe"]).unwrap()[0].state, State::Applied);
    fake.fail_read("SafeValue", 5);
    assert_eq!(e.statuses(&["fake.safe"]).unwrap()[0].state, State::Unreadable);
    let mut sys = e.backend().system_info();
    sys.edition = Edition::Home;
    fake.set_system(sys);
    assert_eq!(e.statuses(&["fake.caution"]).unwrap()[0].state, State::UnsupportedHere);
    assert_eq!(e.statuses(&[]).unwrap().len(), FAKE.len());
    assert_eq!(e.statuses(&["nope"]).unwrap_err().code, ErrorCode::InvalidRequest);

    fake.clear_faults();
    let p = e.preview(&[sel("fake.risk", "wipe"), sel("fake.safe", "off")]).unwrap();
    assert!(p.has_irreversible);
    assert_eq!(p.risk_picks, vec![pick("fake.risk", "wipe")]);
    let wipe = &p.items[0];
    assert_eq!((wipe.warn_key, wipe.revert_key), (Some("warn.fake.risk.wipe"), None), "되돌릴 수 없으면 되돌리는 법 키 없음");
    assert_eq!(p.items[1].rows[0].current_json.as_deref(), Some(r#"{"dword":1}"#));
    assert_eq!(p.items[1].rows[0].target_json, r#"{"absent":true}"#);
    assert_eq!(p.items[1].evidence_title, EVIDENCE.title);
    assert!(fake.writes().is_empty(), "미리보기는 쓰지 않는다");
}

/// 숫자 항목: 허용 값은 DWORD 로, 범위·단위 밖은 `INVALID_REQUEST`.
#[test]
fn number_item_values_are_checked() {
    let db = common::open_test_db("winset-number");
    let (e, fake) = engine();
    let mk = |n: Option<i64>| apply_req(vec![Selection { key: "fake.number".to_owned(), direction: "set".to_owned(), number: n }]);
    for bad in [None, Some(-5), Some(105), Some(7)] {
        assert_eq!(e.apply(db.conn(), &mk(bad), 1).unwrap_err().code, ErrorCode::InvalidRequest, "{bad:?}");
    }
    assert_eq!(e.apply(db.conn(), &mk(Some(40)), 1).unwrap().counts.ok_count, 1);
    assert_eq!(fake.peek(&LOC_NUMBER), Some(RegValue::Dword(40)));
    let not_number = apply_req(vec![Selection { key: "fake.safe".to_owned(), direction: "on".to_owned(), number: Some(1) }]);
    assert_eq!(e.apply(db.conn(), &not_number, 1).unwrap_err().code, ErrorCode::InvalidRequest);
}

/// F-24.16: 한 묶음이 도는 동안 다른 적용·되돌리기·재확정은 `BUSY`. 잠금은 풀린다.
#[test]
fn busy_while_locked_and_released_after() {
    let db = common::open_test_db("winset-busy");
    let (e, _fake) = engine();
    let guard = e.try_lock().unwrap();
    assert_eq!(e.apply(db.conn(), &apply_req(vec![sel("fake.safe", "on")]), 1).unwrap_err().code, ErrorCode::Busy);
    assert_eq!(e.revert(db.conn(), &revert_req(vec![1]), 1).unwrap_err().code, ErrorCode::InvalidRequest, "검사가 잠금보다 먼저");
    assert_eq!(e.recover_pending(db.conn(), 1).unwrap_err().code, ErrorCode::Busy);
    assert!(e.is_busy());
    drop(guard);
    assert!(!e.is_busy());
    assert!(e.apply(db.conn(), &apply_req(vec![sel("fake.safe", "on")]), 1).is_ok());
    assert!(!e.is_busy());
    assert_eq!(count(db.conn(), "SELECT count(*) FROM change_batches"), 1, "BUSY 거부는 아무것도 쓰지 않는다");
}

/// [완료로 표시](차단 래치 탈출구): `revert_failed` → `reverted`. 다른 상태에는 거부.
#[test]
fn revert_failed_has_both_exits() {
    let db = common::open_test_db("winset-exit");
    let (e, fake) = engine();
    let out = e.apply(db.conn(), &apply_req(vec![sel("fake.safe", "on")]), 1).unwrap();
    let id = out.rows[0].change_id;
    assert_eq!(e.mark_revert_done(db.conn(), id, 2).unwrap_err().code, ErrorCode::InvalidRequest);
    fake.fail_set("SafeValue", 5);
    let r = e.revert(db.conn(), &revert_req(vec![id]), 3).unwrap();
    assert_eq!(r.rows[0].result, ChangeResult::Failed);
    assert_eq!(store::load_change(db.conn(), id).unwrap().unwrap().state, ChangeState::RevertFailed);
    // 탈출구 1: 다시 시도
    fake.clear_faults();
    assert_eq!(e.revert(db.conn(), &revert_req(vec![id]), 4).unwrap().counts.ok_count, 1);
    assert_eq!(store::load_change(db.conn(), id).unwrap().unwrap().state, ChangeState::Reverted);
    // 탈출구 2: 완료로 표시
    let out = e.apply(db.conn(), &apply_req(vec![sel("fake.safe", "on")]), 5).unwrap();
    let id2 = out.rows[0].change_id;
    fake.fail_set("SafeValue", 5);
    e.revert(db.conn(), &revert_req(vec![id2]), 6).unwrap();
    e.mark_revert_done(db.conn(), id2, 7).unwrap();
    let row = store::load_change(db.conn(), id2).unwrap().unwrap();
    assert_eq!((row.state, row.reverted_at_ms), (ChangeState::Reverted, Some(7)));
}
