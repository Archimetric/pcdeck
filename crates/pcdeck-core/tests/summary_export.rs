//! R6 S2 — 요약 내보내기(F-17, 03 `[R6 S2]`·SPEC-R6 §6): 필드 이름 = 04 §8.2(문서 대조), 미리보기 바이트 = 저장 바이트, 토큰 1회용·5분 만료·새 미리보기로
//! 무효, `summary_exported` 한 행, 데이터 폴더 안 거부, 03 문구 대조. 카나리(AC-40)·음성 대조군은 `src/summary/tests.rs`(표를 주입하는 입구가 시험 안에만 있다).
//! 시험 DB·저장 폴더는 `%TEMP%\pcdeck-core-tests\…`(끝나면 정리 — R-018).

mod common;

use pcdeck_core::error::ErrorCode;
use pcdeck_core::ipc::summary::{self, SummaryCommand, text};
use pcdeck_core::json::{self, Value};
use pcdeck_core::summary::alias::Alias;
use pcdeck_core::summary::fields::{self, FIELDS};
use pcdeck_core::summary::save;
use pcdeck_core::summary::store::{PreviewStore, TTL_MS, TakeError};
use pcdeck_core::summary::vocab::{GUARDRAILS, SHAPES};
use pcdeck_core::summary::{REPORT_VERSION, WINDOW_DAYS, build};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const NOW: i64 = 1_795_134_600_000;

#[path = "common/design_docs.rs"]
mod design_docs;

/// 내부 설계 문서 읽기 — 공개 소스 트리(내부 설계 문서 폴더 없음)에서는 `None`, 시험이 문서 대조만 건너뛴다(`common/design_docs.rs`).
fn doc(rel: &str) -> Option<String> {
    design_docs::read(rel)
}

fn alias(s: &str) -> Alias {
    Alias::parse(s).unwrap()
}

fn out_dir(name: &str) -> PathBuf {
    let d = common::fresh_dir(name);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// 04 §8.2 표의 첫 칸에서 백틱 이름(소문자·숫자·밑줄만 — `[v1.1]` 같은 표시는 뺀다).
fn doc_field_names() -> Option<BTreeSet<String>> {
    let d = doc("docs/plan/04-metrics.md")?;
    let start = d.find("### 8.2 요약 내보내기 파일").expect("04 §8.2");
    let end = d[start..].find("**담지 않는 것**").map(|i| start + i).expect("담지 않는 것");
    let mut names = BTreeSet::new();
    for line in d[start..end].lines().filter(|l| l.starts_with('|') && !l.starts_with("|---")).skip(1) {
        let first = line.trim_start_matches('|').split('|').next().unwrap_or("");
        for token in first.split('`').skip(1).step_by(2) {
            if !token.is_empty() && token.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
                names.insert(token.to_owned());
            }
        }
    }
    Some(names)
}

#[test]
fn code_table_field_names_equal_the_04_section_8_2_list() {
    let code_names: BTreeSet<String> = fields::names(FIELDS).into_iter().map(str::to_owned).collect();
    assert_eq!(code_names.len(), fields::names(FIELDS).len(), "허용 목록에 같은 이름이 두 번");
    // 04 문서 대조 — 공개 소스 트리에서는 이 부분만 건너뛰고 아래 단언은 그대로 돈다
    if let Some(doc_names) = doc_field_names() {
        assert!(doc_names.len() >= 40, "04 표를 읽지 못했다: {doc_names:?}");
        let only_code: Vec<_> = code_names.difference(&doc_names).collect();
        let only_doc: Vec<_> = doc_names.difference(&code_names).collect();
        assert!(only_code.is_empty() && only_doc.is_empty(), "코드에만 {only_code:?} · 04 에만 {only_doc:?}");
    }
    // 어휘 표(검사기가 쓰는 모양 표)도 같은 이름
    let shape_names: BTreeSet<String> = SHAPES.iter().map(|(n, _)| (*n).to_owned()).collect();
    assert_eq!(shape_names, code_names, "어휘 모양 표와 허용 목록의 이름이 다르다");
    assert_eq!(FIELDS.iter().map(|g| g.names.len()).sum::<usize>(), 44);
    assert_eq!(GUARDRAILS.len(), 13, "가드레일 질의 13행(04 Q-18)");
}

#[test]
fn texts_and_contract_match_03() {
    let Some(d) = doc("docs/plan/03-features.md") else { return };
    let line = d.split("**R6 S2 구현(2026-11-20, 코어+앱)**").nth(1).expect("03 의 R6 S2 줄").lines().next().unwrap();
    for w in [
        text::ALIAS_RULE, text::UNAVAILABLE, text::READ_FAILED, text::TOKEN_GONE, text::DIALOG_TITLE, text::FILTER_NAME, text::DIALOG_BUSY,
        text::INSIDE_DATA_FOLDER, text::WRITE_FAILED, "pcdeck-summary-<별칭>-<YYYYMMDD>.json", "summary_exported",
    ] {
        assert!(line.contains(w), "03 [R6 S2] 줄에 없음: {w}");
    }
    // IF-09 표의 요약 행: 두 명령 이름·1회용·5분·경로 없음
    let row = d.lines().find(|l| l.starts_with("| 요약 내보내기 `[재작업1-a]` `[R6]`")).expect("IF-09 요약 행");
    for name in SummaryCommand::NAMES {
        assert!(row.contains(&format!("`{name}`")), "{name}");
    }
    assert!(row.contains("1회용·5분 만료") && row.contains("응답에 경로 없음") && row.contains("`PREVIEW_EXPIRED`"));
    // F-17.3 의 미리보기 안내문 = 화면이 쓰는 글자(화면 쪽 대조는 앱 시험 `assets.rs`)
    assert!(d.contains("이 파일에는 개수와 합계만 들어 있습니다. 경로·프로그램 이름·메모는 들어 있지 않습니다. 어디에도 자동으로 보내지 않습니다."));
    // 가드레일 키의 GR ID 가 04 §7.1 표에 있다
    let Some(m) = doc("docs/plan/04-metrics.md") else { return };
    for (key, _) in GUARDRAILS {
        let gr = key.split('_').next().unwrap();
        assert!(m.contains(&format!("| {gr} ")) || m.contains(&format!("| {gr} `")), "04 §7.1 에 {gr} 없음");
    }
}

#[test]
fn preview_bytes_are_the_saved_bytes_and_one_event_row_is_written() {
    let db = common::open_test_db("summary-save");
    let conn = db.conn();
    let report = build(conn, &alias("pc1"), NOW).unwrap();
    let preview_text = report.text().to_owned();
    let preview_bytes = report.bytes().to_vec();
    let store = PreviewStore::new();
    let token = store.put("pc1", report.into_bytes(), NOW).unwrap();

    // [저장]: 토큰으로 보관분을 꺼내 그대로 쓴다
    let held = store.take(&token, NOW + 1_000).unwrap();
    let dir = out_dir("summary-save-out");
    let target = dir.join(save::default_file_name("pc1", NOW, Some(540)));
    assert_eq!(target.file_name().unwrap().to_str().unwrap(), "pcdeck-summary-pc1-20261120.json");
    let saved = save::write_file(db.home(), &target, &held.bytes).unwrap();
    assert_eq!((saved.file_name.as_str(), saved.size_bytes), ("pcdeck-summary-pc1-20261120.json", preview_bytes.len()));
    let on_disk = std::fs::read(&target).unwrap();
    assert_eq!(on_disk, preview_bytes, "저장된 바이트 = 미리본 바이트");
    assert_eq!(String::from_utf8(on_disk.clone()).unwrap(), preview_text, "미리보기 글자 = 파일 글자");
    assert_ne!(&on_disk[..on_disk.len().min(3)], b"\xEF\xBB\xBF", "BOM 없음");
    assert!(json::parse(&preview_text).is_ok(), "파일은 JSON");
    let temp = pcdeck_core::history::file::temp_path(&target).unwrap();
    assert!(!temp.exists(), "임시 파일이 남지 않는다");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "파일은 한 개");

    // 같은 토큰으로 다시 저장할 수 없다
    assert_eq!(store.take(&token, NOW + 2_000), Err(TakeError::Unknown));

    // 기록 한 행: summary_exported(report_version·window_days·size_bytes)
    let before: i64 = conn.query_row("SELECT COUNT(*) FROM event_log WHERE kind = 'summary_exported'", [], |r| r.get(0)).unwrap();
    assert_eq!(before, 0, "미리보기·저장 전에는 행이 없다");
    save::log_exported(conn, saved.size_bytes, NOW + 1_000).unwrap();
    let (n, level, actor, detail, subject): (i64, String, String, String, Option<String>) = conn
        .query_row(
            "SELECT COUNT(*), level, actor, detail_json, subject FROM event_log WHERE kind = 'summary_exported'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!((n, level.as_str(), actor.as_str(), subject), (1, "info", "user", None));
    let d = json::parse(&detail).unwrap();
    assert_eq!(d.get("report_version").and_then(Value::as_i64), Some(REPORT_VERSION));
    assert_eq!(d.get("window_days").and_then(Value::as_i64), Some(WINDOW_DAYS));
    assert_eq!(d.get("size_bytes").and_then(Value::as_i64), Some(preview_bytes.len() as i64));
    assert_eq!(d.as_object().unwrap().len(), 3, "표의 키 셋뿐(경로·별칭 없음)");
    assert!(!detail.contains(dir.to_str().unwrap()) && !detail.contains("pc1"));
}

#[test]
fn saving_inside_the_data_folder_is_refused_and_creates_nothing() {
    let db = common::open_test_db("summary-inside");
    let target = db.home().root().join("pcdeck-summary-pc1-20261120.json");
    let err = save::write_file(db.home(), &target, b"{}\n").unwrap_err();
    assert_eq!(err.code(), "inside_data_folder");
    assert!(!target.exists() && !pcdeck_core::history::file::temp_path(&target).unwrap().exists());
    // 상대 경로·이름 없는 경로도 거절
    assert!(save::write_file(db.home(), Path::new("relative.json"), b"{}").is_err());
}

#[test]
fn a_new_preview_with_another_alias_invalidates_the_old_token_and_expiry_is_five_minutes() {
    let store = PreviewStore::new();
    let db = common::open_test_db("summary-token");
    let a = build(db.conn(), &alias("alpha"), NOW).unwrap();
    let t1 = store.put("alpha", a.into_bytes(), NOW).unwrap();
    let b = build(db.conn(), &alias("beta"), NOW).unwrap();
    let t2 = store.put("beta", b.clone().into_bytes(), NOW + 10).unwrap();
    assert_eq!(store.take(&t1, NOW + 20), Err(TakeError::Unknown), "별칭을 바꿔 다시 받으면 옛 토큰으로 저장할 수 없다");
    let held = store.take(&t2, NOW + 20).unwrap();
    assert_eq!((held.alias.as_str(), held.bytes), ("beta", b.into_bytes()));
    let t3 = store.put("beta", vec![1], NOW).unwrap();
    assert_eq!(store.take(&t3, NOW + TTL_MS + 1), Err(TakeError::Expired));
    assert_eq!(TTL_MS, 300_000);
}

#[test]
fn token_errors_map_to_preview_expired_and_alias_errors_to_invalid_request() {
    assert_eq!(summary::token_gone().code, ErrorCode::PreviewExpired);
    assert_eq!(summary::read_error().code, ErrorCode::Internal);
    let req = r#"{"v":1,"id":1,"cmd":"summary.preview","args":{"alias":"x/y"}}"#;
    let e = summary::SummaryRequest::decode(req).unwrap_err();
    assert_eq!((e.error.code, e.error.message_ko.as_str()), (ErrorCode::InvalidRequest, text::ALIAS_RULE));
}
