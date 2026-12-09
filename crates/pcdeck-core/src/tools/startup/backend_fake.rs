//! 가짜 뒷단 — 메모리 레지스트리·폴더·바로 가기·드라이브 종류. **시험 빌드 전용**(`cfg(test)` 또는 시험 기능 `test-winset` — 운영 결과물에
//! 컴파일되지 않는다, `Cargo.toml` 의 R9 시험 기능을 그대로 쓴다). 실제 레지스트리·파일은 건드리지 않는다(RG5).
//!
//! 기록하는 것(시험이 확인): 모든 쓰기(`writes`), 파일을 여는 뒷단 호출의 경로(`opened` — `folder_files`·`read_shortcut`·`is_file`·
//! `company_name`·`open_folder_select`), [파일 위치 열기] 호출(`open_calls`). 네트워크·이동식 경로가 `opened` 에 들어오면 불변식 10 위반이다.
//! 주입: 쓰기 실패(`fail_writes`), 쓰기는 성공인데 값이 그대로(`ignore_writes`), 쓰기가 늦게 끝남(`delay_writes` — 값을 바꾸기 **전에**
//! 기다린다, M-10 시간 제한 시험).

use super::backend::{BackendError, Shortcut, StartupBackend};
use super::model::{ApprovedSlot, DriveKind, Location, RawValue, UserSlot};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Default)]
struct State {
    run: BTreeMap<Location, Vec<(String, RawValue)>>,
    run_fail: Vec<Location>,
    approved: BTreeMap<ApprovedSlot, Vec<(String, RawValue)>>,
    folders: BTreeMap<Location, String>,
    folder_files: BTreeMap<String, Vec<String>>,
    shortcuts: BTreeMap<String, Option<Shortcut>>,
    env: BTreeMap<String, String>,
    drives: BTreeMap<char, DriveKind>,
    files: BTreeMap<String, Option<String>>,
    search_dirs: Vec<String>,
    user_terms: Vec<String>,
    self_exe: Option<String>,
    fail_writes: Option<u32>,
    ignore_writes: bool,
    delay_writes: Option<std::time::Duration>,
    writes: Vec<(UserSlot, String, Vec<u8>)>,
    opened: Vec<String>,
    open_calls: Vec<String>,
    /// 짧은 이름 경로(소문자) → 긴 이름(R12-T8 — 없으면 펼치기 실패)
    long_paths: BTreeMap<String, String>,
    /// 지금 도는 프로세스의 이미지 경로(R13 T-C D-12 — 메모리 칸의 경로 대조)
    running: Vec<String>,
}

/// 가짜 뒷단(복제하면 같은 상태를 나눠 쓴다 — 서비스에 넘긴 뒤에도 시험이 바꾸고 읽을 수 있게).
#[derive(Clone, Default)]
pub struct FakeStartupBackend {
    inner: Arc<Mutex<State>>,
}

/// 레지스트리 문자열 값(REG_SZ, 끝 NUL 포함).
pub fn sz(text: &str) -> RawValue {
    RawValue { reg_type: super::model::REG_SZ, data: text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect() }
}

/// REG_EXPAND_SZ.
pub fn expand_sz(text: &str) -> RawValue {
    RawValue { reg_type: super::model::REG_EXPAND_SZ, ..sz(text) }
}

impl FakeStartupBackend {
    /// 기본: C: = 고정, 시스템 폴더 `C:\Windows\System32`, 사용자 이름 조각 `tester`.
    pub fn new() -> FakeStartupBackend {
        let b = FakeStartupBackend::default();
        {
            let mut s = b.state();
            s.drives.insert('C', DriveKind::Fixed);
            s.search_dirs = vec![r"C:\Windows\System32".to_owned(), r"C:\Windows".to_owned()];
            s.user_terms = vec!["tester".to_owned()];
            s.self_exe = Some(r"C:\Users\tester\AppData\Local\Programs\pcdeck\pcdeck.exe".to_owned());
        }
        b
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn add_run(&self, loc: Location, name: &str, value: RawValue) {
        self.state().run.entry(loc).or_default().push((name.to_owned(), value));
    }

    pub fn fail_run(&self, loc: Location) {
        self.state().run_fail.push(loc);
    }

    /// `StartupApproved` 값을 둔다(같은 이름이 있으면 바꾼다 — 다른 프로그램이 바꾼 상황).
    pub fn put_approved(&self, slot: ApprovedSlot, name: &str, value: RawValue) {
        let mut s = self.state();
        let list = s.approved.entry(slot).or_default();
        match list.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
            Some(e) => e.1 = value,
            None => list.push((name.to_owned(), value)),
        }
    }

    pub fn approved(&self, slot: ApprovedSlot, name: &str) -> Option<RawValue> {
        self.state().approved.get(&slot).and_then(|l| l.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone()))
    }

    pub fn set_folder(&self, loc: Location, path: &str, files: &[&str]) {
        let mut s = self.state();
        s.folders.insert(loc, path.to_owned());
        s.folder_files.insert(path.to_owned(), files.iter().map(|f| (*f).to_owned()).collect());
    }

    /// 바로 가기(`None` = 읽을 수 없음).
    pub fn put_shortcut(&self, path: &str, sc: Option<Shortcut>) {
        self.state().shortcuts.insert(path.to_lowercase(), sc);
    }

    pub fn set_env(&self, name: &str, value: &str) {
        self.state().env.insert(name.to_uppercase(), value.to_owned());
    }

    pub fn set_drive(&self, letter: char, kind: DriveKind) {
        self.state().drives.insert(letter.to_ascii_uppercase(), kind);
    }

    /// 파일을 둔다(게시자 = 버전 정보 `CompanyName`).
    pub fn put_file(&self, path: &str, company: Option<&str>) {
        self.state().files.insert(path.to_lowercase(), company.map(str::to_owned));
    }

    /// 지금 도는 프로세스의 이미지 경로를 둔다(이름 대조는 파일 이름 대소문자 무시 — 실제 뒷단과 같다).
    pub fn set_running(&self, paths: &[&str]) {
        self.state().running = paths.iter().map(|p| (*p).to_owned()).collect();
    }

    pub fn set_user_terms(&self, terms: &[&str]) {
        self.state().user_terms = terms.iter().map(|t| (*t).to_owned()).collect();
    }

    pub fn fail_writes(&self, code: Option<u32>) {
        self.state().fail_writes = code;
    }

    pub fn ignore_writes(&self, on: bool) {
        self.state().ignore_writes = on;
    }

    /// 쓰기 호출이 값을 바꾸기 전에 이만큼 기다린다(`None` = 바로).
    pub fn delay_writes(&self, delay: Option<std::time::Duration>) {
        self.state().delay_writes = delay;
    }

    pub fn writes(&self) -> Vec<(UserSlot, String, Vec<u8>)> {
        self.state().writes.clone()
    }

    pub fn opened(&self) -> Vec<String> {
        self.state().opened.clone()
    }

    pub fn open_calls(&self) -> Vec<String> {
        self.state().open_calls.clone()
    }

    fn note_open(&self, path: &str) {
        self.state().opened.push(path.to_owned());
    }

    /// 짧은 이름 경로를 긴 이름으로 펼치는 결과를 둔다(R12-T8 — 두지 않은 경로는 펼치기 실패).
    pub fn put_long_path(&self, short: &str, long: &str) {
        self.state().long_paths.insert(short.to_lowercase(), long.to_owned());
    }
}

impl StartupBackend for FakeStartupBackend {
    fn run_values(&self, location: Location) -> Result<Vec<(String, RawValue)>, BackendError> {
        let s = self.state();
        if s.run_fail.contains(&location) {
            return Err(BackendError::Os(5));
        }
        Ok(s.run.get(&location).cloned().unwrap_or_default())
    }

    fn approved_values(&self, slot: ApprovedSlot) -> Result<Vec<(String, RawValue)>, BackendError> {
        Ok(self.state().approved.get(&slot).cloned().unwrap_or_default())
    }

    fn write_approved(&self, slot: UserSlot, name: &str, data: &[u8]) -> Result<(), BackendError> {
        if name.is_empty() || name.contains('\0') {
            return Err(BackendError::BadArgument);
        }
        let delay = self.state().delay_writes;
        if let Some(d) = delay {
            // 상태 잠금 밖에서 기다린다(그동안 시험이 읽을 수 있게)
            std::thread::sleep(d);
        }
        let (fail, ignore) = {
            let mut s = self.state();
            s.writes.push((slot, name.to_owned(), data.to_vec()));
            (s.fail_writes, s.ignore_writes)
        };
        if let Some(code) = fail {
            return Err(BackendError::Os(code));
        }
        if !ignore {
            self.put_approved(slot.approved(), name, RawValue::binary(data));
        }
        Ok(())
    }

    fn folder_path(&self, location: Location) -> Option<String> {
        self.state().folders.get(&location).cloned()
    }

    fn folder_files(&self, folder: &str) -> Result<Vec<String>, BackendError> {
        self.note_open(folder);
        self.state().folder_files.get(folder).cloned().ok_or(BackendError::Os(3))
    }

    fn read_shortcut(&self, path: &str) -> Result<Shortcut, BackendError> {
        self.note_open(path);
        self.state().shortcuts.get(&path.to_lowercase()).cloned().flatten().ok_or(BackendError::Os(0x8000_4005))
    }

    fn expand(&self, text: &str) -> Option<String> {
        let s = self.state();
        let mut out = String::new();
        let mut rest = text;
        while let Some(start) = rest.find('%') {
            out.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            match after.find('%') {
                Some(end) => {
                    let name = &after[..end];
                    match s.env.get(&name.to_uppercase()) {
                        Some(v) => out.push_str(v),
                        None => {
                            out.push('%');
                            out.push_str(name);
                            out.push('%');
                        }
                    }
                    rest = &after[end + 1..];
                }
                None => {
                    out.push('%');
                    rest = after;
                }
            }
        }
        out.push_str(rest);
        Some(out)
    }

    fn drive_kind(&self, root: &str) -> DriveKind {
        let letter = root.chars().next().unwrap_or('?').to_ascii_uppercase();
        self.state().drives.get(&letter).copied().unwrap_or(DriveKind::Unknown)
    }

    fn is_file(&self, path: &str) -> bool {
        self.note_open(path);
        self.state().files.contains_key(&path.to_lowercase())
    }

    fn company_name(&self, path: &str) -> Option<String> {
        self.note_open(path);
        self.state().files.get(&path.to_lowercase()).cloned().flatten()
    }

    fn search_dirs(&self) -> Vec<String> {
        self.state().search_dirs.clone()
    }

    fn open_folder_select(&self, path: &str) -> Result<(), BackendError> {
        self.note_open(path);
        self.state().open_calls.push(path.to_owned());
        Ok(())
    }

    fn user_terms(&self) -> Vec<String> {
        self.state().user_terms.clone()
    }

    fn self_exe(&self) -> Option<String> {
        self.state().self_exe.clone()
    }

    fn long_path(&self, path: &str) -> Option<String> {
        self.note_open(path);
        self.state().long_paths.get(&path.to_lowercase()).cloned()
    }

    fn running_image_paths(&self, file_name: &str) -> Vec<String> {
        let name_of = |p: &str| p.rsplit(['\\', '/']).next().unwrap_or("").to_owned();
        self.state().running.iter().filter(|p| name_of(p).eq_ignore_ascii_case(file_name)).cloned().collect()
    }
}
