//! R12-T1 시작 프로그램(F-31) — 가짜 뒷단 반증 시험(SPEC-R12 §6 단위). 실제 레지스트리·파일은 건드리지 않는다(RG5 — 가짜 뒷단만,
//! DB 는 `%TEMP%\pcdeck-core-tests\` 새 폴더, 끝나면 정리).
//!
//! 덮는 것: M-5 보호 6가지 형태 → 자물쇠·`PROTECTED_TARGET`·변경 0 / 보기만 자리 → `ELEVATION_REQUIRED`·변경 0 / M-4 형식 모름 → 스위치 없음 /
//! 불변식 3 만료 식별자·토큰·그 사이 바뀜 → `PREVIEW_EXPIRED` / 스위치 왕복의 변경 기록 / 되돌리기(값이 바뀌어 있으면 `not_applied`) /
//! H-1 주입 이름 정규화·`altered` / M-9 네트워크·이동식 대상 파일 열기 0 / M-6 막대·패널 다리 `LOCAL_REFUSED` / 시작 때 재확정 /
//! F-24.18 `target_ref` 가림 / L-4·M-9 금지 호출 소스 검사 / [R12-T1b] IPC 되돌리기 왕복 · `TOOLS_TIMEOUT`(응답 먼저, 동작은 끝까지, 그동안
//! `BUSY`) · 5분 넘긴 '결과 모름' 의 잠금 넘김과 다음 목록 확정.

mod common;

use pcdeck_core::db::Database;
use pcdeck_core::error::ErrorCode;
use pcdeck_core::i18n::Lang;
use pcdeck_core::ipc::tools::startup::{StartupCommand, StartupRequest, handle, handle_limited};
use pcdeck_core::ipc::tools::{self, Bridge};
use pcdeck_core::ipc::{ModeRequest, OptimizeRequest, decode_any};
use pcdeck_core::json::Value;
use pcdeck_core::tools::startup::backend::Shortcut;
use pcdeck_core::tools::startup::backend_fake::{FakeStartupBackend, expand_sz, sz};
use pcdeck_core::tools::startup::enumerate::Entry;
use pcdeck_core::tools::startup::model::{
    ApprovedSlot, CATALOG_KEY_FOLDER, CATALOG_KEY_RUN, DriveKind, Location, REG_BINARY, RawValue, State, UserSlot,
};
use pcdeck_core::tools::startup::payload::list_value;
use pcdeck_core::tools::startup::record;
use pcdeck_core::tools::startup::{Limits, ListView, PREVIEW_TTL_MS, StartupService};
use pcdeck_core::winset::store::{self, NewChange};
use pcdeck_core::winset::types::{ChangeResult, ChangeState, Grade, Origin, Scope};
use rusqlite::Connection;
use std::sync::Arc;
use std::time::Duration;

const NOW: i64 = 1_700_000_000_000;
const USER_FOLDER: &str = r"C:\Users\tester\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup";
const COMMON_FOLDER: &str = r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\StartUp";
const TRAY: &str = r"C:\Program Files\Vendor\tray.exe";

fn service() -> (StartupService<FakeStartupBackend>, FakeStartupBackend) {
    let fake = FakeStartupBackend::new();
    fake.set_env("LOCALAPPDATA", r"C:\Users\tester\AppData\Local");
    fake.set_env("APPDATA", r"C:\Users\tester\AppData\Roaming");
    fake.put_file(TRAY, Some("Vendor Inc."));
    (StartupService::new(fake.clone()), fake)
}

fn find<'a>(v: &'a ListView, loc: Location, name: &str) -> &'a (String, Entry) {
    v.items.iter().find(|(_, e)| e.location == loc && e.value_name == name).unwrap_or_else(|| panic!("{name} 없음"))
}

fn row_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT count(*) FROM setting_changes", [], |r| r.get(0)).unwrap()
}

fn lnk(target: &str, args: &str) -> Option<Shortcut> {
    Some(Shortcut { raw_target: target.to_owned(), arguments: args.to_owned(), arguments_truncated: false })
}

// ---------------------------------------------------------------- ① 보호 6가지 형태 (M-5)

#[test]
fn m5_six_protected_forms_are_locked_and_refused_without_writes() {
    let db = common::open_test_db("startup-m5");
    let (svc, fake) = service();
    // ⓐ 따옴표 없는 공백 경로(Zoom) ⓑ 환경 변수 claude ⓒ 실행기 Update.exe --processStart ⓓ 바로 가기 대상 ⓔ cmd /c ⓕ 판정 불가
    fake.add_run(Location::HkcuRun, "ZoomAuto", sz(r"C:\Program Files\Zoom\bin\Zoom.exe --autostart"));
    fake.add_run(Location::HkcuRun, "Claude", expand_sz(r"%LOCALAPPDATA%\AnthropicClaude\claude.exe --startup"));
    fake.add_run(Location::HkcuRun, "Teams", sz(r#""C:\Users\tester\AppData\Local\Microsoft\Teams\Update.exe" --processStart "Teams.exe""#));
    fake.add_run(Location::HkcuRun, "Shell", sz(r#"cmd /c start "" C:\tools\x.exe"#));
    fake.add_run(Location::HkcuRun, "Binary", RawValue { reg_type: REG_BINARY, data: vec![1, 2, 3, 4] });
    fake.add_run(Location::HkcuRun, "Self", sz(r#""C:\Users\tester\AppData\Local\Programs\pcdeck\pcdeck.exe" --tray"#));
    fake.set_folder(Location::UserFolder, USER_FOLDER, &["Zoom.lnk", "Broken.lnk", "Node.lnk"]);
    fake.put_shortcut(&format!(r"{USER_FOLDER}\Zoom.lnk"), lnk(r"%APPDATA%\Zoom\bin\Zoom.exe", ""));
    fake.put_shortcut(&format!(r"{USER_FOLDER}\Broken.lnk"), None);
    fake.put_shortcut(&format!(r"{USER_FOLDER}\Node.lnk"), lnk(r"C:\tools\launcher.exe", r#"--run "C:\nvm\node.exe" app.js"#));

    let v = svc.list(NOW).unwrap();
    let expect = [
        (Location::HkcuRun, "ZoomAuto", "protected_video_meeting"),
        (Location::HkcuRun, "Claude", "protected_claude_code"),
        (Location::HkcuRun, "Teams", "protected_video_meeting"),
        (Location::HkcuRun, "Shell", "protected_terminal_shell"),
        (Location::HkcuRun, "Binary", "protected_judgement_failed"),
        (Location::HkcuRun, "Self", "protected_self"),
        (Location::UserFolder, "Zoom.lnk", "protected_video_meeting"),
        (Location::UserFolder, "Broken.lnk", "protected_judgement_failed"),
        (Location::UserFolder, "Node.lnk", "protected_node"),
    ];
    for (loc, name, code) in expect {
        let (id, e) = find(&v, loc, name);
        assert_eq!(e.verdict.reason().map(|r| r.code()), Some(code), "{name}");
        assert!(!e.switchable(), "{name}: 자물쇠 항목에 스위치 없음");
        for enable in [false, true] {
            let err = svc.set(db.conn(), id, enable, &v.preview_token, NOW + 1).unwrap_err();
            assert_eq!(err.code, ErrorCode::ProtectedTarget, "{name}");
        }
    }
    let json = list_value(&v, Lang::Ko);
    let entries = json.get("entries").and_then(Value::as_array).unwrap();
    let shell = entries.iter().find(|e| e.get("name").and_then(Value::as_str) == Some("Shell")).unwrap();
    assert_eq!(shell.get("locked").and_then(Value::as_bool), Some(true));
    assert_eq!(shell.get("lock_text").and_then(Value::as_str), Some("터미널·셸로 시작하는 항목이라 바꿀 수 없습니다"));
    assert!(fake.writes().is_empty(), "보호 대상 쓰기 0");
    assert_eq!(row_count(db.conn()), 0, "보호 대상 기록 0");
}

// ---------------------------------------------------------------- ② 보기만 자리 (M-4 · F-31.2 · AC-87)

#[test]
fn view_only_locations_answer_elevation_required_without_writes() {
    let db = common::open_test_db("startup-elev");
    let (svc, fake) = service();
    let cmd = format!(r#""{TRAY}" /min"#);
    for loc in [Location::HklmRun, Location::HklmRun32, Location::HkcuPolicyRun, Location::HklmPolicyRun, Location::HkcuRunOnce, Location::HklmRunOnce] {
        fake.add_run(loc, "Vendor", sz(&cmd));
    }
    fake.set_folder(Location::CommonFolder, COMMON_FOLDER, &["Vendor.lnk"]);
    fake.put_shortcut(&format!(r"{COMMON_FOLDER}\Vendor.lnk"), lnk(TRAY, "/min"));
    fake.put_approved(ApprovedSlot::HklmRun, "Vendor", RawValue::binary(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
    let v = svc.list(NOW).unwrap();
    let expect = [
        (Location::HklmRun, "machine_scope", State::Off),
        (Location::HklmRun32, "machine_scope", State::On),
        (Location::HkcuPolicyRun, "policy", State::Unknown),
        (Location::HklmPolicyRun, "policy", State::Unknown),
        (Location::HkcuRunOnce, "run_once", State::Unknown),
        (Location::HklmRunOnce, "run_once", State::Unknown),
        (Location::CommonFolder, "machine_scope", State::On),
    ];
    for (loc, reason, state) in expect {
        let name = if loc == Location::CommonFolder { "Vendor.lnk" } else { "Vendor" };
        let (id, e) = find(&v, loc, name);
        assert_eq!((e.location.view_only_reason(), e.state, e.switchable()), (Some(reason), state, false), "{loc:?}");
        assert!(!e.verdict.is_protected(), "{loc:?}");
        let err = svc.set(db.conn(), id, false, &v.preview_token, NOW + 1).unwrap_err();
        assert_eq!(err.code, ErrorCode::ElevationRequired, "{loc:?}");
    }
    assert!(fake.writes().is_empty());
    assert_eq!(row_count(db.conn()), 0);
}

// ---------------------------------------------------------------- ③ 형식 모름 (M-4)

#[test]
fn unknown_formats_get_no_switch_and_are_refused() {
    let db = common::open_test_db("startup-format");
    let (svc, fake) = service();
    let cmd = format!(r#""{TRAY}""#);
    for name in ["Six", "Short", "Text", "Long"] {
        fake.add_run(Location::HkcuRun, name, sz(&cmd));
    }
    fake.put_approved(ApprovedSlot::HkcuRun, "Six", RawValue::binary(&[6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
    fake.put_approved(ApprovedSlot::HkcuRun, "Short", RawValue::binary(&[2, 0, 0]));
    fake.put_approved(ApprovedSlot::HkcuRun, "Text", sz("02"));
    fake.put_approved(ApprovedSlot::HkcuRun, "Long", RawValue::binary(&[2; 65]));
    let v = svc.list(NOW).unwrap();
    let json = list_value(&v, Lang::En);
    for name in ["Six", "Short", "Text", "Long"] {
        let (id, e) = find(&v, Location::HkcuRun, name);
        assert_eq!((e.state, e.format_ok, e.switchable()), (State::Unknown, false, false), "{name}");
        let err = svc.set(db.conn(), id, false, &v.preview_token, NOW + 1).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidRequest, "{name}");
        let j = json.get("entries").and_then(Value::as_array).unwrap().iter().find(|x| x.get("name").and_then(Value::as_str) == Some(name)).unwrap();
        assert_eq!(j.get("view_only_reason").and_then(Value::as_str), Some("format_unknown"));
        assert_eq!(j.get("view_only_text").and_then(Value::as_str), Some("Unknown format — change it in Task Manager"));
        assert_eq!(j.get("switchable").and_then(Value::as_bool), Some(false));
    }
    assert!(fake.writes().is_empty());
    assert_eq!(row_count(db.conn()), 0);
}

// ---------------------------------------------------------------- ④ 만료 식별자·토큰·그 사이 바뀜 (불변식 3)

#[test]
fn stale_ids_tokens_and_changed_entries_are_preview_expired() {
    let db = common::open_test_db("startup-expired");
    let (svc, fake) = service();
    fake.add_run(Location::HkcuRun, "Tray", sz(&format!(r#""{TRAY}""#)));
    let first = svc.list(NOW).unwrap();
    let old_id = first.items[0].0.clone();
    let second = svc.list(NOW + 10).unwrap();
    let new_id = second.items[0].0.clone();
    assert_ne!(old_id, new_id, "목록마다 새 식별자");
    fn expired<T: std::fmt::Debug>(r: Result<T, pcdeck_core::error::CoreError>) {
        assert_eq!(r.unwrap_err().code, ErrorCode::PreviewExpired);
    }
    expired(svc.set(db.conn(), &old_id, false, &second.preview_token, NOW + 20));
    expired(svc.set(db.conn(), &new_id, false, &first.preview_token, NOW + 20));
    expired(svc.set(db.conn(), &new_id, false, &second.preview_token, NOW + 10 + PREVIEW_TTL_MS + 1));
    expired(svc.set(db.conn(), "not-an-issued-id", false, &second.preview_token, NOW + 20));
    expired(svc.set(db.conn(), &new_id, false, &second.preview_token, NOW + 9));
    // 목록 뒤 다른 프로그램이 상태를 바꿈 → 지문이 달라 거부
    let third = svc.list(NOW + 30).unwrap();
    fake.put_approved(ApprovedSlot::HkcuRun, "Tray", RawValue::binary(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
    expired(svc.set(db.conn(), &third.items[0].0, true, &third.preview_token, NOW + 31));
    // [파일 위치 열기]도 지금 목록의 식별자만
    let fourth = svc.list(NOW + 40).unwrap();
    expired(svc.open_location("bogus", NOW + 41));
    expired(svc.open_location(&third.items[0].0, NOW + 41));
    assert!(svc.open_location(&fourth.items[0].0, NOW + 41).is_ok());
    assert_eq!(fake.writes().len(), 0);
    assert_eq!(row_count(db.conn()), 0);
}

// ---------------------------------------------------------------- ⑤ 스위치 왕복과 변경 기록 (D-1 · F-24.8 · F-24.9)

#[test]
fn switch_round_trip_changes_only_the_first_byte_and_records_rows() {
    let db = common::open_test_db("startup-switch");
    let (svc, fake) = service();
    fake.add_run(Location::HkcuRun, "Tray", sz(&format!(r#""{TRAY}" /min"#)));
    fake.set_folder(Location::UserFolder, USER_FOLDER, &["Notes.lnk"]);
    fake.put_shortcut(&format!(r"{USER_FOLDER}\Notes.lnk"), lnk(r"C:\Tools\notes.exe", ""));
    fake.put_approved(ApprovedSlot::HkcuFolder, "Notes.lnk", RawValue::binary(&[2, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]));
    let v = svc.list(NOW).unwrap();
    let (tray_id, tray) = find(&v, Location::HkcuRun, "Tray").clone();
    assert_eq!((tray.state, tray.switchable(), tray.publisher.as_deref()), (State::On, true, Some("Vendor Inc.")));

    // 끄기: 값이 없던 항목 → 12바이트 03 00…
    let out = svc.set(db.conn(), &tray_id, false, &v.preview_token, NOW + 1).unwrap();
    assert_eq!((out.result, out.state, out.now_state), (Some(ChangeResult::Ok), Some(ChangeState::Applied), State::Off));
    assert_eq!(fake.approved(ApprovedSlot::HkcuRun, "Tray").unwrap().data, vec![3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let row = store::load_change(db.conn(), out.change_id.unwrap()).unwrap().unwrap();
    assert_eq!((row.catalog_key.as_str(), row.direction.as_str(), row.scope, row.grade), (CATALOG_KEY_RUN, "off", Scope::User, Grade::Safe));
    assert_eq!(row.before_json.as_deref(), Some(r#"{"absent":true}"#));
    assert_eq!(row.after_json, r#"{"binary":"030000000000000000000000"}"#);
    assert_eq!(row.verified_json.as_deref(), Some(r#"{"binary":"030000000000000000000000"}"#));
    assert_eq!(record::target_ref_of(db.conn(), row.id).unwrap().as_deref(), Some("Tray"));
    assert_eq!(store::batch_origin(db.conn(), row.batch_id).unwrap(), Some(Origin::Apply));
    let events: i64 = db.conn().query_row("SELECT count(*) FROM event_log WHERE kind = 'setting_change'", [], |r| r.get(0)).unwrap();
    assert_eq!(events, 1, "묶음마다 setting_change 1행");

    // 같은 목록에서 다시 켜기(지문이 새 값으로 바뀌어 있다): 첫 바이트만 02
    let out = svc.set(db.conn(), &tray_id, true, &v.preview_token, NOW + 2).unwrap();
    assert_eq!(out.result, Some(ChangeResult::Ok));
    assert_eq!(fake.approved(ApprovedSlot::HkcuRun, "Tray").unwrap().data, vec![2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    // 이미 켬 → 쓰기·기록 없음
    let writes = fake.writes().len();
    let out = svc.set(db.conn(), &tray_id, true, &v.preview_token, NOW + 3).unwrap();
    assert!(out.unchanged && out.change_id.is_none());
    assert_eq!(fake.writes().len(), writes);

    // 시작 폴더 바로 가기: 나머지 바이트(FILETIME 자리) 보존
    let (notes_id, _) = find(&v, Location::UserFolder, "Notes.lnk").clone();
    let out = svc.set(db.conn(), &notes_id, false, &v.preview_token, NOW + 4).unwrap();
    assert_eq!(out.result, Some(ChangeResult::Ok));
    assert_eq!(fake.approved(ApprovedSlot::HkcuFolder, "Notes.lnk").unwrap().data, vec![3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
    let row = store::load_change(db.conn(), out.change_id.unwrap()).unwrap().unwrap();
    assert_eq!(row.catalog_key, CATALOG_KEY_FOLDER);
    assert!(fake.writes().iter().all(|(slot, _, _)| matches!(slot, UserSlot::Run | UserSlot::Folder)));
}

#[test]
fn write_that_did_not_take_is_never_ok() {
    let db = common::open_test_db("startup-notapplied");
    let (svc, fake) = service();
    fake.add_run(Location::HkcuRun, "Tray", sz(&format!(r#""{TRAY}""#)));
    let v = svc.list(NOW).unwrap();
    fake.ignore_writes(true);
    let out = svc.set(db.conn(), &v.items[0].0, false, &v.preview_token, NOW + 1).unwrap();
    assert_eq!((out.result, out.state, out.error_code.as_deref()), (Some(ChangeResult::NotApplied), Some(ChangeState::NotApplied), Some("NOT_APPLIED")));
    fake.ignore_writes(false);
    fake.fail_writes(Some(5));
    let v = svc.list(NOW + 2).unwrap();
    let out = svc.set(db.conn(), &v.items[0].0, false, &v.preview_token, NOW + 3).unwrap();
    assert_eq!((out.result, out.error_code.as_deref()), (Some(ChangeResult::Failed), Some("5")));
    let ok: i64 = db.conn().query_row("SELECT count(*) FROM setting_changes WHERE result = 'ok'", [], |r| r.get(0)).unwrap();
    assert_eq!(ok, 0);
}

// ---------------------------------------------------------------- ⑥ 되돌리기 (M-4 · K-87)

#[test]
fn revert_restores_only_when_the_value_is_still_ours() {
    let db = common::open_test_db("startup-revert");
    let (svc, fake) = service();
    fake.add_run(Location::HkcuRun, "Tray", sz(&format!(r#""{TRAY}""#)));
    let v = svc.list(NOW).unwrap();
    let off = svc.set(db.conn(), &v.items[0].0, false, &v.preview_token, NOW + 1).unwrap();
    // 값이 없던 항목의 되돌리기 = 지우지 않고 첫 바이트 02
    let back = svc.revert(db.conn(), off.change_id.unwrap(), NOW + 2).unwrap();
    assert_eq!((back.result, back.state), (Some(ChangeResult::Ok), Some(ChangeState::Reverted)));
    assert_eq!(fake.approved(ApprovedSlot::HkcuRun, "Tray").unwrap().data, vec![2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let original = store::load_change(db.conn(), off.change_id.unwrap()).unwrap().unwrap();
    assert_eq!((original.state, original.revert_batch_id), (ChangeState::Reverted, back.batch_id));
    let rev_row = store::load_change(db.conn(), back.change_id.unwrap()).unwrap().unwrap();
    assert_eq!(store::batch_origin(db.conn(), rev_row.batch_id).unwrap(), Some(Origin::Revert));
    assert_eq!((rev_row.direction.as_str(), rev_row.before_json.as_deref()), ("on", Some(r#"{"binary":"030000000000000000000000"}"#)));
    // 이미 되돌린 행은 다시 되돌릴 수 없다
    assert_eq!(svc.revert(db.conn(), off.change_id.unwrap(), NOW + 3).unwrap_err().code, ErrorCode::InvalidRequest);

    // 끈 뒤 다른 프로그램이 값을 바꿈 → 쓰지 않고 not_applied, 원래 행 revert_failed
    let v = svc.list(NOW + 10).unwrap();
    let off2 = svc.set(db.conn(), &v.items[0].0, false, &v.preview_token, NOW + 11).unwrap();
    fake.put_approved(ApprovedSlot::HkcuRun, "Tray", RawValue::binary(&[3, 9, 9, 9, 0, 0, 0, 0, 0, 0, 0, 0]));
    let writes = fake.writes().len();
    let refused = svc.revert(db.conn(), off2.change_id.unwrap(), NOW + 12).unwrap();
    assert_eq!((refused.result, refused.reason), (Some(ChangeResult::NotApplied), Some("changed_elsewhere")));
    assert_eq!(fake.writes().len(), writes, "되돌리기 쓰기 0");
    assert_eq!(fake.approved(ApprovedSlot::HkcuRun, "Tray").unwrap().data, vec![3, 9, 9, 9, 0, 0, 0, 0, 0, 0, 0, 0], "남의 값 그대로");
    assert_eq!(store::load_change(db.conn(), off2.change_id.unwrap()).unwrap().unwrap().state, ChangeState::RevertFailed);
}

#[test]
fn revert_refuses_rows_it_does_not_own_or_that_were_tampered() {
    let db = common::open_test_db("startup-revert-guard");
    let (svc, fake) = service();
    fake.add_run(Location::HkcuRun, "Tray", sz(&format!(r#""{TRAY}""#)));
    // 설정(winset) 행은 이 도구가 되돌리지 않는다
    let batch = store::insert_batch(
        db.conn(),
        &store::NewBatch { origin: Origin::Apply, started_at_ms: NOW, item_count: 1, risk_item_count: 0, risk_confirmed_count: 0, catalog_version: 1, app_version: "t" },
    )
    .unwrap();
    let other_id = store::insert_change(
        db.conn(),
        &NewChange {
            batch_id: batch,
            catalog_key: "privacy.advertising_id",
            catalog_version: 1,
            direction: "off",
            scope: Scope::User,
            grade: Grade::Safe,
            risk_reasons: None,
            warned: false,
            irreversible: false,
            before_json: Some(r#"{"absent":true}"#.into()),
            after_json: r#"{"dword":0}"#.into(),
            result: ChangeResult::Pending,
            state: ChangeState::Pending,
            error_code: None,
        },
    )
    .unwrap();
    db.conn().execute("UPDATE setting_changes SET result = 'ok', state = 'applied', verified_json = after_json WHERE id = ?1", [other_id]).unwrap();
    assert_eq!(svc.revert(db.conn(), other_id, NOW).unwrap_err().code, ErrorCode::InvalidRequest);
    assert_eq!(svc.revert(db.conn(), 999_999, NOW).unwrap_err().code, ErrorCode::InvalidRequest);
    // 변조된 전 값(형식 밖)은 되돌리지 않는다
    let v = svc.list(NOW).unwrap();
    let off = svc.set(db.conn(), &v.items[0].0, false, &v.preview_token, NOW + 1).unwrap();
    db.conn().execute("UPDATE setting_changes SET before_json = '{\"binary\":\"0600000000\"}' WHERE id = ?1", [off.change_id.unwrap()]).unwrap();
    let writes = fake.writes().len();
    assert_eq!(svc.revert(db.conn(), off.change_id.unwrap(), NOW + 2).unwrap_err().code, ErrorCode::InvalidRequest);
    assert_eq!(fake.writes().len(), writes);
}

// ---------------------------------------------------------------- ⑦ 주입 이름 (H-1)

#[test]
fn h1_injected_names_are_normalized_and_flagged() {
    let (svc, fake) = service();
    let name = "<img src=x onerror=alert(1)>\u{202E}exe.mooZ\u{200B}";
    fake.add_run(Location::HkcuRun, name, sz(&format!("\"{TRAY}\" </td><script>x()</script>\u{202E}")));
    fake.add_run(Location::HkcuRun, "$(@C:\\x.dll,-1)", sz(&format!(r#""{TRAY}""#)));
    let v = svc.list(NOW).unwrap();
    let json = list_value(&v, Lang::Ko);
    let entries = json.get("entries").and_then(Value::as_array).unwrap();
    let hostile = entries.iter().find(|e| e.get("name").and_then(Value::as_str).is_some_and(|n| n.starts_with("<img"))).unwrap();
    let shown = hostile.get("name").and_then(Value::as_str).unwrap();
    assert_eq!(shown, "<img src=x onerror=alert(1)>exe.mooZ", "마크업 글자는 그대로(화면은 textContent), 방향·제로폭은 제거");
    assert!(!hostile.get("command").and_then(Value::as_str).unwrap().contains('\u{202E}'));
    assert_eq!(hostile.get("altered").and_then(Value::as_bool), Some(true));
    assert_eq!(hostile.get("altered_text").and_then(Value::as_str), Some("표시할 수 없는 글자가 있었습니다"));
    let res = entries.iter().find(|e| e.get("name").and_then(Value::as_str) == Some("$(@C:\\x.dll,-1)")).unwrap();
    assert_eq!(res.get("altered").and_then(Value::as_bool), Some(false), "리소스 문자열 꼴은 풀지 않고 글자 그대로");
    // 상한: 이름 128바이트·명령줄 512바이트
    let (svc, fake) = service();
    fake.add_run(Location::HkcuRun, &"가".repeat(100), sz(&format!("\"{TRAY}\" {}", "x".repeat(2000))));
    let json = list_value(&svc.list(NOW).unwrap(), Lang::Ko);
    let e = &json.get("entries").and_then(Value::as_array).unwrap()[0];
    assert!(e.get("name").and_then(Value::as_str).unwrap().len() <= 128);
    assert!(e.get("command").and_then(Value::as_str).unwrap().len() <= 512);
}

// ---------------------------------------------------------------- ⑧ 네트워크·이동식 대상은 열지 않는다 (M-9 · L-4)

#[test]
fn m9_network_and_removable_targets_are_never_opened() {
    let (svc, fake) = service();
    fake.set_drive('E', DriveKind::Removable);
    fake.set_drive('Z', DriveKind::Remote);
    fake.add_run(Location::HkcuRun, "Unc", sz(r"\\fileserver\share\agent.exe --sync"));
    fake.add_run(Location::HkcuRun, "UncLong", sz(r#""\\?\UNC\fs\s\a b.exe" -x"#));
    fake.add_run(Location::HkcuRun, "Usb", sz(r"E:\portable\app.exe"));
    fake.add_run(Location::HkcuRun, "Mapped", sz(r"Z:\app.exe"));
    fake.add_run(Location::HkcuRun, "Tray", sz(&format!(r#""{TRAY}""#)));
    fake.set_folder(Location::UserFolder, USER_FOLDER, &["NetLink.lnk"]);
    fake.put_shortcut(&format!(r"{USER_FOLDER}\NetLink.lnk"), lnk(r"\\fs\s\x.exe", ""));
    let v = svc.list(NOW).unwrap();
    let json = list_value(&v, Lang::Ko);
    for name in ["Unc", "UncLong", "Usb", "Mapped", "NetLink.lnk"] {
        let e = json.get("entries").and_then(Value::as_array).unwrap().iter().find(|x| x.get("name").and_then(Value::as_str) == Some(name)).unwrap();
        assert_eq!(e.get("publisher_status").and_then(Value::as_str), Some("network_or_removable"), "{name}");
        assert_eq!(e.get("publisher_text").and_then(Value::as_str), Some("알 수 없음(네트워크·이동식 경로)"), "{name}");
        assert_eq!(e.get("can_open_location").and_then(Value::as_bool), Some(false), "{name}");
        let (id, _) = find(&v, if name.ends_with(".lnk") { Location::UserFolder } else { Location::HkcuRun }, name);
        assert_eq!(svc.open_location(id, NOW + 1).unwrap_err().code, ErrorCode::InvalidRequest, "{name}");
    }
    let opened = fake.opened();
    for p in &opened {
        let l = p.to_ascii_lowercase();
        assert!(!l.starts_with(r"\\") && !l.starts_with("e:") && !l.starts_with("z:"), "네트워크·이동식 경로를 열었다: {p}");
    }
    assert!(fake.open_calls().is_empty(), "비활성 항목의 열기 호출 0");
    // 고정 드라이브의 있는 파일은 폴더를 열어 선택한다(실행 아님)
    let (tray_id, _) = find(&v, Location::HkcuRun, "Tray");
    svc.open_location(tray_id, NOW + 2).unwrap();
    assert_eq!(fake.open_calls(), vec![TRAY.to_owned()]);
}

#[test]
fn network_startup_folder_is_not_listed() {
    let (svc, fake) = service();
    fake.set_folder(Location::UserFolder, r"\\nas\redirected\Startup", &["x.lnk"]);
    let v = svc.list(NOW).unwrap();
    let src = v.sources.iter().find(|s| s.location == Location::UserFolder).unwrap();
    assert_eq!((src.available, src.reason), (false, Some("network_or_removable")));
    assert!(fake.opened().is_empty(), "폴더 열거 0");
}

// ---------------------------------------------------------------- ⑨ 막대·패널 다리 (M-6)

#[test]
fn bar_and_panel_side_refuses_startup_commands() {
    let texts = [
        r#"{"v":1,"id":51,"cmd":"tools.startup.list"}"#,
        r#"{"v":1,"id":52,"cmd":"tools.startup.set","args":{"entry_id":"a","enabled":false,"preview_token":"t"}}"#,
        r#"{"v":1,"id":53,"cmd":"tools.startup.open_location","args":{"entry_id":"a"}}"#,
        // R12-T1b 새 명령도 같은 문지기(`tools.` 묶음)에 자동으로 걸린다
        r#"{"v":1,"id":54,"cmd":"tools.startup.revert","args":{"change_id":1}}"#,
    ];
    for (text, id) in texts.iter().zip(51..) {
        let e = tools::check_text(Bridge::BarPanel, text).unwrap_err();
        assert_eq!((e.error.code, e.id), (ErrorCode::LocalRefused, Some(id)));
        assert_eq!(ModeRequest::decode(text).unwrap_err().error.code, ErrorCode::LocalRefused);
        assert_eq!(OptimizeRequest::decode(text).unwrap_err().error.code, ErrorCode::LocalRefused);
        assert_eq!(decode_any(text).unwrap_err().error.code, ErrorCode::LocalRefused);
        assert!(tools::check_text(Bridge::Dashboard, text).is_ok());
        assert!(StartupRequest::decode(text).unwrap().is_some(), "대시보드 해석기는 받는다");
    }
}

// ---------------------------------------------------------------- ⑩ IPC 처리기 왕복

#[test]
fn ipc_handle_lists_and_switches_with_issued_ids() {
    let db = common::open_test_db("startup-ipc");
    let (svc, fake) = service();
    fake.add_run(Location::HkcuRun, "Tray", sz(&format!(r#""{TRAY}""#)));
    let listed = handle(&svc, db.conn(), StartupCommand::List, NOW, Lang::Ko).unwrap();
    let token = listed.get("preview_token").and_then(Value::as_str).unwrap().to_owned();
    let entry = &listed.get("entries").and_then(Value::as_array).unwrap()[0];
    let id = entry.get("entry_id").and_then(Value::as_str).unwrap().to_owned();
    assert_eq!(entry.get("location_text").and_then(Value::as_str), Some("내 계정"));
    let text = format!(r#"{{"v":1,"id":9,"cmd":"tools.startup.set","args":{{"entry_id":"{id}","enabled":false,"preview_token":"{token}"}}}}"#);
    let req = StartupRequest::decode(&text).unwrap().unwrap();
    let out = handle(&svc, db.conn(), req.command, NOW + 1, Lang::Ko).unwrap();
    assert_eq!(out.get("result").and_then(Value::as_str), Some("ok"));
    assert_eq!(out.get("now_state").and_then(Value::as_str), Some("off"));
    let opened = handle(&svc, db.conn(), StartupCommand::OpenLocation { entry_id: id }, NOW + 2, Lang::Ko).unwrap();
    assert_eq!(opened.get("opened").and_then(Value::as_bool), Some(true));
}

// ---------------------------------------------------------------- ⑪ 시작 때 재확정 (F-24.8)

#[test]
fn recover_settles_only_startup_pending_rows() {
    let db = common::open_test_db("startup-recover");
    let (svc, fake) = service();
    fake.put_approved(ApprovedSlot::HkcuRun, "Tray", RawValue::binary(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
    let done = record::insert_pending(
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
    let lost = record::insert_pending(db.conn(), Origin::Apply, UserSlot::Folder, "off", "Gone.lnk", Some(r#"{"absent":true}"#), r#"{"binary":"030000000000000000000000"}"#, None, NOW)
        .unwrap();
    let batch = store::insert_batch(
        db.conn(),
        &store::NewBatch { origin: Origin::Apply, started_at_ms: NOW, item_count: 1, risk_item_count: 0, risk_confirmed_count: 0, catalog_version: 1, app_version: "t" },
    )
    .unwrap();
    let foreign = store::insert_change(
        db.conn(),
        &NewChange {
            batch_id: batch,
            catalog_key: "privacy.advertising_id",
            catalog_version: 1,
            direction: "off",
            scope: Scope::User,
            grade: Grade::Safe,
            risk_reasons: None,
            warned: false,
            irreversible: false,
            before_json: None,
            after_json: r#"{"dword":0}"#.into(),
            result: ChangeResult::Pending,
            state: ChangeState::Pending,
            error_code: None,
        },
    )
    .unwrap();
    let rep = svc.recover_pending(db.conn(), NOW + 5).unwrap();
    assert_eq!((rep.ok, rep.not_applied, rep.batches_closed), (1, 1, 2));
    let d = store::load_change(db.conn(), done.change_id).unwrap().unwrap();
    assert_eq!((d.result, d.state), (ChangeResult::Ok, ChangeState::Applied));
    let l = store::load_change(db.conn(), lost.change_id).unwrap().unwrap();
    assert_eq!((l.result, l.error_code.as_deref()), (ChangeResult::NotApplied, Some("unknown_after_crash")));
    let f = store::load_change(db.conn(), foreign).unwrap().unwrap();
    assert_eq!(f.result, ChangeResult::Pending, "설정 엔진의 행은 건드리지 않는다");
    assert!(fake.writes().is_empty(), "재확정은 쓰지 않는다");
}

// ---------------------------------------------------------------- ⑫ target_ref 가림 (F-24.18 · M-7 ③)

#[test]
fn target_ref_masks_sid_and_user_name_and_revert_still_finds_the_value() {
    let db = common::open_test_db("startup-mask");
    let (svc, fake) = service();
    let name = "Sync S-1-5-21-1111-2222-3333-1001 for tester";
    fake.add_run(Location::HkcuRun, name, sz(&format!(r#""{TRAY}""#)));
    let v = svc.list(NOW).unwrap();
    let out = svc.set(db.conn(), &v.items[0].0, false, &v.preview_token, NOW + 1).unwrap();
    let tref = record::target_ref_of(db.conn(), out.change_id.unwrap()).unwrap().unwrap();
    assert_eq!(tref, "Sync S-1-5-21-* for *");
    let all: String = db
        .conn()
        .query_row("SELECT group_concat(coalesce(target_ref,'') || before_json || after_json || coalesce(verified_json,''), '|') FROM setting_changes", [], |r| r.get(0))
        .unwrap();
    assert!(!all.contains("1111-2222") && !all.contains("tester") && !all.contains("Program Files"), "SID·사용자 이름·경로가 DB 에 없다");
    let back = svc.revert(db.conn(), out.change_id.unwrap(), NOW + 2).unwrap();
    assert_eq!(back.result, Some(ChangeResult::Ok));
}

// ---------------------------------------------------------------- ⑬ 금지 호출 소스 검사 (L-4 · M-9 · 불변식 1)

#[test]
fn startup_sources_use_no_forbidden_calls() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("tools").join("startup");
    let mut files = vec![root.with_extension("rs")];
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                files.push(p);
            }
        }
    }
    assert!(files.len() >= 9, "{files:?}");
    // 실행(파일 열기 = 실행이 되는 셸 호출)·권한 상승·서명 확인(인터넷 폐기 확인)·바로 가기 대상 찾기(네트워크)·도메인 계정 조회·값 지우기
    let forbidden = ["ShellExecute", "runas", "CreateProcess(", "CreateProcessW", "WinVerifyTrust", ".Resolve(", "LookupAccountName", "RegDeleteValue", "RegDeleteKey"];
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        for line in text.lines() {
            let code = line.split("//").next().unwrap_or("");
            for bad in forbidden {
                assert!(!code.contains(bad), "{} 에 금지 호출 {bad}: {line}", f.display());
            }
        }
    }
}

// ---------------------------------------------------------------- ⑭ IPC 되돌리기 (R12-T1b · M-4 · K-87)

fn revert_text(id: i64) -> String {
    format!(r#"{{"v":1,"id":61,"cmd":"tools.startup.revert","args":{{"change_id":{id}}}}}"#)
}

#[test]
fn ipc_revert_round_trip_reports_result_reason_and_original_state() {
    let db = common::open_test_db("startup-ipc-revert");
    let (svc, fake) = service();
    fake.add_run(Location::HkcuRun, "Tray", sz(&format!(r#""{TRAY}""#)));
    let v = svc.list(NOW).unwrap();
    let off = svc.set(db.conn(), &v.items[0].0, false, &v.preview_token, NOW + 1).unwrap();
    let id = off.change_id.unwrap();

    // 왕복: 값이 그대로 우리 것 → 쓰기 전 값(없음 → 지우지 않고 02)
    let req = StartupRequest::decode(&revert_text(id)).unwrap().unwrap();
    assert_eq!(req.command, StartupCommand::Revert { change_id: id });
    let out = handle(&svc, db.conn(), req.command, NOW + 2, Lang::Ko).unwrap();
    assert_eq!(out.get("result").and_then(Value::as_str), Some("ok"));
    assert_eq!(out.get("state").and_then(Value::as_str), Some("reverted"));
    assert_eq!(out.get("original_state").and_then(Value::as_str), Some("reverted"));
    assert_eq!(out.get("original_state_text").and_then(Value::as_str), Some("되돌렸습니다"));
    assert_eq!(out.get("reason"), Some(&Value::Null));
    assert_eq!(out.get("now_state").and_then(Value::as_str), Some("on"));
    assert_eq!(fake.approved(ApprovedSlot::HkcuRun, "Tray").unwrap().data[0], 2);
    // 같은 행을 다시 → INVALID_REQUEST(되돌릴 수 있는 상태가 아님), 없는 행도
    let again = StartupRequest::decode(&revert_text(id)).unwrap().unwrap();
    assert_eq!(handle(&svc, db.conn(), again.command, NOW + 3, Lang::Ko).unwrap_err().code, ErrorCode::InvalidRequest);
    assert_eq!(handle(&svc, db.conn(), StartupCommand::Revert { change_id: 999_999 }, NOW + 3, Lang::Ko).unwrap_err().code, ErrorCode::InvalidRequest);

    // 그 사이 다른 프로그램이 값을 바꿈 → not_applied + changed_elsewhere, 원래 행 revert_failed, 쓰기 0
    let v = svc.list(NOW + 10).unwrap();
    let off2 = svc.set(db.conn(), &v.items[0].0, false, &v.preview_token, NOW + 11).unwrap();
    fake.put_approved(ApprovedSlot::HkcuRun, "Tray", RawValue::binary(&[3, 7, 7, 7, 0, 0, 0, 0, 0, 0, 0, 0]));
    let writes = fake.writes().len();
    let out = handle(&svc, db.conn(), StartupCommand::Revert { change_id: off2.change_id.unwrap() }, NOW + 12, Lang::En).unwrap();
    assert_eq!(out.get("result").and_then(Value::as_str), Some("not_applied"));
    assert_eq!(out.get("reason").and_then(Value::as_str), Some("changed_elsewhere"));
    assert_eq!(out.get("reason_text").and_then(Value::as_str), Some("Another program has already changed it"));
    assert_eq!(out.get("original_state").and_then(Value::as_str), Some("revert_failed"));
    assert_eq!(fake.writes().len(), writes, "되돌리기 쓰기 0");
    assert_eq!(store::load_change(db.conn(), off2.change_id.unwrap()).unwrap().unwrap().state, ChangeState::RevertFailed);
    // 스위치 응답에는 원래 행 상태가 없다
    let v = svc.list(NOW + 20).unwrap();
    let on = handle(
        &svc,
        db.conn(),
        StartupCommand::Set { entry_id: v.items[0].0.clone(), enabled: true, preview_token: v.preview_token.clone() },
        NOW + 21,
        Lang::Ko,
    )
    .unwrap();
    assert_eq!(on.get("original_state"), Some(&Value::Null));
}

// ---------------------------------------------------------------- ⑮ 시간 제한 (불변식 8 · M-10)

fn wait_until(what: &str, max: Duration, mut done: impl FnMut() -> bool) {
    let start = std::time::Instant::now();
    while !done() {
        assert!(start.elapsed() < max, "{what}: {max:?} 안에 끝나지 않음");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn pending_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT count(*) FROM setting_changes WHERE result = 'pending'", [], |r| r.get(0)).unwrap()
}

fn limited_service(limits: Limits) -> (Arc<StartupService<FakeStartupBackend>>, FakeStartupBackend) {
    let (_, fake) = service();
    (Arc::new(StartupService::with_limits(fake.clone(), limits)), fake)
}

fn reopen(db: &Database) -> Database {
    Database::open(db.home(), "0.1.0-test", 1_000).unwrap()
}

#[test]
fn tools_timeout_answers_early_keeps_busy_and_settles_when_the_write_ends() {
    let db = common::open_test_db("startup-timeout");
    let limits = Limits { list: Duration::from_secs(10), action: Duration::from_millis(50), give_up: Duration::from_secs(60) };
    let (svc, fake) = limited_service(limits);
    fake.add_run(Location::HkcuRun, "Tray", sz(&format!(r#""{TRAY}""#)));
    fake.add_run(Location::HkcuRun, "Other", sz(&format!(r#""{TRAY}" /other"#)));
    let listed = handle_limited(Arc::clone(&svc), reopen(&db), StartupCommand::List, NOW, Lang::Ko).unwrap();
    let token = listed.get("preview_token").and_then(Value::as_str).unwrap().to_owned();
    let entries = listed.get("entries").and_then(Value::as_array).unwrap();
    let id_of = |name: &str| {
        entries.iter().find(|e| e.get("name").and_then(Value::as_str) == Some(name)).and_then(|e| e.get("entry_id")).and_then(Value::as_str).unwrap().to_owned()
    };
    let (tray, other) = (id_of("Tray"), id_of("Other"));

    // 쓰기가 400ms 걸린다 → 응답 제한 50ms 를 넘겨 TOOLS_TIMEOUT. 그 사이 행은 pending, 다른 변경은 BUSY
    fake.delay_writes(Some(Duration::from_millis(400)));
    let started = std::time::Instant::now();
    let err = handle_limited(
        Arc::clone(&svc),
        reopen(&db),
        StartupCommand::Set { entry_id: tray, enabled: false, preview_token: token.clone() },
        NOW + 1,
        Lang::Ko,
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::ToolsTimeout);
    assert!(started.elapsed() < Duration::from_millis(400), "응답은 동작이 끝나기 전에 돌아왔다: {:?}", started.elapsed());
    assert_eq!(err.message_ko, "아직 끝나지 않았습니다 — 끝나면 변경 기록에 남습니다. 잠시 뒤 목록을 다시 보세요");
    wait_until("pending 선기록", Duration::from_secs(5), || pending_count(db.conn()) == 1);
    assert!(svc.is_busy(), "동작이 끝날 때까지 잠금을 쥔다");
    assert_eq!(svc.set(db.conn(), &other, false, &token, NOW + 2).unwrap_err().code, ErrorCode::Busy, "그동안 다른 변경은 BUSY");
    // 목록은 막히지 않는다(돌고 있는 일의 pending 행은 건드리지 않는다)
    let mid = handle(&svc, db.conn(), StartupCommand::List, NOW + 3, Lang::Ko).unwrap();
    assert!(mid.get("entries").is_some());
    assert_eq!(pending_count(db.conn()), 1, "목록이 돌고 있는 일의 행을 확정하지 않았다");

    // 동작이 끝나면 스스로 확정하고 잠금을 푼다
    wait_until("동작 끝", Duration::from_secs(5), || !svc.is_busy());
    assert_eq!(pending_count(db.conn()), 0);
    let ok: i64 = db.conn().query_row("SELECT count(*) FROM setting_changes WHERE result = 'ok' AND state = 'applied'", [], |r| r.get(0)).unwrap();
    assert_eq!(ok, 1, "끝까지 기다려 ok 로 확정");
    assert_eq!(fake.approved(ApprovedSlot::HkcuRun, "Tray").unwrap().data[0], 3);
    let open: i64 = db.conn().query_row("SELECT count(*) FROM change_batches WHERE finished_at_ms IS NULL", [], |r| r.get(0)).unwrap();
    assert_eq!(open, 0, "묶음도 닫혔다");
    // 잠금이 풀린 뒤에는 다른 변경이 된다(새 목록 — 지문이 바뀌었으므로)
    fake.delay_writes(None);
    let v = svc.list(NOW + 4).unwrap();
    let other_id = v.items.iter().find(|(_, e)| e.value_name == "Other").map(|(id, _)| id.clone()).unwrap();
    assert_eq!(svc.set(db.conn(), &other_id, false, &v.preview_token, NOW + 5).unwrap().result, Some(ChangeResult::Ok));
}

#[test]
fn a_write_stuck_past_give_up_frees_the_lock_and_is_settled_at_the_next_list() {
    let db = common::open_test_db("startup-giveup");
    let limits = Limits { list: Duration::from_secs(10), action: Duration::from_millis(30), give_up: Duration::from_millis(150) };
    let (svc, fake) = limited_service(limits);
    fake.add_run(Location::HkcuRun, "Tray", sz(&format!(r#""{TRAY}""#)));
    let v = svc.list(NOW).unwrap();
    fake.delay_writes(Some(Duration::from_millis(700)));
    let err = handle_limited(
        Arc::clone(&svc),
        reopen(&db),
        StartupCommand::Set { entry_id: v.items[0].0.clone(), enabled: false, preview_token: v.preview_token.clone() },
        NOW + 1,
        Lang::Ko,
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::ToolsTimeout);
    wait_until("pending 선기록", Duration::from_secs(5), || pending_count(db.conn()) == 1);
    // 5분(시험 150ms)을 넘기면 잠금은 낡음 — 영구 BUSY 없음
    std::thread::sleep(Duration::from_millis(250));
    assert!(!svc.is_busy(), "낡은 잠금은 돌고 있는 것으로 보지 않는다");
    // 다음 목록이 '결과 모름' 행을 실제 값으로 확정한다(not_applied 로 단정하지 않고 다시 읽는다 — 값이 아직 없어 대상을 찾지 못함)
    let listed = handle(&svc, db.conn(), StartupCommand::List, NOW + 2, Lang::Ko).unwrap();
    assert!(listed.get("entries").is_some());
    assert_eq!(pending_count(db.conn()), 0, "목록에서 확정했다");
    let (result, code): (String, Option<String>) =
        db.conn().query_row("SELECT result, error_code FROM setting_changes", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((result.as_str(), code.as_deref()), ("not_applied", Some("unknown_after_crash")));
    // 늦게 끝난 쓰기는 이미 확정된 행을 바꾸지 않고, 남의 잠금을 풀지 않는다
    wait_until("늦은 쓰기", Duration::from_secs(5), || fake.writes().len() == 1);
    std::thread::sleep(Duration::from_millis(100));
    let after: String = db.conn().query_row("SELECT result FROM setting_changes", [], |r| r.get(0)).unwrap();
    assert_eq!(after, "not_applied", "확정된 행은 늦은 결과로 덮이지 않는다");
    assert!(!svc.is_busy());
}

#[test]
fn default_limits_are_the_spec_values_and_list_runs_under_its_limit() {
    assert_eq!(
        Limits::default(),
        Limits { list: Duration::from_secs(10), action: Duration::from_secs(30), give_up: Duration::from_secs(300) },
        "불변식 8(열거 10초·동작 30초) · M-10(5분)"
    );
    let (svc, fake) = limited_service(Limits::default());
    fake.add_run(Location::HkcuRun, "Tray", sz(&format!(r#""{TRAY}""#)));
    let db = common::open_test_db("startup-list-limit");
    let v = handle_limited(Arc::clone(&svc), reopen(&db), StartupCommand::List, NOW, Lang::Ko).unwrap();
    assert_eq!(v.get("entries").and_then(Value::as_array).map(Vec::len), Some(1));
}
