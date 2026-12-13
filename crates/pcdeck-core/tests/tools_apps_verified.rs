//! R12-T3 AC-80 빌드 시험 — 재설치 확인 목록(`tools::apps::verified::VERIFIED_REINSTALL`, 코드 상수)의 항목마다 실측 기록 파일
//! `docs/r12/evidence/reinstall-<패밀리>.json` 이 있고 형식(`docs/r12/evidence/README.md`)이 맞으며, 파일의 패밀리·ProductId 가 상수와 같은지
//! 대조한다. 증거 없는 항목이 상수에 들어가면 이 시험이 실패한다. 상수가 지금은 비어 있으므로(S-14 전) 검사 함수 자체가 동작하는지를
//! 합성 기록(시험 임시 폴더 — 끝나면 정리)으로 따로 확인한다(빈 목록으로 "통과" 만 보이는 시험이 되지 않게).

mod common;
#[path = "common/design_docs.rs"]
mod design_docs;

use pcdeck_core::json::{self, Value};
use pcdeck_core::tools::apps::model::{valid_family, valid_product_id};
use pcdeck_core::tools::apps::verified::{VERIFIED_REINSTALL, Verified, evidence_file_name, shape_problems};
use std::path::{Path, PathBuf};

const ALLOWED_KEYS: [&str; 8] = ["family", "product_id", "date", "windows_build", "removed_with", "result", "account", "note"];
const REQUIRED_KEYS: [&str; 7] = ["family", "product_id", "date", "windows_build", "removed_with", "result", "account"];

fn evidence_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("docs").join("r12").join("evidence")
}

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
        && (1..=12).contains(&s[5..7].parse::<u32>().unwrap_or(0))
        && (1..=31).contains(&s[8..10].parse::<u32>().unwrap_or(0))
}

fn is_build(s: &str) -> bool {
    !s.is_empty() && s.len() <= 20 && s.bytes().all(|c| c.is_ascii_digit() || c == b'.') && s.as_bytes()[0].is_ascii_digit()
}

/// 기록 하나의 문제 목록(빈 목록 = 맞음).
fn record_problems(v: &Verified, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(doc) = json::parse(text) else { return vec![format!("{}: JSON 아님", v.family)] };
    let Some(obj) = doc.as_object() else { return vec![format!("{}: 객체 아님", v.family)] };
    for k in obj.keys() {
        if !ALLOWED_KEYS.contains(&k.as_str()) {
            out.push(format!("{}: 모르는 칸 {k}", v.family));
        }
    }
    for k in REQUIRED_KEYS {
        if !matches!(obj.get(k), Some(Value::String(_))) {
            out.push(format!("{}: 칸 {k} 없음·문자열 아님", v.family));
        }
    }
    let s = |k: &str| obj.get(k).and_then(Value::as_str).unwrap_or("");
    if s("family") != v.family || !valid_family(s("family")) {
        out.push(format!("{}: family 가 상수와 다름", v.family));
    }
    if s("product_id") != v.product_id || !valid_product_id(s("product_id")) {
        out.push(format!("{}: product_id 가 상수와 다름", v.family));
    }
    if !is_date(s("date")) {
        out.push(format!("{}: date 형식", v.family));
    }
    if !is_build(s("windows_build")) {
        out.push(format!("{}: windows_build 형식", v.family));
    }
    if s("removed_with") != "RemovePackageAsync" {
        out.push(format!("{}: removed_with", v.family));
    }
    if s("result") != "reinstalled" {
        out.push(format!("{}: result 가 reinstalled 가 아님", v.family));
    }
    if s("account") != "test-account" {
        out.push(format!("{}: account 가 test-account 가 아님", v.family));
    }
    if let Some(n) = obj.get("note")
        && !n.as_str().is_some_and(|t| t.chars().count() <= 200)
    {
        out.push(format!("{}: note 형식", v.family));
    }
    out
}

/// 목록 전체 대조(모양 + 파일 존재 + 기록 형식).
fn check(dir: &Path, list: &[Verified]) -> Vec<String> {
    let mut out = shape_problems(list);
    for v in list {
        let path = dir.join(v.evidence);
        match std::fs::read_to_string(&path) {
            Ok(text) => out.extend(record_problems(v, &text)),
            Err(_) => out.push(format!("{}: 증거 파일 없음 ({})", v.family, v.evidence)),
        }
    }
    out
}

#[test]
fn every_verified_app_has_a_well_formed_reinstall_record() {
    // 증거 폴더(`docs/r12/evidence`)도 내부 문서다 — 공개 소스 트리(내부 설계 문서 폴더 없음)에서는 건너뛴다. 개발 트리에서는
    // README 가 읽혀야 하고(못 읽으면 패닉), 아래 대조는 그대로 돈다(`common/design_docs.rs`).
    if design_docs::read("docs/r12/evidence/README.md").is_none() {
        return;
    }
    let dir = evidence_dir();
    assert!(dir.join("README.md").is_file(), "증거 파일 형식 설명이 있어야 한다");
    let problems = check(&dir, VERIFIED_REINSTALL);
    assert!(problems.is_empty(), "AC-80: 재설치 확인 목록 항목의 실측 기록이 없거나 틀림 — {problems:?}");
    println!("verified_reinstall entries={} (S-14 전이면 0)", VERIFIED_REINSTALL.len());
}

#[test]
fn the_check_rejects_missing_and_malformed_records_and_accepts_a_good_one() {
    let tmp = common::fresh_guard("apps-verified");
    std::fs::create_dir_all(tmp.path()).unwrap();
    static ENTRY: [Verified; 1] =
        [Verified { family: "Microsoft.WindowsCalculator_8wekyb3d8bbwe", product_id: "9WZDNCRFHVJL", evidence: "reinstall-Microsoft.WindowsCalculator_8wekyb3d8bbwe.json" }];
    assert_eq!(ENTRY[0].evidence, evidence_file_name(ENTRY[0].family));
    // ① 파일 없음 → 실패
    let p = check(tmp.path(), &ENTRY);
    assert!(p.iter().any(|s| s.contains("증거 파일 없음")), "{p:?}");
    let file = tmp.path().join(ENTRY[0].evidence);
    let good = r#"{"family":"Microsoft.WindowsCalculator_8wekyb3d8bbwe","product_id":"9WZDNCRFHVJL","date":"2026-12-01","windows_build":"26200.7171","removed_with":"RemovePackageAsync","result":"reinstalled","account":"test-account"}"#;
    // ② 형식이 틀린 기록들 → 각각 실패
    for (bad, why) in [
        (good.replace("reinstalled", "failed"), "result"),
        (good.replace("2026-12-01", "2026/12/01"), "date"),
        (good.replace("9WZDNCRFHVJL", "9WZDNCRFHVJX"), "product_id"),
        (good.replace("26200.7171", "build-x"), "windows_build"),
        (good.replace("test-account", "other-user"), "account"),
        (good.replace(r#""account":"test-account""#, r#""account":"test-account","user":"x""#), "모르는 칸"),
        (good.replace(r#","date":"2026-12-01""#, ""), "date"),
        ("not json".to_owned(), "JSON"),
    ] {
        std::fs::write(&file, bad).unwrap();
        let p = check(tmp.path(), &ENTRY);
        assert!(p.iter().any(|s| s.contains(why)), "{why}: {p:?}");
    }
    // ③ 맞는 기록 → 통과
    std::fs::write(&file, good).unwrap();
    assert_eq!(check(tmp.path(), &ENTRY), Vec::<String>::new());
}
