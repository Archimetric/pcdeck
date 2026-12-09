//! R9-T1 시험 공통 — 가짜 카탈로그(안전 1·주의 1·위험 1(I 방향 포함)·혼합 1 + 숫자 1)와 가짜 뒷단 엔진.
//! 실제 레지스트리는 쓰지 않는다(RG5) — 위치 문자열은 가짜 뒷단의 메모리 열쇠일 뿐이다.

#![allow(dead_code)]

use pcdeck_core::winset::backend::{Edition, RegLocation, RegRoot};
use pcdeck_core::winset::backend_fake::FakeBackend;
use pcdeck_core::winset::catalog::{
    Action, ApplyEffect, Category, Conditions, Direction, Evidence, IgnoredWhen, Item, ItemScope, Op, PolicyNotice, ReadRule, RegData,
    Recommended, Target, TextKeys, ValueSpec,
};
use pcdeck_core::winset::types::{Grade, RiskReasons, Scope};
use pcdeck_core::winset::{ApplyRequest, Engine, RevertRequest, Selection};

pub const LOC_SAFE: RegLocation = RegLocation { root: RegRoot::CurrentUser, path: "Software\\pcdeck-fake\\Safe", name: "SafeValue" };
pub const LOC_CAUTION: RegLocation = RegLocation { root: RegRoot::CurrentUser, path: "Software\\pcdeck-fake\\Caution", name: "Theme" };
pub const LOC_RISK: RegLocation = RegLocation { root: RegRoot::CurrentUser, path: "Software\\pcdeck-fake\\Risk", name: "Guard" };
pub const LOC_MIXED_USER: RegLocation = RegLocation { root: RegRoot::CurrentUser, path: "Software\\pcdeck-fake\\Mixed", name: "MixUser" };
pub const LOC_MIXED_MACHINE: RegLocation =
    RegLocation { root: RegRoot::LocalMachine, path: "Software\\pcdeck-fake\\Mixed", name: "MixMachine" };
pub const LOC_NUMBER: RegLocation = RegLocation { root: RegRoot::CurrentUser, path: "Software\\pcdeck-fake\\Number", name: "Delay" };

pub const EVIDENCE: Evidence =
    Evidence { title: "Fake doc (test)", url: "https://learn.microsoft.com/en-us/windows/fake-test", checked: "2026-11-29" };

const fn dir(name: &'static str, grade: Grade, reasons: RiskReasons, warn_key: Option<&'static str>, revert: Option<&'static str>) -> Direction {
    Direction { name, grade, risk_reasons: reasons, irreversible: reasons.i, warn_key, revert }
}

const fn text(name_key: &'static str) -> TextKeys {
    TextKeys { name_key, desc_key: "fake.desc", loss_key: None, revert_key: "fake.revert" }
}

pub const fn base(key: &'static str, scope: ItemScope, directions: &'static [Direction], actions: &'static [Action]) -> Item {
    Item {
        key,
        compare_id: "",
        category: Category::Privacy,
        tags: &[],
        scope,
        conditions: Conditions::NONE,
        directions,
        value: ValueSpec::Switch,
        actions,
        read: ReadRule { applied_direction: "on" },
        ignored_when: &[],
        apply_effect: ApplyEffect::Immediate,
        policy_managed_notice: PolicyNotice { flag: false, apps: &[] },
        recommended: Recommended { flag: false, reason_key: "" },
        text: text("fake.name"),
        evidence_ref: EVIDENCE,
    }
}

const SWITCH_DIRS: &[Direction] = &[
    dir("on", Grade::Safe, RiskReasons::NONE, None, Some("off")),
    dir("off", Grade::Safe, RiskReasons::NONE, None, Some("on")),
];

/// 안전: on = DWORD 1, off = 값 지우기.
pub const SAFE: Item = base(
    "fake.safe",
    ItemScope::User,
    SWITCH_DIRS,
    &[Action { scope: Scope::User, target: Target::Registry(LOC_SAFE), ops: &[("on", Op::Set(RegData::Dword(1))), ("off", Op::Delete)] }],
);

/// 주의: 목록 값(SZ) — on = "Dark", off = "Light". Home 판에서 Windows 가 무시(가짜 정책).
pub const CAUTION: Item = Item {
    value: ValueSpec::Enum { values: &["Dark", "Light"] },
    ignored_when: &[IgnoredWhen::Edition(Edition::Home)],
    directions: &[
        dir("on", Grade::Caution, RiskReasons::NONE, None, Some("off")),
        dir("off", Grade::Caution, RiskReasons::NONE, None, Some("on")),
    ],
    ..base(
        "fake.caution",
        ItemScope::User,
        &[],
        &[Action {
            scope: Scope::User,
            target: Target::Registry(LOC_CAUTION),
            ops: &[("on", Op::Set(RegData::Sz("Dark"))), ("off", Op::Set(RegData::Sz("Light")))],
        }],
    )
};

/// 위험: on = 위험 S(되돌리기 = off), wipe = 위험 I(되돌릴 수 없음), off = 안전(되돌리기 = on → 되돌리기도 위험).
pub const RISK: Item = base(
    "fake.risk",
    ItemScope::User,
    &[
        dir("on", Grade::Risk, RiskReasons::new(true, false, false), Some("warn.fake.risk.on"), Some("off")),
        dir("wipe", Grade::Risk, RiskReasons::new(false, true, false), Some("warn.fake.risk.wipe"), None),
        dir("off", Grade::Safe, RiskReasons::NONE, None, Some("on")),
    ],
    &[Action {
        scope: Scope::User,
        target: Target::Registry(LOC_RISK),
        ops: &[("on", Op::Set(RegData::Dword(0))), ("wipe", Op::Set(RegData::Dword(2))), ("off", Op::Set(RegData::Dword(1)))],
    }],
);

/// 혼합: 사용자 몫(HKCU) + PC 전체 몫(HKLM — R9 에서는 실행하지 않음).
pub const MIXED: Item = base(
    "fake.mixed",
    ItemScope::Mixed,
    SWITCH_DIRS,
    &[
        Action { scope: Scope::User, target: Target::Registry(LOC_MIXED_USER), ops: &[("on", Op::Set(RegData::Dword(1))), ("off", Op::Set(RegData::Dword(0)))] },
        Action {
            scope: Scope::Machine,
            target: Target::Registry(LOC_MIXED_MACHINE),
            ops: &[("on", Op::Set(RegData::Dword(1))), ("off", Op::Set(RegData::Dword(0)))],
        },
    ],
);

/// 숫자: set = 요청 숫자(0~100, 5 단위)를 DWORD 로.
pub const NUMBER: Item = Item {
    value: ValueSpec::Number { min: 0, max: 100, step: 5, unit: "ms" },
    read: ReadRule { applied_direction: "set" },
    ..base(
        "fake.number",
        ItemScope::User,
        &[dir("set", Grade::Safe, RiskReasons::NONE, None, Some("set"))],
        &[Action { scope: Scope::User, target: Target::Registry(LOC_NUMBER), ops: &[("set", Op::SetNumber)] }],
    )
};

pub static FAKE: &[Item] = &[SAFE, CAUTION, RISK, MIXED, NUMBER];

pub fn engine() -> (Engine<FakeBackend>, FakeBackend) {
    let fake = FakeBackend::new();
    let e = Engine::with_catalog(fake.clone(), FAKE, 1).expect("가짜 카탈로그는 정적 검사를 통과");
    (e, fake)
}

pub fn sel(key: &str, direction: &str) -> Selection {
    Selection { key: key.to_owned(), direction: direction.to_owned(), number: None }
}

pub fn apply_req(sels: Vec<Selection>) -> ApplyRequest {
    ApplyRequest { selections: sels, confirm_token: None, excluded_risk: Vec::new() }
}

pub fn revert_req(ids: Vec<i64>) -> RevertRequest {
    RevertRequest { change_ids: ids, all: false, confirm_token: None }
}

pub fn count(conn: &rusqlite::Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}
