//! 대시보드 홈 — 세션 묶음 카드(원장 R-042, `agent-sessions.js`)의 화면 문구 (R13 T-A1a — `ui/dashboard/winset-strings.js` 보충 표에서 같은 키·같은 문장으로 옮김).
//!
//! 보기 전용 카드다. 보충 표 비우기는 T-A1b, 두 쪽 대조는 `tests/i18n_groups.rs`.

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    // 홈 — Claude 세션 묶음 카드 (원장 R-042, agent-sessions.js). 보기 전용
    t("memory.claude.title", "Claude 세션 묶음", "Claude Code sessions"),
    t(
        "memory.claude.hint",
        "Claude Code 세션(claude.exe)마다 그 세션이 띄운 프로세스(MCP 서버 등)를 묶어 보입니다. 메모리는 커밋 차지(개인 메모리) 기준입니다. 보기 전용 — 아무것도 끄거나 바꾸지 않습니다.",
        "Groups the processes each Claude Code session (claude.exe) started, such as MCP servers. Memory is commit charge (private memory). View only — nothing is closed or changed.",
    ),
    t("memory.claude.reload", "새로 고침", "Refresh"),
    t("memory.claude.loading", "읽는 중…", "Reading…"),
    t("memory.claude.summary", "세션 {sessions}개 · claude.exe {procs}개 · 합계 {total}", "{sessions} sessions · {procs} claude.exe · total {total}"),
    t("memory.claude.read_at", "읽은 시각 {time}", "Read at {time}"),
    t("memory.claude.masked", "발표 모드 — 이름을 가렸습니다", "Presentation mode — names hidden"),
    t("memory.claude.col.session", "세션 (시작 시각)", "Session (started)"),
    t("memory.claude.col.self", "본체", "Main"),
    t("memory.claude.col.children", "자식", "Child procs"),
    t("memory.claude.col.children_mem", "자식 메모리", "Child mem"),
    t("memory.claude.col.total", "합계", "Total"),
    t("memory.claude.col.kinds", "내역 (MCP 서버 등)", "Breakdown (MCP servers etc.)"),
    t("memory.claude.count", "{n}개", "{n}"),
    t("memory.claude.pid", "PID {pid}", "PID {pid}"),
    t("memory.claude.started_unknown", "시작 시각 모름", "Start time unknown"),
    t("memory.claude.kind", "{name} {n}개 · {size}", "{name} ×{n} · {size}"),
    t("memory.claude.kind_unreadable", " · 못 읽음 {n}", " · {n} unreadable"),
    t("memory.claude.kind_exe_title", "명령줄에서 서버 이름을 뽑지 못해 실행 파일 이름으로 묶었습니다", "No server name found in the command line — grouped by executable name"),
    t("memory.claude.flag_nested", "안쪽 claude.exe {n}", "{n} nested claude.exe"),
    t("memory.claude.flag_self_unreadable", "본체 메모리 못 읽음", "Main process unreadable"),
    t("memory.claude.flag_unreadable", "메모리 못 읽은 자식 {n}", "{n} children unreadable"),
    t("memory.claude.flag_unverified", "부모 확인 못 함 {n}", "{n} with unverified parent"),
    t("memory.claude.dup", "{label} {n}개 · {size} — 세션 {sessions}곳에서 따로 떠 있음", "{label} ×{n} · {size} — running separately in {sessions} sessions"),
    t("memory.claude.dup_none", "중복 없음 — 같은 서버가 여러 세션에서 따로 떠 있지 않습니다", "No duplicates — no server is running separately in more than one session"),
    t(
        "memory.claude.honest",
        "확인 못 한 프로세스 {n}개 — 메모리를 읽지 못함 {unreadable}개(합계에 0 으로 셈) · 부모를 확인하지 못해 어느 세션에도 넣지 않음 {unverified}개",
        "{n} processes not verified — memory unreadable: {unreadable} (counted as 0 in totals) · parent unverified, not assigned to any session: {unverified}",
    ),
    t("memory.claude.honest_none", "확인 못 한 프로세스 없음", "No unverified processes"),
    t("memory.claude.exe_named", "서버 이름을 뽑지 못해 실행 파일 이름으로 묶은 프로세스 {n}개", "{n} processes grouped by executable name (no server name found)"),
    t("memory.claude.none", "실행 중인 Claude Code 세션이 없습니다", "No Claude Code sessions are running"),
    t("memory.claude.read_failed", "읽지 못했습니다 — {why}", "Could not read — {why}"),
    t("memory.claude.err_shape", "본체 응답 형식이 이 화면과 맞지 않습니다", "The response from pcdeck does not match this screen"),
    t("memory.claude.no_reply", "본체가 아직 답하지 않았습니다 — 잠시 뒤 새로 고침을 눌러 보세요", "pcdeck has not answered yet — try Refresh in a moment"),
    t("memory.claude.err_unknown", "알 수 없는 오류", "Unknown error"),
    t("memory.claude.safe_mode", "안전 모드에서는 측정하지 않습니다.", "Not measured in safe mode."),
];
