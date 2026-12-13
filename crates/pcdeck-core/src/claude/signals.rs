//! 출처별 마지막 신호 질의와 "연결했지만 신호 없음" 판정 (R4-T5a — T4a·T4b 후속, MASTERPLAN-R4 D-5 "설치 후 확인"·D-8).
//!
//! | 함수 | 쓰는 곳 |
//! |---|---|
//! | [`last_by_source`] | 막대 Claude 카드(F-04.7 두 출처 값) — 열린 세션마다 훅·세션 파일의 마지막 값을 **질의 한 번**으로 |
//! | [`hook_signal_facts`] | 대시보드 연결 카드(`claude.hook_status.signal`) — 마지막 훅 신호 시각·연결 시각·그 뒤 세션 활동 |
//! | [`signal_report`] | 위 사실 + 연결 상태 + 수신기 동작 여부 → 판정(순수) |
//!
//! 판정 규칙 (D-5 "연결 뒤 세션 파일에 활동이 있는데 5분 동안 훅 신호가 0 이면 '연결했지만 신호가 없습니다'"):
//! - 기준점 = max(마지막 연결 시각, 마지막 훅 신호 시각). 연결 시각 = `event_log(claude_hook_config, event=install)` 의 마지막 시각.
//! - 기준점 **뒤** 첫 세션 파일 활동(형식 안의 `status` 를 읽은 신호 — 프로세스 소멸·같은 pid 정리는 활동이 아님)이 있고,
//!   그로부터 [`SILENT_AFTER_MS`](5분)이 지났으면 = 그 활동 뒤로 훅 신호가 한 번도 오지 않았다 → `silent`.
//!   (훅 신호가 기준점을 그 활동 뒤로 옮기므로 "활동 뒤 훅 신호 없음" 이 식에 들어 있다.)
//! - 기준점이 훅 신호이면 [`FILE_ECHO_GRACE_MS`] 안의 세션 파일 신호는 세지 않는다 — 같은 사건(턴 끝 Stop → 파일 idle)을
//!   폴러가 몇 초 늦게 읽은 반향이라 "훅 뒤 활동" 이 아니다. 기준점이 연결 시각이면 유예 없이 바로 센다.
//! - 연결 전의 세션 활동은 세지 않는다(기준점이 연결 시각 이상) — 연결 직후 옛 활동으로 경고가 뜨지 않게.
//! - 수신기가 돌지 않으면(칩 꺼짐·안전 모드·시작 실패) 신호가 올 수 없으므로 판정하지 않고 `not_receiving`.
//!   이때는 세션 폴링도 돌지 않아 활동 자체가 쌓이지 않는다(`claude_ui` 켜짐 조건이 같다).
//!
//! 이 모듈은 읽기만 한다. 파일을 열지 않는다(DB 질의만).

use super::state::{self, SessionStatus, SignalSource};
use crate::event_log::EventKind;
use crate::json::{self, Value};
use crate::settings::defs::CLAUDE_POLL_MAX_SEC;
use rusqlite::{Connection, OptionalExtension, params};

/// D-5 "5분 동안 훅 신호가 0 이면".
pub const SILENT_AFTER_MS: i64 = 5 * 60_000;
/// 훅 다음에 같은 사건을 세션 파일 폴링이 늦게 읽어 들인 반향의 유예 — 가장 느린 폴링 주기
/// (`claude_session_poll_sec` 상한 [`CLAUDE_POLL_MAX_SEC`]) 두 번 + 여유 15초. 이 안의 세션 파일 신호는 "훅 뒤 활동" 이
/// 아니다(R-045 지적 10).
pub const FILE_ECHO_GRACE_MS: i64 = 2 * CLAUDE_POLL_MAX_SEC as i64 * 1_000 + 15_000;
/// 연결 시각을 찾을 때 거슬러 보는 `claude_hook_config` 기록 수(연결·해제·복구가 섞여 있다).
const CONFIG_LOOKBACK: i64 = 64;

/// 열린 세션 하나의 출처별 마지막 값 (F-04.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceLast {
    pub session_pk: i64,
    /// 마지막 훅 신호를 적용한 뒤 상태와 그 수신 시각
    pub hook: Option<(SessionStatus, i64)>,
    /// 마지막 세션 파일 신호의 값(원래 `status` 를 상태로 — 형식 밖이면 적용 뒤 상태)과 그 수신 시각
    pub file: Option<(SessionStatus, i64)>,
}

impl SourceLast {
    /// 두 출처 값이 모두 있으면 (훅, 세션 파일).
    pub fn pair(&self) -> Option<(SessionStatus, SessionStatus)> {
        Some((self.hook?.0, self.file?.0))
    }
}

/// `ended` 가 아닌 세션마다 출처별 마지막 신호(세션 id 순). 신호가 한 출처뿐이면 다른 쪽은 `None`.
/// 질의 한 번 — 세션마다 `load_events` 를 부르지 않는다(T4a 후속).
pub fn last_by_source(conn: &Connection) -> rusqlite::Result<Vec<SourceLast>> {
    let mut stmt = conn.prepare(
        "SELECT session_pk, source, raw_status, status_after, received_at_ms FROM ( \
           SELECT e.session_pk, e.source, e.raw_status, e.status_after, e.received_at_ms, \
                  ROW_NUMBER() OVER (PARTITION BY e.session_pk, e.source ORDER BY e.received_at_ms DESC, e.id DESC) AS rn \
           FROM claude_events e JOIN claude_sessions s ON s.id = e.session_pk \
           WHERE s.status <> 'ended') \
         WHERE rn = 1 ORDER BY session_pk, source",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, i64>(4)?,
        ))
    })?;
    let mut out: Vec<SourceLast> = Vec::new();
    for row in rows {
        let (pk, source, raw, after, at) = row?;
        let after = after.as_deref().and_then(SessionStatus::parse);
        let idx = match out.last() {
            Some(l) if l.session_pk == pk => out.len() - 1,
            _ => {
                out.push(SourceLast { session_pk: pk, hook: None, file: None });
                out.len() - 1
            }
        };
        if source == SignalSource::Hook.as_str() {
            out[idx].hook = after.map(|s| (s, at));
        } else if source == SignalSource::SessionFile.as_str() {
            out[idx].file = raw.as_deref().and_then(state::file_status).or(after).map(|s| (s, at));
        }
    }
    Ok(out)
}

/// 연결 카드 판정에 쓰는 DB 사실들.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HookSignalFacts {
    /// 마지막 훅 신호 수신 시각(7일 보존 안)
    pub last_hook_ms: Option<i64>,
    /// 마지막 연결(`claude_hook_config` event=install) 시각
    pub connected_at_ms: Option<i64>,
    /// 기준점(max(연결, 마지막 훅 신호) — 훅이면 반향 유예만큼 뒤) 뒤 첫 세션 파일 활동 시각
    pub activity_after_ms: Option<i64>,
}

/// 마지막 연결 시각 — `claude_hook_config` 기록을 최근부터 거슬러 `event=install` 을 찾는다.
fn last_install_ms(conn: &Connection) -> rusqlite::Result<Option<i64>> {
    let mut stmt =
        conn.prepare("SELECT ts_ms, detail_json FROM event_log WHERE kind = ?1 ORDER BY ts_ms DESC, id DESC LIMIT ?2")?;
    let rows = stmt.query_map(params![EventKind::ClaudeHookConfig.as_str(), CONFIG_LOOKBACK], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?))
    })?;
    for row in rows {
        let (ts, detail) = row?;
        let event = detail.as_deref().and_then(|d| json::parse(d).ok()).and_then(|v| v.get("event").and_then(Value::as_str).map(str::to_owned));
        if event.as_deref() == Some("install") {
            return Ok(Some(ts));
        }
    }
    Ok(None)
}

/// 연결 카드 판정에 쓰는 사실을 읽는다(질의 3번, 읽기만).
pub fn hook_signal_facts(conn: &Connection) -> rusqlite::Result<HookSignalFacts> {
    let last_hook_ms: Option<i64> = conn
        .query_row("SELECT MAX(received_at_ms) FROM claude_events WHERE source = 'hook'", [], |r| r.get(0))
        .optional()?
        .flatten();
    let connected_at_ms = last_install_ms(conn)?;
    let anchor = match (connected_at_ms, last_hook_ms) {
        // 기준점이 훅이면 같은 사건을 폴링이 늦게 읽은 반향을 건너뛴다(연결 시각이 기준점이면 유예 없음 — D-5 그대로).
        (Some(a), Some(b)) if b > a => b.saturating_add(FILE_ECHO_GRACE_MS),
        (None, Some(b)) => b.saturating_add(FILE_ECHO_GRACE_MS),
        (Some(a), Some(b)) => a.max(b),
        (a, b) => a.or(b).unwrap_or(i64::MIN),
    };
    let activity_after_ms: Option<i64> = conn
        .query_row(
            "SELECT MIN(received_at_ms) FROM claude_events WHERE source = 'session_file' AND raw_status IS NOT NULL \
             AND status_after <> 'ended' AND received_at_ms > ?1",
            params![anchor],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    Ok(HookSignalFacts { last_hook_ms, connected_at_ms, activity_after_ms })
}

/// 연결 카드의 신호 판정.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalVerdict {
    /// 연결 안 됨(또는 읽을 수 없음) — 신호 줄 없음
    NotConnected,
    /// 수신기가 돌지 않음(칩 꺼짐·안전 모드·시작 실패) — 판정하지 않음
    NotReceiving,
    /// 연결 뒤 아직 신호도 세션 활동도 없음
    NoSignalYet,
    /// 연결 뒤 훅 신호가 왔다
    Receiving,
    /// 연결했지만 신호 없음(D-5) — 세션 활동이 5분 넘게 있었는데 훅 신호 0
    Silent,
}

impl SignalVerdict {
    pub const ALL: [SignalVerdict; 5] =
        [SignalVerdict::NotConnected, SignalVerdict::NotReceiving, SignalVerdict::NoSignalYet, SignalVerdict::Receiving, SignalVerdict::Silent];

    pub fn as_str(self) -> &'static str {
        match self {
            SignalVerdict::NotConnected => "not_connected",
            SignalVerdict::NotReceiving => "not_receiving",
            SignalVerdict::NoSignalYet => "no_signal_yet",
            SignalVerdict::Receiving => "receiving",
            SignalVerdict::Silent => "silent",
        }
    }
}

/// `claude.hook_status.signal` 의 내용.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignalReport {
    pub verdict: SignalVerdict,
    pub last_hook_ms: Option<i64>,
    /// `silent` 일 때 그 활동 시각
    pub silent_since_ms: Option<i64>,
    /// 판정 시각(화면의 "N분 전" 기준 — 화면 시계를 쓰지 않는다)
    pub now_ms: i64,
}

/// 판정(순수). `connected` = 설정 파일에 우리 항목이 있다(`installed`/`partial`), `receiving` = 이 실행의 수신기가 돈다.
pub fn signal_report(connected: bool, receiving: bool, f: &HookSignalFacts, now_ms: i64) -> SignalReport {
    let verdict = if !connected {
        SignalVerdict::NotConnected
    } else if !receiving {
        SignalVerdict::NotReceiving
    } else if f.activity_after_ms.is_some_and(|a| now_ms.saturating_sub(a) >= SILENT_AFTER_MS) {
        SignalVerdict::Silent
    } else if f.last_hook_ms.is_some_and(|h| f.connected_at_ms.is_none_or(|c| h >= c)) {
        SignalVerdict::Receiving
    } else {
        SignalVerdict::NoSignalYet
    };
    SignalReport {
        verdict,
        last_hook_ms: f.last_hook_ms,
        silent_since_ms: (verdict == SignalVerdict::Silent).then_some(f.activity_after_ms).flatten(),
        now_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: i64 = 60_000;

    fn facts(last_hook: Option<i64>, connected: Option<i64>, activity: Option<i64>) -> HookSignalFacts {
        HookSignalFacts { last_hook_ms: last_hook, connected_at_ms: connected, activity_after_ms: activity }
    }

    #[test]
    fn verdict_table() {
        let now = 100 * M;
        let v = |c, r, f: HookSignalFacts| signal_report(c, r, &f, now).verdict;
        assert_eq!(v(false, true, facts(None, None, Some(0))), SignalVerdict::NotConnected);
        assert_eq!(v(true, false, facts(None, Some(0), Some(1))), SignalVerdict::NotReceiving, "수신기 없음 = 판정 안 함");
        assert_eq!(v(true, true, facts(None, Some(90 * M), None)), SignalVerdict::NoSignalYet);
        // 활동 뒤 5분 경계
        assert_eq!(v(true, true, facts(None, Some(90 * M), Some(now - 5 * M + 1))), SignalVerdict::NoSignalYet, "4분 59.999초");
        let r = signal_report(true, true, &facts(None, Some(90 * M), Some(now - 5 * M)), now);
        assert_eq!((r.verdict, r.silent_since_ms), (SignalVerdict::Silent, Some(now - 5 * M)));
        // 연결 뒤 훅 신호 있음
        let r = signal_report(true, true, &facts(Some(99 * M), Some(90 * M), None), now);
        assert_eq!((r.verdict, r.last_hook_ms, r.silent_since_ms), (SignalVerdict::Receiving, Some(99 * M), None));
        // 신호는 연결 전 것뿐 → 아직
        assert_eq!(v(true, true, facts(Some(80 * M), Some(90 * M), None)), SignalVerdict::NoSignalYet);
        // 연결 시각을 모름(기록이 정리됨) → 훅 신호가 있으면 받는 중
        assert_eq!(v(true, true, facts(Some(80 * M), None, None)), SignalVerdict::Receiving);
        // 훅 신호를 받던 중이라도, 그 뒤 활동이 5분 넘게 신호 없이 이어지면 silent
        assert_eq!(v(true, true, facts(Some(50 * M), Some(10 * M), Some(60 * M))), SignalVerdict::Silent);
        assert!(SignalVerdict::ALL.iter().map(|x| x.as_str()).collect::<std::collections::BTreeSet<_>>().len() == 5);
    }
}
