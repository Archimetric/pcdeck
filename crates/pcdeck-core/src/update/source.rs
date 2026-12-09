//! 배포처 (SPEC-R6 §4.1 `[M-7]` `[M-9]`) — **배포처는 이 파일의 상수뿐**이다. 설정 키·환경 변수·명령줄·DB 어떤 것으로도 바꿀 수 없다.
//!
//! - [`OWNER`]·[`REPO`] = 배포 전용 GitHub 계정(또는 조직)·저장소 이름. **개인 계정 이름 금지**(누출 값 검사가 막는다 — §4.1 `[M-9]`).
//!   S7 에서 제품 소유자가 고른 값(`futurelabinvest/pcdeck-app`, 2026-11-20)으로 채웠다. 둘 다 비우면 [`configured`] = `None` =
//!   "배포처 없음" → 요청 0. **운영 생성자(`service::UpdateHandle::start_system`)만 이 상수를 쓴다** — 앱 시험 모드·시험 실행은 운영
//!   배포처로 가지 않는다(`docs/r6/S7-RESULT.md` §4).
//! - 허용 호스트는 둘뿐(SP-1 실측 2026-11-20 — `github.com` 이 302 로 `release-assets.githubusercontent.com` 에 넘김, `latest/download`
//!   는 `github.com` 안에서 한 번 더 302). [`Host`] 열거형이 그 둘만 표현한다 — 연결(`fetch.rs`)에는 이 상수 문자열만 넘어간다.
//! - 시험은 cargo 기능 `test-keys` 의 주입 생성자로만 다른 [`Source`] 를 넣는다(release 결과물에 없음 — `service.rs`).
//!
//! 공식 문서 대조(docs.github.com "Linking to releases", 2026-11-20): "To link directly to a download of your latest release asset that
//! was manually uploaded, the suffix is /releases/latest/download/asset-name.zip" → 목록 주소 = [`Source::list_path`].

/// 배포 전용 GitHub 조직 이름 — 제품 결정 2026-11-20(원장 R-008: 조직 `futurelabinvest`). 개인 계정 이름이 아니다(§4.1 `[M-9]`).
/// 빈 값으로 두면 배포처 없음(요청 0).
pub const OWNER: &str = "futurelabinvest";
/// 배포 전용 공개 저장소 이름 — 제품 결정 2026-11-20(저장소 이름은 pcdeck-app). 빈 값 = 배포처 없음.
pub const REPO: &str = "pcdeck-app";

/// 목록 파일 이름(릴리스 자산).
pub const LIST_ASSET: &str = "update.json";

/// 허용 호스트 — 이 둘 밖으로는 연결하지 않는다(§4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Host {
    /// `github.com`
    GitHub,
    /// `release-assets.githubusercontent.com`
    ReleaseAssets,
}

/// 허용 호스트 이름(ASCII 소문자) 2개 — 순서 = [`Host::ALL`].
pub const ALLOWED_HOSTS: [&str; 2] = ["github.com", "release-assets.githubusercontent.com"];

impl Host {
    pub const ALL: [Host; 2] = [Host::GitHub, Host::ReleaseAssets];

    /// 호스트 이름(ASCII 소문자).
    pub fn name(self) -> &'static str {
        match self {
            Host::GitHub => ALLOWED_HOSTS[0],
            Host::ReleaseAssets => ALLOWED_HOSTS[1],
        }
    }

    /// 이미 ASCII 소문자로 바꾼 이름이 허용 목록과 **완전히 같을 때만**.
    pub fn from_lower(name: &str) -> Option<Host> {
        Host::ALL.into_iter().find(|h| h.name() == name)
    }
}

/// 배포처 하나(계정·저장소).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    owner: String,
    repo: String,
}

/// GitHub 계정·저장소 이름 모양(영문·숫자·`-`·`_`·`.`, 1~100자, `.` 으로 시작하지 않음, `..` 없음). 경로 조각으로 그대로 쓰므로
/// 경로를 바꾸는 글자가 들어가지 않게 한다.
fn name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && !s.starts_with('.')
        && !s.contains("..")
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

impl Source {
    /// 이름 모양이 맞을 때만(시험 주입·상수 모두 같은 검사).
    pub fn new(owner: &str, repo: &str) -> Option<Source> {
        (name_ok(owner) && name_ok(repo)).then(|| Source { owner: owner.to_owned(), repo: repo.to_owned() })
    }

    /// 목록 요청 경로(호스트 [`Host::GitHub`]) — `/<OWNER>/<REPO>/releases/latest/download/update.json`.
    pub fn list_path(&self) -> String {
        format!("/{}/{}/releases/latest/download/{LIST_ASSET}", self.owner, self.repo)
    }

    /// 목록의 `url` 이 이 글자로 시작해야 한다 — `https://github.com/<OWNER>/<REPO>/releases/download/`(§4.2 3).
    pub fn download_prefix(&self) -> String {
        format!("https://github.com/{}/{}/releases/download/", self.owner, self.repo)
    }

    /// 배포 페이지(연속 실패 안내의 **링크 글자** — 자동으로 열지 않는다, §4.3 `[R-8]`).
    pub fn release_page(&self) -> String {
        format!("https://github.com/{}/{}/releases", self.owner, self.repo)
    }
}

/// 이 빌드의 배포처. 상수가 비었으면(또는 모양이 틀리면) `None` = 배포처 없음 → 요청 0.
pub fn configured() -> Option<Source> {
    Source::new(OWNER, REPO)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_shape() {
        // 비었을 때와 찼을 때 모두 맞는 모양 검사(S7): 둘 다 비면 배포처 없음(요청 0), 하나만 비우지 않는다, 찼으면 이름 모양·경로.
        match (OWNER.is_empty(), REPO.is_empty()) {
            (true, true) => assert!(configured().is_none()),
            (false, false) => {
                let s = configured().expect("채운 상수는 이름 모양 검사를 통과해야 한다");
                assert_eq!(s.list_path(), format!("/{OWNER}/{REPO}/releases/latest/download/update.json"));
                assert_eq!(s.download_prefix(), format!("https://github.com/{OWNER}/{REPO}/releases/download/"));
                assert!(
                    OWNER.bytes().chain(REPO.bytes()).all(|b| !b.is_ascii_uppercase()),
                    "소문자로 고정 — 목록 url 접두 비교가 글자 그대로다"
                );
                // [M-9] 개인 계정 이름이 아님 — 이 PC 의 Windows 사용자 이름·프로필 폴더 이름을 **실행 때** 읽어 대조한다(값을 소스에
                // 적지 않는다). 배포물 전체의 개인 값 검사는 S1 누출 검사기(tools/check_leak.py)가 한다.
                let owner = OWNER.to_ascii_lowercase();
                for var in ["USERNAME", "USERPROFILE"] {
                    let v = std::env::var(var).unwrap_or_default();
                    let name = v.rsplit(['\\', '/']).next().unwrap_or("").to_ascii_lowercase();
                    if name.len() >= 3 {
                        assert!(!owner.contains(&name) && !name.contains(&owner), "OWNER 가 이 PC 사용자 이름과 겹친다({var})");
                    }
                }
            }
            _ => panic!("OWNER·REPO 는 둘 다 채우거나 둘 다 비운다"),
        }
    }

    #[test]
    fn names_and_paths() {
        let s = Source::new("pcdeck-release", "pcdeck").unwrap();
        assert_eq!(s.list_path(), "/pcdeck-release/pcdeck/releases/latest/download/update.json");
        assert_eq!(s.download_prefix(), "https://github.com/pcdeck-release/pcdeck/releases/download/");
        for bad in ["", ".x", "a..b", "a/b", "a b", "a%2f", "가"] {
            assert!(Source::new(bad, "r").is_none(), "{bad}");
        }
        assert_eq!(Host::from_lower("github.com"), Some(Host::GitHub));
        assert_eq!(Host::from_lower("release-assets.githubusercontent.com"), Some(Host::ReleaseAssets));
        assert_eq!(Host::from_lower("github.com."), None);
        assert_eq!(Host::from_lower("objects.githubusercontent.com"), None);
    }
}
