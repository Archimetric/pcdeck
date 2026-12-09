//! R6 S2 — AC-40(03 §8): 프로세스 이름·폴더 이름·메모·곡 제목·세션 이름·기기 이름·주소·MAC 자리에 고유 카나리를 심은 시험 DB 로 요약을 만들면 파일 전체에서
//! 카나리가 0건이고 필드 이름은 허용 목록(04 §8.2)과 같다. 거기에 더해 값 계산이 04 의 질의대로 실제 스키마에서 도는지, 이 PC 가 아닌 기기 행의 `os_build` 를
//! 읽지 않는지, 읽기 전용인지. (음성 대조군 — 허용 목록에 카나리 필드를 넣은 표 — 은 표를 주입하는 입구가 시험 안에만 있어야 해서 `src/summary/tests.rs`.)
//!
//! 이 파일은 AC-48(`event_log_vocab.rs`)이 소스 전수를 훑는 `src/` 밖이라 **규칙 밖 행**(깨진 JSON·어휘 밖 글자·`subject` 카나리)을 `event_log` 에 직접 넣는다
//! (`history_export.rs` 와 같은 방식 — 시험 DB 에만). 시험 DB 는 `%TEMP%\pcdeck-core-tests\…`(끝나면 정리 — R-018).

mod common;

use pcdeck_core::json::{self, Value};
use pcdeck_core::summary::alias::Alias;
use pcdeck_core::summary::fields::{self, FIELDS};
use pcdeck_core::summary::{build, vocab};
use rusqlite::{Connection, params};

const NOW: i64 = 1_795_134_600_000; // 2026-11-20 00:30 UTC
const MIN: i64 = 60_000;
const DAY: i64 = 86_400_000;

fn exec(c: &Connection, sql: &str, p: impl rusqlite::Params) {
    c.execute(sql, p).unwrap_or_else(|e| panic!("{e}: {sql}"));
}

/// 모든 글자 칸에 고유 카나리를 심고, 값 계산이 읽는 표에는 알려진 행을 넣는다(창 = NOW 앞 7일).
fn seed(c: &Connection) {
    c.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    // ---- 카나리: 프로세스 이름·폴더 이름·메모·곡 제목·세션 이름·기기 이름·주소·MAC ----
    exec(c, "INSERT INTO process_snapshots (ts_ms, exe_name, process_count) VALUES (?1, 'CANARY-PROC.exe', 3)", params![NOW - MIN]);
    exec(c, "INSERT INTO mode_presets (name, kind, created_at_ms, updated_at_ms) VALUES ('CANARY-PRESET', 'custom', 1, 1)", []);
    exec(c, "INSERT INTO mode_preset_items (preset_id, seq, item_type, exe_name, display_name, exe_path) VALUES (1, 1, 'close_app', 'CANARY-ITEM.exe', 'CANARY-DISPLAY', 'C:\\CANARY-EXEPATH\\a.exe')", []);
    exec(c, "INSERT INTO cleanup_scans (started_at_ms, finished_at_ms, scope, root_path, status) VALUES (?1, ?1, 'folder', 'D:\\CANARY-FOLDER', 'done')", params![NOW - DAY]);
    exec(
        c,
        "INSERT INTO cleanup_items (scan_id, path, category, size_bytes, proposed_action, executed_action, executed_at_ms, result) \
         VALUES (1, 'C:\\Users\\CANARY-USER\\CANARY-FOLDER\\x.tmp', 'regenerable', 2147483648, 'delete_regenerable', 'deleted', ?1, 'ok')",
        params![NOW - DAY],
    );
    exec(c, "INSERT INTO quarantine_ledger (original_path, quarantine_path, is_directory, size_bytes, same_volume, state, moved_at_ms) VALUES ('C:\\CANARY-ORIG', 'D:\\CANARY-Q', 0, 5, 0, 'verified', ?1)", params![NOW - DAY]);
    exec(c, "INSERT INTO widget_notes (body, created_at_ms, updated_at_ms) VALUES ('CANARY-MEMO 비밀번호는 카나리', ?1, ?1)", params![NOW - MIN]);
    exec(c, "INSERT INTO widget_timers (label, duration_ms, started_at_ms, ends_at_ms, state) VALUES ('CANARY-TIMER', 1, 1, 2, 'done')", []);
    exec(c, "INSERT INTO claude_sessions (session_id, cwd_label, session_name, status, first_seen_at_ms, last_seen_at_ms) VALUES ('CANARY-SID', 'CANARY-CWD', 'CANARY-SESSION', 'idle', 1, 2)", []);
    exec(c, "INSERT INTO cloud_roots (provider_key, display_name, root_path, sync_root_id, detected_at_ms, last_seen_at_ms) VALUES ('other', 'CANARY-CLOUD', 'C:\\CANARY-CLOUD', 'CANARY-SYNC', 1, 1)", []);
    exec(c, "INSERT INTO cloud_actions (cloud_root_id, action_type, target_path, requested_at_ms, verified_freed_bytes, verified_at_ms, result) VALUES (1, 'set_online_only', 'C:\\CANARY-CLOUD\\a', ?1, 2147483648, ?1, 'verified')", params![NOW - DAY]);
    exec(c, "INSERT INTO pairing_attempts (role, started_at_ms, expires_at_ms, peer_label, peer_address, result) VALUES ('host', ?1, ?1, 'CANARY-PEERLABEL', '10.9.9.9:CANARY', 'wrong_code')", params![NOW - DAY]);
    exec(c, "INSERT INTO settings (setting_key, value, updated_at_ms, consumer) VALUES ('CANARY-KEY', 'CANARY-SETTING', 1, 'x')", []);
    // 기기: 이 PC(os_build 정상 값) + 연결된 상대(이름·주소·MAC·os_build 에 카나리) + 해제된 상대
    exec(c, "INSERT INTO devices (device_id, display_name, is_self, public_key, trust_state, os_build) VALUES ('selfdev', 'CANARY-SELFNAME', 1, x'01', 'self', '26200.1000')", []);
    exec(
        c,
        "INSERT INTO devices (device_id, display_name, is_self, public_key, trust_state, os_build, last_address, manual_address, mac_addresses_json, app_version) \
         VALUES ('peerdev', 'CANARY-DEVNAME', 0, x'02', 'trusted', 'CANARY-PEER-OSBUILD', '10.1.2.3:CANARY-ADDR', 'CANARY-MANUAL.example', '[\"CANARY-MAC\"]', 'CANARY-PEERVER')",
        [],
    );
    exec(c, "INSERT INTO devices (device_id, display_name, is_self, public_key, trust_state, os_build) VALUES ('revdev', 'CANARY-REVOKED', 0, x'03', 'revoked', '26100')", []);
    exec(c, "INSERT INTO alerts (rule_key, severity, message, created_at_ms) VALUES ('proc_started:CANARY.exe', 'info', 'CANARY-ALERT-MSG', ?1)", params![NOW - MIN]);

    // ---- 값 계산이 읽는 행(알려진 값) ----
    // 표본 200개(10분 간격, 약 33시간): 커밋 한도 2종, 계측 한 칸은 절반만 값, 디스크 여유는 처음 9000 → 끝 8000
    for i in 0..200i64 {
        let ts = NOW - 3 * DAY + i * 10 * MIN;
        let limit = if i < 100 { 1000 } else { 2000 };
        let disk = if i == 0 { 9000 } else if i == 199 { 8000 } else { 8500 };
        let page_input: Option<f64> = (i % 2 == 0).then_some(1.5);
        exec(
            c,
            "INSERT INTO resource_samples (ts_ms, commit_used_bytes, commit_limit_bytes, avail_phys_bytes, total_phys_bytes, disk_free_bytes, \
             disk_total_bytes, page_input_per_sec) VALUES (?1, 500, ?2, 4000, 16000, ?3, 10000, ?4)",
            params![ts, limit, disk, page_input],
        );
    }
    exec(c, "INSERT INTO resource_samples (ts_ms, commit_used_bytes, commit_limit_bytes, avail_phys_bytes, total_phys_bytes, disk_free_bytes) VALUES (?1, 1, 1, 1, 1, 1)", params![NOW - 9 * DAY]); // 창 밖
    // 모드 실행: ① 효과 1 GiB 의 정상 실행 ② 실패 1건 ③ 원격 ④ 자동 실행 ⑤ 일괄 최적화 ①×2·②×1
    exec(c, "INSERT INTO mode_runs (preset_id, preset_name, trigger_source, state, started_at_ms, applied_at_ms, commit_before_bytes, commit_after_bytes) VALUES (1, 'CANARY-MODE', 'manual', 'active', ?1, ?1, 2147483648, 1073741824)", params![NOW - 2 * DAY]);
    exec(c, "INSERT INTO mode_runs (preset_id, preset_name, trigger_source, state, started_at_ms, applied_at_ms, failed_count, commit_before_bytes, commit_after_bytes) VALUES (1, 'CANARY-MODE2', 'manual', 'reverted', ?1, ?1, 1, 100, 90)", params![NOW - 2 * DAY + MIN]);
    exec(c, "INSERT INTO mode_runs (preset_id, preset_name, trigger_source, state, started_at_ms) VALUES (1, 'CANARY-MODE3', 'remote', 'active', ?1)", params![NOW - DAY]);
    exec(c, "INSERT INTO mode_runs (preset_id, preset_name, trigger_source, auto_applied, state, started_at_ms) VALUES (1, 'CANARY-MODE4', 'auto', 1, 'active', ?1)", params![NOW - DAY]);
    exec(c, "INSERT INTO mode_presets (name, kind, created_at_ms, updated_at_ms) VALUES ('CANARY-OPT', 'optimize', 1, 1)", []);
    for (state, n) in [("completed", 2), ("active", 1)] {
        for k in 0..n {
            exec(c, "INSERT INTO mode_runs (preset_id, preset_name, trigger_source, state, started_at_ms) VALUES (2, 'CANARY-OPT', 'manual', ?1, ?2)", params![state, NOW - 5 * MIN + k]);
        }
    }
    exec(c, "INSERT INTO mode_run_actions (run_id, seq, action_type, target, before_state_json, status) VALUES (1, 1, 'close_app', 'CANARY-TARGET.exe', '{}', 'done')", []);
    // 알림: 압박 알림 2건(한 건은 실행으로 이어짐) + 보관함 분리 알림 1건
    exec(c, "INSERT INTO alerts (rule_key, severity, message, state, created_at_ms, suppressed_count, acted_run_id) VALUES ('pressure_commit', 'warn', 'm', 'acted', ?1, 2, 1)", params![NOW - 2 * DAY]);
    exec(c, "INSERT INTO alerts (rule_key, severity, message, state, created_at_ms, muted_until_ms) VALUES ('pressure_commit', 'warn', 'm', 'dismissed', ?1, ?2)", params![NOW - 2 * DAY + MIN, NOW + DAY]);
    exec(c, "INSERT INTO alerts (rule_key, severity, message, created_at_ms) VALUES ('quarantine_volume_detached', 'info', 'm', ?1)", params![NOW - DAY]);
    // 자기 메모리 표본 3개
    for (i, pws) in [100_000_000i64, 120_000_000, 110_000_000].into_iter().enumerate() {
        exec(c, "INSERT INTO app_self_samples (ts_ms, core_private_bytes, child_private_bytes, total_private_bytes, private_working_set_bytes, cpu_percent, uptime_ms, dashboard_open, app_version) VALUES (?1, 1, 1, 2, ?2, 0.5, 700000, 0, '0.1.0')", params![NOW - DAY + i as i64 * MIN, pws]);
    }
    // 사건: 끊김 표시(증상 어휘 4 + 어휘 밖 1 + 증상 없음 1 + 깨진 JSON 1, 창 밖 1) · 원격 요청 · 깨우기 · 카운트다운 취소 · 시작 시간 · 첫 실행 · 복원 실패
    let ev = |ts: i64, kind: &str, actor: &str, detail: Option<&str>, subject: Option<&str>| {
        exec(c, "INSERT INTO event_log (ts_ms, level, kind, actor, subject, detail_json) VALUES (?1, 'info', ?2, ?3, ?4, ?5)", params![ts, kind, actor, subject, detail]);
    };
    for (i, s) in ["audio", "audio", "screen_share", "recording", "C:\\Users\\CANARY-SYMPTOM\\a.txt"].into_iter().enumerate() {
        ev(NOW - DAY + i as i64 * 20 * MIN, "glitch_marker", "user", Some(&format!("{{\"symptom\":{},\"source\":\"button\"}}", json::to_string(&Value::from(s)))), Some("CANARY-SONG"));
    }
    ev(NOW - DAY + 200 * MIN, "glitch_marker", "user", Some("{\"source\":\"hotkey\"}"), None);
    ev(NOW - DAY + 220 * MIN, "glitch_marker", "user", Some("not json CANARY-BROKEN"), None);
    ev(NOW - 9 * DAY, "glitch_marker", "user", Some("{\"symptom\":\"audio\"}"), None);
    for (ty, n) in [("cleanup_execute_request", 1), ("power_request", 2), ("CANARY-TYPE", 3)] {
        for _ in 0..n {
            ev(NOW - DAY, "remote_request", "remote", Some(&format!("{{\"type\":\"{ty}\",\"result\":\"ok\"}}")), Some("device:CANARY-REQ"));
        }
    }
    for (o, n) in [("connected", 2), ("no_signal", 1), ("CANARY-OUTCOME", 1)] {
        for _ in 0..n {
            ev(NOW - DAY, "wake_result", "user", Some(&format!("{{\"route\":\"direct\",\"outcome\":\"{o}\"}}")), Some("device:CANARY-TARGET"));
        }
    }
    ev(NOW - DAY, "countdown_cancelled", "user", Some("{\"preset_kind\":\"class\",\"trigger_source\":\"auto\"}"), None);
    for ms in [1000, 2000, 3000] {
        ev(NOW - 30 * DAY, "startup_timing", "system", Some(&format!("{{\"startup_ms\":{ms},\"stage\":\"bar_first_paint\"}}")), None);
    }
    ev(NOW - 5 * DAY, "first_run", "system", Some("{\"app_version\":\"0.1.0\",\"os_build\":\"CANARY-FIRSTRUN\"}"), None);
    ev(NOW - 2 * DAY, "restore_failed", "user", Some("{\"ledger_id\":1,\"reason\":\"CANARY-REASON\"}"), None);
    c.execute_batch("PRAGMA foreign_keys = ON").unwrap();
    // 앱 버전 칸에 이상한 글자를 넣어 본다 — 모양 검사에 걸려 null 이어야 한다
    exec(c, "UPDATE schema_meta SET app_version = 'CANARY-APPVER' WHERE id = 1", []);
}

fn parse(text: &str) -> Value {
    json::parse(text).unwrap_or_else(|e| panic!("요약이 JSON 이 아니다: {e:?}"))
}

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or_else(|| panic!("필드 {k} 없음"))
}

fn int(v: &Value, k: &str) -> i64 {
    get(v, k).as_i64().unwrap_or_else(|| panic!("{k} 가 정수가 아니다: {:?}", get(v, k)))
}

fn alias(s: &str) -> Alias {
    Alias::parse(s).unwrap()
}

#[test]
fn ac40_no_canary_value_reaches_the_file() {
    let db = common::open_test_db("summary-ac40");
    seed(db.conn());
    let report = build(db.conn(), &alias("pc1"), NOW).unwrap();
    let text = report.text();
    let lower = text.to_lowercase();
    assert!(!lower.contains("canary") && !text.contains("카나리"), "카나리가 파일에 있다:\n{text}");
    // 파일의 모든 키는 허용 목록 이름이거나 닫힌 어휘다 — 글자 값은 alias 하나(나머지 글자 값은 버전·OS 빌드 모양 검사를 통과한 것)
    let v = parse(text);
    let top = v.as_object().unwrap();
    let allowed = fields::names(FIELDS);
    for k in top.keys() {
        assert!(allowed.contains(&k.as_str()), "허용 목록에 없는 필드 {k}");
    }
    assert_eq!(top.len(), allowed.len(), "허용 목록의 필드가 전부 있다(근거 없음 = null)");
    fn strings(v: &Value, path: &str, out: &mut Vec<(String, String)>) {
        match v {
            Value::String(s) => out.push((path.to_owned(), s.clone())),
            Value::Array(a) => a.iter().for_each(|x| strings(x, path, out)),
            Value::Object(o) => o.iter().for_each(|(k, x)| strings(x, &format!("{path}.{k}"), out)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    strings(&v, "", &mut found);
    for (path, s) in &found {
        assert!(matches!(path.as_str(), ".alias" | ".os_build" | ".app_version"), "글자 값이 허용된 자리 밖에 있다: {path} = {s}");
    }
    assert_eq!(get(&v, "alias").as_str(), Some("pc1"));
    // 이 PC 행의 os_build 는 모양이 맞아 그대로, 상대 행의 카나리는 읽지 않았다
    assert_eq!(get(&v, "os_build").as_str(), Some("26200.1000"));
    assert!(get(&v, "app_version").is_null(), "이상한 앱 버전 글자는 null");
    // 닫힌 어휘: 맵 키 전수 — 표의 어휘 밖 키가 하나도 없다(audit 와 같은 결론을 시험이 따로 낸다)
    let keys = |k: &str| -> Vec<String> { get(&v, k).as_object().unwrap().keys().cloned().collect() };
    assert!(keys("glitch_by_symptom").iter().all(|k| vocab::GLITCH_SYMPTOMS.contains(&k.as_str())));
    assert!(keys("remote_actions_received").iter().all(|k| vocab::REMOTE_TYPES.contains(&k.as_str())));
    assert!(keys("sensor_nonnull_ratio").iter().all(|k| vocab::SENSORS.contains(&k.as_str())));
    assert!(keys("guardrails").iter().all(|k| vocab::GUARDRAILS.iter().any(|(g, _)| g == k)));
    assert!(keys("alerts_by_day").iter().chain(keys("self_cost_by_day").iter()).all(|k| vocab::is_day_label(k)));
}

#[test]
fn peer_device_os_build_is_never_read() {
    let db = common::open_test_db("summary-peer-osbuild");
    seed(db.conn());
    // 이 PC 행이 없으면 null — 상대 행(os_build 가 모양에 맞는 값이어도)으로 대신하지 않는다
    exec(db.conn(), "DELETE FROM devices WHERE is_self = 1", []);
    exec(db.conn(), "UPDATE devices SET os_build = '19045' WHERE device_id = 'peerdev'", []);
    let v = parse(build(db.conn(), &alias("pc1"), NOW).unwrap().text());
    assert!(get(&v, "os_build").is_null());
    // 이 PC 행의 글자가 모양에 안 맞으면 null
    exec(db.conn(), "INSERT INTO devices (device_id, display_name, is_self, public_key, trust_state, os_build) VALUES ('s2', 'x', 1, x'09', 'self', 'CANARY-SELF-OS')", []);
    let v = parse(build(db.conn(), &alias("pc1"), NOW).unwrap().text());
    assert!(get(&v, "os_build").is_null());
}

#[test]
fn values_follow_the_04_queries_on_the_real_schema() {
    let db = common::open_test_db("summary-values");
    seed(db.conn());
    let v = parse(build(db.conn(), &alias("내 PC"), NOW).unwrap().text());
    assert_eq!(get(&v, "alias").as_str(), Some("내 PC"));
    assert_eq!((int(&v, "report_version"), int(&v, "exported_at_ms")), (1, NOW));
    assert_eq!((int(&v, "window_from_ms"), int(&v, "window_to_ms")), (NOW - 7 * DAY, NOW));
    let schema: i64 = db.conn().query_row("SELECT schema_version FROM schema_meta WHERE id = 1", [], |r| r.get(0)).unwrap();
    assert_eq!(int(&v, "schema_version"), schema);
    // 설치·관측
    assert_eq!(int(&v, "first_run_ms"), NOW - 5 * DAY);
    assert_eq!(int(&v, "first_sample_ms"), NOW - 9 * DAY, "창 밖 표본까지 — 가장 이른 표본");
    assert!((1..=3).contains(&int(&v, "observed_days_7")));
    // VSR: 모드 1(1 GiB 회수), 정리 1(2 GiB 직접 삭제), 클라우드 1
    assert_eq!((int(&v, "vsr_mode"), int(&v, "vsr_cleanup"), int(&v, "vsr_cloud")), (1, 1, 1));
    assert_eq!(int(&v, "im1_alerts"), 2);
    assert!(get(&v, "im1_acted").is_null(), "alerts.acted_run_id 를 쓰는 기능이 없다 — 0 이 아니라 null");
    // 창 안 모드 실행 = 4 + 일괄 최적화 3, 깨끗한 완결 = active/reverted 이고 실패 0: ①(1) + ③(원격 — 상태 active, 실패 0) + ④ + 최적화 ②(1)
    assert_eq!(int(&v, "im2_runs"), 7);
    assert_eq!(int(&v, "im2_clean"), 4);
    assert_eq!(int(&v, "im2_median_freed_bytes"), 536_870_917, "회수량 1 GiB 와 10 B 의 중앙값");
    assert_eq!((int(&v, "im3_scans_done"), int(&v, "im3_scans_executed")), (1, 1));
    assert_eq!(int(&v, "im4_trusted_devices"), 1);
    // 알림 날짜별: 이틀 전 압박 알림 2건(억제 2, 해제 1) — 날짜 키는 현지 날짜 글자
    let days = get(&v, "alerts_by_day").as_object().unwrap();
    assert_eq!(days.values().map(|d| int(d, "alerts")).sum::<i64>(), 2);
    assert_eq!(days.values().map(|d| int(d, "suppressed")).sum::<i64>(), 2);
    assert_eq!(days.values().map(|d| int(d, "dismissed")).sum::<i64>(), 1);
    assert!(days.values().all(|d| get(d, "muted").is_null()), "음소거를 쓰는 기능이 없다 — null");
    assert!(days.keys().all(|k| vocab::is_day_label(k)));
    // 끊김 표시: 창 안 7건(증상 어휘 3 + 어휘 밖 1 + 증상 없음 1 + 깨진 JSON 1 + audio 중복 1), 창 밖 1건은 제외
    assert_eq!(int(&v, "glitch_count"), 7);
    let g = get(&v, "glitch_by_symptom");
    let keys: Vec<&str> = g.as_object().unwrap().keys().map(String::as_str).collect();
    let mut want = vocab::GLITCH_SYMPTOMS.to_vec();
    want.sort_unstable();
    assert_eq!(keys, want, "5종 고정");
    assert_eq!(
        (int(g, "audio"), int(g, "screen_share"), int(g, "recording"), int(g, "other"), int(g, "unspecified")),
        (2, 1, 1, 1, 2),
        "어휘 밖 글자는 other 로 합산, 증상 없음·깨진 JSON 은 unspecified"
    );
    assert!(int(&v, "use_days_14") >= 1);
    let cost = get(&v, "self_cost_by_day").as_object().unwrap();
    let day = cost.values().next().unwrap();
    assert_eq!((int(day, "avg_pws_bytes"), int(day, "max_pws_bytes")), (110_000_000, 120_000_000));
    // 커밋 p90: 모든 표본 비율은 500/1000 = 0.5 또는 500/2000 = 0.25 → 90백분위는 0.5. 한도 종류 2
    assert_eq!(get(&v, "commit_ratio_p90_calm").as_f64(), Some(0.5));
    assert_eq!(int(&v, "commit_limit_distinct"), 2);
    assert_eq!((int(&v, "disk_free_first_bytes"), int(&v, "disk_free_last_bytes")), (9000, 8000));
    // 가드레일 13행: 복원 실패 이벤트·틀린 코드 시도·규칙 없이 지운 정리 항목(시험 행은 규칙 id 가 없다)·자기 메모리 100 MiB 초과 표본만 1
    let gr = get(&v, "guardrails").as_object().unwrap();
    assert_eq!(gr.len(), 13);
    for (k, val) in gr {
        let want = match k.as_str() {
            "GR2_restore_failed" | "GR6_pairing_locked" | "GR9_delete_without_rule" | "GR10_over_budget_samples" => 1,
            _ => 0,
        };
        assert_eq!(val.as_i64(), Some(want), "{k}");
    }
    assert_eq!((int(&v, "optimize_trim_runs"), int(&v, "optimize_close_runs")), (2, 1));
    let remote = get(&v, "remote_actions_received");
    assert_eq!((int(remote, "cleanup_execute_request"), int(remote, "power_request")), (1, 2), "어휘 밖 type 은 세지 않는다");
    assert_eq!(remote.as_object().unwrap().len(), 2);
    assert_eq!(int(&v, "startup_median_ms"), 2000);
    assert_eq!(
        (int(&v, "im5_wake_connected"), int(&v, "im5_wake_powered_no_session"), int(&v, "im5_wake_no_signal"), int(&v, "im5_wake_unknown")),
        (2, 0, 1, 1),
        "어휘 밖 결과는 unknown"
    );
    assert_eq!((int(&v, "countdown_cancelled_count"), int(&v, "auto_applied_runs")), (1, 1));
    assert_eq!(int(&v, "quarantine_detached_alerts"), 1);
    let s = get(&v, "sensor_nonnull_ratio");
    assert_eq!(get(s, "page_input_per_sec").as_f64(), Some(0.5));
    assert_eq!(get(s, "gpu_util_percent").as_f64(), Some(0.0));
    assert_eq!(s.as_object().unwrap().len(), 5);
}

#[test]
fn building_does_not_write_and_the_same_clock_gives_the_same_bytes() {
    let db = common::open_test_db("summary-readonly");
    seed(db.conn());
    let count = |c: &Connection| -> (i64, i64) {
        (
            c.query_row("SELECT COUNT(*) FROM event_log", [], |r| r.get(0)).unwrap(),
            c.query_row("SELECT total_changes()", [], |r| r.get::<_, i64>(0)).unwrap(),
        )
    };
    let before = count(db.conn());
    let a = build(db.conn(), &alias("pc1"), NOW).unwrap();
    let b = build(db.conn(), &alias("pc1"), NOW).unwrap();
    assert_eq!(a, b, "같은 DB·같은 시각이면 같은 바이트(키 순서 고정)");
    assert_eq!(count(db.conn()), before, "만드는 동안 쓴 행이 없다(total_changes 그대로)");
    let raw = a.bytes();
    assert!(raw.first() != Some(&0xEF), "BOM 없음");
    assert!(std::str::from_utf8(raw).is_ok() && raw.ends_with(b"}\n"));
}

/// 성능: E1 기간(10초 간격)의 일주일치 표본 6만 행 + 끊김 표시 300개에서도 요약이 몇 초 안에 나오고, 표본마다 도는 "끊김 표시 앞뒤" 검사가
/// `idx_event_log_kind (kind, ts_ms)` 를 탄다(EXPLAIN QUERY PLAN — 풀 스캔이면 행 수의 곱으로 느려진다).
#[test]
fn a_week_of_ten_second_samples_builds_fast_and_the_calm_filter_uses_the_kind_index() {
    use pcdeck_core::event_log::{self, Actor, EventKind, EventRecord, Level};
    let db = common::open_test_db("summary-perf");
    let c = db.conn();
    c.execute_batch("BEGIN").unwrap();
    {
        let mut stmt = c
            .prepare(
                "INSERT INTO resource_samples (ts_ms, commit_used_bytes, commit_limit_bytes, avail_phys_bytes, total_phys_bytes, disk_free_bytes, \
                 disk_total_bytes, page_input_per_sec) VALUES (?1, ?2, 1000, 4000, 16000, 8500, 10000, 1.5)",
            )
            .unwrap();
        for i in 0..60_480i64 {
            stmt.execute(params![NOW - 7 * DAY + i * 10_000, 400 + (i % 300)]).unwrap();
        }
    }
    c.execute_batch("COMMIT").unwrap();
    for i in 0..300i64 {
        let rec = EventRecord::new(EventKind::GlitchMarker, Level::Info, Actor::User, NOW - 6 * DAY + i * 25 * MIN).detail("symptom", Value::from("audio"));
        event_log::write(c, &rec).unwrap();
    }
    let t = std::time::Instant::now();
    let report = build(c, &alias("pc1"), NOW).unwrap();
    let v = parse(report.text());
    let took = t.elapsed();
    println!("summary file size: {} bytes", report.bytes().len());
    assert!(took.as_secs_f64() < 8.0, "요약 만들기 {took:?} — 디버그 빌드 기준 8초 안(릴리스는 훨씬 빠르다)");
    println!("summary build over 60,480 samples + 300 glitch markers: {took:?}");
    assert!(get(&v, "commit_ratio_p90_calm").as_f64().is_some());
    assert_eq!(int(&v, "glitch_count"), 300);
    let plan: Vec<String> = c
        .prepare(
            "EXPLAIN QUERY PLAN SELECT 1 FROM resource_samples WHERE ts_ms >= ?1 AND ts_ms < ?2 \
             AND NOT EXISTS (SELECT 1 FROM event_log WHERE event_log.kind = 'glitch_marker' \
                             AND resource_samples.ts_ms BETWEEN event_log.ts_ms - 600000 AND event_log.ts_ms + 300000)",
        )
        .unwrap()
        .query_map(params![NOW - 7 * DAY, NOW], |r| r.get::<_, String>(3))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    println!("EXPLAIN QUERY PLAN: {plan:?}");
    assert!(plan.iter().any(|p| p.contains("idx_resource_samples_ts")), "표본은 시각 색인: {plan:?}");
    assert!(plan.iter().any(|p| p.contains("idx_event_log_kind")), "끊김 표시 검사는 (kind, ts_ms) 색인: {plan:?}");
}
