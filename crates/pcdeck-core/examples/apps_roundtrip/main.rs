//! R12 실측용 시험 실행 파일 (SPEC-R12 §5 S-14 · AC-80·82 — 기본 앱 제거) — **시험 전용 계정에서만** 돈다.
//!
//! 시험 기능 `test-real-hkcu` 로만 빌드된다(`Cargo.toml` `[[example]] required-features` — release 산출물에 없음, 기능 표식은
//! `tools/build_release.py` 의 `TEST_MARKERS` 의 `PCDECK_TEST_REAL_HKCU_BUILD` 그대로 — 새 기능 없음). **실행한 계정의 스토어 앱을 실제로
//! 제거한다** — 개발자 본인 계정으로 실행하지 않는다(RG5). 실행 장소는 R9 `winset_roundtrip`·R12 `startup_roundtrip` 과 같다(개발 노트북의 별도 표준
//! 계정, 계정 확인 래퍼를 거쳐서만). Store 재설치 확인은 대화형 로그인이 필요해 개발자가 함께 한다(그 결과로 `docs/r12/evidence/reinstall-*.json`).
//!
//! 제품과 같은 길: `AppsService::list` → (미확인 앱이면) `confirm_risk`(경고 창 [실행] 과 같음) → `remove` — 실행 중 검사(D-2)·Store 서명만(D-3)·
//! 옵션 없는 제거(불변식 5)·다시 열거해 확정이 그대로 돈다. 실행 중이면 제거하지 않고 `APP_RUNNING` 으로 끝난다.
//!
//! 사용:
//!   apps_roundtrip <빈 임시 폴더(절대 경로)> <패키지 패밀리 이름>
//! 출력 = JSON 한 줄(`{step:"remove", family, found, verified, running, result, state, error_code, hresult, still_present, list_ms, remove_ms}` —
//! 다른 앱의 이름·경로는 넣지 않는다). 제거가 `ok` 가 아니면 종료 코드 1, 인자가 틀리면 2. DB 는 인자로 받은 임시 폴더에만 만든다(운영 DB 를
//! 열지 않는다). 그 폴더는 실행한 쪽이 정리한다.

use pcdeck_core::db::Database;
use pcdeck_core::home::{DataHome, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::json::{self, Value};
use pcdeck_core::tools::apps::AppsService;
use pcdeck_core::tools::apps::backend::AppsBackend;
use pcdeck_core::tools::apps::backend_win::WinAppsBackend;
use pcdeck_core::tools::apps::model::valid_family;

const APP_VERSION: &str = "0.0.0-apps-roundtrip";

fn line(pairs: Vec<(&str, Value)>) {
    println!("{}", json::to_string(&Value::object(pairs)));
}

fn open_db(dir: &str) -> Option<Database> {
    let env = MapEnv::default().with("PCDECK_HOME", dir);
    let home = DataHome::resolve(RunMode::Test, &env, ProtectedRoots::from_os().ok()?).ok()?;
    Database::open(&home, APP_VERSION, pcdeck_core::now_ms()).ok()
}

fn fail(step: &str, why: &str, code: i32) -> ! {
    line(vec![("step", Value::from(step)), ("ok", Value::from(false)), ("why", Value::from(why))]);
    std::process::exit(code);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(dir), Some(family), None) = (args.first(), args.get(1), args.get(2)) else {
        fail("args", "사용: apps_roundtrip <빈 임시 폴더> <패키지 패밀리 이름>", 2)
    };
    if !std::path::Path::new(dir).is_absolute() {
        fail("args", "임시 폴더는 절대 경로", 2);
    }
    // L-3 와 같은 모양 검사 — 이상한 이름은 OS 를 부르기 전에 거부
    if !valid_family(family) {
        fail("args", "패밀리 이름 모양이 아님", 2);
    }
    let Some(db) = open_db(dir) else { fail("db", "임시 폴더에 DB 를 열지 못함", 1) };
    let svc = AppsService::new(WinAppsBackend);
    let t = std::time::Instant::now();
    let view = match svc.list(db.conn(), pcdeck_core::now_ms()) {
        Ok(v) => v,
        Err(e) => fail("list", e.code.as_str(), 1),
    };
    let list_ms = i64::try_from(t.elapsed().as_millis()).unwrap_or(i64::MAX);
    let Some((id, app)) = view.apps.iter().find(|(_, a)| a.family.eq_ignore_ascii_case(family)) else {
        line(vec![("step", Value::from("remove")), ("family", Value::from(family.as_str())), ("found", Value::from(false)), ("list_ms", Value::from(list_ms))]);
        std::process::exit(1);
    };
    let ids = vec![id.clone()];
    let risk_token = if app.grade.is_risk() {
        match svc.confirm_risk(&ids, &view.preview_token, pcdeck_core::now_ms()) {
            Ok(t) => Some(t),
            Err(e) => fail("confirm_risk", e.code.as_str(), 1),
        }
    } else {
        None
    };
    let t = std::time::Instant::now();
    let r = svc.remove(db.conn(), &ids, &view.preview_token, risk_token.as_deref(), pcdeck_core::now_ms());
    let remove_ms = i64::try_from(t.elapsed().as_millis()).unwrap_or(i64::MAX);
    let still_present = WinAppsBackend.packages().ok().map(|all| all.iter().any(|p| p.family_name.eq_ignore_ascii_case(family)));
    let mut out = vec![
        ("step", Value::from("remove")),
        ("family", Value::from(family.as_str())),
        ("found", Value::from(true)),
        ("verified", Value::from(app.verified.is_some())),
        ("running", Value::from(app.running)),
        ("still_present", still_present.map_or(Value::Null, Value::from)),
        ("list_ms", Value::from(list_ms)),
        ("remove_ms", Value::from(remove_ms)),
    ];
    let ok = match &r {
        Ok(rep) => {
            let item = &rep.items[0];
            out.push(("result", Value::from(item.result.as_str())));
            out.push(("state", Value::from(item.state.as_str())));
            out.push(("error_code", item.error_code.map_or(Value::Null, Value::from)));
            out.push(("hresult", item.hresult.as_deref().map_or(Value::Null, Value::from)));
            item.result.as_str() == "ok"
        }
        Err(e) => {
            out.push(("result", Value::Null));
            out.push(("error_code", Value::from(e.code.as_str())));
            false
        }
    };
    line(out);
    std::process::exit(if ok { 0 } else { 1 });
}
