//! 대시보드 "설정" 탭의 문구 (R13 T-B2 — `ui/dashboard/settings.js`·`calendar.js` 와 `index.html` 설정 칸의 고정 글자).
//!
//! 키 접두어: `dash.settings.*`(텔레메트리·화면 공유·막대 모양·모니터·안전 모드) · `dash.calendar.*`(일정 칸). 업데이트 카드의 고정 글자(`dash.update.*`)와 화면 테마 칸
//! (`dash.theme.*`)은 `dash_shell.rs`, 화면 언어·변경 기록 칸은 `dash_winset.rs`. 한국어 텔레메트리 문장은 03 F-00.6 과 글자까지 같다(앱 시험이 대조).

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t("dash.settings.telemetry", "텔레메트리: 꺼짐 — pcdeck 은 사용 정보를 보내지 않습니다", "Telemetry: off — pcdeck does not send usage information"),
    // 화면 공유·녹화에서 가리기
    t("dash.settings.screen_title", "화면 공유·녹화에서 가리기", "Hide from screen sharing and recording"),
    t("dash.settings.capture_label", "막대·패널·알림을 화면 캡처에서 제외", "Exclude the bar, panels, and notices from screen capture"),
    t(
        "dash.settings.capture_hint",
        "켜면 화면 공유와 녹화에 막대가 보이지 않습니다. 내가 직접 찍는 스크린샷에도 막대가 찍히지 않습니다.",
        "When on, the bar does not show up in screen sharing or recordings. It is also left out of screenshots you take yourself.",
    ),
    t(
        "dash.settings.capture_warning",
        "이 PC 에서는 화면 공유에 막대가 보일 수 있습니다. 캡처 제외 속성이 실제로 걸리지 않았습니다.",
        "On this PC the bar may be visible in screen sharing. The capture exclusion was not actually applied.",
    ),
    t("dash.settings.presentation_label", "발표 모드", "Presentation mode"),
    t("dash.settings.presentation_off", "끔", "Off"),
    t("dash.settings.presentation_on", "켬 (프로그램 이름을 ●●● 로 가림)", "On (app names hidden as ●●●)"),
    t("dash.settings.presentation_auto", "지정한 프로그램이 실행 중일 때 자동으로 켬", "Turn on automatically while a chosen app is running"),
    t(
        "dash.settings.presentation_hint",
        "발표 모드에서는 막대·패널·대시보드의 프로그램 이름을 ●●● 로 가리고, 알림은 말풍선 대신 막대 색으로만 알립니다.",
        "In presentation mode, app names on the bar, panels, and dashboard are hidden as ●●●, and alerts show only as a color on the bar instead of a pop-up.",
    ),
    t(
        "dash.settings.presentation_hint_auto",
        "자동 켜짐은 오탐이 있을 수 있습니다. 지정한 프로그램(예: Zoom)이 실행 중이라는 것이 화면을 공유하고 있다는 뜻은 아니므로, 공유하지 않을 때도 켜질 수 있습니다.",
        "Automatic turn-on can give false alarms. A chosen app (for example Zoom) running does not mean you are sharing your screen, so it can turn on when you are not sharing.",
    ),
    t(
        "dash.settings.presentation_apps",
        "지정한 프로그램: {apps} (목록 편집은 아직 지원하지 않습니다)",
        "Chosen apps: {apps} (Editing the list is not supported yet)",
    ),
    t("dash.settings.apps_none", "(없음)", "(none)"),
    t("dash.settings.apps_unreadable", "(읽지 못함)", "(could not read)"),
    // 막대 모양·모니터
    t("dash.settings.bar_title", "막대 모양", "Bar shape"),
    t("dash.settings.shape_pill", "알약", "Pill"),
    t("dash.settings.shape_strip", "띠(화면 위 한 줄)", "Strip (one line across the top of the screen)"),
    t(
        "dash.settings.shape_hint",
        "띠를 고르면 최대화한 창이 막대 아래에서 시작합니다. 화면 위쪽 한 줄(배율 100%에서 28픽셀)을 차지합니다.",
        "With the strip, maximized windows start below the bar. It takes one line at the top of the screen (28 pixels at 100% scaling).",
    ),
    t("dash.settings.monitor_label", "막대를 표시할 모니터", "Monitor for the bar"),
    t("dash.settings.monitor_primary", "주 모니터", "Primary monitor"),
    t("dash.settings.monitor_hide_virtual", "가상 디스플레이 숨기기", "Hide virtual displays"),
    t(
        "dash.settings.monitor_virtual_hint",
        "원격 데스크톱·화면 공유·가상 모니터 프로그램이 만든 디스플레이를 목록에서 숨깁니다.",
        "Hides displays created by remote desktop, screen sharing, or virtual monitor programs from the list.",
    ),
    t("dash.settings.monitor_display", "디스플레이 {n}", "Display {n}"),
    t("dash.settings.monitor_virtual", "가상", "Virtual"),
    t("dash.settings.monitor_disconnected", "연결 안 됨", "Not connected"),
    t(
        "dash.settings.note_list_failed",
        "모니터 목록을 읽지 못했습니다 — 주 모니터만 고를 수 있습니다.",
        "The monitor list could not be read — only the primary monitor can be chosen.",
    ),
    t(
        "dash.settings.note_fell_back",
        "고른 모니터가 지금 연결되어 있지 않아 주 모니터에 표시합니다. 다시 연결되면 그 모니터로 돌아갑니다.",
        "The chosen monitor is not connected now, so the bar is shown on the primary monitor. It returns to that monitor when it is connected again.",
    ),
    // 알약 크기·가로 위치 (R-047 — 설정 키 bar_width_dip·bar_height_dip·bar_center_permille). 폭·높이는 배율 100% 픽셀(DIP)
    t("dash.settings.size_label", "막대 크기·위치", "Bar size and position"),
    t(
        "dash.settings.size_now",
        "지금: 폭 {w} · 높이 {h} (배율 100% 기준 픽셀) · 가로 위치 {pos}%",
        "Now: width {w} · height {h} (pixels at 100% scaling) · horizontal position {pos}%",
    ),
    t("dash.settings.size_is_default", "기본값", "default"),
    t("dash.settings.size_default_value", "폭 360 · 높이 28 · 가운데", "width 360 · height 28 · centered"),
    t(
        "dash.settings.size_hint",
        "막대의 왼쪽·오른쪽 끝을 끌면 폭, 아래 끝을 끌면 높이가 바뀌고, 가운데를 끌면 화면 위쪽을 따라 옆으로 옮겨집니다. 띠에서는 높이만 바뀝니다. 내용이 잘리지 않을 만큼보다 좁아지지는 않습니다.",
        "Drag the left or right end of the bar to change its width, the bottom edge to change its height, or the middle to move it along the top of the screen. With the strip, only the height changes. The bar never gets narrower than its contents need.",
    ),
    t("dash.settings.size_reset", "기본 크기·위치로", "Reset size and position"),
    t("dash.settings.disk_chip_label", "막대에 디스크 여유 칩 표시 (예: C: 170GB)", "Show the free-disk chip on the bar (for example C: 170GB)"),
    t("dash.settings.disk_chip_hint", "꺼 두어도 디스크가 부족할 때는 칩이 임시로 나타납니다.", "Even when off, the chip appears temporarily when disk space runs low."),
    // Windows 설정 점검 (R13 T-P — 설정 키 settings_drift_watch, F-37.2) · 문서 (R13 T-P — R-028 Q6, 키 `docs.get`)
    t("dash.settings.drift_title", "Windows 설정 점검", "Windows settings check"),
    t("dash.settings.drift_label", "원래대로 돌아간 설정 알림", "Notify me when settings change back"),
    t(
        "dash.settings.drift_hint",
        "Windows 업데이트 등으로 pcdeck 이 바꾼 내 계정 설정이 원래대로 돌아가면 막대에 알립니다. 자동으로 다시 적용하지 않습니다.",
        "If a setting of your account that pcdeck changed changes back (for example after a Windows update), the bar tells you. pcdeck never applies it again by itself.",
    ),
    t("dash.settings.docs_title", "문서", "Documents"),
    t(
        "dash.settings.docs_hint",
        "앱에 들어 있는 글을 읽기만 합니다. 인터넷에 연결하지 않습니다.",
        "These texts are built into the app and are only read here. No internet connection is used.",
    ),
    t("dash.settings.docs_disclaimer", "면책", "Disclaimer"),
    t("dash.settings.docs_privacy", "개인정보", "Privacy"),
    t("dash.settings.docs_terms", "이용 조건", "Terms of use"),
    t("dash.settings.docs_notices", "오픈소스 고지", "Open-source notices"),
    t("dash.settings.docs_license", "라이선스 (GPL-3.0)", "License (GPL-3.0)"),
    t("dash.settings.docs_failed", "문서를 불러오지 못했습니다 — {why}", "Could not load the document — {why}"),
    t("dash.settings.docs_body_label", "문서 본문", "Document text"),
    // 저장 결과 줄 (F-00.12 — 적용 확인)
    t("dash.settings.diag_open", "진단 열기", "Open diagnostics"),
    t("dash.settings.not_applied", "적용되지 않았습니다", "Not applied"),
    t("dash.settings.applied", "적용됨 ({time})", "Applied ({time})"),
    t("dash.settings.pending_ack", "저장됨, 적용 대기", "Saved, waiting to apply"),
    t("dash.settings.default_value", "기본값: {value}", "Default: {value}"),
    t("dash.settings.presentation_on_short", "켬", "On"),
    t("dash.settings.presentation_auto_short", "지정한 프로그램이 실행 중일 때 자동", "Automatic while a chosen app is running"),
    t("dash.settings.shape_strip_short", "띠", "Strip"),
    t("dash.settings.value_on", "켬", "on"),
    t("dash.settings.value_off", "끔", "off"),
    t("dash.settings.save_failed", "저장하지 못했습니다 — {why}", "Could not save — {why}"),
    // 클라우드 칸 제목 · 안전 모드
    t("dash.settings.cloud_title", "클라우드", "Cloud"),
    t("dash.settings.safe_title", "안전 모드", "Safe mode"),
    t(
        "dash.settings.safe_hint",
        "최근 3분 안에 3번 비정상 종료되면 다음 시작은 막대 없이 트레이와 이 대시보드만 켭니다. 24시간이 지나면 저절로 풀립니다.",
        "If pcdeck closes unexpectedly 3 times within 3 minutes, the next start brings up only the tray and this dashboard, without the bar. It turns off by itself after 24 hours.",
    ),
    t("dash.settings.safe_clear", "안전 모드 해제", "Turn off safe mode"),
    t("dash.settings.safe_on", "켜짐", "On"),
    t("dash.settings.safe_since", "{time} 부터", "since {time}"),
    t("dash.settings.safe_expires", "{time} 이후 시작은 저절로 풀립니다.", "turns off by itself at the first start after {time}."),
    t(
        "dash.settings.safe_this_run",
        "이번 실행은 안전 모드로 시작했습니다. 해제되어 있어 다음에 시작하면 막대가 나옵니다.",
        "This run started in safe mode. It is turned off now, so the bar appears the next time pcdeck starts.",
    ),
    t("dash.settings.safe_off", "꺼짐", "Off"),
    t("dash.settings.read_failed", "설정을 읽지 못했습니다 — {why}", "Could not read the settings — {why}"),
    t("dash.settings.safe_cleared", "해제했습니다. 다음에 pcdeck 을 시작하면 막대가 다시 나옵니다.", "Turned off. The bar returns the next time pcdeck starts."),
    t("dash.settings.safe_already_off", "이미 안전 모드가 아닙니다.", "Safe mode is already off."),
    t("dash.settings.safe_clear_failed", "해제하지 못했습니다 — {why}", "Could not turn off safe mode — {why}"),
    // 일정 (R7 S4 — 구글 캘린더 비공개 주소, 읽기 전용)
    t("dash.calendar.title", "일정", "Calendar"),
    t(
        "dash.calendar.hint_address",
        "구글 캘린더 → 설정 → 내 캘린더 설정 → 캘린더 통합 → 'iCal 형식의 비공개 주소' 를 복사해 붙여 넣으세요. 이 주소를 아는 사람은 일정을 읽을 수 있으니 다른 사람에게 보여 주지 마세요.",
        "In Google Calendar, go to Settings → Settings for my calendars → Integrate calendar, then copy the 'Secret address in iCal format' and paste it here. Anyone who knows this address can read your events, so do not show it to anyone.",
    ),
    t("dash.calendar.enable_label", "구글 캘린더에서 오늘 일정 읽기", "Read today's events from Google Calendar"),
    t("dash.calendar.enable_hint", "켜면 이 PC 가 15분마다 구글 캘린더에 연결합니다.", "When on, this PC connects to Google Calendar every 15 minutes."),
    t("dash.calendar.proxy_hint", "프록시가 필요한 망에서는 읽지 못합니다.", "It cannot read on networks that require a proxy."),
    t("dash.calendar.address_label", "구글 캘린더 비공개 주소(iCal)", "Google Calendar secret address (iCal)"),
    t("dash.calendar.clear", "지우기", "Clear"),
    t("dash.calendar.refresh", "지금 새로 고침", "Refresh now"),
    t("dash.calendar.status", "상태: {status}", "Status: {status}"),
    t("dash.calendar.saved", "저장된 주소: 저장됨", "Saved address: saved"),
    t("dash.calendar.not_saved", "저장된 주소: 없음", "Saved address: none"),
    t("dash.calendar.unavailable", "일정 상태를 읽지 못했습니다", "Could not read the calendar status"),
    t("dash.calendar.cleared", "주소를 지웠습니다", "The address was cleared"),
];
