//! 일괄 최적화 ① 의 5분 뒤 값과 그 시각 설정 (F-18.7·D-3, 03 §4.6 `optimize_trim_recheck_sec`, R2c-T2).

use super::super::store;
use super::super::types::*;
use super::{Engine, ModeError};
use crate::settings;
use std::time::Duration;

/// 설정 `optimize_trim_recheck_sec` 이 없거나 잘못됐을 때(03 §4.6 기본값).
pub const TRIM_RECHECK_DEFAULT_SEC: u64 = 300;

/// 5분 뒤 값을 받을 수 있는 늦음의 상한 — 이보다 늦게 불리면(절전에서 깨어남 등) 그 값은 "5분 뒤" 가 아니므로 쓰지 않는다.
pub const TRIM_RECHECK_LATE_MAX_MS: i64 = 120_000;

/// `optimize_trim_recheck` 의 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrimRecheck {
    /// 이번에 채웠다(가용 물리 메모리 바이트)
    Filled(i64),
    /// 이미 채워져 있다
    Already(i64),
    /// 아직 때가 아니다 — 이 시각에 다시 부른다
    NotDue { due_at_ms: i64 },
    /// 너무 늦었다(그 전에 종료·절전 등) — NULL 로 둔다(D-3: 시작 시 메우지 않음)
    Missed,
}

impl Engine {
    /// ① 뒤 사용 중 메모리를 다시 재기까지의 시간 — 설정 `optimize_trim_recheck_sec`(03 §4.6, 기본 300초). 읽은 값이
    /// "적용 대기" 면 적용 확인(IF-08 ack)을 남긴다. 화면 쪽 워커가 ① 결과의 `recheck_due_at_ms` 와 함께 쓴다.
    pub fn optimize_trim_recheck_delay(&self) -> Duration {
        const KEY: &str = "optimize_trim_recheck_sec";
        let mut db = self.db();
        let conn = db.conn_mut();
        let Ok(entry) = settings::store::entry(conn, KEY) else {
            return Duration::from_secs(TRIM_RECHECK_DEFAULT_SEC);
        };
        let sec = entry.value.parse::<u64>().ok().filter(|_| settings::def(KEY).is_some_and(|d| (d.validate)(&entry.value).is_ok()));
        if let (Some(_), Some(settings::ApplyState::Pending)) = (sec, &entry.state) {
            let _ = settings::store::ack(conn, KEY, &entry.value, settings::defs::CONSUMER_MODE_ENGINE, crate::now_ms());
        }
        Duration::from_secs(sec.unwrap_or(TRIM_RECHECK_DEFAULT_SEC))
    }

    /// ① 의 5분 뒤 가용 메모리를 채운다(F-18.7·D-3). **예약은 화면 쪽 워커가 한다** — ① 결과의 `recheck_due_at_ms` 에
    /// 한 번 이 함수를 부른다(느린 작업 큐에 얹는다, 새 스레드 없음 — MASTERPLAN §5). 계약:
    /// - `now_ms` 는 부르는 시각(시험이 주입한다). `applied_at_ms + optimize_trim_recheck_sec` 전이면 `NotDue`.
    /// - 그 뒤 [`TRIM_RECHECK_LATE_MAX_MS`] 를 넘겨 불리면 `Missed`(NULL 그대로 — pcdeck 이 그 전에 꺼졌거나 PC 가
    ///   잠들었던 것. 화면은 "5분 뒤 값 없음").
    /// - 한 번만 쓴다(`Already`). ① 이 아닌 실행·아직 끝나지 않은 실행은 `InvalidState`.
    pub fn optimize_trim_recheck(&self, run_id: i64, now_ms: i64) -> Result<TrimRecheck, ModeError> {
        let delay_ms = self.optimize_trim_recheck_delay().as_millis() as i64;
        let (applied_at, already) = {
            let db = self.db();
            let conn = db.conn();
            let run = store::get_run(conn, run_id)?.ok_or(ModeError::RunNotFound)?;
            if run.state != RunState::Completed || !store::optimize::is_trim_run(conn, run_id)? {
                return Err(ModeError::InvalidState("modes.err.recheck_not_trim"));
            }
            let applied_at = run.applied_at_ms.ok_or(ModeError::InvalidState("modes.err.no_applied_time"))?;
            (applied_at, store::optimize::trim_recheck(conn, run_id)?)
        };
        if let Some(v) = already {
            return Ok(TrimRecheck::Already(v));
        }
        let due = applied_at + delay_ms;
        if now_ms < due {
            return Ok(TrimRecheck::NotDue { due_at_ms: due });
        }
        if now_ms > due + TRIM_RECHECK_LATE_MAX_MS {
            return Ok(TrimRecheck::Missed);
        }
        let (_, avail) = self.os.memory().ok_or(ModeError::Os(crate::modes::os::ActFail::new(reason::OS_ERROR)))?;
        if store::optimize::set_trim_recheck(self.db().conn(), run_id, avail)? {
            Ok(TrimRecheck::Filled(avail))
        } else {
            Ok(store::optimize::trim_recheck(self.db().conn(), run_id)?.map_or(TrimRecheck::Missed, TrimRecheck::Already))
        }
    }
}
