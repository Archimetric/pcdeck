//! 화면 문자열 만들기 (막대·패널·트레이 공용, Win32 와 무관 — 단위 시험 대상).
//!
//! - 용량 단위 "GB" = **2^30 바이트** (core `model::BYTES_PER_GB` — Windows 탐색기와 같은 숫자, R1-T3 CTO 결정 ①).
//!   막대 디스크 칩·패널 문구·디스크 부족 기준(20 GB) 모두 같은 단위다.
//! - 막대에는 가용 메모리 숫자를 쓰지 않는다 (F-01.4, AC-02). 가용 메모리는 패널의 "최근 5분 최소" 한 줄뿐.
//! - 발표 모드(F-01.15)에서는 이름류 문자열을 [`MASK`] 로 바꾼다. R1 의 이름류 = 패널의 프로그램 이름.

use crate::ui_text;
use pcdeck_core::collector::{DISK_LOW_FREE_BYTES, is_disk_low};
use pcdeck_core::media::{MediaAction, PlaybackStatus};
use pcdeck_core::model::{BYTES_PER_GB, BarView, GaugeLevel, Overview, ProcessGroup};

/// 발표 모드에서 이름 대신 보이는 글자.
pub const MASK: &str = "●●●";
pub const GB: f64 = BYTES_PER_GB as f64;

/// 100 GB 미만은 소수 한 자리, 그 이상은 정수. 음수는 0 으로.
pub fn fmt_gb(bytes: i64) -> String {
    let gb = bytes.max(0) as f64 / GB;
    if gb < 100.0 { format!("{:.1}", (gb * 10.0).floor() / 10.0) } else { format!("{}", gb.floor() as i64) }
}

/// "x GB"(2^30) 의 바이트 — 올림이라 [`fmt_gb`] 의 버림 표시가 정확히 x 가 된다(가짜 공급원·시험용).
pub fn gib_bytes(gb: f64) -> i64 {
    (gb * GB).ceil() as i64
}

/// 상태 글자 "정상/주의/위험/알 수 없음" — 지금 언어(색만으로 구분하지 않는다, F-39.4). 코어 `label_ko` 대신 이것을 쓴다.
pub fn level_label(level: GaugeLevel) -> &'static str {
    ui_text::text(match level {
        GaugeLevel::Normal => "native.level.normal",
        GaugeLevel::Caution => "native.level.caution",
        GaugeLevel::Danger => "native.level.danger",
        GaugeLevel::Unknown => "native.level.unknown",
    })
}

/// "메모리 62%" (못 읽으면 "메모리 —").
pub fn bar_memory(view: &BarView) -> String {
    match view.commit_percent {
        Some(p) => ui_text::format("native.mem.bar", &[("p", &p.to_string())]),
        None => ui_text::text("native.mem.bar_none").to_owned(),
    }
}

/// 디스크 칩 "C: 170 GB"(두 언어 모두 숫자와 단위 사이 공백 — 덱의 "170 GB" 와 같게).
pub fn disk_chip(drive: &str, free_gb: u32) -> String {
    ui_text::format("native.disk.chip", &[("drive", drive), ("gb", &free_gb.to_string())])
}

/// 디스크 칩 점 색. 여유가 20 GB(2^30) 미만이거나 15% 미만이면 위험, 아니면 정상. 모르면 알 수 없음.
/// 판정은 core `is_disk_low` 하나(알림 `disk_low` 와 같은 규칙 — 정수 비교).
pub fn disk_level(free: Option<i64>, total: Option<i64>) -> GaugeLevel {
    match (free, total) {
        (Some(f), Some(t)) if t > 0 => match is_disk_low(f, t) {
            Some(true) => GaugeLevel::Danger,
            Some(false) => GaugeLevel::Normal,
            None => GaugeLevel::Unknown,
        },
        (Some(f), _) if f < DISK_LOW_FREE_BYTES => GaugeLevel::Danger,
        (Some(_), _) => GaugeLevel::Normal,
        _ => GaugeLevel::Unknown,
    }
}

/// 패널 첫 줄 "커밋 차지 21.5 / 34.7 GB (62%)".
pub fn panel_commit(o: &Overview) -> String {
    match o.commit_ratio() {
        Some(r) if r.is_finite() => ui_text::format(
            "native.mem.commit",
            &[
                ("used", &fmt_gb(o.commit_used_bytes)),
                ("limit", &fmt_gb(o.commit_limit_bytes)),
                ("pct", &((r * 100.0).round() as i64).to_string()),
            ],
        ),
        _ => ui_text::text("native.mem.commit_none").to_owned(),
    }
}

/// "여유 메모리 최근 5분 최소 0.7 GB" (F-01.4 — 패널에만).
pub fn panel_avail_min(bytes: Option<i64>) -> String {
    match bytes {
        Some(b) => ui_text::format("native.mem.avail_min", &[("gb", &fmt_gb(b))]),
        None => ui_text::text("native.mem.avail_min_none").to_owned(),
    }
}

/// "C: 여유 170 GB".
pub fn panel_disk(drive: &str, free: Option<i64>) -> String {
    match free {
        Some(b) => ui_text::format("native.disk.free", &[("drive", drive), ("gb", &fmt_gb(b))]),
        None => ui_text::format("native.disk.free_none", &[("drive", drive)]),
    }
}

/// "읽을 수 없음 47개".
pub fn unreadable(n: i64) -> String {
    ui_text::format("native.programs.unreadable", &[("n", &n.to_string())])
}

/// 누를 수 없는 단추의 접근성 이름 — "일괄 최적화(누를 수 없음)".
pub fn not_pressable(label: &str) -> String {
    ui_text::format("native.common.not_pressable", &[("label", label)])
}

/// 음악 버튼 접근성 이름. 재생/일시정지 버튼은 지금 재생 중이면 "일시정지", 아니면 "재생" — 코어 `button_name_ko` 의 지금 언어판.
pub fn media_button_name(a: MediaAction, status: PlaybackStatus) -> &'static str {
    ui_text::text(match a {
        MediaAction::Prev => "native.media.prev",
        MediaAction::Next => "native.media.next",
        MediaAction::Toggle if status == PlaybackStatus::Playing => "native.media.pause",
        MediaAction::Toggle => "native.media.play",
    })
}

/// 재생 상태 글자("재생 중"/"일시정지"). 멈춤·모름은 글자 없음 — 코어 `label_ko` 의 지금 언어판.
pub fn playback_label(status: PlaybackStatus) -> Option<&'static str> {
    match status {
        PlaybackStatus::Playing => Some(ui_text::text("native.media.playing")),
        PlaybackStatus::Paused => Some(ui_text::text("native.media.paused")),
        _ => None,
    }
}

/// 알려진 프로그램 이름 사전 (03 §2.2). 대시보드 `ui/dashboard/names.js` 가 같은 사전을 쓴다 —
/// `dashboard::assets` 의 시험이 두 목록을 대조한다.
pub const KNOWN_NAMES: &[(&str, &str)] = &[
    ("chrome.exe", "Chrome"),
    ("msedge.exe", "Edge"),
    ("firefox.exe", "Firefox"),
    ("code.exe", "VS Code"),
    ("claude.exe", "Claude"),
    ("zoom.exe", "Zoom"),
    ("ms-teams.exe", "Teams"),
    ("teams.exe", "Teams"),
    ("explorer.exe", "파일 탐색기"), // text-exempt: 대시보드 names.js 사전과 같은 값(시험이 대조) — 앱 화면은 readable_name 이 문구 표 키로 바꾼다
    ("obs64.exe", "OBS"),
    ("discord.exe", "Discord"),
    ("slack.exe", "Slack"),
    ("node.exe", "Node.js"),
    ("python.exe", "Python"),
    ("msmpeng.exe", "Microsoft Defender"),
    ("msedgewebview2.exe", "WebView2"),
];

/// 실행 파일 이름 → 읽기 쉬운 이름 (03 §2.2: 알려진 이름 사전, 모르면 파일 이름 그대로).
pub fn readable_name(exe: &str) -> String {
    let lower = exe.to_ascii_lowercase();
    // Windows 가 언어마다 다르게 부르는 이름은 문구 표에서(사전의 한국어 값은 대시보드 사전과 같은 글자를 지키려고 둔다)
    if lower == "explorer.exe" {
        return ui_text::text("native.name.file_explorer").to_owned();
    }
    KNOWN_NAMES.iter().find(|(k, _)| *k == lower).map(|(_, v)| (*v).to_owned()).unwrap_or_else(|| exe.to_owned())
}

/// 프로그램 한 줄: (이름, "34개 · 4.7 GB"). 발표 모드면 이름 = [`MASK`].
pub fn program_row(g: &ProcessGroup, masked: bool) -> (String, String) {
    let name = if masked { MASK.to_owned() } else { readable_name(&g.exe_name) };
    let size = match g.commit_bytes {
        Some(b) => format!("{} GB", fmt_gb(b)),
        None => "—".to_owned(),
    };
    (name, ui_text::format("native.programs.detail", &[("n", &g.process_count.to_string()), ("size", &size)]))
}

/// 내 기기 알림(R5-T7b)에 끼우는 상대 기기 이름·출발 주소. 발표 모드(`masked`)면 [`MASK`], 값이 없거나 비면 `fallback`.
/// 값은 코어가 이미 정규화한 것(PAIRING-SPEC §21)을 그대로 쓴다 — 여기서 다시 다듬지 않는다.
pub fn peer_text(value: Option<&str>, fallback: &str, masked: bool) -> String {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        Some(_) if masked => MASK.to_owned(),
        Some(v) => v.to_owned(),
        None => fallback.to_owned(),
    }
}

/// 화상회의 범주(03 §4.5 `glitch_marker.zoom_running`)의 알려진 실행 파일 — R1 의 작은 사전.
pub const VIDEO_CALL_EXES: &[&str] = &["zoom.exe", "ms-teams.exe", "teams.exe", "webexmta.exe", "ciscocollabhost.exe"];

pub fn is_video_call_exe(exe: &str) -> bool {
    let lower = exe.to_ascii_lowercase();
    VIDEO_CALL_EXES.contains(&lower.as_str())
}

/// `presentation_apps` 목록과 실행 파일 이름 비교 (대소문자 무시, ".exe" 생략 허용).
pub fn matches_app(list_item: &str, exe: &str) -> bool {
    let norm = |s: &str| {
        let l = s.trim().to_ascii_lowercase();
        l.strip_suffix(".exe").map(str::to_owned).unwrap_or(l)
    };
    !list_item.trim().is_empty() && norm(list_item) == norm(exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ov() -> Overview {
        Overview {
            ts_ms: 1,
            commit_used_bytes: gib_bytes(21.5),
            commit_limit_bytes: gib_bytes(34.7),
            avail_phys_min_5min_bytes: Some(gib_bytes(0.7)),
            disk_free_bytes: Some(gib_bytes(170.0)),
            disk_total_bytes: Some(gib_bytes(500.0)),
            open_alert_count: 0,
        }
    }

    #[test]
    fn gb_formatting() {
        assert_eq!(fmt_gb(gib_bytes(21.5)), "21.5");
        assert_eq!(fmt_gb(gib_bytes(0.7)), "0.7");
        assert_eq!(fmt_gb(gib_bytes(4.79)), "4.7"); // 버림
        assert_eq!(fmt_gb(gib_bytes(170.4)), "170");
        assert_eq!(fmt_gb(-5), "0.0");
        // GB = 2^30: 탐색기와 같은 숫자. 십진 10^9 바이트는 0.9 GB 로 보인다.
        assert_eq!(fmt_gb(1 << 30), "1.0");
        assert_eq!(fmt_gb(1_000_000_000), "0.9");
        assert_eq!(fmt_gb(500_107_862_016), "465"); // "500 GB" 디스크 = 탐색기 465 GB
    }

    /// AC-02: 막대에는 "메모리 62%" 만, 가용 메모리 숫자는 패널의 "최근 5분 최소 0.7 GB" 에만.
    #[test]
    fn ac02_bar_has_no_available_memory_number() {
        let o = ov();
        let view = BarView::from_overview(&o, false, false);
        let bar = bar_memory(&view);
        assert_eq!(bar, "메모리 62%");
        assert!(!bar.contains("0.7"));
        assert_eq!(panel_avail_min(o.avail_phys_min_5min_bytes), "여유 메모리 최근 5분 최소 0.7 GB");
        assert_eq!(panel_commit(&o), "커밋 차지 21.5 / 34.7 GB (62%)");
    }

    #[test]
    fn program_rows_and_mask() {
        let g = ProcessGroup {
            exe_name: "chrome.exe".into(),
            process_count: 34,
            commit_bytes: Some(gib_bytes(4.7)),
            working_set_bytes: None,
            cpu_percent_avg: None,
        };
        assert_eq!(program_row(&g, false), ("Chrome".into(), "34개 · 4.7 GB".into()));
        let (name, detail) = program_row(&g, true);
        assert_eq!(name, MASK);
        assert!(!detail.to_lowercase().contains("chrome"));
        let unknown = ProcessGroup { exe_name: "MyTool.exe".into(), commit_bytes: None, ..g };
        assert_eq!(program_row(&unknown, false), ("MyTool.exe".into(), "34개 · —".into()));
    }

    /// F-01.15: 발표 모드면 기기 이름·주소가 어디에도 남지 않고, 값이 없을 때만 대체 글자.
    #[test]
    fn peer_text_masks_in_presentation() {
        assert_eq!(peer_text(Some("거실 PC"), "연결된 기기", false), "거실 PC");
        assert_eq!(peer_text(Some("거실 PC"), "연결된 기기", true), MASK);
        assert_eq!(peer_text(None, "연결된 기기", true), "연결된 기기");
        assert_eq!(peer_text(Some("  "), "연결된 기기", false), "연결된 기기");
    }

    #[test]
    fn disk_levels() {
        assert_eq!(disk_level(Some(gib_bytes(170.0)), Some(gib_bytes(500.0))), GaugeLevel::Normal);
        assert_eq!(disk_level(Some(gib_bytes(19.0)), Some(gib_bytes(500.0))), GaugeLevel::Danger);
        assert_eq!(disk_level(Some(gib_bytes(70.0)), Some(gib_bytes(500.0))), GaugeLevel::Danger); // 14%
        // 20 GB = 2^30 기준: 십진 20,000,000,000 은 부족, 20 x 2^30 은 아님
        assert_eq!(disk_level(Some(20_000_000_000), Some(gib_bytes(100.0))), GaugeLevel::Danger);
        assert_eq!(disk_level(Some(20 * (1 << 30)), Some(gib_bytes(100.0))), GaugeLevel::Normal);
        assert_eq!(disk_level(Some(gib_bytes(19.0)), None), GaugeLevel::Danger);
        assert_eq!(disk_level(None, None), GaugeLevel::Unknown);
    }

    /// R13 T-B1: 언어를 영어로 바꾸면 같은 함수가 영어 문구를 낸다(다시 시작 없이 — 그릴 때마다 찾는다).
    #[test]
    fn english_texts_follow_the_language() {
        use crate::ui_text::with_lang;
        use pcdeck_core::i18n::Lang;
        with_lang(Lang::En, || {
            let o = ov();
            let view = BarView::from_overview(&o, false, false);
            assert_eq!(bar_memory(&view), "Memory 62%");
            assert_eq!(panel_commit(&o), "Commit charge 21.5 / 34.7 GB (62%)");
            assert_eq!(panel_avail_min(None), "Lowest free (5 min) — n/a");
            assert_eq!(panel_disk("C:", Some(gib_bytes(170.0))), "C: 170 GB free");
            assert_eq!(unreadable(47), "47 unreadable");
            assert_eq!(level_label(GaugeLevel::Danger), "Danger");
            assert_eq!(readable_name("explorer.exe"), "File Explorer");
            let g = ProcessGroup { exe_name: "chrome.exe".into(), process_count: 34, commit_bytes: Some(gib_bytes(4.7)), working_set_bytes: None, cpu_percent_avg: None };
            assert_eq!(program_row(&g, false), ("Chrome".into(), "34 processes · 4.7 GB".into()));
            assert_eq!(playback_label(PlaybackStatus::Playing), Some("Playing"));
        });
        with_lang(Lang::Ko, || {
            assert_eq!(readable_name("explorer.exe"), "파일 탐색기");
            assert_eq!(level_label(GaugeLevel::Unknown), "알 수 없음");
        });
    }

    #[test]
    fn app_matching() {
        assert!(matches_app("Zoom", "zoom.exe"));
        assert!(matches_app("zoom.exe", "Zoom.EXE"));
        assert!(!matches_app("zoo", "zoom.exe"));
        assert!(!matches_app("  ", "zoom.exe"));
        assert!(is_video_call_exe("Zoom.exe"));
    }
}
