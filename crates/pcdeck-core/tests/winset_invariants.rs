//! R9-T1 불변식 반증 시험 (SPEC-R9 §2 1~7) + AC-74 ②~⑥ 의 코어 부분. 가짜 뒷단만(RG5).

mod common;
mod winset_support;

use pcdeck_core::error::ErrorCode;
use pcdeck_core::winset::backend::RegValue;
use pcdeck_core::winset::confirm::RiskPick;
use pcdeck_core::winset::store;
use pcdeck_core::winset::types::{ChangeResult, ChangeState};
use std::panic::{AssertUnwindSafe, catch_unwind};
use winset_support::*;

fn pick(key: &str, direction: &str) -> RiskPick {
    RiskPick { key: key.to_owned(), direction: direction.to_owned() }
}

fn rows_and_writes(db: &pcdeck_core::db::Database, fake: &pcdeck_core::winset::backend_fake::FakeBackend) -> (i64, i64, usize) {
    (count(db.conn(), "SELECT count(*) FROM change_batches"), count(db.conn(), "SELECT count(*) FROM setting_changes"), fake.writes().len())
}

/// 불변식 1 · AC-74 ③④: 토큰 없음·옛(쓴) 토큰·만료·다른 묶음의 토큰 → `RISK_NOT_CONFIRMED`, 묶음·행·쓰기 0.
/// (④ 되돌려짐 알림의 [다시 적용] 은 경고 창을 다시 띄운다 = 쓴 토큰은 다시 쓸 수 없다.)
#[test]
fn inv1_risk_never_runs_without_a_valid_token() {
    let db = common::open_test_db("winset-inv1");
    let (e, fake) = engine();
    let req = |t: Option<String>| {
        let mut r = apply_req(vec![sel("fake.risk", "on"), sel("fake.safe", "on")]);
        r.confirm_token = t;
        r
    };
    assert_eq!(e.apply(db.conn(), &req(None), 1).unwrap_err().code, ErrorCode::RiskNotConfirmed);
    let used = e.confirm_risk(&[pick("fake.risk", "on")], 1).unwrap();
    assert!(e.apply(db.conn(), &req(Some(used.clone())), 1).is_ok(), "유효한 토큰이면 실행");
    let after_ok = rows_and_writes(&db, &fake);
    assert_eq!(e.apply(db.conn(), &req(Some(used)), 2).unwrap_err().code, ErrorCode::RiskNotConfirmed, "1회용");
    let expired = e.confirm_risk(&[pick("fake.risk", "on")], 0).unwrap();
    assert_eq!(e.apply(db.conn(), &req(Some(expired)), 5 * 60 * 1000 + 1).unwrap_err().code, ErrorCode::RiskNotConfirmed);
    let other = e.confirm_risk(&[pick("fake.risk", "wipe")], 3).unwrap();
    assert_eq!(e.apply(db.conn(), &req(Some(other)), 3).unwrap_err().code, ErrorCode::RiskNotConfirmed, "다른 묶음");
    assert_eq!(rows_and_writes(&db, &fake), after_ok, "거부된 요청은 아무것도 쓰지 않는다(안전 항목 포함)");
    assert_eq!(e.confirm_risk(&[pick("fake.safe", "on")], 1).unwrap_err().code, ErrorCode::InvalidRequest, "위험 아닌 방향엔 토큰 없음");

    // 되돌리는 방향이 위험(off 의 되돌리기 = on)이면 되돌리기도 토큰이 필요하다
    let out = e.apply(db.conn(), &apply_req(vec![sel("fake.risk", "off")]), 4).unwrap();
    let id = out.rows[0].change_id;
    assert_eq!(e.revert(db.conn(), &revert_req(vec![id]), 5).unwrap_err().code, ErrorCode::RiskNotConfirmed);
    assert_eq!(store::load_change(db.conn(), id).unwrap().unwrap().state, ChangeState::Applied);
}

/// AC-74 ②: 안전 2개 + 위험 1개, 경고 창에서 위험 체크 해제 → 안전 2개만 적용, 위험은 `skipped`(토큰 없이), 그 값은 안 바뀜.
#[test]
fn ac74_2_excluded_risk_is_skipped_and_the_rest_applies() {
    let db = common::open_test_db("winset-ac74-2");
    let (e, fake) = engine();
    fake.put(&LOC_RISK, Some(RegValue::Dword(1)));
    let mut r = apply_req(vec![sel("fake.safe", "on"), sel("fake.caution", "on"), sel("fake.risk", "wipe")]);
    r.excluded_risk = vec!["fake.risk".to_owned()];
    let out = e.apply(db.conn(), &r, 1).unwrap();
    assert_eq!(out.counts.ok_count, 2);
    let risk = out.rows.iter().find(|x| x.key == "fake.risk").unwrap();
    assert_eq!((risk.result, risk.error_code.as_deref()), (ChangeResult::Skipped, None));
    assert_eq!(fake.peek(&LOC_RISK), Some(RegValue::Dword(1)), "뺀 위험 항목은 바뀌지 않는다");
    let warned: i64 = db.conn().query_row("SELECT warned FROM setting_changes WHERE id = ?1", [risk.change_id], |x| x.get(0)).unwrap();
    assert_eq!(warned, 0);
    // 뺀 목록에 위험이 아닌 항목·요청 밖 항목 → INVALID_REQUEST
    let mut bad = apply_req(vec![sel("fake.safe", "on")]);
    bad.excluded_risk = vec!["fake.safe".to_owned()];
    assert_eq!(e.apply(db.conn(), &bad, 2).unwrap_err().code, ErrorCode::InvalidRequest);
}

/// 불변식 1(DB 겹) · 2 · 6 · AC-74 ⑤(DB 쪽 — AC-109 둘째 절반): CHECK 가 직접 INSERT 를 거부한다.
#[test]
fn inv1_inv2_inv6_db_checks_refuse_direct_inserts() {
    let db = common::open_test_db("winset-check");
    let c = db.conn();
    assert!(
        c.execute("INSERT INTO change_batches (started_at_ms, origin, actor, needs_elevation, elevation_result, catalog_version, app_version) VALUES (1, 'apply', 'remote', 0, 'not_needed', 1, 't')", []).is_err(),
        "actor='remote' 거부"
    );
    for actor in ["auto", "system"] {
        let sql = format!("INSERT INTO change_batches (started_at_ms, origin, actor, needs_elevation, elevation_result, catalog_version, app_version) VALUES (1, 'apply', '{actor}', 0, 'not_needed', 1, 't')");
        assert!(c.execute(&sql, []).is_err(), "actor={actor} 거부");
    }
    c.execute("INSERT INTO change_batches (started_at_ms, origin, needs_elevation, elevation_result, catalog_version, app_version) VALUES (1, 'apply', 0, 'not_needed', 1, 't')", []).unwrap();
    let ins = |grade: &str, warned: i64, result: &str, verified: Option<&str>| {
        c.execute(
            "INSERT INTO setting_changes (batch_id, catalog_key, catalog_version, direction, scope, grade, risk_reasons, warned, after_json, verified_json, result) \
             VALUES (1, 'fake.risk', 1, 'on', 'user', ?1, CASE WHEN ?1 = 'risk' THEN 'S' END, ?2, '{\"dword\":0}', ?3, ?4)",
            rusqlite::params![grade, warned, verified, result],
        )
    };
    for r in ["ok", "failed", "not_applied", "unsupported_here"] {
        assert!(ins("risk", 0, r, Some("{\"dword\":0}")).is_err(), "경고 없는 위험 {r} 거부");
    }
    assert!(ins("risk", 0, "skipped", None).is_ok() && ins("risk", 0, "pending", None).is_ok());
    assert!(ins("safe", 0, "ok", None).is_err(), "다시 읽지 않은 ok 거부");
    assert!(ins("safe", 0, "ok", Some("{\"dword\":0}")).is_ok());
}

/// 불변식 3 · F-24.8: 엔진 도중 중단(가짜 뒷단의 쓰기 패닉) → `pending` 이 남고 잠금은 풀린다 → 다음 시작의 재확정이 실제 값으로
/// `ok`/`not_applied` 를 정하고 묶음을 닫는다. 영구 `pending`·영구 BUSY 0.
#[test]
fn inv3_interrupted_batch_is_settled_on_next_start() {
    let db = common::open_test_db("winset-inv3");
    let (e, fake) = engine();
    fake.put(&LOC_CAUTION, Some(RegValue::Sz("Light".to_owned())));
    fake.panic_on_write(2); // 첫 행(safe)은 쓰고, 둘째 행(caution) 쓰기 전에 중단
    let r = catch_unwind(AssertUnwindSafe(|| e.apply(db.conn(), &apply_req(vec![sel("fake.safe", "on"), sel("fake.caution", "on")]), 1)));
    assert!(r.is_err(), "중단 주입");
    assert!(!e.is_busy(), "중단 뒤 잠금이 풀린다");
    assert_eq!(count(db.conn(), "SELECT count(*) FROM setting_changes WHERE result = 'pending'"), 1, "둘째 행만 pending");
    assert_eq!(count(db.conn(), "SELECT count(*) FROM change_batches WHERE finished_at_ms IS NULL"), 1);

    // 새 프로세스 흉내: 새 엔진(같은 레지스트리), 재확정
    let e2 = pcdeck_core::winset::Engine::with_catalog(fake.clone(), FAKE, 1).unwrap();
    let rep = e2.recover_pending(db.conn(), 9).unwrap();
    assert_eq!((rep.not_applied, rep.batches_closed), (1, 1));
    assert_eq!(count(db.conn(), "SELECT count(*) FROM setting_changes WHERE result = 'pending' OR state = 'pending'"), 0);
    assert_eq!(count(db.conn(), "SELECT count(*) FROM change_batches WHERE finished_at_ms IS NULL"), 0);
    assert_eq!(count(db.conn(), "SELECT count(*) FROM event_log WHERE kind = 'setting_change'"), 1, "재확정이 묶음을 닫으며 남김");

    // 값이 실제로 바뀐 뒤 중단된 경우 → ok
    fake.panic_on_write(1);
    let _ = catch_unwind(AssertUnwindSafe(|| e2.apply(db.conn(), &apply_req(vec![sel("fake.number", "set")].into_iter().map(|mut s| { s.number = Some(10); s }).collect()), 10)));
    fake.put(&LOC_NUMBER, Some(RegValue::Dword(10))); // 쓰기가 끝난 직후 죽었다고 흉내
    let rep = e2.recover_pending(db.conn(), 11).unwrap();
    assert_eq!(rep.ok, 1);
    let row = store::recent_changes(db.conn(), 1).unwrap().remove(0);
    assert_eq!((row.result, row.state, row.verified_json.as_deref()), (ChangeResult::Ok, ChangeState::Applied, Some(r#"{"dword":10}"#)));

    // 읽지 못하면 not_applied + unknown_after_crash
    fake.panic_on_write(1);
    let _ = catch_unwind(AssertUnwindSafe(|| e2.apply(db.conn(), &apply_req(vec![sel("fake.safe", "off")]), 12)));
    fake.fail_read("SafeValue", 5);
    e2.recover_pending(db.conn(), 13).unwrap();
    let row = store::recent_changes(db.conn(), 1).unwrap().remove(0);
    assert_eq!((row.result, row.error_code.as_deref()), (ChangeResult::NotApplied, Some("unknown_after_crash")));
}

/// 불변식 3(되돌리기 쪽): 되돌리기 도중 중단 → 재확정이 새 행과 원래 행을 함께 확정한다.
#[test]
fn inv3_interrupted_revert_settles_both_rows() {
    let db = common::open_test_db("winset-inv3-revert");
    let (e, fake) = engine();
    let id = e.apply(db.conn(), &apply_req(vec![sel("fake.safe", "on")]), 1).unwrap().rows[0].change_id;
    fake.panic_on_write(1);
    let _ = catch_unwind(AssertUnwindSafe(|| e.revert(db.conn(), &revert_req(vec![id]), 2)));
    fake.put(&LOC_SAFE, None); // 지우기가 끝난 직후 죽었다
    e.recover_pending(db.conn(), 3).unwrap();
    let orig = store::load_change(db.conn(), id).unwrap().unwrap();
    assert_eq!((orig.state, orig.reverted_at_ms), (ChangeState::Reverted, Some(3)));
    let rev = store::recent_changes(db.conn(), 1).unwrap().remove(0);
    assert_eq!((rev.result, rev.state), (ChangeResult::Ok, ChangeState::Reverted));
}

/// 불변식 4 · K-87: 되돌리기는 새 묶음·새 행. 원래 행은 state·reverted_at_ms·revert_batch_id 말고 한 칸도 바뀌지 않는다.
#[test]
fn inv4_revert_never_overwrites_the_original_row() {
    let db = common::open_test_db("winset-inv4");
    let (e, fake) = engine();
    fake.put(&LOC_SAFE, Some(RegValue::Dword(9)));
    let out = e.apply(db.conn(), &apply_req(vec![sel("fake.safe", "off")]), 1).unwrap();
    let id = out.rows[0].change_id;
    let before = store::load_change(db.conn(), id).unwrap().unwrap();
    let back = e.revert(db.conn(), &revert_req(vec![id]), 2).unwrap();
    assert_ne!(back.batch_id, out.batch_id, "새 묶음");
    let after = store::load_change(db.conn(), id).unwrap().unwrap();
    assert_eq!((after.state, after.reverted_at_ms, after.revert_batch_id), (ChangeState::Reverted, Some(2), Some(back.batch_id)));
    let strip = |r: &store::ChangeRow| {
        let mut r = r.clone();
        r.state = ChangeState::Pending;
        r.reverted_at_ms = None;
        r.revert_batch_id = None;
        r
    };
    assert_eq!(strip(&before), strip(&after), "나머지 칸은 그대로");
    let new = store::load_change(db.conn(), back.rows[0].change_id).unwrap().unwrap();
    assert_eq!((new.direction.as_str(), new.after_json.as_str()), ("on", r#"{"dword":9}"#), "새 행 = 반대 방향, 바꿀 값 = 원래 전 값");
    assert_eq!(new.before_json.as_deref(), Some(r#"{"absent":true}"#), "새 행 전 값 = 되돌리기 직전 값");
    assert_eq!(count(db.conn(), "SELECT count(*) FROM change_batches WHERE origin = 'revert'"), 1);
    assert_eq!(e.revert(db.conn(), &revert_req(vec![id]), 3).unwrap_err().code, ErrorCode::InvalidRequest, "되돌린 행은 다시 못 되돌림");
    // 되돌릴 수 없는 행(wipe)과 되돌리기 행 자신도 거부
    let t = e.confirm_risk(&[pick("fake.risk", "wipe")], 4).unwrap();
    let mut w = apply_req(vec![sel("fake.risk", "wipe")]);
    w.confirm_token = Some(t);
    let wid = e.apply(db.conn(), &w, 4).unwrap().rows[0].change_id;
    assert_eq!(store::load_change(db.conn(), wid).unwrap().unwrap().state, ChangeState::Irreversible);
    assert_eq!(e.revert(db.conn(), &revert_req(vec![wid]), 5).unwrap_err().code, ErrorCode::InvalidRequest);
    assert_eq!(e.revert(db.conn(), &revert_req(vec![back.rows[0].change_id]), 5).unwrap_err().code, ErrorCode::InvalidRequest);
}

/// T6: DB 의 전 값이 카탈로그 형식 밖으로 바뀌어 있으면 되돌리기를 거부한다(경로 문자열을 쓰게 만들 수 없음).
#[test]
fn tampered_before_value_is_refused_on_revert() {
    let db = common::open_test_db("winset-t6");
    let (e, fake) = engine();
    let id = e.apply(db.conn(), &apply_req(vec![sel("fake.caution", "on")]), 1).unwrap().rows[0].change_id;
    db.conn().execute("UPDATE setting_changes SET before_json = '{\"sz\":\"C:\\\\evil\"}' WHERE id = ?1", [id]).unwrap();
    let writes = fake.writes().len();
    assert_eq!(e.revert(db.conn(), &revert_req(vec![id]), 2).unwrap_err().code, ErrorCode::InvalidRequest);
    assert_eq!(fake.writes().len(), writes);
}

/// 불변식 5: 카탈로그 밖 키·없는 방향·중복·빈 요청 → `INVALID_REQUEST`, 쓰기 0.
#[test]
fn inv5_out_of_catalog_requests_are_invalid() {
    let db = common::open_test_db("winset-inv5");
    let (e, fake) = engine();
    for r in [
        apply_req(vec![sel("privacy.not_in_catalog", "on")]),
        apply_req(vec![sel("fake.safe", "maybe")]),
        apply_req(vec![sel("fake.safe", "on"), sel("fake.safe", "off")]),
        apply_req(vec![]),
    ] {
        assert_eq!(e.apply(db.conn(), &r, 1).unwrap_err().code, ErrorCode::InvalidRequest);
    }
    assert_eq!(e.preview(&[sel("nope", "on")]).unwrap_err().code, ErrorCode::InvalidRequest);
    assert_eq!(e.revert(db.conn(), &revert_req(vec![424242]), 1).unwrap_err().code, ErrorCode::InvalidRequest);
    assert_eq!(rows_and_writes(&db, &fake), (0, 0, 0));
}

/// 불변식 7 · F-24.18: 여러 동작 뒤 변경 기록·이벤트에 경로·레지스트리 위치·계정 이름·기기 이름 0.
#[test]
fn inv7_change_records_hold_no_paths_or_names() {
    let db = common::open_test_db("winset-inv7");
    let (e, fake) = engine();
    fake.put(&LOC_CAUTION, Some(RegValue::Sz("Light".to_owned())));
    let t = e.confirm_risk(&[pick("fake.risk", "on")], 1).unwrap();
    let mut r = apply_req(vec![sel("fake.safe", "on"), sel("fake.caution", "on"), sel("fake.risk", "on"), sel("fake.mixed", "on")]);
    r.confirm_token = Some(t);
    let out = e.apply(db.conn(), &r, 1).unwrap();
    let ids: Vec<i64> = out.rows.iter().filter(|x| x.result == ChangeResult::Ok && x.key != "fake.risk").map(|x| x.change_id).collect();
    e.revert(db.conn(), &revert_req(ids), 2).unwrap();
    fake.fail_set("SafeValue", 5);
    e.apply(db.conn(), &apply_req(vec![sel("fake.safe", "on")]), 3).unwrap();

    let mut texts: Vec<String> = Vec::new();
    let mut st = db
        .conn()
        .prepare("SELECT coalesce(catalog_key,'')||' '||direction||' '||coalesce(target_ref,'')||' '||coalesce(before_json,'')||' '||after_json||' '||coalesce(verified_json,'')||' '||coalesce(error_code,'')||' '||coalesce(artifact_ref,'') FROM setting_changes")
        .unwrap();
    texts.extend(st.query_map([], |x| x.get::<_, String>(0)).unwrap().map(Result::unwrap));
    let mut st = db.conn().prepare("SELECT coalesce(detail_json,'')||' '||coalesce(subject,'') FROM event_log").unwrap();
    texts.extend(st.query_map([], |x| x.get::<_, String>(0)).unwrap().map(Result::unwrap));
    let mut forbidden = vec!["\\".to_owned(), "software".to_owned(), "pcdeck-fake".to_owned(), "hkey".to_owned(), "users".to_owned()];
    for var in ["USERNAME", "COMPUTERNAME"] {
        if let Ok(v) = std::env::var(var)
            && v.len() >= 3
        {
            forbidden.push(v.to_lowercase());
        }
    }
    assert!(texts.len() >= 8);
    for t in &texts {
        let low = t.to_lowercase();
        for f in &forbidden {
            assert!(!low.contains(f.as_str()), "변경 기록에 금지 문자열: {t}");
        }
    }
}
