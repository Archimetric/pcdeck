//! 덱(펼침 패널)의 문구 (R13 T-B1 — `crates/pcdeck/src/panel/`). 타일 머리글·단추·접근성 이름.
//!
//! 한국어는 03 §2.2 덱 문단의 원문 그대로다(앱 시험이 03 과 대조한다). 영어는 타일 한 줄(약 330 DIP)에 들어가도록 짧게 썼다.

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t("native.panel.title", "pcdeck 패널", "pcdeck panel"),
    t("native.panel.state", "PC 상태", "PC status"),
    // 시스템 타일
    t("native.panel.sys_header", "시스템", "System"),
    t("native.panel.cpu", "CPU", "CPU"),
    t("native.panel.disk", "디스크", "Disk"),
    t("native.panel.disk_use", "디스크 사용", "Disk usage"),
    t("native.panel.memory", "메모리", "Memory"),
    t("native.panel.mem_trend", "메모리 추이", "Memory trend"),
    t("native.panel.no_value", "—", "—"),
    // 타일 머리글
    t("native.panel.agenda_header", "오늘 일정", "Today"),
    t("native.panel.music_header", "음악", "Music"),
    t("native.panel.session_header", "Claude Code", "Claude Code"),
    t("native.panel.programs_header", "가장 많이 쓰는 프로그램", "Top apps"),
    t("native.panel.modes_header", "작업 모드", "Work modes"),
    t("native.panel.timer_header", "타이머", "Timer"),
    // 단추
    t("native.panel.pin", "고정", "Pin"),
    t("native.panel.pinned", "고정됨", "Pinned"),
    t("native.panel.open_dashboard", "대시보드 열기", "Dashboard"),
    t("native.panel.glitch", "끊김 표시", "Mark lag"),
    t("native.panel.settings", "설정", "Settings"),
    // 접근성 이름 조각
    t("native.panel.a11y_memory", "메모리 {v} {level}", "Memory {v} {level}"),
    t("native.panel.a11y_cpu", "CPU {v}", "CPU {v}"),
    t("native.panel.a11y_disk", "디스크 사용 {v} {level}", "Disk usage {v} {level}"),
];
