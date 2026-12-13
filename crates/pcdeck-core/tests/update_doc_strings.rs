//! R6 S6 — 코어가 돌려주는 업데이트 화면 문구·IF-09 이름·설정 키가 03-features.md(기획 SSOT)에 **글자 그대로** 있는지 대조한다(문서를 읽기만 한다).
//! 화면 파일(`ui/dashboard/`)과 본체 문구의 대조는 앱 크레이트 `assets` 시험(`update_texts_match_the_core`), 이 시험은 본체 ↔ 03.

use pcdeck_core::ipc::update::{UpdateCommand, text};
use pcdeck_core::update::state::{Reason, text as state_text};

#[path = "common/design_docs.rs"]
mod design_docs;

/// 공개 소스 트리(내부 설계 문서 폴더 없음)에서는 `None` — 시험이 건너뛴다(`common/design_docs.rs`).
fn doc() -> Option<String> {
    design_docs::read("docs/plan/03-features.md")
}

fn line_with<'a>(d: &'a str, marker: &str) -> &'a str {
    let hits: Vec<&str> = d.lines().filter(|l| l.contains(marker)).collect();
    assert_eq!(hits.len(), 1, "03 에 '{marker}' 줄이 정확히 하나");
    hits[0]
}

#[test]
fn every_screen_string_is_in_the_03_row_verbatim() {
    let Some(d) = doc() else { return };
    let row = line_with(&d, "| 화면·명령 문구 `[R6 S6]` |");
    for s in text::ALL {
        // 연속 실패 안내·저장 실패 글은 같은 문구를 "사용자 문구" 행(IF-07)이 이미 싣는다 — 두 행 중 하나에 있으면 된다
        let in_row = row.contains(&format!("\"{s}\""));
        let in_reason_row = line_with(&d, "| 사용자 문구 `[R6 S4]` |").contains(&format!("\"{s}\""));
        assert!(in_row || in_reason_row, "03 에 \"{s}\" 가 없음");
    }
    // 실패 사유 글(IF-07 "사용자 문구" 행)은 본체 상수와 같다
    let reason_row = line_with(&d, "| 사용자 문구 `[R6 S4]` |");
    for r in Reason::ALL {
        assert!(reason_row.contains(&format!("\"{}\"", r.text_ko())), "{r:?}");
    }
    assert!(reason_row.contains(&format!("\"{}\"", state_text::DISK)));
    assert!(reason_row.contains(&format!("\"{}\"", state_text::RECORD)));
}

#[test]
fn commands_setting_key_and_sections_are_in_03() {
    let Some(d) = doc() else { return };
    let row = line_with(&d, "| 업데이트 `[R6]` |");
    for c in UpdateCommand::NAMES {
        assert!(row.contains(&format!("`{c}`")), "IF-09 행에 {c} 없음");
    }
    // 추가 응답 필드·결과 이름
    for f in ["notice_ko", "can_install", "installed", "placement", "restart_needed", "started", "no_source", "too_soon"] {
        assert!(row.contains(f), "IF-09 행에 {f} 없음");
    }
    assert!(row.contains("`failed`") && row.contains("/update x.y.z"), "설치기 시작 실패·명령줄 설명");
    // 설정 탭 첫 줄과 업데이트 칸(§2.3)
    let tab = line_with(&d, "| 설정·기록 |");
    assert!(tab.contains(&format!("\"{}\"", text::TELEMETRY)) && tab.contains("업데이트 칸"));
    // 스위치 설정 키
    let ui = line_with(&d, "| 화면·명령 문구 `[R6 S6]` |");
    assert!(ui.contains("`update_check_enabled`"));
    // first_run(§4.5) — 구현 메모
    let fr = line_with(&d, "| **`first_run`** |");
    assert!(fr.contains("[R6 S6]") && fr.contains("record_first_run") && fr.contains("두 번 시작해도 1행"));
    // N-18 — 판정 위치
    let n18 = line_with(&d, "| N-18 |");
    assert!(n18.contains("`judge`") && n18.contains("설치되지 않은 위치에서 실행 중"));
    // 옛 첫 줄 문구가 남아 있지 않다(03 안)
    assert!(!d.contains("텔레메트리: 꺼짐 — 이 프로그램은 사용 정보를 외부로 보내지 않습니다\", 일반"), "§2.3 의 옛 문구");
}
