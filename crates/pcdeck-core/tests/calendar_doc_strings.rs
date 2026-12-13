//! R7 S4 — 코어가 돌려주는 캘린더 문구·IF-09 이름·설정 키가 03-features.md(기획 SSOT)의 `[R7 S4]` 줄에 **글자 그대로** 있는지 대조한다
//! (문서를 읽기만 한다). 숫자 자리표시자는 "N" 으로 바꿔 대조한다.

use pcdeck_core::calendar::fetch::{self, FetchError};
use pcdeck_core::calendar::ics::UNTITLED_KEY;
use pcdeck_core::calendar::service::text;
use pcdeck_core::calendar::url::reject_ko;
use pcdeck_core::i18n::{Lang, ko};
use pcdeck_core::calendar::ENABLED_KEY;
use pcdeck_core::ipc::calendar::CalendarCommand;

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

fn quoted(line: &str, s: &str) {
    assert!(line.contains(&format!("\"{s}\"")), "03 정정 줄에 \"{s}\" 가 없음");
}

#[test]
fn s4_strings_commands_and_setting_are_03_verbatim() {
    let Some(d) = doc() else { return };
    let line = line_with(&d, "**R7 S4 구현 정정");
    for s in [
        reject_ko(),
        ko(fetch::reason_key::GONE),
        ko(fetch::reason_key::TOO_LARGE),
        ko(fetch::reason_key::CONNECT),
        ko(text::OFF),
        ko(text::NO_ADDRESS),
        ko(text::UNREADABLE),
        ko(text::CHECKING),
        ko(text::NOT_CALENDAR),
        ko(text::TRUNCATED),
        ko(text::SAVED),
        ko(text::INTERRUPTED),
        ko(text::CLEAR_FAILED),
        ko(UNTITLED_KEY),
    ] {
        quoted(line, s);
    }
    let n = |s: String| s.replace('7', "N");
    quoted(line, &n(text::connected(Lang::Ko, 7, 7)));
    quoted(line, &n(text::unsupported(Lang::Ko, 7)));
    quoted(line, &n(text::unparsed(Lang::Ko, 7)));
    quoted(line, &text::failed(Lang::Ko, "<사유>", 7).replace('7', "N"));
    for c in CalendarCommand::NAMES {
        assert!(line.contains(&format!("`{c}`")), "{c}");
    }
    // 사유 문구 매핑 = 03(403·404·410 → 주소 문구, 그 밖 → 연결 문구)
    assert_eq!(FetchError::from_status(410).unwrap().reason_ko(), ko(fetch::reason_key::GONE));
    assert_eq!(FetchError::from_status(302).unwrap().reason_ko(), ko(fetch::reason_key::CONNECT));
    // F-15.2·F-00.6 ③·§4.6·§5.10
    assert!(line_with(&d, "- **F-15.2**").contains(&format!("`{ENABLED_KEY}`")));
    assert!(line_with(&d, "- **F-00.6**").contains("③ `[R7 S4]` **사용자가 직접 넣은 구글 캘린더 비공개 주소에서 일정을 읽어 오는 것**"));
    let row = line_with(&d, "| 일정 `[R7 S4]` |");
    for c in CalendarCommand::NAMES {
        assert!(row.contains(&format!("`{c}`")), "§5.10 {c}");
    }
    assert!(row.contains(reject_ko()));
    // 보안 검토 반영: 직접 연결만(S4-05)·AC-29 전제(S4-13)
    assert!(line.contains("**직접 연결만**"));
    assert!(line_with(&d, "| AC-29 | F-00.6 |").contains("구글 캘린더 읽기가 꺼져 있거나 주소가 없다"));
    let spec = design_docs::read("docs/r7/SPEC-R7.md").expect("docs/plan 이 있으면 SPEC-R7.md 도 읽혀야 함");
    assert!(spec.contains("**직접 연결만**(`WINHTTP_ACCESS_TYPE_NO_PROXY`)") && !spec.contains("프록시는 시스템 기본"));
}
