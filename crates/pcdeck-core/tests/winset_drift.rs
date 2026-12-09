//! R13 T-C 되돌려짐 점검(F-37.2·37.3, SPEC-R13 D-13·D-14 · 불변식 7·8). **가짜 뒷단만**(RG5 — 개발자 계정의 실제 Windows 설정을 바꾸는 시험 0).
//! "Windows 가 되돌림" 은 가짜 레지스트리 값을 시험이 직접 바꾸는 것(`FakeBackend::put` — 쓰기 일지에 남지 않음)으로 흉내 낸다.
//!
//! 덮는 것: 같음 → 알림 0 · 다름 → 상태·이벤트·알림 1 · [무시] 뒤 0 · 쓰기 호출 0 · 2초 상한(가짜 시계)과 다음 회차 이어 보기 · 못 읽는
//! 항목 건너뜀 · 가장 최근 행만 · 24시간 쿨다운 · 설정 끄기 · [다시 적용] = 일반 적용 흐름(`origin='reapply'`, 위험 항목은 토큰 없이 거부).

mod common;
mod winset_support;

use pcdeck_core::alerts::store as alert_store;
use pcdeck_core::db::Database;
use pcdeck_core::i18n::Lang;
use pcdeck_core::ipc::winset::WinsetRequest;
use pcdeck_core::ipc::winset::service::WinsetService;
use pcdeck_core::ipc::{Payload, Response};
use pcdeck_core::json::{self, Value};
use pcdeck_core::settings::store as settings_store;
use pcdeck_core::winset::backend::RegValue;
use pcdeck_core::winset::backend_fake::FakeBackend;
use pcdeck_core::winset::drift::{ack_watch, watch_enabled};
use pcdeck_core::winset::store::drift as ds;
use pcdeck_core::winset::{DriftReport, Engine};
use winset_support::*;

const NOW: i64 = 1_700_000_000_000;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

struct Rig {
    db: Database,
    svc: WinsetService<FakeBackend>,
    fake: FakeBackend,
}

fn rig(name: &str) -> Rig {
    let fake = FakeBackend::new();
    let engine = Engine::with_catalog(fake.clone(), FAKE, 1).expect("가짜 카탈로그");
    Rig { db: common::open_test_db(name), svc: WinsetService::new(engine), fake }
}

impl Rig {
    fn call(&self, cmd: &str, args: &str, now: i64) -> Value {
        let text = format!(r#"{{"v":1,"id":7,"cmd":"{cmd}","args":{args}}}"#);
        let resp = match WinsetRequest::decode(&text) {
            Err(e) => Response::error(e.id, e.error),
            Ok(None) => panic!("묶음 밖 명령: {cmd}"),
            Ok(Some(req)) => match self.svc.handle(self.db.conn(), req.command, now, Lang::Ko) {
                Ok(v) => Response::ok(req.id, Payload::Storage(v)),
                Err(e) => Response::error(Some(req.id), e),
            },
        };
        json::parse(&resp.to_json_in(Lang::Ko)).unwrap()
    }

    fn ok(&self, cmd: &str, args: &str, now: i64) -> Value {
        let v = self.call(cmd, args, now);
        assert!(v.get("error").is_none(), "{cmd} {args}: {}", json::to_string(&v));
        v.get("ok").cloned().unwrap_or(Value::Null)
    }

    fn code(&self, cmd: &str, args: &str, now: i64) -> String {
        let v = self.call(cmd, args, now);
        v.get("error").and_then(|e| e.get("code")).and_then(Value::as_str).unwrap_or_else(|| panic!("오류여야 함: {}", json::to_string(&v))).to_owned()
    }

    /// 미리보기 → 적용(위험 없음).
    fn apply(&self, items: &str, now: i64) {
        let pv = self.ok("winset.preview", &format!(r#"{{"items":{items}}}"#), now);
        let token = pv.get("preview_token").and_then(Value::as_str).unwrap().to_owned();
        self.ok("winset.apply", &format!(r#"{{"preview_token":"{token}"}}"#), now);
    }

    fn check(&self, now: i64) -> DriftReport {
        let mut never = || false;
        self.svc.engine().check_drift(self.db.conn(), now, None, &mut never).unwrap()
    }

    fn n(&self, sql: &str) -> i64 {
        self.db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn state_of(&self, key: &str) -> String {
        self.db
            .conn()
            .query_row("SELECT state FROM setting_changes WHERE catalog_key = ?1 ORDER BY id DESC LIMIT 1", [key], |r| r.get(0))
            .unwrap()
    }
}

fn item(key: &str, dir: &str) -> String {
    format!(r#"{{"key":"{key}","direction":"{dir}"}}"#)
}

const ALERTS: &str = "SELECT count(*) FROM alerts WHERE rule_key = 'settings_reverted'";
const EVENTS: &str = "SELECT count(*) FROM event_log WHERE kind = 'setting_drift'";

/// 같음 → 알림·이벤트 0, 상태 그대로, 쓰기 호출 0.
#[test]
fn same_value_means_no_alert_no_event_and_no_writes() {
    let r = rig("drift-same");
    r.fake.put(&LOC_CAUTION, Some(RegValue::Sz("Light".into())));
    r.apply(&format!("[{},{}]", item("fake.safe", "on"), item("fake.caution", "on")), NOW);
    let writes = r.fake.write_calls();
    let rep = r.check(NOW + 60_000);
    assert_eq!((rep.checked, rep.drifted, rep.skipped, rep.deferred, rep.alert_id), (2, 0, 0, 0, None));
    assert_eq!((r.n(ALERTS), r.n(EVENTS)), (0, 0));
    assert_eq!(r.state_of("fake.safe"), "applied");
    assert_eq!(r.fake.write_calls(), writes, "점검은 쓰기 호출 0(불변식 7)");
    assert_eq!(r.fake.broadcasts(), 0);
}

/// 다름 → 그 행 `reverted_by_windows`·발견 시각, `setting_drift` 1행, 알림 1(키+인자, 두 언어로 풀림), 자동 재적용 0, 쓰기 호출 0.
#[test]
fn changed_value_marks_the_row_logs_one_event_and_raises_one_alert() {
    let r = rig("drift-changed");
    r.fake.put(&LOC_CAUTION, Some(RegValue::Sz("Light".into())));
    r.apply(&format!("[{},{}]", item("fake.safe", "on"), item("fake.caution", "on")), NOW);
    let writes = r.fake.write_calls();
    r.fake.put(&LOC_SAFE, None); // Windows 가 되돌림
    let rep = r.check(NOW + 60_000);
    assert_eq!((rep.checked, rep.drifted), (2, 1));
    let alert = rep.alert_id.expect("알림 1");
    assert_eq!(r.state_of("fake.safe"), "reverted_by_windows");
    assert_eq!(r.state_of("fake.caution"), "applied");
    assert_eq!(
        r.n("SELECT drift_detected_at_ms FROM setting_changes WHERE catalog_key = 'fake.safe' AND state = 'reverted_by_windows'"),
        NOW + 60_000
    );
    let detail: String = r.db.conn().query_row("SELECT detail_json FROM event_log WHERE kind = 'setting_drift'", [], |x| x.get(0)).unwrap();
    assert!(detail.contains(r#""drifted_count":1"#) && detail.contains(r#""checked_count":2"#), "{detail}");
    assert!(!detail.contains("fake."), "항목 키는 detail 에 없다: {detail}");
    assert_eq!((r.n(ALERTS), r.n(EVENTS)), (1, 1));
    assert_eq!(r.n("SELECT count(*) FROM alerts WHERE rule_key = 'settings_reverted' AND severity = 'info' AND state = 'open'"), 1);
    let stored: String = r.db.conn().query_row("SELECT message FROM alerts WHERE id = ?1", [alert], |x| x.get(0)).unwrap();
    assert!(stored.starts_with('{') && stored.contains("settings_reverted.message") && stored.contains(r#""n":"1""#), "키+인자 저장: {stored}");
    assert_eq!(alert_store::message_of(r.db.conn(), alert, Lang::Ko).unwrap().unwrap(), "설정 1개가 원래대로 돌아갔습니다");
    assert_eq!(alert_store::message_of(r.db.conn(), alert, Lang::En).unwrap().unwrap(), "1 of your settings changed back");
    assert_eq!(r.fake.peek(&LOC_SAFE), None, "자동 재적용 0");
    assert_eq!(r.fake.write_calls(), writes, "점검은 쓰기 호출 0(불변식 7)");
    // 같은 행은 다시 점검 대상이 아니다 → 다음 회차에 새 알림·이벤트 없음
    let again = r.check(NOW + DAY + 60_000);
    assert_eq!((again.checked, again.drifted, again.alert_id), (1, 0, None));
    assert_eq!((r.n(ALERTS), r.n(EVENTS)), (1, 1));
}

/// IPC: `winset.drift_list` 1 → `winset.drift_dismiss` → 0, 다시 점검해도 알림 0. 알릴 행이 아닌 id 는 `INVALID_REQUEST`(아무것도 안 바뀜).
#[test]
fn dismiss_stops_the_row_from_being_listed_or_alerted_again() {
    let r = rig("drift-dismiss");
    r.apply(&format!("[{}]", item("fake.safe", "on")), NOW);
    r.fake.put(&LOC_SAFE, Some(RegValue::Dword(7)));
    assert!(r.check(NOW + 1).alert_id.is_some());
    let list = r.ok("winset.drift_list", "{}", NOW + 2);
    let drifts = list.get("drifts").and_then(Value::as_array).unwrap();
    assert_eq!((drifts.len(), list.get("count").and_then(Value::as_i64)), (1, Some(1)));
    let id = drifts[0].get("id").and_then(Value::as_i64).unwrap();
    assert_eq!(drifts[0].get("key").and_then(Value::as_str), Some("fake.safe"));
    assert_eq!(drifts[0].get("can_reapply").and_then(Value::as_bool), Some(true));
    assert_eq!(drifts[0].get("after"), Some(&json::parse(r#"{"dword":1}"#).unwrap()));
    assert_eq!(r.code("winset.drift_dismiss", &format!(r#"{{"change_ids":[{id},999999]}}"#), NOW + 3), "INVALID_REQUEST");
    assert_eq!(r.n("SELECT count(*) FROM setting_changes WHERE drift_dismissed = 1"), 0, "하나라도 틀리면 아무것도 바꾸지 않는다");
    let d = r.ok("winset.drift_dismiss", &format!(r#"{{"change_ids":[{id}]}}"#), NOW + 3);
    assert_eq!(d.get("dismissed").and_then(Value::as_i64), Some(1));
    assert_eq!(r.ok("winset.drift_list", "{}", NOW + 4).get("count").and_then(Value::as_i64), Some(0));
    assert_eq!(r.state_of("fake.safe"), "reverted_by_windows", "[무시] 는 상태를 바꾸지 않는다(03 §4.4)");
    let rep = r.check(NOW + DAY + 10);
    assert_eq!((rep.drifted, rep.alert_id), (0, None));
    assert_eq!((r.n(ALERTS), r.n(EVENTS)), (1, 1), "[무시] 뒤 알림 0");
    assert_eq!(r.code("winset.drift_dismiss", &format!(r#"{{"change_ids":[{id}]}}"#), NOW + 5), "INVALID_REQUEST", "이미 무시한 행");
    // 막대 알림 [무시] 의 길: 알림 시각까지 발견한 행 전부
    r.apply(&format!("[{}]", item("fake.number", "set").replace('}', r#","number":40}"#)), NOW + 2 * DAY);
    r.fake.put(&LOC_NUMBER, Some(RegValue::Dword(10)));
    let a = r.check(NOW + 2 * DAY + 5).alert_id.expect("쿨다운 지남 — 새 알림");
    let (_, at) = alert_store::rule_and_created(r.db.conn(), a).unwrap().unwrap();
    assert_eq!(ds::dismiss_detected_up_to(r.db.conn(), at).unwrap(), 1);
    assert!(ds::active_drifts(r.db.conn()).unwrap().is_empty());
}

/// 2초 상한(가짜 시계 — 항목 하나 읽을 때마다 1초): 두 항목을 본 뒤 멈추고 나머지는 다음 회차가 이어 본다(처음부터 다시가 아니다).
#[test]
fn two_second_budget_defers_the_rest_to_the_next_round() {
    let r = rig("drift-budget");
    r.fake.put(&LOC_CAUTION, Some(RegValue::Sz("Light".into())));
    let number = item("fake.number", "set").replace('}', r#","number":40}"#);
    r.apply(&format!("[{},{},{}]", item("fake.safe", "on"), item("fake.caution", "on"), number), NOW);
    r.fake.put(&LOC_SAFE, None);
    r.fake.put(&LOC_CAUTION, Some(RegValue::Sz("Light".into())));
    r.fake.put(&LOC_NUMBER, Some(RegValue::Dword(5)));
    let fake_clock_ms = std::cell::Cell::new(0u64);
    let mut out_of_time = || {
        let t = fake_clock_ms.get();
        fake_clock_ms.set(t + 1_000);
        t >= pcdeck_core::winset::drift::DRIFT_BUDGET_MS
    };
    let first = r.svc.engine().check_drift(r.db.conn(), NOW + 60_000, None, &mut out_of_time).unwrap();
    assert_eq!((first.checked, first.drifted, first.deferred), (2, 2, 1));
    let cursor = first.cursor.clone().expect("멈춘 곳");
    // 키 순서(caution·number·safe) 중 앞의 둘만 봤다
    assert_eq!((r.state_of("fake.caution").as_str(), r.state_of("fake.safe").as_str()), ("reverted_by_windows", "applied"));
    let mut never = || false;
    let second = r.svc.engine().check_drift(r.db.conn(), NOW + DAY, Some(&cursor), &mut never).unwrap();
    assert_eq!((second.checked, second.drifted, second.deferred, second.cursor), (1, 1, 0, None));
    assert_eq!(r.n("SELECT count(*) FROM setting_changes WHERE state = 'reverted_by_windows'"), 3);
}

/// 사용자 권한으로 못 읽는 항목은 건너뛴다(`checked_count` 에 넣지 않음 — 권한 확인 없음). PC 전체 몫 행은 대상이 아니다.
#[test]
fn unreadable_items_are_skipped_and_not_counted() {
    let r = rig("drift-unreadable");
    r.fake.put(&LOC_CAUTION, Some(RegValue::Sz("Light".into())));
    r.apply(&format!("[{},{},{}]", item("fake.safe", "on"), item("fake.caution", "on"), item("fake.mixed", "on")), NOW);
    r.fake.fail_read("Theme", 5); // 접근 거부
    r.fake.put(&LOC_SAFE, None);
    let rep = r.check(NOW + 60_000);
    assert_eq!((rep.checked, rep.drifted, rep.skipped), (2, 1, 1), "safe·mixed(사용자 몫) 비교, caution 건너뜀");
    assert_eq!(r.state_of("fake.caution"), "applied");
    let detail: String = r.db.conn().query_row("SELECT detail_json FROM event_log WHERE kind = 'setting_drift'", [], |x| x.get(0)).unwrap();
    assert!(detail.contains(r#""checked_count":2"#), "{detail}");
    assert_eq!(r.n("SELECT count(*) FROM setting_changes WHERE scope = 'machine' AND state = 'reverted_by_windows'"), 0);
}

/// 가장 최근 행만: 되돌리기 묶음 뒤에는(새 행이 가장 최근) 값이 달라도 대상이 아니다. 다시 적용하면 새 적용 행이 대상이 된다.
#[test]
fn only_the_latest_row_of_an_item_is_checked() {
    let r = rig("drift-latest");
    r.apply(&format!("[{}]", item("fake.safe", "on")), NOW);
    r.ok("winset.revert", r#"{"all":true}"#, NOW + 1);
    r.fake.put(&LOC_SAFE, Some(RegValue::Dword(1)));
    let rep = r.check(NOW + 2);
    assert_eq!((rep.checked, rep.drifted), (0, 0));
    r.apply(&format!("[{}]", item("fake.safe", "on")), NOW + 3);
    r.fake.put(&LOC_SAFE, None);
    assert_eq!(r.check(NOW + 4).drifted, 1);
}

/// 24시간 쿨다운: 24시간 안의 두 번째 발견은 새 알림 대신 `suppressed_count` +1, 24시간 뒤에는 새 알림(인자 = 지금 알릴 행 수).
#[test]
fn alerts_have_a_twenty_four_hour_cooldown() {
    let r = rig("drift-cooldown");
    r.fake.put(&LOC_CAUTION, Some(RegValue::Sz("Light".into())));
    r.apply(&format!("[{}]", item("fake.safe", "on")), NOW);
    r.fake.put(&LOC_SAFE, None);
    let first = r.check(NOW + 1).alert_id.expect("첫 알림");
    r.apply(&format!("[{}]", item("fake.caution", "on")), NOW + HOUR);
    r.fake.put(&LOC_CAUTION, Some(RegValue::Sz("Light".into())));
    let rep = r.check(NOW + 2 * HOUR);
    assert_eq!((rep.drifted, rep.alert_id), (1, None));
    assert_eq!(r.n(ALERTS), 1);
    assert_eq!(r.n(&format!("SELECT suppressed_count FROM alerts WHERE id = {first}")), 1);
    assert_eq!(r.n(EVENTS), 2, "이벤트는 발견마다");
    let number = item("fake.number", "set").replace('}', r#","number":40}"#);
    r.apply(&format!("[{number}]"), NOW + DAY);
    r.fake.put(&LOC_NUMBER, Some(RegValue::Dword(0)));
    let later = r.check(NOW + DAY + 1).alert_id.expect("24시간 뒤 새 알림");
    assert_eq!(r.n(ALERTS), 2);
    assert_eq!(alert_store::message_of(r.db.conn(), later, Lang::Ko).unwrap().unwrap(), "설정 3개가 원래대로 돌아갔습니다");
}

/// 설정 `settings_drift_watch`: 기본 켬, 0 이면 꺼짐(앱의 점검은 레지스트리를 읽지 않는다 — `winset_job::check_drift`), ack 는 `winset_engine`.
#[test]
fn watch_setting_defaults_on_and_can_be_turned_off() {
    let mut db = common::open_test_db("drift-setting");
    assert!(watch_enabled(db.conn()), "기본 1");
    settings_store::set(db.conn(), "settings_drift_watch", "0", NOW).unwrap();
    assert!(!watch_enabled(db.conn()));
    assert!(matches!(ack_watch(db.conn_mut(), false, NOW + 1), Ok(pcdeck_core::settings::AckOutcome::Applied)));
    assert!(settings_store::set(db.conn(), "settings_drift_watch", "2", NOW).is_err());
}

/// [다시 적용] = 일반 적용 흐름: 미리보기(`reapply`) → 적용 → `origin='reapply'` 묶음의 새 `applied` 행, 목록에서 빠짐(옛 행 상태는 그대로).
#[test]
fn reapply_goes_through_the_normal_apply_path_with_origin_reapply() {
    let r = rig("drift-reapply");
    let number = item("fake.number", "set").replace('}', r#","number":40}"#);
    r.apply(&format!("[{number}]"), NOW);
    r.fake.put(&LOC_NUMBER, Some(RegValue::Dword(10)));
    r.check(NOW + 1);
    let id = ds::active_drifts(r.db.conn()).unwrap()[0].id;
    assert_eq!(r.code("winset.preview", r#"{"reapply":[999999]}"#, NOW + 2), "INVALID_REQUEST");
    let pv = r.ok("winset.preview", &format!(r#"{{"reapply":[{id}]}}"#), NOW + 2);
    let token = pv.get("preview_token").and_then(Value::as_str).unwrap().to_owned();
    let done = r.ok("winset.apply", &format!(r#"{{"preview_token":"{token}"}}"#), NOW + 3);
    let batch = done.get("batch_id").and_then(Value::as_i64).unwrap();
    assert_eq!(r.n(&format!("SELECT count(*) FROM change_batches WHERE id = {batch} AND origin = 'reapply'")), 1);
    assert_eq!(r.fake.peek(&LOC_NUMBER), Some(RegValue::Dword(40)), "그때 바꾼 숫자로");
    assert_eq!(r.state_of("fake.number"), "applied");
    assert_eq!(r.n(&format!("SELECT count(*) FROM setting_changes WHERE id = {id} AND state = 'reverted_by_windows'")), 1);
    assert!(ds::active_drifts(r.db.conn()).unwrap().is_empty());
    // 다시 적용한 행도 점검 대상(origin reapply)
    r.fake.put(&LOC_NUMBER, Some(RegValue::Dword(10)));
    assert_eq!(r.check(NOW + 4).drifted, 1);
}

/// 위험 항목의 [다시 적용] 은 경고 창의 1회용 토큰 없이 실행되지 않는다(불변식 8) — 거부되면 쓰기·묶음 0.
#[test]
fn risky_reapply_needs_the_warning_token() {
    let r = rig("drift-risk");
    let pv = r.ok("winset.preview", &format!(r#"{{"items":[{}]}}"#, item("fake.risk", "on")), NOW);
    let token = pv.get("preview_token").and_then(Value::as_str).unwrap().to_owned();
    let c = r.ok("winset.confirm_risk", &format!(r#"{{"preview_token":"{token}","keys":["fake.risk"]}}"#), NOW);
    let rt = c.get("risk_token").and_then(Value::as_str).unwrap().to_owned();
    r.ok("winset.apply", &format!(r#"{{"preview_token":"{token}","risk_token":"{rt}"}}"#), NOW);
    r.fake.put(&LOC_RISK, Some(RegValue::Dword(1)));
    r.check(NOW + 1);
    let id = ds::active_drifts(r.db.conn()).unwrap()[0].id;
    let batches = r.n("SELECT count(*) FROM change_batches");
    let writes = r.fake.write_calls();
    let pv = r.ok("winset.preview", &format!(r#"{{"reapply":[{id}]}}"#), NOW + 2);
    assert_eq!(pv.get("risk_items").and_then(Value::as_array).map(Vec::len), Some(1));
    let token = pv.get("preview_token").and_then(Value::as_str).unwrap().to_owned();
    assert_eq!(r.code("winset.apply", &format!(r#"{{"preview_token":"{token}"}}"#), NOW + 3), "RISK_NOT_CONFIRMED");
    assert_eq!((r.n("SELECT count(*) FROM change_batches"), r.fake.write_calls()), (batches, writes), "거부 = 쓰기·묶음 0");
    let c = r.ok("winset.confirm_risk", &format!(r#"{{"preview_token":"{token}","keys":["fake.risk"]}}"#), NOW + 4);
    let rt = c.get("risk_token").and_then(Value::as_str).unwrap().to_owned();
    r.ok("winset.apply", &format!(r#"{{"preview_token":"{token}","risk_token":"{rt}"}}"#), NOW + 5);
    assert_eq!(r.fake.peek(&LOC_RISK), Some(RegValue::Dword(0)));
    assert_eq!(r.n("SELECT count(*) FROM change_batches WHERE origin = 'reapply'"), 1);
}
