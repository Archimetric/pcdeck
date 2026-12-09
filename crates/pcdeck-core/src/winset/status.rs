//! 상태 읽기 (F-24.3) — `적용됨`/`안 됨`/`일부`/`이 PC 에서 적용 안 됨`/`읽지 못함`, 조건 판정(F-24.12)·무시 조건(F-24.9).
//!
//! R9 뒷단은 현재 사용자 레지스트리와 사용자 설정 API(`user_api`)만 읽는다. PC 전체 몫 동작은 읽지 않고(관리자 도우미 = R10) 판정에서 뺀다 — 사용자 몫이 없는
//! 항목은 `읽지 못함`, 혼합 항목은 사용자 몫으로 판정하고 [`ItemStatus::machine_unread`] 를 켠다.
//! 화면 쪽(대시보드 작업 스레드)이 부른다 — 상주 코어에서 부르지 않는다(A15).

use super::backend::{Backend, BackendError, SystemInfo};
use super::catalog::{Action, Conditions, IgnoredWhen, Item, Op, Target};
use super::types::Scope;
use super::value::{Slot, target_slot};

/// 조건이 맞지 않는 이유(화면은 이유 문구를 키로 고른다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConditionMiss {
    Os,
    Build,
    Edition,
    GpuVendor,
    Laptop,
    Memory,
    Arch,
}

impl ConditionMiss {
    pub const ALL: [ConditionMiss; 7] = [
        ConditionMiss::Os,
        ConditionMiss::Build,
        ConditionMiss::Edition,
        ConditionMiss::GpuVendor,
        ConditionMiss::Laptop,
        ConditionMiss::Memory,
        ConditionMiss::Arch,
    ];

    /// IF-09 응답·문구 키(`winset.blocked.condition_<이름>`)에 쓰는 이름.
    pub fn as_str(self) -> &'static str {
        match self {
            ConditionMiss::Os => "os",
            ConditionMiss::Build => "build",
            ConditionMiss::Edition => "edition",
            ConditionMiss::GpuVendor => "gpu_vendor",
            ConditionMiss::Laptop => "laptop",
            ConditionMiss::Memory => "memory",
            ConditionMiss::Arch => "arch",
        }
    }
}

/// 나타나는 조건(F-24.12). 모르는 칸(읽지 못함)을 요구하는 조건은 맞지 않음으로 본다.
pub fn conditions_met(c: &Conditions, sys: &SystemInfo) -> Result<(), ConditionMiss> {
    if !c.os.is_empty() && !sys.os_major().is_some_and(|m| c.os.contains(&m)) {
        return Err(ConditionMiss::Os);
    }
    if let Some(min) = c.min_build
        && sys.os_build < min
    {
        return Err(ConditionMiss::Build);
    }
    if !c.editions.is_empty() && !c.editions.contains(&sys.edition) {
        return Err(ConditionMiss::Edition);
    }
    if let Some(v) = c.gpu_vendor
        && sys.gpu_vendor != Some(v)
    {
        return Err(ConditionMiss::GpuVendor);
    }
    if let Some(l) = c.laptop
        && sys.laptop != Some(l)
    {
        return Err(ConditionMiss::Laptop);
    }
    if let Some(min) = c.min_memory_bytes
        && !sys.memory_bytes.is_some_and(|m| m >= min)
    {
        return Err(ConditionMiss::Memory);
    }
    if !c.arch.is_empty() && !c.arch.contains(&sys.arch) {
        return Err(ConditionMiss::Arch);
    }
    Ok(())
}

/// 카탈로그가 "이 PC 에서 Windows 가 무시함" 으로 아는 조건에 걸리는가(F-24.9 `unsupported_here`).
pub fn ignored_here(item: &Item, sys: &SystemInfo) -> bool {
    item.ignored_when.iter().any(|w| match *w {
        IgnoredWhen::Edition(e) => sys.edition == e,
        IgnoredWhen::BuildBelow(b) => sys.os_build < b,
    })
}

/// 그 몫의 동작 값(레지스트리·`user_api`)을 카탈로그 순서로 읽는다(하나라도 실패하면 그 오류). `user_api` 값은 `Dword(API 값)`.
pub fn read_scope<B: Backend>(backend: &B, actions: &[&Action]) -> Result<Vec<Slot>, BackendError> {
    actions
        .iter()
        .map(|a| match a.target {
            Target::Registry(loc) | Target::RegistryNotify(loc) => backend.reg_read(&loc),
            Target::UserApi(op) => backend.user_get(op).map(|n| Some(super::backend::RegValue::Dword(n))),
            Target::NonRegistry(_) => Err(BackendError::RootNotAllowed),
        })
        .collect()
}

/// F-24.3 의 다섯 상태.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Applied,
    NotApplied,
    Partial,
    UnsupportedHere,
    Unreadable,
}

impl State {
    pub const ALL: [State; 5] = [State::Applied, State::NotApplied, State::Partial, State::UnsupportedHere, State::Unreadable];

    /// IF-09 응답·문구 키(`winset.status.<이름>`)에 쓰는 이름.
    pub fn as_str(self) -> &'static str {
        match self {
            State::Applied => "applied",
            State::NotApplied => "not_applied",
            State::Partial => "partial",
            State::UnsupportedHere => "unsupported_here",
            State::Unreadable => "unreadable",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemStatus {
    pub key: &'static str,
    pub state: State,
    /// 지금 값이 정확히 맞는 방향(있으면) — 미리보기의 "지금 값" 표시용
    pub current_direction: Option<&'static str>,
    /// PC 전체 몫 동작이 있어 그 몫을 읽지 않았다(R9)
    pub machine_unread: bool,
    /// 조건이 맞지 않으면 그 이유(화면은 흐리게 + 이유, F-24.12)
    pub condition_miss: Option<ConditionMiss>,
}

/// 값이 그 방향의 값인가(숫자 방향은 DWORD 면 맞음 — 값 범위는 카탈로그 값 정의가 정한다).
fn slot_matches(action: &Action, direction: &str, slot: &Slot) -> bool {
    match action.op_for(direction) {
        Some(Op::SetNumber) => matches!(slot, Some(super::backend::RegValue::Dword(_))),
        Some(_) => target_slot(action, direction, None).is_some_and(|t| &t == slot),
        None => false,
    }
}

/// 항목 하나의 상태.
pub fn item_status<B: Backend>(backend: &B, item: &'static Item, sys: &SystemInfo) -> ItemStatus {
    let machine_unread = item.has_scope(Scope::Machine);
    let mut st = ItemStatus { key: item.key, state: State::Unreadable, current_direction: None, machine_unread, condition_miss: None };
    if let Err(miss) = conditions_met(&item.conditions, sys) {
        st.condition_miss = Some(miss);
        st.state = State::UnsupportedHere;
        return st;
    }
    if ignored_here(item, sys) {
        st.state = State::UnsupportedHere;
        return st;
    }
    let actions = item.actions_of(Scope::User);
    if actions.is_empty() {
        return st; // PC 전체 몫만 — R9 에서는 읽지 못함
    }
    let Ok(slots) = read_scope(backend, &actions) else { return st };
    st.current_direction = item
        .directions
        .iter()
        .find(|d| actions.iter().zip(&slots).all(|(a, s)| slot_matches(a, d.name, s)))
        .map(|d| d.name);
    let applied = item.read.applied_direction;
    let hits = actions.iter().zip(&slots).filter(|(a, s)| slot_matches(a, applied, s)).count();
    st.state = match hits {
        0 => State::NotApplied,
        n if n == actions.len() => State::Applied,
        _ => State::Partial,
    };
    st
}
