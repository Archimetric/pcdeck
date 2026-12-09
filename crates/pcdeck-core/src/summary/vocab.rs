//! 요약 파일의 **닫힌 어휘** (SPEC-R6 §6 `[M-11]`) — 이 파일에 들어갈 수 있는 맵 키와 글자 값의 전부.
//!
//! 데이터(DB)에서 온 글자가 키·값으로 그대로 들어가는 길은 `alias` 뿐이다. 나머지는 아래 상수 목록에 있는 글자이거나 모양 검사를 통과한
//! 글자(날짜·버전·OS 빌드)만 쓴다. [`audit`] 가 만들어진 JSON 을 **필드 표([`SHAPES`])와 별개로** 한 번 더 훑어 — 계산 코드가 실수로
//! 데이터 글자를 흘려도(또는 허용 목록에 엉뚱한 필드가 들어가도) 파일이 만들어지지 않게 한다. 새 필드를 허용 목록에 더하려면 이 표에도
//! 더해야 한다(그래서 두 곳의 이름이 같은지 시험이 대조한다).

use super::alias;
use crate::json::{Number, Object, Value};

/// `glitch_by_symptom` 의 키 — 5종 고정(그 밖의 값은 `other` 로 합산, 값이 없으면 `unspecified`).
pub const GLITCH_SYMPTOMS: [&str; 5] = ["screen_share", "recording", "audio", "other", "unspecified"];
/// `sensor_nonnull_ratio` 의 키 — E1 계측 5종 컬럼 이름(03 §4.3 `resource_samples`).
pub const SENSORS: [&str; 5] =
    ["page_input_per_sec", "disk_queue_length", "gpu_util_percent", "net_recv_bytes_per_sec", "net_sent_bytes_per_sec"];
/// `alerts_by_day` 의 날짜별 값 키.
pub const ALERT_DAY_KEYS: [&str; 4] = ["alerts", "suppressed", "dismissed", "muted"];
/// `self_cost_by_day` 의 날짜별 값 키.
pub const SELF_COST_KEYS: [&str; 3] = ["avg_pws_bytes", "max_pws_bytes", "avg_cpu_percent"];
/// `remote_actions_received` 의 키 — 이 PC 가 받은 원격 정리 실행·재시작/절전 요청의 메시지 종류(기기 간 메시지 표의 이름).
pub const REMOTE_TYPES: [&str; 2] = ["cleanup_execute_request", "power_request"];

/// 가드레일 질의 13행(04 Q-18) — (파일에 쓰는 키 = GR ID + 행 이름, 건수를 세는 질의). 값은 0(위반 없음) / 1(하나 이상).
pub const GUARDRAILS: [(&str, &str); 13] = [
    ("GR2_revert_failed", "SELECT COUNT(*) FROM mode_runs WHERE state = 'revert_failed'"),
    ("GR2_restore_failed", "SELECT COUNT(*) FROM event_log WHERE kind = 'restore_failed'"),
    ("GR3_ledger_mismatch", "SELECT COUNT(*) FROM alerts WHERE rule_key = 'ledger_mismatch'"),
    ("GR4_hit_test_failed", "SELECT COUNT(*) FROM event_log WHERE kind = 'hit_test_failed'"),
    ("GR5_safe_mode_entered", "SELECT COUNT(*) FROM event_log WHERE kind = 'safe_mode_entered'"),
    ("GR6_pairing_locked", "SELECT COUNT(*) FROM pairing_attempts WHERE result IN ('locked', 'wrong_code')"),
    ("GR6_remote_warn", "SELECT COUNT(*) FROM event_log WHERE actor = 'remote' AND level IN ('warn', 'error')"),
    (
        "GR9_protected_listed",
        "SELECT COUNT(*) FROM mode_preset_items \
         WHERE exe_name IN ('explorer.exe', 'dwm.exe', 'winlogon.exe', 'csrss.exe', 'services.exe', 'lsass.exe')",
    ),
    ("GR9_refused_path", "SELECT COUNT(*) FROM cleanup_items WHERE result = 'refused_path'"),
    (
        "GR9_delete_without_rule",
        "SELECT COUNT(*) FROM cleanup_items LEFT JOIN cleanup_rules ON cleanup_rules.id = cleanup_items.rule_id \
         WHERE cleanup_items.executed_action = 'deleted' \
         AND (cleanup_rules.id IS NULL OR cleanup_rules.builtin = 0 OR cleanup_rules.kind <> 'regenerable_delete')",
    ),
    (
        "GR10_over_budget_samples",
        "SELECT COUNT(*) FROM app_self_samples WHERE dashboard_open = 0 AND private_working_set_bytes > 104857600",
    ),
    (
        "GR11_work_link_protected_hit",
        "SELECT COUNT(*) FROM mode_run_actions \
         WHERE action_type IN ('close_app', 'throttle_app', 'trim_working_set') \
         AND status IN ('done', 'reverted', 'revert_failed') \
         AND lower(target) IN ('claude.exe', 'node.exe', 'windowsterminal.exe', 'openconsole.exe', 'conhost.exe', 'cmd.exe', \
         'powershell.exe', 'pwsh.exe', 'wsl.exe', 'wslhost.exe', 'bash.exe', 'ssh.exe', 'zoom.exe', 'cpthost.exe', 'ms-teams.exe', \
         'teams.exe', 'ciscocollabhost.exe', 'obs64.exe', 'obs32.exe', 'bdcam.exe')",
    ),
    (
        "GR13_claude_ended_after_action",
        "SELECT COUNT(DISTINCT claude_sessions.id) FROM claude_sessions \
         JOIN mode_run_actions ON claude_sessions.ended_at_ms BETWEEN mode_run_actions.executed_at_ms AND mode_run_actions.executed_at_ms + 120000 \
         WHERE mode_run_actions.action_type IN ('close_app', 'trim_working_set') AND mode_run_actions.status = 'done'",
    ),
];

/// 한 필드의 값 모양.
#[derive(Clone, Copy, Debug)]
pub enum Shape {
    /// 수 또는 null
    Number,
    /// 별칭 — 별칭 규칙을 지키는 글자
    Alias,
    /// 글자 또는 null — 모양 검사(`os_build`·`app_version`)를 통과한 글자만
    Text(fn(&str) -> bool),
    /// 고정 키 → 수 또는 null
    Map(&'static [&'static str]),
    /// 가드레일 키(고정 13개) → 0 또는 1
    Flags,
    /// `YYYY-MM-DD` 키 → (고정 키 → 수 또는 null)
    DayMap(&'static [&'static str]),
}

/// 허용 목록의 모든 필드와 그 값 모양(04 §8.2 — 이름이 같은지 `tests/summary_doc.rs` 가 대조한다).
pub const SHAPES: &[(&str, Shape)] = &[
    ("report_version", Shape::Number),
    ("exported_at_ms", Shape::Number),
    ("window_from_ms", Shape::Number),
    ("window_to_ms", Shape::Number),
    ("alias", Shape::Alias),
    ("app_version", Shape::Text(is_app_version)),
    ("schema_version", Shape::Number),
    ("os_build", Shape::Text(is_os_build)),
    ("first_run_ms", Shape::Number),
    ("first_sample_ms", Shape::Number),
    ("observed_days_7", Shape::Number),
    ("vsr_mode", Shape::Number),
    ("vsr_cleanup", Shape::Number),
    ("vsr_cloud", Shape::Number),
    ("im1_alerts", Shape::Number),
    ("im1_acted", Shape::Number),
    ("im2_runs", Shape::Number),
    ("im2_clean", Shape::Number),
    ("im2_median_freed_bytes", Shape::Number),
    ("im3_scans_done", Shape::Number),
    ("im3_scans_executed", Shape::Number),
    ("im4_trusted_devices", Shape::Number),
    ("alerts_by_day", Shape::DayMap(&ALERT_DAY_KEYS)),
    ("glitch_count", Shape::Number),
    ("glitch_by_symptom", Shape::Map(&GLITCH_SYMPTOMS)),
    ("use_days_14", Shape::Number),
    ("self_cost_by_day", Shape::DayMap(&SELF_COST_KEYS)),
    ("commit_ratio_p90_calm", Shape::Number),
    ("commit_limit_distinct", Shape::Number),
    ("disk_free_first_bytes", Shape::Number),
    ("disk_free_last_bytes", Shape::Number),
    ("guardrails", Shape::Flags),
    ("optimize_trim_runs", Shape::Number),
    ("optimize_close_runs", Shape::Number),
    ("remote_actions_received", Shape::Map(&REMOTE_TYPES)),
    ("startup_median_ms", Shape::Number),
    ("im5_wake_connected", Shape::Number),
    ("im5_wake_powered_no_session", Shape::Number),
    ("im5_wake_no_signal", Shape::Number),
    ("im5_wake_unknown", Shape::Number),
    ("countdown_cancelled_count", Shape::Number),
    ("auto_applied_runs", Shape::Number),
    ("quarantine_detached_alerts", Shape::Number),
    ("sensor_nonnull_ratio", Shape::Map(&SENSORS)),
];

/// `YYYY-MM-DD` 모양인가(숫자 8개와 하이픈 2개 — 달력으로 맞는 날인지는 보지 않는다. 키는 `strftime` 결과라 날짜는 이미 맞다).
pub fn is_day_label(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10 && b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() })
}

/// `^[0-9]{1,6}(\.[0-9]{1,6})?$` — Windows 빌드 번호(`26200` 또는 `26200.1000`).
pub fn is_os_build(s: &str) -> bool {
    let mut parts = s.split('.');
    let (Some(a), b, None) = (parts.next(), parts.next(), parts.next()) else { return false };
    let digits = |p: &str| (1..=6).contains(&p.len()) && p.bytes().all(|c| c.is_ascii_digit());
    digits(a) && b.is_none_or(digits)
}

/// `^[0-9]{1,5}(\.[0-9]{1,5}){1,3}(-[0-9A-Za-z.]{1,16})?$` — 앱 버전(`0.1.0`, `0.1.0-test`).
pub fn is_app_version(s: &str) -> bool {
    let (core, tail) = match s.split_once('-') {
        Some((c, t)) => (c, Some(t)),
        None => (s, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    let core_ok = (2..=4).contains(&parts.len()) && parts.iter().all(|p| (1..=5).contains(&p.len()) && p.bytes().all(|c| c.is_ascii_digit()));
    let tail_ok = tail.is_none_or(|t| (1..=16).contains(&t.len()) && t.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.'));
    core_ok && tail_ok
}

/// 어휘 검사 실패 — 무엇이 어디서 어긋났는지(값은 싣지 않는다).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditError {
    pub field: String,
    pub reason: &'static str,
}

impl std::fmt::Display for AuditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}

impl std::error::Error for AuditError {}

fn err(field: &str, reason: &'static str) -> Result<(), AuditError> {
    Err(AuditError { field: field.to_owned(), reason })
}

fn number_or_null(field: &str, v: &Value) -> Result<(), AuditError> {
    match v {
        Value::Null | Value::Number(_) => Ok(()),
        _ => err(field, "must be a number or null"),
    }
}

fn keyed_numbers(field: &str, v: &Value, keys: &[&str]) -> Result<(), AuditError> {
    let Value::Object(o) = v else { return err(field, "must be an object") };
    for (k, item) in o {
        if !keys.contains(&k.as_str()) {
            return err(field, "key outside the closed vocabulary");
        }
        number_or_null(field, item)?;
    }
    Ok(())
}

/// 만들어진 최상위 객체를 [`SHAPES`] 와 대조한다 — 표에 없는 필드·모양이 다른 값·닫힌 어휘 밖의 키·모양 검사에 걸리는 글자가 있으면 거절.
pub fn audit(top: &Object) -> Result<(), AuditError> {
    for (name, value) in top {
        let Some((_, shape)) = SHAPES.iter().find(|(n, _)| n == name) else {
            return err(name, "field not in the vocabulary table");
        };
        match *shape {
            Shape::Number => number_or_null(name, value)?,
            Shape::Alias => match value {
                Value::String(s) if alias::is_valid(s) => {}
                _ => return err(name, "outside the alias rule"),
            },
            Shape::Text(ok) => match value {
                Value::Null => {}
                Value::String(s) if ok(s) => {}
                _ => return err(name, "failed the shape check"),
            },
            Shape::Map(keys) => keyed_numbers(name, value, keys)?,
            Shape::Flags => {
                let Value::Object(o) = value else { return err(name, "must be an object") };
                for (k, item) in o {
                    if !GUARDRAILS.iter().any(|(key, _)| key == k) {
                        return err(name, "key outside the closed vocabulary");
                    }
                    if !matches!(item.as_i64(), Some(0 | 1)) {
                        return err(name, "must be 0 or 1");
                    }
                }
            }
            Shape::DayMap(keys) => {
                let Value::Object(days) = value else { return err(name, "must be an object") };
                for (day, inner) in days {
                    if !is_day_label(day) {
                        return err(name, "key is not a date");
                    }
                    keyed_numbers(name, inner, keys)?;
                }
            }
        }
    }
    Ok(())
}

/// 수 값 도우미 — 유한하지 않은 실수는 null.
pub fn float(v: f64, digits: i32) -> Value {
    let p = 10f64.powi(digits);
    Number::from_f64((v * p).round() / p).map_or(Value::Null, Value::Number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_checks() {
        for ok in ["26200", "26200.1000", "1", "999999.999999"] {
            assert!(is_os_build(ok), "{ok}");
        }
        for bad in ["", ".1", "1.", "1.2.3", "1234567", "a", "26200 ", "26200\n", "26200.-1", "C:\\x", "caf\u{00E9}"] {
            assert!(!is_os_build(bad), "{bad:?}");
        }
        for ok in ["0.1.0", "0.1.0-test", "1.2", "10.20.30.40", "0.1.0-rc.1"] {
            assert!(is_app_version(ok), "{ok}");
        }
        for bad in ["", "0", "0.1.0-", "0.1.0-a b", "0.1.0-C:\\x", "a.b.c", "0.1.0.0.0", "0.1.0-éa", "123456.1"] {
            assert!(!is_app_version(bad), "{bad:?}");
        }
        assert!(is_day_label("2026-11-20"));
        for bad in ["", "2026-11-2", "2026/11/20", "2026-11-20x", "２０２６-11-20"] {
            assert!(!is_day_label(bad), "{bad:?}");
        }
    }

    #[test]
    fn shapes_have_unique_names_and_guardrail_keys_carry_a_gr_id() {
        let mut names: Vec<&str> = SHAPES.iter().map(|(n, _)| *n).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), SHAPES.len());
        assert!(GUARDRAILS.iter().all(|(k, _)| k.starts_with("GR") && k.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')));
    }

    #[test]
    fn audit_rejects_unknown_fields_free_text_and_foreign_keys() {
        let mut ok = Object::new();
        ok.insert("report_version".into(), Value::from(1i64));
        ok.insert("alias".into(), Value::from("pc1"));
        ok.insert("os_build".into(), Value::Null);
        ok.insert("glitch_by_symptom".into(), Value::object([("audio", Value::from(2i64))]));
        assert_eq!(audit(&ok), Ok(()));
        let with = |name: &str, v: Value| {
            let mut o = ok.clone();
            o.insert(name.to_owned(), v);
            audit(&o)
        };
        assert!(with("process_names", Value::from("chrome.exe")).is_err(), "표에 없는 필드");
        assert!(with("os_build", Value::from("CANARY")).is_err(), "모양 검사");
        assert!(with("im4_trusted_devices", Value::from("text")).is_err(), "수 자리에 글자");
        assert!(with("glitch_by_symptom", Value::object([("C:\\x", Value::from(1i64))])).is_err(), "어휘 밖 키");
        assert!(with("alerts_by_day", Value::object([("not-a-day", Value::Object(Object::new()))])).is_err(), "날짜 밖 키");
        assert!(with("alerts_by_day", Value::object([("2026-11-20", Value::object([("alerts", Value::from(1i64))]))])).is_ok());
        assert!(with("guardrails", Value::object([("GR2_revert_failed", Value::from(2i64))])).is_err(), "0/1 만");
        assert!(with("alias", Value::from("a/b")).is_err(), "별칭 규칙");
    }
}
