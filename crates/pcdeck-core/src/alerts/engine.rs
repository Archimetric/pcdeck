//! 두 규칙 + `alerts` 테이블 + 사용자 동작. 화면 스레드가 개요(5초)마다 [`AlertEngine::observe`] 를 부른다.
//!
//! 시각은 언제나 인자(`now`, Unix ms)로 받는다 — 시험이 시계를 주입한다(AC-03 경계값을 실제 시간 없이 돈다).
//! DB 쓰기가 실패하면 그 결정을 되돌린다(새 행을 못 만들었으면 무장을 유지해 다음 표본에서 다시 시도) —
//! 쓰기 실패가 알림을 영영 막는 래치가 되지 않게.

use super::rule::{Decision, OpenAlert, RuleState, Zone};
use super::{RuleKey, SNOOZE_MAX_MS, SNOOZE_MS, disk_zone, pressure_zone, store};
use crate::model::Overview;
use rusqlite::Connection;

/// 판정 입력 (개요에서 필요한 칸만).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Input {
    pub commit_used_bytes: i64,
    pub commit_limit_bytes: i64,
    pub disk_free_bytes: Option<i64>,
    pub disk_total_bytes: Option<i64>,
}

impl From<&Overview> for Input {
    fn from(o: &Overview) -> Input {
        Input {
            commit_used_bytes: o.commit_used_bytes,
            commit_limit_bytes: o.commit_limit_bytes,
            disk_free_bytes: o.disk_free_bytes,
            disk_total_bytes: o.disk_total_bytes,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseReason {
    Expired,
    Dismissed,
    Snoozed,
}

/// 화면이 할 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertEvent {
    /// 말풍선을 띄운다. `reminder` = 미룬 시각이 지나(또는 사용자가 풀어) 같은 행을 다시 띄움.
    Show { id: i64, rule: RuleKey, reminder: bool },
    /// 그 행의 말풍선이 떠 있으면 닫는다.
    Closed { id: i64, rule: RuleKey, reason: CloseReason },
}

pub struct AlertEngine {
    states: [RuleState; 2],
    /// DB 쓰기 실패 횟수 (진단)
    pub write_failures: u64,
}

fn idx(rule: RuleKey) -> usize {
    match rule {
        RuleKey::PressureCommit => 0,
        RuleKey::DiskLow => 1,
    }
}

impl AlertEngine {
    /// 빈 상태 (DB 를 읽지 않음 — 시험·DB 를 못 읽을 때).
    pub fn new() -> AlertEngine {
        AlertEngine { states: [RuleState::default(), RuleState::default()], write_failures: 0 }
    }

    /// DB 에서 이어받는다: 쿨다운 기준(마지막 생성), 열린·미룬 행.
    pub fn load(conn: &Connection) -> rusqlite::Result<AlertEngine> {
        let mut e = AlertEngine::new();
        for rule in RuleKey::ALL {
            let s = &mut e.states[idx(rule)];
            if let Some((id, at)) = store::last_created(conn, rule.as_str())? {
                s.last_created_ms = Some(at);
                s.last_id = Some(id);
            }
            s.open = store::latest_active(conn, rule.as_str())?;
            s.armed = s.open.is_none();
        }
        Ok(e)
    }

    pub fn state(&self, rule: RuleKey) -> &RuleState {
        &self.states[idx(rule)]
    }

    fn zone(rule: RuleKey, input: &Input) -> Zone {
        match rule {
            RuleKey::PressureCommit => pressure_zone(input.commit_used_bytes, input.commit_limit_bytes),
            RuleKey::DiskLow => disk_zone(input.disk_free_bytes, input.disk_total_bytes),
        }
    }

    /// 표본 하나를 판정하고 DB 에 반영한다.
    pub fn observe(&mut self, conn: &Connection, input: &Input, now: i64) -> Vec<AlertEvent> {
        let mut out = Vec::new();
        for rule in RuleKey::ALL {
            let spec = rule.spec();
            let zone = Self::zone(rule, input);
            let decision = self.states[idx(rule)].step(&spec, zone, now);
            match decision {
                Decision::Nothing => {}
                Decision::Create => match store::insert_open(conn, &spec, now) {
                    Ok(id) => {
                        self.states[idx(rule)].created(id, now);
                        out.push(AlertEvent::Show { id, rule, reminder: false });
                    }
                    Err(_) => {
                        self.write_failures += 1;
                        self.states[idx(rule)].armed = true; // 다음 표본에서 다시 시도
                    }
                },
                Decision::Suppress { last_id } => {
                    if let Some(id) = last_id
                        && store::bump_suppressed(conn, id).is_err()
                    {
                        self.write_failures += 1;
                    }
                }
                Decision::Expire { id, was_snoozed } => {
                    // 03 §4.4: expired 는 open 에서만. 미룬 행은 snoozed 로 남기되 추적 끝을 DB 에도 남긴다 —
                    // 다시 시작했을 때 끝난 알림을 이어받아 다시 띄우지 않게(R-045 #8).
                    let wrote = if was_snoozed { store::end_snoozed(conn, id, now) } else { store::expire(conn, id, now) };
                    if wrote.is_err() {
                        self.write_failures += 1;
                    }
                    out.push(AlertEvent::Closed { id, rule, reason: CloseReason::Expired });
                }
            }
            // 미룬 시각이 지났고 아직 켜짐 구간을 벗어나지 않았다 -> 같은 행을 다시 띄운다
            if let Some(o) = self.states[idx(rule)].open.as_mut()
                && o.snoozed
                && o.snoozed_until_ms.is_some_and(|u| u <= now)
            {
                o.snoozed_until_ms = None;
                out.push(AlertEvent::Show { id: o.id, rule, reminder: true });
            }
        }
        out
    }

    fn find(&self, id: i64) -> Option<RuleKey> {
        RuleKey::ALL.into_iter().find(|r| self.states[idx(*r)].open.is_some_and(|o| o.id == id))
    }

    /// [닫기] — `dismissed`. 꺼짐 구간을 지나기 전에는 같은 규칙이 다시 뜨지 않는다.
    pub fn dismiss(&mut self, conn: &Connection, id: i64) -> Option<AlertEvent> {
        let rule = self.find(id)?;
        if store::dismiss(conn, id).is_err() {
            self.write_failures += 1;
            return None;
        }
        self.states[idx(rule)].open = None;
        Some(AlertEvent::Closed { id, rule, reason: CloseReason::Dismissed })
    }

    /// [나중에] — `snoozed`, 1시간 뒤(상한 8시간) 조건이 남아 있으면 다시 띄운다.
    pub fn snooze(&mut self, conn: &Connection, id: i64, now: i64) -> Option<AlertEvent> {
        let rule = self.find(id)?;
        let until = now.saturating_add(SNOOZE_MS.min(SNOOZE_MAX_MS));
        if store::snooze(conn, id, until).is_err() {
            self.write_failures += 1;
            return None;
        }
        if let Some(o) = self.states[idx(rule)].open.as_mut() {
            o.snoozed = true;
            o.snoozed_until_ms = Some(until);
        }
        Some(AlertEvent::Closed { id, rule, reason: CloseReason::Snoozed })
    }

    /// 막힘 풀기 (F-00.10 사용자 해제 요소 — 트레이 "알림 다시 받기"): 미룬 행은 지금 다시 띄우고,
    /// 쿨다운은 지금부터 없는 것으로 한다.
    pub fn release_blocks(&mut self, conn: &Connection, now: i64) -> Vec<AlertEvent> {
        let mut out = Vec::new();
        for rule in RuleKey::ALL {
            let spec = rule.spec();
            let s = &mut self.states[idx(rule)];
            if let Some(o) = s.open.as_mut()
                && o.snoozed
                && o.snoozed_until_ms.is_some()
            {
                if store::snooze(conn, o.id, now).is_err() {
                    self.write_failures += 1;
                }
                o.snoozed_until_ms = None;
                out.push(AlertEvent::Show { id: o.id, rule, reminder: true });
            }
            if s.in_cooldown(&spec, now) || s.suppressed_in_cooldown {
                s.release_cooldown(now);
            }
        }
        out
    }

    /// 막는 상태가 있는가 (트레이에 "알림 다시 받기" 를 보일지): 미룬 행이 아직 기다리는 중이거나,
    /// 쿨다운 안에서 생략한 적이 있다.
    pub fn has_blocks(&self, now: i64) -> bool {
        RuleKey::ALL.into_iter().any(|r| {
            let s = &self.states[idx(r)];
            let snoozed_waiting = s.open.is_some_and(|o: OpenAlert| o.snoozed && o.snoozed_until_ms.is_some_and(|u| u > now));
            snoozed_waiting || (s.suppressed_in_cooldown && s.in_cooldown(&r.spec(), now))
        })
    }

    /// `Overview.open_alert_count` — `open` 상태 행 수(미룬 행 제외).
    pub fn open_count(&self) -> i64 {
        self.states.iter().filter(|s| s.open.is_some_and(|o| !o.snoozed)).count() as i64
    }

    /// F-01.16: `disk_low` 알림이 떠 있는 동안(열림·미룸) 디스크 칩을 임시로 보인다.
    pub fn disk_chip_forced(&self) -> bool {
        self.states[idx(RuleKey::DiskLow)].open.is_some()
    }
}

impl Default for AlertEngine {
    fn default() -> Self {
        AlertEngine::new()
    }
}
