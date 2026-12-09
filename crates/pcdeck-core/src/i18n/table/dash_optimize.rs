//! 대시보드 "일괄 최적화" 탭의 문구 (R13 T-B2 — `ui/dashboard/optimize*.js` 와 `index.html` 일괄 최적화 칸).
//!
//! 영어 탭 이름·단계 이름은 막대·덱과 같다(`native_optimize.rs`): **Free memory**(제품·감사 결정), 사용자에게 보이는 말은 **apps**. ①·② 는 단계 이름이라 두 언어가
//! 같다. 닫을 프로그램 후보 한 줄·구역(`dash.cand.*`)과 보호 목록 칸(`dash.protect.*`)은 작업 모드 탭과 같이 쓰므로 `dash_modes.rs` 에 있다.
//! 이 탭은 일괄 최적화를 실행하지 않는다(F-18.9 수동 전용) — 실행·되돌리기는 막대 패널에서만 한다.

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t(
        "dash.optimize.presentation",
        "발표 모드 — 프로그램 이름을 ●●● 로 가렸습니다. 이름을 보고 고르려면 발표 모드를 끄세요. 지금은 새 프로그램을 체크할 수 없습니다.",
        "Presentation mode — app names are hidden as ●●●. Turn presentation mode off to choose by name. New apps cannot be checked right now.",
    ),
    t("dash.optimize.pick_title", "② 에서 닫을 프로그램 고르기", "Choose the apps that step ② closes"),
    t(
        "dash.optimize.pick_hint_where",
        "일괄 최적화 실행은 막대를 눌러 여는 패널의 [일괄 최적화] 에서 합니다. 여기서는 ② 가 닫을 프로그램을 고르고, 보호 목록과 실행 기록을 봅니다(대시보드는 실행하지 않습니다).",
        "Start it with [Free memory…] on the panel that opens when you click the bar. Here you choose the apps step ② closes and look at the protected list and the run history (the dashboard never runs it).",
    ),
    t(
        "dash.optimize.pick_hint_rules",
        "직접 체크한 프로그램만 목록에 들어갑니다. 미리 체크된 것은 없고, 한꺼번에 체크하는 단추도 없습니다. 프로그램이 저장 여부를 물으면 답해야 닫히며, 시간이 지나도 닫히지 않으면 강제로 닫지 않고 '거부'로 남깁니다.",
        "Only the apps you check yourself go on the list. Nothing is pre-checked, and there is no button that checks everything at once. If an app asks whether to save, answer it before it closes. If it still has not closed after the time limit, pcdeck does not force it — it is recorded as 'Refused'.",
    ),
    t("dash.optimize.runs_title", "일괄 최적화 실행 기록", "Free memory run history"),
    t(
        "dash.optimize.runs_hint",
        "① 은 닫지 않고 메모리만 내보내는 단계, ② 는 고른 프로그램을 닫는 단계입니다. ② 를 되돌리려면 막대 패널을 쓰세요.",
        "Step ① only moves memory out and closes nothing; step ② closes the apps you chose. To undo step ②, use the bar panel.",
    ),
    t("dash.optimize.runs_col_step", "단계", "Step"),
    t("dash.optimize.runs_col_inuse", "사용 중 메모리", "Memory in use"),
    t("dash.optimize.runs_col_after5", "5분 뒤", "After 5 min"),
    t("dash.optimize.runs_col_summary", "요약", "Summary"),
    // 실행 기록·보호 목록 보기 (optimize-info.js)
    t("dash.optimize.step_trim", "① 메모리 내보내기", "① Move memory out"),
    t("dash.optimize.step_close", "② 앱 닫기", "② Close apps"),
    t("dash.optimize.prot_builtin", "내장 보호 항목 (뺄 수 없습니다)", "Built-in protected items (cannot be removed)"),
    t("dash.optimize.prot_behavior", "이름과 상관없이, 하는 일로 보호", "Protected by what they do, whatever their name"),
    t("dash.optimize.prot_relation", "함께 보호되는 프로그램", "Apps protected along with them"),
    t("dash.optimize.prot_system", "Windows 핵심·보안 프로그램", "Core Windows and security apps"),
    t(
        "dash.optimize.recheck_no_total",
        "값 있음 (사용 중 메모리는 전체 용량을 읽지 못해 표시하지 못함)",
        "Value recorded (memory in use cannot be shown because total memory could not be read)",
    ),
    t("dash.optimize.recheck_inuse", "사용 중 {gb} GB", "In use {gb} GB"),
    t("dash.optimize.recheck_grown", "다시 늘어난 양 {gb} GB", "grew back {gb} GB"),
    t("dash.optimize.recheck_waiting", "5분 뒤 값을 기다리는 중", "Waiting for the 5-minute value"),
    t("dash.optimize.recheck_missing", "5분 뒤 값 없음(그 전에 종료)", "No 5-minute value (pcdeck exited before then)"),
    t("dash.optimize.revert_line", "되돌림: {s}", "Undone: {s}"),
    t("dash.optimize.runs_empty", "아직 일괄 최적화를 실행한 적이 없습니다.", "Free memory has not been run yet."),
    // ② 목록 고르기 (optimize-list.js)
    t("dash.optimize.row_not_visible", "지금 보이지 않음", "Not visible now"),
    t("dash.optimize.sec_running_hint", "메모리(커밋)를 많이 쓰는 순서입니다. 체크한 프로그램만 ② 가 닫습니다.", "Sorted by memory (commit) use. Step ② closes only the apps you check."),
    t("dash.optimize.sec_listed", "목록에 들어 있지만 이번에는 닫지 않는 프로그램", "Apps on the list that will not be closed this time"),
    t(
        "dash.optimize.sec_listed_hint",
        "지금 실행 중이 아니거나, 보호 대상이거나, 실행 중인 상위 50개 밖입니다. 빼려면 체크를 해제하고 저장하세요.",
        "They are not running now, are protected, or are outside the top 50 running apps. To remove one, uncheck it and save.",
    ),
    t("dash.optimize.now_commit", "지금 커밋 차지 {gb} GB", "Commit charge now {gb} GB"),
    t("dash.optimize.now_inuse", "사용 중 메모리 {gb} GB", "Memory in use {gb} GB"),
    t(
        "dash.optimize.now_freed",
        "저장한 목록을 닫으면 예상 확보 커밋 {gb} GB (닫을 {close}개, 건너뛸 {skip}개)",
        "Closing the saved list is expected to free {gb} GB of commit (to close: {close}, to skip: {skip})",
    ),
    t("dash.optimize.save_failed", "저장하지 못했습니다 — {why}", "Could not save — {why}"),
    t("dash.optimize.save_failed_unchecked", "(해당 항목의 체크를 풀었습니다. 저장된 것은 없습니다.)", "(That item was unchecked. Nothing was saved.)"),
    t("dash.optimize.save_failed_nothing", "(저장된 것은 없습니다.)", "(Nothing was saved.)"),
    t("dash.optimize.saved_notice", "저장했습니다 — 닫을 프로그램 {n}개", "Saved — apps to close: {n}"),
    // 읽기 실패 (optimize.js)
    t("dash.optimize.runs_failed", "실행 기록을 읽지 못했습니다 — {why}", "Could not read the run history — {why}"),
    t("dash.optimize.prot_failed", "보호 목록을 읽지 못했습니다 — {why}", "Could not read the protected list — {why}"),
];
