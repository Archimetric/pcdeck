//! 트레이 아이콘의 메뉴·툴팁·말풍선 문구 (R13 T-B1 — `crates/pcdeck/src/app/tray_menu.rs`·`view.rs`·`safe_mode.rs`·`startup.rs`).
//!
//! 메뉴는 열 때마다 만든다(D-4). 이미 떠 있는 말풍선만 다음부터 새 언어로 바뀐다.

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    // 메뉴
    t("native.tray.safe_cleared", "안전 모드 해제됨 — 다시 시작하면 막대가 나옵니다", "Safe mode cleared — the bar returns after a restart"),
    t(
        "native.tray.safe_active",
        "안전 모드: 최근 3분 안에 3번 비정상 종료되어 막대를 띄우지 않았습니다",
        "Safe mode: pcdeck crashed 3 times in the last 3 minutes, so the bar was not started",
    ),
    t("native.tray.safe_clear", "안전 모드 해제 (다음 시작에 막대 표시)", "Turn off safe mode (the bar returns at the next start)"),
    t("native.tray.open_dashboard", "대시보드 열기", "Open dashboard"),
    t("native.tray.quit", "종료", "Quit"),
    t("native.tray.bar_recreate", "막대 다시 만들기 (만들지 못했습니다)", "Recreate bar (it could not be created)"),
    t("native.tray.bar_retry", "막대 다시 시도 (클릭 검사 실패로 숨김)", "Retry bar (hidden after the click check failed)"),
    t("native.tray.retry_short", "막대 다시 시도", "Retry bar"),
    t("native.tray.bar_show", "막대 보이기{hk}", "Show bar{hk}"),
    t("native.tray.bar_hide", "막대 숨기기{hk}", "Hide bar{hk}"),
    t("native.tray.fullscreen_note", "전체 화면 앱이 끝나면 막대가 다시 보입니다", "The bar returns when the full-screen app ends"),
    t("native.tray.mode_line", "작업 모드: {line}", "Work mode: {line}"),
    t("native.tray.mode_recovery", "작업 모드: 진행 중이던 모드가 있습니다", "Work mode: a mode was still in progress"),
    t("native.tray.mode_revert", "모드 되돌리기", "Undo work mode"),
    t("native.tray.glitch", "끊김 표시{hk}", "Mark lag{hk}"),
    t("native.tray.pres_on", "발표 모드 켜기 (이름 가리기)", "Turn on presentation mode (hide names)"),
    t("native.tray.pres_off", "발표 모드 끄기", "Turn off presentation mode"),
    t("native.tray.pres_off_auto", "발표 모드 끄기 (지정 프로그램 자동)", "Turn off presentation mode (automatic for chosen apps)"),
    t("native.tray.alerts_release", "알림 다시 받기 (미룸·쿨다운 해제)", "Resume alerts (clear snoozes and cooldowns)"),
    // 툴팁 — 128자 안에 들어가게 짧게
    t("native.tray.tip_safe_cleared", "pcdeck · 안전 모드 해제됨 — 다시 시작하면 막대가 나옵니다", "pcdeck · Safe mode cleared — the bar returns after a restart"),
    t("native.tray.tip_safe", "pcdeck · 안전 모드 (막대 없음) — 메뉴에서 해제", "pcdeck · Safe mode (no bar) — turn it off from the menu"),
    t("native.tray.tip_alerts", "알림 {n}", "Alerts {n}"),
    t("native.tray.tip_hidden_check", "막대 숨김(클릭 검사 실패)", "Bar hidden (click check failed)"),
    t("native.tray.tip_no_bar", "막대 없음", "No bar"),
    t("native.tray.tip_hidden", "막대 숨김", "Bar hidden"),
    t("native.tray.tip_fullscreen", "전체 화면 양보 중", "Yielding to full screen"),
    // 말풍선
    t("native.tray.safe_off_balloon", "안전 모드를 해제했습니다. 다음에 시작하면 막대가 다시 나옵니다.", "Safe mode is off. The bar returns the next time pcdeck starts."),
    t("native.tray.safe_title", "pcdeck 안전 모드", "pcdeck safe mode"),
    t(
        "native.tray.safe_body",
        "최근 3분 안에 3번 비정상 종료되어 막대 없이 시작했습니다. 트레이 메뉴 또는 대시보드 설정에서 해제할 수 있습니다(24시간 뒤에는 저절로 풀림).",
        "pcdeck crashed 3 times in the last 3 minutes, so it started without the bar. Turn safe mode off from the tray menu or the dashboard settings (it also clears itself after 24 hours).",
    ),
    t("native.tray.bar_failed", "막대를 만들지 못했습니다. 트레이 메뉴에서 다시 만들 수 있습니다.", "The bar could not be created. Recreate it from the tray menu."),
    t(
        "native.tray.dash_failed",
        "대시보드를 열지 못했습니다 — {why}. WebView2 런타임이 필요합니다.",
        "The dashboard could not be opened — {why}. The WebView2 runtime is required.",
    ),
    t("native.tray.webview.start", "WebView2 를 시작하지 못했습니다", "WebView2 could not be started"),
    t("native.tray.webview.env", "WebView2 환경을 만들지 못했습니다", "the WebView2 environment could not be created"),
    t("native.tray.webview.controller", "WebView2 컨트롤러를 만들지 못했습니다", "the WebView2 controller could not be created"),
    t("native.tray.webview.open", "WebView2 를 열지 못했습니다", "WebView2 could not be opened"),
    // 기본 기기 이름(COMPUTERNAME 이 없을 때)
    t("native.name.my_pc", "내 PC", "My PC"),
];
