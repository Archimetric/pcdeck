//! 작업 모드 화면(덱 작업 모드 칸·막대 모드 자리·미리보기·결과·알림 카드·트레이)의 문구 (R13 T-B1 — `crates/pcdeck/src/modes_ui/model.rs`·`flow.rs`·`card.rs`).
//!
//! 위험·손실 문장은 영어가 약하게 쓰지 않는다(F-36.5 — "may" 로 확정 손실을 흐리지 않음). 일괄 최적화 이름은 두 곳에 같은 영어를 쓴다
//! (`native.modes.optimize_name` — 대시보드 T-B2 가 같은 말을 쓴다).

use crate::i18n::text::{Text, t};

pub const SUMMARY: Text = t("native.modes.summary", "성공 {ok} · 거부 {refused} · 실패 {failed} · 건너뜀 {skipped}", "Succeeded {ok} · Refused {refused} · Failed {failed} · Skipped {skipped}");
pub const SUMMARY_ASKED: Text = t("native.modes.summary.asked", " · 물어봄 {n}", " · Asked {n}");
pub const R_PROTECTED_TARGET: Text = t("native.modes.reason.protected_target", "보호 목록에 있어 건드리지 않았습니다", "On the protected list — left untouched");
pub const R_TIMEOUT: Text = t("native.modes.reason.timeout", "제한 시간 안에 닫히지 않았습니다 — 강제로 닫지 않았습니다", "Did not close within the time limit — it was not force-closed");
pub const R_DIALOG_SUSPECTED: Text = t(
        "native.modes.reason.dialog_suspected",
        "확인 창(예: 저장할까요?)을 띄운 것으로 추정됩니다 — 직접 확인해 주세요. 강제로 닫지 않았습니다",
        "It seems to be showing a confirmation window (for example, 'Save changes?') — please check it yourself. It was not force-closed",
    );
pub const R_ACCESS_DENIED: Text = t("native.modes.reason.access_denied", "권한이 부족해 바꿀 수 없습니다", "Not enough permission to change it");
pub const R_ELEVATED_PROCESS: Text = t("native.modes.reason.elevated_process", "관리자 권한으로 실행 중인 프로그램이라 건드릴 수 없습니다", "Running as administrator — it cannot be touched");
pub const R_INTERRUPTED: Text = t("native.modes.reason.interrupted", "중단되어 실행하지 않았습니다", "Interrupted — not run");
pub const R_NO_WINDOW: Text = t("native.modes.reason.no_window", "창이 없는 프로그램이라 닫기 요청을 보낼 수 없습니다", "The app has no window, so a close request cannot be sent");
pub const R_INTERRUPTED_MIDWAY: Text = t("native.modes.reason.interrupted_midway", "실행 도중 중단되어 결과를 확인하지 못했습니다", "Interrupted while running — the result is unknown");
pub const R_NOT_RUNNING: Text = t("native.modes.reason.not_running", "실행 중이 아니었습니다", "Was not running");
pub const R_TARGET_GONE: Text = t("native.modes.reason.target_gone", "대상 프로그램이 이미 끝났습니다", "The app has already ended");
pub const R_ALREADY_RUNNING: Text = t("native.modes.reason.already_running", "이미 실행 중이라 다시 실행하지 않았습니다", "Already running — not started again");
pub const R_RESTORE_NONE: Text = t("native.modes.reason.restore_none", "다시 실행하지 않도록 설정된 항목입니다", "Set not to be started again");
pub const R_ASK_USER: Text = t("native.modes.reason.ask_user", "다시 실행할지 물어보도록 설정된 항목입니다", "Set to ask before starting again");
pub const R_NO_EXE_PATH: Text = t("native.modes.reason.no_exe_path", "다시 실행할 경로를 알 수 없습니다", "The path to start it again is unknown");
pub const R_BEFORE_UNREADABLE: Text = t("native.modes.reason.before_unreadable", "현재 상태를 읽지 못해 되돌릴 근거가 없어 실행하지 않았습니다", "The current state could not be read, so there is nothing to undo from — not run");
pub const R_NOT_SUPPORTED: Text = t("native.modes.reason.not_supported", "이 버전에서 실행하지 않는 동작입니다", "This version does not run that action");
pub const R_BAD_BEFORE_STATE: Text = t("native.modes.reason.bad_before_state", "기록된 이전 상태를 읽을 수 없습니다", "The saved earlier state cannot be read");
pub const R_FOREGROUND_WINDOW: Text = t("native.modes.reason.foreground_window", "지금 쓰고 있는 창의 프로그램이라 건드리지 않았습니다", "It is the app you are using right now — left untouched");
pub const R_OTHER: Text = t("native.modes.reason.other", "Windows 가 요청을 거절했습니다", "Windows refused the request");

pub const SCHEDULE_TITLE: Text = t("native.modes.schedule.title", "{t} — 예약 시각 {n}분 전", "{t} — scheduled in {n} min");
pub const SCHEDULE_TITLE_NOW: Text = t("native.modes.schedule.title_now", "{t} — 예약 시각입니다", "{t} — scheduled for now");
pub const WARN_UNSAVED: Text = t("native.modes.warn.unsaved", "닫으면 저장하지 않은 작업이 사라질 수 있습니다", "Closing an app loses any unsaved work in it");
pub const WARN_CLOUD: Text = t(
        "native.modes.warn.cloud",
        "실험적 기능: 동기화 앱을 잠시 끕니다. 꺼져 있는 동안 온라인 전용 파일은 열리지 않습니다",
        "Experimental: sync apps are turned off for a while. Online-only files cannot be opened while they are off",
    );
pub const NOTE_RESTORE: Text = t(
        "native.modes.note.restore",
        "프로그램을 다시 실행했습니다. 이전 작업 내용이 돌아오는지는 각 프로그램에 따라 다릅니다",
        "The app was started again. Whether your earlier work comes back depends on the app",
    );

pub const ENTRIES: &[Text] = &[
    // 내장 모드 버튼(덱 작업 모드 칸) — 짧은 글자
    t("native.modes.btn.class", "수업", "Class"),
    t("native.modes.btn.record", "녹화", "Recording"),
    t("native.modes.btn.dev", "개발", "Dev"),
    t("native.modes.fallback_name", "작업", "Work"),
    t("native.modes.optimize_name", "일괄 최적화", "Free memory"),
    // 비어 있는 모드 카드
    t("native.modes.empty_head", "[{name}] 모드에 닫을 프로그램이 아직 없습니다", "No apps to close in [{name}] mode yet"),
    t("native.modes.empty_tail", "대시보드에서 고르세요", "Choose them in the dashboard"),
    t("native.modes.empty_go", "고르러 가기", "Choose apps"),
    t("native.modes.empty_note", "미리 체크해 두지 않습니다 — 직접 고른 프로그램만 닫습니다", "Nothing is pre-checked — only the apps you choose are closed"),
    // 모드 이름 꼴
    t("native.modes.title", "{n} 모드", "{n} mode"),
    // 막대·덱 글자
    t("native.modes.bar.applying", "{t} 적용 중", "Applying {t}"),
    t("native.modes.bar.reverting", "{t} 되돌리는 중", "Undoing {t}"),
    // 일괄 최적화 이름이 들어가는 문장은 별도 키 — 영어는 이름 자리에 "Free memory" 를 끼우면 문장이 깨진다("Running Free memory ①")
    t("native.modes.bar.optimizing", "일괄 최적화 {step} 실행 중", "Freeing memory — step {step}"),
    t("native.modes.bar.baseline", "기준 상태로 정리 중", "Back to baseline"),
    t("native.modes.line.applying", "{t} 적용 중 — 프로그램이 닫히기를 기다립니다", "Applying {t} — waiting for apps to close"),
    t("native.modes.line.optimizing", "{bar} — 끝날 때까지 다른 모드는 누를 수 없습니다", "{bar} · other modes on hold"),
    t("native.modes.elapsed", "{t} {n}분", "{t} {n} min"),
    // 막대 칩은 폭이 좁아 영어 단위를 줄인다(최악 폭 시험이 지킨다) — 한국어는 같다
    t("native.modes.elapsed_bar", "{t} {n}분", "{t} {n}m"),
    t("native.modes.revert_failed", "{t} 되돌리기 실패", "{t} undo failed"),
    t("native.modes.needs_check", "{t} 확인 필요", "{t} needs a check"),
    t("native.modes.attention_one", "{first} 가 확인을 기다립니다 (추정)", "{first} appears to be waiting for your confirmation"),
    t("native.modes.attention_many", "{first} 외 {n}개가 확인을 기다립니다 (추정)", "{first} and {n} more appear to be waiting for your confirmation"),
    t("native.modes.check_manually", "직접 확인", "Check"),
    t("native.modes.revert", "되돌리기", "Undo"),
    t("native.modes.revert_again", "다시 되돌리기", "Undo again"),
    t("native.modes.revert_resume", "이어서 되돌리기", "Resume undo"),
    t("native.modes.stuck_revert_failed", "{t} — 되돌리지 못한 항목이 있습니다", "{t} — some items could not be undone"),
    t("native.modes.stuck_reverting", "{t} — 되돌리던 중 멈춤", "{t} — stopped while undoing"),
    t("native.modes.stuck_applying", "{t} — 적용하던 중 멈춤", "{t} — stopped while applying"),
    // 미리보기
    t("native.modes.power.not_requested", "전원: 바꾸지 않음", "Power: unchanged"),
    t("native.modes.power.single_plan", "전원: 바꾸지 않음 (이 PC 의 전원 구성표가 1개뿐)", "Power: unchanged (this PC has only one power plan)"),
    t("native.modes.power.unknown_scheme", "전원: 모드의 구성표가 이 PC 에 없어 바꾸지 않음", "Power: unchanged (the mode's plan does not exist on this PC)"),
    t("native.modes.power.already_active", "전원: 이미 그 구성표", "Power: that plan is already active"),
    t("native.modes.power.change", "전원: 구성표를 바꿈 (되돌리면 원래대로)", "Power: the plan is changed (undo restores it)"),
    t("native.modes.power.read_failed", "전원: 구성표를 읽지 못해 바꾸지 않음", "Power: unchanged (the plan could not be read)"),
    t("native.modes.pv.counts", "닫을 프로그램 {close}개 · 효율 모드 {throttle}개", "{close} apps to close · {throttle} in efficiency mode"),
    t("native.modes.pv.more", "  외 {n}개", "  +{n} more"),
    t("native.modes.pv.cloud_same", "동기화 앱: 그대로", "Sync apps: unchanged"),
    t("native.modes.pv.cloud_pause", "동기화 앱: {names} 잠시 끔 (실험적)", "Sync apps: {names} turned off for a while (experimental)"),
    t("native.modes.pv.awake", "절전 방지: {v}", "Keep awake: {v}"),
    t("native.modes.on", "켬", "On"),
    t("native.modes.off", "끔", "Off"),
    t("native.modes.pv.freed", "예상 확보 커밋 {gb} GB", "Expected commit freed {gb} GB"),
    t("native.modes.pv.protected_extra", " (보호 목록 {n}개)", " ({n} on the protected list)"),
    t("native.modes.pv.skipped", "하지 않는 항목 {n}개{extra} — 실행 중이 아니거나 보호 대상", "{n} items not run{extra} — not running or protected"),
    t("native.modes.pv.nothing", "지금 실행할 것이 없습니다", "Nothing to run right now"),
    t("native.modes.pv.title", "{t} 미리보기", "{t} preview"),
    // 경고 — 코어 `plan::WARN_*` 와 같은 뜻. 확정 손실은 단정으로 쓴다
    WARN_UNSAVED,
    WARN_CLOUD,
    NOTE_RESTORE,
    // 결과 요약
    SUMMARY,
    SUMMARY_ASKED,
    // 항목별 이유 — 코어 `modes::reason_ko` 와 같은 뜻
    R_PROTECTED_TARGET,
    R_TIMEOUT,
    R_DIALOG_SUSPECTED,
    R_ACCESS_DENIED,
    R_ELEVATED_PROCESS,
    R_INTERRUPTED,
    R_NO_WINDOW,
    R_INTERRUPTED_MIDWAY,
    R_NOT_RUNNING,
    R_TARGET_GONE,
    R_ALREADY_RUNNING,
    R_RESTORE_NONE,
    R_ASK_USER,
    R_NO_EXE_PATH,
    R_BEFORE_UNREADABLE,
    R_NOT_SUPPORTED,
    R_BAD_BEFORE_STATE,
    R_FOREGROUND_WINDOW,
    R_OTHER,
    // 결과 말풍선
    t("native.modes.commit_line", "커밋 차지 {before} → {after} GB", "Commit charge {before} → {after} GB"),
    t("native.modes.existing.title", "{t} 은 이미 적용 중입니다", "{t} is already applied"),
    t("native.modes.existing.line", "새로 적용하지 않았습니다 — 되돌리려면 [되돌리기]", "Nothing new was applied — use [Undo] to revert"),
    t("native.modes.not_forced", "{a} — 강제로 닫지 않았습니다", "{a} — nothing was force-closed"),
    t("native.modes.apply.title", "{t} 적용", "{t} applied"),
    t("native.modes.revert.in_progress", "{t} 을 되돌리는 중입니다", "Undoing {t}"),
    t("native.modes.revert.in_progress_line", "끝나면 결과를 알려 드립니다", "You will see the result when it finishes"),
    t("native.modes.revert.already", "{t} 은 이미 되돌렸습니다", "{t} was already undone"),
    t("native.modes.revert.already_line", "더 할 일이 없습니다", "Nothing more to do"),
    t("native.modes.revert.leftover", "복원하지 못한 항목 {n}개 — 직접 확인하세요", "{n} items could not be restored — check them yourself"),
    t("native.modes.revert.title", "{t} 되돌림", "{t} undone"),
    t("native.modes.apply_line_fail", "{s} — 못 한 항목 {n}개", "{s} — {n} items not done"),
    t("native.modes.revert_line", "되돌림: {s}", "Undone: {s}"),
    t("native.modes.ask.title", "{app} 를 다시 실행할까요?", "Start {app} again?"),
    t(
        "native.modes.ask.line",
        "모드를 적용할 때 닫았던 프로그램입니다. 이전 작업 내용이 돌아오는지는 프로그램에 따라 다릅니다",
        "This app was closed when the mode was applied. Whether your earlier work comes back depends on the app",
    ),
    // 시작 시 복구 안내
    t("native.modes.state.applying", "적용하던 중", "while applying"),
    t("native.modes.state.active", "적용된 채", "while applied"),
    t("native.modes.state.reverting", "되돌리던 중", "while undoing"),
    t("native.modes.state.other", "끝나지 않은 채", "before it finished"),
    t("native.modes.recovery.line", "{t} — 지난번 {state} 꺼졌습니다", "{t} — pcdeck closed last time {state}"),
    t("native.modes.recovery.undo", "되돌릴 동작 {n}개{extra}", "{n} actions to undo{extra}"),
    t("native.modes.recovery.uncertain", " (실행 여부 모름 {n}개 포함)", " (including {n} that may or may not have run)"),
    t("native.modes.recovery.only_revert", "되돌리던 실행이라 이어서 되돌리기만 할 수 있습니다", "This was an undo in progress, so you can only continue undoing"),
    t("native.modes.recovery.title", "진행 중이던 모드가 있습니다", "A mode was still in progress"),
    // 트리거·예약·해제·카운트다운 카드
    t("native.modes.trigger.started", "{app} 가 시작됐습니다", "{app} started"),
    t("native.modes.trigger.pressure", "메모리가 부족합니다 (커밋 차지 85% 이상)", "Memory is low (commit charge 85% or more)"),
    t("native.modes.trigger.title", "{t}를 켤까요?", "Turn on {t}?"),
    t("native.modes.trigger.preview_first", "켜기를 누르면 미리보기를 먼저 보여 드립니다", "Turning it on shows a preview first"),
    t("native.modes.release.title", "{t}를 해제할까요?", "Turn off {t}?"),
    t("native.modes.release.ended", "{app} 가 끝났습니다", "{app} ended"),
    t("native.modes.countdown.apply", "{n}초 뒤 {t}를 적용합니다", "Applying {t} in {n} s"),
    t("native.modes.countdown.release", "{n}초 뒤 {t}를 해제합니다", "Turning off {t} in {n} s"),
    t("native.modes.countdown.cancel", "취소하면 아무것도 하지 않습니다", "Cancel to do nothing"),
    SCHEDULE_TITLE,
    SCHEDULE_TITLE_NOW,
    // 작업 모드를 쓸 수 없는 이유(엔진 없음)
    t("native.modes.unavail.safe_mode", "안전 모드에서는 작업 모드를 쓸 수 없습니다", "Work modes are not available in safe mode"),
    t("native.modes.unavail.data", "작업 모드를 쓸 수 없습니다 — 데이터를 열지 못했습니다", "Work modes are not available — the data could not be opened"),
    t("native.modes.unavail.thread", "작업 모드를 쓸 수 없습니다 — 작업 스레드를 만들지 못했습니다", "Work modes are not available — the worker thread could not be started"),
    t("native.modes.unavail.stopped", "작업 모드 엔진이 멈췄습니다", "The work mode engine has stopped"),
    t("native.modes.unavail.quitting", "종료 중", "Shutting down"),
    // 카드 버튼
    t("native.modes.card.cancel", "취소", "Cancel"),
    t("native.modes.card.close", "닫기", "Close"),
    t("native.modes.card.apply", "적용", "Apply"),
    t("native.modes.card.keep", "그대로 두기", "Leave as is"),
    t("native.modes.card.relaunch", "다시 실행", "Start again"),
    t("native.modes.card.skip", "건너뛰기", "Skip"),
    t("native.modes.card.later", "나중에", "Later"),
    t("native.modes.card.turn_on", "{t} 켜기", "Turn on {t}"),
    t("native.modes.card.turn_off", "{t} 해제", "Turn off {t}"),
    t("native.modes.card.title_preview", "pcdeck 작업 모드 미리보기", "pcdeck work mode preview"),
    t("native.modes.card.title_notice", "pcdeck 작업 모드 알림", "pcdeck work mode notice"),
    // 미리보기·적용·되돌리기 흐름
    t("native.modes.preview.loading", "미리보기를 만드는 중… (아직 아무것도 실행하지 않습니다)", "Building the preview… (nothing has been run yet)"),
    t("native.modes.apply.failed", "{t}를 적용하지 못했습니다", "Could not apply {t}"),
    t("native.modes.revert.failed", "{t}를 되돌리지 못했습니다", "Could not undo {t}"),
    t("native.modes.keep.line", "그대로 둠 — {s}", "Left as is — {s}"),
    t("native.modes.keep.failed", "그대로 두지 못했습니다", "Could not leave it as is"),
    t("native.modes.relaunch.done", "{who} 를 다시 실행했습니다", "{who} was started again"),
    t("native.modes.relaunch.already", "{who} 는 이미 실행 중입니다", "{who} is already running"),
    t("native.modes.relaunch.already_line", "다시 실행하지 않았습니다", "It was not started again"),
    t("native.modes.relaunch.failed", "{who} 를 다시 실행하지 못했습니다", "Could not start {who} again"),
];
