//! R9 실측용 시험 실행 파일 (SPEC-R9 §4 게이트 3 · §5 "실제 Windows 에서의 왕복") — **시험 전용 계정에서만** 돈다.
//!
//! 시험 기능 `test-real-hkcu` 로만 빌드된다(`Cargo.toml` `[[example]] required-features` — release 산출물에 없음, 기능 표식은
//! `tools/build_release.py` 의 `TEST_MARKERS`). **실행한 계정의 실제 HKCU·Windows 설정을 바꾼다** — 개발자 본인 계정으로 실행하지 않는다(RG5).
//! 실행 장소(제품 결정 2026-11-30 ④): 개발 노트북의 별도 표준 계정 `pcdeck-test` — 계정 확인 래퍼를 거쳐서만 실행(원장 R-024 메모).
//! SPI 항목은 대화형 화면이 있어야 쓰기가 된다(일괄 로그온에서는 1459) — 그 항목은 시험 계정에 직접 로그인해 확인한다.
//!
//! 사용:
//!   winset_roundtrip <빈 임시 폴더(절대 경로)>   카탈로그 R9 항목 13개 왕복
//!   winset_roundtrip --acl-probe                 정책 자리 두 곳의 쓰기 권한만 확인(값은 쓰지 않음 — `acl` 모듈)
//!
//! 왕복(항목마다, 실패해도 다음 항목으로): ① 지금 값 읽기 ② 다른 방향으로 [적용](엔진 — 실제 앱과 같은 길: pending 선기록 → 쓰기 →
//! 다시 읽기) ③ 다시 읽어 바꿀 값과 일치 확인 ④ [되돌리기](엔진 — 새 묶음) ⑤ 다시 읽어 원래 값과 일치 확인. 원래 값과 다르게 남으면
//! 같은 API 로 원래 값을 직접 다시 써 보고(안전망) 그 결과도 적는다. 출력 = 항목마다 JSON 한 줄(항목 키·단계 결과·오류 코드 —
//! **값 원문·경로는 넣지 않는다**), 마지막 줄 = 요약. 원래 값과 다른 항목이 하나라도 남으면 종료 코드 1.
//! DB 는 인자로 받은 임시 폴더에만 만든다(시험 모드 데이터 폴더 — 운영 DB 를 열지 않는다). 그 폴더는 실행한 쪽이 정리한다.

mod acl;

use pcdeck_core::db::Database;
use pcdeck_core::home::{DataHome, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::json::{self, Value};
use pcdeck_core::winset::backend::{Backend, BackendError, RegValue};
use pcdeck_core::winset::backend_win::WinBackend;
use pcdeck_core::winset::catalog::{Item, Target, ValueSpec};
use pcdeck_core::winset::status::read_scope;
use pcdeck_core::winset::types::{ChangeResult, Scope};
use pcdeck_core::winset::value::{Slot, target_slot};
use pcdeck_core::winset::{ApplyRequest, Engine, RevertRequest, Selection};

const APP_VERSION: &str = "0.0.0-winset-roundtrip";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.as_slice() {
        [flag] if flag == "--acl-probe" => acl::run(),
        [dir] if !dir.starts_with("--") => roundtrip_all(dir),
        _ => {
            eprintln!("사용: winset_roundtrip <빈 임시 폴더(절대 경로)> | --acl-probe");
            2
        }
    };
    std::process::exit(code);
}

fn line(pairs: Vec<(&str, Value)>) {
    println!("{}", json::to_string(&Value::object(pairs)));
}

fn err_text(e: &BackendError) -> String {
    e.code_text()
}

/// 선택(바꿀 방향·숫자)과 그 선택이 만들 값. 지금 값과 다른 것을 고른다. 고를 수 없으면 `None`.
fn pick_other(item: &'static Item, now: &[Slot]) -> Option<(Selection, Vec<Slot>)> {
    let actions = item.actions_of(Scope::User);
    if let ValueSpec::Number { min, max, .. } = item.value {
        let cur = match now.first() {
            Some(Some(RegValue::Dword(n))) => i64::from(*n),
            _ => min,
        };
        let n = if cur < min || cur > max { max } else if cur < max { cur + 1 } else { cur - 1 };
        let dir = item.directions.first()?.name;
        let target = actions.iter().map(|a| target_slot(a, dir, Some(n))).collect::<Option<Vec<_>>>()?;
        return Some((Selection { key: item.key.to_owned(), direction: dir.to_owned(), number: Some(n) }, target));
    }
    item.directions.iter().filter(|d| !d.irreversible).find_map(|d| {
        let target = actions.iter().map(|a| target_slot(a, d.name, None)).collect::<Option<Vec<_>>>()?;
        (target.as_slice() != now).then(|| (Selection { key: item.key.to_owned(), direction: d.name.to_owned(), number: None }, target))
    })
}

/// 안전망: 원래 값을 같은 API 로 직접 다시 쓴다(엔진 되돌리기가 실패했거나 "적용 안 됨" 이라 되돌릴 행이 없을 때).
fn restore_direct(b: &WinBackend, item: &'static Item, original: &[Slot]) -> Result<(), BackendError> {
    for (a, slot) in item.actions_of(Scope::User).iter().zip(original) {
        match (a.target.registry(), a.target, slot) {
            (Some(loc), _, Some(v)) => b.reg_set(&loc, v)?,
            (Some(loc), _, None) => b.reg_delete(&loc)?,
            (None, Target::UserApi(op), Some(RegValue::Dword(n))) => b.user_set(op, *n)?,
            _ => return Err(BackendError::BadLocation),
        }
    }
    if item.actions.iter().any(|a| a.target.broadcasts()) {
        let _ = b.broadcast_setting_change();
    }
    Ok(())
}

fn result_name(r: ChangeResult) -> &'static str {
    r.as_str()
}

/// 항목 하나 왕복. 반환 = 끝에 원래 값과 같은가.
fn roundtrip_one(engine: &Engine<WinBackend>, db: &Database, item: &'static Item) -> bool {
    let actions = item.actions_of(Scope::User);
    let mut out: Vec<(&str, Value)> = vec![("key", Value::from(item.key)), ("compare_id", Value::from(item.compare_id))];
    let original = match read_scope(engine.backend(), &actions) {
        Ok(s) => s,
        Err(e) => {
            out.push(("read", Value::from("failed")));
            out.push(("read_error", Value::from(err_text(&e))));
            out.push(("restored", Value::from(true))); // 아무것도 쓰지 않았다
            line(out);
            return true;
        }
    };
    out.push(("read", Value::from("ok")));
    let Some((sel, target)) = pick_other(item, &original) else {
        out.push(("apply", Value::from("no_other_direction")));
        out.push(("restored", Value::from(true)));
        line(out);
        return true;
    };
    out.push(("direction", Value::from(sel.direction.as_str())));
    let req = ApplyRequest { selections: vec![sel], confirm_token: None, excluded_risk: Vec::new() };
    let mut change_id = None;
    match engine.apply(db.conn(), &req, pcdeck_core::now_ms()) {
        Ok(o) => {
            if let Some(r) = o.rows.first() {
                out.push(("apply", Value::from(result_name(r.result))));
                out.push(("apply_error", Value::from(r.error_code.clone())));
                out.push(("broadcast_failed", Value::from(r.broadcast_failed)));
                change_id = (r.result == ChangeResult::Ok).then_some(r.change_id);
            }
        }
        Err(e) => out.push(("apply", Value::from(format!("error:{}", e.code.as_str())))),
    }
    let after = read_scope(engine.backend(), &actions);
    out.push(("verify", Value::from(match &after { Ok(s) if *s == target => "match", Ok(_) => "mismatch", Err(_) => "read_failed" })));
    if let Some(id) = change_id {
        let rr = RevertRequest { change_ids: vec![id], all: false, confirm_token: None };
        match engine.revert(db.conn(), &rr, pcdeck_core::now_ms()) {
            Ok(o) => {
                if let Some(r) = o.rows.first() {
                    out.push(("revert", Value::from(result_name(r.result))));
                    out.push(("revert_error", Value::from(r.error_code.clone())));
                }
            }
            Err(e) => out.push(("revert", Value::from(format!("error:{}", e.code.as_str())))),
        }
    } else {
        out.push(("revert", Value::from("skipped_no_applied_row")));
    }
    let mut back = read_scope(engine.backend(), &actions);
    let mut restored = matches!(&back, Ok(s) if *s == original);
    out.push(("restore_check", Value::from(if restored { "match" } else { "mismatch" })));
    if !restored {
        let direct = restore_direct(engine.backend(), item, &original);
        out.push(("direct_restore", Value::from(match &direct { Ok(()) => "ok".to_owned(), Err(e) => err_text(e) })));
        back = read_scope(engine.backend(), &actions);
        restored = matches!(&back, Ok(s) if *s == original);
    }
    out.push(("restored", Value::from(restored)));
    line(out);
    restored
}

fn roundtrip_all(dir: &str) -> i32 {
    let env = MapEnv::default().with("PCDECK_HOME", dir);
    let roots = match ProtectedRoots::from_os() {
        Ok(r) => r,
        Err(_) => {
            eprintln!("알려진 폴더를 읽지 못했습니다");
            return 2;
        }
    };
    let home = match DataHome::resolve(RunMode::Test, &env, roots) {
        Ok(h) => h,
        Err(_) => {
            eprintln!("임시 폴더 인자가 절대 경로가 아니거나 보호된 폴더입니다");
            return 2;
        }
    };
    let db = match Database::open(&home, APP_VERSION, pcdeck_core::now_ms()) {
        Ok(d) => d,
        Err(_) => {
            eprintln!("임시 DB 를 만들지 못했습니다");
            return 2;
        }
    };
    let engine = match Engine::new(WinBackend) {
        Ok(e) => e,
        Err(issues) => {
            eprintln!("카탈로그 정적 검사 실패 {}건", issues.len());
            return 2;
        }
    };
    let mut left: Vec<Value> = Vec::new();
    for item in engine.catalog() {
        if !roundtrip_one(&engine, &db, item) {
            left.push(Value::from(item.key));
        }
    }
    let n = engine.catalog().len() as i64;
    let failed = !left.is_empty();
    line(vec![("summary", Value::from(true)), ("items", Value::from(n)), ("left_changed", Value::Array(left))]);
    i32::from(failed)
}
