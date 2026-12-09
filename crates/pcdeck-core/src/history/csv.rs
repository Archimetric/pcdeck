//! CSV 한 줄 만들기 (F-11.2 — 03 `[R7 S7]`): UTF-8 BOM, 줄 끝 CRLF, RFC 4180 따옴표(`,` `"` CR LF 가 든 칸은 `"…"`, 안의 `"` 는
//! `""`), 수식 주입 방지(글자 칸이 `=` `+` `-` `@`·탭·CR 로 시작하면 앞에 `'` — 숫자 칸은 우리가 만든 숫자라 그대로).
//!
//! 개인정보(03 §4.1 "경로는 CSV 에 넣지 않는다", F-17.2 의 정신): 열은 [`COLUMNS`] 가 전부다. `event_detail_json` 은 DB 글자를 그대로
//! 옮기지 않고 [`clean_detail`] 이 그 kind 의 §4.5 키 + 숫자·짧은 식별자 값만으로 다시 만든다 — 규칙 밖 행이 DB 에 있어도 파일로
//! 새지 않는다. `subject`·`actor_device_id`·모드 이름·프로그램 이름은 어떤 열에도 없다.

use crate::event_log::{EventKind, is_identifier};
use crate::json::{self, Object, Value};

/// 파일 맨 앞 BOM(UTF-8 EF BB BF).
pub const BOM: &str = "\u{feff}";
pub const EOL: &str = "\r\n";

/// 열 이름(순서 고정 — 03 `[R7 S7]` 과 글자가 같다).
pub const COLUMNS: [&str; 24] = [
    "record",
    "ts_ms",
    "time_utc",
    "time_local",
    "commit_used_bytes",
    "commit_limit_bytes",
    "commit_ratio",
    "avail_phys_bytes",
    "total_phys_bytes",
    "pagefile_used_bytes",
    "cpu_percent",
    "disk_free_bytes",
    "disk_total_bytes",
    "on_battery",
    "page_input_per_sec",
    "disk_queue_length",
    "gpu_util_percent",
    "net_recv_bytes_per_sec",
    "net_sent_bytes_per_sec",
    "active_run_id",
    "event_kind",
    "event_level",
    "event_actor",
    "event_detail_json",
];

/// 머리 줄(BOM 은 따로).
pub fn header() -> String {
    let mut s = COLUMNS.join(",");
    s.push_str(EOL);
    s
}

/// 글자 칸: 수식으로 읽힐 첫 글자면 `'` 를 붙이고, 필요하면 따옴표로 감싼다.
pub fn text_cell(s: &str) -> String {
    let guarded = match s.chars().next() {
        Some('=' | '+' | '-' | '@' | '\t' | '\r') => format!("'{s}"),
        _ => s.to_owned(),
    };
    if guarded.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

/// 정수 칸(없으면 빈 칸).
pub fn int_cell(v: Option<i64>) -> String {
    v.map(|n| n.to_string()).unwrap_or_default()
}

/// 실수 칸(없거나 유한하지 않으면 빈 칸). Rust 기본 표기(가장 짧은 왕복 표기, 지수 없음).
pub fn real_cell(v: Option<f64>) -> String {
    match v {
        Some(x) if x.is_finite() => format!("{x}"),
        _ => String::new(),
    }
}

/// 날짜 (y, m, d) — 1970-01-01 부터의 날 수에서 (그레고리력, 음수 가능).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    // H. Hinnant 의 days_from_civil 역변환 (공개 알고리즘)
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn parts(ms: i64) -> (i64, u32, u32, i64, i64, i64, i64) {
    let days = ms.div_euclid(86_400_000);
    let rest = ms.rem_euclid(86_400_000);
    let (y, m, d) = civil_from_days(days);
    (y, m, d, rest / 3_600_000, rest / 60_000 % 60, rest / 1000 % 60, rest % 1000)
}

/// UTC 시각 글자 `2026-11-19T01:02:03.456Z` (ISO 8601).
pub fn utc_text(ms: i64) -> String {
    let (y, m, d, h, mi, s, milli) = parts(ms);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{milli:03}Z")
}

/// 현지 시각 글자 `2026-11-19 10:02:03` — `offset_min` = 그 시각의 UTC 와의 차이(분, 동쪽 +). 모르면 빈 칸.
pub fn local_text(ms: i64, offset_min: Option<i32>) -> String {
    match offset_min {
        Some(off) => {
            let (y, m, d, h, mi, s, _) = parts(ms.saturating_add(i64::from(off) * 60_000));
            format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}:{s:02}")
        }
        None => String::new(),
    }
}

/// `event_log.detail_json` 을 그 kind 의 §4.5 키 + 숫자·식별자 값만으로 다시 만든다. 남는 키가 없으면 빈 글자.
pub fn clean_detail(kind: EventKind, detail: Option<&str>) -> String {
    let Some(Ok(Value::Object(src))) = detail.map(json::parse) else { return String::new() };
    let allowed = kind.spec().detail_keys;
    let mut out = Object::new();
    for key in allowed {
        let keep = match src.get(*key) {
            Some(Value::Number(n)) => Some(Value::Number(n.clone())),
            Some(Value::Bool(b)) => Some(Value::Bool(*b)),
            Some(Value::String(s)) if is_identifier(s, 64) => Some(Value::String(s.clone())),
            _ => None,
        };
        if let Some(v) = keep {
            out.insert((*key).to_owned(), v);
        }
    }
    if out.is_empty() { String::new() } else { json::to_string(&Value::Object(out)) }
}

/// `resource_samples` 한 행 (CSV 열 순서대로 쓸 값).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SampleRow {
    pub ts_ms: i64,
    pub commit_used_bytes: i64,
    pub commit_limit_bytes: i64,
    pub avail_phys_bytes: i64,
    pub total_phys_bytes: i64,
    pub pagefile_used_bytes: Option<i64>,
    pub cpu_percent: Option<f64>,
    pub disk_free_bytes: Option<i64>,
    pub disk_total_bytes: Option<i64>,
    pub on_battery: Option<i64>,
    pub page_input_per_sec: Option<f64>,
    pub disk_queue_length: Option<f64>,
    pub gpu_util_percent: Option<f64>,
    pub net_recv_bytes_per_sec: Option<i64>,
    pub net_sent_bytes_per_sec: Option<i64>,
    pub active_run_id: Option<i64>,
}

/// `event_log` 한 행 (kind 는 어휘 안의 것만 — 밖이면 만들지 않는다).
#[derive(Clone, Debug, PartialEq)]
pub struct EventRow {
    pub ts_ms: i64,
    pub kind: EventKind,
    pub level: String,
    pub actor: String,
    /// [`clean_detail`] 을 거친 글자
    pub detail: String,
}

fn join(cells: Vec<String>) -> String {
    let mut s = cells.join(",");
    s.push_str(EOL);
    s
}

/// 표본 한 줄.
pub fn sample_line(r: &SampleRow, offset_min: Option<i32>) -> String {
    let ratio = (r.commit_limit_bytes > 0).then(|| r.commit_used_bytes as f64 / r.commit_limit_bytes as f64);
    let mut cells = vec![
        "sample".to_owned(),
        r.ts_ms.to_string(),
        utc_text(r.ts_ms),
        local_text(r.ts_ms, offset_min),
        r.commit_used_bytes.to_string(),
        r.commit_limit_bytes.to_string(),
        real_cell(ratio),
        r.avail_phys_bytes.to_string(),
        r.total_phys_bytes.to_string(),
        int_cell(r.pagefile_used_bytes),
        real_cell(r.cpu_percent),
        int_cell(r.disk_free_bytes),
        int_cell(r.disk_total_bytes),
        int_cell(r.on_battery),
        real_cell(r.page_input_per_sec),
        real_cell(r.disk_queue_length),
        real_cell(r.gpu_util_percent),
        int_cell(r.net_recv_bytes_per_sec),
        int_cell(r.net_sent_bytes_per_sec),
        int_cell(r.active_run_id),
    ];
    cells.extend(std::iter::repeat_n(String::new(), 4));
    join(cells)
}

/// 이벤트 한 줄. 글자 칸(level·actor·detail)은 [`text_cell`] 을 거친다(DB CHECK 값이라도 — 방어).
pub fn event_line(r: &EventRow, offset_min: Option<i32>) -> String {
    let mut cells = vec!["event".to_owned(), r.ts_ms.to_string(), utc_text(r.ts_ms), local_text(r.ts_ms, offset_min)];
    cells.extend(std::iter::repeat_n(String::new(), 16));
    cells.push(text_cell(r.kind.as_str()));
    cells.push(text_cell(&r.level));
    cells.push(text_cell(&r.actor));
    cells.push(text_cell(&r.detail));
    join(cells)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_follows_rfc4180_and_guards_formulas() {
        assert_eq!(text_cell("plain"), "plain");
        assert_eq!(text_cell("a,b"), "\"a,b\"");
        assert_eq!(text_cell("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(text_cell("line\nbreak"), "\"line\nbreak\"");
        assert_eq!(text_cell("=1+2"), "'=1+2");
        assert_eq!(text_cell("+SUM(A1)"), "'+SUM(A1)");
        assert_eq!(text_cell("-2"), "'-2");
        assert_eq!(text_cell("@cmd"), "'@cmd");
        assert_eq!(text_cell("\tx"), "'\tx");
        assert_eq!(text_cell("=HYPERLINK(\"x\",\"y\")"), "\"'=HYPERLINK(\"\"x\"\",\"\"y\"\")\"");
        assert_eq!(text_cell(""), "");
    }

    #[test]
    fn times_are_iso_utc_and_offset_local() {
        assert_eq!(utc_text(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(utc_text(1_763_514_123_456), "2025-11-19T01:02:03.456Z");
        assert_eq!(utc_text(951_782_400_000), "2000-02-29T00:00:00.000Z", "윤일");
        assert_eq!(local_text(1_763_514_123_456, Some(540)), "2025-11-19 10:02:03");
        assert_eq!(local_text(1_763_514_123_456, Some(-300)), "2025-11-18 20:02:03");
        assert_eq!(local_text(1, None), "");
        assert_eq!(utc_text(-1), "1969-12-31T23:59:59.999Z");
    }

    #[test]
    fn detail_is_rebuilt_from_allowed_keys_and_identifier_values_only() {
        let k = EventKind::GlitchMarker;
        let a = clean_detail(k, Some(r#"{"symptom":"audio","zoom_running":1,"source":"hotkey"}"#));
        assert_eq!(a, clean_detail(k, Some(r#"{"zoom_running":1,"source":"hotkey","symptom":"audio"}"#)), "입력 키 순서와 무관");
        assert!(a.contains("\"symptom\":\"audio\"") && a.contains("\"zoom_running\":1") && a.contains("\"source\":\"hotkey\""), "{a}");
        let got = clean_detail(k, Some(r#"{"symptom":"C:\\Users\\canary\\memo.txt","path":"x","source":"button","zoom_running":0}"#));
        assert!(!got.contains("canary") && !got.contains("path") && got.contains("\"source\":\"button\""), "{got}");
        assert_eq!(clean_detail(k, Some("not json")), "");
        assert_eq!(clean_detail(k, Some(r#"["symptom"]"#)), "");
        assert_eq!(clean_detail(k, None), "");
        assert_eq!(clean_detail(k, Some(r#"{"symptom":"한글메모"}"#)), "", "식별자 모양이 아닌 값은 뺀다");
    }

    #[test]
    fn lines_have_every_column_and_crlf() {
        let s = sample_line(&SampleRow { ts_ms: 5, commit_used_bytes: 1, commit_limit_bytes: 4, ..Default::default() }, Some(0));
        assert!(s.ends_with("\r\n"));
        assert_eq!(s.trim_end().split(',').count(), COLUMNS.len());
        assert!(s.starts_with("sample,5,1970-01-01T00:00:00.005Z,1970-01-01 00:00:00,1,4,0.25,"));
        let e = event_line(
            &EventRow { ts_ms: 7, kind: EventKind::GlitchMarker, level: "info".into(), actor: "user".into(), detail: r#"{"symptom":"audio"}"#.into() },
            None,
        );
        assert!(e.ends_with(",glitch_marker,info,user,\"{\"\"symptom\"\":\"\"audio\"\"}\"\r\n"), "{e}");
        assert_eq!(header().trim_end().split(',').count(), COLUMNS.len());
    }
}
