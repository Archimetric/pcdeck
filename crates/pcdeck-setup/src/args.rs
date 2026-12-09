//! 명령줄 (SPEC-R6 §2.1).
//!
//! | 인자 | 동작 |
//! |---|---|
//! | (없음) | 설치 화면 |
//! | `/update <버전>` | 앱이 띄우는 업데이트(작은 진행 창) — 자기 버전과 다르면 거부 |
//! | `/uninstall` | 제거 확인 화면 |
//! | `/uninstall-continue` | 내부 전용 — 제거 임시 사본. **폴더 인자 없음** `[M-4]` |
//!
//! 스위치 이름은 대소문자를 가리지 않는다. 알 수 없는 인자·인자 조합(예: `/uninstall` 과 다른 인자)은 거부(종료 코드 3).
//! 시험 기능 `test-root` 빌드만 아래를 더 인식한다(어느 명령과도 함께 — 시험 위치일 뿐 명령의 대상 인자가 아니다):
//! `/test-root <폴더> /test-reg <하위 키>`(둘 다 있어야 함), `/test-version <x.y.z>`(설치기 버전 바꾸기),
//! `/test-auto`(확인 단추를 스스로 누르고 끝 화면은 닫음), `/test-auto-start`(끝 화면에서 [pcdeck 시작]),
//! `/test-no-autostart`(자동 시작 체크 상자 끔), `/test-lang ko|en`(화면 언어 고정 — R13 T-B5, Windows 표시 언어 판정 대신),
//! `/test-theme dark|light|hc`(테마 고정 — 같은 이유. `hc` 는 Windows 고대비가 꺼져 있어도 고대비 팔레트(시스템 색)로 그린다).

use crate::version::Version;
use std::ffi::OsString;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Install,
    Update(Version),
    Uninstall,
    UninstallContinue,
}

#[cfg(feature = "test-root")]
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TestArgs {
    pub root: std::path::PathBuf,
    pub reg: String,
    pub version: Option<Version>,
    pub auto: bool,
    pub auto_start: bool,
    pub no_autostart: bool,
    pub lang: Option<crate::lang::Lang>,
    pub theme: Option<crate::theme::Theme>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    pub command: Command,
    #[cfg(feature = "test-root")]
    pub test: Option<TestArgs>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgError {
    NotUnicode,
    Unknown,
    BadVersion,
}

fn is(a: &str, name: &str) -> bool {
    a.eq_ignore_ascii_case(name)
}

pub fn parse(raw: &[OsString]) -> Result<Args, ArgError> {
    let mut v: Vec<String> = Vec::with_capacity(raw.len());
    for a in raw {
        v.push(a.to_str().ok_or(ArgError::NotUnicode)?.to_owned());
    }
    #[cfg(feature = "test-root")]
    let test = take_test_args(&mut v)?;
    let command = match v.as_slice() {
        [] => Command::Install,
        [a, ver] if is(a, "/update") => Command::Update(Version::parse(ver).ok_or(ArgError::BadVersion)?),
        [a] if is(a, "/uninstall") => Command::Uninstall,
        [a] if is(a, "/uninstall-continue") => Command::UninstallContinue,
        _ => return Err(ArgError::Unknown),
    };
    Ok(Args {
        command,
        #[cfg(feature = "test-root")]
        test,
    })
}

#[cfg(feature = "test-root")]
fn take_test_args(v: &mut Vec<String>) -> Result<Option<TestArgs>, ArgError> {
    let mut t = TestArgs::default();
    let (mut root, mut reg, mut any) = (None, None, false);
    let mut rest = Vec::new();
    let mut it = std::mem::take(v).into_iter();
    while let Some(a) = it.next() {
        if is(&a, "/test-root") {
            root = Some(it.next().ok_or(ArgError::Unknown)?);
        } else if is(&a, "/test-reg") {
            reg = Some(it.next().ok_or(ArgError::Unknown)?);
        } else if is(&a, "/test-version") {
            t.version = Some(Version::parse(&it.next().ok_or(ArgError::Unknown)?).ok_or(ArgError::BadVersion)?);
            any = true;
        } else if is(&a, "/test-auto") {
            t.auto = true;
            any = true;
        } else if is(&a, "/test-auto-start") {
            t.auto = true;
            t.auto_start = true;
            any = true;
        } else if is(&a, "/test-no-autostart") {
            t.no_autostart = true;
            any = true;
        } else if is(&a, "/test-lang") {
            t.lang = Some(crate::lang::Lang::parse(&it.next().ok_or(ArgError::Unknown)?).ok_or(ArgError::Unknown)?);
            any = true;
        } else if is(&a, "/test-theme") {
            t.theme = Some(crate::theme::Theme::parse(&it.next().ok_or(ArgError::Unknown)?).ok_or(ArgError::Unknown)?);
            any = true;
        } else {
            rest.push(a);
        }
    }
    *v = rest;
    match (root, reg) {
        (Some(r), Some(g)) => {
            t.root = std::path::PathBuf::from(r);
            t.reg = g;
            Ok(Some(t))
        }
        (None, None) if !any => Ok(None),
        _ => Err(ArgError::Unknown),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Result<Args, ArgError> {
        parse(&a.iter().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn commands() {
        assert_eq!(p(&[]).unwrap().command, Command::Install);
        assert_eq!(p(&["/update", "0.2.0"]).unwrap().command, Command::Update(Version(0, 2, 0)));
        assert_eq!(p(&["/UNINSTALL"]).unwrap().command, Command::Uninstall);
        assert_eq!(p(&["/uninstall-continue"]).unwrap().command, Command::UninstallContinue);
    }

    /// R-13·M-4: 조합·폴더 인자·모르는 인자 거부
    #[test]
    fn refusals() {
        assert_eq!(p(&["/update"]), Err(ArgError::Unknown));
        assert_eq!(p(&["/update", "0.2"]), Err(ArgError::BadVersion));
        assert_eq!(p(&["/uninstall", "/update", "0.2.0"]), Err(ArgError::Unknown));
        assert_eq!(p(&["/uninstall", "x"]), Err(ArgError::Unknown));
        assert_eq!(p(&["/uninstall-continue", r"C:\Windows"]), Err(ArgError::Unknown));
        assert_eq!(p(&["/install"]), Err(ArgError::Unknown));
        assert_eq!(p(&["--uninstall"]), Err(ArgError::Unknown));
        assert_eq!(p(&[""]), Err(ArgError::Unknown));
    }

    /// 시험 인자는 시험 기능 빌드에서만 — 기본 빌드에서는 모르는 인자로 거부
    #[cfg(not(feature = "test-root"))]
    #[test]
    fn test_switches_unknown_in_default_build() {
        assert_eq!(p(&["/test-root", r"C:\t", "/test-reg", r"Software\pcdeck-test-x"]), Err(ArgError::Unknown));
        assert_eq!(p(&["/uninstall", "/test-auto"]), Err(ArgError::Unknown));
    }

    #[cfg(feature = "test-root")]
    #[test]
    fn test_switches() {
        let a = p(&["/test-root", r"C:\t r", "/uninstall", "/test-reg", r"Software\pcdeck-test-x", "/test-auto"]).unwrap();
        assert_eq!(a.command, Command::Uninstall);
        let t = a.test.unwrap();
        assert_eq!(t.root, std::path::PathBuf::from(r"C:\t r"));
        assert!(t.auto && !t.auto_start);
        // 둘 중 하나만·시험 위치 없이 시험 스위치만 → 거부
        assert_eq!(p(&["/test-root", r"C:\t"]), Err(ArgError::Unknown));
        assert_eq!(p(&["/test-auto"]), Err(ArgError::Unknown));
        assert_eq!(p(&["/test-version", "1.0.0"]), Err(ArgError::Unknown));
        let a = p(&["/test-root", "x", "/test-reg", "y", "/test-version", "1.2.3"]).unwrap();
        assert_eq!(a.test.unwrap().version, Some(Version(1, 2, 3)));
        // R13 T-B5: 언어·테마 고정(모르는 값·값 없음·시험 위치 없이는 거부)
        use crate::lang::Lang;
        use crate::theme::Theme;
        let a = p(&["/test-root", "x", "/test-reg", "y", "/test-lang", "en", "/test-theme", "hc"]).unwrap();
        let t = a.test.unwrap();
        assert_eq!((t.lang, t.theme), (Some(Lang::En), Some(Theme::HighContrast)));
        let a = p(&["/test-root", "x", "/test-reg", "y", "/test-lang", "ko", "/test-theme", "light"]).unwrap();
        let t = a.test.unwrap();
        assert_eq!((t.lang, t.theme), (Some(Lang::Ko), Some(Theme::Light)));
        assert_eq!(p(&["/test-root", "x", "/test-reg", "y", "/test-lang", "fr"]), Err(ArgError::Unknown));
        assert_eq!(p(&["/test-root", "x", "/test-reg", "y", "/test-theme", "blue"]), Err(ArgError::Unknown));
        assert_eq!(p(&["/test-root", "x", "/test-reg", "y", "/test-lang"]), Err(ArgError::Unknown));
        assert_eq!(p(&["/test-lang", "en"]), Err(ArgError::Unknown));
        assert_eq!(p(&["/test-root", "x", "/test-reg", "y", "/uninstall", "z"]), Err(ArgError::Unknown));
    }
}
