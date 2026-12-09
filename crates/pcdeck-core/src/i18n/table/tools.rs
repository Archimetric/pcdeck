//! 도구 탭 문구 (R12 — F-31 시작 프로그램·F-33 기본 앱·F-32 예약 작업). 코어가 응답에 싣는 자리·상태·잠금·보기만 이유·게시자 상태·꼬리표·되돌리기 이유.
//! 영어는 한국어와 같은 뜻이다. 비교 대상 앱의 문구는 보지도 옮기지도 않았다(D-6).

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    // 자리 (F-31.1)
    t("tools.startup.location.hkcu_run", "내 계정", "This account"),
    t("tools.startup.location.user_startup_folder", "내 시작 폴더", "My Startup folder"),
    t("tools.startup.location.hkcu_run_once", "내 계정 · 한 번만", "This account · once"),
    t("tools.startup.location.hkcu_policy_run", "내 계정 · 정책", "This account · policy"),
    t("tools.startup.location.hklm_run", "PC 전체", "All users"),
    t("tools.startup.location.hklm_run32", "PC 전체 · 32비트", "All users · 32-bit"),
    t("tools.startup.location.common_startup_folder", "모든 사용자 시작 폴더", "All users Startup folder"),
    t("tools.startup.location.hklm_run_once", "PC 전체 · 한 번만", "All users · once"),
    t("tools.startup.location.hklm_policy_run", "PC 전체 · 정책", "All users · policy"),
    // 상태
    t("tools.startup.state.on", "켜짐", "On"),
    t("tools.startup.state.off", "꺼짐", "Off"),
    t("tools.startup.state.unknown", "알 수 없음", "Unknown"),
    // 잠금 이유 (F-31.3 · M-5)
    t("tools.startup.lock.protected_claude_code", "Claude Code 라 바꿀 수 없습니다(작업 연결 보호 목록)", "Claude Code — cannot be changed (Always-protected apps)"),
    t("tools.startup.lock.protected_node", "Node 라 바꿀 수 없습니다(작업 연결 보호 목록)", "Node — cannot be changed (Always-protected apps)"),
    t(
        "tools.startup.lock.protected_terminal_shell",
        "터미널·셸로 시작하는 항목이라 바꿀 수 없습니다",
        "Starts through a terminal or shell — cannot be changed",
    ),
    t("tools.startup.lock.protected_video_meeting", "화상회의 프로그램이라 바꿀 수 없습니다(작업 연결 보호 목록)", "Video meeting app — cannot be changed (Always-protected apps)"),
    t("tools.startup.lock.protected_recording", "녹화·방송 프로그램이라 바꿀 수 없습니다(작업 연결 보호 목록)", "Recording or streaming app — cannot be changed (Always-protected apps)"),
    t("tools.startup.lock.protected_self", "pcdeck 자신이라 바꿀 수 없습니다", "This is pcdeck itself — cannot be changed"),
    t("tools.startup.lock.protected_judgement_failed", "보호 대상인지 확인하지 못해 바꿀 수 없습니다", "Could not check whether it is protected — cannot be changed"),
    // 보기만 이유 (F-31.2 · M-4)
    t("tools.startup.view_only.machine_scope", "보기만 — 관리자 권한이 필요합니다", "View only — needs administrator rights"),
    t("tools.startup.view_only.policy", "정책으로 등록됨", "Registered by policy"),
    t("tools.startup.view_only.run_once", "다음 로그인 때 한 번만 실행 — 보기만", "Runs once at next sign-in — view only"),
    t("tools.startup.view_only.format_unknown", "형식을 모름 — 작업 관리자에서 바꾸세요", "Unknown format — change it in Task Manager"),
    // 게시자 (M-9 ②)
    t("tools.startup.publisher.unknown", "알 수 없음", "Unknown"),
    t("tools.startup.publisher.network_or_removable", "알 수 없음(네트워크·이동식 경로)", "Unknown (network or removable path)"),
    // 꼬리표 (H-1)
    t("tools.startup.altered", "표시할 수 없는 글자가 있었습니다", "Some characters could not be shown"),
    // 자리를 읽지 못함
    t("tools.startup.source.read_failed", "이 자리를 읽지 못했습니다", "Could not read this location"),
    t("tools.startup.source.folder_unknown", "시작 폴더를 찾지 못했습니다", "Could not find the Startup folder"),
    t("tools.startup.source.network_or_removable", "네트워크·이동식 폴더라 열지 않았습니다", "Not opened — network or removable folder"),
    // 되돌리기 (M-4)
    t("tools.startup.revert.changed_elsewhere", "다른 프로그램이 이미 바꿨습니다", "Another program has already changed it"),
    t("tools.startup.revert.target_not_found", "되돌릴 항목을 찾지 못했습니다", "Could not find the item to undo"),
    t("tools.startup.revert.read_failed", "지금 값을 읽지 못해 되돌리지 않았습니다", "Could not read the current value, so nothing was undone"),
    // 되돌리기 결과 — 원래 행의 상태 (R12-T1b `tools.startup.revert`)
    t("tools.startup.original_state.reverted", "되돌렸습니다", "Undone"),
    t("tools.startup.original_state.revert_failed", "되돌리지 못했습니다", "Could not undo"),
    // ---- 기본 앱 제거 (R12-T3 — F-33.1~F-33.6, SPEC-R12 D-2·D-3·D-9) ----
    // 등급 (F-33.2·F-33.3 — 재설치 확인 앱 = 주의, 미확인 = 위험 I)
    t("tools.apps.grade.caution", "주의", "Caution"),
    t("tools.apps.grade.risk", "위험 — 되돌릴 수 없음", "High risk — cannot be undone"),
    t("tools.apps.verified.yes", "재설치 확인됨", "Reinstall verified"),
    t("tools.apps.verified.no", "확인 안 됨", "Not verified"),
    // 상태 꼬리표
    t("tools.apps.running", "실행 중", "Running"),
    t("tools.apps.unremovable", "제거할 수 없음(전에 Windows 가 거부함)", "Not removable (Windows refused before)"),
    t("tools.apps.size_unknown", "크기를 읽지 못함", "Size unavailable"),
    t("tools.apps.altered", "표시할 수 없는 글자가 있었습니다", "Some characters could not be shown"),
    // 미리보기 문구 (F-33.5 · AC-83 — 03 의 쌍 그대로, D-2 의 한 줄)
    t("tools.apps.undo_note", "되돌리기 = 스토어에서 다시 받기(앱 안 데이터는 돌아오지 않을 수 있음)", "Undo = reinstall from Store (data inside the app may not come back)"),
    t("tools.apps.close_note", "제거하는 동안 이 앱이 열려 있으면 닫힙니다", "If this app is open while it is being removed, it will be closed"),
    // 위험 경고 창의 항목 문구(AC-74 — 카탈로그 키 `tools.apps.remove` 의 `warn.<키>`, 일반 문구 아님)
    t(
        "warn.tools.apps.remove",
        "재설치를 확인하지 않은 앱입니다 — 스토어에서 다시 받지 못할 수 있고 앱 안 데이터는 돌아오지 않습니다",
        "Reinstalling this app has not been verified — it may not be available from the Store again, and data inside the app will not come back",
    ),
    // 제거한 앱(변경 기록에서 [스토어에서 다시 받기] — F-33.6)
    t("tools.apps.removed.applied", "제거함", "Removed"),
    t("tools.apps.removed.irreversible", "제거함(되돌릴 수 없음)", "Removed (cannot be undone)"),
    t("tools.apps.removed.reverted", "다시 설치됨", "Reinstalled"),
    t("tools.apps.store_button", "스토어에서 다시 받기", "Get it again from the Store"),
    // ---- 예약 작업 (R12-T2 — F-32.1~F-32.5, SPEC-R12 D-4·D-5·M-1·M-2·M-3·L-2·L-6·L-8) ----
    // 상태 (TASK_STATE — #2f)
    t("tools.tasks.state.unknown", "알 수 없음", "Unknown"),
    t("tools.tasks.state.disabled", "꺼짐", "Disabled"),
    t("tools.tasks.state.queued", "대기 중", "Queued"),
    t("tools.tasks.state.ready", "준비", "Ready"),
    t("tools.tasks.state.running", "실행 중", "Running"),
    // 꼬리표 (H-1 ②⑤ · L-6)
    t("tools.tasks.author_resource", "(리소스 문자열)", "(resource string)"),
    t("tools.tasks.hidden", "숨김", "Hidden"),
    t("tools.tasks.other_account", "다른 계정이 만든 작업", "Created by another account"),
    t("tools.tasks.altered", "표시할 수 없는 글자가 있었습니다", "Some characters could not be shown"),
    // 보기만 이유 (D-4 = M-2)
    t("tools.tasks.view_only.unreadable", "보기만 — 이 작업의 정의를 읽지 못했습니다", "View only — could not read this task's definition"),
    t("tools.tasks.view_only.not_mine", "보기만 — 내 계정이 만든 작업이 아닙니다", "View only — not created by this account"),
    t("tools.tasks.view_only.highest_run_level", "보기만 — 가장 높은 권한으로 실행되는 작업입니다", "View only — runs with the highest privileges"),
    t("tools.tasks.view_only.microsoft_folder", "보기만 — Windows 기본 작업입니다", "View only — a built-in Windows task"),
    // [삭제] 가 없는 작업 (M-3 문안)
    t("tools.tasks.delete_blocked", "이 작업은 지우면 다시 등록할 수 없습니다 — 끄기를 쓰세요", "If you delete this task, it cannot be registered again — turn it off instead"),
    // 목록 안내 (F-32.1 · L-8 문안)
    t("tools.tasks.unseen_note", "사용자 권한으로 보이지 않는 작업이 있을 수 있습니다", "Some tasks may not be visible with user permissions"),
    t("tools.tasks.vault_note", "보관 파일 {n}개 · 작업 정의 원문이 들어 있습니다", "{n} saved files · they contain the original task definitions"),
    // 동작·되돌리기 결과 이유 (D-5 · L-2 · M-1)
    t("tools.tasks.reason.task_disabled", "꺼진 작업은 먼저 켜세요", "Turn the task on first"),
    t("tools.tasks.reason.stop_not_permitted", "이 작업 인스턴스를 멈출 권한이 없습니다", "You do not have permission to stop this task's instances"),
    t("tools.tasks.reason.access_denied", "Windows 가 이 변경을 막았습니다(관리자 권한이 필요합니다)", "Windows blocked this change (administrator rights are needed)"),
    t("tools.tasks.reason.vault_mismatch", "보관 파일이 기록과 달라 되돌리지 않았습니다", "The saved file does not match the record, so nothing was undone"),
    t("tools.tasks.reason.vault_principal", "보관된 정의가 내 계정이 다시 등록할 수 있는 작업이 아니라 되돌리지 않았습니다", "The saved definition is not a task this account can register again, so nothing was undone"),
    t("tools.tasks.reason.readback_mismatch", "다시 등록했지만 다시 읽은 정의가 원래와 다릅니다 — 작업 스케줄러에서 확인하세요", "Registered again, but the definition read back differs from the original — check it in Task Scheduler"),
    t("tools.tasks.reason.target_exists", "같은 이름의 작업이 이미 있어 되돌리지 않았습니다", "A task with the same name already exists, so nothing was undone"),
    t("tools.tasks.reason.changed_elsewhere", "다른 프로그램이 이미 바꿨습니다", "Another program has already changed it"),
    t("tools.tasks.reason.target_not_found", "되돌릴 작업을 찾지 못했습니다", "Could not find the task to undo"),
    t("tools.tasks.reason.read_failed", "작업 목록을 읽지 못해 되돌리지 않았습니다", "Could not read the task list, so nothing was undone"),
    t("tools.tasks.reason.register_failed", "Windows 가 다시 등록을 거부했습니다", "Windows refused to register the task again"),
    // 되돌리기 결과 — 원래 행의 상태
    t("tools.tasks.original_state.reverted", "되돌렸습니다", "Undone"),
    t("tools.tasks.original_state.revert_failed", "되돌리지 못했습니다", "Could not undo"),
    // 되돌리기 미리보기 (M-1 — 무엇을 다시 등록하는지 보이고 누르게 한다)
    t(
        "tools.tasks.revert_confirm",
        "이 작업을 아래 실행 파일·인자 그대로 다시 등록합니다. 내가 알고 있는 작업일 때만 [되돌리기] 를 누르세요",
        "This task will be registered again with exactly the programs and arguments below. Press Undo only if you recognize it",
    ),
];
