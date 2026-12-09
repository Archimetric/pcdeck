//! 동작(`actions[]`) 정적 검사 — [`super::check_catalog`] 의 한 갈래(파일 길이로 나눔).
//!
//! - 동작 1개 이상, 항목 범위와 동작 범위가 맞음(user/machine/mixed)
//! - 사용자 몫 = HKCU 레지스트리 또는 `user_api` 만, PC 전체 몫 레지스트리 = HKCU 아님, `user_api` = 사용자 몫만
//! - 레지스트리·`user_api` 동작은 모든 방향의 연산을 가짐, 연산의 방향은 있는 방향, `SetNumber` 는 `value = Number` 항목만
//! - `user_api` 연산은 `Set(Dword(n))`(n 이 그 하위 동작의 문서 범위 안) 또는 `SetNumber`(숫자 하위 동작이고 카탈로그 숫자 범위가
//!   문서 범위 안)뿐 — 지우기·QWORD·문자열 없음

use crate::winset::backend::{RegLocation, RegRoot, check_location};
use crate::winset::catalog::{Item, ItemScope, Op, RegData, Target, UserOp, ValueSpec};
use crate::winset::types::Scope;

pub(super) fn check_actions(item: &Item, bad: &mut impl FnMut(&'static str)) {
    if item.actions.is_empty() {
        bad("no actions");
    }
    let (user, machine) = (item.has_scope(Scope::User), item.has_scope(Scope::Machine));
    let scope_ok = match item.scope {
        ItemScope::User => user && !machine,
        ItemScope::Machine => machine && !user,
        ItemScope::Mixed => user && machine,
    };
    if !scope_ok {
        bad("item scope and action scope differ");
    }
    for a in item.actions {
        match (a.scope, a.target) {
            (Scope::User, Target::Registry(loc) | Target::RegistryNotify(loc)) if loc.root != RegRoot::CurrentUser => {
                bad("user-scope action outside HKCU")
            }
            (Scope::User, Target::NonRegistry(_)) => bad("user-scope actions are registry or user_api only (R9)"),
            (Scope::Machine, Target::Registry(loc) | Target::RegistryNotify(loc)) if loc.root == RegRoot::CurrentUser => {
                bad("machine-scope action in HKCU")
            }
            (Scope::Machine, Target::UserApi(_)) => bad("user_api is user scope only"),
            _ => {}
        }
        if let Some(loc) = a.target.registry()
            && check_location(&RegLocation { root: RegRoot::CurrentUser, ..loc }).is_err()
        {
            bad("registry location format violation");
        }
        if a.target.core_executable() {
            for d in item.directions {
                if a.op_for(d.name).is_none() {
                    bad("registry action missing a direction operation");
                }
            }
        }
        for (dir, op) in a.ops {
            if item.direction(dir).is_none() {
                bad("direction missing from the action operations");
            }
            if *op == Op::SetNumber && !matches!(item.value, ValueSpec::Number { .. }) {
                bad("SetNumber is for number value items only");
            }
            if let Target::UserApi(u) = a.target {
                check_user_op(item, u, *op, bad);
            }
        }
    }
}

fn check_user_op(item: &Item, u: UserOp, op: Op, bad: &mut impl FnMut(&'static str)) {
    match op {
        Op::Set(RegData::Dword(n)) if u.valid(n) => {}
        Op::SetNumber => match item.value {
            ValueSpec::Number { min, max, .. }
                if u.numeric() && u32::try_from(min).is_ok_and(|m| u.valid(m)) && u32::try_from(max).is_ok_and(|m| u.valid(m)) => {}
            _ => bad("user_api number range outside the documented range"),
        },
        _ => bad("user_api operations are Set(Dword) and SetNumber only (within the documented range)"),
    }
}
