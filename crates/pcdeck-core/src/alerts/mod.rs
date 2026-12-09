//! 알림 규칙 (R1-T4) — `pressure_commit`(F-01.5)·`disk_low`(F-01.13), `alerts` 테이블(03 §4.3·§4.4).
//!
//! # 구성
//!
//! | 파일 | 역할 |
//! |---|---|
//! | [`rule`] | 규칙 하나의 **순수** 상태 기계 (I/O 없음 — 시각은 인자로 주입) |
//! | [`store`] | `alerts` 행 쓰기·읽기 |
//! | [`engine`] | 두 규칙 + DB + 사용자 동작(닫기·나중에·막힘 풀기)을 묶은 것. 화면 스레드가 개요마다 부른다 |
//!
//! # 규칙 (03 F-01.5·F-01.13, AC-03, §8.4 경계값)
//!
//! | 규칙 | 켜짐 구간 | 유지 | 쿨다운 | 꺼짐(재무장·`expired`) | 그 사이 |
//! |---|---|---|---|---|---|
//! | `pressure_commit` | 커밋 비율 ≥ 85.00% | 60초 이상 이어짐 | 30분 | < 75.00% | 75~85%: 유지 시간만 초기화, 알림·무장 상태는 그대로 |
//! | `disk_low` | 여유 < 15% 또는 < 20 GB(2^30) | 없음(그 순간) | 24시간 | 둘 다 아님 | 없음 |
//!
//! - 비율은 부동소수점이 아니라 **정수 곱**으로 비교한다(84.99 / 85.00 / 85.01 경계가 틀어지지 않게).
//! - 한 번 알림을 냈으면(또는 쿨다운으로 생략했으면) **꺼짐 구간을 지나기 전에는 다시 내지 않는다**(히스테리시스).
//!   그래서 85↔74 처럼 떨려도 한 번 켜질 때마다 많아야 1건이고, 30분 안에는 쿨다운이 새 행을 막는다(폭주 없음).
//! - 쿨다운 안에서 조건이 다시 차면 새 행 대신 마지막 행의 `suppressed_count` 를 1 올린다.
//! - 쿨다운 기준 = 그 `rule_key` 의 마지막 `created_at_ms`(DB) — 다시 시작해도 이어진다.
//! - 값을 못 읽은 표본은 유지 시간을 초기화한다(모르는 동안 60초가 찼다고 보지 않는다).
//!
//! # 상태 (03 §4.4 `alerts.state`): `open` → `acted` | `snoozed` | `dismissed` | `expired`
//!
//! - 꺼짐 구간 → `open` 행을 `expired` 로(그 시각을 `expires_at_ms` 에 남긴다).
//! - [닫기] → `dismissed`. [나중에] → `snoozed`(`snoozed_until_ms` = 1시간 뒤, 03 상한 8시간).
//! - `acted` 는 모드 적용(R2)이 쓴다 — R1 에는 없다.
//! - `snoozed` 에서 나가는 화살표는 03 그림에 없다 — 행은 `snoozed` 로 남고, 미룬 시각이 지났는데 조건이 아직
//!   켜져 있으면 말풍선만 다시 띄운다(같은 행). 꺼짐 구간을 지나면 더는 다시 띄우지 않는다.
//!
//! # 막는 상태와 탈출구 (F-00.10, 차단 래치 플레이북)
//!
//! | 막는 상태 | 시간 만료 | 사용자 해제 |
//! |---|---|---|
//! | 쿨다운(30분·24시간) | 마지막 생성 + 쿨다운 | [`engine::AlertEngine::release_blocks`] (트레이 "알림 다시 받기") — 무장을 다시 켜고 쿨다운 기준을 지금으로 |
//! | 미루기(`snoozed`) | `snoozed_until_ms`(1시간) | 같은 함수 — 미룬 시각을 지금으로 당겨 말풍선을 바로 다시 띄운다 |
//!
//! 해제 함수는 알림 판정 경로(개요 주기)와 무관하게 화면 동작에서 바로 불린다. 쿨다운 해제는 메모리에만 있다
//! (다시 시작하면 DB 의 마지막 생성 시각 기준으로 돌아간다 — 그래도 시간 만료는 그대로 있다).
//! 음소거(`muted_until_ms`)는 R1 에 만들지 않는다(해제 화면이 R1 대시보드에 없다).
//!
//! # event_log
//!
//! 03 §4.5 어휘에 알림 kind 가 없다 — 알림의 기록은 `alerts` 행 자체다(상태·시각·생략 횟수).
//! F-00.13 이 말하는 "사용자에게 영향을 주는 동작"(닫기·정리·이동·모드·원격)에 알림 표시·닫기는 들지 않는다.

pub mod engine;
pub mod rule;
pub mod store;

pub use engine::{AlertEngine, AlertEvent, Input};
pub use rule::{Decision, RuleSpec, RuleState, Zone};

/// 알림 규칙 이름 (`alerts.rule_key`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RuleKey {
    PressureCommit,
    DiskLow,
}

impl RuleKey {
    pub const ALL: [RuleKey; 2] = [RuleKey::PressureCommit, RuleKey::DiskLow];

    pub fn as_str(self) -> &'static str {
        match self {
            RuleKey::PressureCommit => "pressure_commit",
            RuleKey::DiskLow => "disk_low",
        }
    }

    pub fn spec(self) -> RuleSpec {
        match self {
            RuleKey::PressureCommit => PRESSURE_COMMIT,
            RuleKey::DiskLow => DISK_LOW,
        }
    }
}

/// 사건형 알림 규칙(R3 — 저장공간 원장 점검이 "발견" 할 때 한 번 묻는다, [`rule::event_decision`]). 개요마다 판정하는
/// [`RuleKey`](상태 기계 2개 — `AlertEngine` 이 칸 수로 쥔다)와 따로 둔다. 행은 `storage::quarantine::check` 가 쓰고, 화면 쪽
/// (말풍선 문구·[저장공간 열기] 링크)은 이 열쇠로 고른다(R3-T4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventRuleKey {
    /// 원장 불일치(F-03.11, warn)
    LedgerMismatch,
    /// 보관함 드라이브 분리(F-03.20, info)
    QuarantineVolumeDetached,
}

impl EventRuleKey {
    pub const ALL: [EventRuleKey; 2] = [EventRuleKey::LedgerMismatch, EventRuleKey::QuarantineVolumeDetached];

    pub fn as_str(self) -> &'static str {
        self.spec().key
    }

    pub fn spec(self) -> RuleSpec {
        match self {
            EventRuleKey::LedgerMismatch => rule::LEDGER_MISMATCH,
            EventRuleKey::QuarantineVolumeDetached => rule::QUARANTINE_VOLUME_DETACHED,
        }
    }

    pub fn parse(key: &str) -> Option<EventRuleKey> {
        EventRuleKey::ALL.into_iter().find(|k| k.as_str() == key)
    }

    /// 알림의 링크가 여는 대시보드 탭(주소 조각) — 두 규칙 모두 "저장공간" 탭(`#storage`, T5 와의 계약).
    pub fn link_tab(self) -> &'static str {
        "storage"
    }
}

/// 03 §4.3 `alerts.severity` CHECK 값.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warn,
    Critical,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warn => "warn",
            Severity::Critical => "critical",
        }
    }
}

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;

/// 켜짐: 커밋 ≥ 85.00% (만분율 — 정수 비교).
pub const PRESSURE_TRIGGER_BP: i64 = 8_500;
/// 꺼짐: 커밋 < 75.00%.
pub const PRESSURE_CLEAR_BP: i64 = 7_500;

pub const PRESSURE_COMMIT: RuleSpec = RuleSpec {
    key: "pressure_commit",
    hold_ms: MINUTE_MS,
    cooldown_ms: 30 * MINUTE_MS,
    severity: Severity::Critical,
    title_key: "native.notify.rule.pressure_commit.title",
    message_key: "native.notify.rule.pressure_commit.message",
};

pub const DISK_LOW: RuleSpec = RuleSpec {
    key: "disk_low",
    hold_ms: 0,
    cooldown_ms: 24 * HOUR_MS,
    severity: Severity::Warn,
    title_key: "native.notify.rule.disk_low.title",
    message_key: "native.notify.rule.disk_low.message",
};

/// [나중에] 가 미루는 시간.
pub const SNOOZE_MS: i64 = HOUR_MS;
/// 03 §4.4: `snoozed_until_ms` 상한 8시간.
pub const SNOOZE_MAX_MS: i64 = 8 * HOUR_MS;

/// 커밋 비율 구간 (정수 비교). 상한이 0 이하·사용량이 음수면 `Unknown`.
pub fn pressure_zone(commit_used_bytes: i64, commit_limit_bytes: i64) -> Zone {
    if commit_limit_bytes <= 0 || commit_used_bytes < 0 {
        return Zone::Unknown;
    }
    let used = i128::from(commit_used_bytes) * 10_000;
    let limit = i128::from(commit_limit_bytes);
    if used >= limit * i128::from(PRESSURE_TRIGGER_BP) {
        Zone::Trigger
    } else if used < limit * i128::from(PRESSURE_CLEAR_BP) {
        Zone::Clear
    } else {
        Zone::Hold
    }
}

/// 디스크 구간 — 판정 규칙은 `collector::is_disk_low` 하나(F-01.13).
pub fn disk_zone(free: Option<i64>, total: Option<i64>) -> Zone {
    match (free, total) {
        (Some(f), Some(t)) => match crate::collector::is_disk_low(f, t) {
            Some(true) => Zone::Trigger,
            Some(false) => Zone::Clear,
            None => Zone::Unknown,
        },
        _ => Zone::Unknown,
    }
}
