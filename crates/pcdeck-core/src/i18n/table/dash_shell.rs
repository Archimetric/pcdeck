//! 대시보드 틀의 문구 (R13 T-B2 — `ui/dashboard/index.html` 머리·탭·여러 화면이 함께 쓰는 단어·업데이트 카드 고정 글자·화면 테마 칸).
//!
//! 키 접두어: `dash.shell.*`(탭·창 제목) · `dash.common.*`(여러 화면이 함께 쓰는 짧은 글자) · `dash.format.*`(시간 표기) · `dash.update.*`
//! (설정 탭 "업데이트" 카드의 **고정** 글자 — 바뀌는 글자(상태·버전)는 `update-text.js`, T-B3) · `dash.theme.*`(설정 탭 "화면 테마" 칸).
//! 한국어는 03 의 원문(텔레메트리 문장·업데이트 카드 문구 `ipc::update::text`)과 글자까지 같다 — 앱 시험(`dashboard/assets.rs`)이 대조한다.

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    // 창·탭
    t("dash.shell.title", "pcdeck 대시보드", "pcdeck dashboard"),
    t("dash.shell.tabs_label", "대시보드 탭", "Dashboard tabs"),
    t("dash.shell.tab.home", "홈", "Home"),
    t("dash.shell.tab.modes", "작업 모드", "Work modes"),
    t("dash.shell.tab.optimize", "일괄 최적화", "Free memory"),
    t("dash.shell.tab.winset", "Windows 설정", "Windows settings"),
    t("dash.shell.tab.tools", "도구", "Tools"),
    t("dash.shell.tab.storage", "저장공간", "Storage"),
    t("dash.shell.tab.devices", "내 기기", "My devices"),
    t("dash.shell.tab.settings", "설정", "Settings"),
    t("dash.shell.tab.diagnostics", "진단", "Diagnostics"),
    // 여러 화면이 함께 쓰는 짧은 글자
    t("dash.common.close", "닫기", "Close"),
    t("dash.common.save", "저장", "Save"),
    t("dash.common.cancel", "취소", "Cancel"),
    t("dash.common.more", "더 보기", "Show more"),
    t("dash.common.loading", "불러오는 중…", "Loading…"),
    t("dash.common.saving", "저장 중…", "Saving…"),
    // 시간 표기 — "N초 전"·"N분 전" (홈·진단)
    t("dash.format.sec_ago", "{n}초 전", "{n} s ago"),
    t("dash.format.just_now", "0초 전", "just now"),
    t("dash.format.min_ago", "{n}분 전", "{n} min ago"),
    // 설정 탭 — 업데이트 카드의 고정 글자 (03 [R6 S6] — 코어 `ipc::update::text` 와 글자까지 같다)
    t("dash.update.title", "업데이트", "Updates"),
    t("dash.update.switch_label", "업데이트 확인", "Check for updates"),
    t(
        "dash.update.switch_hint",
        "켜면 하루 한 번 GitHub 에 연결해 새 버전이 있는지 봅니다. GitHub 는 이 PC 의 IP 주소를, 배포자는 목록을 내려받은 전체 횟수를 볼 수 있습니다. pcdeck 의 정보는 보내지 않습니다.",
        "When on, pcdeck connects to GitHub once a day to see if there is a new version. GitHub can see this PC's IP address, and the publisher can see the total number of times the list was downloaded. No information from pcdeck is sent.",
    ),
    t("dash.update.btn_check", "지금 확인", "Check now"),
    t("dash.update.btn_install", "지금 설치", "Install now"),
    t("dash.update.btn_later", "나중에", "Later"),
    t("dash.update.btn_restart", "다시 시작", "Restart"),
    t("dash.update.banner", "다시 시작해야 새 버전이 적용됩니다", "Restart to apply the new version"),
    // 설정 탭 — 업데이트 카드의 상태 글(update-text.js 가 지금 언어로 찾는다 — 코어 `ipc::update::text` 와 글자까지 같다. {version} = x.y.z)
    t("dash.update.no_source", "배포처가 정해지지 않은 빌드 — 업데이트를 확인하지 않습니다", "This build has no update source — pcdeck does not check for updates"),
    t("dash.update.off", "업데이트 확인이 꺼져 있습니다", "Update checks are turned off"),
    t("dash.update.never", "아직 확인하지 않았습니다", "Not checked yet"),
    t("dash.update.checking", "확인 중…", "Checking…"),
    t("dash.update.up_to_date", "최신 버전입니다", "You are up to date"),
    t("dash.update.last_check", "마지막 확인", "last checked"),
    t("dash.update.available", "새 버전 {version} 있음", "New version {version} available"),
    t("dash.update.notes_label", "변경 내용", "What's new"),
    t("dash.update.downloading", "새 버전 {version} 내려받는 중…", "Downloading version {version}…"),
    t("dash.update.ready", "설치 파일이 준비되었습니다", "The installer is ready"),
    t("dash.update.later", "나중에 설치하기로 했습니다 — 새 버전 {version}", "Postponed — new version {version}"),
    t("dash.update.running_version", "실행 중인 버전: {version}", "Running version: {version}"),
    t("dash.update.installed_version", "설치된 버전: {version}", "Installed version: {version}"),
    t("dash.update.not_installed", "설치된 버전: 설치 정보 없음 — 직접 실행", "Installed version: no install information — run directly"),
    t("dash.update.elsewhere", "설치되지 않은 위치에서 실행 중", "Running from a location that is not installed"),
    // 설정 탭 — 화면 테마 칸 (F-39.2 · SPEC-R13 D-8). 고대비는 고르는 값이 아니라 Windows 상태다
    t("dash.theme.title", "화면 테마", "Display theme"),
    t(
        "dash.theme.hint",
        "자동은 Windows 의 앱 모드(어둡게·밝게)를 따릅니다. 바꾸면 다시 시작 없이 막대·패널·대시보드가 바로 바뀝니다.",
        "Auto follows the Windows app mode (dark or light). The change applies to the bar, the panel, and this dashboard right away, with no restart.",
    ),
    t("dash.theme.auto", "자동", "Auto"),
    t("dash.theme.auto_with", "자동 ({theme})", "Auto ({theme})"),
    t("dash.theme.dark", "어둡게", "Dark"),
    t("dash.theme.light", "밝게", "Light"),
    t(
        "dash.theme.hc_notice",
        "Windows 고대비가 켜져 있습니다 — 고대비가 켜져 있는 동안은 고른 테마와 상관없이 고대비 색을 씁니다.",
        "Windows high contrast is on — while it is on, high contrast colors are used no matter which theme you choose.",
    ),
    t("dash.theme.saving", "저장하는 중…", "Saving…"),
    t("dash.theme.done", "적용했습니다.", "Applied."),
    t("dash.theme.pending", "저장했지만 아직 적용되지 않았습니다.", "Saved, but not applied yet."),
];
