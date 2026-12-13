//! R4-T1 ingest — 신호 → 상태 → `claude_sessions`·`claude_events`, 틱, 7일 정리, 설정 키 6개.
//! 시험 DB 는 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더(RG5). 카나리·토큰 모양 값은 실행 중에 만든 가짜.

mod common;

use pcdeck_core::claude::ingest::{self, HookSignal, IngestError};
use pcdeck_core::claude::sessions::{EndCause, FileSignal, FileSignalKind, UnknownReason};
use pcdeck_core::claude::state::{HookEvent, SessionStatus as S, TickRules};
use pcdeck_core::claude::{self, ClaudeSettings};
use pcdeck_core::settings::defs::{self, CONSUMER_CLAUDE};
use pcdeck_core::settings::store;

fn hook(sid: &str, event: HookEvent, ts: i64) -> HookSignal {
    HookSignal {
        session_id: sid.to_owned(),
        event,
        notification_type: None,
        sub_agent: false,
        source: None,
        reason: None,
        cwd_label: Some("demo".to_owned()),
        ts_ms: ts,
    }
}

fn notif(sid: &str, kind: &str, ts: i64) -> HookSignal {
    HookSignal { notification_type: Some(kind.to_owned()), ..hook(sid, HookEvent::Notification, ts) }
}

fn file_status(sid: &str, pid: u32, raw: &str, status: S, at: i64) -> FileSignal {
    FileSignal {
        session_id: Some(sid.to_owned()),
        pid: Some(pid),
        cwd_label: Some("demo".to_owned()),
        name: None,
        raw_status: Some(raw.to_owned()),
        kind: FileSignalKind::Status(status),
        at_ms: at,
    }
}

fn status_of(db: &pcdeck_core::db::Database, sid: &str) -> S {
    ingest::load_sessions(db.conn()).unwrap().into_iter().find(|r| r.session_id == sid).unwrap().status
}

/// AC-22: UserPromptSubmit → PreToolUse → Notification(권한) → UserPromptSubmit → Stop → (10초) idle,
/// `claude_events` 가 출처(hook)·이벤트 이름·적용 뒤 상태와 함께 남는다(전부 unknown 이면 실패 — RG2).
#[test]
fn ac22_event_sequence_in_db() {
    let mut db = common::open_test_db("ac22");
    let t0 = 1_000_000;
    let seq = [
        hook("sess-1", HookEvent::UserPromptSubmit, t0),
        hook("sess-1", HookEvent::PreToolUse, t0 + 1_000),
        notif("sess-1", "permission_prompt", t0 + 2_000),
        hook("sess-1", HookEvent::UserPromptSubmit, t0 + 3_000),
        hook("sess-1", HookEvent::Stop, t0 + 4_000),
    ];
    let mut flashes = Vec::new();
    for s in &seq {
        let a = ingest::ingest_hook(db.conn_mut(), s, s.ts_ms + 5).unwrap();
        flashes.push(a.flash);
    }
    assert_eq!(flashes, vec![false, false, true, false, true], "F-04.8: working → waiting/done 에서만 강조");
    assert_eq!(status_of(&db, "sess-1"), S::Done);
    let rules = TickRules::default();
    assert!(ingest::tick(db.conn_mut(), t0 + 4_000 + 9_999, &rules).unwrap().is_empty());
    let changed = ingest::tick(db.conn_mut(), t0 + 4_000 + 10_000, &rules).unwrap();
    assert_eq!(changed.len(), 1);
    assert_eq!((changed[0].from, changed[0].to), (Some(S::Done), S::Idle));
    assert_eq!(status_of(&db, "sess-1"), S::Idle);

    let row = ingest::load_sessions(db.conn()).unwrap().remove(0);
    let ev = ingest::load_events(db.conn(), row.id).unwrap();
    let got: Vec<(&str, &str, Option<&str>, Option<&str>)> = ev
        .iter()
        .map(|e| (e.source.as_str(), e.event_name.as_str(), e.notification_type.as_deref(), e.status_after.as_deref()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("hook", "UserPromptSubmit", None, Some("working")),
            ("hook", "PreToolUse", None, Some("working")),
            ("hook", "Notification", Some("permission_prompt"), Some("waiting_input")),
            ("hook", "UserPromptSubmit", None, Some("working")),
            ("hook", "Stop", None, Some("done")),
        ]
    );
    assert_eq!((row.status_source.as_deref(), row.cwd_label.as_deref()), (Some("hook"), Some("demo")));
}

/// 서브에이전트 신호는 상태를 바꾸지 않고 last_seen 만 갱신 → working 이 stale 로 내려가지 않는다.
#[test]
fn sub_agent_signals_only_refresh_last_seen() {
    let mut db = common::open_test_db("subagent");
    ingest::ingest_hook(db.conn_mut(), &hook("s", HookEvent::UserPromptSubmit, 1_000), 1_000).unwrap();
    let mut sub = hook("s", HookEvent::Stop, 2_000);
    sub.sub_agent = true;
    let a = ingest::ingest_hook(db.conn_mut(), &sub, 20 * 60_000).unwrap();
    assert_eq!((a.from, a.to, a.flash), (Some(S::Working), S::Working, false), "서브에이전트 Stop 은 본 세션을 끝내지 않는다");
    let rules = TickRules { done_to_idle_ms: 10_000, working_stale_ms: 30 * 60_000 };
    assert!(ingest::tick(db.conn_mut(), 35 * 60_000, &rules).unwrap().is_empty(), "20분에 신호가 있었으므로 35분엔 아직");
    let ch = ingest::tick(db.conn_mut(), 50 * 60_000, &rules).unwrap();
    assert_eq!(ch[0].to, S::Unknown);
    // 탈출: 다음 신호 하나로 복귀
    ingest::ingest_hook(db.conn_mut(), &hook("s", HookEvent::PreToolUse, 51 * 60_000), 51 * 60_000).unwrap();
    assert_eq!(status_of(&db, "s"), S::Working);
    let ev = ingest::load_events(db.conn(), 1).unwrap();
    assert_eq!(ev.len(), 3, "서브에이전트 신호도 기록은 남는다");
}

/// Esc 중단: Stop 없이 세션 파일의 더 늦은 idle 이 이긴다. 더 이른 파일 값은 기록만 되고 상태는 그대로.
#[test]
fn esc_interrupt_recovers_from_session_file() {
    let mut db = common::open_test_db("esc");
    ingest::ingest_hook(db.conn_mut(), &hook("s", HookEvent::UserPromptSubmit, 10_000), 10_000).unwrap();
    // 더 이른 파일 값(idle@5000)은 상태를 못 바꾼다
    ingest::ingest_file_signals(db.conn_mut(), &[file_status("s", 42, "idle", S::Idle, 5_000)], 10_500).unwrap();
    assert_eq!(status_of(&db, "s"), S::Working);
    // Esc 뒤 파일이 20000 에 idle
    let out = ingest::ingest_file_signals(db.conn_mut(), &[file_status("s", 42, "idle", S::Idle, 20_000)], 20_100).unwrap();
    assert_eq!((out[0].from, out[0].to), (Some(S::Working), S::Idle));
    let row = ingest::load_sessions(db.conn()).unwrap().remove(0);
    assert_eq!((row.status_source.as_deref(), row.pid), (Some("session_file"), Some(42)));
    let ev = ingest::load_events(db.conn(), row.id).unwrap();
    let file_ev: Vec<_> = ev.iter().filter(|e| e.source == "session_file").collect();
    assert_eq!(file_ev.len(), 2, "두 출처 모두 기록(F-04.7, E4)");
    assert!(file_ev.iter().all(|e| e.event_name == ingest::STATUS_CHANGE_EVENT && e.raw_status.as_deref() == Some("idle")));
    // 그 뒤 훅이 오면 다시 훅이 정한다
    ingest::ingest_hook(db.conn_mut(), &hook("s", HookEvent::UserPromptSubmit, 30_000), 30_000).unwrap();
    assert_eq!(status_of(&db, "s"), S::Working);
}

/// F-04.10: 프로세스 소멸은 시각과 무관하게 ended. 그 뒤 같은 세션의 새 신호는 다시 연다(래치 아님).
#[test]
fn process_gone_ends_session_regardless_of_time() {
    let mut db = common::open_test_db("gone");
    ingest::ingest_file_signals(db.conn_mut(), &[file_status("s", 7, "busy", S::Working, 1_000)], 1_000).unwrap();
    ingest::ingest_hook(db.conn_mut(), &hook("s", HookEvent::PreToolUse, 50_000), 50_000).unwrap();
    let ended = FileSignal {
        session_id: Some("s".into()),
        pid: Some(7),
        cwd_label: None,
        name: None,
        raw_status: None,
        kind: FileSignalKind::Ended(EndCause::ProcessGone),
        at_ms: 40_000,
    };
    ingest::ingest_file_signals(db.conn_mut(), &[ended.clone()], 60_000).unwrap();
    let row = ingest::load_sessions(db.conn()).unwrap().remove(0);
    assert_eq!((row.status, row.ended_at_ms), (S::Ended, Some(40_000)));
    // 두 번째 같은 신호는 아무것도 하지 않는다
    assert!(ingest::ingest_file_signals(db.conn_mut(), &[ended], 61_000).unwrap().is_empty());
    // pid 만 아는 끝남(세션 id 모름)도 찾아 닫는다
    ingest::ingest_hook(db.conn_mut(), &hook("s", HookEvent::SessionStart, 70_000), 70_000).unwrap();
    let row = ingest::load_sessions(db.conn()).unwrap().remove(0);
    assert_eq!((row.status, row.ended_at_ms), (S::Idle, None), "다시 연다");
    let by_pid = FileSignal { session_id: None, pid: Some(7), cwd_label: None, name: None, raw_status: None, kind: FileSignalKind::Ended(EndCause::PidReused), at_ms: 80_000 };
    ingest::ingest_file_signals(db.conn_mut(), &[by_pid], 80_000).unwrap();
    assert_eq!(status_of(&db, "s"), S::Ended);
}

/// SessionEnd(clear) 는 끝남이 아님. 같은 pid 의 세션 파일이 새 sessionId 를 말하면 옛 행은 닫힌다(미대조 A-16).
#[test]
fn clear_keeps_session_and_new_session_id_closes_old_row() {
    let mut db = common::open_test_db("clear");
    ingest::ingest_file_signals(db.conn_mut(), &[file_status("old", 9, "busy", S::Working, 1_000)], 1_000).unwrap();
    let mut end = hook("old", HookEvent::SessionEnd, 2_000);
    end.reason = Some("clear".into());
    ingest::ingest_hook(db.conn_mut(), &end, 2_000).unwrap();
    assert_eq!(status_of(&db, "old"), S::Idle, "/clear 는 끝남이 아니다");
    ingest::ingest_file_signals(db.conn_mut(), &[file_status("new", 9, "idle", S::Idle, 3_000)], 3_000).unwrap();
    assert_eq!(status_of(&db, "old"), S::Ended);
    assert_eq!(status_of(&db, "new"), S::Idle);
    let mut end = hook("new", HookEvent::SessionEnd, 4_000);
    end.reason = Some("logout".into());
    ingest::ingest_hook(db.conn_mut(), &end, 4_000).unwrap();
    assert_eq!(status_of(&db, "new"), S::Ended);
}

/// 형식 밖 세션 파일: unknown + claude_signal_unknown. 세션 id 를 모르면 pid 로 찾고, 행이 없으면 기록만.
#[test]
fn unknown_file_signals() {
    let mut db = common::open_test_db("unknown");
    ingest::ingest_hook(db.conn_mut(), &hook("s", HookEvent::UserPromptSubmit, 1_000), 1_000).unwrap();
    ingest::ingest_file_signals(db.conn_mut(), &[file_status("s", 5, "busy", S::Working, 1_500)], 1_500).unwrap();
    let bad = FileSignal { session_id: None, pid: Some(5), cwd_label: None, name: None, raw_status: None, kind: FileSignalKind::Unknown(UnknownReason::BadJson), at_ms: 2_000 };
    ingest::ingest_file_signals(db.conn_mut(), &[bad], 2_000).unwrap();
    assert_eq!(status_of(&db, "s"), S::Unknown);
    let orphan = FileSignal { session_id: None, pid: Some(999), cwd_label: None, name: None, raw_status: None, kind: FileSignalKind::Unknown(UnknownReason::MissingKey), at_ms: 2_000 };
    assert!(ingest::ingest_file_signals(db.conn_mut(), &[orphan], 2_000).unwrap().is_empty());
    let reasons: Vec<String> = {
        let mut st = db.conn().prepare("SELECT detail_json FROM event_log WHERE kind='claude_signal_unknown' ORDER BY id").unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    assert_eq!(reasons.len(), 2);
    assert!(reasons[0].contains("bad_json") && reasons[0].contains("session_file"));
    assert!(reasons[1].contains("missing_key"));
    assert_eq!(ingest::load_sessions(db.conn()).unwrap().len(), 1, "세션을 모르면 행을 만들지 않는다");
    // 다음 훅 신호로 곧바로 복귀
    ingest::ingest_hook(db.conn_mut(), &hook("s", HookEvent::Stop, 3_000), 3_000).unwrap();
    assert_eq!(status_of(&db, "s"), S::Done);
}

/// 잘못된 session_id 는 아무것도 쓰지 않는다. cwd_label·name 의 토큰 모양은 가려서 저장된다(이중 방어).
#[test]
fn bad_session_id_rejected_and_labels_masked() {
    let mut db = common::open_test_db("mask");
    let long = "a".repeat(129);
    for bad in ["", "a b", "x/y", "세션", long.as_str()] {
        let r = ingest::ingest_hook(db.conn_mut(), &hook(bad, HookEvent::Stop, 1), 1);
        assert!(matches!(r, Err(IngestError::BadSessionId)), "{bad:?}");
    }
    assert!(ingest::load_sessions(db.conn()).unwrap().is_empty());
    let fake = format!("{}{}", "sk-ant-", "api03-FAKEfake0000");
    let fake2 = format!("{}{}", "ghp_", "A1b2".repeat(9));
    let mut h = hook("s", HookEvent::SessionStart, 1);
    h.cwd_label = Some(format!(r"C:\Users\someone\{fake}"));
    ingest::ingest_hook(db.conn_mut(), &h, 1).unwrap();
    let mut f = file_status("s2", 3, "busy", S::Working, 5);
    f.cwd_label = Some(fake2.clone());
    f.name = Some(fake2.clone());
    f.raw_status = Some(format!("bad {fake2}"));
    ingest::ingest_file_signals(db.conn_mut(), &[f], 5).unwrap();
    let rows = ingest::load_sessions(db.conn()).unwrap();
    assert_eq!(rows[0].cwd_label.as_deref(), Some("(가림)"));
    assert_eq!((rows[1].cwd_label.as_deref(), rows[1].session_name.as_deref()), (Some("(가림)"), Some("(가림)")));
    let dump: Vec<String> = {
        let mut st = db.conn().prepare("SELECT coalesce(cwd_label,'')||coalesce(session_name,'') FROM claude_sessions UNION ALL SELECT coalesce(raw_status,'')||coalesce(notification_type,'') FROM claude_events").unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    for d in dump {
        assert!(!d.contains(&fake) && !d.contains(&fake2) && !d.contains("someone"), "{d}");
    }
}

/// 7일 정리: 7일보다 오래된 claude_events 만 지우고 retention_prune 을 남긴다. 지울 것이 없으면 기록 없음.
#[test]
fn prune_removes_events_older_than_seven_days() {
    let mut db = common::open_test_db("prune");
    let day = 24 * 60 * 60 * 1000;
    let now = 100 * day;
    for (i, at) in [now - 8 * day, now - 7 * day - 1, now - 7 * day, now - day].iter().enumerate() {
        ingest::ingest_hook(db.conn_mut(), &hook("s", HookEvent::PreToolUse, *at), *at).unwrap();
        let _ = i;
    }
    let n = ingest::prune(db.conn_mut(), now).unwrap();
    assert_eq!(n, 2, "경계(정확히 7일 전)는 남긴다");
    let left: i64 = db.conn().query_row("SELECT count(*) FROM claude_events", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 2);
    let log: String = db.conn().query_row("SELECT detail_json FROM event_log WHERE kind='retention_prune'", [], |r| r.get(0)).unwrap();
    assert!(log.contains("claude_events") && log.contains("\"deleted_rows\":2"), "{log}");
    assert_eq!(ingest::prune(db.conn_mut(), now).unwrap(), 0);
    let logs: i64 = db.conn().query_row("SELECT count(*) FROM event_log WHERE kind='retention_prune'", [], |r| r.get(0)).unwrap();
    assert_eq!(logs, 1, "지울 것이 없으면 기록하지 않는다");
    assert_eq!(ingest::load_sessions(db.conn()).unwrap().len(), 1, "세션 행은 보존 기간이 없어 그대로");
}

/// 설정 키 6개: 이름·기본값(D-9)·범위·소비 모듈, ClaudeSettings 읽기, IF-08 ack.
#[test]
fn claude_settings_keys() {
    let want = [
        ("claude_chip_enabled", "1"),
        ("claude_chip_estimate", "1"),
        ("claude_done_to_idle_sec", "10"),
        ("claude_session_poll_sec", "5"),
        ("claude_working_stale_min", "30"),
        ("claude_chip_sound", "0"),
    ];
    assert_eq!(claude::KEYS.len(), 6);
    for (k, v) in want {
        let d = defs::def(k).unwrap_or_else(|| panic!("{k} 없음"));
        assert_eq!((d.default, d.consumer, d.user_settable), (v, CONSUMER_CLAUDE, true), "{k}");
        assert!((d.validate)(d.default).is_ok());
        assert!(claude::KEYS.contains(&k));
    }
    let v = |k: &str, s: &str| (defs::def(k).unwrap().validate)(s).is_ok();
    assert!(v("claude_session_poll_sec", "2") && v("claude_session_poll_sec", "60"));
    assert!(!v("claude_session_poll_sec", "1") && !v("claude_session_poll_sec", "61") && !v("claude_session_poll_sec", "05"));
    assert!(v("claude_working_stale_min", "5") && v("claude_working_stale_min", "240"));
    assert!(!v("claude_working_stale_min", "4") && !v("claude_working_stale_min", "241") && !v("claude_working_stale_min", "-5"));
    assert!(v("claude_done_to_idle_sec", "1") && v("claude_done_to_idle_sec", "300") && !v("claude_done_to_idle_sec", "0"));
    for k in ["claude_chip_enabled", "claude_chip_estimate", "claude_chip_sound"] {
        assert!(v(k, "0") && v(k, "1") && !v(k, "2") && !v(k, "true"));
    }

    let mut db = common::open_test_db("claude-settings");
    assert_eq!(ClaudeSettings::load(db.conn()).unwrap(), ClaudeSettings::default());
    store::set(db.conn(), "claude_working_stale_min", "10", 5).unwrap();
    store::set(db.conn(), "claude_chip_sound", "1", 5).unwrap();
    let s = ClaudeSettings::load(db.conn()).unwrap();
    assert_eq!((s.working_stale_min, s.chip_sound), (10, true));
    assert_eq!(s.tick_rules().working_stale_ms, 10 * 60_000);
    assert!(store::set(db.conn(), "claude_session_poll_sec", "1", 5).is_err(), "범위 밖은 쓰지 않는다");
    // 손으로 고친 잘못된 값 → 기본값으로 동작
    db.conn().execute("UPDATE settings SET value = 'abc' WHERE setting_key = 'claude_working_stale_min'", []).unwrap();
    assert_eq!(ClaudeSettings::load(db.conn()).unwrap().working_stale_min, 30);
    db.conn().execute("UPDATE settings SET value = '10' WHERE setting_key = 'claude_working_stale_min'", []).unwrap();
    // ack: 적용 대기 2개를 실제 값으로 ack
    let applied = ClaudeSettings::load(db.conn()).unwrap();
    assert_eq!(claude::ack_pending(db.conn_mut(), &applied, 9).unwrap(), 2);
    let e = store::entry(db.conn(), "claude_chip_sound").unwrap();
    assert!(matches!(e.state, Some(store::ApplyState::Applied { ref by, .. }) if by == CONSUMER_CLAUDE));
    assert_eq!(claude::ack_pending(db.conn_mut(), &applied, 10).unwrap(), 0, "다시 하면 없음");
}

/// R4-T5a ①: 훅으로만 본 세션(pid 모름)이 SessionEnd 없이 끊기면 24시간 뒤 `ended` 로 닫혀 칩 숫자에서 빠진다.
/// 래치 아님 — 다음 신호 하나로 다시 열린다. pid 를 아는 세션은 이 규칙이 아니라 프로세스 소멸(F-04.10)로 닫힌다.
#[test]
fn hook_only_session_expires_after_a_day_and_revives() {
    let mut db = common::open_test_db("hookexpire");
    let day = claude::state::HOOK_ONLY_EXPIRE_MS;
    assert_eq!(day, 24 * 60 * 60 * 1000);
    let rules = TickRules { done_to_idle_ms: 10_000, working_stale_ms: 30 * 60_000 };
    let t0 = 1_000_000;
    ingest::ingest_hook(db.conn_mut(), &hook("lone", HookEvent::UserPromptSubmit, t0), t0).unwrap();
    // pid 를 아는 세션(세션 파일로 봄) — 같은 시각부터 무신호
    ingest::ingest_file_signals(db.conn_mut(), &[file_status("withpid", 77, "idle", S::Idle, t0)], t0).unwrap();
    // 30분: working → unknown (stale), 아직 열려 있음
    let ch = ingest::tick(db.conn_mut(), t0 + 30 * 60_000, &rules).unwrap();
    assert_eq!(ch.iter().map(|a| a.to).collect::<Vec<_>>(), vec![S::Unknown]);
    // 24시간 직전: 그대로
    assert!(ingest::tick(db.conn_mut(), t0 + day - 1, &rules).unwrap().is_empty(), "경계 직전은 그대로");
    // 24시간: 훅 전용만 닫힘
    let ch = ingest::tick(db.conn_mut(), t0 + day, &rules).unwrap();
    assert_eq!(ch.len(), 1, "{ch:?}");
    assert_eq!((ch[0].from, ch[0].to, ch[0].flash), (Some(S::Unknown), S::Ended, false));
    let rows = ingest::load_sessions(db.conn()).unwrap();
    let lone = rows.iter().find(|r| r.session_id == "lone").unwrap();
    assert_eq!((lone.status, lone.ended_at_ms), (S::Ended, Some(t0 + day)));
    assert_eq!(rows.iter().find(|r| r.session_id == "withpid").unwrap().status, S::Idle, "pid 가 있는 세션은 이 규칙 밖");
    let open = rows.iter().filter(|r| r.status != S::Ended).count();
    assert_eq!(open, 1, "칩 숫자(ended 아닌 세션) = 1");
    // 두 번째 틱은 아무것도 안 함(이미 ended)
    assert!(ingest::tick(db.conn_mut(), t0 + 2 * day, &rules).unwrap().is_empty());
    // 래치 아님: 다음 신호로 다시 열림
    let a = ingest::ingest_hook(db.conn_mut(), &hook("lone", HookEvent::UserPromptSubmit, t0 + 2 * day + 1), t0 + 2 * day + 1).unwrap();
    assert_eq!((a.from, a.to), (Some(S::Ended), S::Working));
    let lone = ingest::load_sessions(db.conn()).unwrap().into_iter().find(|r| r.session_id == "lone").unwrap();
    assert_eq!((lone.status, lone.ended_at_ms), (S::Working, None), "다시 열리면 끝난 시각도 지운다");
    // 다시 열린 뒤에도 같은 규칙(마지막 신호 기준 24시간)
    assert!(!ingest::tick(db.conn_mut(), t0 + 2 * day + 1 + day, &rules).unwrap().iter().any(|a| a.to == S::Working));
    assert_eq!(status_of(&db, "lone"), S::Ended);
}

/// 지적 11: 수신기(훅)와 폴러(세션 파일·틱)는 각자의 연결로 같은 표를 쓴다. 읽고 나서 쓰는 트랜잭션이 DEFERRED 면
/// 그 사이 다른 연결이 커밋했을 때 SQLITE_BUSY(_SNAPSHOT)가 바로 나서(대기 시간이 적용되지 않음) 신호를 잃는다.
/// 두 스레드가 동시에 반복해 써도 오류 0·잃은 신호 0 이어야 한다.
#[test]
fn two_connections_writing_at_once_lose_no_signal() {
    const N: i64 = 300;
    let home = common::test_home("ingest2conn");
    let mut hook_db = pcdeck_core::db::Database::open(&home, "0.1.0-test", 1_000).unwrap();
    let mut poll_db = pcdeck_core::db::Database::open(&home, "0.1.0-test", 1_000).unwrap();
    let rules = TickRules::default();
    let (hook_errs, poll_errs) = std::thread::scope(|s| {
        let h = s.spawn(|| {
            let mut errs = Vec::new();
            for i in 0..N {
                let ev = if i % 2 == 0 { HookEvent::PreToolUse } else { HookEvent::Stop };
                if let Err(e) = ingest::ingest_hook(hook_db.conn_mut(), &hook("hk", ev, 10_000 + i), 10_000 + i) {
                    errs.push(format!("{e:?}"));
                }
            }
            errs
        });
        let p = s.spawn(|| {
            let mut errs = Vec::new();
            for i in 0..N {
                let (raw, st) = if i % 2 == 0 { ("busy", S::Working) } else { ("idle", S::Idle) };
                if let Err(e) = ingest::ingest_file_signals(poll_db.conn_mut(), &[file_status("fs", 4242, raw, st, 10_000 + i)], 10_000 + i) {
                    errs.push(format!("file {e:?}"));
                }
                if let Err(e) = ingest::tick(poll_db.conn_mut(), 10_000 + i, &rules) {
                    errs.push(format!("tick {e:?}"));
                }
            }
            errs
        });
        (h.join().unwrap(), p.join().unwrap())
    });
    assert!(hook_errs.is_empty(), "훅 신호 손실 {}건: {:?}", hook_errs.len(), hook_errs.first());
    assert!(poll_errs.is_empty(), "폴러 쓰기 실패 {}건: {:?}", poll_errs.len(), poll_errs.first());
    let count = |source: &str| -> i64 {
        hook_db.conn().query_row("SELECT COUNT(*) FROM claude_events WHERE source = ?1", [source], |r| r.get(0)).unwrap()
    };
    assert_eq!((count("hook"), count("session_file")), (N, N), "보낸 신호 수 = 남은 행 수");
}
