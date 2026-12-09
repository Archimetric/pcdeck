//! R12-T3 기본 앱 제거(F-33) — 가짜 뒷단 반증 시험(SPEC-R12 §6 단위). 실제 패키지·프로세스·Store 는 건드리지 않는다(RG5 — 가짜 뒷단만,
//! DB 는 `%TEMP%\pcdeck-core-tests\` 새 폴더, 끝나면 정리).
//!
//! 덮는 것: D-3 목록 조건(System·Developer·Enterprise·None 서명·프레임워크·리소스·번들 → 목록에 없음, 그 사이 목록 조건을 잃으면
//! `INVALID_REQUEST`) / F-33.3·AC-81 미확인 앱은 위험 확인 토큰 없이 제거 0(`RISK_NOT_CONFIRMED`) / 재설치 확인 앱 = 주의·토큰 없이 /
//! D-2 실행 중 → `APP_RUNNING`·제거 호출 0(요청 앞 검사·제거 직전 검사·검사 실패) / 실패 HRESULT → `APP_REMOVE_FAILED` + 번호·"제거할 수 없음"
//! (DB 에는 패밀리 이름만) / `E_ACCESSDENIED` → `ELEVATION_REQUIRED` / 다시 열거해 남아 있음 → `not_applied` / 불변식 3 만료 식별자·토큰·
//! 그 사이 업데이트 → `PREVIEW_EXPIRED` / H-1 주입 이름 정규화·`altered` / L-3 Store 링크(ProductId·PFN·모양이 틀리면 거부) /
//! M-6 막대·패널 → `LOCAL_REFUSED` / M-10 시간 초과 중 다른 변경 `BUSY`·끝나면 확정 / F-33.6 재설치 감지 → `reverted` / 시작 때 재확정 /
//! 불변식 5 모든 사용자 제거 경로 없음(소스) / M-9 고정 드라이브가 아닌 설치 폴더는 열지 않음.

mod common;

use pcdeck_core::db::Database;
use pcdeck_core::error::ErrorCode;
use pcdeck_core::i18n::Lang;
use pcdeck_core::ipc::tools::apps::{AppsCommand, AppsRequest, handle, handle_limited};
use pcdeck_core::ipc::tools::{self, Bridge};
use pcdeck_core::ipc::{ModeRequest, OptimizeRequest, decode_any};
use pcdeck_core::json::Value;
use pcdeck_core::tools::apps::backend::{BackendError, RemoveOutcome};
use pcdeck_core::tools::apps::backend_fake::{FakeAppsBackend, package, store_package};
use pcdeck_core::tools::apps::model::{CATALOG_KEY_REMOVE, SignatureKind};
use pcdeck_core::tools::apps::payload::list_value;
use pcdeck_core::tools::apps::verified::Verified;
use pcdeck_core::tools::apps::{AppsService, ListView};
use pcdeck_core::tools::startup::Limits;
use pcdeck_core::tools::startup::model::DriveKind;
use pcdeck_core::winset::types::{ChangeResult, ChangeState};
use rusqlite::Connection;
use std::sync::Arc;
use std::time::Duration;

const NOW: i64 = 1_700_000_000_000;

static CALC_VERIFIED: &[Verified] =
    &[Verified { family: "Vendor.Calc_8wekyb3d8bbwe", product_id: "9WZDNCRFHVJL", evidence: "reinstall-Vendor.Calc_8wekyb3d8bbwe.json" }];

fn fake_with_apps() -> FakeAppsBackend {
    let fake = FakeAppsBackend::new();
    fake.add(store_package("Vendor.Calc", "Calculator"));
    fake.add(store_package("Vendor.Weather", "Weather"));
    fake
}

fn service(fake: &FakeAppsBackend) -> AppsService<FakeAppsBackend> {
    AppsService::new(fake.clone())
}

fn verified_service(fake: &FakeAppsBackend) -> AppsService<FakeAppsBackend> {
    AppsService::with_verified_for_test(fake.clone(), CALC_VERIFIED, Limits::default())
}

fn id_of(v: &ListView, display: &str) -> String {
    v.apps.iter().find(|(_, a)| a.display_name == display).map(|(id, _)| id.clone()).unwrap_or_else(|| panic!("{display} 없음"))
}

fn full(name: &str) -> String {
    format!("{name}_1.2.3.0_x64__8wekyb3d8bbwe")
}

fn rows(conn: &Connection) -> i64 {
    conn.query_row("SELECT count(*) FROM setting_changes", [], |r| r.get(0)).unwrap()
}

fn row(conn: &Connection, id: i64) -> (String, String, String, i64, i64, Option<String>, Option<String>, String) {
    conn.query_row(
        "SELECT result, state, grade, warned, irreversible, error_code, target_ref, catalog_key FROM setting_changes WHERE id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)),
    )
    .unwrap()
}

// ---------------------------------------------------------------- ① D-3 목록 조건

#[test]
fn d3_only_store_signed_main_packages_are_listed() {
    let db = common::open_test_db("apps-d3");
    let fake = fake_with_apps();
    fake.add(package("Windows.Settings", "Settings", SignatureKind::System));
    fake.add(package("Dev.Sideload", "Sideload", SignatureKind::Developer));
    fake.add(package("Corp.Lob", "Line of business", SignatureKind::Enterprise));
    fake.add(package("Unsigned.Layout", "Layout", SignatureKind::None));
    let mut fw = store_package("Vendor.Runtime", "Runtime");
    fw.is_framework = true;
    fake.add(fw);
    let mut res = store_package("Vendor.Calc.Lang", "Calc language pack");
    res.is_resource = true;
    fake.add(res);
    let mut bundle = store_package("Vendor.Bundle", "Bundle");
    bundle.is_bundle = true;
    fake.add(bundle);
    let svc = service(&fake);
    let v = svc.list(db.conn(), NOW).unwrap();
    let names: Vec<&str> = v.apps.iter().map(|(_, a)| a.display_name.as_str()).collect();
    assert_eq!(names, ["Calculator", "Weather"], "Store 서명 주 패키지만");
    assert!(v.apps.iter().all(|(_, a)| a.verified.is_none() && a.grade.is_risk()), "재설치 확인 목록이 비어 있어 모두 위험 I");
    assert!(v.running_checked);
    // 목록 밖 패키지의 이름·전체 이름을 식별자로 넣어도 받지 않는다(불변식 3 — 식별자는 목록이 발급한 것만)
    for outsider in ["Windows.Settings_8wekyb3d8bbwe", &full("Windows.Settings"), "Vendor.Runtime_8wekyb3d8bbwe"] {
        let e = svc.remove(db.conn(), &[outsider.to_owned()], &v.preview_token, None, NOW + 1).unwrap_err();
        assert_eq!(e.code, ErrorCode::PreviewExpired, "{outsider}");
    }
    // 목록에 있던 앱이 그 사이 System 서명·프레임워크가 되면 INVALID_REQUEST(D-3 다시 확인)
    let calc = id_of(&v, "Calculator");
    let mut now_system = store_package("Vendor.Calc", "Calculator");
    now_system.signature = SignatureKind::System;
    fake.remove_from_list(&full("Vendor.Calc"));
    fake.add(now_system);
    let e = svc.remove(db.conn(), std::slice::from_ref(&calc), &v.preview_token, None, NOW + 2).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidRequest);
    assert!(fake.removals().is_empty(), "제거 호출 0");
    assert_eq!(rows(db.conn()), 0, "기록 0");
}

// ---------------------------------------------------------------- ② F-33.3 · AC-81 위험 I 토큰

#[test]
fn unverified_apps_need_the_risk_token_and_are_recorded_as_irreversible() {
    let db = common::open_test_db("apps-risk");
    let fake = fake_with_apps();
    let svc = service(&fake);
    let v = svc.list(db.conn(), NOW).unwrap();
    let calc = id_of(&v, "Calculator");
    let weather = id_of(&v, "Weather");
    let ids = vec![calc.clone()];
    // 토큰 없음 / 틀린 토큰 → RISK_NOT_CONFIRMED·제거 0·기록 0
    assert_eq!(svc.remove(db.conn(), &ids, &v.preview_token, None, NOW + 1).unwrap_err().code, ErrorCode::RiskNotConfirmed);
    assert_eq!(svc.remove(db.conn(), &ids, &v.preview_token, Some(&"0".repeat(32)), NOW + 1).unwrap_err().code, ErrorCode::RiskNotConfirmed);
    // 다른 집합(Weather 에 묶인 토큰)으로 Calc 제거 → 거부(토큰은 탄다)
    let other = svc.confirm_risk(std::slice::from_ref(&weather), &v.preview_token, NOW + 2).unwrap();
    assert_eq!(svc.remove(db.conn(), &ids, &v.preview_token, Some(&other), NOW + 3).unwrap_err().code, ErrorCode::RiskNotConfirmed);
    // 묶음에 미확인 앱이 하나 더 섞여도 그 집합의 토큰이 아니면 거부
    let only_calc = svc.confirm_risk(&ids, &v.preview_token, NOW + 4).unwrap();
    let both = vec![calc.clone(), weather.clone()];
    assert_eq!(svc.remove(db.conn(), &both, &v.preview_token, Some(&only_calc), NOW + 5).unwrap_err().code, ErrorCode::RiskNotConfirmed);
    assert!(fake.removals().is_empty(), "경고 창 토큰 없이 제거되는 경로 0");
    assert_eq!(rows(db.conn()), 0);

    // 맞는 토큰 → 제거·기록(위험 I: grade risk, warned 1, irreversible 1, 성공 state irreversible)
    let t = svc.confirm_risk(&ids, &v.preview_token, NOW + 6).unwrap();
    let rep = svc.remove(db.conn(), &ids, &v.preview_token, Some(&t), NOW + 7).unwrap();
    assert_eq!(fake.removals(), vec![full("Vendor.Calc")]);
    let item = &rep.items[0];
    assert_eq!((item.result, item.state, item.error_code), (ChangeResult::Ok, ChangeState::Irreversible, None));
    let r = row(db.conn(), item.change_id);
    assert_eq!((r.0.as_str(), r.1.as_str(), r.2.as_str(), r.3, r.4), ("ok", "irreversible", "risk", 1, 1));
    assert_eq!((r.6.as_deref(), r.7.as_str()), (Some("Vendor.Calc_8wekyb3d8bbwe"), CATALOG_KEY_REMOVE), "target_ref = 패밀리 이름만");
    let (before, after, verified): (String, String, String) = db
        .conn()
        .query_row("SELECT before_json, after_json, verified_json FROM setting_changes WHERE id = ?1", [item.change_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    assert!(before.contains(&full("Vendor.Calc")) && before.contains("1.2.3.0"), "{before}");
    assert_eq!((after.as_str(), verified.as_str()), (r#"{"absent":true}"#, r#"{"absent":true}"#));
    let (risk_items, confirmed, finished): (i64, i64, Option<i64>) = db
        .conn()
        .query_row("SELECT risk_item_count, risk_confirmed_count, finished_at_ms FROM change_batches WHERE id = ?1", [rep.batch_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    assert_eq!((risk_items, confirmed, finished.is_some()), (1, 1, true));
    // 토큰은 1회용 — 같은 토큰으로 다시는 안 된다
    let v2 = svc.list(db.conn(), NOW + 8).unwrap();
    let w2 = id_of(&v2, "Weather");
    assert_eq!(svc.remove(db.conn(), &[w2], &v2.preview_token, Some(&t), NOW + 9).unwrap_err().code, ErrorCode::RiskNotConfirmed);
    // 위험 항목이 없는 요청에는 토큰을 발급하지 않는다
    let fake2 = fake_with_apps();
    let vsvc = verified_service(&fake2);
    let vv = vsvc.list(db.conn(), NOW + 10).unwrap();
    assert_eq!(vsvc.confirm_risk(&[id_of(&vv, "Calculator")], &vv.preview_token, NOW + 11).unwrap_err().code, ErrorCode::InvalidRequest);
}

#[test]
fn verified_apps_are_caution_and_need_no_token() {
    let db = common::open_test_db("apps-verified-flow");
    let fake = fake_with_apps();
    let svc = verified_service(&fake);
    let v = svc.list(db.conn(), NOW).unwrap();
    let calc = v.apps.iter().find(|(_, a)| a.display_name == "Calculator").unwrap();
    assert_eq!((calc.1.verified.map(|x| x.product_id), calc.1.grade.code()), (Some("9WZDNCRFHVJL"), "caution"));
    let rep = svc.remove(db.conn(), std::slice::from_ref(&calc.0), &v.preview_token, None, NOW + 1).unwrap();
    let r = row(db.conn(), rep.items[0].change_id);
    assert_eq!((r.0.as_str(), r.1.as_str(), r.2.as_str(), r.3, r.4), ("ok", "applied", "caution", 0, 0));
}

// ---------------------------------------------------------------- ③ D-2 실행 중

#[test]
fn d2_running_apps_are_never_removed() {
    let db = common::open_test_db("apps-running");
    let fake = fake_with_apps();
    let svc = verified_service(&fake);
    fake.set_running(&[&full("Vendor.Calc").to_uppercase()]);
    let v = svc.list(db.conn(), NOW).unwrap();
    let calc = v.apps.iter().find(|(_, a)| a.display_name == "Calculator").unwrap();
    assert!(calc.1.running, "목록에 실행 중 표시(대소문자 무시)");
    let e = svc.remove(db.conn(), std::slice::from_ref(&calc.0), &v.preview_token, None, NOW + 1).unwrap_err();
    assert_eq!(e.code, ErrorCode::AppRunning);
    assert!(fake.removals().is_empty() && rows(db.conn()) == 0, "제거 호출 0·기록 0");

    // 미확인 앱: 실행 중 거부가 토큰보다 먼저 — 앱을 닫은 뒤 같은 토큰으로 다시 시도할 수 있다
    let weather = id_of(&v, "Weather");
    fake.set_running(&[&full("Vendor.Weather")]);
    let t = svc.confirm_risk(std::slice::from_ref(&weather), &v.preview_token, NOW + 2).unwrap();
    assert_eq!(svc.remove(db.conn(), std::slice::from_ref(&weather), &v.preview_token, Some(&t), NOW + 3).unwrap_err().code, ErrorCode::AppRunning);
    fake.set_running(&[]);
    let rep = svc.remove(db.conn(), std::slice::from_ref(&weather), &v.preview_token, Some(&t), NOW + 4).unwrap();
    assert_eq!(rep.items[0].result, ChangeResult::Ok, "토큰이 헛되이 타지 않았다");

    // 실행 중 검사 자체가 실패 → 제거하지 않는다(fail-closed)
    let v = svc.list(db.conn(), NOW + 5).unwrap();
    fake.set_running_fails(true);
    let calc = id_of(&v, "Calculator");
    assert_eq!(svc.remove(db.conn(), std::slice::from_ref(&calc), &v.preview_token, None, NOW + 6).unwrap_err().code, ErrorCode::Internal);
    assert_eq!(fake.removals(), vec![full("Vendor.Weather")], "그 뒤 제거 호출 없음");
}

#[test]
fn d2_second_check_inside_the_batch_records_app_running_without_a_removal_call() {
    let db = common::open_test_db("apps-running-batch");
    let fake = FakeAppsBackend::new();
    fake.add(store_package("Vendor.Calc", "Calculator"));
    // 목록 검사를 실패시켜(검사 횟수에 넣지 않음) 요청 앞 검사가 첫 번째가 되게 한다
    fake.set_running_fails(true);
    let svc = verified_service(&fake);
    let v = svc.list(db.conn(), NOW).unwrap();
    assert!(!v.running_checked, "검사 실패면 화면은 '실행 중인지 모름'");
    fake.set_running_fails(false);
    fake.start_running_after_first_check(&full("Vendor.Calc"));
    let rep = svc.remove(db.conn(), &[id_of(&v, "Calculator")], &v.preview_token, None, NOW + 1).unwrap();
    let item = &rep.items[0];
    assert_eq!((item.result, item.error_code), (ChangeResult::NotApplied, Some("APP_RUNNING")));
    assert!(fake.removals().is_empty(), "제거 직전 검사가 잡았다 — 제거 호출 0");
    let r = row(db.conn(), item.change_id);
    assert_eq!((r.0.as_str(), r.5.as_deref()), ("not_applied", Some("APP_RUNNING")));
}

// ---------------------------------------------------------------- ④ 실패·남아 있음·접근 거부

#[test]
fn failures_are_closed_codes_and_mark_the_family_as_not_removable() {
    let db = common::open_test_db("apps-fail");
    let fake = fake_with_apps();
    fake.add(store_package("Vendor.Sticky", "Sticky"));
    fake.add(store_package("Vendor.Locked", "Locked"));
    fake.set_outcome(&full("Vendor.Calc"), RemoveOutcome::Failed(0x80073CFA));
    fake.set_outcome(&full("Vendor.Locked"), RemoveOutcome::Failed(0x8007_0005));
    fake.set_sticky(&full("Vendor.Sticky"));
    let svc = AppsService::with_verified_for_test(
        fake.clone(),
        Box::leak(Box::new([
            Verified { family: "Vendor.Calc_8wekyb3d8bbwe", product_id: "9WZDNCRFHVJL", evidence: "reinstall-Vendor.Calc_8wekyb3d8bbwe.json" },
            Verified { family: "Vendor.Sticky_8wekyb3d8bbwe", product_id: "9WZDNCRFHVJK", evidence: "reinstall-Vendor.Sticky_8wekyb3d8bbwe.json" },
            Verified { family: "Vendor.Locked_8wekyb3d8bbwe", product_id: "9WZDNCRFHVJM", evidence: "reinstall-Vendor.Locked_8wekyb3d8bbwe.json" },
        ])),
        Limits::default(),
    );
    let v = svc.list(db.conn(), NOW).unwrap();
    let ids = vec![id_of(&v, "Calculator"), id_of(&v, "Sticky"), id_of(&v, "Locked")];
    let out = handle(&svc, db.conn(), AppsCommand::Remove { package_ids: ids, preview_token: v.preview_token.clone(), risk_token: None }, NOW + 1, Lang::Ko).unwrap();
    let items = out.get("items").and_then(Value::as_array).unwrap();
    let pick = |k: &str, i: usize| items[i].get(k).and_then(Value::as_str).map(str::to_owned);
    assert_eq!((pick("result", 0).as_deref(), pick("error_code", 0).as_deref(), pick("hresult", 0).as_deref()), (Some("failed"), Some("APP_REMOVE_FAILED"), Some("0x80073CFA")));
    assert_eq!(pick("error_text", 0).as_deref(), Some("Windows 가 이 앱의 제거를 거부했습니다 — 제거할 수 없는 앱으로 표시합니다"));
    assert_eq!((pick("result", 1).as_deref(), pick("error_code", 1).as_deref()), (Some("not_applied"), Some("NOT_APPLIED")), "다시 열거해 남아 있음");
    assert_eq!((pick("result", 2).as_deref(), pick("error_code", 2).as_deref()), (Some("failed"), Some("ELEVATION_REQUIRED")), "내 몫이 아님");
    // DB 의 오류 칸은 닫힌 모양(HRESULT 16진·§5.1 코드), 메시지 원문 없음
    let codes: Vec<Option<String>> =
        db.conn().prepare("SELECT error_code FROM setting_changes ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(codes, [Some("0x80073CFA".to_owned()), Some("NOT_APPLIED".to_owned()), Some("ELEVATION_REQUIRED".to_owned())]);
    // 다음 열거에서 실패한 패밀리는 "제거할 수 없음"
    let v2 = svc.list(db.conn(), NOW + 2).unwrap();
    let flag = |d: &str| v2.apps.iter().find(|(_, a)| a.display_name == d).unwrap().1.unremovable;
    assert!(flag("Calculator") && flag("Locked") && !flag("Sticky") && !flag("Weather"));
    let shown = list_value(&v2, Lang::Ko);
    let calc_json = shown.get("apps").and_then(Value::as_array).unwrap().iter().find(|a| a.get("name").and_then(Value::as_str) == Some("Calculator")).unwrap().clone();
    assert_eq!(calc_json.get("unremovable_text").and_then(Value::as_str), Some("제거할 수 없음(전에 Windows 가 거부함)"));
}

// ---------------------------------------------------------------- ⑤ 불변식 3 만료

#[test]
fn stale_ids_tokens_and_updated_packages_are_preview_expired() {
    let db = common::open_test_db("apps-expired");
    let fake = fake_with_apps();
    let svc = verified_service(&fake);
    let v1 = svc.list(db.conn(), NOW).unwrap();
    let old = id_of(&v1, "Calculator");
    let v2 = svc.list(db.conn(), NOW + 1).unwrap();
    assert_eq!(svc.remove(db.conn(), std::slice::from_ref(&old), &v2.preview_token, None, NOW + 2).unwrap_err().code, ErrorCode::PreviewExpired, "이전 목록 식별자");
    let calc = id_of(&v2, "Calculator");
    assert_eq!(svc.remove(db.conn(), std::slice::from_ref(&calc), &v1.preview_token, None, NOW + 2).unwrap_err().code, ErrorCode::PreviewExpired, "이전 토큰");
    let late = NOW + 1 + pcdeck_core::tools::apps::PREVIEW_TTL_MS + 1;
    assert_eq!(svc.remove(db.conn(), std::slice::from_ref(&calc), &v2.preview_token, None, late).unwrap_err().code, ErrorCode::PreviewExpired, "5분");
    // 그 사이 앱이 업데이트됨(전체 이름이 바뀜) → PREVIEW_EXPIRED
    fake.remove_from_list(&full("Vendor.Calc"));
    let mut newer = store_package("Vendor.Calc", "Calculator");
    newer.full_name = "Vendor.Calc_1.2.4.0_x64__8wekyb3d8bbwe".into();
    fake.add(newer);
    assert_eq!(svc.remove(db.conn(), std::slice::from_ref(&calc), &v2.preview_token, None, NOW + 3).unwrap_err().code, ErrorCode::PreviewExpired);
    // 중복·빈 목록은 형식 위반
    assert_eq!(svc.remove(db.conn(), &[calc.clone(), calc.clone()], &v2.preview_token, None, NOW + 3).unwrap_err().code, ErrorCode::InvalidRequest);
    assert!(fake.removals().is_empty() && rows(db.conn()) == 0);
}

// ---------------------------------------------------------------- ⑥ H-1 주입 이름

#[test]
fn h1_injected_display_names_are_normalized_and_flagged() {
    let db = common::open_test_db("apps-h1");
    let fake = FakeAppsBackend::new();
    let mut p = store_package("Vendor.Evil", "<img src=x onerror=alert(1)>\u{202E}exe.mooZ\u{200B}");
    p.publisher = "Pub\u{0007}lisher".into();
    fake.add(p);
    fake.add(store_package("Vendor.Plain", &"가".repeat(80)));
    let svc = service(&fake);
    let v = svc.list(db.conn(), NOW).unwrap();
    let shown = list_value(&v, Lang::En);
    let apps = shown.get("apps").and_then(Value::as_array).unwrap();
    let evil = apps.iter().find(|a| a.get("family").and_then(Value::as_str) == Some("Vendor.Evil_8wekyb3d8bbwe")).unwrap();
    let name = evil.get("name").and_then(Value::as_str).unwrap();
    assert!(!name.contains('\u{202E}') && !name.contains('\u{200B}'), "방향·제로폭 제거: {name:?}");
    assert!(name.contains("<img"), "마크업 글자는 글자 그대로(화면이 textContent 로만 넣는다 — T6)");
    assert_eq!(evil.get("publisher").and_then(Value::as_str), Some("Publisher"));
    assert_eq!(evil.get("altered").and_then(Value::as_bool), Some(true));
    assert_eq!(evil.get("altered_text").and_then(Value::as_str), Some("Some characters could not be shown"));
    let long = apps.iter().find(|a| a.get("family").and_then(Value::as_str) == Some("Vendor.Plain_8wekyb3d8bbwe")).unwrap();
    assert!(long.get("name").and_then(Value::as_str).unwrap().len() <= 128 + 3, "128바이트 상한");
    // 응답에 전체 이름·설치 경로가 없다
    let text = pcdeck_core::json::to_string(&shown);
    assert!(!text.contains("WindowsApps") && !text.contains("1.2.3.0_x64"), "{text}");
    assert_eq!(shown.get("undo_text").and_then(Value::as_str), Some("Undo = reinstall from Store (data inside the app may not come back)"), "AC-83");
}

// ---------------------------------------------------------------- ⑦ L-3 Store 링크 · F-33.6 재설치 감지

#[test]
fn open_store_uses_fixed_links_and_reinstall_marks_the_row_reverted() {
    let db = common::open_test_db("apps-store");
    let fake = fake_with_apps();
    let svc = verified_service(&fake);
    let v = svc.list(db.conn(), NOW).unwrap();
    let calc = id_of(&v, "Calculator");
    let weather = id_of(&v, "Weather");
    svc.open_store(&calc, NOW + 1).unwrap();
    svc.open_store(&weather, NOW + 1).unwrap();
    assert_eq!(
        fake.launches(),
        ["ms-windows-store://pdp/?ProductId=9WZDNCRFHVJL", "ms-windows-store://pdp/?PFN=Vendor.Weather_8wekyb3d8bbwe"],
        "확인 앱 = ProductId, 그 밖 = PFN(고정 접두 + 모양 검사한 값)"
    );
    assert_eq!(svc.open_store("not-an-id", NOW + 1).unwrap_err().code, ErrorCode::PreviewExpired);
    fake.set_launch_result(Ok(false));
    assert_eq!(svc.open_store(&calc, NOW + 1).unwrap_err().code, ErrorCode::Internal);
    fake.set_launch_result(Err(BackendError::Os(5)));
    assert_eq!(svc.open_store(&calc, NOW + 1).unwrap_err().code, ErrorCode::Internal);
    fake.set_launch_result(Ok(true));

    // 제거 → 같은 식별자로 바로 [스토어에서 다시 받기] → 다음 목록의 removed[] 에도 있음
    let rep = svc.remove(db.conn(), std::slice::from_ref(&calc), &v.preview_token, None, NOW + 2).unwrap();
    let change_id = rep.items[0].change_id;
    svc.open_store(&calc, NOW + 3).unwrap();
    assert_eq!(svc.remove(db.conn(), std::slice::from_ref(&calc), &v.preview_token, None, NOW + 3).unwrap_err().code, ErrorCode::InvalidRequest, "제거한 앱 식별자로 다시 제거 = 형식 위반");
    let v2 = svc.list(db.conn(), NOW + 4).unwrap();
    assert_eq!(v2.removed.len(), 1);
    let (rid, r) = &v2.removed[0];
    assert_eq!((r.change_id, r.family.as_deref()), (change_id, Some("Vendor.Calc_8wekyb3d8bbwe")));
    svc.open_store(rid, NOW + 5).unwrap();
    assert_eq!(fake.launches().last().map(String::as_str), Some("ms-windows-store://pdp/?ProductId=9WZDNCRFHVJL"));

    // Store 에서 다시 설치됨(가짜 목록에 다시 넣음) → 다음 목록에서 그 행 reverted, removed[] 에서 빠짐
    fake.add(store_package("Vendor.Calc", "Calculator"));
    let v3 = svc.list(db.conn(), NOW + 6).unwrap();
    assert_eq!((v3.reverted_now, v3.removed.len()), (1, 0));
    assert_eq!(row(db.conn(), change_id).1, "reverted");
    let at: Option<i64> = db.conn().query_row("SELECT reverted_at_ms FROM setting_changes WHERE id = ?1", [change_id], |r| r.get(0)).unwrap();
    assert_eq!(at, Some(NOW + 6));
    let v4 = svc.list(db.conn(), NOW + 7).unwrap();
    assert_eq!(v4.reverted_now, 0, "한 번만");
}

#[test]
fn a_masked_family_gets_no_store_link() {
    let db = common::open_test_db("apps-masked");
    // 사용자 이름 조각(가짜 뒷단 = "tester")이 든 패밀리 → 기록 칸은 가려지고 그 값으로는 링크를 만들지 않는다(L-3)
    let fake = FakeAppsBackend::new();
    fake.add(store_package("Tester.Notes", "Notes"));
    let svc = verified_service(&fake);
    let v = svc.list(db.conn(), NOW).unwrap();
    let id = id_of(&v, "Notes");
    let t = svc.confirm_risk(std::slice::from_ref(&id), &v.preview_token, NOW).unwrap();
    let rep = svc.remove(db.conn(), std::slice::from_ref(&id), &v.preview_token, Some(&t), NOW + 1).unwrap();
    assert_eq!(row(db.conn(), rep.items[0].change_id).6.as_deref(), Some("*.Notes_8wekyb3d8bbwe"), "F-24.18 가림");
    let v2 = svc.list(db.conn(), NOW + 2).unwrap();
    let (rid, r) = &v2.removed[0];
    assert_eq!(r.family, None);
    let before = fake.launches().len();
    assert_eq!(svc.open_store(rid, NOW + 3).unwrap_err().code, ErrorCode::InvalidRequest);
    assert_eq!(fake.launches().len(), before, "링크 실행 0");
}

// ---------------------------------------------------------------- ⑧ M-9 크기 — 고정 드라이브만

#[test]
fn m9_install_folders_off_fixed_drives_are_never_opened() {
    let db = common::open_test_db("apps-m9");
    let fake = FakeAppsBackend::new();
    let mut on_c = store_package("Vendor.OnC", "OnC");
    on_c.installed_path = Some(r"C:\Program Files\WindowsApps\OnC".into());
    let mut on_usb = store_package("Vendor.OnUsb", "OnUsb");
    on_usb.installed_path = Some(r"E:\WindowsApps\OnUsb".into());
    let mut on_unc = store_package("Vendor.OnUnc", "OnUnc");
    on_unc.installed_path = Some(r"\\server\share\OnUnc".into());
    fake.add(on_c);
    fake.add(on_usb);
    fake.add(on_unc);
    fake.set_drive("E:\\", DriveKind::Removable);
    fake.set_size(r"C:\Program Files\WindowsApps\OnC", 4096);
    let svc = service(&fake);
    let v = svc.list(db.conn(), NOW).unwrap();
    let size = |d: &str| v.apps.iter().find(|(_, a)| a.display_name == d).unwrap().1.size_bytes;
    assert_eq!((size("OnC"), size("OnUsb"), size("OnUnc")), (Some(4096), None, None));
    assert_eq!(fake.size_calls(), [r"C:\Program Files\WindowsApps\OnC"], "이동식·네트워크 경로는 열지 않았다");
}

// ---------------------------------------------------------------- ⑨ M-6 막대·패널

#[test]
fn bar_and_panel_side_refuses_apps_commands() {
    let texts = [
        r#"{"v":1,"id":61,"cmd":"tools.apps.list"}"#,
        r#"{"v":1,"id":62,"cmd":"tools.apps.remove","args":{"package_ids":["a"],"preview_token":"t"}}"#,
        r#"{"v":1,"id":63,"cmd":"tools.apps.open_store","args":{"package_id":"a"}}"#,
        r#"{"v":1,"id":64,"cmd":"tools.apps.confirm_risk","args":{"package_ids":["a"],"preview_token":"t"}}"#,
    ];
    for (text, id) in texts.iter().zip(61..) {
        let e = tools::check_text(Bridge::BarPanel, text).unwrap_err();
        assert_eq!((e.error.code, e.id), (ErrorCode::LocalRefused, Some(id)));
        assert_eq!(ModeRequest::decode(text).unwrap_err().error.code, ErrorCode::LocalRefused);
        assert_eq!(OptimizeRequest::decode(text).unwrap_err().error.code, ErrorCode::LocalRefused);
        assert_eq!(decode_any(text).unwrap_err().error.code, ErrorCode::LocalRefused);
        assert!(tools::check_text(Bridge::Dashboard, text).is_ok());
        assert!(AppsRequest::decode(text).unwrap().is_some(), "대시보드 해석기는 받는다");
    }
}

// ---------------------------------------------------------------- ⑩ M-10 시간 초과 · BUSY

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

fn reopen(db: &Database) -> Database {
    Database::open(db.home(), "0.1.0-test", 1_000).unwrap()
}

#[test]
fn tools_timeout_answers_early_keeps_busy_and_settles_when_the_removal_ends() {
    let db = common::open_test_db("apps-timeout");
    let fake = fake_with_apps();
    let limits = Limits { list: Duration::from_secs(10), action: Duration::from_millis(50), give_up: Duration::from_secs(60) };
    let svc = Arc::new(AppsService::with_verified_for_test(fake.clone(), CALC_VERIFIED, limits));
    let listed = handle_limited(Arc::clone(&svc), reopen(&db), AppsCommand::List, NOW, Lang::Ko).unwrap();
    let token = listed.get("preview_token").and_then(Value::as_str).unwrap().to_owned();
    let apps = listed.get("apps").and_then(Value::as_array).unwrap();
    let id = |name: &str| apps.iter().find(|a| a.get("name").and_then(Value::as_str) == Some(name)).and_then(|a| a.get("package_id")).and_then(Value::as_str).unwrap().to_owned();
    let (calc, weather) = (id("Calculator"), id("Weather"));

    fake.set_remove_delay(Duration::from_millis(400));
    let started = std::time::Instant::now();
    let err = handle_limited(
        Arc::clone(&svc),
        reopen(&db),
        AppsCommand::Remove { package_ids: vec![calc], preview_token: token.clone(), risk_token: None },
        NOW + 1,
        Lang::Ko,
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::ToolsTimeout);
    assert!(started.elapsed() < Duration::from_millis(400), "응답이 먼저: {:?}", started.elapsed());
    wait_until("pending 선기록", Duration::from_secs(5), || pending_count(db.conn()) == 1);
    assert!(svc.is_busy());
    let t = svc.confirm_risk(std::slice::from_ref(&weather), &token, NOW + 2).unwrap();
    assert_eq!(svc.remove(db.conn(), std::slice::from_ref(&weather), &token, Some(&t), NOW + 2).unwrap_err().code, ErrorCode::Busy, "그동안 다른 변경은 BUSY");
    // 목록은 막히지 않고 돌고 있는 일의 행을 확정하지 않는다
    let mid = handle(&svc, db.conn(), AppsCommand::List, NOW + 3, Lang::Ko).unwrap();
    assert!(mid.get("apps").is_some());
    assert_eq!(pending_count(db.conn()), 1);
    wait_until("제거 끝", Duration::from_secs(5), || !svc.is_busy());
    assert_eq!(pending_count(db.conn()), 0);
    let ok: i64 = db.conn().query_row("SELECT count(*) FROM setting_changes WHERE result = 'ok' AND state = 'applied'", [], |r| r.get(0)).unwrap();
    assert_eq!(ok, 1, "끝까지 기다려 확정");
    assert_eq!(fake.removals(), vec![full("Vendor.Calc")], "BUSY 로 거부된 제거는 호출 0");
}

// ---------------------------------------------------------------- ⑪ 시작 때 재확정

#[test]
fn recover_settles_only_apps_pending_rows() {
    let db = common::open_test_db("apps-recover");
    let fake = fake_with_apps();
    fake.set_outcome(&full("Vendor.Calc"), RemoveOutcome::Unknown);
    fake.set_outcome(&full("Vendor.Weather"), RemoveOutcome::Unknown);
    let svc = verified_service(&fake);
    let v = svc.list(db.conn(), NOW).unwrap();
    let ids = vec![id_of(&v, "Calculator"), id_of(&v, "Weather")];
    let t = svc.confirm_risk(&ids, &v.preview_token, NOW).unwrap();
    let rep = svc.remove(db.conn(), &ids, &v.preview_token, Some(&t), NOW + 1).unwrap();
    assert!(rep.items.iter().all(|i| i.result == ChangeResult::Pending), "끝을 모르면 pending(결과 모름)");
    let open: i64 = db.conn().query_row("SELECT count(*) FROM change_batches WHERE finished_at_ms IS NULL", [], |r| r.get(0)).unwrap();
    assert_eq!(open, 1, "pending 이 남은 묶음은 닫지 않는다");
    // 다른 도구의 pending 행(시작 프로그램)은 건드리지 않는다
    pcdeck_core::tools::startup::record::insert_pending(
        db.conn(),
        pcdeck_core::winset::types::Origin::Apply,
        pcdeck_core::tools::startup::model::UserSlot::Run,
        "off",
        "Tray",
        Some(r#"{"absent":true}"#),
        r#"{"binary":"030000000000000000000000"}"#,
        None,
        NOW,
    )
    .unwrap();
    // 그 사이 Calc 는 실제로 없어졌고 Weather 는 남아 있다
    fake.remove_from_list(&full("Vendor.Calc"));
    // 열거 실패면 아무것도 바꾸지 않는다
    fake.set_list_fails(true);
    let r0 = svc.recover_pending(db.conn(), NOW + 2).unwrap();
    assert_eq!((r0.ok, r0.not_applied, r0.left_pending), (0, 0, 2));
    fake.set_list_fails(false);
    let r = svc.recover_pending(db.conn(), NOW + 3).unwrap();
    assert_eq!((r.ok, r.not_applied, r.batches_closed), (1, 1, 1));
    let calc_row = row(db.conn(), rep.items[0].change_id);
    let weather_row = row(db.conn(), rep.items[1].change_id);
    assert_eq!((calc_row.0.as_str(), calc_row.1.as_str()), ("ok", "applied"), "확인 앱 성공 = applied");
    assert_eq!((weather_row.0.as_str(), weather_row.1.as_str(), weather_row.5.as_deref()), ("not_applied", "not_applied", Some("NOT_APPLIED")));
    let startup_pending: i64 =
        db.conn().query_row("SELECT count(*) FROM setting_changes WHERE catalog_key LIKE 'tools.startup.%' AND result = 'pending'", [], |r| r.get(0)).unwrap();
    assert_eq!(startup_pending, 1, "시작 프로그램 행은 그대로");
}

// ---------------------------------------------------------------- ⑫ 불변식 5 소스 검사

#[test]
fn no_all_users_removal_path_exists_in_the_sources() {
    let core = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![core.join("tools").join("apps.rs"), core.join("ipc").join("tools").join("apps.rs")];
    for e in std::fs::read_dir(core.join("tools").join("apps")).unwrap().flatten() {
        if e.path().extension().is_some_and(|x| x == "rs") {
            files.push(e.path());
        }
    }
    assert!(files.len() >= 10, "{files:?}");
    // 모든 사용자 제거 옵션·옵션 받는 제거 겹지정·관리자 요청·셸 실행(대소문자 무시로 셋째 묶음)
    let forbidden = ["RemoveForAllUsers", "RemovePackageWithOptionsAsync", "RemovalOptions", "DeferRemovalWhenPackagesAreInUse", "CreateProcess", "WinVerifyTrust"];
    let mut remove_calls = 0;
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap();
        for line in text.lines() {
            let code = line.split("//").next().unwrap_or("");
            for bad in forbidden {
                assert!(!code.contains(bad), "{} 에 {bad}: {line}", f.display());
            }
            let lower = code.to_ascii_lowercase();
            assert!(!lower.contains("shellexecute") && !lower.contains("runas\""), "{}: {line}", f.display());
            remove_calls += code.matches(".RemovePackageAsync(").count();
        }
    }
    assert_eq!(remove_calls, 1, "옵션 없는 제거 호출은 실제 뒷단 한 곳뿐");
}

// ---------------------------------------------------------------- ⑬ 실제 뒷단의 크기 계산(시험 임시 폴더 — 끝나면 가드가 정리)

#[test]
fn real_folder_size_counts_files_and_skips_missing_folders() {
    use pcdeck_core::tools::apps::backend::AppsBackend;
    use pcdeck_core::tools::apps::backend_win::WinAppsBackend;
    let tmp = common::fresh_guard("apps-size");
    let dir = tmp.path().to_path_buf();
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("a.bin"), [0u8; 10]).unwrap();
    std::fs::write(dir.join("sub").join("b.bin"), [0u8; 5]).unwrap();
    assert_eq!(WinAppsBackend.folder_size(dir.to_str().unwrap()), Some(15));
    assert_eq!(WinAppsBackend.folder_size(dir.join("missing").to_str().unwrap()), None);
}
