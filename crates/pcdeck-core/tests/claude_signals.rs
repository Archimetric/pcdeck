//! R4-T5a 출처별 마지막 신호 질의(`claude::signals::last_by_source`)와 연결 카드 신호 사실(`hook_signal_facts`).
//! 시험 DB 는 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더(RG5).

mod common;

use pcdeck_core::claude::ingest::{self, HookSignal};
use pcdeck_core::claude::sessions::{EndCause, FileSignal, FileSignalKind};
use pcdeck_core::claude::signals::{self, HookSignalFacts, SILENT_AFTER_MS, SignalVerdict};
use pcdeck_core::claude::state::{HookEvent, SessionStatus as S};
use pcdeck_core::event_log::{self, Actor, EventKind, EventRecord, Level};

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

fn file(sid: &str, pid: u32, raw: &str, status: S, at: i64) -> FileSignal {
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

fn config_event(db: &pcdeck_core::db::Database, event: &str, ts: i64) {
    let rec = EventRecord::new(EventKind::ClaudeHookConfig, Level::Info, Actor::User, ts).detail("event", event);
    event_log::write(db.conn(), &rec).unwrap();
}

/// 이전 구현(T4a 카드 — 세션마다 `load_events` 를 훑음)과 같은 답인지 대조하는 기준.
fn old_way(db: &pcdeck_core::db::Database, pk: i64) -> Option<(S, S)> {
    let ev = ingest::load_events(db.conn(), pk).unwrap();
    let hook = ev.iter().rev().find(|e| e.source == "hook").and_then(|e| e.status_after.as_deref().and_then(S::parse));
    let file = ev.iter().rev().find(|e| e.source == "session_file").and_then(|e| {
        e.raw_status
            .as_deref()
            .and_then(pcdeck_core::claude::state::file_status)
            .or_else(|| e.status_after.as_deref().and_then(S::parse))
    });
    Some((hook?, file?))
}

/// 열린 세션만, 출처별 마지막 값(같은 시각이면 나중 id), 한쪽 출처뿐이면 그쪽만 — 그리고 옛 방식과 같은 답.
#[test]
fn last_by_source_matches_the_old_per_session_scan() {
    let mut db = common::open_test_db("lastsrc");
    // A: 훅 → 파일(busy) → 훅 Stop → 파일(idle) : 훅=done(→ 그 뒤 파일 idle 이 이김), 파일=idle
    ingest::ingest_hook(db.conn_mut(), &hook("a", HookEvent::UserPromptSubmit, 1_000), 1_000).unwrap();
    ingest::ingest_file_signals(db.conn_mut(), &[file("a", 11, "busy", S::Working, 1_500)], 1_500).unwrap();
    ingest::ingest_hook(db.conn_mut(), &hook("a", HookEvent::Stop, 2_000), 2_000).unwrap();
    ingest::ingest_file_signals(db.conn_mut(), &[file("a", 11, "idle", S::Idle, 2_000)], 2_000).unwrap();
    // B: 훅만
    ingest::ingest_hook(db.conn_mut(), &hook("b", HookEvent::UserPromptSubmit, 3_000), 3_000).unwrap();
    // C: 파일만
    ingest::ingest_file_signals(db.conn_mut(), &[file("c", 33, "busy", S::Working, 4_000)], 4_000).unwrap();
    // D: 닫힌 세션 — 결과에 없다
    ingest::ingest_file_signals(db.conn_mut(), &[file("d", 44, "busy", S::Working, 5_000)], 5_000).unwrap();
    let gone = FileSignal {
        session_id: Some("d".into()),
        pid: Some(44),
        cwd_label: None,
        name: None,
        raw_status: None,
        kind: FileSignalKind::Ended(EndCause::ProcessGone),
        at_ms: 6_000,
    };
    ingest::ingest_file_signals(db.conn_mut(), &[gone], 6_000).unwrap();

    let rows = ingest::load_sessions(db.conn()).unwrap();
    let pk = |sid: &str| rows.iter().find(|r| r.session_id == sid).unwrap().id;
    let got = signals::last_by_source(db.conn()).unwrap();
    assert_eq!(got.iter().map(|s| s.session_pk).collect::<Vec<_>>(), vec![pk("a"), pk("b"), pk("c")], "열린 세션만, id 순");
    let a = got[0];
    assert_eq!(a.hook, Some((S::Done, 2_000)));
    assert_eq!(a.file, Some((S::Idle, 2_000)));
    assert_eq!(a.pair(), Some((S::Done, S::Idle)));
    assert_eq!((got[1].hook, got[1].file, got[1].pair()), (Some((S::Working, 3_000)), None, None));
    assert_eq!((got[2].hook.is_none(), got[2].file), (true, Some((S::Working, 4_000))));
    for s in &got {
        assert_eq!(s.pair(), old_way(&db, s.session_pk), "옛 방식과 같은 답 (pk {})", s.session_pk);
    }
}

/// 연결 카드 사실: 마지막 훅 신호 · 마지막 연결(install) · 기준점 뒤 첫 세션 활동(형식 안의 status 만, ended 정리는 제외).
#[test]
fn hook_signal_facts_and_verdict_against_a_real_db() {
    let mut db = common::open_test_db("sigfacts");
    // 빈 DB
    assert_eq!(signals::hook_signal_facts(db.conn()).unwrap(), HookSignalFacts::default());

    // 연결 전 활동(1분) → 연결(10분) → 연결 뒤 활동(12분), 훅 신호 없음
    let m = 60_000;
    ingest::ingest_file_signals(db.conn_mut(), &[file("s", 5, "busy", S::Working, m)], m).unwrap();
    config_event(&db, "remove", 5 * m);
    config_event(&db, "install", 10 * m);
    let f = signals::hook_signal_facts(db.conn()).unwrap();
    assert_eq!(f, HookSignalFacts { last_hook_ms: None, connected_at_ms: Some(10 * m), activity_after_ms: None }, "연결 전 활동은 세지 않는다");
    assert_eq!(signals::signal_report(true, true, &f, 20 * m).verdict, SignalVerdict::NoSignalYet);

    ingest::ingest_file_signals(db.conn_mut(), &[file("s", 5, "idle", S::Idle, 12 * m)], 12 * m).unwrap();
    let f = signals::hook_signal_facts(db.conn()).unwrap();
    assert_eq!(f.activity_after_ms, Some(12 * m));
    assert_eq!(signals::signal_report(true, true, &f, 12 * m + SILENT_AFTER_MS - 1).verdict, SignalVerdict::NoSignalYet);
    let r = signals::signal_report(true, true, &f, 12 * m + SILENT_AFTER_MS);
    assert_eq!((r.verdict, r.silent_since_ms), (SignalVerdict::Silent, Some(12 * m)), "D-5: 활동 뒤 5분 신호 0");
    assert_eq!(signals::signal_report(true, false, &f, 30 * m).verdict, SignalVerdict::NotReceiving);
    assert_eq!(signals::signal_report(false, true, &f, 30 * m).verdict, SignalVerdict::NotConnected);

    // 훅 신호가 오면 기준점이 그 뒤로 — 판정은 받는 중
    ingest::ingest_hook(db.conn_mut(), &hook("s", HookEvent::UserPromptSubmit, 13 * m), 13 * m).unwrap();
    let f = signals::hook_signal_facts(db.conn()).unwrap();
    assert_eq!((f.last_hook_ms, f.activity_after_ms), (Some(13 * m), None));
    let r = signals::signal_report(true, true, &f, 40 * m);
    assert_eq!((r.verdict, r.last_hook_ms), (SignalVerdict::Receiving, Some(13 * m)));

    // 프로세스 소멸 정리(원문 status 없음)는 활동이 아니다
    let gone = FileSignal {
        session_id: Some("s".into()),
        pid: Some(5),
        cwd_label: None,
        name: None,
        raw_status: None,
        kind: FileSignalKind::Ended(EndCause::ProcessGone),
        at_ms: 50 * m,
    };
    ingest::ingest_file_signals(db.conn_mut(), &[gone], 50 * m).unwrap();
    assert_eq!(signals::hook_signal_facts(db.conn()).unwrap().activity_after_ms, None);

    // 다시 연결하면 그 시각이 기준점(옛 신호는 "연결 뒤 신호" 가 아님)
    config_event(&db, "install", 60 * m);
    let f = signals::hook_signal_facts(db.conn()).unwrap();
    assert_eq!(f.connected_at_ms, Some(60 * m));
    assert_eq!(signals::signal_report(true, true, &f, 61 * m).verdict, SignalVerdict::NoSignalYet);
}

/// 지적 10: 훅이 정상인데 같은 사건을 세션 파일 폴링이 몇 초 늦게 읽은 반향(턴 끝 Stop → 파일 idle)은 "훅 뒤 활동" 이 아니다.
/// 반향 유예는 기준점이 훅일 때만 — 연결 시각이 기준점이면 그 직후 활동도 그대로 센다(D-5 원래 판정).
#[test]
fn file_echo_right_after_a_hook_is_not_silent() {
    let mut db = common::open_test_db("sigecho");
    let m = 60_000;
    let s = 1_000;
    config_event(&db, "install", 10 * m);
    // 연결 직후(1초 뒤) 세션 활동 — 훅 없음 → 그대로 활동(유예 없음)
    ingest::ingest_file_signals(db.conn_mut(), &[file("e", 9, "busy", S::Working, 10 * m + s)], 10 * m + s).unwrap();
    let f = signals::hook_signal_facts(db.conn()).unwrap();
    assert_eq!(f.activity_after_ms, Some(10 * m + s), "연결 기준점 뒤 활동은 바로 센다");
    assert_eq!(signals::signal_report(true, true, &f, 10 * m + s + SILENT_AFTER_MS).verdict, SignalVerdict::Silent);

    // 훅 Stop(20분) → 폴러가 3초 뒤 파일 idle 을 읽음 → 6분 쉼: 훅은 정상 → 받는 중
    ingest::ingest_hook(db.conn_mut(), &hook("e", HookEvent::Stop, 20 * m), 20 * m).unwrap();
    ingest::ingest_file_signals(db.conn_mut(), &[file("e", 9, "idle", S::Idle, 20 * m + 3 * s)], 20 * m + 3 * s).unwrap();
    let f = signals::hook_signal_facts(db.conn()).unwrap();
    assert_eq!(f.activity_after_ms, None, "훅 직후 파일 반향은 활동이 아니다");
    assert_eq!(signals::signal_report(true, true, &f, 26 * m).verdict, SignalVerdict::Receiving);

    // 가장 느린 폴링(60초) 두 번 뒤의 반향도 활동이 아니다
    ingest::ingest_file_signals(db.conn_mut(), &[file("e", 9, "busy", S::Working, 22 * m)], 22 * m).unwrap();
    assert_eq!(signals::hook_signal_facts(db.conn()).unwrap().activity_after_ms, None);

    // 훅 뒤 3분에 훅 없이 활동 → 그로부터 5분이 지나면 여전히 silent(D-5)
    ingest::ingest_file_signals(db.conn_mut(), &[file("e", 9, "idle", S::Idle, 23 * m)], 23 * m).unwrap();
    let f = signals::hook_signal_facts(db.conn()).unwrap();
    assert_eq!(f.activity_after_ms, Some(23 * m));
    assert_eq!(signals::signal_report(true, true, &f, 28 * m - 1).verdict, SignalVerdict::Receiving);
    let r = signals::signal_report(true, true, &f, 28 * m);
    assert_eq!((r.verdict, r.silent_since_ms), (SignalVerdict::Silent, Some(23 * m)));
}

/// 질의 계획(EXPLAIN QUERY PLAN) 을 출력한다 — 증거용(`--nocapture`). 출처별 질의는 세션 색인을 쓰는지 본다.
#[test]
fn query_plans() {
    let db = common::open_test_db("sigplan");
    let plan = |sql: &str| -> Vec<String> {
        let mut st = db.conn().prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        st.query_map([], |r| r.get::<_, String>(3)).unwrap().map(Result::unwrap).collect()
    };
    let last = plan(
        "SELECT session_pk, source, raw_status, status_after, received_at_ms FROM ( \
           SELECT e.session_pk, e.source, e.raw_status, e.status_after, e.received_at_ms, \
                  ROW_NUMBER() OVER (PARTITION BY e.session_pk, e.source ORDER BY e.received_at_ms DESC, e.id DESC) AS rn \
           FROM claude_events e JOIN claude_sessions s ON s.id = e.session_pk \
           WHERE s.status <> 'ended') \
         WHERE rn = 1 ORDER BY session_pk, source",
    );
    let hook = plan("SELECT MAX(received_at_ms) FROM claude_events WHERE source = 'hook'");
    let act = plan(
        "SELECT MIN(received_at_ms) FROM claude_events WHERE source = 'session_file' AND raw_status IS NOT NULL \
         AND status_after <> 'ended' AND received_at_ms > 0",
    );
    let cfg = plan("SELECT ts_ms, detail_json FROM event_log WHERE kind = 'claude_hook_config' ORDER BY ts_ms DESC, id DESC LIMIT 64");
    println!("PLAN last_by_source: {last:?}\nPLAN last_hook: {hook:?}\nPLAN activity_after: {act:?}\nPLAN last_install: {cfg:?}");
    assert!(last.iter().any(|l| l.contains("idx_claude_events_session")), "{last:?}");
    assert!(cfg.iter().any(|l| l.contains("idx_event_log_kind")), "{cfg:?}");
}
