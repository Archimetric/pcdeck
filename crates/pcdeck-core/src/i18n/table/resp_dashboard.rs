//! 앱(대시보드 호스트)이 직접 만드는 응답·오류·대화상자 문구 (R13 T-B4b — `crates/pcdeck/src/dashboard/` 의 다리·호스트·작업 모듈).
//!
//! 코어 모듈이 만드는 응답 문구는 `resp_<모듈>.rs` 이고, 이 묶음은 코어에 없는 앱 쪽 자리다 — 서비스가 없을 때의 거부 문구("이 실행에서는 …
//! 쓸 수 없습니다"), 다리의 요청 크기·대시보드 전용 거부, 앱 상태를 빌리지 못했을 때의 BUSY, 저장 대화상자의 이름·형식. 키 접두어는 `host.`.
//! 영어 용어: 일괄 최적화 = "Free memory", 막대의 말풍선 = "balloon", 앱 = "apps". 한국어는 옮기기 전 앱 코드 글자 그대로다.

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    // 앱 상태를 빌리지 못함·값이 아직 없음 (`ErrorCode::Busy` — 페이지가 다음 주기에 다시 묻는다)
    t("host.try_again", "잠시 후 다시 시도하세요", "Please try again in a moment"),
    t("host.no_sample_yet", "아직 측정값이 없습니다", "There is no measurement yet"),
    t("host.no_process_yet", "아직 프로세스 표본이 없습니다", "There is no process sample yet"),
    t("host.mode_not_ready", "작업 모드가 아직 준비되지 않았습니다", "Work modes are not ready yet"),
    t("host.safemode_write_failed", "안전 모드 판정 파일에 쓰지 못했습니다", "Could not write the safe-mode flag file"),
    // 다리(요청 봉투·대시보드가 받지 않는 명령)
    t("host.request_too_large", "요청이 너무 큽니다", "The request is too large"),
    t("host.mode_queue_full", "모드 요청이 밀려 있습니다. 잠시 후 다시 시도하세요", "Mode requests are backed up. Please try again in a moment"),
    t("host.mode_request_failed", "모드 요청을 처리하지 못했습니다", "Could not process the mode request"),
    t("host.countdown_cancel_balloon", "카운트다운은 막대의 말풍선에서 취소합니다", "Cancel the countdown from the bar's balloon"),
    t("host.apply_needs_preview", "대시보드에서는 미리보기를 본 뒤에만 적용할 수 있습니다", "In the dashboard you can apply only after viewing the preview"),
    t(
        "host.optimize_panel_only",
        "일괄 최적화는 막대를 눌러 여는 패널에서만 실행합니다. 대시보드에서는 실행하지 않습니다",
        "Free memory runs only from the panel that opens from the bar, not from the dashboard",
    ),
    t("host.sensitive_bool", "sensitive 는 참/거짓이어야 합니다", "sensitive must be true or false"),
    t(
        "host.peers_events_bar_only",
        "알림은 막대·패널이 가져갑니다 — 대시보드는 비우지 않습니다",
        "The bar and panel collect these notices — the dashboard does not clear them",
    ),
    t(
        "host.peers_fast_poll_host",
        "상태 확인 주기는 대시보드를 열고 닫을 때 본체가 정합니다",
        "pcdeck sets the status check interval itself when the dashboard opens and closes",
    ),
    // 서비스가 없을 때(안전 모드·시작 실패·시험 모드)
    t("host.storage_unavailable", "저장공간 기능을 쓸 수 없습니다", "Storage cleanup is not available"),
    t("host.calendar_unavailable", "이 실행에서는 구글 캘린더를 쓸 수 없습니다", "Google Calendar cannot be used in this run"),
    t(
        "host.peers_unavailable",
        "내 기기 기능을 쓸 수 없습니다 — 안전 모드이거나 시작하지 못했습니다",
        "My devices is not available — safe mode is on, or it could not start",
    ),
    t("host.startup_unavailable", "이 실행에서는 시작 프로그램을 쓸 수 없습니다", "Startup apps cannot be used in this run"),
    t("host.tasks_unavailable", "이 실행에서는 예약 작업 도구를 쓸 수 없습니다", "Scheduled tasks cannot be used in this run"),
    t("host.apps_unavailable", "이 실행에서는 기본 앱 제거를 쓸 수 없습니다", "Removing built-in apps cannot be used in this run"),
    t("host.winset_unavailable", "이 실행에서는 Windows 설정을 쓸 수 없습니다", "Windows settings cannot be used in this run"),
    // 기록 CSV 저장 대화상자(표준 저장 대화상자의 이름과 형식 칸)
    t("host.history_dialog_title", "기록 CSV 저장", "Save history CSV"),
    t("host.history_dialog_filter", "CSV 파일 (*.csv)", "CSV files (*.csv)"),
    // 문서 명령 `docs.get {doc:"license"}` 의 머리 안내(R-044) — 라이선스 원문 앞에 한 줄 + 빈 줄로 붙는다. 주소(URL)·계정 이름은 넣지 않는다
    // (공개 주소는 제품 소유자 결정 대기 — 정하면 이 키와 설치기 `setup.license.note` 두 키를 함께 고친다. 설치기 시험 `license_note_matches_the_core_table` 이 대조)
    t(
        "host.docs_license_source",
        "pcdeck 은 GNU General Public License 버전 3 으로 공개된 자유 소프트웨어입니다. 소스 코드는 pcdeck 공개 저장소에 있습니다(이 프로그램을 받은 내려받기 화면에 주소가 있습니다). 아래는 라이선스 원문입니다.",
        "pcdeck is free software released under the GNU General Public License version 3. The source code is in the pcdeck public repository (its address is on the download page where you got this program). The full license text follows.",
    ),
];
