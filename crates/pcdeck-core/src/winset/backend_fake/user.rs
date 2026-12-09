//! 가짜 뒷단의 `user_api` 모형 — 실제 Windows 처럼 **자리 전체**(구조체 `dwFlags`·SHELLSTATE 비트 필드·SPI 값)를 들고, 하위 동작은
//! 그 자리의 자기 비트만 읽고 쓴다([`UserOp::from_raw`]·[`UserOp::into_raw`] — 실제 뒷단과 같은 함수). 그래서 "다른 비트 보존" 시험이
//! 실제 뒷단이 쓰는 같은 병합 규칙을 지난다. 방송은 횟수만 센다(실패 주입 가능).

use super::{FakeBackend, State, Write};
use crate::winset::backend::BackendError;
use crate::winset::catalog::UserOp;
use crate::winset::catalog::user_api::UserStore;
use std::collections::BTreeMap;

/// 시험 시작 값(실제 기본값을 흉내 낸 것일 뿐 — 문서 값이 아니다). 비트 자리는 다른 비트가 켜진 값으로 둬서 보존 시험이 의미 있게 한다.
pub(super) fn default_user_values() -> BTreeMap<UserStore, u32> {
    BTreeMap::from([
        (UserStore::KeyboardDelay, 1),
        (UserStore::KeyboardSpeed, 31),
        (UserStore::MenuShowDelay, 400),
        (UserStore::UiEffects, 1),
        (UserStore::ClientAreaAnimation, 1),
        (UserStore::WinArranging, 1),
        (UserStore::StickyKeys, 0x0000_01FE),
        (UserStore::FilterKeys, 0x0000_007E),
        (UserStore::ToggleKeys, 0x0000_003E),
        (UserStore::ShellState, 0x0000_0F0C),
    ])
}

fn raw_of(s: &State, store: UserStore) -> u32 {
    s.user.get(&store).copied().unwrap_or(0)
}

impl FakeBackend {
    /// 시험 준비: 자리의 원래 값을 직접 넣는다(일지에 남지 않음).
    pub fn put_user_raw(&self, store: UserStore, raw: u32) {
        self.lock().user.insert(store, raw);
    }

    /// 시험 관찰: 자리의 원래 값(구조체 `dwFlags` 전체 등).
    pub fn peek_user_raw(&self, store: UserStore) -> u32 {
        raw_of(&self.lock(), store)
    }

    /// 이 하위 동작의 쓰기는 성공을 돌려주지만 값을 바꾸지 않는다(AC-78 의 `user_api` 판).
    pub fn user_no_effect(&self, op: UserOp) {
        self.lock().user_no_effect.insert(op);
    }

    /// 이 하위 동작의 쓰기가 OS 오류 `code` 로 실패한다.
    pub fn user_fail_set(&self, op: UserOp, code: u32) {
        self.lock().user_fail_set.insert(op, code);
    }

    /// 이 하위 동작의 읽기가 OS 오류 `code` 로 실패한다.
    pub fn user_fail_read(&self, op: UserOp, code: u32) {
        self.lock().user_fail_read.insert(op, code);
    }

    /// `WM_SETTINGCHANGE` 방송이 OS 오류 `code` 로 실패한다.
    pub fn fail_broadcast(&self, code: u32) {
        self.lock().broadcast_fail = Some(code);
    }

    /// 성공한 방송 횟수.
    pub fn broadcasts(&self) -> usize {
        self.lock().broadcasts
    }

    pub(super) fn user_get_impl(&self, op: UserOp) -> Result<u32, BackendError> {
        let s = self.lock();
        if let Some(code) = s.user_fail_read.get(&op) {
            return Err(BackendError::Os(*code));
        }
        Ok(op.from_raw(raw_of(&s, op.store())))
    }

    pub(super) fn user_set_impl(&self, op: UserOp, value: u32) -> Result<(), BackendError> {
        if !op.valid(value) {
            return Err(BackendError::BadLocation);
        }
        let mut s = self.count_write();
        if let Some(code) = s.user_fail_set.get(&op) {
            return Err(BackendError::Os(*code));
        }
        if !s.user_no_effect.contains(&op) {
            let store = op.store();
            let next = op.into_raw(raw_of(&s, store), value);
            s.user.insert(store, next);
        }
        s.writes.push(Write::User { op, value });
        Ok(())
    }

    pub(super) fn broadcast_impl(&self) -> Result<(), BackendError> {
        let mut s = self.lock();
        if let Some(code) = s.broadcast_fail {
            return Err(BackendError::Os(code));
        }
        s.broadcasts += 1;
        Ok(())
    }
}
