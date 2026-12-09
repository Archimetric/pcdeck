//! 시작 프로그램의 Windows 접근 경계(trait) — 실제 뒷단([`super::backend_win::WinStartupBackend`])과 가짜 뒷단(시험 빌드 전용
//! `backend_fake`). 열거·판정 로직([`super::enumerate`])은 이 trait 만 부른다.
//!
//! **쓰기는 한 함수뿐**: [`StartupBackend::write_approved`] — 자리는 [`UserSlot`](HKCU `StartupApproved\Run`·`StartupApproved\StartupFolder`
//! 두 곳)으로만 표현할 수 있어 다른 키에 쓰는 호출은 컴파일되지 않는다(M-4 고정 대응표). 지우는 함수는 없다(되돌리기도 지우지 않는다).
//!
//! **파일을 여는 함수**(`folder_files`·`read_shortcut`·`is_file`·`company_name`·`open_folder_select`)는 부르는 쪽이 경로가 고정 드라이브
//! (`GetDriveTypeW == DRIVE_FIXED`)임을 먼저 확인한 뒤에만 부른다(불변식 10 / M-9 — [`super::model::locality`]). 네트워크·이동식
//! 경로는 이 함수들에 넘어오지 않는다(가짜 뒷단이 호출을 기록해 시험이 0 을 확인한다).

use super::model::{ApprovedSlot, DriveKind, Location, RawValue, UserSlot};

/// 뒷단 오류(OS 오류 번호만 — 경로·메시지 원문 없음).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendError {
    /// Win32 오류 번호 또는 HRESULT(u32 그대로)
    Os(u32),
    /// 받을 수 없는 인자(빈 이름·NUL 포함 등) — OS 를 부르지 않았다
    BadArgument,
    /// 뒷단이 정한 시간 안에 끝을 알지 못했다 — 일은 아직 돌 수 있다(R12-T8, 구현 검토 R12I-M1). **Windows 의 거부가 아니다**: 부르는 쪽은
    /// 결과 모름(`pending`)으로 두고 다음 목록·시작 때 실제 상태로 확정한다(M-10 — `not_applied`·`failed` 로 단정하지 않음).
    Timeout,
}

impl BackendError {
    /// `setting_changes.error_code` 에 쓰는 글자(03 §4.3 — "OS 오류 번호 문자열").
    pub fn code_text(self) -> String {
        match self {
            BackendError::Os(n) => n.to_string(),
            BackendError::BadArgument => "INVALID_REQUEST".to_owned(),
            BackendError::Timeout => "TOOLS_TIMEOUT".to_owned(),
        }
    }
}

/// 바로 가기에서 읽은 것(`IShellLinkW::GetPath(SLGP_RAWPATH)` + `GetArguments`). `Resolve` 는 부르지 않는다(M-9 ④).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    /// 펼치지 않은 대상 경로(환경 변수가 남아 있을 수 있다 — 문서). 비어 있을 수 있다(S_FALSE)
    pub raw_target: String,
    /// 인자
    pub arguments: String,
    /// 인자 버퍼를 다 채움 → 잘렸을 수 있다(문서 — GetArguments 는 조용히 자를 수 있다). 참이면 판정 실패(보호)로 다룬다
    pub arguments_truncated: bool,
}

/// 시작 프로그램 뒷단.
pub trait StartupBackend {
    /// 레지스트리 자리(`Location` 중 폴더가 아닌 것)의 모든 값(이름, 형식, 바이트). 키가 없으면 빈 목록.
    fn run_values(&self, location: Location) -> Result<Vec<(String, RawValue)>, BackendError>;

    /// `StartupApproved` 하위 키의 모든 값. 키가 없으면 빈 목록.
    fn approved_values(&self, slot: ApprovedSlot) -> Result<Vec<(String, RawValue)>, BackendError>;

    /// HKCU `StartupApproved` 의 값 하나에 `REG_BINARY` 로 쓴다(키가 없으면 만든다). 유일한 쓰기.
    fn write_approved(&self, slot: UserSlot, name: &str, data: &[u8]) -> Result<(), BackendError>;

    /// 시작 폴더 경로(`FOLDERID_Startup`·`FOLDERID_CommonStartup` — `SHGetKnownFolderPath`). 못 구하면 `None`.
    fn folder_path(&self, location: Location) -> Option<String>;

    /// 폴더 바로 아래 파일 이름들(하위 폴더 제외). 고정 드라이브 경로만 넘어온다.
    fn folder_files(&self, folder: &str) -> Result<Vec<String>, BackendError>;

    /// 바로 가기 읽기(`IPersistFile::Load` + `GetPath(SLGP_RAWPATH)` + `GetArguments`). 고정 드라이브 경로만 넘어온다.
    fn read_shortcut(&self, path: &str) -> Result<Shortcut, BackendError>;

    /// 환경 변수 펼치기(`ExpandEnvironmentStringsW`). 실패면 `None`.
    fn expand(&self, text: &str) -> Option<String>;

    /// 드라이브 종류(`GetDriveTypeW`, 인자 = `X:\` 꼴 루트). 네트워크 경로(`\\…`)는 넘어오지 않는다.
    fn drive_kind(&self, root: &str) -> DriveKind;

    /// 파일이 있는가. 고정 드라이브 경로만 넘어온다.
    fn is_file(&self, path: &str) -> bool;

    /// 실행 파일 버전 정보의 `CompanyName`(작업 관리자와 같은 출처 — `WinVerifyTrust` 를 쓰지 않는다, M-9 ②). 고정 드라이브 경로만.
    fn company_name(&self, path: &str) -> Option<String>;

    /// 디렉터리 없는 프로그램 이름을 찾는 자리(시스템 폴더·Windows 폴더 — CreateProcess 검색 순서 중 둘).
    fn search_dirs(&self) -> Vec<String>;

    /// 파일을 실행하지 않고 그 폴더를 열어 선택(`SHParseDisplayName` + `SHOpenFolderAndSelectItems`, L-4). 고정 드라이브 경로만.
    fn open_folder_select(&self, path: &str) -> Result<(), BackendError>;

    /// `target_ref` 가림에 쓰는 사용자 이름 조각들(사용자 이름·사용자 폴더 이름 — F-24.18, R12-T8 부터 기기 이름 `COMPUTERNAME` 도 —
    /// AC-108). 로컬 값만(네트워크 조회 없음).
    fn user_terms(&self) -> Vec<String>;

    /// pcdeck 자신의 실행 파일 경로(보호 판정 — M-5).
    fn self_exe(&self) -> Option<String>;

    /// 짧은 이름(8.3 — `PROGRA~1`)이 든 경로를 긴 이름으로 펼친다(`GetLongPathNameW`, R12-T8 · 구현 검토 R12I-M3). 고정 드라이브 경로만
    /// 넘어온다(부르는 쪽이 [`super::model::locality`] 로 확인 — 네트워크·이동식 경로는 열지 않는다, M-9). 실패 `None` → 보호.
    fn long_path(&self, path: &str) -> Option<String>;

    /// 실행 파일 이름(`a.exe`)이 같은 **지금 도는 프로세스**들의 이미지 경로(`QueryFullProcessImageNameW`, Win32 형식 — R13 T-C D-12 메모리 칸).
    /// 사용자 권한으로 열 수 없는 프로세스는 빠진다. 읽기만 — 프로세스를 바꾸거나 끝내지 않는다.
    fn running_image_paths(&self, file_name: &str) -> Vec<String>;
}
