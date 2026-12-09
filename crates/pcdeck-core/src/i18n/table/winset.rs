//! Windows 설정 엔진의 공통 문구 (R9 — F-24·F-00.17). 엔진이 돌려주는 상태·결과 이름, 등급·몫 배지, 반영 시점, 실행하지 않은 이유,
//! 위험 경고 창의 고정 줄, 방향 이름. **항목별 문구**(이름·설명·잃는 것·되돌리는 법·권장 이유·`warn.<키>`)는 `winset_items.rs`(R9-T5).
//!
//! 영어는 한국어와 같은 뜻이다 — 특히 경고 창 줄(F-36.5, AC-106)은 "may" 로 확정된 결과를 흐리지 않는다.
//! 비교 대상 앱의 문구는 보지도 옮기지도 않았다(D-6).

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    // 항목 상태 (F-24.3)
    t("winset.status.applied", "적용됨", "Applied"),
    t("winset.status.not_applied", "안 됨", "Not applied"),
    t("winset.status.partial", "일부", "Partly applied"),
    t("winset.status.unsupported_here", "이 PC 에서 적용 안 됨", "Does not apply on this PC"),
    t("winset.status.unreadable", "읽지 못함", "Could not read"),
    // 행 결과 (F-24.9 — 성공으로 세는 것은 '적용됨' 뿐)
    t("winset.result.ok", "적용됨", "Applied"),
    t("winset.result.not_applied", "적용 안 됨", "Not applied"),
    t("winset.result.unsupported_here", "이 PC 에서 적용 안 됨", "Does not apply on this PC"),
    t("winset.result.failed", "실패", "Failed"),
    t("winset.result.declined", "거절됨", "Declined"),
    t("winset.result.skipped", "건너뜀", "Skipped"),
    t("winset.result.protected", "보호 대상", "Protected"),
    t("winset.result.pending", "진행 중", "In progress"),
    // 변경 기록 상태 (03 §4.4 v1.2)
    t("winset.state.applied", "적용됨", "Applied"),
    t("winset.state.not_applied", "적용 안 됨", "Not applied"),
    t("winset.state.reverted", "되돌림", "Reverted"),
    t("winset.state.reverted_by_windows", "Windows 에서 원래대로 돌아감", "Changed back by Windows"),
    t("winset.state.revert_failed", "되돌리기 실패", "Revert failed"),
    t("winset.state.irreversible", "되돌릴 수 없음", "Cannot be undone"),
    t("winset.state.pending", "진행 중", "In progress"),
    // 등급·위험 사유·몫 배지 (F-24.5)
    t("winset.grade.safe", "안전", "Safe"),
    t("winset.grade.caution", "주의", "Caution"),
    t("winset.grade.risk", "위험", "High risk"),
    t("winset.risk.s", "보안", "Security"),
    t("winset.risk.i", "되돌릴 수 없음", "Cannot be undone"),
    t("winset.risk.b", "부팅·안정성", "Boot and stability"),
    t("winset.scope.user", "현재 사용자", "Current user"),
    t("winset.scope.machine", "PC 전체", "Whole PC"),
    // 반영 시점 (F-24.15 — pcdeck 은 탐색기 재시작·로그오프·재부팅을 하지 않고 안내만 한다)
    t("winset.effect.immediate", "바로 반영됩니다", "Takes effect immediately"),
    t("winset.effect.explorer_restart", "탐색기를 다시 시작하면 반영됩니다", "Takes effect after File Explorer restarts"),
    t("winset.effect.relogin", "다시 로그인하면 반영됩니다", "Takes effect after you sign in again"),
    t("winset.effect.reboot", "PC 를 다시 시작하면 반영됩니다", "Takes effect after you restart the PC"),
    // 실행하지 않은 이유 (미리보기·결과)
    t("winset.blocked.machine_scope", "PC 전체 몫은 관리자 권한이 필요해 이 버전에서는 적용하지 않습니다", "The whole-PC part needs administrator permission and is not applied in this version"),
    t("winset.blocked.condition_os", "이 Windows 버전에서는 쓸 수 없습니다", "Not available on this version of Windows"),
    t("winset.blocked.condition_build", "이 Windows 빌드에서는 쓸 수 없습니다", "Not available on this build of Windows"),
    t("winset.blocked.condition_edition", "이 Windows 판에서는 쓸 수 없습니다", "Not available on this edition of Windows"),
    t("winset.blocked.condition_gpu_vendor", "이 PC 의 그래픽 카드에서는 쓸 수 없습니다", "Not available with this PC's graphics card"),
    t("winset.blocked.condition_laptop", "이 PC 의 종류(노트북·데스크톱)에서는 쓸 수 없습니다", "Not available on this type of PC (laptop or desktop)"),
    t("winset.blocked.condition_memory", "이 PC 의 메모리 크기에서는 쓸 수 없습니다", "Not available with this PC's amount of memory"),
    t("winset.blocked.condition_arch", "이 PC 의 프로세서 종류에서는 쓸 수 없습니다", "Not available with this PC's processor type"),
    t("winset.blocked.ignored_here", "이 PC 에서는 Windows 가 이 설정을 무시합니다", "Windows ignores this setting on this PC"),
    t("winset.blocked.before_unrecordable", "지금 값을 안전하게 기록할 수 없어 바꾸지 않았습니다", "The current value cannot be recorded safely, so it was not changed"),
    t("winset.blocked.read_failed", "지금 값을 읽지 못해 바꾸지 않았습니다", "The current value could not be read, so it was not changed"),
    t("winset.blocked.excluded_risk", "경고 창에서 뺀 항목이라 건너뛰었습니다", "Skipped because it was removed in the warning dialog"),
    // 미리보기 한 줄
    t("winset.preview.not_revertible", "되돌릴 수 없는 항목입니다", "This item cannot be undone"),
    t("winset.policy_notice", "Windows 설정 화면에 '일부 설정은 조직에서 관리합니다' 가 뜹니다", "Windows Settings will show 'Some settings are managed by your organization'"),
    t("winset.policy_notice_apps", "{apps} 에도 같은 표시가 뜹니다", "{apps} will show the same notice"),
    // 위험 경고 창의 고정 줄 (F-24.6·F-24.7)
    t("winset.warn.title", "위험 항목을 실행할까요?", "Run high-risk items?"),
    t("winset.warn.irreversible_first_line", "되돌릴 수 없습니다", "This cannot be undone"),
    t("winset.warn.button_cancel", "취소", "Cancel"),
    t("winset.warn.button_run", "실행", "Run"),
    t("winset.warn.cancel_ask", "묶음 전체를 취소할까요, 위험 항목만 빼고 진행할까요?", "Cancel the whole batch, or continue without the high-risk items?"),
    t("winset.warn.cancel_all", "전체 취소", "Cancel everything"),
    t("winset.warn.skip_risk", "위험 항목만 빼고 진행", "Continue without the high-risk items"),
    // 방향 이름 (카탈로그 `directions[].name` — R9-T5 항목이 쓰는 것)
    t("winset.direction.on", "켬", "On"),
    t("winset.direction.off", "끔", "Off"),
    t("winset.direction.set", "값 지정", "Set value"),
    t("winset.direction.dark", "어둡게", "Dark"),
    t("winset.direction.light", "밝게", "Light"),
    t("winset.direction.dark_apps_only", "앱만 어둡게", "Dark for apps only"),
    t("winset.direction.dark_windows_only", "Windows 만 어둡게", "Dark for Windows only"),
    t("winset.direction.auto", "자동", "Automatic"),
    t("winset.direction.never", "안 물음", "Never"),
    t("winset.direction.always", "항상", "Always"),
    // R13 T-C 대시보드 "원래대로 돌아간 설정" 줄(F-37.2). `dash_winset` 은 T-A1a 가 옮긴 114키로 고정이라 새 키는 여기에 둔다
    t("winset.ui.drift_label", "원래대로 돌아간 설정", "Settings that changed back"),
    t("winset.ui.drift_title", "원래대로 돌아간 설정 {n}개", "{n} of your settings changed back"),
    t(
        "winset.ui.drift_hint",
        "pcdeck 으로 바꾼 값이 원래대로 돌아갔습니다. 자동으로 다시 적용하지 않습니다.",
        "Settings you changed with pcdeck changed back. They are not re-applied automatically.",
    ),
    t("winset.ui.drift_found", "{at} 발견", "Found {at}"),
    t("winset.ui.drift_unknown_item", "(알 수 없는 항목)", "(Unknown item)"),
    // [다시 적용] 은 경고·확인 창으로 이어진다 — 줄임표로 알린다(T-F 6)
    t("winset.ui.btn_reapply", "다시 적용…", "Re-apply…"),
    t("winset.ui.btn_ignore", "무시", "Ignore"),
    t("winset.ui.btn_reapply_all", "모두 다시 적용…", "Re-apply all…"),
    t("winset.ui.btn_ignore_all", "모두 무시", "Ignore all"),
    t("winset.ui.reapplying", "다시 적용하는 중…", "Re-applying…"),
    t("winset.ui.drift_ignored", "무시했습니다 — 이 설정은 다시 알리지 않습니다.", "Ignored — you won't be notified about these again."),
    // 결과 한 줄 (F-24.9)
    t("winset.result_line", "{ok}개 적용됨 · {not_applied}개 적용 안 됨 · {failed}개 실패 · {skipped}개 건너뜀", "{ok} applied · {not_applied} not applied · {failed} failed · {skipped} skipped"),
];
