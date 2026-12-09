//! 코어 응답의 구체 문구 — 일괄 최적화 화면(R2c) 중 막대·패널 표(`native_optimize.rs`)에 없던 것 (R13 T-B4a, `modes::optimize::text`·`ipc::optimize`).
//!
//! 한국어는 03 F-18·§3.3.1 원문 그대로다(`tests/optimize_text.rs` 가 03 과 대조). 버튼 제목·정직 안내·행 경고·건너뜀 이유는
//! `native_optimize.rs` 의 이름 붙은 줄을 코어가 그대로 가리킨다. 굵게 보일 부분(`TRIM_NOTICE_EMPHASIS`)은 두 언어 모두 안내 본문 안에 그대로 들어 있다.

use crate::i18n::text::{Text, t};

pub const TRIM_NOTICE_EMPHASIS: Text = t(
    "optimize.trim_notice_emphasis",
    "가상 메모리 부족의 원인인 커밋 차지는 거의 줄지 않습니다.",
    "commit charge — the cause of virtual-memory shortages — barely drops.",
);
pub const PROTECTED_NOTICE: Text = t(
    "optimize.protected_notice",
    "Claude Code·터미널·Zoom·녹화 프로그램은 일괄 최적화가 건드리지 않습니다",
    "Free memory never touches Claude Code, terminals, Zoom or recording apps",
);
pub const BROWSER_NOTE: Text = t(
    "optimize.browser_note",
    "브라우저를 닫으면 브라우저 안의 연결·확장도 끊깁니다",
    "Closing a browser also cuts the connections and extensions inside it",
);
pub const RELATION: Text = t(
    "optimize.relation",
    "위 프로그램이 띄운 프로세스와, 위 프로그램을 안에 품은 프로그램(예: 통합 터미널을 띄운 VS Code)도 건드리지 않습니다",
    "Processes started by the apps above, and apps that contain them (for example VS Code running an integrated terminal), are not touched either",
);

pub const ENTRIES: &[Text] = &[TRIM_NOTICE_EMPHASIS, PROTECTED_NOTICE, BROWSER_NOTE, RELATION];
