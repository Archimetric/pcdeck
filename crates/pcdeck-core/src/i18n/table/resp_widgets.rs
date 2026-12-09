//! 코어 응답·오류의 구체 문구 — 위젯(메모·타이머, R2b) (R13 T-B4a, `widgets::notes`·`widgets::timer`). 한국어는 옮기기 전 코어 글자 그대로다.

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t("widgets.note.empty", "메모가 비어 있습니다", "The note is empty"),
    t("widgets.note.too_long", "메모는 {max}자까지입니다", "A note can be up to {max} characters"),
    t("widgets.timer.already_active", "이미 진행 중인 타이머가 있습니다", "A timer is already running"),
    t("widgets.timer.none", "진행 중인 타이머가 없습니다", "No timer is running"),
    t("widgets.timer.not_running", "실행 중인 타이머만 일시정지할 수 있습니다", "Only a running timer can be paused"),
    t("widgets.timer.not_paused", "일시정지한 타이머만 다시 시작할 수 있습니다", "Only a paused timer can be resumed"),
    t("widgets.timer.minutes", "타이머 길이는 {min}~{max}분입니다", "The timer length must be {min} to {max} minutes"),
];
