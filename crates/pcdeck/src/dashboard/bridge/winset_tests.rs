//! 다리의 Windows 설정·언어 명령 (R9-T4) — 봉투를 한 번 풀어 `winset.*`·`i18n.table` 을 코어로 보내는 길, 서비스가 없을 때, 가짜 뒷단 위에서
//! 미리보기 → 위험 확인 → 적용 → 변경 기록 → 되돌리기 흐름, 응답에 레지스트리 위치가 없음, 그리고 화면 자기 시험이 따르는 **응답 모양 고정**
//! (`tests/r9/winset_payload_shapes.json` — `PCDECK_UPDATE_SHAPES=1` 로 이 시험을 돌리면 다시 쓴다). 실제 레지스트리는 어느 시험도 만지지 않는다(RG5):
//! 엔진은 늘 `AppBackend::Fake`(메모리)이고, 데이터 폴더는 %TEMP% 아래 새 폴더(R-018 — 프로세스 끝에 정리).

use super::*;
use crate::dashboard::winset_job::{self, AppBackend};
use pcdeck_core::home::{DataHome, ENV_HOME, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::json::{self, Value};
use pcdeck_core::winset::Engine as WinEngine;
use pcdeck_core::winset::backend::{RegLocation, RegRoot, RegValue};
use pcdeck_core::winset::backend_fake::FakeBackend;
use pcdeck_core::winset::catalog::{
    Action, ApplyEffect, Category, Conditions, Direction, Evidence, Item, ItemScope, Op, PolicyNotice, ReadRule, RegData, Recommended, Target,
    TextKeys, ValueSpec,
};
use pcdeck_core::winset::types::{Grade, RiskReasons, Scope};
use std::path::PathBuf;

struct NoHost;

impl Host for NoHost {
    fn mode_engine(&mut self) -> Result<Arc<Engine>, CoreError> {
        panic!("Windows 설정 시험은 모드 엔진을 부르지 않는다")
    }
    fn overview(&mut self) -> Result<Overview, CoreError> {
        panic!("Windows 설정 시험은 R1 명령을 부르지 않는다")
    }
    fn processes_top(&mut self, _: usize) -> Result<Payload, CoreError> {
        panic!("Windows 설정 시험은 R1 명령을 부르지 않는다")
    }
    fn config_get(&mut self, _: Option<&[String]>) -> Result<Vec<SettingEntry>, CoreError> {
        panic!("Windows 설정 시험은 R1 명령을 부르지 않는다")
    }
    fn config_set(&mut self, _: &str, _: &str) -> Result<SettingEntry, CoreError> {
        panic!("Windows 설정 시험은 R1 명령을 부르지 않는다")
    }
    fn diagnostics(&mut self) -> Result<Payload, CoreError> {
        panic!("Windows 설정 시험은 R1 명령을 부르지 않는다")
    }
    fn safemode_clear(&mut self) -> Result<bool, CoreError> {
        panic!("Windows 설정 시험은 R1 명령을 부르지 않는다")
    }
    fn subscribe_overview(&mut self) {
        panic!("Windows 설정 시험은 R1 명령을 부르지 않는다")
    }
}

const LOC_SAFE: RegLocation = RegLocation { root: RegRoot::CurrentUser, path: "Software\\pcdeck-fake\\Safe", name: "SafeValue" };
const LOC_RISK: RegLocation = RegLocation { root: RegRoot::CurrentUser, path: "Software\\pcdeck-fake\\Risk", name: "Guard" };
const LOC_MIX_USER: RegLocation = RegLocation { root: RegRoot::CurrentUser, path: "Software\\pcdeck-fake\\Mixed", name: "MixUser" };
const LOC_MIX_MACHINE: RegLocation = RegLocation { root: RegRoot::LocalMachine, path: "Software\\pcdeck-fake\\Mixed", name: "MixMachine" };
const LOC_NUMBER: RegLocation = RegLocation { root: RegRoot::CurrentUser, path: "Software\\pcdeck-fake\\Number", name: "Delay" };
const EVIDENCE: Evidence = Evidence { title: "Fake doc (test)", url: "https://learn.microsoft.com/en-us/windows/fake-test", checked: "2026-11-29" };

const fn dir(name: &'static str, grade: Grade, reasons: RiskReasons, warn: Option<&'static str>, revert: Option<&'static str>) -> Direction {
    Direction { name, grade, risk_reasons: reasons, irreversible: reasons.i, warn_key: warn, revert }
}

const fn item(key: &'static str, scope: ItemScope, directions: &'static [Direction], actions: &'static [Action]) -> Item {
    Item {
        key,
        compare_id: "",
        category: Category::Privacy,
        tags: &["winset.fake.tag"],
        scope,
        conditions: Conditions::NONE,
        directions,
        value: ValueSpec::Switch,
        actions,
        read: ReadRule { applied_direction: "on" },
        ignored_when: &[],
        apply_effect: ApplyEffect::Immediate,
        policy_managed_notice: PolicyNotice { flag: false, apps: &[] },
        recommended: Recommended { flag: false, reason_key: "" },
        text: TextKeys { name_key: "fake.name", desc_key: "fake.desc", loss_key: None, revert_key: "fake.revert" },
        evidence_ref: EVIDENCE,
    }
}

const SWITCH: &[Direction] = &[
    dir("on", Grade::Safe, RiskReasons::NONE, None, Some("off")),
    dir("off", Grade::Safe, RiskReasons::NONE, None, Some("on")),
];

const SAFE: Item = item(
    "fake.safe",
    ItemScope::User,
    SWITCH,
    &[Action { scope: Scope::User, target: Target::Registry(LOC_SAFE), ops: &[("on", Op::Set(RegData::Dword(1))), ("off", Op::Delete)] }],
);

/// on = 위험 S(되돌리기 = off 안전), off = 안전(되돌리기 = on → 되돌리기도 위험).
const RISK: Item = item(
    "fake.risk",
    ItemScope::User,
    &[
        dir("on", Grade::Risk, RiskReasons::new(true, false, false), Some("warn.fake.risk.on"), Some("off")),
        dir("off", Grade::Safe, RiskReasons::NONE, None, Some("on")),
    ],
    &[Action { scope: Scope::User, target: Target::Registry(LOC_RISK), ops: &[("on", Op::Set(RegData::Dword(0))), ("off", Op::Set(RegData::Dword(1)))] }],
);

const MIXED: Item = item(
    "fake.mixed",
    ItemScope::Mixed,
    SWITCH,
    &[
        Action { scope: Scope::User, target: Target::Registry(LOC_MIX_USER), ops: &[("on", Op::Set(RegData::Dword(1))), ("off", Op::Set(RegData::Dword(0)))] },
        Action { scope: Scope::Machine, target: Target::Registry(LOC_MIX_MACHINE), ops: &[("on", Op::Set(RegData::Dword(1))), ("off", Op::Set(RegData::Dword(0)))] },
    ],
);

const NUMBER: Item = Item {
    value: ValueSpec::Number { min: 0, max: 100, step: 5, unit: "ms" },
    read: ReadRule { applied_direction: "set" },
    ..item(
        "fake.number",
        ItemScope::User,
        &[dir("set", Grade::Safe, RiskReasons::NONE, None, Some("set"))],
        &[Action { scope: Scope::User, target: Target::Registry(LOC_NUMBER), ops: &[("set", Op::SetNumber)] }],
    )
};

static CATALOG: &[Item] = &[SAFE, RISK, MIXED, NUMBER];

fn test_home(name: &str) -> DataHome {
    let root = crate::test_dir::fresh_path("pcdeck-bin-unit-winset", name);
    crate::test_dir::own(&root);
    std::fs::create_dir_all(&root).unwrap();
    DataHome::resolve(
        RunMode::Test,
        &MapEnv::default().with(ENV_HOME, root.as_os_str()),
        ProtectedRoots { production: std::env::temp_dir().join("pcdeck-bin-unit-fake-prod"), others: Vec::new(), broad: Vec::new() },
    )
    .unwrap()
}

/// 가짜 뒷단 엔진을 서비스 자리에 넣는다. 돌려주는 가짜는 같은 메모리 레지스트리를 나눠 쓴다.
fn install(name: &str) -> FakeBackend {
    let fake = FakeBackend::new();
    let engine = WinEngine::with_catalog(AppBackend::Fake(fake.clone()), CATALOG, 1).expect("가짜 카탈로그는 정적 검사를 통과");
    winset_job::install_for_test(Some(engine), &test_home(name));
    fake
}

fn ask(cmd: &str, args: &str) -> Value {
    let text = if args.is_empty() { format!(r#"{{"v":1,"id":7,"cmd":"{cmd}"}}"#) } else { format!(r#"{{"v":1,"id":7,"cmd":"{cmd}","args":{args}}}"#) };
    json::parse(&handle(&text, &mut NoHost)).unwrap()
}

fn ok(cmd: &str, args: &str) -> Value {
    let v = ask(cmd, args);
    v.get("ok").cloned().unwrap_or_else(|| panic!("{cmd} {args}: {}", json::to_string(&v)))
}

fn code(cmd: &str, args: &str) -> String {
    let v = ask(cmd, args);
    v.get("error").and_then(|e| e.get("code")).and_then(Value::as_str).unwrap_or_else(|| panic!("오류여야 함 {cmd} {args}: {}", json::to_string(&v))).to_owned()
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or_else(|| panic!("{k} 없음: {}", json::to_string(v)))
}

/// 봉투를 한 번 풀어 이름으로 묶음을 고르는 순서 — 서비스가 없을 때·모르는 이름·인자 오류. 이 시험이 끝나면 서비스 자리는 비어 있다.
#[test]
fn winset_commands_route_through_one_envelope_and_the_service_slot() {
    let _g = winset_job::test_lock();
    winset_job::install_for_test(None, &test_home("empty"));
    // 서비스 없음 → 작업 스레드 길로 가지 않고 LOCAL_REFUSED (화면이 오류 한 줄을 보인다)
    assert_eq!(code("winset.catalog", ""), "LOCAL_REFUSED");
    assert_eq!(code("winset.status", ""), "LOCAL_REFUSED");
    // 문구 표는 서비스가 없어도 준다(화면 스레드, 메모리 표) — 언어를 명시하면 프로세스 전역 언어와 무관
    let ko = ok("i18n.table", r#"{"lang":"ko"}"#);
    let en = ok("i18n.table", r#"{"lang":"en"}"#);
    assert_eq!(text(&ko, "lang"), "ko");
    assert_eq!(text(&en, "lang"), "en");
    let cancel = |t: &Value| t.get("table").and_then(|x| x.get("winset.warn.button_cancel")).and_then(Value::as_str).map(str::to_owned);
    assert_eq!(cancel(&ko).as_deref(), Some("취소"));
    assert_eq!(cancel(&en).as_deref(), Some("Cancel"));
    assert_eq!(ko.get("count").and_then(Value::as_i64), en.get("count").and_then(Value::as_i64), "두 언어의 키 수가 같다");
    // 해석 오류는 서비스 유무와 무관 — 모르는 인자·빈 목록 → INVALID_REQUEST, 이 회차에서 구현하지 않는 명령 → UNSUPPORTED_TYPE
    assert_eq!(code("winset.catalog", r#"{"x":1}"#), "INVALID_REQUEST");
    assert_eq!(code("winset.preview", r#"{"items":[]}"#), "INVALID_REQUEST");
    assert_eq!(code("winset.apply", r#"{"preview_token":"a","who":"remote"}"#), "INVALID_REQUEST", "요청자를 나타내는 인자는 없다(F-00.18)");
    assert_eq!(code("winset.restore_point_create", ""), "UNSUPPORTED_TYPE");
    assert_eq!(code("winset.drift_list", ""), "LOCAL_REFUSED", "R13 T-C 부터 있는 명령 — 서비스가 없으면 거부");
    assert_eq!(code("i18n.table", r#"{"lang":"fr"}"#), "INVALID_REQUEST");
    // 서비스가 있으면 작업 스레드 길(화면 스레드에서 레지스트리·DB 를 만지지 않는다)
    let _fake = install("route");
    for (cmd, args) in [("winset.catalog", ""), ("winset.status", ""), ("winset.history", "")] {
        let text = if args.is_empty() { format!(r#"{{"v":1,"id":3,"cmd":"{cmd}"}}"#) } else { format!(r#"{{"v":1,"id":3,"cmd":"{cmd}","args":{args}}}"#) };
        match route(&text, &mut NoHost) {
            Routed::Mode(job) => assert_eq!(job.command_name(), cmd),
            _ => panic!("{cmd} 는 작업 스레드 길이어야 한다"),
        }
    }
    // 문구 표는 서비스가 있어도 화면 스레드에서 바로
    assert!(matches!(route(r#"{"v":1,"id":4,"cmd":"i18n.table"}"#, &mut NoHost), Routed::Reply(_)));
    winset_job::install_for_test(None, &test_home("empty2"));
}

/// 가짜 뒷단 위의 전체 흐름 — 위험 항목은 확인 토큰 없이 실행되지 않고, 쓴 곳은 메모리 레지스트리뿐이며, 응답에 위치가 없다.
#[test]
fn winset_flow_through_the_bridge_touches_only_the_fake_backend() {
    let _g = winset_job::test_lock();
    let fake = install("flow");
    let mut seen = Vec::new();
    let mut call = |cmd: &str, args: &str| {
        let v = ask(cmd, args);
        seen.push(json::to_string(&v));
        v
    };
    let cat = call("winset.catalog", "");
    assert_eq!(cat.get("ok").and_then(|o| o.get("items")).and_then(Value::as_array).map(Vec::len), Some(CATALOG.len()));
    let pv = call("winset.preview", r#"{"items":[{"key":"fake.safe","direction":"on"},{"key":"fake.risk","direction":"on"},{"key":"fake.mixed","direction":"on"}]}"#);
    let pv = pv.get("ok").cloned().expect("미리보기");
    let token = text(&pv, "preview_token").to_owned();
    assert_eq!(pv.get("risk_items").and_then(Value::as_array).map(Vec::len), Some(1));
    // 위험 항목이 든 묶음은 확인 토큰 없이 실행되지 않고 아무것도 쓰지 않는다
    let refused = call("winset.apply", &format!(r#"{{"preview_token":"{token}"}}"#));
    assert_eq!(refused.get("error").and_then(|e| e.get("code")).and_then(Value::as_str), Some("RISK_NOT_CONFIRMED"), "{}", json::to_string(&refused));
    assert!(fake.writes().is_empty(), "거부된 묶음은 아무것도 쓰지 않는다");
    let risk = call("winset.confirm_risk", &format!(r#"{{"preview_token":"{token}","keys":["fake.risk"]}}"#));
    let risk_token = text(risk.get("ok").unwrap(), "risk_token").to_owned();
    let done = call("winset.apply", &format!(r#"{{"preview_token":"{token}","risk_token":"{risk_token}"}}"#));
    let done = done.get("ok").cloned().expect("적용");
    let counts = done.get("counts").unwrap();
    assert_eq!(counts.get("ok").and_then(Value::as_i64), Some(3), "안전 1 + 위험 1 + 혼합의 사용자 몫 1");
    assert_eq!(counts.get("skipped").and_then(Value::as_i64), Some(1), "혼합의 PC 전체 몫은 이 버전에서 실행하지 않는다");
    assert_eq!(fake.peek(&LOC_SAFE), Some(RegValue::Dword(1)), "쓴 곳은 가짜 뒷단(메모리)");
    assert_eq!(fake.peek(&LOC_MIX_MACHINE), None, "PC 전체 몫은 쓰지 않았다");
    // 변경 기록 → 되돌리기 → 원래 값
    let hist = call("winset.history", "");
    let changes = hist.get("ok").and_then(|o| o.get("changes")).and_then(Value::as_array).unwrap().len();
    assert!(changes >= 4, "묶음의 행이 모두 기록에 있다: {changes}");
    let batch = done.get("batch_id").and_then(Value::as_i64).unwrap();
    let back = call("winset.revert", &format!(r#"{{"batch_id":{batch}}}"#));
    assert!(back.get("ok").is_some(), "{}", json::to_string(&back));
    assert_eq!(fake.peek(&LOC_SAFE), None, "되돌리면 원래 값(없음)");
    // 응답 어디에도 레지스트리 위치(IF-12 — 카탈로그 actions 는 코드 안에만)가 없다
    for s in &seen {
        assert!(!s.contains("pcdeck-fake") && !s.contains("Software\\\\") && !s.contains("SafeValue") && !s.contains("MixMachine"), "위치 누출: {s}");
    }
    winset_job::install_for_test(None, &test_home("flow-end"));
}

// ---------------------------------------------------------------- 응답 모양 고정 (tests/r9/winset_payload_shapes.json)

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tests").join("r9").join("winset_payload_shapes.json")
}

/// 변경 값(03 §4.1 "변경 값" 규약 — `{absent}`·`{dword}`·`{qword}`·`{sz}`·배열·null)은 값마다 모양이 달라 종류를 따지지 않는다.
const FREE_VALUES: [&str; 5] = ["current", "target", "before", "after", "verified"];

/// 모양 = 객체 → 키별 모양, 배열 → 첫 원소의 모양, 수 → "number", 글자 → "string", 참거짓 → "bool", null → null(종류를 따지지 않음).
fn shape(v: &Value) -> Value {
    match v {
        Value::Null => Value::Null,
        Value::Bool(_) => Value::from("bool"),
        Value::Number(_) => Value::from("number"),
        Value::String(_) => Value::from("string"),
        Value::Array(a) => Value::Array(a.first().map(shape).into_iter().collect()),
        Value::Object(o) => {
            Value::Object(o.iter().map(|(k, x)| (k.clone(), if FREE_VALUES.contains(&k.as_str()) { Value::Null } else { shape(x) })).collect())
        }
    }
}

/// `catalog` 응답에서 `value.kind` 가 같은 항목만 남긴 사본 — 종류마다 `value` 모양이 달라 변형(variant)을 따로 둔다.
fn catalog_of_kind(cat: &Value, kind: &str) -> Value {
    let mut v = cat.clone();
    if let Value::Object(o) = &mut v
        && let Some(Value::Array(items)) = o.get_mut("items")
    {
        items.retain(|i| i.get("value").and_then(|x| x.get("kind")).and_then(Value::as_str) == Some(kind));
    }
    v
}

fn shapes() -> Value {
    let fake = install("shapes");
    let cat = ok("winset.catalog", "");
    let status = ok("winset.status", "");
    let pv = ok("winset.preview", r#"{"items":[{"key":"fake.safe","direction":"on"},{"key":"fake.risk","direction":"on"},{"key":"fake.mixed","direction":"on"},{"key":"fake.number","direction":"set","number":10}]}"#);
    let token = text(&pv, "preview_token").to_owned();
    let risk = ok("winset.confirm_risk", &format!(r#"{{"preview_token":"{token}","keys":["fake.risk"]}}"#));
    let applied = ok("winset.apply", &format!(r#"{{"preview_token":"{token}","risk_token":"{}"}}"#, text(&risk, "risk_token")));
    let batch = applied.get("batch_id").and_then(Value::as_i64).unwrap();
    let hist = ok("winset.history", "");
    let reverted = ok("winset.revert", &format!(r#"{{"batch_id":{batch}}}"#));
    // 되돌리는 방향이 위험인 행(위험 항목의 'off' 를 적용한 뒤)의 되돌리기 확인 — `risky_revert` 가 참인 기록 한 행
    let pv2 = ok("winset.preview", r#"{"items":[{"key":"fake.risk","direction":"off"}]}"#);
    ok("winset.apply", &format!(r#"{{"preview_token":"{}"}}"#, text(&pv2, "preview_token")));
    let hist2 = ok("winset.history", "");
    let risky = hist2.get("changes").and_then(Value::as_array).unwrap().iter().any(|c| c.get("risky_revert").and_then(Value::as_bool) == Some(true));
    assert!(risky, "되돌리는 방향이 위험인 행이 기록에 있어야 한다");
    let risk_rev = ok("winset.confirm_risk", r#"{"revert":{"all":true},"keys":["fake.risk"]}"#);
    assert!(risk_rev.get("risk_token").is_some());
    // R13 T-C: 되돌려짐 — 안전 항목을 다시 적용하고 "Windows 가 되돌림"(가짜 값 바꾸기) → 앱의 점검 길(`winset_job::check_drift`) → 목록·무시
    let pv3 = ok("winset.preview", r#"{"items":[{"key":"fake.safe","direction":"on"}]}"#);
    ok("winset.apply", &format!(r#"{{"preview_token":"{}"}}"#, text(&pv3, "preview_token")));
    fake.put(&LOC_SAFE, Some(RegValue::Dword(9)));
    let rep = winset_job::check_drift(None).expect("점검").expect("설정 기본 켬");
    assert_eq!(rep.drifted, 1);
    let drifts = ok("winset.drift_list", "");
    let drift_id = drifts.get("drifts").and_then(Value::as_array).and_then(|a| a.first()).and_then(|d| d.get("id")).and_then(Value::as_i64).unwrap();
    let reapply = ok("winset.preview", &format!(r#"{{"reapply":[{drift_id}]}}"#));
    assert_eq!(shape(&reapply), shape(&ok("winset.preview", r#"{"items":[{"key":"fake.safe","direction":"on"}]}"#)), "reapply 형은 미리보기와 같은 모양");
    let dismissed = ok("winset.drift_dismiss", &format!(r#"{{"change_ids":[{drift_id}]}}"#));
    drop(fake);
    let mut o = json::Object::new();
    o.insert(
        "_about".into(),
        Value::from("winset.*·i18n.table 응답 모양(R9-T4) — crates/pcdeck/src/dashboard/bridge/winset_tests.rs 가 실제 서비스(가짜 뒷단·가짜 카탈로그)로 만든다. 손으로 고치지 말고 PCDECK_UPDATE_SHAPES=1 로 그 시험을 돌린다. 화면 자기 시험(tests/r9/winset_unit.js)의 가짜 응답은 이 모양을 따라야 한다."),
    );
    let table = ok("i18n.table", r#"{"lang":"ko"}"#);
    let mut table_shape = shape(&table);
    if let Value::Object(t) = &mut table_shape {
        t.insert("table".into(), Value::Null); // 키가 문구마다 다른 사전 — 키 집합은 문구 표 검사가 본다
    }
    o.insert("i18n.table".into(), Value::Array(vec![table_shape]));
    o.insert("winset.catalog".into(), Value::Array(vec![shape(&catalog_of_kind(&cat, "switch")), shape(&catalog_of_kind(&cat, "number"))]));
    o.insert("winset.status".into(), Value::Array(vec![shape(&status)]));
    o.insert("winset.preview".into(), Value::Array(vec![shape(&pv)]));
    o.insert("winset.confirm_risk".into(), Value::Array(vec![shape(&risk)]));
    o.insert("winset.apply".into(), Value::Array(vec![shape(&applied)]));
    o.insert("winset.history".into(), Value::Array(vec![shape(&hist)]));
    o.insert("winset.revert".into(), Value::Array(vec![shape(&reverted)]));
    o.insert("winset.mark_revert_done".into(), Value::Array(vec![shape(&Value::object([("marked", Value::from(true))]))]));
    o.insert("winset.drift_list".into(), Value::Array(vec![shape(&drifts)]));
    o.insert("winset.drift_dismiss".into(), Value::Array(vec![shape(&dismissed)]));
    Value::Object(o)
}

/// R13 T-C: 설정 `settings_drift_watch` 가 0 이면 앱의 점검 길은 레지스트리를 읽지 않고 아무것도 바꾸지 않는다(`Ok(None)`). 쓰기 호출 0.
#[test]
fn drift_check_is_off_when_the_setting_is_zero() {
    let _g = winset_job::test_lock();
    let home = test_home("drift-off");
    let fake = FakeBackend::new();
    let engine = WinEngine::with_catalog(AppBackend::Fake(fake.clone()), CATALOG, 1).expect("가짜 카탈로그");
    winset_job::install_for_test(Some(engine), &home);
    let pv = ok("winset.preview", r#"{"items":[{"key":"fake.safe","direction":"on"}]}"#);
    ok("winset.apply", &format!(r#"{{"preview_token":"{}"}}"#, text(&pv, "preview_token")));
    fake.put(&LOC_SAFE, None);
    let db = pcdeck_core::db::Database::open(&home, pcdeck_core::APP_VERSION, 1).unwrap();
    pcdeck_core::settings::store::set(db.conn(), "settings_drift_watch", "0", 2).unwrap();
    let writes = fake.write_calls();
    assert!(winset_job::check_drift(None).unwrap().is_none(), "꺼짐 → 점검 0");
    let n: i64 = db.conn().query_row("SELECT count(*) FROM setting_changes WHERE state = 'reverted_by_windows'", [], |r| r.get(0)).unwrap();
    assert_eq!((n, fake.write_calls()), (0, writes));
    pcdeck_core::settings::store::set(db.conn(), "settings_drift_watch", "1", 3).unwrap();
    let rep = winset_job::check_drift(None).unwrap().expect("켬");
    assert_eq!((rep.drifted, fake.write_calls()), (1, writes), "다름을 찾아도 쓰기 0 — 자동 재적용 0");
    drop(db);
    winset_job::install_for_test(None, &test_home("drift-off-end"));
}

#[test]
fn winset_payload_shapes_match_fixture() {
    let _g = winset_job::test_lock();
    let want = json::to_string_pretty(&shapes()).replace("\r\n", "\n") + "\n";
    winset_job::install_for_test(None, &test_home("shapes-end"));
    let path = fixture_path();
    if std::env::var("PCDECK_UPDATE_SHAPES").ok().as_deref() == Some("1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &want).unwrap();
        return;
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
    assert_eq!(have, want, "tests/r9/winset_payload_shapes.json 이 실제 응답 모양과 다르다 — PCDECK_UPDATE_SHAPES=1 로 다시 써라");
}
