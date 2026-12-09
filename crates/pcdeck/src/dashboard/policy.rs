//! 대시보드 웹뷰가 받아들이는 주소·출처 규칙 (순수 함수 — Win32 와 무관, 단위 시험 대상).
//!
//! 페이지는 본체가 메모리에서 내주는 파일(`assets`)뿐이다. 가상 주소 `https://appassets.pcdeck.example/` 는
//! `.example` 최상위 도메인(RFC 2606 예약 — 실제 DNS 에 존재하지 않는다)이라, 본체가 응답을 내주지 못해도
//! 인터넷으로 나가지 않는다. 이 밖의 주소는 탐색(NavigationStarting)에서 취소하고, 자원 요청
//! (WebResourceRequested)에서도 막는다 — 두 겹이다.

/// 가상 호스트 이름.
pub const HOST: &str = "appassets.pcdeck.example";

/// 대시보드의 탭 이름 (`ui/dashboard/main.js` 의 `TABS` 와 같다). `links::DashboardTab` 에 없는 탭(`modes`·`optimize`·`tools`)도 이름으로 연다.
/// `tools` = R12-T6 "도구"(시작 프로그램·예약 작업·기본 앱·이 PC 정보).
pub const TABS: [&str; 9] = ["home", "modes", "optimize", "winset", "tools", "storage", "devices", "settings", "diagnostics"];

/// 알려진 탭 이름이면 그 이름, 아니면 `home`.
pub fn normalize_tab(name: &str) -> &'static str {
    TABS.iter().copied().find(|t| *t == name.trim()).unwrap_or("home")
}

/// 첫 화면 주소. 보여 줄 탭은 주소 조각(`#home` | `#modes` | `#optimize` | `#winset` | `#tools` | `#storage` | `#devices` | `#settings` | `#diagnostics`)으로 넘긴다.
pub fn page_url(tab: &str) -> String {
    format!("https://{HOST}/index.html#{}", normalize_tab(tab))
}

/// `https://` 로 시작하고 호스트가 정확히 [`HOST`] 인가 (사용자 정보 `@`·포트·유사 호스트 거부).
pub fn is_app_uri(uri: &str) -> bool {
    let Some(rest) = uri.strip_prefix("https://") else { return false };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.contains(['@', ':', '\\', ' ']) {
        return false;
    }
    authority.eq_ignore_ascii_case(HOST)
}

/// 탐색(주소 이동)을 허용하는가. 앱 주소만.
pub fn navigation_allowed(uri: &str) -> bool {
    is_app_uri(uri)
}

/// 웹 메시지를 보낸 문서가 우리 페이지인가 (`Source` 값). 문서가 아직 없거나 다른 출처면 거부.
pub fn message_source_allowed(source: &str) -> bool {
    is_app_uri(source)
}

/// 앱 주소에서 경로 부분 (`/index.html`). 쿼리·조각은 뗀다. 앱 주소가 아니면 `None`.
pub fn request_path(uri: &str) -> Option<&str> {
    if !is_app_uri(uri) {
        return None;
    }
    let rest = uri.strip_prefix("https://")?;
    let after_host = &rest[rest.find(['/', '?', '#']).unwrap_or(rest.len())..];
    let end = after_host.find(['?', '#']).unwrap_or(after_host.len());
    let path = &after_host[..end];
    Some(if path.is_empty() { "/" } else { path })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_url_carries_tab() {
        assert_eq!(page_url("home"), "https://appassets.pcdeck.example/index.html#home");
        assert_eq!(page_url("settings"), "https://appassets.pcdeck.example/index.html#settings");
        assert_eq!(page_url("modes"), "https://appassets.pcdeck.example/index.html#modes");
        // 일괄 최적화 탭(R2c-T3b) — T3a 의 `links::DashboardTab::Optimize` 가 이 조각으로 연다
        assert_eq!(page_url("optimize"), "https://appassets.pcdeck.example/index.html#optimize");
    }

    #[test]
    fn unknown_tab_names_fall_back_to_home() {
        for (given, want) in [
            ("modes", "modes"),
            ("optimize", "optimize"),
            ("tools", "tools"),
            ("storage", "storage"),
            ("devices", "devices"),
            (" settings ", "settings"),
            ("", "home"),
            ("메모리", "home"),
            ("../x", "home"),
            ("Optimize", "home"),
        ] {
            assert_eq!(normalize_tab(given), want, "{given:?}");
        }
        // 주소 조각으로 다른 것을 끼워 넣을 수 없다
        assert_eq!(page_url("home#x\"><script>"), "https://appassets.pcdeck.example/index.html#home");
    }

    #[test]
    fn only_the_virtual_host_is_navigable() {
        for ok in [
            "https://appassets.pcdeck.example/index.html",
            "https://appassets.pcdeck.example/",
            "https://appassets.pcdeck.example",
            "https://appassets.pcdeck.example/index.html#settings",
            "https://AppAssets.PCDeck.Example/x?y=1",
        ] {
            assert!(navigation_allowed(ok), "{ok}");
        }
        for bad in [
            "https://example.com/",
            "http://appassets.pcdeck.example/index.html",
            "https://appassets.pcdeck.example.evil.com/",
            "https://evil.com/appassets.pcdeck.example/",
            "https://appassets.pcdeck.example@evil.com/",
            "https://evil.com@appassets.pcdeck.example/",
            "https://appassets.pcdeck.example:8443/",
            "https://appassets.pcdeck.example\\@evil.com/",
            "https://xappassets.pcdeck.example/",
            "file:///C:/Windows/win.ini",
            "about:blank",
            "data:text/html,hi",
            "javascript:alert(1)",
            "ftp://appassets.pcdeck.example/",
            "",
            "https://",
            "//appassets.pcdeck.example/",
        ] {
            assert!(!navigation_allowed(bad), "{bad}");
            assert!(!message_source_allowed(bad), "{bad}");
        }
    }

    #[test]
    fn request_path_strips_query_and_fragment() {
        assert_eq!(request_path("https://appassets.pcdeck.example/index.html#home"), Some("/index.html"));
        assert_eq!(request_path("https://appassets.pcdeck.example/app.js?v=1"), Some("/app.js"));
        assert_eq!(request_path("https://appassets.pcdeck.example"), Some("/"));
        assert_eq!(request_path("https://appassets.pcdeck.example?x"), Some("/"));
        assert_eq!(request_path("https://evil.com/index.html"), None);
    }
}
