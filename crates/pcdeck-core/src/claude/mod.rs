//! Claude Code 상태 칩의 코어 (원장 R-006, MASTERPLAN-R4 R4-T1 — 03 F-04, IF-02).
//!
//! | 모듈 | 내용 |
//! |---|---|
//! | [`state`] | 상태 머신 순수 함수 — D-4 표, 서브에이전트·Esc·stale→`unknown`·`done→idle` |
//! | [`sessions`] | 세션 파일 보조 읽기(IF-02, D-6) — 열기 지점 1곳, 64 KiB 상한, pid 생성 시각 대조 |
//! | [`ingest`] | 신호 → 상태 → `claude_sessions`·`claude_events`, 틱, 7일 정리 |
//! | [`mask`] | `cwd`·`name` 의 비밀 모양 가림 |
//! | [`signals`] | 출처별 마지막 신호 질의, 연결 카드의 "연결했지만 신호 없음" 판정(R4-T5a) |
//!
//! 이 모듈은 Claude Code 에 아무것도 보내지 않는다(F-04.9 — 표시까지만). 설정 파일 병합(T3)·중계기·수신기(T2)는
//! 다른 회차다.
//!
//! 외부 의미의 근거 = `docs/r4/DOC-ORACLE.md`(R4-T0, 2026-11-11). 그 문서가 확인하지 않은 가정은 코드에
//! "미대조(A-n)" 로 적었다:
//! - A-15 `/clear` 뒤 `session_id` 유지 여부 (state.rs `EndReason::continues`)
//! - A-16 한 프로세스 = 한 번에 한 세션 (ingest.rs `close_other_sessions_of_pid`)
//! - A-10 보충 `elicitation_*` 의 정확한 값 목록 (state.rs `ELICITATION_PREFIX`)
//! - A-S1 세션 파일 위치·이름·키·`status` 값 — 비공식 형식, 관측만 (sessions.rs 머리말)
//! - A-S2 `statusUpdatedAt` 단위 = Unix 밀리초 (sessions.rs `STATUS_UPDATED_AT_MIN_MS`)

/// Claude Code 사용자 설정 파일 병합·원복(R4-T3 — D-5 원문 조각 편집, 되돌림 기록, 원자적 교체)
pub mod hookcfg;
pub mod ingest;
pub mod mask;
/// 훅 수신기(R4-T2 — D-2 이름 있는 파이프·토큰 검사·`hook_rejected` 집계)와 중계기 쪽 클라이언트
pub mod receiver;
pub mod sessions;
/// 출처별 마지막 신호 질의·"연결했지만 신호 없음" 판정(R4-T5a)
pub mod signals;
pub mod state;
/// 설치 토큰(R4-T2 — D-3 DPAPI 파일)
pub mod token;

use crate::settings::defs::{self, CONSUMER_CLAUDE};
use crate::settings::store::{self, SettingError};
use rusqlite::Connection;

pub use state::{SessionStatus, TickRules};

/// 설정 키 6개 (MASTERPLAN-R4 D-9 이름 그대로). 소비 모듈 = [`CONSUMER_CLAUDE`].
pub const KEY_CHIP_ENABLED: &str = "claude_chip_enabled";
pub const KEY_CHIP_ESTIMATE: &str = "claude_chip_estimate";
pub const KEY_DONE_TO_IDLE_SEC: &str = "claude_done_to_idle_sec";
pub const KEY_SESSION_POLL_SEC: &str = "claude_session_poll_sec";
pub const KEY_WORKING_STALE_MIN: &str = "claude_working_stale_min";
pub const KEY_CHIP_SOUND: &str = "claude_chip_sound";
pub const KEYS: [&str; 6] =
    [KEY_CHIP_ENABLED, KEY_CHIP_ESTIMATE, KEY_DONE_TO_IDLE_SEC, KEY_SESSION_POLL_SEC, KEY_WORKING_STALE_MIN, KEY_CHIP_SOUND];

/// Claude 칩이 쓰는 설정 값.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClaudeSettings {
    pub chip_enabled: bool,
    pub chip_estimate: bool,
    pub done_to_idle_sec: u32,
    pub session_poll_sec: u32,
    pub working_stale_min: u32,
    pub chip_sound: bool,
}

impl Default for ClaudeSettings {
    fn default() -> Self {
        ClaudeSettings {
            chip_enabled: true,
            chip_estimate: true,
            done_to_idle_sec: 10,
            session_poll_sec: 5,
            working_stale_min: 30,
            chip_sound: false,
        }
    }
}

impl ClaudeSettings {
    /// DB 에서 읽는다. 저장 값이 검사를 통과하지 못하면(손으로 고친 경우) 그 키는 기본값.
    pub fn load(conn: &Connection) -> Result<ClaudeSettings, SettingError> {
        let get = |key: &str| -> Result<String, SettingError> {
            let entry = store::entry(conn, key)?;
            let def = defs::def(key).ok_or(SettingError::UnknownKey)?;
            Ok(if (def.validate)(&entry.value).is_ok() { entry.value } else { def.default.to_owned() })
        };
        let d = ClaudeSettings::default();
        let num = |v: String, fallback: u32| v.parse::<u32>().unwrap_or(fallback);
        Ok(ClaudeSettings {
            chip_enabled: get(KEY_CHIP_ENABLED)? == "1",
            chip_estimate: get(KEY_CHIP_ESTIMATE)? == "1",
            done_to_idle_sec: num(get(KEY_DONE_TO_IDLE_SEC)?, d.done_to_idle_sec),
            session_poll_sec: num(get(KEY_SESSION_POLL_SEC)?, d.session_poll_sec),
            working_stale_min: num(get(KEY_WORKING_STALE_MIN)?, d.working_stale_min),
            chip_sound: get(KEY_CHIP_SOUND)? == "1",
        })
    }

    /// 상태 머신 틱 규칙.
    pub fn tick_rules(&self) -> TickRules {
        TickRules {
            done_to_idle_ms: i64::from(self.done_to_idle_sec) * 1_000,
            working_stale_ms: i64::from(self.working_stale_min) * 60_000,
        }
    }

    /// 설정 키 → 이 구조체가 실제로 쓰는 값(IF-08 ack 의 `effective_value`).
    pub fn effective(&self, key: &str) -> Option<String> {
        let b = |v: bool| if v { "1".to_owned() } else { "0".to_owned() };
        Some(match key {
            KEY_CHIP_ENABLED => b(self.chip_enabled),
            KEY_CHIP_ESTIMATE => b(self.chip_estimate),
            KEY_DONE_TO_IDLE_SEC => self.done_to_idle_sec.to_string(),
            KEY_SESSION_POLL_SEC => self.session_poll_sec.to_string(),
            KEY_WORKING_STALE_MIN => self.working_stale_min.to_string(),
            KEY_CHIP_SOUND => b(self.chip_sound),
            _ => return None,
        })
    }
}

/// 소비 모듈의 적용 확인(IF-08 #3): 적용 대기인 Claude 키를 이 값으로 ack 한다. 반환 = ack 한 키 수.
/// 부르는 쪽(T2 수신 스레드·T4a 막대)이 값을 실제로 반영한 **뒤에** 부른다.
pub fn ack_pending(conn: &mut Connection, applied: &ClaudeSettings, now_ms: i64) -> Result<usize, SettingError> {
    let mut n = 0;
    for key in KEYS {
        let entry = store::entry(conn, key)?;
        if entry.state != Some(store::ApplyState::Pending) {
            continue;
        }
        let Some(effective) = applied.effective(key) else { continue };
        if store::ack(conn, key, &effective, CONSUMER_CLAUDE, now_ms)? == store::AckOutcome::Applied {
            n += 1;
        }
    }
    Ok(n)
}
