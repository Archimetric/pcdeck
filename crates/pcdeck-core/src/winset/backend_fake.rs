//! 시험용 가짜 뒷단 — 메모리 안 레지스트리 (03 §8 "시험 모드에서는 메모리 안 가짜(쓰기 일지 포함)", RG5: 실제 HKCU 를 쓰는 시험 0).
//!
//! 시험 빌드(`cfg(test)`)와 시험 전용 기능 `test-winset`(dev-dependency 로만 켜짐)에만 있다. 주입할 수 있는 것:
//! - "쓰기 성공·값 그대로"(AC-78) — [`FakeBackend::no_effect`]
//! - 쓰기·읽기 실패(OS 오류 번호) — [`FakeBackend::fail_set`]·[`FakeBackend::fail_read`]
//! - N 번째 쓰기에서 패닉(엔진 도중 중단 흉내 — F-24.8 재확정 시험) — [`FakeBackend::panic_on_write`]
//! - 조건 판정 입력(판·빌드·노트북·메모리) — [`FakeBackend::set_system`]
//! - `user_api`(R9-T5): 구조체·비트 필드를 통째로 든 메모리 모형 + 하위 동작별 실패·"써도 안 바뀜" 주입, 방송 실패 주입 — `user` 하위 모듈
//!
//! 복제본은 같은 상태를 나눠 쓴다(엔진에 넘긴 뒤에도 시험이 값을 보고 바꿀 수 있게). 위치 형식·HKCU 한정 검사는 실제 뒷단과
//! 같은 [`check_location`] 이다.

mod user;

use super::backend::{Arch, Backend, BackendError, Edition, RegLocation, RegValue, SystemInfo, check_location};
use super::catalog::UserOp;
use super::catalog::user_api::UserStore;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

type Loc = (String, String);

fn loc_key(loc: &RegLocation) -> Loc {
    // 레지스트리 이름은 대소문자를 가리지 않는다
    (loc.path.to_ascii_lowercase(), loc.name.to_ascii_lowercase())
}

/// 쓰기 일지 한 줄.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Write {
    Set { path: String, name: String, value: RegValue },
    Delete { path: String, name: String },
    /// `user_api` 쓰기(하위 동작, 그 API 값)
    User { op: UserOp, value: u32 },
}

struct State {
    values: BTreeMap<Loc, RegValue>,
    no_effect: BTreeSet<String>,
    fail_set: BTreeMap<String, u32>,
    fail_read: BTreeMap<String, u32>,
    panic_on_write: Option<usize>,
    writes: Vec<Write>,
    write_calls: usize,
    system: SystemInfo,
    /// `user_api` 자리의 원래 값(구조체 `dwFlags`·SHELLSTATE 비트 필드·SPI 값)
    user: BTreeMap<UserStore, u32>,
    user_no_effect: BTreeSet<UserOp>,
    user_fail_set: BTreeMap<UserOp, u32>,
    user_fail_read: BTreeMap<UserOp, u32>,
    broadcast_fail: Option<u32>,
    broadcasts: usize,
}

#[derive(Clone)]
pub struct FakeBackend {
    state: Arc<Mutex<State>>,
}

impl Default for FakeBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeBackend {
    /// 빈 레지스트리, Windows 11 Pro x64 노트북 16 GiB.
    pub fn new() -> FakeBackend {
        let system = SystemInfo {
            os_build: 26200,
            edition: Edition::Pro,
            laptop: Some(true),
            memory_bytes: Some(16 << 30),
            gpu_vendor: None,
            arch: Arch::X64,
        };
        let state = State {
            values: BTreeMap::new(),
            no_effect: BTreeSet::new(),
            fail_set: BTreeMap::new(),
            fail_read: BTreeMap::new(),
            panic_on_write: None,
            writes: Vec::new(),
            write_calls: 0,
            system,
            user: user::default_user_values(),
            user_no_effect: BTreeSet::new(),
            user_fail_set: BTreeMap::new(),
            user_fail_read: BTreeMap::new(),
            broadcast_fail: None,
            broadcasts: 0,
        };
        FakeBackend { state: Arc::new(Mutex::new(state)) }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 시험 준비: 값을 직접 넣는다(일지에 남지 않음). `None` = 값 없음.
    pub fn put(&self, loc: &RegLocation, value: Option<RegValue>) {
        let mut s = self.lock();
        match value {
            Some(v) => s.values.insert(loc_key(loc), v),
            None => s.values.remove(&loc_key(loc)),
        };
    }

    /// 시험 관찰: 지금 값(일지와 무관).
    pub fn peek(&self, loc: &RegLocation) -> Option<RegValue> {
        self.lock().values.get(&loc_key(loc)).cloned()
    }

    /// 이 값 이름에 대한 쓰기·지우기는 성공을 돌려주지만 값을 바꾸지 않는다(AC-78).
    pub fn no_effect(&self, value_name: &str) {
        self.lock().no_effect.insert(value_name.to_ascii_lowercase());
    }

    /// 이 값 이름에 대한 쓰기·지우기가 OS 오류 `code` 로 실패한다.
    pub fn fail_set(&self, value_name: &str, code: u32) {
        self.lock().fail_set.insert(value_name.to_ascii_lowercase(), code);
    }

    /// 이 값 이름 읽기가 OS 오류 `code` 로 실패한다.
    pub fn fail_read(&self, value_name: &str, code: u32) {
        self.lock().fail_read.insert(value_name.to_ascii_lowercase(), code);
    }

    /// 주입을 모두 푼다(값·일지는 그대로).
    pub fn clear_faults(&self) {
        let mut s = self.lock();
        s.no_effect.clear();
        s.fail_set.clear();
        s.fail_read.clear();
        s.panic_on_write = None;
        s.user_no_effect.clear();
        s.user_fail_set.clear();
        s.user_fail_read.clear();
        s.broadcast_fail = None;
    }

    /// 지금부터 `n` 번째(1부터) 쓰기·지우기 호출에서 값을 바꾸기 **전에** 패닉한다.
    pub fn panic_on_write(&self, n: usize) {
        let mut s = self.lock();
        s.panic_on_write = Some(s.write_calls + n);
    }

    pub fn set_system(&self, system: SystemInfo) {
        self.lock().system = system;
    }

    /// 쓰기 일지(성공한 쓰기·지우기만, "안 바뀜" 주입 포함).
    pub fn writes(&self) -> Vec<Write> {
        self.lock().writes.clone()
    }

    /// 쓰기 호출 수(레지스트리 쓰기·지우기·`user_api` 쓰기 — 실패한 호출 포함). 되돌려짐 점검의 "쓰기 0"(SPEC-R13 불변식 7) 시험이 본다.
    pub fn write_calls(&self) -> usize {
        self.lock().write_calls
    }

    /// 쓰기 호출 하나를 센다(레지스트리·`user_api` 공통) — 주입된 중단이면 값을 바꾸기 **전에** 패닉.
    #[allow(clippy::panic)] // 시험 전용 중단 주입 — 패닉이 곧 기능이다
    fn count_write(&self) -> MutexGuard<'_, State> {
        let mut s = self.lock();
        s.write_calls += 1;
        if s.panic_on_write == Some(s.write_calls) {
            s.panic_on_write = None;
            drop(s);
            panic!("FakeBackend: injected stop (during a write)");
        }
        s
    }

    fn write_gate(&self, loc: &RegLocation) -> Result<(MutexGuard<'_, State>, bool), BackendError> {
        check_location(loc)?;
        let s = self.count_write();
        let name = loc.name.to_ascii_lowercase();
        if let Some(code) = s.fail_set.get(&name) {
            return Err(BackendError::Os(*code));
        }
        let skip = s.no_effect.contains(&name);
        Ok((s, skip))
    }
}

impl Backend for FakeBackend {
    fn reg_read(&self, loc: &RegLocation) -> Result<Option<RegValue>, BackendError> {
        check_location(loc)?;
        let s = self.lock();
        if let Some(code) = s.fail_read.get(&loc.name.to_ascii_lowercase()) {
            return Err(BackendError::Os(*code));
        }
        Ok(s.values.get(&loc_key(loc)).cloned())
    }

    fn reg_set(&self, loc: &RegLocation, value: &RegValue) -> Result<(), BackendError> {
        let (mut s, skip) = self.write_gate(loc)?;
        if !skip {
            s.values.insert(loc_key(loc), value.clone());
        }
        s.writes.push(Write::Set { path: loc.path.to_owned(), name: loc.name.to_owned(), value: value.clone() });
        Ok(())
    }

    fn reg_delete(&self, loc: &RegLocation) -> Result<(), BackendError> {
        let (mut s, skip) = self.write_gate(loc)?;
        if !skip {
            s.values.remove(&loc_key(loc));
        }
        s.writes.push(Write::Delete { path: loc.path.to_owned(), name: loc.name.to_owned() });
        Ok(())
    }

    fn system_info(&self) -> SystemInfo {
        self.lock().system.clone()
    }

    fn user_get(&self, op: UserOp) -> Result<u32, BackendError> {
        self.user_get_impl(op)
    }

    fn user_set(&self, op: UserOp, value: u32) -> Result<(), BackendError> {
        self.user_set_impl(op, value)
    }

    fn broadcast_setting_change(&self) -> Result<(), BackendError> {
        self.broadcast_impl()
    }
}
