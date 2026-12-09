//! 규칙 하나의 순수 상태 기계 — DB·시계·창 없이 (표본 구간, 시각) 만 받아 할 일을 돌려준다.
//!
//! 상태: `trigger_since`(켜짐 구간이 시작된 시각), `armed`(이번에 낼 수 있는가 — 내거나 생략하면 꺼지고,
//! 꺼짐 구간에서만 다시 켜진다), `open`(열려 있는 행), `last_created_ms`(쿨다운 기준),
//! `cooldown_floor_ms`(사용자가 쿨다운을 푼 시각 — 그 전에 만든 행은 쿨다운 기준에서 뺀다).
//!
//! 전이표 (모든 (상태, 사건) 쌍 — 03 §8.1 "전이표의 모든 쌍에 기대 결과"):
//!
//! | 사건 \ 상태 | 무장·열린 행 없음 | 무장 안 됨(냈거나 생략함) | 열린 행 있음 |
//! |---|---|---|---|
//! | `Trigger`, 유지 < hold | `trigger_since` 기록 | 같음 | 같음 |
//! | `Trigger`, 유지 ≥ hold, 쿨다운 밖 | `Create` → 무장 해제 | 아무것도 안 함 | 아무것도 안 함(무장 안 됨) |
//! | `Trigger`, 유지 ≥ hold, 쿨다운 안 | `Suppress` → 무장 해제 | 아무것도 안 함 | — |
//! | `Hold` | `trigger_since` 초기화 | 같음 | 같음(행 유지) |
//! | `Clear` | 초기화 | 무장 | `Expire(id)` + 무장 |
//! | `Unknown` | `trigger_since` 초기화 | 같음 | 같음 |

use super::Severity;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// 켜짐 조건 (예: 커밋 ≥ 85%)
    Trigger,
    /// 히스테리시스 띠 (예: 75~85%) — 유지 시간만 초기화
    Hold,
    /// 꺼짐 조건 (예: < 75%) — 열린 알림 만료, 다시 무장
    Clear,
    /// 값을 못 읽음
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuleSpec {
    pub key: &'static str,
    /// 켜짐이 이만큼 이어져야 낸다 (밀리초, 이상)
    pub hold_ms: i64,
    pub cooldown_ms: i64,
    pub severity: Severity,
    /// 제목 문구 키(문구 표 `notify.rs`)
    pub title_key: &'static str,
    /// 본문 문구 키
    pub message_key: &'static str,
}

impl RuleSpec {
    /// 한국어 제목(시험·호환용 — 알림 DB 는 이제 키로 저장한다, `store::encode_message`).
    pub fn title_ko(&self) -> &'static str {
        crate::i18n::ko(self.title_key)
    }

    /// 한국어 본문(시험·호환용).
    pub fn message_ko(&self) -> &'static str {
        crate::i18n::ko(self.message_key)
    }
}

/// 열린(또는 미룬) 행.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenAlert {
    pub id: i64,
    pub created_at_ms: i64,
    /// `Some` = `snoozed`, 미룬 끝 시각. 다시 띄웠으면 `None` 으로 돌린다(행 상태는 `snoozed` 그대로).
    pub snoozed_until_ms: Option<i64>,
    pub snoozed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleState {
    pub trigger_since: Option<i64>,
    pub armed: bool,
    pub open: Option<OpenAlert>,
    pub last_created_ms: Option<i64>,
    /// 마지막 행 id (생략 횟수를 올릴 행)
    pub last_id: Option<i64>,
    pub cooldown_floor_ms: i64,
    /// 이번 쿨다운 동안 생략한 적이 있는가 (트레이 "알림 다시 받기" 표시 조건)
    pub suppressed_in_cooldown: bool,
}

impl Default for RuleState {
    fn default() -> Self {
        RuleState {
            trigger_since: None,
            armed: true,
            open: None,
            last_created_ms: None,
            last_id: None,
            cooldown_floor_ms: i64::MIN,
            suppressed_in_cooldown: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Nothing,
    /// 새 행을 만든다 (만든 뒤 [`RuleState::created`] 를 부른다)
    Create,
    /// 쿨다운 안 — 마지막 행의 `suppressed_count` 를 올린다
    Suppress { last_id: Option<i64> },
    /// 열린 행을 `expired` 로
    Expire { id: i64, was_snoozed: bool },
}

impl RuleState {
    /// 쿨다운 안인가 (`now` 기준). 사용자가 푼 시각 이전에 만든 행은 세지 않는다.
    pub fn in_cooldown(&self, spec: &RuleSpec, now: i64) -> bool {
        match self.last_created_ms {
            Some(t) if t >= self.cooldown_floor_ms => now < t.saturating_add(spec.cooldown_ms),
            _ => false,
        }
    }

    /// 표본 하나. 반환된 결정을 DB 에 반영한 뒤 `Create` 였으면 [`Self::created`] 를 부른다.
    pub fn step(&mut self, spec: &RuleSpec, zone: Zone, now: i64) -> Decision {
        match zone {
            Zone::Trigger => {
                let since = *self.trigger_since.get_or_insert(now);
                // 시계가 뒤로 가면(동기화) 지금부터 다시 센다 — 음수 유지 시간으로 영원히 못 내는 일 방지
                if since > now {
                    self.trigger_since = Some(now);
                    return Decision::Nothing;
                }
                if !self.armed || self.open.is_some() || now - since < spec.hold_ms {
                    return Decision::Nothing;
                }
                self.armed = false;
                if self.in_cooldown(spec, now) {
                    self.suppressed_in_cooldown = true;
                    Decision::Suppress { last_id: self.last_id }
                } else {
                    Decision::Create
                }
            }
            Zone::Hold | Zone::Unknown => {
                self.trigger_since = None;
                Decision::Nothing
            }
            Zone::Clear => {
                self.trigger_since = None;
                self.armed = true;
                match self.open.take() {
                    Some(o) => Decision::Expire { id: o.id, was_snoozed: o.snoozed },
                    None => Decision::Nothing,
                }
            }
        }
    }

    pub fn created(&mut self, id: i64, now: i64) {
        self.open = Some(OpenAlert { id, created_at_ms: now, snoozed_until_ms: None, snoozed: false });
        self.last_created_ms = Some(now);
        self.last_id = Some(id);
        self.suppressed_in_cooldown = false;
    }

    /// 사용자가 쿨다운을 푼다 — 열린 행이 없으면 다시 무장하고 유지 시간을 처음부터 센다.
    pub fn release_cooldown(&mut self, now: i64) {
        self.cooldown_floor_ms = now.saturating_add(1);
        self.suppressed_in_cooldown = false;
        if self.open.is_none() {
            self.armed = true;
            self.trigger_since = None;
        }
    }
}

// ---- 사건형 규칙 (R3-T3): 저장공간 원장 점검이 "발견" 할 때마다 한 번 묻는다 — 켜짐 구간·유지 시간이 없다.

const EVENT_COOLDOWN_MS: i64 = 24 * 3_600_000;

/// 원장 불일치(F-03.11, 03 §4.5 `ledger_mismatch` warn). 쿨다운 24시간.
pub const LEDGER_MISMATCH: RuleSpec = RuleSpec {
    key: "ledger_mismatch",
    hold_ms: 0,
    cooldown_ms: EVENT_COOLDOWN_MS,
    severity: Severity::Warn,
    title_key: "native.notify.rule.ledger_mismatch.title",
    message_key: "native.notify.rule.ledger_mismatch.message",
};

/// 보관함 드라이브 분리(F-03.20, `quarantine_volume_detached` info). 쿨다운 24시간. 원장 불일치에 세지 않는다.
pub const QUARANTINE_VOLUME_DETACHED: RuleSpec = RuleSpec {
    key: "quarantine_volume_detached",
    hold_ms: 0,
    cooldown_ms: EVENT_COOLDOWN_MS,
    severity: Severity::Info,
    title_key: "native.notify.rule.volume_detached.title",
    message_key: "native.notify.rule.volume_detached.message",
};

/// 설정 되돌려짐(F-37.2, R13 T-C — 03 §4.4 `[v1.2]` `alerts.rule_key='settings_reverted'`, severity `info`). 쿨다운 24시간.
/// 저장공간 규칙([`crate::alerts::EventRuleKey`])과 따로 둔다 — 그 열쇠 목록은 저장공간 점검이 새 알림을 찾는 데 쓴다. 본문은 인자 `{n}`(되돌려진
/// 항목 수)과 함께 키로 저장한다([`crate::alerts::store::insert_open_with`]).
pub const SETTINGS_REVERTED: RuleSpec = RuleSpec {
    key: "settings_reverted",
    hold_ms: 0,
    cooldown_ms: EVENT_COOLDOWN_MS,
    severity: Severity::Info,
    title_key: "native.notify.rule.settings_reverted.title",
    message_key: "native.notify.rule.settings_reverted.message",
};

/// 사건형 규칙의 결정(순수): 그 규칙의 마지막 행(id, 생성 시각)이 쿨다운 안이면 `Suppress`, 아니면 `Create`. 시계가 뒤로
/// 가 마지막 생성이 미래로 보이면 쿨다운 안으로 본다(폭주 방지) — 그래도 24시간 뒤에는 다시 낸다(만료 있는 막음).
pub fn event_decision(spec: &RuleSpec, last: Option<(i64, i64)>, now: i64) -> Decision {
    match last {
        Some((id, at)) if now < at.saturating_add(spec.cooldown_ms) && now >= at.saturating_sub(spec.cooldown_ms) => {
            Decision::Suppress { last_id: Some(id) }
        }
        _ => Decision::Create,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::{DISK_LOW, PRESSURE_COMMIT};

    #[test]
    fn event_rules_cooldown_24h() {
        let s = LEDGER_MISMATCH;
        assert_eq!(event_decision(&s, None, 0), Decision::Create);
        assert_eq!(event_decision(&s, Some((7, 0)), 24 * 3_600_000 - 1), Decision::Suppress { last_id: Some(7) });
        assert_eq!(event_decision(&s, Some((7, 0)), 24 * 3_600_000), Decision::Create, "24시간 뒤 만료");
        assert_eq!(event_decision(&s, Some((7, 100 * 3_600_000)), 0), Decision::Create, "시계 크게 뒤로 — 영원히 막지 않음");
        assert_eq!(QUARANTINE_VOLUME_DETACHED.severity, Severity::Info);
        assert_eq!(LEDGER_MISMATCH.severity, Severity::Warn);
    }

    const S: RuleSpec = PRESSURE_COMMIT;

    fn run(state: &mut RuleState, zone: Zone, now: i64, next_id: &mut i64) -> Decision {
        let d = state.step(&S, zone, now);
        if d == Decision::Create {
            *next_id += 1;
            state.created(*next_id, now);
        }
        d
    }

    #[test]
    fn every_state_event_pair() {
        // 무장·열린 행 없음
        let mut s = RuleState::default();
        assert_eq!(s.step(&S, Zone::Trigger, 0), Decision::Nothing);
        assert_eq!(s.trigger_since, Some(0));
        assert_eq!(s.step(&S, Zone::Hold, 1), Decision::Nothing);
        assert_eq!(s.trigger_since, None);
        assert_eq!(s.step(&S, Zone::Trigger, 2), Decision::Nothing);
        assert_eq!(s.step(&S, Zone::Unknown, 3), Decision::Nothing);
        assert_eq!(s.trigger_since, None);
        assert_eq!(s.step(&S, Zone::Clear, 4), Decision::Nothing);
        assert!(s.armed);
        // 생성 -> 열린 행 있음
        assert_eq!(s.step(&S, Zone::Trigger, 10), Decision::Nothing);
        assert_eq!(s.step(&S, Zone::Trigger, 60_010), Decision::Create);
        s.created(1, 60_010);
        assert!(!s.armed);
        assert_eq!(s.step(&S, Zone::Trigger, 200_000), Decision::Nothing, "열린 동안 새 행 없음");
        assert_eq!(s.step(&S, Zone::Hold, 200_001), Decision::Nothing);
        assert!(s.open.is_some(), "띠 구간은 행을 유지");
        assert_eq!(s.step(&S, Zone::Unknown, 200_002), Decision::Nothing);
        assert_eq!(s.step(&S, Zone::Clear, 200_003), Decision::Expire { id: 1, was_snoozed: false });
        assert!(s.armed && s.open.is_none());
        // 쿨다운 안 -> 생략, 무장 해제 -> 꺼짐 전까지 아무것도
        assert_eq!(s.step(&S, Zone::Trigger, 300_000), Decision::Nothing);
        assert_eq!(s.step(&S, Zone::Trigger, 360_000), Decision::Suppress { last_id: Some(1) });
        assert_eq!(s.step(&S, Zone::Trigger, 999_000), Decision::Nothing, "생략은 한 번만");
        assert_eq!(s.step(&S, Zone::Clear, 999_001), Decision::Nothing, "열린 행 없음");
        // 쿨다운 밖 -> 새 행
        let after = 60_010 + 30 * 60_000;
        assert_eq!(s.step(&S, Zone::Trigger, after - 60_000), Decision::Nothing);
        assert_eq!(s.step(&S, Zone::Trigger, after), Decision::Create);
    }

    /// 59/60/61초 경계: 60초 "이상" 이어지면 낸다.
    #[test]
    fn hold_boundary_59_60_61() {
        for (secs, expect) in [(59, Decision::Nothing), (60, Decision::Create), (61, Decision::Create)] {
            let mut s = RuleState::default();
            s.step(&S, Zone::Trigger, 1_000);
            assert_eq!(s.step(&S, Zone::Trigger, 1_000 + secs * 1_000), expect, "{secs}초");
        }
        let mut s = RuleState::default();
        s.step(&S, Zone::Trigger, 0);
        assert_eq!(s.step(&S, Zone::Trigger, 59_999), Decision::Nothing);
        assert_eq!(s.step(&S, Zone::Trigger, 60_000), Decision::Create);
    }

    /// 85↔74 떨림 1시간(5초 표본): 알림 폭주 없음 — 60초를 못 채우면 0건.
    #[test]
    fn flapping_never_storms() {
        let mut s = RuleState::default();
        let mut id = 0;
        let mut creates = 0;
        for i in 0..720 {
            let zone = if i % 2 == 0 { Zone::Trigger } else { Zone::Clear };
            if run(&mut s, zone, i * 5_000, &mut id) == Decision::Create {
                creates += 1;
            }
        }
        assert_eq!(creates, 0);
        // 60초 켜짐 + 5초 꺼짐 반복 1시간: 30분 쿨다운이라 많아야 2건
        let mut s = RuleState::default();
        let mut creates = 0;
        let mut t = 0;
        while t < 3_600_000 {
            for k in 0..=12 {
                if run(&mut s, Zone::Trigger, t + k * 5_000, &mut id) == Decision::Create {
                    creates += 1;
                }
            }
            t += 65_000;
            run(&mut s, Zone::Clear, t - 1, &mut id);
        }
        assert!(creates <= 2, "{creates}");
    }

    #[test]
    fn clock_going_back_restarts_count() {
        let mut s = RuleState::default();
        s.step(&S, Zone::Trigger, 100_000);
        assert_eq!(s.step(&S, Zone::Trigger, 50_000), Decision::Nothing);
        assert_eq!(s.trigger_since, Some(50_000));
        assert_eq!(s.step(&S, Zone::Trigger, 110_000), Decision::Create);
    }

    /// 탈출구: 쿨다운 해제 후에는 같은 켜짐 구간에서 다시 60초를 채우면 낸다.
    #[test]
    fn release_cooldown_rearms() {
        let mut s = RuleState::default();
        let mut id = 0;
        run(&mut s, Zone::Trigger, 0, &mut id);
        assert_eq!(run(&mut s, Zone::Trigger, 60_000, &mut id), Decision::Create);
        run(&mut s, Zone::Clear, 70_000, &mut id);
        run(&mut s, Zone::Trigger, 80_000, &mut id);
        assert_eq!(run(&mut s, Zone::Trigger, 140_000, &mut id), Decision::Suppress { last_id: Some(1) });
        assert!(s.suppressed_in_cooldown && s.in_cooldown(&S, 150_000));
        s.release_cooldown(150_000);
        assert!(!s.in_cooldown(&S, 150_000) && s.armed && !s.suppressed_in_cooldown);
        run(&mut s, Zone::Trigger, 155_000, &mut id);
        assert_eq!(run(&mut s, Zone::Trigger, 215_000, &mut id), Decision::Create);
    }

    /// disk_low: 유지 시간 0 — 첫 표본에서 낸다. 쿨다운 24시간.
    #[test]
    fn disk_rule_immediate_and_daily() {
        let mut s = RuleState::default();
        assert_eq!(s.step(&DISK_LOW, Zone::Trigger, 0), Decision::Create);
        s.created(1, 0);
        assert_eq!(s.step(&DISK_LOW, Zone::Clear, 10), Decision::Expire { id: 1, was_snoozed: false });
        assert_eq!(s.step(&DISK_LOW, Zone::Trigger, 20), Decision::Suppress { last_id: Some(1) });
        s.step(&DISK_LOW, Zone::Clear, 30);
        assert_eq!(s.step(&DISK_LOW, Zone::Trigger, 24 * 3_600_000 - 1), Decision::Suppress { last_id: Some(1) });
        s.step(&DISK_LOW, Zone::Clear, 24 * 3_600_000 - 1);
        assert_eq!(s.step(&DISK_LOW, Zone::Trigger, 24 * 3_600_000), Decision::Create);
    }
}
