//! 알림 말풍선(알림 규칙·타이머·저장공간·내 기기)의 문구 (R13 T-B1 — `crates/pcdeck/src/notify/`). D-3 의 알림 DB 키 저장은 T-B4.
//!
//! 알림 규칙 4개의 한국어는 코어 `alerts` 규칙 표(`title_ko`·`message_ko`)와 글자 단위로 같다(앱 시험이 대조). 코어는 한국어만 만들어
//! 앱이 같은 규칙 키로 지금 언어의 글자를 다시 찾는다.

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t("native.notify.title", "pcdeck 알림", "pcdeck notice"),
    t("native.notify.accessible", "pcdeck 알림 — {title} | {body} | {buttons}", "pcdeck notice — {title} | {body} | {buttons}"),
    t("native.notify.later", "1시간 뒤에", "In 1 hour"),
    t("native.notify.open_optimize", "일괄 최적화 열기", "Free memory…"),
    t("native.notify.open_storage", "저장공간 열기", "Open Storage"),
    t("native.notify.reminder", "{t} (다시 알림)", "{t} (reminder)"),
    // 알림 규칙
    t("native.notify.rule.pressure_commit.title", "메모리 위험", "Memory critical"),
    t(
        "native.notify.rule.pressure_commit.message",
        "메모리 사용(커밋 차지)이 85% 이상으로 1분 넘게 이어지고 있습니다.",
        "Memory use (commit charge) has stayed at 85% or more for over a minute.",
    ),
    t("native.notify.rule.disk_low.title", "저장 공간 부족", "Low disk space"),
    t(
        "native.notify.rule.disk_low.message",
        "시스템 드라이브 여유 공간이 15% 또는 20 GB 미만입니다.",
        "Free space on the system drive is below 15% or 20 GB.",
    ),
    t("native.notify.rule.ledger_mismatch.title", "원장 불일치", "Ledger mismatch"),
    t(
        "native.notify.rule.ledger_mismatch.message",
        "격리 보관함의 기록과 실제 파일이 맞지 않는 항목이 있습니다. 자동으로 고치거나 지우지 않았습니다 — 저장공간 탭에서 확인하세요.",
        "Some quarantine records do not match the actual files. Nothing was fixed or deleted automatically — check the Storage tab.",
    ),
    t("native.notify.rule.volume_detached.title", "보관함 드라이브 분리됨", "Quarantine drive disconnected"),
    t(
        "native.notify.rule.volume_detached.message",
        "보관함 드라이브가 분리되어 있습니다 — 연결하면 복원할 수 있습니다.",
        "The quarantine drive is disconnected — reconnect it to restore files.",
    ),
    // 설정 되돌려짐(R13 T-C, F-37.2 — 03 문장 "설정 N개가 원래대로 돌아갔습니다 [다시 적용] [무시]")
    t("native.notify.rule.settings_reverted.title", "설정이 원래대로 돌아감", "Settings changed back"),
    t(
        "native.notify.rule.settings_reverted.message",
        "설정 {n}개가 원래대로 돌아갔습니다",
        "{n} of your settings changed back",
    ),
    // [다시 적용] 은 확인 창으로 이어진다 — 줄임표로 알린다(T-F 6)
    t("native.notify.reapply", "다시 적용…", "Re-apply…"),
    t("native.notify.ignore", "무시", "Ignore"),
    // 내 기기 알림
    t("native.notify.peer.hq_label", "이 PC 도 맞추기", "Match this PC too"),
    t("native.notify.peer.fallback_name", "연결된 기기", "Connected device"),
    t("native.notify.peer.fallback_target", "다른 기기", "Another device"),
    t("native.notify.peer.other_pc", "다른 PC({a})", "Other PC ({a})"),
    t("native.notify.peer.other_pc_none", "다른 PC", "Other PC"),
    t("native.notify.peer.more", " 외 {n}건", " +{n} more"),
    t("native.notify.peer.locked", " · 잠겼습니다 — [새 코드 만들기] 로 풀 수 있습니다", " · Locked — use [Create new code] to unlock"),
    t("native.notify.peer.incoming.title", "연결 요청이 왔습니다", "Connection request"),
    t("native.notify.peer.incoming.body", "{src} 이(가) 연결하려 합니다", "{src} is trying to connect"),
    t("native.notify.peer.wrong_code.title", "누군가 잘못된 코드를 입력했습니다", "Someone entered a wrong code"),
    t("native.notify.peer.wrong_code.body", "{src} · 틀린 횟수 {n}회{lock}", "{src} · {n} wrong attempts{lock}"),
    t("native.notify.peer.code_ok.title", "코드는 맞았지만 승인되지 않았습니다", "The code was right but not approved"),
    t(
        "native.notify.peer.code_ok.body",
        "{src} · 연결이 승인되지 않았습니다 — 상대 화면을 확인하세요{lock}",
        "{src} · The connection was not approved — check the other screen{lock}",
    ),
    t("native.notify.peer.wake.title", "깨우기 대행 요청", "Wake request"),
    t("native.notify.peer.wake.body", "{who} 의 요청으로 {target} 을(를) 깨웠습니다", "{target} was woken at the request of {who}"),
    t("native.notify.peer.cleanup.title", "저장공간 요약 요청", "Storage summary request"),
    t("native.notify.peer.cleanup.body", "{who} 이(가) 저장공간 요약을 요청했습니다", "{who} asked for a storage summary"),
    t("native.notify.peer.other.title", "다른 기기의 요청", "Request from another device"),
    t("native.notify.peer.other.body", "{who} 이(가) 요청을 보냈습니다", "{who} sent a request"),
    t("native.notify.peer.revoked.title", "연결이 끊겼습니다", "Connection ended"),
    t(
        "native.notify.peer.revoked.body",
        "{who} 이(가) 연결을 끊었습니다 — 다시 연결하려면 새로 페어링하세요",
        "{who} ended the connection — pair again to reconnect",
    ),
    t("native.notify.peer.hq.title", "메인 변경", "Main device changed"),
    t("native.notify.peer.hq.body_named", "{who} 이(가) 메인을 {hq} (으)로 바꿨습니다", "{who} changed the main device to {hq}"),
    t("native.notify.peer.hq.body", "{who} 이(가) 메인을 바꿨습니다", "{who} changed the main device"),
];
