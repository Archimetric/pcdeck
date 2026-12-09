//! Claude 세션 상태 머신 — 순수 함수 (MASTERPLAN-R4 D-4, 03 F-04.5·F-04.7·F-04.8).
//!
//! 입력(이전 상태·신호·시각) → 다음 상태. DB·시계·OS 를 보지 않는다. 기록은 [`super::ingest`] 가 한다.
//!
//! D-4 표 (DOC-ORACLE A-3·A-9·A-10 반영, "T1~T6 실행자는 DOC-ORACLE 반영 목록을 D-n 보다 우선")
//!
//! | 훅 이벤트 | 조건 | 다음 상태 |
//! |---|---|---|
//! | `SessionStart` | `source` = startup·resume·clear·fork·(모르는 값) | `idle` |
//! | `SessionStart` | `source` = compact, 이미 있는 세션 | **불변** (자동 압축은 작업 도중에도 일어난다 — 아래 판단 J-1) |
//! | `UserPromptSubmit` · `PreToolUse` | — | `working` |
//! | `PermissionRequest` | — | `waiting_input` |
//! | `Notification` | `permission_prompt`·`idle_prompt`·`elicitation_*`·`agent_needs_input` | `waiting_input` |
//! | `Notification` | 그 밖(`auth_success`·`agent_completed`·모르는 값 = `other`) | 불변(기록만) |
//! | `Stop` · `StopFailure` | — | `done` → `done_to_idle_sec` 뒤 `idle`([`on_tick`]) |
//! | `SessionEnd` | `reason` = clear·resume | `idle` (끝남으로 내리지 않음 — DOC-ORACLE "범위·추가 사실") |
//! | `SessionEnd` | 그 밖(logout·prompt_input_exit·other·모르는 값) | `ended` |
//! | (어느 이벤트든) | `agent_id` 있음(서브에이전트) | 불변, `last_seen` 만 갱신 |
//!
//! 처음 보는 세션에 "불변" 신호가 오면 행의 첫 상태는 `unknown` 이다(무엇인지 모른다 — 추측하지 않음).
//!
//! 세션 파일(IF-02, 비공식 형식): `busy` → `working`, `idle` → `idle`, 그 밖 → `unknown`. 프로세스 없음 → `ended`.
//!
//! 두 출처 합치기(F-04.7): 신호는 **자기 시각이 행의 `status_updated_at_ms` 이상일 때만** 상태를 바꾼다([`adopts`]).
//! 그래서 Esc 로 `Stop` 이 오지 않아도 세션 파일의 더 늦은 `idle` 이 이긴다(D-4 Esc ①). 프로세스 소멸(`ended`)만
//! 시각과 무관하게 이긴다(F-04.10 — 프로세스가 없으면 다른 값은 의미가 없다).
//!
//! 탈출구(차단 래치 플레이북): `unknown`·`ended`·`done` 어느 것도 래치가 아니다. 상태를 싣는 다음 신호 하나가
//! 표대로 곧바로 덮는다. `working` 이 `working_stale_min` 동안 신호가 없으면 `unknown` 으로 내려가고([`on_tick`]),
//! 그 뒤 첫 신호로 돌아온다. pid 를 모르는(훅으로만 본) 세션이 [`HOOK_ONLY_EXPIRE_MS`](24시간) 동안 신호가 없으면 `ended` 로
//! 닫고([`hook_only_expired`]), 그 세션도 다음 신호로 다시 열린다(R4-T5a).
//!
//! 판단 J-1 (미대조, CTO 확인 대상): `SessionStart(compact)` 를 "불변" 으로 둔 것은 D-4 의 "compact/resume 도 같은 세션
//! 이어 감" 을 따르되, 자동 압축이 응답 도중에 일어나면 `idle` 로 내려 칩이 작업 중을 놓치기 때문이다. resume 은
//! 새 프로세스의 시작이라 `idle` 그대로.

use std::fmt;

/// `claude_sessions.status` (03 §4.3 CHECK 순서 그대로).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SessionStatus {
    Working,
    WaitingInput,
    Done,
    Idle,
    Ended,
    Unknown,
}

impl SessionStatus {
    pub const ALL: [SessionStatus; 6] = [
        SessionStatus::Working,
        SessionStatus::WaitingInput,
        SessionStatus::Done,
        SessionStatus::Idle,
        SessionStatus::Ended,
        SessionStatus::Unknown,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SessionStatus::Working => "working",
            SessionStatus::WaitingInput => "waiting_input",
            SessionStatus::Done => "done",
            SessionStatus::Idle => "idle",
            SessionStatus::Ended => "ended",
            SessionStatus::Unknown => "unknown",
        }
    }

    pub fn parse(s: &str) -> Option<SessionStatus> {
        SessionStatus::ALL.into_iter().find(|v| v.as_str() == s)
    }
}

impl fmt::Display for SessionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// `claude_sessions.status_source`·`claude_events.source` (03 §4.3 CHECK).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalSource {
    Hook,
    SessionFile,
}

impl SignalSource {
    pub const ALL: [SignalSource; 2] = [SignalSource::Hook, SignalSource::SessionFile];

    pub fn as_str(self) -> &'static str {
        match self {
            SignalSource::Hook => "hook",
            SignalSource::SessionFile => "session_file",
        }
    }
}

/// 등록하는 훅 이벤트 8종 (DOC-ORACLE A-3: 8개 모두 현재 문서에 존재). 이름은 Claude Code 가 `hook_event_name` 에
/// 넣는 글자 그대로다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookEvent {
    SessionStart,
    UserPromptSubmit,
    PreToolUse,
    PermissionRequest,
    Notification,
    Stop,
    StopFailure,
    SessionEnd,
}

impl HookEvent {
    pub const ALL: [HookEvent; 8] = [
        HookEvent::SessionStart,
        HookEvent::UserPromptSubmit,
        HookEvent::PreToolUse,
        HookEvent::PermissionRequest,
        HookEvent::Notification,
        HookEvent::Stop,
        HookEvent::StopFailure,
        HookEvent::SessionEnd,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            HookEvent::SessionStart => "SessionStart",
            HookEvent::UserPromptSubmit => "UserPromptSubmit",
            HookEvent::PreToolUse => "PreToolUse",
            HookEvent::PermissionRequest => "PermissionRequest",
            HookEvent::Notification => "Notification",
            HookEvent::Stop => "Stop",
            HookEvent::StopFailure => "StopFailure",
            HookEvent::SessionEnd => "SessionEnd",
        }
    }

    /// 정확히 같은 글자만 받는다(대소문자 구분). 모르는 이름은 `None` — 수신기(T2)가 거부한다.
    pub fn parse(s: &str) -> Option<HookEvent> {
        HookEvent::ALL.into_iter().find(|v| v.as_str() == s)
    }
}

/// `Notification.notification_type` 의 분류 (DOC-ORACLE A-10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationClass {
    /// 사용자 입력을 기다림 → `waiting_input`
    WaitingInput,
    /// 기록만, 상태 불변
    RecordOnly,
}

/// 입력 대기로 보는 `notification_type` (정확히 같은 값). `elicitation_` 로 시작하는 값도 입력 대기다(아래).
pub const WAITING_NOTIFICATIONS: &[&str] = &["permission_prompt", "idle_prompt", "agent_needs_input"];
/// 기록만 하는, 이름을 아는 `notification_type`.
pub const RECORD_ONLY_NOTIFICATIONS: &[&str] = &["auth_success", "agent_completed"];
/// 입력 대기 접두사. 미대조(A-10 보충): DOC-ORACLE 은 목록이 있다고만 적고 `elicitation_*` 의 정확한 값들은 옮기지
/// 않았다 — 접두사로 받고, `claude_events.notification_type` 에는 식별자 모양일 때만 원문을 남긴다.
pub const ELICITATION_PREFIX: &str = "elicitation_";
/// 모르는 `notification_type` 을 기록할 때 쓰는 값 (D-4 "알 수 없는 값은 `other`").
pub const NOTIFICATION_OTHER: &str = "other";

/// `notification_type` 원문 → (분류, `claude_events.notification_type` 에 남길 값).
/// 남길 값은 아는 값이거나 `elicitation_` + 식별자(64바이트 이하) — 그 밖은 `other`(원문을 남기지 않는다).
pub fn classify_notification(raw: Option<&str>) -> (NotificationClass, &'static str, Option<String>) {
    let Some(raw) = raw else {
        return (NotificationClass::RecordOnly, NOTIFICATION_OTHER, None);
    };
    if let Some(known) = WAITING_NOTIFICATIONS.iter().find(|k| **k == raw) {
        return (NotificationClass::WaitingInput, known, None);
    }
    if let Some(known) = RECORD_ONLY_NOTIFICATIONS.iter().find(|k| **k == raw) {
        return (NotificationClass::RecordOnly, known, None);
    }
    if raw.len() > ELICITATION_PREFIX.len()
        && raw.starts_with(ELICITATION_PREFIX)
        && crate::event_log::is_identifier(raw, 64)
    {
        return (NotificationClass::WaitingInput, ELICITATION_PREFIX, Some(raw.to_owned()));
    }
    (NotificationClass::RecordOnly, NOTIFICATION_OTHER, None)
}

/// `classify_notification` 의 결과를 DB 에 남길 글자 하나로.
pub fn notification_label(raw: Option<&str>) -> String {
    let (_, label, exact) = classify_notification(raw);
    exact.unwrap_or_else(|| label.to_owned())
}

/// `SessionStart.source` (DOC-ORACLE A-3: startup·resume·clear·compact·fork).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartSource {
    Startup,
    Resume,
    Clear,
    Compact,
    Fork,
    Other,
}

impl StartSource {
    pub fn parse(raw: Option<&str>) -> StartSource {
        match raw {
            Some("startup") => StartSource::Startup,
            Some("resume") => StartSource::Resume,
            Some("clear") => StartSource::Clear,
            Some("compact") => StartSource::Compact,
            Some("fork") => StartSource::Fork,
            _ => StartSource::Other,
        }
    }
}

/// `SessionEnd.reason` (DOC-ORACLE: clear·resume·logout·prompt_input_exit·other).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    Clear,
    Resume,
    Logout,
    PromptInputExit,
    Other,
}

impl EndReason {
    pub fn parse(raw: Option<&str>) -> EndReason {
        match raw {
            Some("clear") => EndReason::Clear,
            Some("resume") => EndReason::Resume,
            Some("logout") => EndReason::Logout,
            Some("prompt_input_exit") => EndReason::PromptInputExit,
            _ => EndReason::Other,
        }
    }

    /// clear·resume 은 세션이 끝난 것이 아니다(같은 프로세스에서 이어 감).
    /// 미대조(A-15): `/clear` 뒤 `session_id` 가 유지되는지는 문서에 없다 — T5 실측. 새 id 로 바뀌면 옛 행은
    /// 세션 파일 대조(같은 `pid` 의 다른 `sessionId` → `ended`, [`super::ingest`])로 닫힌다.
    pub fn continues(self) -> bool {
        matches!(self, EndReason::Clear | EndReason::Resume)
    }
}

/// 상태 판정에 필요한 훅 신호의 사실만 (원문 문자열은 이미 분류됨).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HookFacts {
    pub event: HookEvent,
    /// `agent_id` 가 있었는가 (DOC-ORACLE A-9: "May be absent" — 없으면 본 세션)
    pub sub_agent: bool,
    pub notification: NotificationClass,
    pub start_source: StartSource,
    pub end_reason: EndReason,
}

impl HookFacts {
    pub fn new(event: HookEvent) -> HookFacts {
        HookFacts {
            event,
            sub_agent: false,
            notification: NotificationClass::RecordOnly,
            start_source: StartSource::Other,
            end_reason: EndReason::Other,
        }
    }
}

/// 훅 신호 하나가 말하는 상태. `None` = 상태 정보 없음(불변).
pub fn hook_target(prev: Option<SessionStatus>, f: &HookFacts) -> Option<SessionStatus> {
    if f.sub_agent {
        return None;
    }
    match f.event {
        HookEvent::SessionStart => match (f.start_source, prev) {
            (StartSource::Compact, Some(_)) => None,
            _ => Some(SessionStatus::Idle),
        },
        HookEvent::UserPromptSubmit | HookEvent::PreToolUse => Some(SessionStatus::Working),
        HookEvent::PermissionRequest => Some(SessionStatus::WaitingInput),
        HookEvent::Notification => match f.notification {
            NotificationClass::WaitingInput => Some(SessionStatus::WaitingInput),
            NotificationClass::RecordOnly => None,
        },
        HookEvent::Stop | HookEvent::StopFailure => Some(SessionStatus::Done),
        HookEvent::SessionEnd => {
            if f.end_reason.continues() {
                Some(SessionStatus::Idle)
            } else {
                Some(SessionStatus::Ended)
            }
        }
    }
}

/// 한 신호를 적용한 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// 적용 뒤 상태(행의 `status`).
    pub status: SessionStatus,
    /// 상태가 실제로 바뀌었는가(이전 상태가 없던 새 행도 `true`).
    pub changed: bool,
    /// 이 신호가 상태를 정했는가(`status_source`·`status_updated_at_ms` 를 이 신호로 갱신할지).
    pub adopted: bool,
}

/// 신호 시각이 행의 상태 시각 이상이면 그 신호가 상태를 정할 수 있다(F-04.7 "더 늦게 갱신된 쪽").
pub fn adopts(row_updated_at_ms: Option<i64>, signal_at_ms: i64) -> bool {
    row_updated_at_ms.is_none_or(|t| signal_at_ms >= t)
}

/// 상태를 싣는 신호(`target`)를 이전 상태에 적용한다. `target = None`(불변 신호)이면 이전 상태 그대로, 이전 상태가
/// 없으면 `unknown`.
pub fn step(prev: Option<SessionStatus>, row_updated_at_ms: Option<i64>, target: Option<SessionStatus>, signal_at_ms: i64) -> Step {
    match (target, prev) {
        (Some(next), _) if adopts(row_updated_at_ms, signal_at_ms) => {
            Step { status: next, changed: prev != Some(next), adopted: true }
        }
        (_, Some(p)) => Step { status: p, changed: false, adopted: false },
        (_, None) => Step { status: SessionStatus::Unknown, changed: true, adopted: false },
    }
}

/// 훅 신호 적용 = [`hook_target`] + [`step`].
pub fn apply_hook(prev: Option<SessionStatus>, row_updated_at_ms: Option<i64>, f: &HookFacts, signal_at_ms: i64) -> Step {
    step(prev, row_updated_at_ms, hook_target(prev, f), signal_at_ms)
}

/// 세션 파일 `status` 원문 → 상태. 관측된 값(`busy`·`idle`, docs/plan/00-brief.md, 버전 2.1.318) 외는 `None`
/// (= `unknown` + `claude_signal_unknown(reason=unknown_status)`).
pub fn file_status(raw: &str) -> Option<SessionStatus> {
    match raw {
        "busy" => Some(SessionStatus::Working),
        "idle" => Some(SessionStatus::Idle),
        _ => None,
    }
}

/// 수집기 틱의 시간 규칙 설정 (설정 키 `claude_done_to_idle_sec`·`claude_working_stale_min`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickRules {
    pub done_to_idle_ms: i64,
    pub working_stale_ms: i64,
}

impl Default for TickRules {
    fn default() -> Self {
        TickRules { done_to_idle_ms: 10_000, working_stale_ms: 30 * 60_000 }
    }
}

/// 시간만으로 일어나는 전환(새 타이머 스레드 없이 수집기 틱에서 시각 비교 — D-4).
/// - `done` 이 `done_to_idle_ms` 이상 지남 → `idle`
/// - `working` 인데 마지막 신호(`last_seen_at_ms`)로부터 `working_stale_ms` 이상 → `unknown` (래치 아님)
pub fn on_tick(status: SessionStatus, status_updated_at_ms: Option<i64>, last_seen_at_ms: i64, now_ms: i64, rules: &TickRules) -> Option<SessionStatus> {
    match status {
        SessionStatus::Done => {
            let since = status_updated_at_ms.unwrap_or(last_seen_at_ms);
            (now_ms.saturating_sub(since) >= rules.done_to_idle_ms).then_some(SessionStatus::Idle)
        }
        SessionStatus::Working => {
            (now_ms.saturating_sub(last_seen_at_ms) >= rules.working_stale_ms).then_some(SessionStatus::Unknown)
        }
        _ => None,
    }
}

/// 훅으로만 본 세션(pid 모름)의 만료 시간 = 마지막 신호 뒤 24시간 (R4-T5a, T4a 후속).
///
/// 근거: pid 를 아는 세션은 프로세스 소멸(F-04.10)로 닫히지만, 세션 파일을 한 번도 못 본 세션(형식 변화·폴링 꺼짐)은
/// `SessionEnd` 가 오지 않으면(강제 종료·전원 끊김 — DOC-ORACLE A-5 의 SessionEnd 1.5초 예산도 넘길 수 있음) 칩 숫자에
/// 영원히 남는다. 24시간을 고른 이유:
/// - `claude_working_stale_min` 의 상한(240분 = 4시간, D-9)보다 충분히 길다 → `working` → (stale) `unknown` → (만료) `ended`
///   순서가 늘 지켜지고, 만료가 stale 판정을 앞지르지 않는다.
/// - 터미널을 열어 둔 채 밤을 넘기는 세션(8~16시간 무신호)은 아직 살아 있을 수 있어 그보다 짧게 잡지 않는다.
/// - 래치가 아니다: 만료된 세션도 다음 신호 하나로 표대로 다시 열린다([`step`] — `ended` 도 시각이 늦은 신호가 덮는다).
///   그래서 길게 잡아도 잘못 닫은 비용은 "다음 신호 전까지 칩에서 빠짐" 뿐이다.
///
/// 설정 키를 새로 만들지 않는다(D-9 의 6개 그대로) — 이 값은 사용자가 고를 값이 아니라 고아 행 청소 기준이다.
pub const HOOK_ONLY_EXPIRE_MS: i64 = 24 * 60 * 60 * 1000;

/// 훅 전용 세션 만료 판정(순수): pid 를 모르고(`pid_known == false`), 아직 `ended` 가 아니며, 마지막 신호(`last_seen_at_ms`)로부터
/// [`HOOK_ONLY_EXPIRE_MS`] 이상 지났으면 `ended` 로 닫는다.
pub fn hook_only_expired(pid_known: bool, status: SessionStatus, last_seen_at_ms: i64, now_ms: i64) -> bool {
    !pid_known && status != SessionStatus::Ended && now_ms.saturating_sub(last_seen_at_ms) >= HOOK_ONLY_EXPIRE_MS
}

/// F-04.8: 작업 중에서 완료 또는 입력 대기로 바뀌면 칩을 3초 강조한다.
pub fn flashes(from: Option<SessionStatus>, to: SessionStatus) -> bool {
    from == Some(SessionStatus::Working) && matches!(to, SessionStatus::Done | SessionStatus::WaitingInput)
}
