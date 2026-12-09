//! 위젯(막대 ⑤ 타이머 · 덱 타이머·메모 칸)의 문구 (R13 T-B1 — `crates/pcdeck/src/widgets_ui/`).
//!
//! 막대 칩은 좁아서 짧은 꼴(`*_short`)을 따로 둔다 — 영어도 "분" 이 "m" 이 된다.

use crate::i18n::text::{Text, t};

pub const NOTE_WARNING: Text = t("native.widgets.note_warning", "비밀번호나 키는 적지 마세요 — 메모는 암호화되지 않습니다", "Do not write passwords or keys here — notes are not encrypted");

pub const ENTRIES: &[Text] = &[
    // 버튼·라벨
    t("native.widgets.note_save", "저장", "Save"),
    t("native.widgets.pause", "일시정지", "Pause"),
    t("native.widgets.resume", "재개", "Resume"),
    t("native.widgets.cancel", "취소", "Cancel"),
    t("native.widgets.note", "메모", "Note"),
    t("native.widgets.note_line_prefix", "최근 메모: ", "Latest note: "),
    t("native.widgets.note_none", "저장된 메모 없음", "No saved notes"),
    t("native.widgets.note_a11y", "{note} 입력 칸 · {save}", "{note} input · {save}"),
    // 메모 안내(코어 `widgets::notes::WARNING_KO` 와 같은 한국어 — 앱 시험이 대조)
    NOTE_WARNING,
    t("native.widgets.note_saved", "저장했습니다", "Saved"),
    // 막대 ⑤ 타이머
    t("native.widgets.bar_paused", "멈춤 {m}분", "Paused {m} min"),
    t("native.widgets.bar_paused_short", "‖{m}분", "‖{m}m"),
    t("native.widgets.bar_left", "남은 {m}분", "{m} min left"),
    t("native.widgets.bar_left_short", "{m}분", "{m}m"),
    t("native.widgets.bar_done", "타이머 끝", "Timer done"),
    t("native.widgets.bar_done_short", "끝", "Done"),
    // 덱 타이머 줄
    t("native.widgets.panel_paused", "타이머 일시정지 · 남은 {m}분", "Timer paused · {m} min left"),
    t("native.widgets.panel_running", "타이머 · 남은 {m}분", "Timer · {m} min left"),
    t("native.widgets.panel_done", "타이머 끝 ({m}분)", "Timer done ({m} min)"),
    t("native.widgets.start_choice", "{m}분", "{m} min"),
    // 타이머 끝 알림 말풍선
    t("native.widgets.alert_title", "타이머 끝", "Timer done"),
    t("native.widgets.alert_body", "{minutes}분 타이머가 끝났습니다", "Your {minutes}-minute timer has ended"),
];
