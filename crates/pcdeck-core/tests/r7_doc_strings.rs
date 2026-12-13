//! R7 S2·S3 — 코어가 돌려주는 사용자 문구·IF-09 이름이 03-features.md(기획 SSOT)의 `[R7 S2]`·`[R7 S3]` 정정 줄에 **글자 그대로**
//! 있는지 대조한다(문서를 읽기만 한다). 숫자 자리표시자는 "N" 으로 바꿔 대조한다.

use pcdeck_core::agenda::{self, text as at};
use pcdeck_core::ipc::widgets::MediaWidgetCommand;
use pcdeck_core::media::{YOUTUBE_MUSIC_URL, text as mt, ui_text};
use pcdeck_core::modes::schedule;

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
fn s2_strings_and_commands_are_03_verbatim() {
    let Some(d) = doc() else { return };
    let line = line_with(&d, "**R7 S2 구현 정정");
    for s in [
        ui_text::NO_SESSION,
        ui_text::UNAVAILABLE,
        ui_text::OPEN_YOUTUBE_MUSIC,
        ui_text::BTN_PREV,
        ui_text::BTN_PLAY,
        ui_text::BTN_PAUSE,
        ui_text::BTN_NEXT,
        ui_text::STATUS_PLAYING,
        ui_text::STATUS_PAUSED,
        ui_text::REFUSED,
        ui_text::NOT_AVAILABLE,
        ui_text::FAILED,
        mt::UNKNOWN_SOURCE,
        agenda::MASK,
    ] {
        quoted(line, s);
    }
    for n in MediaWidgetCommand::NAMES {
        assert!(line.contains(&format!("`{n}`")), "{n}");
    }
    for a in ["prev", "toggle", "next"] {
        assert!(line.contains(&format!("`{a}`")), "{a}");
    }
    assert!(line.contains(&format!("`{YOUTUBE_MUSIC_URL}`")));
    // F-10.3 ④·AC-64 원문과 같은 세션 없음 문구
    assert!(line_with(&d, "| AC-64").contains(ui_text::NO_SESSION));
    // §5.10 위젯 행의 이름(원문 — 바꾸지 않음)
    let row = line_with(&d, "| 위젯 | `widgets.timer.*`");
    assert!(row.contains("`widgets.media.list/control`") && row.contains("`widgets.media.open_youtube_music`"));
    // 발표 모드 가림 문자 = F-01.15 원문
    assert!(line_with(&d, "- **F-01.15**").contains(&format!("(\"{}\")", agenda::MASK)));
}

#[test]
fn s3_strings_are_03_verbatim() {
    let Some(d) = doc() else { return };
    let line = line_with(&d, "**R7 S3 구현 정정");
    let n = |s: String| s.replace("7", "N");
    for s in [
        schedule::INVALID_KO.to_owned(),
        n(schedule::card_title("<모드 이름>", 7)),
        schedule::card_title("<모드 이름>", 0),
        at::empty().to_owned(),
        at::empty_hint().to_owned(),
        n(at::more(7)),
        at::past().to_owned(),
        at::NEXT_MARK.to_owned(),
        n(at::in_minutes(7)),
        at::in_minutes(0),
        n(at::chip(7)),
        agenda::MASK.to_owned(),
    ] {
        quoted(line, &s);
    }
    assert!(line.contains("`{\"type\":\"schedule\",\"param\":\"days=1,3,5;at=10:00;before=10\"}`"));
    assert!(line.contains(&format!("{}개까지", schedule::SCHEDULES_MAX)));
    assert!(line.contains(&format!("0~{}분", schedule::BEFORE_MAX_MIN)));
    assert!(line.contains(&format!("{}분 안일 때만", agenda::CHIP_WITHIN_MIN)));
    assert!(line.contains(&format!("최대 {}줄", agenda::MAX_ROWS)));
    assert!(line.contains("`trigger_source=schedule`"));
    // F-02.14 에 R7 정정 표시
    assert!(line_with(&d, "- **F-02.14**").contains("`[R7 S3]`"));
}
