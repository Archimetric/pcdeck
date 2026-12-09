//! 대시보드 "진단" 탭의 문구 (R13 T-B2 — `ui/dashboard/diagnostics.js` 와 `index.html` 진단 칸). 안전 모드 카드의 제목은 설정 탭과 같은 키 `dash.settings.safe_title`.
//!
//! 영어: 값 줄은 숫자와 단위를 그대로 둔다(F-36.6 — "0.1 GB (100 MiB)"). 진단은 개발자·지원 담당이 읽는 화면이라 용어를 짧고 정확하게 쓴다.

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t("dash.diag.self_title", "pcdeck 자신의 메모리", "pcdeck's own memory"),
    t("dash.diag.caps_title", "측정 능력", "Measuring capabilities"),
    t("dash.diag.caps_col_item", "항목", "Item"),
    t("dash.diag.caps_col_state", "상태", "State"),
    t("dash.diag.coll_title", "수집기 통계", "Collector statistics"),
    // pcdeck 자신의 메모리
    t("dash.diag.limit", "상한 {gb} GB ({mib} MiB)", "Limit {gb} GB ({mib} MiB)"),
    t("dash.diag.self_none", "아직 기록이 없습니다 / {limit}", "Nothing recorded yet / {limit}"),
    t("dash.diag.self_hint", "60초마다 기록합니다.", "Recorded every 60 seconds."),
    t(
        "dash.diag.over_dashboard",
        "상한을 넘었습니다 — 대시보드(웹뷰)가 열려 있는 동안의 값입니다. 대시보드를 닫으면 웹뷰 프로세스가 끝나 줄어듭니다.",
        "Over the limit — this is the value while the dashboard (WebView) is open. Closing the dashboard ends the WebView process and the value drops.",
    ),
    t("dash.diag.over_self", "상한을 넘었습니다 — pcdeck 이 상한보다 많은 메모리를 쓰고 있습니다.", "Over the limit — pcdeck is using more memory than the limit."),
    t("dash.diag.recorded_ago", "{ago} 기록", "Recorded {ago}"),
    t(
        "dash.diag.breakdown",
        "개인 바이트(커밋) 기준 본체 {core} MiB · 웹뷰 등 자식 {child} MiB",
        "By private bytes (commit): main process {core} MiB · children such as WebView {child} MiB",
    ),
    t("dash.diag.dashboard_open", "대시보드 열림", "Dashboard open"),
    t("dash.diag.dashboard_closed", "대시보드 닫힘", "Dashboard closed"),
    // 측정 능력
    t("dash.diag.cap.pdh_page_input", "페이지 입력률 (메모리 압박 신호)", "Page input rate (memory pressure signal)"),
    t("dash.diag.cap.pdh_disk_queue", "디스크 대기열 길이", "Disk queue length"),
    t("dash.diag.cap.pdh_gpu_util", "GPU 사용률", "GPU usage"),
    t("dash.diag.cap.pdh_net_recv", "네트워크 수신량", "Network received"),
    t("dash.diag.cap.pdh_net_sent", "네트워크 송신량", "Network sent"),
    t("dash.diag.cap.capture_exclude", "화면 캡처 제외 (막대)", "Screen capture exclusion (bar)"),
    t("dash.diag.result.ok", "읽을 수 있음", "Readable"),
    t("dash.diag.result.unavailable", "읽을 수 없음 — 이 PC 에서 지원하지 않음", "Not readable — not supported on this PC"),
    t("dash.diag.result.error", "읽기 실패", "Read failed"),
    t("dash.diag.error_code", "오류 {code}", "error {code}"),
    t("dash.diag.caps_none", "아직 검사 결과가 없습니다(첫 표본 뒤에 표시됩니다).", "No check results yet (they appear after the first sample)."),
    t("dash.diag.caps_all_ok", "모든 항목을 읽고 있습니다.", "All items are readable."),
    t(
        "dash.diag.caps_some_bad",
        "읽지 못하는 항목 {n}개 — 읽지 못한 값은 0 이 아니라 '없음'으로 기록됩니다.",
        "Items that cannot be read: {n} — a value that cannot be read is recorded as 'none', not as 0.",
    ),
    // 안전 모드 (진단 카드)
    t("dash.diag.safe_this_run", "이번 실행은 안전 모드입니다 (막대·측정 꺼짐).", "This run is in safe mode (the bar and measuring are off)."),
    t(
        "dash.diag.safe_on",
        "켜짐 · 들어간 시각 {since} · 만료 시각 {expires} (이후 시작은 보통 시작)",
        "On · entered {since} · expires {expires} (later starts are normal)",
    ),
    t(
        "dash.diag.safe_off",
        "꺼짐 · 최근 비정상 종료 기록 {n}번 (3분 안에 3번이면 진입)",
        "Off · recent unexpected exits recorded: {n} (3 within 3 minutes enters safe mode)",
    ),
    t("dash.diag.safe_unread", "상태를 읽지 못했습니다.", "Could not read the state."),
    // 수집기 통계
    t("dash.diag.coll_name", "수집기", "Collector"),
    t("dash.diag.coll_none", "없음 (안전 모드이거나 시험용 가짜 공급원)", "None (safe mode, or a stand-in source for tests)"),
    t("dash.diag.coll_ticks", "틱 횟수", "Ticks"),
    t("dash.diag.coll_samples", "표본 기록", "Samples recorded"),
    t("dash.diag.coll_samples_value", "{n}회 (프로세스 행 {rows}개)", "{n} ({rows} process rows)"),
    t("dash.diag.coll_self_samples", "자기 표본 기록", "Own samples recorded"),
    t("dash.diag.coll_cap_events", "능력 변화 기록", "Capability changes recorded"),
    t("dash.diag.coll_read_failures", "읽기 실패", "Read failures"),
    t("dash.diag.coll_write_failures", "쓰기 실패", "Write failures"),
    t("dash.diag.coll_last_tick", "마지막 틱 소요", "Last tick took"),
    t("dash.diag.coll_last_sample", "마지막 표본 소요", "Last sample took"),
    t("dash.diag.times", "{n}회", "{n}"),
    t("dash.diag.read_failed", "진단을 읽지 못했습니다 — {why}", "Could not read the diagnostics — {why}"),
];
