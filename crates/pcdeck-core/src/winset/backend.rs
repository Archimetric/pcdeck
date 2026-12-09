//! Windows 접근 경계 (SPEC-R9 §1 `backend.rs`, 03 §8 "Windows 접점을 한 트레이트 계층 뒤에").
//!
//! R9 의 뒷단은 **현재 사용자 레지스트리(HKCU)** 의 값 읽기·쓰기·지우기와 조건 판정 입력(OS 빌드·판·노트북·메모리·
//! 아키텍처), 그리고 R9-T5 의 사용자 권한 설정 API(`user_api` — [`Backend::user_get`]·[`Backend::user_set`])와
//! `WM_SETTINGCHANGE` 방송([`Backend::broadcast_setting_change`])뿐이다. 다른 루트(HKLM 등)는 이 경계에서 거부한다([`BackendError::RootNotAllowed`]) — 카탈로그에 PC 전체 몫
//! 레지스트리 위치가 있어도 R9 코어는 그것을 읽거나 쓰지 않는다(관리자 도우미 = R10).
//!
//! 실제 구현 = [`super::backend_win::WinBackend`], 시험 = `backend_fake::FakeBackend`(메모리 안 레지스트리).
//! 레지스트리 위치(키 경로·값 이름)는 카탈로그 코드 상수이고 화면·DB·요청 어디에도 나가지 않는다(IF-12 `actions`).

use super::catalog::UserOp;
use std::fmt;

/// 레지스트리 루트. 카탈로그는 PC 전체 몫 위치(`LocalMachine`)도 적을 수 있지만 R9 뒷단은 `CurrentUser` 만 받는다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RegRoot {
    CurrentUser,
    LocalMachine,
}

/// 레지스트리 값 하나의 자리 (키 경로는 루트 아래 상대 경로, 역슬래시 구분).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RegLocation {
    pub root: RegRoot,
    pub path: &'static str,
    pub name: &'static str,
}

/// 읽은 값. `Other` = 카탈로그가 다루지 않는 형식(REG_EXPAND_SZ·REG_BINARY·REG_MULTI_SZ …) — 형식 번호와 원래 바이트.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegValue {
    Dword(u32),
    Qword(u64),
    Sz(String),
    Other { reg_type: u32, data: Vec<u8> },
}

/// Windows 판 (IF-12 `conditions.editions`). 판정 못 하면 `Unknown`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edition {
    Home,
    Pro,
    Enterprise,
    Education,
    Other,
    Unknown,
}

/// CPU 아키텍처 (IF-12 `conditions.arch`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Arch {
    X64,
    Arm64,
    Other,
}

/// GPU 제조사 (IF-12 `conditions.gpu_vendor`). R9 뒷단은 판정하지 않는다(`None`) — GPU 범주는 R11.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
}

/// 조건 판정 입력 (F-24.12). 읽지 못한 칸은 `None` — 그 칸을 요구하는 조건은 "맞지 않음" 으로 본다(모르면 고를 수 없음).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemInfo {
    /// OS 빌드 번호(예 26200). 0 = 읽지 못함.
    pub os_build: u32,
    pub edition: Edition,
    pub laptop: Option<bool>,
    pub memory_bytes: Option<u64>,
    pub gpu_vendor: Option<GpuVendor>,
    pub arch: Arch,
}

impl SystemInfo {
    /// Windows 주 버전(10/11). 빌드 22000 이상 = 11(learn.microsoft.com Windows 11 릴리스 정보 — 첫 빌드 22000).
    pub fn os_major(&self) -> Option<u8> {
        match self.os_build {
            0 => None,
            b if b >= 22000 => Some(11),
            _ => Some(10),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackendError {
    /// HKCU 밖 루트 — R9 뒷단은 거부한다(코드에서 막음, OS 호출 전)
    RootNotAllowed,
    /// 경로·이름이 비었거나 형식 위반(앞 역슬래시·NUL)
    BadLocation,
    /// OS 오류 번호(Winerror.h). 경로·메시지 원문은 담지 않는다.
    Os(u32),
    /// 이 뒷단이 그 동작을 구현하지 않음(예: `user_api` 를 전달하지 않는 감싼 뒷단) — OS 를 부르지 않았다
    NotImplemented,
}

impl BackendError {
    /// `setting_changes.error_code` 에 넣는 문자열(§5.1 코드 또는 OS 오류 번호 문자열 — 경로 없음).
    pub fn code_text(&self) -> String {
        match self {
            BackendError::RootNotAllowed => "ELEVATION_REQUIRED".to_owned(),
            BackendError::BadLocation => "INVALID_REQUEST".to_owned(),
            BackendError::Os(n) => n.to_string(),
            BackendError::NotImplemented => "UNSUPPORTED_HERE".to_owned(),
        }
    }
}

impl fmt::Display for BackendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BackendError::RootNotAllowed => f.write_str("the R9 backend only handles the current user registry"),
            BackendError::BadLocation => f.write_str("registry location format violation"),
            BackendError::Os(n) => write!(f, "OS error {n}"),
            BackendError::NotImplemented => f.write_str("this backend does not implement that action"),
        }
    }
}

impl std::error::Error for BackendError {}

/// 위치 형식 검사(두 뒷단 공통, OS 호출 전): 루트 = HKCU, 경로·이름 비지 않음, 경로가 역슬래시로 시작·끝나지 않음, NUL 없음.
pub fn check_location(loc: &RegLocation) -> Result<(), BackendError> {
    if loc.root != RegRoot::CurrentUser {
        return Err(BackendError::RootNotAllowed);
    }
    let bad = loc.path.is_empty()
        || loc.name.is_empty()
        || loc.path.starts_with('\\')
        || loc.path.ends_with('\\')
        || loc.path.contains('\0')
        || loc.name.contains('\0');
    if bad { Err(BackendError::BadLocation) } else { Ok(()) }
}

/// Windows 접근 경계. 쓰기 성공이 값이 바뀌었다는 뜻은 아니다 — 엔진은 늘 다시 읽는다(F-24.9).
pub trait Backend {
    /// 값 읽기. 값이 없으면 `Ok(None)`(키가 없어도 `None`).
    fn reg_read(&self, loc: &RegLocation) -> Result<Option<RegValue>, BackendError>;
    /// 값 쓰기(키가 없으면 만든다). `Other` 형식도 원래 바이트 그대로 쓴다(되돌리기 왕복용).
    fn reg_set(&self, loc: &RegLocation, value: &RegValue) -> Result<(), BackendError>;
    /// 값 지우기. 이미 없으면 성공(키는 지우지 않는다).
    fn reg_delete(&self, loc: &RegLocation) -> Result<(), BackendError>;
    /// 조건 판정 입력.
    fn system_info(&self) -> SystemInfo;

    /// `user_api` 읽기 — 그 하위 동작의 API 값(`spi` 값 · `spi_flags` = 그 비트만 · `shell` 0/1, [`UserOp::from_raw`]).
    /// 기본 구현 = [`BackendError::NotImplemented`](이 동작을 전달하지 않는 감싼 뒷단 — 엔진은 그 항목을 `읽지 못함` 으로 둔다).
    fn user_get(&self, op: UserOp) -> Result<u32, BackendError> {
        let _ = op;
        Err(BackendError::NotImplemented)
    }

    /// `user_api` 쓰기 — 사용자 프로필에 저장하고 변경을 알린다(`SPIF_UPDATEINIFILE | SPIF_SENDCHANGE`). 비트 동작은 그 비트만 바꾼다.
    /// `value` 가 그 동작의 문서 범위 밖이면 OS 를 부르지 않고 [`BackendError::BadLocation`].
    fn user_set(&self, op: UserOp, value: u32) -> Result<(), BackendError> {
        let _ = (op, value);
        Err(BackendError::NotImplemented)
    }

    /// `WM_SETTINGCHANGE` 방송(`SendMessageTimeoutW(HWND_BROADCAST, …, SMTO_ABORTIFHUNG, 짧은 시간)`). 실패해도 값 쓰기 결과는 바뀌지 않는다.
    fn broadcast_setting_change(&self) -> Result<(), BackendError> {
        Err(BackendError::NotImplemented)
    }
}
