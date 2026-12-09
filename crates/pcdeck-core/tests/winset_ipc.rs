//! R9-T3 IPC 명령 `winset.*`·`i18n.table` — 해석(엄격한 인자)·명령별 정상/오류·미리보기 토큰(1회용·5분)·위험 확인 흐름(AC-74 ②③)·
//! 되돌리기·응답에 레지스트리 위치 0(IF-12). 가짜 뒷단만 쓴다(RG5). 언어는 `to_json_in` 으로 명시한다(프로세스 전역을 바꾸지 않음).

mod common;
mod winset_support;

use pcdeck_core::db::Database;
use pcdeck_core::i18n::{self, Lang};
use pcdeck_core::ipc::winset::WinsetRequest;
use pcdeck_core::ipc::winset::service::{PREVIEW_TTL_MS, WinsetService};
use pcdeck_core::ipc::{Payload, Response};
use pcdeck_core::json::{self, Value};
use pcdeck_core::winset::backend::{Backend, Edition, RegLocation, RegRoot, RegValue};
use pcdeck_core::winset::backend_fake::FakeBackend;
use pcdeck_core::winset::catalog::{Action, Direction, Item, ItemScope, Op, RegData, Target};
use pcdeck_core::winset::types::{Grade, RiskReasons, Scope};
use pcdeck_core::winset::Engine;
use std::cell::RefCell;
use winset_support::*;

const LOC_RISK2: RegLocation = RegLocation { root: RegRoot::CurrentUser, path: "Software\\pcdeck-fake\\Risk2", name: "Guard2" };

/// 위험 항목을 하나 더(부분 제외 시험 — AC-74 ②): on = 위험 S, off = 안전.
const RISK2: Item = base(
    "fake.risk2",
    ItemScope::User,
    &[
        Direction {
            name: "on",
            grade: Grade::Risk,
            risk_reasons: RiskReasons::new(true, false, false),
            irreversible: false,
            warn_key: Some("warn.fake.risk2.on"),
            revert: Some("off"),
        },
        Direction { name: "off", grade: Grade::Safe, risk_reasons: RiskReasons::NONE, irreversible: false, warn_key: None, revert: Some("on") },
    ],
    &[Action { scope: Scope::User, target: Target::Registry(LOC_RISK2), ops: &[("on", Op::Set(RegData::Dword(0))), ("off", Op::Set(RegData::Dword(1)))] }],
);

static CATALOG: &[Item] = &[SAFE, CAUTION, RISK, RISK2, MIXED, NUMBER];

struct Rig {
    db: Database,
    svc: WinsetService<FakeBackend>,
    fake: FakeBackend,
    /// 받은 응답 글자 전부(위치 누출 검사용)
    seen: RefCell<Vec<String>>,
}

fn rig(name: &str) -> Rig {
    let fake = FakeBackend::new();
    let engine = Engine::with_catalog(fake.clone(), CATALOG, 1).expect("가짜 카탈로그는 정적 검사 통과");
    Rig { db: common::open_test_db(name), svc: WinsetService::new(engine), fake, seen: RefCell::new(Vec::new()) }
}

impl Rig {
    /// 요청 글자 → 해석 → 처리 → 응답 JSON(해석 단계 오류도 응답으로).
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
        let out = resp.to_json_in(Lang::Ko);
        self.seen.borrow_mut().push(out.clone());
        json::parse(&out).unwrap()
    }

    fn ok(&self, cmd: &str, args: &str, now: i64) -> Value {
        let v = self.call(cmd, args, now);
        assert!(v.get("error").is_none(), "{cmd} {args}: {}", json::to_string(&v));
        v.get("ok").cloned().unwrap_or(Value::Null)
    }

    fn code(&self, cmd: &str, args: &str, now: i64) -> String {
        let v = self.call(cmd, args, now);
        v.get("error").unwrap_or_else(|| panic!("오류여야 함: {cmd} {args}: {}", json::to_string(&v))).get("code").and_then(Value::as_str).unwrap().to_owned()
    }

    fn preview(&self, items: &str, now: i64) -> String {
        let v = self.ok("winset.preview", &format!(r#"{{"items":{items}}}"#), now);
        v.get("preview_token").and_then(Value::as_str).unwrap().to_owned()
    }
}

fn i(v: &Value, k: &str) -> i64 {
    v.get(k).and_then(Value::as_i64).unwrap_or_else(|| panic!("{k} 없음: {}", json::to_string(v)))
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or_else(|| panic!("{k} 없음: {}", json::to_string(v)))
}

fn arr<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).and_then(Value::as_array).unwrap_or_else(|| panic!("{k} 배열 없음: {}", json::to_string(v)))
}

fn item(key: &str, dir: &str) -> String {
    format!(r#"{{"key":"{key}","direction":"{dir}"}}"#)
}

// ---------------------------------------------------------------- 카탈로그·상태

#[test]
fn catalog_lists_items_with_conditions_and_no_values() {
    let r = rig("wsipc-catalog");
    let v = r.ok("winset.catalog", "{}", 1);
    assert_eq!(i(&v, "catalog_version"), 1);
    let items = arr(&v, "items");
    assert_eq!(items.len(), CATALOG.len());
    let by = |k: &str| items.iter().find(|x| s(x, "key") == k).unwrap();
    let risk = by("fake.risk");
    assert_eq!(s(risk, "category"), "privacy");
    assert_eq!(s(risk, "scope"), "user");
    let dirs = arr(risk, "directions");
    let wipe = dirs.iter().find(|d| s(d, "name") == "wipe").unwrap();
    assert_eq!((s(wipe, "grade"), s(wipe, "risk_reasons")), ("risk", "I"));
    assert_eq!(wipe.get("irreversible").and_then(Value::as_bool), Some(true));
    assert_eq!(s(wipe, "warn"), "warn.fake.risk.wipe", "표에 없는 키는 키 그대로(누락이 눈에 띈다)");
    assert!(wipe.get("revert_to").unwrap().is_null());
    assert_eq!(s(by("fake.mixed"), "scope"), "mixed");
    let number = by("fake.number").get("value").unwrap();
    assert_eq!((s(number, "kind"), i(number, "min"), i(number, "max"), i(number, "step")), ("number", 0, 100, 5));
    assert_eq!(s(by("fake.caution").get("value").unwrap(), "kind"), "enum");
    let ev = by("fake.safe").get("evidence").unwrap();
    assert!(s(ev, "url").starts_with("https://learn.microsoft.com/"));
    assert_eq!(by("fake.safe").get("available").and_then(Value::as_bool), Some(true));
    // 현재 값은 카탈로그 응답에 없다(상태·미리보기 몫)
    r.fake.put(&LOC_SAFE, Some(RegValue::Dword(1)));
    let again = r.ok("winset.catalog", "{}", 2);
    assert_eq!(json::to_string(&again), json::to_string(&v), "값이 바뀌어도 카탈로그 응답은 같다");

    // 조건: Home 판은 caution 항목을 Windows 가 무시 → 흐림 + 이유
    let mut sys = r.fake.system_info();
    sys.edition = Edition::Home;
    r.fake.set_system(sys);
    let home = r.ok("winset.catalog", "{}", 3);
    let caution = arr(&home, "items").iter().find(|x| s(x, "key") == "fake.caution").unwrap().clone();
    assert_eq!(caution.get("available").and_then(Value::as_bool), Some(false));
    assert_eq!(s(&caution, "unavailable_reason"), "ignored_here");
    assert_eq!(s(&caution, "unavailable_text"), "이 PC 에서는 Windows 가 이 설정을 무시합니다");
}

#[test]
fn status_reads_current_values_and_filters_by_category() {
    let r = rig("wsipc-status");
    r.fake.put(&LOC_SAFE, Some(RegValue::Dword(1)));
    let v = r.ok("winset.status", "{}", 1);
    let st = arr(&v, "statuses");
    assert_eq!(st.len(), CATALOG.len());
    let safe = st.iter().find(|x| s(x, "key") == "fake.safe").unwrap();
    assert_eq!((s(safe, "state"), s(safe, "current_direction")), ("applied", "on"));
    let mixed = st.iter().find(|x| s(x, "key") == "fake.mixed").unwrap();
    assert_eq!(mixed.get("machine_unread").and_then(Value::as_bool), Some(true));
    assert_eq!(s(mixed, "state"), "not_applied");
    // 범주 거르기: 가짜 항목은 모두 privacy, ux 에는 없다
    assert_eq!(arr(&r.ok("winset.status", r#"{"category":"privacy"}"#, 2), "statuses").len(), CATALOG.len());
    assert!(arr(&r.ok("winset.status", r#"{"category":"ux"}"#, 3), "statuses").is_empty());
}

// ---------------------------------------------------------------- 미리보기·적용

#[test]
fn preview_then_apply_happy_path_with_one_time_token() {
    let r = rig("wsipc-apply");
    r.fake.put(&LOC_CAUTION, Some(RegValue::Sz("Light".into())));
    let items = format!("[{},{}]", item("fake.safe", "on"), item("fake.caution", "on"));
    let v = r.ok("winset.preview", &format!(r#"{{"items":{items}}}"#), 1_000);
    let rows = arr(&v, "rows");
    assert_eq!(rows.len(), 2);
    let safe = rows.iter().find(|x| s(x, "key") == "fake.safe").unwrap();
    assert_eq!(json::to_string(safe.get("current").unwrap()), r#"{"absent":true}"#);
    assert_eq!(json::to_string(safe.get("target").unwrap()), r#"{"dword":1}"#);
    assert!(safe.get("blocked").unwrap().is_null());
    assert_eq!(s(safe, "apply_effect"), "immediate");
    assert_eq!(s(safe, "apply_effect_text"), "바로 반영됩니다");
    assert!(arr(&v, "risk_items").is_empty());
    assert_eq!(v.get("needs_elevation").and_then(Value::as_bool), Some(false));
    assert_eq!(i(&v, "expires_at_ms"), 1_000 + PREVIEW_TTL_MS);
    // 미리보기는 쓰지 않는다
    assert!(r.fake.writes().is_empty());
    let token = s(&v, "preview_token").to_owned();

    let done = r.ok("winset.apply", &format!(r#"{{"preview_token":"{token}"}}"#), 2_000);
    let counts = done.get("counts").unwrap();
    assert_eq!((i(counts, "ok"), i(counts, "failed"), i(counts, "skipped"), i(counts, "declined")), (2, 0, 0, 0));
    assert_eq!(s(&done, "result_line"), "2개 적용됨 · 0개 적용 안 됨 · 0개 실패 · 0개 건너뜀");
    for row in arr(&done, "rows") {
        assert_eq!((s(row, "result"), s(row, "state")), ("ok", "applied"));
        assert!(row.get("error_code").unwrap().is_null());
    }
    assert_eq!(r.fake.peek(&LOC_SAFE), Some(RegValue::Dword(1)));
    // 1회용 — 같은 토큰은 다시 못 쓴다
    assert_eq!(r.code("winset.apply", &format!(r#"{{"preview_token":"{token}"}}"#), 2_001), "PREVIEW_EXPIRED");
    assert_eq!(i(&done, "batch_id"), 1);
}

#[test]
fn preview_token_expires_after_five_minutes_and_wrong_tokens_are_refused() {
    let r = rig("wsipc-expire");
    let token = r.preview(&format!("[{}]", item("fake.safe", "on")), 0);
    assert_eq!(r.code("winset.apply", r#"{"preview_token":"00000000000000000000000000000000"}"#, 1), "PREVIEW_EXPIRED");
    assert_eq!(r.code("winset.apply", &format!(r#"{{"preview_token":"{token}"}}"#), PREVIEW_TTL_MS + 1), "PREVIEW_EXPIRED");
    assert!(r.fake.writes().is_empty(), "만료된 토큰은 아무것도 쓰지 않는다");
    // 만료로 자리가 비었으니 같은 토큰은 이제 없음 — 새 미리보기가 필요하다
    let again = r.preview(&format!("[{}]", item("fake.safe", "on")), 10);
    assert_ne!(again, token);
    // 정확히 5분은 아직 유효
    assert_eq!(i(&r.ok("winset.apply", &format!(r#"{{"preview_token":"{again}"}}"#), 10 + PREVIEW_TTL_MS), "batch_id"), 1);
    // 새 미리보기는 이전 토큰을 지운다(자리는 하나)
    let a = r.preview(&format!("[{}]", item("fake.safe", "off")), 20);
    let b = r.preview(&format!("[{}]", item("fake.safe", "on")), 21);
    assert_eq!(r.code("winset.apply", &format!(r#"{{"preview_token":"{a}"}}"#), 22), "PREVIEW_EXPIRED");
    assert_eq!(i(&r.ok("winset.apply", &format!(r#"{{"preview_token":"{b}"}}"#), 23), "batch_id"), 2);
}

#[test]
fn preview_rejects_values_outside_the_catalog_as_invalid_request() {
    let r = rig("wsipc-invalid");
    let bad = [
        item("no.such.key", "on"),                                                   // 카탈로그 밖 키
        item("fake.safe", "sideways"),                                               // 없는 방향
        r#"{"key":"fake.safe","direction":"on","number":5}"#.to_owned(),             // 숫자 항목이 아닌데 숫자
        r#"{"key":"fake.number","direction":"set"}"#.to_owned(),                     // 숫자 항목인데 숫자 없음
        r#"{"key":"fake.number","direction":"set","number":101}"#.to_owned(),        // 범위 밖
        r#"{"key":"fake.number","direction":"set","number":7}"#.to_owned(),          // 단위(step 5) 밖
        r#"{"key":"fake.number","direction":"set","number":-5}"#.to_owned(),
    ];
    for b in bad {
        assert_eq!(r.code("winset.preview", &format!(r#"{{"items":[{b}]}}"#), 1), "INVALID_REQUEST", "{b}");
    }
    let dup = format!("[{},{}]", item("fake.safe", "on"), item("fake.safe", "off"));
    assert_eq!(r.code("winset.preview", &format!(r#"{{"items":{dup}}}"#), 1), "INVALID_REQUEST");
    let ok = r.ok("winset.preview", r#"{"items":[{"key":"fake.number","direction":"set","number":15}]}"#, 1);
    assert_eq!(json::to_string(arr(&ok, "rows")[0].get("target").unwrap()), r#"{"dword":15}"#);
    assert!(r.fake.writes().is_empty() && common_rows(&r) == 0, "거부·미리보기는 아무것도 쓰지 않는다");
}

fn common_rows(r: &Rig) -> i64 {
    r.db.conn().query_row("SELECT count(*) FROM setting_changes", [], |x| x.get(0)).unwrap()
}

#[test]
fn apply_that_is_busy_keeps_the_preview_token() {
    let r = rig("wsipc-busy");
    let token = r.preview(&format!("[{}]", item("fake.safe", "on")), 1);
    let guard = r.svc.engine().try_lock().unwrap();
    assert_eq!(r.code("winset.apply", &format!(r#"{{"preview_token":"{token}"}}"#), 2), "BUSY");
    assert_eq!(r.code("winset.revert", r#"{"all":true}"#, 2), "INVALID_REQUEST", "되돌릴 행이 없으면 먼저 거부(잠금과 무관)");
    drop(guard);
    assert_eq!(i(&r.ok("winset.apply", &format!(r#"{{"preview_token":"{token}"}}"#), 3), "batch_id"), 1, "BUSY 로 거부돼도 토큰은 남는다");
}

// ---------------------------------------------------------------- 위험 확인

/// AC-74 ③: 위험 항목을 위험 토큰 없이 `winset.apply` → `RISK_NOT_CONFIRMED`, 변경 0(묶음·행·쓰기 0, 안전 항목도 안 바뀜).
/// 거부된 뒤에도 미리보기 토큰은 남아 경고 창을 거쳐 다시 부를 수 있다.
#[test]
fn risk_item_without_a_risk_token_is_refused_and_nothing_changes() {
    let r = rig("wsipc-risk-none");
    let items = format!("[{},{}]", item("fake.risk", "on"), item("fake.safe", "on"));
    let v = r.ok("winset.preview", &format!(r#"{{"items":{items}}}"#), 1);
    let token = s(&v, "preview_token").to_owned();
    let risks = arr(&v, "risk_items");
    assert_eq!(risks.len(), 1);
    assert_eq!((s(&risks[0], "key"), s(&risks[0], "risk_reasons")), ("fake.risk", "S"));
    assert_eq!(v.get("has_irreversible").and_then(Value::as_bool), Some(false));
    assert!(v.get("irreversible_first_line").unwrap().is_null());

    assert_eq!(r.code("winset.apply", &format!(r#"{{"preview_token":"{token}"}}"#), 2), "RISK_NOT_CONFIRMED");
    // 다른 값·엉뚱한 토큰도 같다
    assert_eq!(r.code("winset.apply", &format!(r#"{{"preview_token":"{token}","risk_token":"{}"}}"#, "0".repeat(32)), 3), "RISK_NOT_CONFIRMED");
    assert!(r.fake.writes().is_empty());
    assert_eq!(common_rows(&r), 0);
    assert_eq!(r.db.conn().query_row::<i64, _, _>("SELECT count(*) FROM change_batches", [], |x| x.get(0)).unwrap(), 0);

    // 경고 창 [실행]
    let c = r.ok("winset.confirm_risk", &format!(r#"{{"preview_token":"{token}","keys":["fake.risk"]}}"#), 4);
    let risk_token = s(&c, "risk_token").to_owned();
    assert_eq!(arr(&c, "excluded_keys").len(), 0);
    let done = r.ok("winset.apply", &format!(r#"{{"preview_token":"{token}","risk_token":"{risk_token}"}}"#), 5);
    assert_eq!(i(done.get("counts").unwrap(), "ok"), 2);
    assert_eq!(r.fake.peek(&LOC_RISK), Some(RegValue::Dword(0)));
}

/// I 등급 위험 항목: 미리보기가 첫 줄 "되돌릴 수 없습니다" 를 낸다.
#[test]
fn irreversible_risk_adds_the_fixed_first_line() {
    let r = rig("wsipc-irrev");
    let v = r.ok("winset.preview", &format!(r#"{{"items":[{}]}}"#, item("fake.risk", "wipe")), 1);
    assert_eq!(v.get("has_irreversible").and_then(Value::as_bool), Some(true));
    assert_eq!(s(&v, "irreversible_first_line"), "되돌릴 수 없습니다");
    let row = &arr(&v, "rows")[0];
    assert_eq!(row.get("revertible").and_then(Value::as_bool), Some(false));
    assert_eq!(s(row, "revert"), "되돌릴 수 없는 항목입니다");
    let en = {
        let text = format!(r#"{{"v":1,"id":1,"cmd":"winset.preview","args":{{"items":[{}]}}}}"#, item("fake.risk", "wipe"));
        let req = WinsetRequest::decode(&text).unwrap().unwrap();
        r.svc.handle(r.db.conn(), req.command, 2, Lang::En).unwrap()
    };
    assert_eq!(s(&en, "irreversible_first_line"), "This cannot be undone");
    assert_eq!(s(&arr(&en, "rows")[0], "revert"), "This item cannot be undone");
}

/// AC-74 ②: 위험 둘 + 안전 하나, 경고 창에서 위험 하나의 체크를 해제([실행] 은 남은 하나만) → 나머지만 적용, 뺀 항목은 `skipped`.
#[test]
fn unchecked_risk_item_is_skipped_and_the_rest_applies() {
    let r = rig("wsipc-risk-partial");
    r.fake.put(&LOC_RISK2, Some(RegValue::Dword(1)));
    let items = format!("[{},{},{}]", item("fake.risk", "on"), item("fake.risk2", "on"), item("fake.safe", "on"));
    let token = r.preview(&items, 1);
    // 위험이 아닌 키·미리보기에 없는 키·중복은 확인할 수 없다
    for keys in [r#"["fake.safe"]"#, r#"["fake.number"]"#, r#"["fake.risk","fake.risk"]"#] {
        assert_eq!(r.code("winset.confirm_risk", &format!(r#"{{"preview_token":"{token}","keys":{keys}}}"#), 2), "INVALID_REQUEST", "{keys}");
    }
    let c = r.ok("winset.confirm_risk", &format!(r#"{{"preview_token":"{token}","keys":["fake.risk"]}}"#), 3);
    assert_eq!(arr(&c, "excluded_keys")[0].as_str(), Some("fake.risk2"));
    let rt = s(&c, "risk_token").to_owned();
    let done = r.ok("winset.apply", &format!(r#"{{"preview_token":"{token}","risk_token":"{rt}"}}"#), 4);
    let counts = done.get("counts").unwrap();
    assert_eq!((i(counts, "ok"), i(counts, "skipped")), (2, 1));
    let row = |k: &str| arr(&done, "rows").iter().find(|x| s(x, "key") == k).unwrap().clone();
    assert_eq!(s(&row("fake.risk2"), "result"), "skipped");
    assert_eq!(s(&row("fake.risk"), "result"), "ok");
    assert_eq!(r.fake.peek(&LOC_RISK2), Some(RegValue::Dword(1)), "뺀 항목의 값은 그대로");
    assert_eq!(r.fake.peek(&LOC_RISK), Some(RegValue::Dword(0)));
}

/// 다른 미리보기의 위험 토큰은 통하지 않는다(키 집합이 묶여 있다).
#[test]
fn risk_token_of_another_preview_is_refused() {
    let r = rig("wsipc-risk-other");
    let t1 = r.preview(&format!("[{}]", item("fake.risk", "on")), 1);
    let c = r.ok("winset.confirm_risk", &format!(r#"{{"preview_token":"{t1}","keys":["fake.risk"]}}"#), 2);
    let rt = s(&c, "risk_token").to_owned();
    let t2 = r.preview(&format!("[{},{}]", item("fake.risk", "on"), item("fake.risk2", "on")), 3);
    assert_eq!(r.code("winset.apply", &format!(r#"{{"preview_token":"{t2}","risk_token":"{rt}"}}"#), 4), "RISK_NOT_CONFIRMED");
    assert!(r.fake.writes().is_empty());
}

// ---------------------------------------------------------------- 변경 기록·되돌리기

#[test]
fn history_lists_rows_newest_first_and_revert_by_ids_batch_and_all() {
    let r = rig("wsipc-history");
    let t = r.preview(&format!("[{},{}]", item("fake.safe", "on"), item("fake.mixed", "on")), 1_000);
    let done = r.ok("winset.apply", &format!(r#"{{"preview_token":"{t}"}}"#), 2_000);
    let batch = i(&done, "batch_id");
    // 혼합 항목의 PC 전체 몫 행 = 건너뜀(ELEVATION_REQUIRED) — R9 에서는 사용자 몫만 실행
    let machine = arr(&done, "rows").iter().find(|x| s(x, "key") == "fake.mixed" && s(x, "scope") == "machine").unwrap().clone();
    assert_eq!((s(&machine, "result"), s(&machine, "error_code")), ("skipped", "ELEVATION_REQUIRED"));

    let h = r.ok("winset.history", "{}", 3_000);
    let ch = arr(&h, "changes");
    assert_eq!(ch.len(), 3);
    assert!(i(&ch[0], "id") > i(&ch[2], "id"), "새것부터");
    let safe = ch.iter().find(|x| s(x, "key") == "fake.safe").unwrap();
    assert_eq!((s(safe, "origin"), s(safe, "state"), s(safe, "result")), ("apply", "applied", "ok"));
    assert_eq!(i(safe, "batch_started_ms"), 2_000);
    assert_eq!(safe.get("can_revert").and_then(Value::as_bool), Some(true));
    assert_eq!(json::to_string(safe.get("verified").unwrap()), r#"{"dword":1}"#);
    assert_eq!(s(safe, "name"), "fake.name");
    let skipped = ch.iter().find(|x| s(x, "scope") == "machine").unwrap();
    assert_eq!(skipped.get("can_revert").and_then(Value::as_bool), Some(false));
    assert_eq!(arr(&r.ok("winset.history", r#"{"filter":{"limit":1}}"#, 3_001), "changes").len(), 1);
    assert_eq!(arr(&r.ok("winset.history", r#"{"filter":{"revertible_only":true}}"#, 3_002), "changes").len(), 2);

    // 항목 하나 되돌리기 → 새 묶음, 원래 행은 reverted
    let safe_id = i(safe, "id");
    let back = r.ok("winset.revert", &format!(r#"{{"change_ids":[{safe_id}]}}"#), 4_000);
    assert_eq!(i(back.get("counts").unwrap(), "ok"), 1);
    assert_ne!(i(&back, "batch_id"), batch, "되돌리기는 새 묶음");
    assert_eq!(r.fake.peek(&LOC_SAFE), None, "원래 값(없음)으로");
    let h2 = r.ok("winset.history", "{}", 5_000);
    let orig = arr(&h2, "changes").iter().find(|x| i(x, "id") == safe_id).unwrap().clone();
    assert_eq!((s(&orig, "state"), orig.get("can_revert").and_then(Value::as_bool)), ("reverted", Some(false)));
    assert_eq!(i(&orig, "revert_batch_id"), i(&back, "batch_id"));
    assert_eq!(r.code("winset.revert", &format!(r#"{{"change_ids":[{safe_id}]}}"#), 5_001), "INVALID_REQUEST", "이미 되돌린 행");
    assert_eq!(r.code("winset.revert", r#"{"change_ids":[99999]}"#, 5_002), "INVALID_REQUEST", "없는 행");

    // 묶음 되돌리기(남은 혼합 항목 사용자 몫)·전체 되돌리기
    let by_batch = r.ok("winset.revert", &format!(r#"{{"batch_id":{batch}}}"#), 6_000);
    assert_eq!(i(by_batch.get("counts").unwrap(), "ok"), 1);
    let t = r.preview(&format!("[{}]", item("fake.caution", "on")), 7_000);
    r.ok("winset.apply", &format!(r#"{{"preview_token":"{t}"}}"#), 7_001);
    let all = r.ok("winset.revert", r#"{"all":true}"#, 8_000);
    assert_eq!(i(all.get("counts").unwrap(), "ok"), 1);
    assert_eq!(r.code("winset.revert", r#"{"all":true}"#, 8_001), "INVALID_REQUEST", "되돌릴 행이 더 없음");
    let origin: String = r.db.conn().query_row("SELECT origin FROM change_batches ORDER BY id DESC LIMIT 1", [], |x| x.get(0)).unwrap();
    assert_eq!(origin, "revert_all");
}

/// F-24.11: 되돌리는 방향이 위험이면(off 의 되돌리기 = on) 경고 창을 거친다 — `confirm_risk` 의 되돌리기 형.
#[test]
fn risky_revert_needs_the_confirmation_flow() {
    let r = rig("wsipc-revert-risk");
    let t = r.preview(&format!("[{}]", item("fake.risk", "off")), 1);
    let done = r.ok("winset.apply", &format!(r#"{{"preview_token":"{t}"}}"#), 2);
    let id = i(&arr(&done, "rows")[0], "change_id");
    let h = r.ok("winset.history", "{}", 3);
    assert_eq!(arr(&h, "changes")[0].get("risky_revert").and_then(Value::as_bool), Some(true));

    let req = format!(r#"{{"change_ids":[{id}]}}"#);
    assert_eq!(r.code("winset.revert", &req, 4), "RISK_NOT_CONFIRMED");
    assert_eq!(r.code("winset.confirm_risk", &format!(r#"{{"revert":{req},"keys":["fake.safe"]}}"#), 5), "INVALID_REQUEST", "키 집합이 다르면 거부");
    let c = r.ok("winset.confirm_risk", &format!(r#"{{"revert":{req},"keys":["fake.risk"]}}"#), 6);
    let rt = s(&c, "risk_token").to_owned();
    let back = r.ok("winset.revert", &format!(r#"{{"change_ids":[{id}],"risk_token":"{rt}"}}"#), 7);
    assert_eq!(i(back.get("counts").unwrap(), "ok"), 1);
    // 위험 되돌리기가 아닌 요청은 확인할 것이 없다
    let t = r.preview(&format!("[{}]", item("fake.safe", "on")), 8);
    let done = r.ok("winset.apply", &format!(r#"{{"preview_token":"{t}"}}"#), 9);
    let sid = i(&arr(&done, "rows")[0], "change_id");
    assert_eq!(r.code("winset.confirm_risk", &format!(r#"{{"revert":{{"change_ids":[{sid}]}},"keys":["fake.safe"]}}"#), 10), "INVALID_REQUEST");
}

#[test]
fn mark_revert_done_only_for_failed_reverts() {
    let r = rig("wsipc-markdone");
    let t = r.preview(&format!("[{}]", item("fake.safe", "on")), 1);
    let done = r.ok("winset.apply", &format!(r#"{{"preview_token":"{t}"}}"#), 2);
    let id = i(&arr(&done, "rows")[0], "change_id");
    assert_eq!(r.code("winset.mark_revert_done", &format!(r#"{{"change_id":{id}}}"#), 3), "INVALID_REQUEST", "적용 상태 행은 해당 없음");
    assert_eq!(r.code("winset.mark_revert_done", r#"{"change_id":424242}"#, 3), "INVALID_REQUEST");
    // 되돌리기가 실패하면 revert_failed → [완료로 표시]
    r.fake.fail_set("SafeValue", 5);
    let back = r.ok("winset.revert", &format!(r#"{{"change_ids":[{id}]}}"#), 4);
    assert_eq!(i(back.get("counts").unwrap(), "failed"), 1);
    let h = r.ok("winset.history", "{}", 5);
    let row = arr(&h, "changes").iter().find(|x| i(x, "id") == id).unwrap().clone();
    assert_eq!((s(&row, "state"), row.get("can_mark_done").and_then(Value::as_bool)), ("revert_failed", Some(true)));
    assert_eq!(r.ok("winset.mark_revert_done", &format!(r#"{{"change_id":{id}}}"#), 6).get("marked").and_then(Value::as_bool), Some(true));
    let h = r.ok("winset.history", "{}", 7);
    assert_eq!(s(arr(&h, "changes").iter().find(|x| i(x, "id") == id).unwrap(), "state"), "reverted");
}

// ---------------------------------------------------------------- 언어 표·위치 누출

#[test]
fn i18n_table_returns_the_same_table_in_either_language() {
    let r = rig("wsipc-table");
    let ko = r.ok("i18n.table", r#"{"lang":"ko"}"#, 1);
    let en = r.ok("i18n.table", r#"{"lang":"en"}"#, 1);
    let default = r.ok("i18n.table", "{}", 1);
    assert_eq!((s(&ko, "lang"), s(&en, "lang"), s(&default, "lang")), ("ko", "en", "ko"));
    assert_eq!((i(&ko, "version"), i(&en, "version")), (i18n::TABLE_VERSION, i18n::TABLE_VERSION));
    let (tk, te) = (ko.get("table").unwrap().as_object().unwrap(), en.get("table").unwrap().as_object().unwrap());
    assert_eq!(i(&ko, "count"), i64::try_from(tk.len()).unwrap());
    assert_eq!(tk.keys().collect::<Vec<_>>(), te.keys().collect::<Vec<_>>(), "두 언어의 키 집합이 같다");
    assert_eq!(tk.len(), i18n::entries().count());
    assert_eq!(tk.get("error.risk_not_confirmed").and_then(Value::as_str), Some("위험 항목은 경고 창에서 확인해야 실행됩니다"));
    assert_eq!(te.get("error.risk_not_confirmed").and_then(Value::as_str), Some("High-risk items need confirmation in the warning dialog"));
}

/// 응답 어디에도 레지스트리 위치(HKCU·HKLM·역슬래시·Software·키 경로·값 이름)가 없다(IF-12, F-24.18).
#[test]
fn no_response_contains_a_registry_location() {
    let r = rig("wsipc-leak");
    r.ok("winset.catalog", "{}", 1);
    r.ok("winset.status", "{}", 1);
    let items = format!("[{},{},{},{}]", item("fake.safe", "on"), item("fake.caution", "on"), item("fake.mixed", "on"), item("fake.risk", "on"));
    let t = r.preview(&items, 2);
    let c = r.ok("winset.confirm_risk", &format!(r#"{{"preview_token":"{t}","keys":["fake.risk"]}}"#), 3);
    let rt = s(&c, "risk_token").to_owned();
    r.ok("winset.apply", &format!(r#"{{"preview_token":"{t}","risk_token":"{rt}"}}"#), 4);
    r.ok("winset.history", "{}", 5);
    r.ok("winset.revert", r#"{"all":true}"#, 6).get("rows").unwrap();
    r.ok("i18n.table", "{}", 7);
    // 오류 응답도 같다
    r.code("winset.preview", r#"{"items":[{"key":"nope","direction":"on"}]}"#, 8);
    r.code("winset.apply", r#"{"preview_token":"x"}"#, 8);
    let seen = r.seen.borrow();
    assert!(seen.len() >= 10);
    let forbidden =
        ["HKCU", "HKLM", "HKEY", "\\", "Software", "software", "pcdeck-fake", "SafeValue", "MixUser", "MixMachine", "Guard", "Guard2", "Delay", "Theme"];
    let leaks = |text: &str| forbidden.iter().find(|f| text.contains(**f)).copied();
    // 음성 대조군: 위치가 실린 응답이라면 이 검사가 잡는다
    assert_eq!(leaks(r#"{"ok":{"path":"HKCU\\Software\\x"}}"#), Some("HKCU"));
    assert_eq!(leaks(r#"{"ok":{"name":"SafeValue"}}"#), Some("SafeValue"));
    for text in seen.iter() {
        if let Some(f) = leaks(text) {
            panic!("응답에 위치 문자열 {f:?}: {}", &text[..text.len().min(200)]);
        }
    }
}

#[test]
fn engine_logic_is_not_reimplemented_here_apply_never_runs_without_engine_checks() {
    // 변조한 미리보기 입력은 엔진이 다시 검사한다: 미리보기 뒤 DB 의 전 값을 바꿔도(되돌리기 시 형식 위반) 거부
    let r = rig("wsipc-tamper");
    let t = r.preview(&format!("[{}]", item("fake.caution", "on")), 1);
    let done = r.ok("winset.apply", &format!(r#"{{"preview_token":"{t}"}}"#), 2);
    let id = i(&arr(&done, "rows")[0], "change_id");
    r.db.conn().execute("UPDATE setting_changes SET before_json = '{\"sz\":\"C:\\\\Users\\\\x\"}' WHERE id = ?1", [id]).unwrap();
    assert_eq!(r.code("winset.revert", &format!(r#"{{"change_ids":[{id}]}}"#), 3), "INVALID_REQUEST");
}
