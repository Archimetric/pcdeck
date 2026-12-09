//! R4-T1 상태 머신 순수 함수 — MASTERPLAN-R4 D-4 표의 행마다 한 시험 + 서브에이전트·Esc·stale→unknown 탈출·
//! `done→idle`·출처 합치기(F-04.7)·강조(F-04.8). DB·OS 를 쓰지 않는다.

use pcdeck_core::claude::state::{
    self, EndReason, HookEvent, HookFacts, NotificationClass, SessionStatus as S, StartSource, TickRules,
};

fn facts(event: HookEvent) -> HookFacts {
    HookFacts::new(event)
}

fn note(kind: &str) -> HookFacts {
    let mut f = facts(HookEvent::Notification);
    f.notification = state::classify_notification(Some(kind)).0;
    f
}

/// 어떤 이전 상태에서든 같은 목표로 가는 신호인지 확인한다(없음 포함).
fn always_goes_to(f: &HookFacts, want: S) {
    for prev in [None, Some(S::Working), Some(S::WaitingInput), Some(S::Done), Some(S::Idle), Some(S::Ended), Some(S::Unknown)] {
        let st = state::apply_hook(prev, Some(100), f, 200);
        assert_eq!(st.status, want, "{:?} from {prev:?}", f.event);
        assert!(st.adopted);
        assert_eq!(st.changed, prev != Some(want));
    }
}

fn keeps_state(f: &HookFacts) {
    for prev in [S::Working, S::WaitingInput, S::Done, S::Idle, S::Ended, S::Unknown] {
        let st = state::apply_hook(Some(prev), Some(100), f, 200);
        assert_eq!((st.status, st.changed, st.adopted), (prev, false, false), "{:?} from {prev:?}", f.event);
    }
    // 처음 보는 세션 → unknown(추측하지 않음)
    let st = state::apply_hook(None, None, f, 200);
    assert_eq!((st.status, st.adopted), (S::Unknown, false));
}

// ---- D-4 표 행 1: SessionStart → idle ----
#[test]
fn d4_row1_session_start_goes_idle() {
    for src in ["startup", "resume", "clear", "fork", "모르는값"] {
        let mut f = facts(HookEvent::SessionStart);
        f.start_source = StartSource::parse(Some(src));
        always_goes_to(&f, S::Idle);
    }
}

// ---- D-4 행 1 보충(판단 J-1): SessionStart(compact) — 이미 있는 세션은 불변, 새 세션은 idle ----
#[test]
fn d4_row1_compact_keeps_existing_session() {
    let mut f = facts(HookEvent::SessionStart);
    f.start_source = StartSource::Compact;
    for prev in [S::Working, S::WaitingInput, S::Done, S::Idle] {
        let st = state::apply_hook(Some(prev), Some(100), &f, 200);
        assert_eq!(st.status, prev, "자동 압축이 작업 중을 idle 로 내리지 않는다");
    }
    assert_eq!(state::apply_hook(None, None, &f, 200).status, S::Idle);
}

// ---- 행 2: UserPromptSubmit → working ----
#[test]
fn d4_row2_user_prompt_submit_goes_working() {
    always_goes_to(&facts(HookEvent::UserPromptSubmit), S::Working);
}

// ---- 행 3: PreToolUse → working ----
#[test]
fn d4_row3_pre_tool_use_goes_working() {
    always_goes_to(&facts(HookEvent::PreToolUse), S::Working);
}

// ---- 행 4: PermissionRequest → waiting_input ----
#[test]
fn d4_row4_permission_request_goes_waiting() {
    always_goes_to(&facts(HookEvent::PermissionRequest), S::WaitingInput);
}

// ---- 행 5: Notification(입력 대기 종류) → waiting_input ----
#[test]
fn d4_row5_waiting_notifications_go_waiting() {
    for k in ["permission_prompt", "idle_prompt", "agent_needs_input", "elicitation_dialog", "elicitation_x"] {
        assert_eq!(state::classify_notification(Some(k)).0, NotificationClass::WaitingInput, "{k}");
        always_goes_to(&note(k), S::WaitingInput);
    }
}

// ---- 행 5 보충: 그 밖의 Notification → 기록만, 상태 불변. 모르는 값은 other 로 기록 ----
#[test]
fn d4_row5_other_notifications_record_only() {
    for k in ["auth_success", "agent_completed", "새로운_종류", "elicitation_", "elicitation_bad value", ""] {
        assert_eq!(state::classify_notification(Some(k)).0, NotificationClass::RecordOnly, "{k:?}");
        keeps_state(&note(k));
    }
    assert_eq!(state::notification_label(Some("auth_success")), "auth_success");
    assert_eq!(state::notification_label(Some("permission_prompt")), "permission_prompt");
    assert_eq!(state::notification_label(Some("elicitation_dialog")), "elicitation_dialog");
    assert_eq!(state::notification_label(Some("새로운_종류")), "other", "모르는 값의 원문은 남기지 않는다");
    assert_eq!(state::notification_label(Some("elicitation_bad value")), "other");
    assert_eq!(state::notification_label(None), "other");
}

// ---- 행 6: Stop → done ----
#[test]
fn d4_row6_stop_goes_done() {
    always_goes_to(&facts(HookEvent::Stop), S::Done);
}

// ---- 행 7: StopFailure → done ----
#[test]
fn d4_row7_stop_failure_goes_done() {
    always_goes_to(&facts(HookEvent::StopFailure), S::Done);
}

// ---- 행 8: SessionEnd → ended (clear·resume 은 끝남 아님 — DOC-ORACLE) ----
#[test]
fn d4_row8_session_end_goes_ended_except_clear_resume() {
    for r in ["logout", "prompt_input_exit", "other", "모르는값"] {
        let mut f = facts(HookEvent::SessionEnd);
        f.end_reason = EndReason::parse(Some(r));
        always_goes_to(&f, S::Ended);
    }
    let mut f = facts(HookEvent::SessionEnd);
    f.end_reason = EndReason::parse(None);
    always_goes_to(&f, S::Ended);
    for r in ["clear", "resume"] {
        let mut f = facts(HookEvent::SessionEnd);
        f.end_reason = EndReason::parse(Some(r));
        assert!(f.end_reason.continues());
        always_goes_to(&f, S::Idle);
    }
}

// ---- 행 9: agent_id 있음(서브에이전트) → 어느 이벤트든 상태 불변 ----
#[test]
fn d4_row9_sub_agent_never_changes_state() {
    for ev in HookEvent::ALL {
        let mut f = facts(ev);
        f.sub_agent = true;
        f.notification = NotificationClass::WaitingInput;
        keeps_state(&f);
    }
}

// ---- 이벤트 이름: 정확히 같은 글자만 ----
#[test]
fn hook_event_names_are_exact() {
    for ev in HookEvent::ALL {
        assert_eq!(HookEvent::parse(ev.as_str()), Some(ev));
    }
    for bad in ["stop", "STOP", "SubagentStop", "PostToolUse", " Stop", ""] {
        assert_eq!(HookEvent::parse(bad), None, "{bad:?}");
    }
}

// ---- 세션 파일 status 매핑 ----
#[test]
fn session_file_status_mapping() {
    assert_eq!(state::file_status("busy"), Some(S::Working));
    assert_eq!(state::file_status("idle"), Some(S::Idle));
    for bad in ["Busy", "waiting", "", "done"] {
        assert_eq!(state::file_status(bad), None, "{bad:?}");
    }
}

// ---- F-04.7: 더 늦게 갱신된 쪽이 이긴다(같은 시각이면 뒤에 온 신호) ----
#[test]
fn later_signal_wins_older_is_recorded_but_ignored() {
    let st = state::step(Some(S::WaitingInput), Some(500), Some(S::Working), 400);
    assert_eq!((st.status, st.changed, st.adopted), (S::WaitingInput, false, false), "더 이른 신호는 상태를 못 바꾼다");
    let st = state::step(Some(S::WaitingInput), Some(500), Some(S::Working), 500);
    assert_eq!((st.status, st.adopted), (S::Working, true));
    let st = state::step(None, None, Some(S::Idle), 1);
    assert_eq!((st.status, st.changed, st.adopted), (S::Idle, true, true));
}

// ---- Esc 중단 ①: Stop 이 오지 않아도 세션 파일의 더 늦은 idle 이 이긴다 ----
#[test]
fn esc_interrupt_recovers_via_later_session_file_idle() {
    let working = state::apply_hook(None, None, &facts(HookEvent::UserPromptSubmit), 1_000);
    assert_eq!(working.status, S::Working);
    // Esc → Stop 없음. 세션 파일이 2_000 에 idle
    let st = state::step(Some(working.status), Some(1_000), state::file_status("idle"), 2_000);
    assert_eq!(st.status, S::Idle);
}

// ---- Esc 중단 ②: idle_prompt 알림 → 입력 대기 ----
#[test]
fn esc_interrupt_recovers_via_idle_prompt() {
    let st = state::apply_hook(Some(S::Working), Some(1_000), &note("idle_prompt"), 61_000);
    assert_eq!(st.status, S::WaitingInput);
}

// ---- Esc 중단 ③ + 탈출: working 이 stale 분 동안 무신호 → unknown, 다음 신호 하나로 복귀(래치 아님) ----
#[test]
fn stale_working_goes_unknown_and_next_signal_escapes() {
    let rules = TickRules { done_to_idle_ms: 10_000, working_stale_ms: 30 * 60_000 };
    let t0 = 1_000_000;
    assert_eq!(state::on_tick(S::Working, Some(t0), t0, t0 + 30 * 60_000 - 1, &rules), None, "경계 직전은 그대로");
    assert_eq!(state::on_tick(S::Working, Some(t0), t0, t0 + 30 * 60_000, &rules), Some(S::Unknown));
    // 다음 신호 하나로 즉시 정상 상태
    let back_at = t0 + 31 * 60_000;
    for (f, want) in [
        (facts(HookEvent::UserPromptSubmit), S::Working),
        (facts(HookEvent::PreToolUse), S::Working),
        (facts(HookEvent::Stop), S::Done),
        (note("permission_prompt"), S::WaitingInput),
        (facts(HookEvent::SessionStart), S::Idle),
    ] {
        let st = state::apply_hook(Some(S::Unknown), Some(t0 + 30 * 60_000), &f, back_at);
        assert_eq!(st.status, want, "unknown 에서 {:?} 로 탈출", f.event);
    }
    assert_eq!(state::step(Some(S::Unknown), Some(t0 + 30 * 60_000), state::file_status("busy"), back_at).status, S::Working);
    // 신호가 계속 오면(서브에이전트 포함 — last_seen 갱신) stale 로 내려가지 않는다
    assert_eq!(state::on_tick(S::Working, Some(t0), t0 + 29 * 60_000, t0 + 40 * 60_000, &rules), None);
}

// ---- done → (10초) idle ----
#[test]
fn done_goes_idle_after_ten_seconds() {
    let rules = TickRules::default();
    assert_eq!(rules.done_to_idle_ms, 10_000);
    assert_eq!(state::on_tick(S::Done, Some(5_000), 5_000, 14_999, &rules), None);
    assert_eq!(state::on_tick(S::Done, Some(5_000), 5_000, 15_000, &rules), Some(S::Idle));
    for s in [S::WaitingInput, S::Idle, S::Ended, S::Unknown] {
        assert_eq!(state::on_tick(s, Some(0), 0, i64::MAX, &rules), None, "{s} 는 시간으로 바뀌지 않는다");
    }
}

// ---- ended 도 래치가 아니다: 같은 세션의 다음 신호가 다시 연다 ----
#[test]
fn ended_is_not_a_latch() {
    let st = state::apply_hook(Some(S::Ended), Some(100), &facts(HookEvent::SessionStart), 200);
    assert_eq!(st.status, S::Idle);
    let st = state::apply_hook(Some(S::Ended), Some(100), &facts(HookEvent::UserPromptSubmit), 200);
    assert_eq!(st.status, S::Working);
}

// ---- F-04.8: 작업 중 → 완료/입력 대기만 강조 ----
#[test]
fn flash_only_from_working_to_done_or_waiting() {
    assert!(state::flashes(Some(S::Working), S::Done));
    assert!(state::flashes(Some(S::Working), S::WaitingInput));
    assert!(!state::flashes(Some(S::Working), S::Idle));
    assert!(!state::flashes(Some(S::Idle), S::Done));
    assert!(!state::flashes(None, S::WaitingInput));
    assert!(!state::flashes(Some(S::WaitingInput), S::WaitingInput));
}

// ---- AC-22 이벤트 열(순수 함수판) ----
#[test]
fn ac22_sequence_pure() {
    let rules = TickRules::default();
    let mut cur: Option<S> = None;
    let mut at: Option<i64> = None;
    let mut seen = Vec::new();
    for (i, f) in [
        facts(HookEvent::UserPromptSubmit),
        facts(HookEvent::PreToolUse),
        note("permission_prompt"),
        facts(HookEvent::UserPromptSubmit),
        facts(HookEvent::Stop),
    ]
    .iter()
    .enumerate()
    {
        let t = 1_000 + i as i64 * 1_000;
        let st = state::apply_hook(cur, at, f, t);
        cur = Some(st.status);
        at = Some(t);
        seen.push(st.status);
    }
    assert_eq!(seen, vec![S::Working, S::Working, S::WaitingInput, S::Working, S::Done]);
    assert_eq!(state::on_tick(S::Done, at, 5_000, 5_000 + 10_000, &rules), Some(S::Idle));
}

// ---- R4-T5a: 훅 전용 세션 만료(순수) ----
#[test]
fn hook_only_expiry_rule() {
    let d = state::HOOK_ONLY_EXPIRE_MS;
    // 만료는 stale 상한(240분)보다 늘 늦다 → working → unknown → ended 순서
    assert!(d > 240 * 60_000);
    assert!(!state::hook_only_expired(false, S::Idle, 0, d - 1));
    assert!(state::hook_only_expired(false, S::Idle, 0, d));
    for s in [S::Working, S::WaitingInput, S::Done, S::Idle, S::Unknown] {
        assert!(state::hook_only_expired(false, s, 0, d), "{s}");
        assert!(!state::hook_only_expired(true, s, 0, i64::MAX), "pid 를 알면 이 규칙 밖({s})");
    }
    assert!(!state::hook_only_expired(false, S::Ended, 0, i64::MAX), "이미 ended");
    // 만료 뒤에도 래치가 아니다(ended_is_not_a_latch 와 같은 길)
    assert_eq!(state::apply_hook(Some(S::Ended), Some(d), &facts(HookEvent::Notification), d + 1).status, S::Ended, "상태 없는 신호는 그대로");
    assert_eq!(state::apply_hook(Some(S::Ended), Some(d), &note("idle_prompt"), d + 1).status, S::WaitingInput);
}
