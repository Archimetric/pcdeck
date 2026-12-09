//! 대시보드 홈 탭의 문구 (R13 T-B2 — `ui/dashboard/home.js`·`history.js`·`summary.js` 와 `index.html` 홈 칸의 고정 글자).
//!
//! 키 접두어: `dash.home.*`(커밋·디스크·상위 5) · `dash.history.*`("나의 기록" 그래프·CSV) · `dash.summary.*`(요약 내보내기). 홈의 상태 글자(정상·주의·위험·
//! 알 수 없음)는 막대·덱과 같은 키 `native.level.*`, "읽을 수 없음 N개" 는 `native.programs.unreadable`, 여유 메모리 줄은 `native.mem.avail_min*` 을 쓴다.
//! 영어: "Mark lag"(끊김 표시)는 막대·덱과 같은 용어(제품 결정). 크기는 F-36.6 — 숫자 뒤 단위는 그대로("GB"), 괄호 앞에는 공백.

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    // 홈 — 안전 모드 안내 · 카드 제목
    t("dash.home.safe_title", "측정 꺼짐 — 안전 모드", "Measuring is off — safe mode"),
    t(
        "dash.home.safe_body",
        "최근 3분 안에 3번 비정상 종료되어 막대와 측정을 켜지 않았습니다. 설정 탭에서 해제하면 다음에 시작할 때 막대가 다시 나옵니다.",
        "pcdeck closed unexpectedly 3 times in the last 3 minutes, so the bar and measuring were not started. Turn safe mode off on the Settings tab and the bar returns the next time pcdeck starts.",
    ),
    t("dash.home.commit_title", "메모리 (커밋 차지)", "Memory (commit charge)"),
    t("dash.home.gauge_label", "커밋 차지 비율", "Commit charge ratio"),
    t("dash.home.disk_title", "디스크 (시스템 드라이브)", "Disk (system drive)"),
    t("dash.home.top_title", "메모리를 많이 쓰는 프로그램 (상위 5)", "Apps using the most memory (top 5)"),
    t("dash.home.top_col_app", "프로그램", "App"),
    t("dash.home.top_col_count", "개수", "Processes"),
    t("dash.home.top_col_commit", "커밋 차지", "Commit charge"),
    // 홈 — 값 줄
    t("dash.home.top_measuring", "측정 중…", "Measuring…"),
    t("dash.home.unreadable", "— (읽지 못함)", "— (could not read)"),
    t("dash.home.avail_min_blank", "여유 메모리 최근 5분 최소 —", "Lowest free (5 min) —"),
    t("dash.home.disk_free", "여유 {free} GB", "{free} GB free"),
    t("dash.home.disk_free_total", "여유 {free} GB / 전체 {total} GB", "{free} GB free of {total} GB"),
    t("dash.home.stamp", "마지막 갱신 {time}", "Last updated {time}"),
    t("dash.home.stamp_alerts", "마지막 갱신 {time} · 열린 알림 {n}건", "Last updated {time} · open alerts: {n}"),
    t("dash.home.safe_no_measure", "안전 모드에서는 측정하지 않습니다.", "pcdeck does not measure in safe mode."),
    t("dash.home.top_none", "표본 없음", "No samples yet"),
    t("dash.home.count", "{n}개", "{n}"),
    t(
        "dash.home.top_age",
        "{ago} 기준 · 표본 간격(기본 60초)마다 갱신됩니다.",
        "Updated {ago} · refreshes every 60 s (default)",
    ),
    t("dash.home.top_masked", "발표 모드 — 프로그램 이름을 가렸습니다.", "Presentation mode — app names hidden."),
    // 홈 — 나의 기록 (R7 S7, F-11.1·F-11.2)
    t("dash.history.title", "나의 기록", "My history"),
    t(
        "dash.history.hint",
        "지난 24시간·7일·30일 동안의 메모리·디스크·CPU 추이입니다. 선이 끊긴 곳은 기록이 없는 구간입니다(그 사이 값을 지어내지 않습니다). 기록은 이 PC 에만 있고 30일까지 보관합니다.",
        "Memory, disk, and CPU trends over the last 24 hours, 7 days, or 30 days. A break in the line means nothing was recorded there (values are never made up). The history stays on this PC and is kept for up to 30 days.",
    ),
    t("dash.history.range_label", "기간", "Period"),
    t("dash.history.range_24h", "24시간", "24 hours"),
    t("dash.history.range_7d", "7일", "7 days"),
    t("dash.history.range_30d", "30일", "30 days"),
    t("dash.history.metric_label", "항목", "Metric"),
    t("dash.history.metric_commit", "메모리", "Memory"),
    t("dash.history.metric_disk", "디스크", "Disk"),
    t("dash.history.metric_cpu", "CPU", "CPU"),
    t("dash.history.axis_commit", "커밋 차지 비율(%)", "Commit charge ratio (%)"),
    t("dash.history.axis_disk_free", "디스크 여유(GB)", "Disk free space (GB)"),
    t("dash.history.axis_cpu", "CPU 사용률(%)", "CPU usage (%)"),
    t(
        "dash.history.empty",
        "아직 기록이 없습니다 — 측정이 쌓이면(표본 간격 기본 60초) 그래프가 보입니다.",
        "No history yet — the graph appears once measurements build up (60-second sample interval by default).",
    ),
    t("dash.history.no_metric", "이 기간에 이 항목을 측정한 값이 없습니다.", "There are no measurements of this metric in this period."),
    t("dash.history.presentation", "발표 모드 — 모드 이름을 가렸습니다.", "Presentation mode — mode names hidden."),
    t("dash.history.runs_title", "작업 모드 실행 구간", "Work mode runs"),
    t("dash.history.no_runs", "이 기간에 작업 모드 실행이 없습니다", "No work mode runs in this period"),
    t("dash.history.live", "진행 중", "In progress"),
    t("dash.history.read_failed", "기록을 읽지 못했습니다", "Could not read the history"),
    t("dash.history.picking", "저장 위치를 고르는 중…", "Choosing where to save…"),
    t("dash.history.saved", "저장했습니다: {name}", "Saved: {name}"),
    t("dash.history.canceled", "저장을 취소했습니다", "Save canceled"),
    t("dash.history.truncated", "상한을 넘어 오래된 행 일부를 뺐습니다", "Some older rows were left out because of the size limit"),
    t("dash.history.export", "CSV 내보내기", "Export CSV"),
    t(
        "dash.history.export_hint",
        "선택한 기간의 측정 기록과 이벤트 기록을 CSV 파일(UTF-8)로 저장합니다. 파일 경로·프로그램 이름·메모·모드 이름은 넣지 않습니다. 어디에도 자동으로 보내지 않습니다.",
        "Saves the measurements and event records for the selected period as a CSV file (UTF-8). File paths, app names, notes, and mode names are not included. Nothing is sent anywhere automatically.",
    ),
    // 그래프 줄 — 요약(최저·평균·최고·표본·기록 없음 구간·끊김 표시)과 점 제목
    t("dash.history.stat_min", "최저 {v}", "Lowest {v}"),
    t("dash.history.stat_avg", "평균 {v}", "Average {v}"),
    t("dash.history.stat_max", "최고 {v}", "Highest {v}"),
    t("dash.history.stat_samples", "표본 {n}개", "Samples {n}"),
    t("dash.history.stat_gaps", "기록 없음 구간 {n}곳", "Gaps {n}"),
    t("dash.history.stat_glitches", "끊김 표시 {n}건", "Lag marks {n}"),
    t("dash.history.glitches", "끊김 표시", "Mark lag"),
    t("dash.history.chart_title", "{title} — {metric} · {range}", "{title} — {metric} · {range}"),
    // 홈 — 요약 내보내기 (R6 S2, F-17 — 문구 원본 03 [R6 S2])
    t("dash.summary.title", "요약 내보내기", "Export summary"),
    t(
        "dash.summary.open_hint",
        "개수와 합계만 담은 요약 파일(JSON)을 저장합니다. 저장하기 전에 내용 전체를 먼저 보여 줍니다. 어디에도 자동으로 보내지 않습니다.",
        "Saves a summary file (JSON) with only counts and totals. The full contents are shown before saving. Nothing is sent anywhere automatically.",
    ),
    t(
        "dash.summary.notice",
        "이 파일에는 개수와 합계만 들어 있습니다. 경로·프로그램 이름·메모는 들어 있지 않습니다. 어디에도 자동으로 보내지 않습니다.",
        "This file contains only counts and totals. It does not contain paths, app names, or notes. Nothing is sent anywhere automatically.",
    ),
    t("dash.summary.alias_label", "별칭", "Alias"),
    t("dash.summary.alias_hint", "실명을 넣지 마세요", "Do not use your real name"),
    t("dash.summary.body_label", "저장될 내용 전체", "Everything that will be saved"),
    t("dash.summary.making", "내용을 만드는 중…", "Preparing the contents…"),
    t("dash.summary.picking", "저장 위치를 고르는 중…", "Choosing where to save…"),
    t("dash.summary.saved", "저장했습니다: {name}", "Saved: {name}"),
    t("dash.summary.canceled", "저장을 취소했습니다", "Save canceled"),
    t(
        "dash.summary.regenerated",
        "미리보기가 만료되어 다시 만들었습니다. 내용을 확인한 뒤 저장하세요",
        "The preview expired, so it was prepared again. Check the contents, then save",
    ),
    t("dash.summary.failed", "요약을 만들지 못했습니다", "Could not prepare the summary"),
];
