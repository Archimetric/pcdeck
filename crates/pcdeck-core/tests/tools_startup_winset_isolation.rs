//! R12-T1b — Windows 설정(R9 `winset`)과 시작 프로그램(R12-T1)이 **같은 변경 기록 표**(`change_batches`·`setting_changes`)를 쓰므로,
//! 설정 쪽 목록 함수가 도구 동작 행(`catalog_key = tools.startup.*`)을 집어 오지 않는지(CTO 결정 1) 반증한다. 실행자 보고의 막힘 ①②:
//! ① [전체 되돌리기] 가 시작 프로그램 행을 "카탈로그에 없는 항목" 으로 받아 요청 전체를 거부 ② 설정 엔진의 시작 때 재확정이 시작 프로그램
//! `pending` 행을 `not_applied`·`unknown_after_crash` 로 굳힘. 그리고 `winset.history` 에 도구 행이 섞임.
//!
//! 반증 기록(2026-11-30, R12-T1b): `winset/store/read.rs` 의 `WINSET_ROWS` 조건을 네 함수에서 빼면 이 파일의 시험 셋이 모두 실패하고, 되돌리면
//! 통과한다(회차 보고에 출력). 가짜 뒷단만(RG5), DB 는 `%TEMP%\pcdeck-core-tests\` 새 폴더.

mod common;
mod winset_support;

use pcdeck_core::i18n::Lang;
use pcdeck_core::ipc::winset::WinsetRequest;
use pcdeck_core::ipc::winset::service::WinsetService;
use pcdeck_core::json::{self, Value};
use pcdeck_core::tools::startup::StartupService;
use pcdeck_core::tools::startup::backend_fake::{FakeStartupBackend, sz};
use pcdeck_core::tools::startup::model::{ApprovedSlot, CATALOG_KEY_RUN, Location, RawValue, UserSlot};
use pcdeck_core::tools::startup::record;
use pcdeck_core::winset::backend::RegValue;
use pcdeck_core::winset::backend_fake::FakeBackend;
use pcdeck_core::winset::store;
use pcdeck_core::winset::types::{ChangeResult, ChangeState, Origin};
use pcdeck_core::winset::Engine;
use rusqlite::Connection;
use winset_support::*;

const NOW: i64 = 1_700_000_000_000;
const TRAY: &str = r"C:\Program Files\Vendor\tray.exe";

fn startup_service() -> (StartupService<FakeStartupBackend>, FakeStartupBackend) {
    let fake = FakeStartupBackend::new();
    fake.put_file(TRAY, Some("Vendor Inc."));
    fake.add_run(Location::HkcuRun, "Tray", sz(&format!(r#""{TRAY}""#)));
    (StartupService::new(fake.clone()), fake)
}

/// 설정 명령 한 건(해석 → 처리) — 응답 JSON 의 `ok` 또는 오류.
fn winset(svc: &WinsetService<FakeBackend>, conn: &Connection, cmd: &str, args: &str, now: i64) -> Result<Value, String> {
    let text = format!(r#"{{"v":1,"id":7,"cmd":"{cmd}","args":{args}}}"#);
    let req = WinsetRequest::decode(&text).map_err(|e| e.error.code.as_str().to_owned())?.expect("설정 묶음");
    svc.handle(conn, req.command, now, Lang::Ko).map_err(|e| format!("{}: {}", e.code.as_str(), e.message_ko))
}

/// 시작 프로그램 스위치 하나를 적용한 DB(시작 프로그램 행 1 = `applied`) + 설정 항목 하나를 적용.
fn applied_both(conn: &Connection) -> (WinsetService<FakeBackend>, FakeBackend, FakeStartupBackend, i64) {
    let (st, st_fake) = startup_service();
    let v = st.list(NOW).unwrap();
    let off = st.set(conn, &v.items[0].0, false, &v.preview_token, NOW + 1).unwrap();
    assert_eq!(off.result, Some(ChangeResult::Ok));
    let startup_id = off.change_id.unwrap();

    let fake = FakeBackend::new();
    let svc = WinsetService::new(Engine::with_catalog(fake.clone(), FAKE, 1).expect("가짜 카탈로그"));
    let pv = winset(&svc, conn, "winset.preview", r#"{"items":[{"key":"fake.safe","direction":"on"}]}"#, NOW + 2).unwrap();
    let token = pv.get("preview_token").and_then(Value::as_str).unwrap().to_owned();
    let done = winset(&svc, conn, "winset.apply", &format!(r#"{{"preview_token":"{token}"}}"#), NOW + 3).unwrap();
    assert_eq!(done.get("counts").and_then(|c| c.get("ok")).and_then(Value::as_i64), Some(1), "{}", json::to_string(&done));
    assert_eq!(fake.peek(&LOC_SAFE), Some(RegValue::Dword(1)));
    (svc, fake, st_fake, startup_id)
}

#[test]
fn revert_all_reverts_winset_rows_and_leaves_the_startup_row_alone() {
    let db = common::open_test_db("iso-revert-all");
    let (svc, fake, st_fake, startup_id) = applied_both(db.conn());
    let before = st_fake.approved(ApprovedSlot::HkcuRun, "Tray").unwrap();
    let writes = st_fake.writes().len();

    // [전체 되돌리기]: 시작 프로그램 행 때문에 요청 전체가 거부되지 않는다
    let all = winset(&svc, db.conn(), "winset.revert", r#"{"all":true}"#, NOW + 10).unwrap_or_else(|e| panic!("전체 되돌리기 거부: {e}"));
    assert_eq!(all.get("counts").and_then(|c| c.get("ok")).and_then(Value::as_i64), Some(1), "{}", json::to_string(&all));
    assert_eq!(fake.peek(&LOC_SAFE), None, "설정 항목은 원래 값으로");
    // 시작 프로그램 행·값은 그대로
    let row = store::load_change(db.conn(), startup_id).unwrap().unwrap();
    assert_eq!((row.catalog_key.as_str(), row.state), (CATALOG_KEY_RUN, ChangeState::Applied));
    assert_eq!(st_fake.approved(ApprovedSlot::HkcuRun, "Tray").unwrap(), before);
    assert_eq!(st_fake.writes().len(), writes);
    // 설정 쪽에 되돌릴 행이 더 없다(시작 프로그램 행은 설정의 후보가 아니다)
    assert!(winset(&svc, db.conn(), "winset.revert", r#"{"all":true}"#, NOW + 11).unwrap_err().starts_with("INVALID_REQUEST"));
    // 시작 프로그램 묶음을 설정 [묶음 되돌리기] 로 보내도 시작 프로그램 행은 후보가 아니다
    let e = winset(&svc, db.conn(), "winset.revert", &format!(r#"{{"batch_id":{}}}"#, row.batch_id), NOW + 12).unwrap_err();
    assert!(e.starts_with("INVALID_REQUEST"), "{e}");
    assert_eq!(store::load_change(db.conn(), startup_id).unwrap().unwrap().state, ChangeState::Applied);
    // 시작 프로그램 행은 그 도구가 되돌린다
    let back = StartupService::new(st_fake.clone()).revert(db.conn(), startup_id, NOW + 13).unwrap();
    assert_eq!(back.result, Some(ChangeResult::Ok));
}

#[test]
fn winset_history_lists_only_winset_rows() {
    let db = common::open_test_db("iso-history");
    let (svc, _fake, _st_fake, _startup_id) = applied_both(db.conn());
    for args in [r#"{}"#, r#"{"filter":{"revertible_only":true}}"#] {
        let h = winset(&svc, db.conn(), "winset.history", args, NOW + 10).unwrap();
        let changes = h.get("changes").and_then(Value::as_array).unwrap();
        let keys: Vec<&str> = changes.iter().filter_map(|c| c.get("key").and_then(Value::as_str)).collect();
        assert_eq!(keys, vec!["fake.safe"], "{args}: 설정 기록에 도구 행이 섞이지 않는다");
    }
    // 같은 표에는 두 행이 다 있다(설정 쪽이 걸러 낸 것)
    assert_eq!(count(db.conn(), "SELECT count(*) FROM setting_changes"), 2);
    assert_eq!(store::recent_changes(db.conn(), 10).unwrap().len(), 1);
    assert_eq!(store::revertible_ids(db.conn()).unwrap().len(), 1);
}

#[test]
fn winset_recover_skips_startup_pending_rows_and_startup_recover_settles_them() {
    let db = common::open_test_db("iso-recover");
    let (st, st_fake) = startup_service();
    // 중단된 시작 프로그램 끄기(쓰기는 됐고 확정 전에 끝남)
    st_fake.put_approved(ApprovedSlot::HkcuRun, "Tray", RawValue::binary(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
    let p = record::insert_pending(
        db.conn(),
        Origin::Apply,
        UserSlot::Run,
        "off",
        "Tray",
        Some(r#"{"absent":true}"#),
        r#"{"binary":"030000000000000000000000"}"#,
        None,
        NOW,
    )
    .unwrap();
    // 설정 엔진의 재확정(순서: 일부러 설정 먼저 — 결과가 순서에 기대지 않음을 본다)
    let (engine, _fake) = engine();
    let rep = engine.recover_pending(db.conn(), NOW + 1).unwrap();
    assert_eq!((rep.ok, rep.not_applied, rep.skipped, rep.batches_closed), (0, 0, 0, 0), "설정 재확정은 시작 프로그램 행·묶음을 건드리지 않는다");
    let row = store::load_change(db.conn(), p.change_id).unwrap().unwrap();
    assert_eq!((row.result, row.error_code.as_deref()), (ChangeResult::Pending, None), "unknown_after_crash 로 굳지 않았다");
    // 시작 프로그램 재확정이 실제 값으로 확정
    let rep = st.recover_pending(db.conn(), NOW + 2).unwrap();
    assert_eq!((rep.ok, rep.not_applied, rep.batches_closed), (1, 0, 1));
    let row = store::load_change(db.conn(), p.change_id).unwrap().unwrap();
    assert_eq!((row.result, row.state), (ChangeResult::Ok, ChangeState::Applied));
    // 설정 쪽 대기 행 목록에는 처음부터 없었다
    assert!(store::pending_changes(db.conn()).unwrap().is_empty());
    assert!(store::pending_tool_changes(db.conn()).unwrap().is_empty());
}
