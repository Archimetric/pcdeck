//! 시작 프로그램의 값 모양 — 자리(`Location`)·`StartupApproved` 대응표·형식 판정(M-4)·쓰기 바이트·변경 값 JSON·경로 지역성(M-9)·
//! `target_ref` 가림(F-24.18). OS 호출 없음(순수 함수).
//!
//! ## `StartupApproved` (SPEC-R12 §1 D-1 · §10 M-4)
//! **공식 문서가 없는 자리다**(R12-DOC-EVIDENCE #14a — learn.microsoft.com 에 `Explorer\StartupApproved\Run`·`StartupFolder` 문서 없음,
//! 패키지되지 않은 앱의 공식 대안 API 도 없음 #14b). 작업 관리자·설정 앱의 시작 앱 화면이 같은 자리를 읽는다는 근거로 쓰며, 값의 뜻은
//! **S-19 실측(시험 계정, 대화형 — 개발자가 함께) 대기**다. S-19 가 어긋나면 D-1 을 철회하고 보기만으로 후퇴한다(SPEC §5).
//! - 스위치는 `REG_BINARY` · 길이 4~64바이트 · 첫 바이트 `02`(켬)·`03`(끔)인 값과 **값 없음**(켬으로 봄 — S-19 로 확인)에만 준다.
//!   `06` 을 포함한 그 밖의 모든 값은 '형식을 모름 — 작업 관리자에서 바꾸세요'(보기만, 상태 '알 수 없음').
//! - 쓰기는 **첫 바이트만** 바꾼다(나머지 바이트·길이 보존). 값이 없던 항목을 처음 끌 때는 12바이트 `03 00 …`(FILETIME 0).
//! - 쓰는 자리는 고정 대응표뿐: HKCU `…\CurrentVersion\Run` → HKCU `…\Explorer\StartupApproved\Run`, 내 시작 폴더(`FOLDERID_Startup`)
//!   → HKCU `…\StartupApproved\StartupFolder`(값 이름 = 바로 가기 파일 이름). HKLM·`Run32`·모든 사용자 시작 폴더·`Policies\Explorer\Run`·
//!   `RunOnce` 는 보기만.
//! - 보기만 자리의 상태 표시는 HKLM 쪽 대응 자리(`StartupApproved\Run`·`Run32`·`StartupFolder`)를 같은 형식 규칙으로 **읽기만** 한다
//!   (AC-86 작업 관리자 대조 — S-19 실측 항목). `Policies`·`RunOnce` 는 `StartupApproved` 가 다루지 않아 상태 '알 수 없음'.

use crate::peers::text::normalize_display;

/// 레지스트리 값 형식 번호(winnt.h): `REG_SZ`=1, `REG_EXPAND_SZ`=2, `REG_BINARY`=3.
pub const REG_SZ: u32 = 1;
pub const REG_EXPAND_SZ: u32 = 2;
pub const REG_BINARY: u32 = 3;

/// 켬·끔 첫 바이트(D-1).
pub const BYTE_ON: u8 = 0x02;
pub const BYTE_OFF: u8 = 0x03;
/// 형식 조건 길이(M-4).
pub const MIN_LEN: usize = 4;
pub const MAX_LEN: usize = 64;
/// 값이 없던 항목을 처음 끌 때의 길이(D-1).
pub const FIRST_OFF_LEN: usize = 12;

/// 표시 상한(H-1 ①): 이름 128바이트, 명령줄 512바이트.
pub const NAME_MAX_BYTES: usize = 128;
pub const COMMAND_MAX_BYTES: usize = 512;

/// 레지스트리 값 한 개(형식 번호 + 원래 바이트).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawValue {
    pub reg_type: u32,
    pub data: Vec<u8>,
}

impl RawValue {
    pub fn binary(data: &[u8]) -> RawValue {
        RawValue { reg_type: REG_BINARY, data: data.to_vec() }
    }

    /// `REG_SZ`·`REG_EXPAND_SZ` 를 글자로(끝 NUL 제거). 다른 형식·홀수 길이·잘못된 UTF-16 이면 `None`(명령줄을 읽지 못함 → 보호).
    pub fn as_text(&self) -> Option<String> {
        if !(self.reg_type == REG_SZ || self.reg_type == REG_EXPAND_SZ) || self.data.len() % 2 != 0 {
            return None;
        }
        let mut units: Vec<u16> = self.data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        while units.last() == Some(&0) {
            units.pop();
        }
        if units.contains(&0) {
            return None;
        }
        String::from_utf16(&units).ok()
    }
}

/// 시작 항목이 등록된 자리.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Location {
    /// HKCU `Software\Microsoft\Windows\CurrentVersion\Run` — 스위치 가능
    HkcuRun,
    /// HKCU `…\RunOnce` — 보기만
    HkcuRunOnce,
    /// HKCU `…\Policies\Explorer\Run` — 보기만('정책으로 등록됨')
    HkcuPolicyRun,
    /// HKLM `…\Run`(64비트 보기) — 보기만
    HklmRun,
    /// HKLM `…\Run`(32비트 보기 = WOW6432Node) — 보기만
    HklmRun32,
    /// HKLM `…\RunOnce` — 보기만
    HklmRunOnce,
    /// HKLM `…\Policies\Explorer\Run` — 보기만
    HklmPolicyRun,
    /// 내 시작 폴더(`FOLDERID_Startup`) — 스위치 가능
    UserFolder,
    /// 모든 사용자 시작 폴더(`FOLDERID_CommonStartup`) — 보기만
    CommonFolder,
}

impl Location {
    /// 열거 순서(화면 순서).
    pub const ALL: [Location; 9] = [
        Location::HkcuRun,
        Location::UserFolder,
        Location::HkcuRunOnce,
        Location::HkcuPolicyRun,
        Location::HklmRun,
        Location::HklmRun32,
        Location::CommonFolder,
        Location::HklmRunOnce,
        Location::HklmPolicyRun,
    ];

    /// 응답·문구 키에 쓰는 코드(값이 바뀌지 않는다).
    pub fn code(self) -> &'static str {
        match self {
            Location::HkcuRun => "hkcu_run",
            Location::HkcuRunOnce => "hkcu_run_once",
            Location::HkcuPolicyRun => "hkcu_policy_run",
            Location::HklmRun => "hklm_run",
            Location::HklmRun32 => "hklm_run32",
            Location::HklmRunOnce => "hklm_run_once",
            Location::HklmPolicyRun => "hklm_policy_run",
            Location::UserFolder => "user_startup_folder",
            Location::CommonFolder => "common_startup_folder",
        }
    }

    pub fn is_folder(self) -> bool {
        matches!(self, Location::UserFolder | Location::CommonFolder)
    }

    /// 우리가 쓸 수 있는 자리(M-4 고정 대응표). 나머지는 보기만 → 변경 요청은 `ELEVATION_REQUIRED`.
    pub fn user_slot(self) -> Option<UserSlot> {
        match self {
            Location::HkcuRun => Some(UserSlot::Run),
            Location::UserFolder => Some(UserSlot::Folder),
            _ => None,
        }
    }

    /// 상태를 읽는 `StartupApproved` 자리(읽기만 — 위 머리 주석). `Policies`·`RunOnce` 는 없음.
    pub fn approved_slot(self) -> Option<ApprovedSlot> {
        match self {
            Location::HkcuRun => Some(ApprovedSlot::HkcuRun),
            Location::UserFolder => Some(ApprovedSlot::HkcuFolder),
            Location::HklmRun => Some(ApprovedSlot::HklmRun),
            Location::HklmRun32 => Some(ApprovedSlot::HklmRun32),
            Location::CommonFolder => Some(ApprovedSlot::HklmFolder),
            Location::HkcuRunOnce | Location::HkcuPolicyRun | Location::HklmRunOnce | Location::HklmPolicyRun => None,
        }
    }

    /// 보기만인 자리의 이유 코드(스위치 자리면 `None`).
    pub fn view_only_reason(self) -> Option<&'static str> {
        match self {
            Location::HkcuRun | Location::UserFolder => None,
            Location::HkcuPolicyRun | Location::HklmPolicyRun => Some("policy"),
            Location::HkcuRunOnce | Location::HklmRunOnce => Some("run_once"),
            Location::HklmRun | Location::HklmRun32 | Location::CommonFolder => Some("machine_scope"),
        }
    }
}

/// `StartupApproved` 하위 키(읽기 자리).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ApprovedSlot {
    HkcuRun,
    HkcuFolder,
    HklmRun,
    HklmRun32,
    HklmFolder,
}

/// 우리가 쓰는 `StartupApproved` 자리 — HKCU 두 곳뿐(M-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UserSlot {
    /// HKCU `…\Explorer\StartupApproved\Run`
    Run,
    /// HKCU `…\Explorer\StartupApproved\StartupFolder`
    Folder,
}

impl UserSlot {
    pub fn approved(self) -> ApprovedSlot {
        match self {
            UserSlot::Run => ApprovedSlot::HkcuRun,
            UserSlot::Folder => ApprovedSlot::HkcuFolder,
        }
    }

    /// 변경 기록의 `catalog_key`(도구 동작 키 — 코드 상수, IF-12 키 규칙 `[a-z0-9_.]`·≤64).
    pub fn catalog_key(self) -> &'static str {
        match self {
            UserSlot::Run => CATALOG_KEY_RUN,
            UserSlot::Folder => CATALOG_KEY_FOLDER,
        }
    }

    pub fn from_catalog_key(key: &str) -> Option<UserSlot> {
        match key {
            CATALOG_KEY_RUN => Some(UserSlot::Run),
            CATALOG_KEY_FOLDER => Some(UserSlot::Folder),
            _ => None,
        }
    }
}

/// 변경 기록 `catalog_key` 두 개(시작 프로그램 도구 동작 — 설정 카탈로그 밖의 도구 키, 03 개정 제안 대상).
pub const CATALOG_KEY_RUN: &str = "tools.startup.hkcu_run";
pub const CATALOG_KEY_FOLDER: &str = "tools.startup.user_folder";
/// 변경 기록의 `catalog_version`(이 도구 동작 정의의 판 번호).
pub const CATALOG_VERSION: i64 = 1;
/// 변경 기록의 방향 이름.
pub const DIRECTION_ON: &str = "on";
pub const DIRECTION_OFF: &str = "off";

/// 켬·끔 상태.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    On,
    Off,
    Unknown,
}

impl State {
    pub fn code(self) -> &'static str {
        match self {
            State::On => "on",
            State::Off => "off",
            State::Unknown => "unknown",
        }
    }
}

/// `StartupApproved` 에서 읽은 것.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Approved {
    /// 그 자리가 없는 위치(`Policies`·`RunOnce`)
    NotApplicable,
    /// 값 없음(켬으로 봄)
    Absent,
    /// 값 있음
    Value(RawValue),
    /// 읽지 못함(OS 오류)
    Unreadable,
}

/// 형식 판정(M-4): (상태, 스위치를 줄 수 있는 형식인가).
pub fn judge_approved(a: &Approved) -> (State, bool) {
    match a {
        Approved::NotApplicable | Approved::Unreadable => (State::Unknown, false),
        Approved::Absent => (State::On, true),
        Approved::Value(v) => match known_flag(v) {
            Some(BYTE_ON) => (State::On, true),
            Some(BYTE_OFF) => (State::Off, true),
            _ => (State::Unknown, false),
        },
    }
}

/// 형식 조건을 만족하면 첫 바이트(02/03).
fn known_flag(v: &RawValue) -> Option<u8> {
    let ok_len = (MIN_LEN..=MAX_LEN).contains(&v.data.len());
    if v.reg_type != REG_BINARY || !ok_len {
        return None;
    }
    match v.data[0] {
        b @ (BYTE_ON | BYTE_OFF) => Some(b),
        _ => None,
    }
}

/// 원하는 상태로 바꿀 바이트. 이미 그 상태면 `None`(쓰지 않는다). 형식 조건 밖이면 `None` — 부르는 쪽은 형식 판정을 먼저 한다.
pub fn bytes_for(current: &Approved, enable: bool) -> Option<Vec<u8>> {
    let want = if enable { BYTE_ON } else { BYTE_OFF };
    match current {
        Approved::Absent if enable => None,
        Approved::Absent => {
            let mut b = vec![0u8; FIRST_OFF_LEN];
            b[0] = BYTE_OFF;
            Some(b)
        }
        Approved::Value(v) => {
            let flag = known_flag(v)?;
            if flag == want {
                return None;
            }
            let mut b = v.data.clone();
            b[0] = want;
            Some(b)
        }
        Approved::NotApplicable | Approved::Unreadable => None,
    }
}

/// 16진 소문자.
pub fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

/// 변경 값 JSON(03 §4.1 "변경 값" — 짧은 JSON, 경로·이름 없음): 값 없음 = `{"absent":true}`, 값 = `{"binary":"<16진>"}`.
/// 형식 조건(REG_BINARY·4~64바이트·첫 바이트 02/03)을 만족하는 값만 쓴다 — 아니면 `None`(기록하지 못함 → 실행하지 않음).
pub fn encode_value(a: &Approved) -> Option<String> {
    match a {
        Approved::Absent => Some(r#"{"absent":true}"#.to_owned()),
        Approved::Value(v) => known_flag(v).map(|_| format!(r#"{{"binary":"{}"}}"#, hex(&v.data))),
        Approved::NotApplicable | Approved::Unreadable => None,
    }
}

/// [`encode_value`] 의 역 — 글자 모양을 **정확히** 맞춰야 받는다(DB 변조 대비 — 형식 조건도 다시 검사).
pub fn decode_value(s: &str) -> Option<Approved> {
    if s == r#"{"absent":true}"# {
        return Some(Approved::Absent);
    }
    let inner = s.strip_prefix(r#"{"binary":""#)?.strip_suffix(r#""}"#)?;
    let data = unhex(inner)?;
    let v = RawValue { reg_type: REG_BINARY, data };
    known_flag(&v).map(|_| Approved::Value(v))
}

/// 드라이브 종류(`GetDriveTypeW` 반환값 — 문서 값 0~6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveKind {
    Fixed,
    Removable,
    Remote,
    CdRom,
    RamDisk,
    Unknown,
}

impl DriveKind {
    /// `GetDriveTypeW` 의 반환값 → 종류(fileapi.h 문서: 0 UNKNOWN·1 NO_ROOT_DIR·2 REMOVABLE·3 FIXED·4 REMOTE·5 CDROM·6 RAMDISK).
    pub fn from_win32(v: u32) -> DriveKind {
        match v {
            2 => DriveKind::Removable,
            3 => DriveKind::Fixed,
            4 => DriveKind::Remote,
            5 => DriveKind::CdRom,
            6 => DriveKind::RamDisk,
            _ => DriveKind::Unknown,
        }
    }
}

/// 경로의 지역성(M-9 ①).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Locality {
    /// 고정 드라이브 — 열어도 된다(`\\?\` 접두를 뗀 경로)
    Fixed(String),
    /// `\\…`·`\\?\UNC\…`·매핑된 네트워크 드라이브·`\\.\` 장치 경로 — 열지 않는다
    Network,
    /// 이동식·CD 등 — 열지 않는다
    Removable,
    /// 상대 경로·드라이브를 모름 — 열지 않는다
    Unknown,
}

impl Locality {
    pub fn fixed(&self) -> Option<&str> {
        match self {
            Locality::Fixed(p) => Some(p),
            _ => None,
        }
    }

    /// 화면의 '알 수 없음(네트워크·이동식 경로)' 대상인가.
    pub fn is_network_or_removable(&self) -> bool {
        matches!(self, Locality::Network | Locality::Removable)
    }
}

/// 경로 글자만 보고 네트워크 꼴을 가른 뒤, 드라이브 문자가 있으면 그 루트의 종류를 `drive_kind` 로 묻는다(네트워크 꼴이면 묻지도 않는다).
pub fn locality(path: &str, drive_kind: impl Fn(&str) -> DriveKind) -> Locality {
    let p = path.trim().trim_matches('"').trim();
    let lower = p.to_ascii_lowercase();
    if lower.starts_with(r"\\?\unc\") || lower.starts_with(r"\\.\") || lower.starts_with("//") {
        return Locality::Network;
    }
    let rest = if let Some(r) = p.strip_prefix(r"\\?\") {
        r
    } else if p.starts_with(r"\\") {
        return Locality::Network;
    } else {
        p
    };
    let b = rest.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') {
        let root = format!("{}:\\", char::from(b[0]).to_ascii_uppercase());
        return match drive_kind(&root) {
            DriveKind::Fixed => Locality::Fixed(rest.replace('/', "\\")),
            DriveKind::Remote => Locality::Network,
            DriveKind::Removable | DriveKind::CdRom => Locality::Removable,
            DriveKind::RamDisk | DriveKind::Unknown => Locality::Unknown,
        };
    }
    Locality::Unknown
}

/// 변경 기록의 `target_ref`(F-24.18 · M-7 ③): 값 이름(프로그램이 정한 이름)에서 SID 를 `S-1-5-21-*` 로, 사용자 이름 조각을 `*` 로 바꾸고
/// H-1 정규화(128바이트)를 거친 글자. 되돌리기는 지금 값 이름들에 같은 함수를 적용해 **유일하게** 같은 것을 대상으로 삼는다.
pub fn target_ref(value_name: &str, user_terms: &[String]) -> String {
    let mut s = mask_sid(value_name);
    for term in user_terms {
        let t = term.trim();
        if t.chars().count() >= 2 {
            s = replace_ci(&s, t, "*");
        }
    }
    normalize_display(&s, NAME_MAX_BYTES).as_str().to_owned()
}

/// `S-1-5-21-` 뒤의 숫자·`-` 를 `*` 하나로(대소문자 무시).
fn mask_sid(s: &str) -> String {
    const PREFIX: &str = "s-1-5-21-";
    let lower = s.to_ascii_lowercase();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if lower[i..].starts_with(PREFIX) {
            out.push_str("S-1-5-21-*");
            i += PREFIX.len();
            while i < s.len() && (s.as_bytes()[i].is_ascii_digit() || s.as_bytes()[i] == b'-') {
                i += 1;
            }
            continue;
        }
        let ch = s[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// 가리지 못했을 때의 글자(R12-T8 — 원문을 남기지 않는다).
pub const MASK_ALL: &str = "*";

/// 대소문자 무시 치환(유니코드 소문자 비교). 글자마다 소문자로 바꾸며 원문 위치를 함께 적어 두므로 소문자 길이가 바뀌는 글자(`İ` U+0130
/// 등)가 섞여도 치환한다. 찾은 자리가 원문 글자 경계에 맞지 않으면(한 글자의 소문자 일부에서 시작·끝) **전체를 [`MASK_ALL`]** 로 둔다 —
/// 가리지 못하면 가리는 쪽(fail-closed, R12-T8 · 구현 검토 R12I-L2: 고치기 전에는 길이가 바뀌면 원문을 그대로 돌려줬다).
fn replace_ci(s: &str, needle: &str, with: &str) -> String {
    let ln = needle.to_lowercase();
    if ln.is_empty() {
        return s.to_owned();
    }
    // 소문자 글자 + (소문자 시작 위치 → 원문 위치) 표. 끝 위치도 넣는다.
    let mut lower = String::with_capacity(s.len());
    let mut starts: Vec<(usize, usize)> = Vec::with_capacity(s.len() + 1);
    for (i, ch) in s.char_indices() {
        starts.push((lower.len(), i));
        lower.extend(ch.to_lowercase());
    }
    starts.push((lower.len(), s.len()));
    let orig_at = |lo: usize| starts.binary_search_by_key(&lo, |p| p.0).ok().map(|k| starts[k].1);
    let mut out = String::with_capacity(s.len());
    let mut last = 0usize;
    let mut i = 0usize;
    while i < lower.len() {
        if lower[i..].starts_with(&ln) {
            let (Some(a), Some(b)) = (orig_at(i), orig_at(i + ln.len())) else { return MASK_ALL.to_owned() };
            out.push_str(&s[last..a]);
            out.push_str(with);
            last = b;
            i += ln.len();
            continue;
        }
        i += lower[i..].chars().next().map_or(1, char::len_utf8);
    }
    out.push_str(&s[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bin(b: &[u8]) -> Approved {
        Approved::Value(RawValue::binary(b))
    }

    #[test]
    fn format_rules_follow_m4() {
        assert_eq!(judge_approved(&Approved::Absent), (State::On, true));
        assert_eq!(judge_approved(&bin(&[2, 0, 0, 0])), (State::On, true));
        assert_eq!(judge_approved(&bin(&[3; 12])), (State::Off, true));
        assert_eq!(judge_approved(&bin(&[6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])), (State::Unknown, false), "06 은 형식 모름");
        assert_eq!(judge_approved(&bin(&[2, 0, 0])), (State::Unknown, false), "길이 3");
        assert_eq!(judge_approved(&bin(&[2; 65])), (State::Unknown, false), "길이 65");
        assert_eq!(judge_approved(&bin(&[2; 64])), (State::On, true));
        assert_eq!(judge_approved(&Approved::Value(RawValue { reg_type: REG_SZ, data: vec![2, 0, 0, 0] })), (State::Unknown, false));
        assert_eq!(judge_approved(&Approved::NotApplicable), (State::Unknown, false));
        assert_eq!(judge_approved(&Approved::Unreadable), (State::Unknown, false));
    }

    #[test]
    fn writes_change_only_the_first_byte() {
        let cur = bin(&[2, 0, 0, 0, 9, 8, 7, 6, 5, 4, 3, 2]);
        assert_eq!(bytes_for(&cur, false).unwrap(), vec![3, 0, 0, 0, 9, 8, 7, 6, 5, 4, 3, 2]);
        assert_eq!(bytes_for(&cur, true), None, "이미 켬");
        assert_eq!(bytes_for(&Approved::Absent, false).unwrap(), vec![3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(bytes_for(&Approved::Absent, true), None);
        assert_eq!(bytes_for(&bin(&[6, 0, 0, 0]), true), None, "형식 모름은 쓰지 않는다");
    }

    #[test]
    fn value_json_round_trips_and_rejects_tampering() {
        for a in [Approved::Absent, bin(&[3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8])] {
            let j = encode_value(&a).unwrap();
            assert_eq!(decode_value(&j), Some(a));
        }
        for bad in [r#"{"binary":"0600000000"}"#, r#"{"binary":"02"}"#, r#"{"binary":"0200000G"}"#, r#"{"binary":"02000000AB"}"#, r#"{"absent": true}"#, "{}"] {
            assert_eq!(decode_value(bad), None, "{bad}");
        }
        assert_eq!(encode_value(&bin(&[6, 0, 0, 0])), None);
    }

    #[test]
    fn locality_never_asks_about_network_paths() {
        let ask = |root: &str| if root == "C:\\" { DriveKind::Fixed } else if root == "E:\\" { DriveKind::Removable } else { DriveKind::Remote };
        assert_eq!(locality(r"\\host\share\x.exe", |_| panic!("묻지 않는다")), Locality::Network);
        assert_eq!(locality(r"\\?\UNC\host\share\x.exe", |_| panic!("묻지 않는다")), Locality::Network);
        assert_eq!(locality(r"\\.\pipe\x", |_| panic!("묻지 않는다")), Locality::Network);
        assert_eq!(locality(r"\\?\C:\a\b.exe", ask), Locality::Fixed(r"C:\a\b.exe".to_owned()));
        assert_eq!(locality(r#""c:\a b\c.exe""#, ask), Locality::Fixed(r"c:\a b\c.exe".to_owned()));
        assert_eq!(locality(r"E:\x.exe", ask), Locality::Removable);
        assert_eq!(locality(r"Z:\x.exe", ask), Locality::Network);
        assert_eq!(locality("notepad.exe", |_| panic!("묻지 않는다")), Locality::Unknown);
    }

    #[test]
    fn target_ref_masks_sid_and_user_terms() {
        let terms = vec!["Alice".to_owned()];
        assert_eq!(target_ref("OneDrive Task-S-1-5-21-111-222-333-1001", &terms), "OneDrive Task-S-1-5-21-*");
        assert_eq!(target_ref("alice helper", &terms), "* helper");
        assert_eq!(target_ref("Plain\u{202E}Name", &terms), "PlainName");
        assert_eq!(target_ref("a", &["".to_owned(), "a".to_owned()]), "a", "한 글자 조각은 가리지 않는다");
    }

    #[test]
    fn registry_text_decoding() {
        let wide = |s: &str| s.encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()).collect::<Vec<u8>>();
        assert_eq!(RawValue { reg_type: REG_SZ, data: wide("a b") }.as_text().as_deref(), Some("a b"));
        assert_eq!(RawValue { reg_type: REG_EXPAND_SZ, data: wide("%X%") }.as_text().as_deref(), Some("%X%"));
        assert_eq!(RawValue { reg_type: REG_BINARY, data: wide("x") }.as_text(), None);
        assert_eq!(RawValue { reg_type: REG_SZ, data: vec![0x61] }.as_text(), None);
    }
}
