//! 경로 경계 (MASTERPLAN-R3 §0 "경로 경계", F-03.7, D-2·D-6 ①).
//!
//! 세 단계로 본다.
//! 1. **글자 정규화**([`normalize`]) — OS 를 부르지 않는다. 받는 모양은 `X:\…`(드라이브 문자 절대 경로)와 그 `\\?\X:\…`
//!    형식뿐이다. 상대 경로·드라이브 상대(`X:abc`)·루트 상대(`\abc`)·UNC(`\\서버\…`, `\\?\UNC\…`)·장치 경로(`\\.\…`,
//!    `\??\…`, `\\?\Volume{…}`·`\\?\GLOBALROOT…`)·대체 데이터 스트림(조각 안의 `:`)·`.`·`..`·빈 조각·끝이 점·공백인 조각
//!    (Win32 가 잘라 내 다른 이름이 된다)·예약 장치 이름(`CON`·`NUL`·`COM1`…, 확장자가 붙어도)·금지 문자(`<>"|?*`·제어
//!    문자)·NUL 은 **거부**한다. `..` 를 "정리" 하지 않고 거부하는 이유: `\\?\` 뒤에서는 OS 도 정리하지 않으므로
//!    (fsops 모듈 문서) 우리가 고친 모양과 OS 가 보는 모양이 갈라질 틈을 없앤다. `/` 는 `\` 로 바꾼다(사용자 입력).
//! 2. **드라이브 종류**([`check_local_drive`]) — `GetDriveTypeW` 가 네트워크(`DRIVE_REMOTE`)면 거부, 루트 없음이면 거부.
//! 3. **이름 대리 재분석 지점 사슬**([`check_no_surrogate_chain`]) — 드라이브 루트부터 대상까지 조각마다 따라가지 않고
//!    열어(`fsops::read::stat_no_follow`) 정션·심볼릭 링크·마운트 지점이 하나라도 있으면 거부. 글자로는 허용 루트
//!    안이어도 중간에 정션이 있으면 실제 위치가 다르기 때문이다(§0: "따라가지 않는다").
//!
//! 허용 루트 판정([`guard`])은 1~3 을 모두 통과하고, 정규화한 경로가 허용 루트(사용자 프로필·`%TEMP%`·호출자가 준
//! 추가 루트 = 사용자가 고른 폴더·등록된 클라우드 루트) 안이며, 항상 제외 목록(pcdeck 데이터 폴더·격리 보관함·
//! `%TEMP%\claude`) 안이 아닐 때만 통과한다.
//!
//! 대소문자: Windows 이름 비교는 대소문자를 가리지 않는다 → 비교 열쇠는 소문자(`str::to_lowercase`). NTFS 의 대문자 표와
//! 완전히 같지는 않지만(일부 특수 문자) 한글·ASCII 는 같다. 짝 없는 서로게이트가 든 이름은 열쇠가 모호해지므로 거부
//! (`not_unicode`) — 스캔이 찾은 그런 항목은 실행 때 `refused_path` 가 된다(보수 쪽).

use super::fsops::read::stat_no_follow;
use super::fsops::volume::{DriveType, drive_type};
use super::types::{ErrorDetail, ItemResult};
use std::fmt;
use std::path::{Path, PathBuf};

/// 경로를 받지 않은 이유(짧은 코드 — 로그·이벤트에 경로를 넣지 않는다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathRefusal {
    NotUnicode,
    Nul,
    Relative,
    Unc,
    Device,
    Stream,
    DotSegment,
    EmptySegment,
    TrailingDotOrSpace,
    ReservedName,
    InvalidChar,
    /// `X:\` 자체(드라이브 루트) — 정리·스캔 대상으로 받지 않는 곳에서
    DriveRoot,
    NetworkDrive,
    NoSuchDrive,
    /// 허용 루트 밖
    OutsideRoots,
    /// 항상 제외 목록 안(pcdeck 데이터·격리 보관함·`%TEMP%\claude`)
    Excluded,
    /// 사슬 어딘가(대상 자신 포함)가 이름 대리 재분석 지점
    NameSurrogate,
    /// 사슬 어딘가가 없다
    NotFound,
    /// 그 밖의 OS 오류(Win32 번호)
    Os(i64),
}

impl PathRefusal {
    pub const fn code(self) -> &'static str {
        match self {
            PathRefusal::NotUnicode => "not_unicode",
            PathRefusal::Nul => "nul",
            PathRefusal::Relative => "relative",
            PathRefusal::Unc => "unc",
            PathRefusal::Device => "device",
            PathRefusal::Stream => "stream",
            PathRefusal::DotSegment => "dot_segment",
            PathRefusal::EmptySegment => "empty_segment",
            PathRefusal::TrailingDotOrSpace => "trailing_dot_or_space",
            PathRefusal::ReservedName => "reserved_name",
            PathRefusal::InvalidChar => "invalid_char",
            PathRefusal::DriveRoot => "drive_root",
            PathRefusal::NetworkDrive => "network_drive",
            PathRefusal::NoSuchDrive => "no_such_drive",
            PathRefusal::OutsideRoots => "outside_roots",
            PathRefusal::Excluded => "excluded",
            PathRefusal::NameSurrogate => "name_surrogate",
            PathRefusal::NotFound => "not_found",
            PathRefusal::Os(_) => "os_error",
        }
    }

    /// 실행 결과로 옮길 때의 `cleanup_items.result`. 사라진 대상은 `skipped`, 나머지는 경계 거부.
    pub const fn item_result(self) -> ItemResult {
        match self {
            PathRefusal::NotFound => ItemResult::Skipped,
            _ => ItemResult::RefusedPath,
        }
    }

    /// `cleanup_items.error_detail` 어휘로 옮길 수 있으면.
    pub const fn error_detail(self) -> Option<ErrorDetail> {
        match self {
            PathRefusal::NameSurrogate => Some(ErrorDetail::ReparseInside),
            _ => None,
        }
    }
}

impl fmt::Display for PathRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PathRefusal::Os(code) => write!(f, "path refused (os_error {code})"),
            other => write!(f, "path refused ({})", other.code()),
        }
    }
}

impl std::error::Error for PathRefusal {}

/// 글자 정규화를 통과한 절대 경로. 모양은 언제나 `X:\조각\조각`(드라이브 문자 대문자, 끝 `\` 없음 — 드라이브 루트만
/// `X:\`). [`NormPath::key`] 는 비교용 소문자 열쇠.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct NormPath {
    text: String,
    key: String,
}

impl fmt::Debug for NormPath {
    // 경로는 로그에 내보내지 않는다 — 시험 실패 메시지에서만 보이게 Debug 는 그대로 둔다(Display 는 구현하지 않는다).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NormPath({:?})", self.text)
    }
}

impl NormPath {
    /// 보통 모양(`X:\…`) — 화면 표시·DB `path` 칸·std 경로 API 용.
    pub fn as_path(&self) -> &Path {
        Path::new(&self.text)
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn to_path_buf(&self) -> PathBuf {
        PathBuf::from(&self.text)
    }

    /// 소문자 비교 열쇠.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// OS 에 넘길 `\\?\X:\…` 모양(긴 경로).
    pub fn verbatim(&self) -> PathBuf {
        PathBuf::from(format!("\\\\?\\{}", self.text))
    }

    pub fn is_drive_root(&self) -> bool {
        self.text.len() == 3
    }

    /// 드라이브 루트 `X:\`.
    pub fn drive_root(&self) -> NormPath {
        let text = self.text[..3].to_owned();
        let key = text.to_lowercase();
        NormPath { text, key }
    }

    /// 같거나 `outer` 안에 있는가(글자 기준 — 정션은 [`check_no_surrogate_chain`] 이 따로 본다).
    pub fn is_within(&self, outer: &NormPath) -> bool {
        key_within(&self.key, &outer.key)
    }

    /// 부모(드라이브 루트면 `None`).
    pub fn parent(&self) -> Option<NormPath> {
        if self.is_drive_root() {
            return None;
        }
        let cut = self.text.rfind('\\')?;
        let text = if cut == 2 { self.text[..3].to_owned() } else { self.text[..cut].to_owned() };
        let key = text.to_lowercase();
        Some(NormPath { text, key })
    }

    /// 마지막 조각(드라이브 루트면 빈 문자열).
    pub fn file_name(&self) -> &str {
        if self.is_drive_root() {
            return "";
        }
        self.text.rfind('\\').map_or("", |i| &self.text[i + 1..])
    }

    /// 조각 하나를 붙인다(조각 검사 포함).
    pub fn join(&self, name: &str) -> Result<NormPath, PathRefusal> {
        check_segment(name)?;
        let text = if self.is_drive_root() { format!("{}{name}", self.text) } else { format!("{}\\{name}", self.text) };
        let key = text.to_lowercase();
        Ok(NormPath { text, key })
    }

    /// 드라이브 루트 다음 조각부터 자기 자신까지의 경로들(얕은 것부터). 드라이브 루트는 넣지 않는다.
    pub fn chain(&self) -> Vec<NormPath> {
        let mut out = Vec::new();
        let mut cur = Some(self.clone());
        while let Some(p) = cur {
            if p.is_drive_root() {
                break;
            }
            cur = p.parent();
            out.push(p);
        }
        out.reverse();
        out
    }
}

/// 열쇠 `a` 가 `b` 와 같거나 그 안인가. `b` 가 드라이브 루트(`x:\`)면 끝 `\` 가 이미 있다.
pub(crate) fn key_within(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match a.strip_prefix(b) {
        Some(rest) => b.ends_with('\\') || rest.starts_with('\\'),
        None => false,
    }
}

const RESERVED_BASE: [&str; 4] = ["con", "prn", "aux", "nul"];

/// 조각 하나 검사(드라이브 뒤의 이름 한 개).
fn check_segment(seg: &str) -> Result<(), PathRefusal> {
    if seg.is_empty() {
        return Err(PathRefusal::EmptySegment);
    }
    if seg == "." || seg == ".." {
        return Err(PathRefusal::DotSegment);
    }
    if seg.contains(':') {
        return Err(PathRefusal::Stream);
    }
    if seg.contains('\\') || seg.contains('/') {
        return Err(PathRefusal::EmptySegment);
    }
    if seg.chars().any(|c| (c as u32) < 32 || matches!(c, '<' | '>' | '"' | '|' | '?' | '*')) {
        return Err(PathRefusal::InvalidChar);
    }
    if seg.ends_with('.') || seg.ends_with(' ') {
        return Err(PathRefusal::TrailingDotOrSpace);
    }
    // 예약 장치 이름: 확장자를 떼고(첫 점 앞) 끝 공백을 뗀 이름이 CON·PRN·AUX·NUL·COM0~9·LPT0~9(위 첨자 ¹²³ 포함)
    let base = seg.split('.').next().unwrap_or(seg).trim_end_matches(' ').to_ascii_lowercase();
    if RESERVED_BASE.contains(&base.as_str()) {
        return Err(PathRefusal::ReservedName);
    }
    for prefix in ["com", "lpt"] {
        if let Some(rest) = base.strip_prefix(prefix) {
            let mut chars = rest.chars();
            if let (Some(c), None) = (chars.next(), chars.next())
                && (c.is_ascii_digit() || matches!(c, '¹' | '²' | '³'))
            {
                return Err(PathRefusal::ReservedName);
            }
        }
    }
    Ok(())
}

/// 글자 정규화(OS 호출 없음). 모양 규칙은 모듈 문서.
pub fn normalize(input: &Path) -> Result<NormPath, PathRefusal> {
    let raw = input.to_str().ok_or(PathRefusal::NotUnicode)?;
    normalize_str(raw)
}

/// [`normalize`] 의 문자열판.
pub fn normalize_str(raw: &str) -> Result<NormPath, PathRefusal> {
    if raw.contains('\0') {
        return Err(PathRefusal::Nul);
    }
    let s = raw.replace('/', "\\");
    let body: &str = if let Some(rest) = s.strip_prefix("\\\\?\\") {
        if rest.len() >= 4 && rest[..4].eq_ignore_ascii_case("UNC\\") {
            return Err(PathRefusal::Unc);
        }
        if !is_drive_abs(rest) {
            return Err(PathRefusal::Device);
        }
        rest
    } else if s.starts_with("\\\\.\\") || s.starts_with("\\??\\") {
        return Err(PathRefusal::Device);
    } else if s.starts_with("\\\\") {
        return Err(PathRefusal::Unc);
    } else if is_drive_abs(&s) {
        &s
    } else {
        return Err(PathRefusal::Relative);
    };
    let letter = body.as_bytes()[0].to_ascii_uppercase() as char;
    let mut tail = &body[3..];
    if let Some(t) = tail.strip_suffix('\\') {
        tail = t;
    }
    let mut text = format!("{letter}:\\");
    if !tail.is_empty() {
        for (i, seg) in tail.split('\\').enumerate() {
            check_segment(seg)?;
            if i > 0 {
                text.push('\\');
            }
            text.push_str(seg);
        }
    }
    let key = text.to_lowercase();
    Ok(NormPath { text, key })
}

/// `X:\` 로 시작하는가.
fn is_drive_abs(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'
}

/// 네트워크 드라이브·없는 드라이브 거부(`GetDriveTypeW`).
pub fn check_local_drive(p: &NormPath) -> Result<(), PathRefusal> {
    refuse_drive_type(drive_type(p.drive_root().as_path()))
}

/// 드라이브 종류 → 거부 여부(OS 호출 없음 — 단위 시험 대상).
pub const fn refuse_drive_type(t: DriveType) -> Result<(), PathRefusal> {
    match t {
        DriveType::Remote => Err(PathRefusal::NetworkDrive),
        DriveType::NoRootDir | DriveType::Unknown => Err(PathRefusal::NoSuchDrive),
        DriveType::Fixed | DriveType::Removable | DriveType::CdRom | DriveType::RamDisk => Ok(()),
    }
}

/// 드라이브 루트 다음 조각부터 대상 자신까지 따라가지 않고 열어 이름 대리 재분석 지점이 하나도 없음을 확인한다.
/// 없는 조각을 만나면 `NotFound`.
pub fn check_no_surrogate_chain(p: &NormPath) -> Result<(), PathRefusal> {
    for step in p.chain() {
        match stat_no_follow(step.as_path()) {
            Ok(info) => {
                if info.is_name_surrogate() {
                    return Err(PathRefusal::NameSurrogate);
                }
            }
            Err(e) if e.is_not_found() => return Err(PathRefusal::NotFound),
            Err(e) => return Err(PathRefusal::Os(e.code().unwrap_or(0))),
        }
    }
    Ok(())
}

/// 허용 루트 판정 입력.
pub struct Boundary<'a> {
    /// 허용 루트(프로필·`%TEMP%`·사용자가 고른 폴더·등록된 클라우드 루트)
    pub allowed: &'a [NormPath],
    /// 항상 제외(같거나 그 안이면 거부)
    pub excluded: &'a [NormPath],
}

/// 실행 직전 경로 경계(F-03.7): 글자 정규화 → 허용 루트 안 → 제외 목록 밖 → 드라이브 종류 → 재분석 지점 사슬.
/// 통과하면 정규화한 경로를 돌려준다(OS 에 넘길 때는 [`NormPath::verbatim`]).
pub fn guard(path: &Path, boundary: &Boundary<'_>) -> Result<NormPath, PathRefusal> {
    let p = normalize(path)?;
    guard_norm(&p, boundary)?;
    Ok(p)
}

/// [`guard`] 의 정규화 뒤 단계.
pub fn guard_norm(p: &NormPath, boundary: &Boundary<'_>) -> Result<(), PathRefusal> {
    if !boundary.allowed.iter().any(|root| p.is_within(root)) {
        return Err(PathRefusal::OutsideRoots);
    }
    if boundary.excluded.iter().any(|ex| p.is_within(ex)) {
        return Err(PathRefusal::Excluded);
    }
    check_local_drive(p)?;
    check_no_surrogate_chain(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(s: &str) -> Result<String, PathRefusal> {
        normalize_str(s).map(|p| p.as_str().to_owned())
    }

    #[test]
    fn normalize_accepts_drive_paths() {
        assert_eq!(n(r"c:\Users\a\").unwrap(), r"C:\Users\a");
        assert_eq!(n(r"C:/Users/a/한글 폴더").unwrap(), r"C:\Users\a\한글 폴더");
        assert_eq!(n(r"\\?\d:\x\y").unwrap(), r"D:\x\y");
        assert_eq!(n(r"C:\").unwrap(), r"C:\");
        assert_eq!(n(r"C:").unwrap_err(), PathRefusal::Relative);
        assert_eq!(normalize_str(r"C:\A\B").unwrap().key(), r"c:\a\b");
        let long = format!(r"C:\{}", vec!["가나다라마바사아자차카타파하-abcdefghij"; 40].join("\\"));
        assert!(long.chars().count() > 1000);
        assert_eq!(n(&long).unwrap(), long, "긴 경로(>260, 한글)도 모양만 맞으면 받는다");
    }

    #[test]
    fn normalize_refuses_ambiguous_shapes() {
        let cases = [
            (r"Users\a", PathRefusal::Relative),
            (r"C:Users", PathRefusal::Relative),
            (r"\Users\a", PathRefusal::Relative),
            (r"\\server\share\a", PathRefusal::Unc),
            (r"//server/share", PathRefusal::Unc),
            (r"\\?\UNC\server\share", PathRefusal::Unc),
            (r"\\.\C:\a", PathRefusal::Device),
            (r"\??\C:\a", PathRefusal::Device),
            (r"\\?\Volume{0a1b2c3d-0000-1111-2222-333344445555}\a", PathRefusal::Device),
            (r"\\?\GLOBALROOT\Device\x", PathRefusal::Device),
            (r"C:\a\..\b", PathRefusal::DotSegment),
            (r"C:\a\.\b", PathRefusal::DotSegment),
            (r"C:\a\\b", PathRefusal::EmptySegment),
            (r"C:\a\file.txt:secret", PathRefusal::Stream),
            (r"C:\a\file.txt::$DATA", PathRefusal::Stream),
            (r"C:\a\b.", PathRefusal::TrailingDotOrSpace),
            (r"C:\a\b ", PathRefusal::TrailingDotOrSpace),
            (r"C:\a\CON", PathRefusal::ReservedName),
            (r"C:\a\nul.txt", PathRefusal::ReservedName),
            (r"C:\a\Com1", PathRefusal::ReservedName),
            (r"C:\a\LPT¹", PathRefusal::ReservedName),
            (r"C:\a\b?c", PathRefusal::InvalidChar),
            (r"C:\a\b*", PathRefusal::InvalidChar),
            ("C:\\a\\b\u{1}", PathRefusal::InvalidChar),
            ("C:\\a\0b", PathRefusal::Nul),
        ];
        for (input, want) in cases {
            assert_eq!(n(input), Err(want), "{input}");
        }
        // 비슷하지만 예약 이름이 아닌 것
        assert!(n(r"C:\a\console").is_ok());
        assert!(n(r"C:\a\com10").is_ok());
        assert!(n(r"C:\a\.git").is_ok());
        assert!(n(r"C:\a\.next").is_ok());
    }

    #[test]
    fn within_parent_chain() {
        let root = normalize_str(r"C:\Users\A").unwrap();
        assert!(normalize_str(r"c:\users\a\x").unwrap().is_within(&root));
        assert!(normalize_str(r"C:\Users\A").unwrap().is_within(&root));
        assert!(!normalize_str(r"C:\Users\AB").unwrap().is_within(&root), "접두 글자만 같은 형제");
        let drive = normalize_str(r"C:\").unwrap();
        assert!(root.is_within(&drive));
        assert!(drive.is_within(&drive));
        assert!(!normalize_str(r"D:\Users\A").unwrap().is_within(&drive));
        let p = normalize_str(r"C:\a\b\c").unwrap();
        assert_eq!(p.parent().unwrap().as_str(), r"C:\a\b");
        assert_eq!(normalize_str(r"C:\a").unwrap().parent().unwrap().as_str(), r"C:\");
        assert!(drive.parent().is_none());
        assert_eq!(p.file_name(), "c");
        let chain: Vec<String> = p.chain().iter().map(|x| x.as_str().to_owned()).collect();
        assert_eq!(chain, vec![r"C:\a", r"C:\a\b", r"C:\a\b\c"]);
        assert_eq!(drive.join("x").unwrap().as_str(), r"C:\x");
        assert_eq!(p.join("..").unwrap_err(), PathRefusal::DotSegment);
        assert_eq!(p.verbatim(), PathBuf::from(r"\\?\C:\a\b\c"));
    }

    #[test]
    fn drive_type_refusals() {
        assert_eq!(refuse_drive_type(DriveType::Remote), Err(PathRefusal::NetworkDrive));
        assert_eq!(refuse_drive_type(DriveType::NoRootDir), Err(PathRefusal::NoSuchDrive));
        assert_eq!(refuse_drive_type(DriveType::Fixed), Ok(()));
        assert_eq!(refuse_drive_type(DriveType::Removable), Ok(()));
        assert_eq!(PathRefusal::NameSurrogate.error_detail(), Some(ErrorDetail::ReparseInside));
        assert_eq!(PathRefusal::NotFound.item_result(), ItemResult::Skipped);
        assert_eq!(PathRefusal::OutsideRoots.item_result(), ItemResult::RefusedPath);
    }
}
