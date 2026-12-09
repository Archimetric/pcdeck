//! 일괄 최적화 카드(미리보기·확인·실행 중·결과)의 문구 (R13 T-B1 — `crates/pcdeck/src/modes_ui/optimize_*.rs`).
//!
//! 한국어 원문은 코어 `modes::optimize::text`(03 원문 상수)와 글자 단위로 같다 — 앱 시험(`optimize_text.rs`)이 대조한다. 영어는 위험·손실을
//! 약하게 쓰지 않는다(F-36.5). ①·② 는 단계 이름이라 두 언어가 같다.

use crate::i18n::text::{Text, t};

pub const TRIM_TITLE: Text = t("native.optimize.trim_title", "앱은 그대로, 안 쓰는 메모리 내보내기", "Keep apps open, move unused memory out");
pub const CLOSE_TITLE: Text = t("native.optimize.close_title", "미리 고른 무거운 앱 닫기", "Close the heavy apps you picked");
pub const TRIM_NOTICE: Text = t(
        "native.optimize.trim_notice",
        "프로그램은 닫지 않고, 지금 안 쓰는 메모리를 디스크로 내보냅니다. '사용 중 메모리' 숫자는 바로 줄지만 가상 메모리 부족의 원인인 커밋 차지는 거의 줄지 않습니다. 그 프로그램을 다시 쓰면 잠깐 느려질 수 있습니다. 커밋 차지를 줄이려면 ② (프로그램 닫기)를 쓰세요.",
        "No apps are closed. Memory they are not using right now is moved out to disk. The 'memory in use' number drops right away, but commit charge — the cause of virtual-memory shortages — barely drops. An app can be briefly slow when you use it again. To reduce commit charge, use ② (close apps).",
    );
pub const MEETING_WARNING: Text = t(
        "native.optimize.meeting_warning",
        "회의·녹화 중에는 ① 을 권하지 않습니다 — 내보낸 메모리를 다시 읽느라 디스크가 몰려 화면 공유·녹화가 끊길 수 있습니다",
        "Step ① is not recommended during meetings or recording — reading the moved-out memory back loads the disk, and screen sharing or recording can stutter",
    );
pub const ROW_WARNING: Text = t(
        "native.optimize.row_warning",
        "닫으면 저장하지 않은 작업이 사라질 수 있습니다 — 프로그램이 물어보면 답해야 닫힙니다",
        "Closing an app loses its unsaved work — if it asks, answer before it closes",
    );
pub const EMPTY_LIST: Text = t("native.optimize.empty_list", "닫을 앱을 먼저 고르세요", "Choose the apps to close first");
pub const BLOCKED_BY_MODE: Text = t(
        "native.optimize.blocked_by_mode",
        "[{name}] 모드가 켜져 있는 동안에는 ① 을 쓸 수 없습니다 — 그 모드를 되돌리면 바로 쓸 수 있습니다",
        "Step ① is unavailable while [{name}] mode is on — undo that mode and it works right away",
    );
pub const P_MEETING: Text = t("native.optimize.protect.meeting", "지금 회의·녹음 중이라 이번에는 건너뜁니다", "In a meeting or recording right now — skipped this time");
pub const P_PLAYBACK: Text = t("native.optimize.protect.playback", "지금 소리를 내는 중이라 이번에는 건너뜁니다", "Playing sound right now — skipped this time");
pub const P_CHILD: Text = t(
        "native.optimize.protect.child",
        "보호 프로그램(Claude Code·터미널 등)이 띄운 프로세스라 건드리지 않습니다",
        "Started by a protected app (Claude Code, a terminal, and so on) — left untouched",
    );
pub const P_PARENT: Text = t(
        "native.optimize.protect.parent",
        "안에서 보호 프로그램(터미널·Claude Code 등)이 돌고 있어 닫으면 함께 끝나므로 건드리지 않습니다",
        "A protected app (a terminal, Claude Code, and so on) runs inside it and would end with it — left untouched",
    );
pub const P_USER_NAME: Text = t("native.optimize.protect.user_name", "사용자가 보호 목록에 더한 프로그램이라 건드리지 않습니다", "You added it to the protected list — left untouched");
pub const P_SYSTEM: Text = t("native.optimize.protect.system", "Windows 핵심·보안 프로그램이라 건드리지 않습니다", "A core Windows or security app — left untouched");
pub const P_SELF: Text = t("native.optimize.protect.self", "pcdeck 자신이라 건드리지 않습니다", "It is pcdeck itself — left untouched");
pub const P_TRIGGER: Text = t("native.optimize.protect.trigger", "모드를 시작하게 한 프로그램이라 건드리지 않습니다", "It started the mode — left untouched");
pub const P_BUILTIN_NAME: Text = t("native.optimize.protect.builtin_name", "작업 연결 보호 목록에 있어 건드리지 않습니다", "In Always-protected apps — left untouched");
pub const P_OTHER: Text = t("native.optimize.protect.other", "보호 대상인지 확인하지 못해 건드리지 않습니다", "Could not confirm whether it is protected — left untouched");

pub const ENTRIES: &[Text] = &[
    // 03 원문 상수와 짝이 있는 문구(코어 `optimize::text`)
    TRIM_TITLE,
    CLOSE_TITLE,
    TRIM_NOTICE,
    MEETING_WARNING,
    ROW_WARNING,
    EMPTY_LIST,
    BLOCKED_BY_MODE,
    // ② 목록에서 건너뛰는 이유(코어 `optimize::text::protect_label_ko`)
    P_MEETING,
    P_PLAYBACK,
    P_CHILD,
    P_PARENT,
    P_USER_NAME,
    P_SYSTEM,
    P_SELF,
    P_TRIGGER,
    P_BUILTIN_NAME,
    P_OTHER,
    t("native.optimize.skip_default", "이번에는 건너뜁니다", "Skipped this time"),
    // 버튼·제목
    t("native.optimize.btn.trim", "① 실행", "Run ①"),
    t("native.optimize.btn.close", "② 실행", "Run ②"),
    t("native.optimize.btn.confirm", "그래도 ① 실행", "Run ① anyway"),
    t("native.optimize.btn.back", "돌아가기", "Go back"),
    t("native.optimize.preview_title", "일괄 최적화 미리보기", "Free memory preview"),
    t("native.optimize.nothing_run", "아직 아무것도 실행하지 않았습니다 — ①·② 는 따로 누릅니다", "Nothing has been run yet — ① and ② are run separately"),
    // 미리보기 줄
    t("native.optimize.memory_now", "지금 커밋 차지 {commit} GB · 사용 중 메모리 {inuse} GB", "Commit charge now {commit} GB · memory in use {inuse} GB"),
    t("native.optimize.memory_reading", "지금 메모리를 읽는 중…", "Reading memory…"),
    t("native.optimize.building", "  미리보기를 만드는 중…", "  Building the preview…"),
    t("native.optimize.trim_none", "  지금 줄일 수 있는 프로그램이 없습니다", "  No apps can be trimmed right now"),
    t("native.optimize.trim_counts", "  대상 {n}개 · 작업 집합 {gb} GB", "  {n} targets · working set {gb} GB"),
    t(
        "native.optimize.trim_excluded",
        "  건드리지 않음 {total}개 (보호 {p} · 앞 창 {f} · 소리 {s} · 권한 {a})",
        "  {total} left untouched (protected {p} · foreground {f} · playing sound {s} · permission {a})",
    ),
    t("native.optimize.trim_confirm_hint", "  ① 을 누르면 한 번 더 확인합니다", "  Pressing ① asks for one more confirmation"),
    t("native.optimize.close_freed", "  예상 확보 커밋 {gb} GB", "  Expected commit freed {gb} GB"),
    t("native.optimize.confirm_counts", "대상 {n}개 · 작업 집합 {gb} GB", "{n} targets · working set {gb} GB"),
    t("native.optimize.confirm_title", "① 을 그래도 실행할까요?", "Run ① anyway?"),
    // 실행 중 카드
    t("native.optimize.running.trim", "안 쓰는 메모리를 내보내는 중 — 프로그램은 닫지 않습니다", "Moving unused memory out — no apps are closed"),
    t("native.optimize.running.trim_after", "끝나고 10초 뒤 값을 잽니다", "The value is measured 10 seconds after it ends"),
    t("native.optimize.running.close", "고른 프로그램에 종료를 요청하는 중 — 강제로 닫지 않습니다", "Asking the chosen apps to quit — nothing is force-closed"),
    t("native.optimize.running.close_ask", "프로그램이 '저장할까요?' 를 물으면 답해야 닫힙니다", "If an app asks 'Save changes?', answer it before it closes"),
    // 결과 카드
    t(
        "native.optimize.before_after",
        "커밋 차지 {c0} → {c1} GB · 사용 중 메모리 {m0} → {m1} GB",
        "Commit charge {c0} → {c1} GB · memory in use {m0} → {m1} GB",
    ),
    t("native.optimize.recheck.waiting", "{minutes}분 뒤 사용 중 메모리를 한 번 더 잽니다", "Memory in use is measured once more in {minutes} min"),
    t("native.optimize.recheck.regrow", "다시 늘어난 양 {gb} GB", "grew back {gb} GB"),
    t("native.optimize.recheck.no_regrow", "다시 늘어나지 않음", "did not grow back"),
    t("native.optimize.recheck.unknown_regrow", "다시 늘어난 양 — GB", "grew back — GB"),
    t("native.optimize.recheck.filled", "{minutes}분 뒤 사용 중 메모리 {gb} GB ({tail})", "Memory in use after {minutes} min: {gb} GB ({tail})"),
    t("native.optimize.recheck.missed", "{minutes}분 뒤 값 없음 (그 시각에 재지 못했습니다)", "No value after {minutes} min (it could not be measured then)"),
    t("native.optimize.recheck.failed", "{minutes}분 뒤 값을 재지 못했습니다 — {why}", "Could not measure after {minutes} min — {why}"),
    t(
        "native.optimize.result.existing",
        "이미 적용 중인 실행이 있어 새로 실행하지 않았습니다 — 되돌리려면 [되돌리기]",
        "A run is already applied, so nothing new was run — use [Undo] to revert",
    ),
    t(
        "native.optimize.result.revert_hint",
        "되돌리려면 패널·트레이의 [되돌리기] — 막대에 '{name} ②' 가 보이는 동안",
        "To undo, use [Undo] on the panel or in the tray — while '{name} ②' shows on the bar",
    ),
    t("native.optimize.result.title", "일괄 최적화 {step} 결과", "Free memory step {step} result"),
    t("native.optimize.result.line", "일괄 최적화 {step}: {s}", "Free memory step {step}: {s}"),
    t("native.optimize.run_failed", "{step} 을 실행하지 못했습니다 — {why}", "Could not run step {step} — {why}"),
    t("native.optimize.unexpected_reply", "예상하지 못한 응답 {other}", "Unexpected reply {other}"),
];
