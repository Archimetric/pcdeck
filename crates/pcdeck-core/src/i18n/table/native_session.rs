//! 세션 칩·카드(Claude Code 세션 상태)의 문구 (R13 T-B1 — `crates/pcdeck/src/claude_ui/`). 파일·키 이름에 새로 claude 를 넣지 않는다(R4 F-04.1).
//!
//! 칩 글자 "Claude 2" 의 이름은 고유 이름이라 번역하지 않는다. 상태 글자는 막대 칩이 색만으로 구분하지 않게 하는 단서다(F-39.4).

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t("native.session.status.working", "작업 중", "Working"),
    t("native.session.status.waiting", "입력 대기", "Waiting for input"),
    t("native.session.status.done", "완료", "Done"),
    t("native.session.status.idle", "유휴", "Idle"),
    t("native.session.status.ended", "종료", "Ended"),
    t("native.session.status.unknown", "알 수 없음", "Unknown"),
    t("native.session.none", "열린 세션 없음", "No open sessions"),
    t("native.session.card_title", "Claude 세션 {n}", "Claude sessions {n}"),
    t("native.session.window_title", "pcdeck Claude 세션", "pcdeck Claude sessions"),
    t("native.session.estimate", "상태는 추정입니다", "Statuses are estimates"),
    t("native.session.empty", "열린 세션이 없습니다", "There are no open sessions"),
    t(
        "native.session.display_only",
        "pcdeck 은 상태 표시만 합니다. 승인·거부는 Claude Code 에서 직접 하세요",
        "pcdeck only shows status. Approve or deny in Claude Code itself",
    ),
    t("native.session.open_settings", "연결 설정 열기", "Open connection settings"),
    t("native.session.no_name", "(이름 없음)", "(no name)"),
    t("native.session.sources", " (훅 {h} / 세션 파일 {f})", " (hook {h} / session file {f})"),
    t("native.session.ago_now", "방금", "Just now"),
    t("native.session.ago_min", "{n}분 전", "{n} min ago"),
    t("native.session.ago_hour", "{n}시간 전", "{n} h ago"),
    t("native.session.ago_day", "{n}일 전", "{n} d ago"),
];
