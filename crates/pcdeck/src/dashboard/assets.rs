//! 대시보드 화면 파일 — 실행 파일에 포함해(`include_bytes!`) 메모리에서 내준다. 디스크의 `ui/` 폴더가 없어도
//! 열리고, 설치된 뒤 파일을 바꿔치기할 수 없다. 웹 쪽 소스는 저장소 `ui/dashboard/` (프레임워크·npm·외부 요청 없음).

use super::policy;

#[derive(Debug, PartialEq, Eq)]
pub struct Asset {
    pub path: &'static str,
    pub mime: &'static str,
    pub body: &'static [u8],
}

macro_rules! asset {
    ($path:literal, $mime:expr, $file:literal) => {
        Asset { path: $path, mime: $mime, body: include_bytes!(concat!("../../../../ui/dashboard/", $file)) }
    };
}

const HTML: &str = "text/html; charset=utf-8";
const CSS: &str = "text/css; charset=utf-8";
const JS: &str = "text/javascript; charset=utf-8";

pub const ASSETS: &[Asset] = &[
    asset!("/index.html", HTML, "index.html"),
    asset!("/style.css", CSS, "style.css"),
    asset!("/format.js", JS, "format.js"),
    asset!("/names.js", JS, "names.js"),
    asset!("/bridge.js", JS, "bridge.js"),
    asset!("/dom.js", JS, "dom.js"),
    asset!("/winset-text.js", JS, "winset-text.js"),
    asset!("/i18n-dom.js", JS, "i18n-dom.js"),
    asset!("/theme.js", JS, "theme.js"),
    asset!("/home.js", JS, "home.js"),
    asset!("/agent-sessions.js", JS, "agent-sessions.js"),
    asset!("/history.js", JS, "history.js"),
    asset!("/summary.js", JS, "summary.js"),
    asset!("/modes-info.js", JS, "modes-info.js"),
    asset!("/modes-rows.js", JS, "modes-rows.js"),
    asset!("/modes-runs.js", JS, "modes-runs.js"),
    asset!("/modes-edit.js", JS, "modes-edit.js"),
    asset!("/modes-protect.js", JS, "modes-protect.js"),
    asset!("/modes.js", JS, "modes.js"),
    asset!("/optimize-list.js", JS, "optimize-list.js"),
    asset!("/optimize-info.js", JS, "optimize-info.js"),
    asset!("/optimize.js", JS, "optimize.js"),
    asset!("/storage-text.js", JS, "storage-text.js"),
    asset!("/storage-model.js", JS, "storage-model.js"),
    asset!("/storage-dialog.js", JS, "storage-dialog.js"),
    asset!("/storage-scan.js", JS, "storage-scan.js"),
    asset!("/storage-items.js", JS, "storage-items.js"),
    asset!("/storage-tools.js", JS, "storage-tools.js"),
    asset!("/storage-root.js", JS, "storage-root.js"),
    asset!("/storage-preview.js", JS, "storage-preview.js"),
    asset!("/storage-result.js", JS, "storage-result.js"),
    asset!("/quarantine.js", JS, "quarantine.js"),
    asset!("/quarantine-purge.js", JS, "quarantine-purge.js"),
    asset!("/cloud.js", JS, "cloud.js"),
    asset!("/storage.js", JS, "storage.js"),
    asset!("/winset-model.js", JS, "winset-model.js"),
    asset!("/winset-ui.js", JS, "winset-ui.js"),
    asset!("/winset-warn.js", JS, "winset-warn.js"),
    asset!("/winset-view.js", JS, "winset-view.js"),
    asset!("/winset-preview.js", JS, "winset-preview.js"),
    asset!("/winset-history.js", JS, "winset-history.js"),
    asset!("/winset-drift.js", JS, "winset-drift.js"),
    asset!("/winset-lang.js", JS, "winset-lang.js"),
    asset!("/theme-choice.js", JS, "theme-choice.js"),
    asset!("/winset.js", JS, "winset.js"),
    asset!("/tools-common.js", JS, "tools-common.js"),
    asset!("/tools-startup.js", JS, "tools-startup.js"),
    asset!("/tools-tasks.js", JS, "tools-tasks.js"),
    asset!("/tools-apps.js", JS, "tools-apps.js"),
    asset!("/tools-pcinfo.js", JS, "tools-pcinfo.js"),
    asset!("/tools.js", JS, "tools.js"),
    asset!("/claude-text.js", JS, "claude-text.js"),
    asset!("/claude-dialog.js", JS, "claude-dialog.js"),
    asset!("/claude-diff.js", JS, "claude-diff.js"),
    asset!("/claude.js", JS, "claude.js"),
    asset!("/peers-text.js", JS, "peers-text.js"),
    asset!("/peers-dialog.js", JS, "peers-dialog.js"),
    asset!("/peers-approve.js", JS, "peers-approve.js"),
    asset!("/peers-host.js", JS, "peers-host.js"),
    asset!("/peers-join.js", JS, "peers-join.js"),
    asset!("/peers.js", JS, "peers.js"),
    asset!("/settings.js", JS, "settings.js"),
    asset!("/docs.js", JS, "docs.js"),
    asset!("/update-text.js", JS, "update-text.js"),
    asset!("/update.js", JS, "update.js"),
    asset!("/calendar.js", JS, "calendar.js"),
    asset!("/diagnostics.js", JS, "diagnostics.js"),
    asset!("/main.js", JS, "main.js"),
];

/// 응답에 붙이는 보안 헤더. 스크립트·스타일은 같은 출처 파일만(인라인 없음), 연결(fetch·XHR·WebSocket)·프레임·
/// 폼·`<base>`·객체는 모두 막는다. 웹 메시지(postMessage)는 CSP 의 대상이 아니다.
/// `'self'` = `https://appassets.pcdeck.example` — `WebResourceRequested` 로 내준 문서는 그 HTTPS 주소의 출처를 갖는다(learn.microsoft.com
/// "Working with local content"). `index.html` 의 `<meta http-equiv="Content-Security-Policy">`(R12-T6, SPEC-R12 H-1 ④)는 이 헤더와 **함께**
/// 적용된다 — 정책이 여럿이면 모두를 만족해야 하므로(더 좁아지기만 한다) 메타가 이 헤더보다 넓은 칸(`img-src data:`)은 효과가 없다.
pub const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'none'; \
font-src 'none'; media-src 'none'; object-src 'none'; frame-src 'none'; child-src 'none'; worker-src 'none'; \
base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// 요청 하나의 처리 결과.
#[derive(Debug, PartialEq, Eq)]
pub enum Served {
    File(&'static Asset),
    /// 우리 주소인데 그런 파일이 없다
    NotFound,
    /// 우리 주소가 아니다 — 네트워크로 나가지 못하게 막는다
    Blocked,
    /// GET 이 아닌 방법
    MethodNotAllowed,
}

pub fn lookup(path: &str) -> Option<&'static Asset> {
    let path = if path == "/" { "/index.html" } else { path };
    ASSETS.iter().find(|a| a.path == path)
}

/// 주소와 HTTP 방법으로 무엇을 내줄지 정한다.
pub fn serve(uri: &str, method: &str) -> Served {
    let Some(path) = policy::request_path(uri) else { return Served::Blocked };
    if !method.eq_ignore_ascii_case("GET") {
        return Served::MethodNotAllowed;
    }
    match lookup(path) {
        Some(a) => Served::File(a),
        None => Served::NotFound,
    }
}

/// `CreateWebResourceResponse` 의 헤더 문자열 (`이름: 값` 을 CRLF 로 이은 것).
pub fn headers_for(mime: &str) -> String {
    format!(
        "Content-Type: {mime}\r\nContent-Security-Policy: {CSP}\r\nX-Content-Type-Options: nosniff\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer"
    )
}

pub fn blocked_headers() -> String {
    "Content-Type: text/plain; charset=utf-8\r\nCache-Control: no-store".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(path: &str) -> String {
        String::from_utf8(lookup(path).unwrap().body.to_vec()).unwrap()
    }

    /// 문구 표의 한국어 문구(R13 T-B2 — 화면 글자는 `index.html` 의 `data-t` 키·화면 파일의 `PC.t` 키이고, 글자 원본은 코어 표 하나다). 표에 없는 키는 실패.
    fn ko(key: &str) -> &'static str {
        pcdeck_core::i18n::table::text(key, pcdeck_core::i18n::Lang::Ko).unwrap_or_else(|| panic!("문구 표에 없는 키: {key}"))
    }

    /// 영어 문구.
    fn en(key: &str) -> &'static str {
        pcdeck_core::i18n::table::text(key, pcdeck_core::i18n::Lang::En).unwrap_or_else(|| panic!("문구 표에 없는 키: {key}"))
    }

    /// 한국어 글자가 문구 표 어딘가에 있는가 — 줄 전체이거나 줄의 앞부분(`저장했습니다: ` 처럼 `{이름}` 앞 조각)이거나, 8글자 이상이면 줄 안에 들어 있으면 된다.
    fn on_screen(w: &str) -> bool {
        let w = w.trim_end();
        pcdeck_core::i18n::table::entries().any(|e| e.ko == w || e.ko.starts_with(w) || (w.chars().count() >= 8 && e.ko.contains(w)))
    }

    /// `index.html` 의 정적 글자 키(`data-t`·`data-t-<속성>`) — 문구 표에 두 언어 모두 있어야 한다.
    fn html_keys(html: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = html;
        while let Some(i) = rest.find("data-t") {
            rest = &rest[i + 6..];
            if !(rest.starts_with("=\"") || rest.starts_with('-')) {
                continue; // data-tab 같은 다른 속성
            }
            let Some(eq) = rest.find("=\"") else { break };
            let head = &rest[..eq];
            if !head.chars().all(|c| c.is_ascii_lowercase() || c == '-') {
                continue;
            }
            let after = &rest[eq + 2..];
            let Some(end) = after.find('"') else { break };
            out.push(after[..end].to_owned());
            rest = &after[end..];
        }
        out
    }

    /// 모든 정적 글자 키가 두 언어 표에 있고, `index.html` 의 보이는 글자(주석 밖)에 한글이 없다.
    #[test]
    fn index_html_carries_only_text_table_keys() {
        let html = text("/index.html");
        // 주석을 뺀 글자 — 정적 글자는 키뿐이다(AC-103)
        let mut visible = String::new();
        let mut rest = html.as_str();
        while let Some(i) = rest.find("<!--") {
            visible.push_str(&rest[..i]);
            rest = &rest[i + 4..];
            rest = &rest[rest.find("-->").map_or(rest.len(), |j| j + 3)..];
        }
        visible.push_str(rest);
        let keys = html_keys(&visible);
        assert!(keys.len() > 120, "data-t 키 {}개", keys.len());
        for k in &keys {
            assert!(pcdeck_core::i18n::table::text(k, pcdeck_core::i18n::Lang::Ko).is_some(), "한국어 문구 없음: {k}");
            assert!(pcdeck_core::i18n::table::text(k, pcdeck_core::i18n::Lang::En).is_some(), "영어 문구 없음: {k}");
        }
        assert!(!visible.chars().any(|c| ('\u{ac00}'..='\u{d7a3}').contains(&c)), "index.html 에 한글 글자");
        // 화면 언어·테마가 `<html>` 속성으로 따라간다(theme.js·i18n-dom.js 가 바꾼다) — 처음은 어두운
        assert!(html.contains("<html lang=\"ko\" data-theme=\"dark\">"));
        for f in ["/i18n-dom.js", "/theme.js", "/theme-choice.js"] {
            assert!(lookup(f).is_some(), "{f}");
        }
        // 자동 테마는 앱이 정한다 — 웹뷰의 prefers-color-scheme 을 직접 따르지 않는다(사용자가 고른 값과 어긋남)
        assert!(!text("/style.css").contains("prefers-color-scheme"));
    }

    #[test]
    fn index_and_root_are_served_other_hosts_are_blocked() {
        let root = serve("https://appassets.pcdeck.example/", "GET");
        let index = serve("https://appassets.pcdeck.example/index.html#settings", "GET");
        assert!(matches!(root, Served::File(a) if a.path == "/index.html"));
        assert_eq!(root, index);
        assert_eq!(serve("https://appassets.pcdeck.example/secret.txt", "GET"), Served::NotFound);
        assert_eq!(serve("https://appassets.pcdeck.example/index.html", "POST"), Served::MethodNotAllowed);
        for external in ["https://example.com/a.js", "http://appassets.pcdeck.example/index.html", "file:///C:/x", "https://evil.test/"] {
            assert_eq!(serve(external, "GET"), Served::Blocked, "{external}");
        }
    }

    #[test]
    fn every_file_the_page_references_is_embedded() {
        let html = text("/index.html");
        let mut refs = Vec::new();
        for attr in ["src=\"", "href=\""] {
            let mut rest = html.as_str();
            while let Some(i) = rest.find(attr) {
                rest = &rest[i + attr.len()..];
                let end = rest.find('"').unwrap();
                refs.push(rest[..end].to_owned());
            }
        }
        assert!(refs.len() >= 8, "참조 {refs:?}");
        for r in &refs {
            assert!(!r.contains("://") && !r.starts_with("//"), "외부 참조 금지: {r}");
            assert!(lookup(&format!("/{r}")).is_some(), "포함되지 않은 파일: {r}");
        }
        // 반대로, 포함한 파일은 모두 페이지가 쓴다 (죽은 파일 방지)
        for a in ASSETS.iter().filter(|a| a.path != "/index.html") {
            assert!(refs.iter().any(|r| format!("/{r}") == a.path), "참조되지 않는 파일: {}", a.path);
        }
    }

    const BANNED: [&str; 21] = [
        "http://", "https://", "fetch(", "XMLHttpRequest", "WebSocket", "EventSource", "sendBeacon", "importScripts", "eval(",
        "new Function", "document.write", "innerHTML", "outerHTML", "insertAdjacentHTML", "@import", "url(", "<iframe", "<form",
        "<img", "<link rel=\"preload", "javascript:",
    ];

    fn banned_in(body: &str) -> Vec<&'static str> {
        BANNED.iter().copied().filter(|b| body.contains(b)).collect()
    }

    /// 프레임워크·외부 요청·인라인 실행 통로가 화면 파일에 없다 (페이지는 웹 메시지로만 본체와 말한다).
    #[test]
    fn page_has_no_network_or_dynamic_code_paths() {
        for a in ASSETS {
            let body = std::str::from_utf8(a.body).unwrap();
            assert_eq!(banned_in(body), Vec::<&str>::new(), "{} 에 금지된 표현", a.path);
            assert!(!body.contains('\u{feff}') && !body.contains('\u{fffd}'), "{} 인코딩", a.path);
        }
        let html = text("/index.html");
        assert!(!html.contains("<script>") && !html.contains(" style=") && !html.contains(" onclick="), "인라인 코드·스타일 금지");
    }

    /// 음성 대조군: 검사기가 실제로 나쁜 표현을 잡는다 (항상 통과하는 검사가 아니다).
    #[test]
    fn banned_check_catches_bad_samples() {
        for bad in [
            "fetch('https://evil.example/x')",
            "el.innerHTML = x",
            "new WebSocket('wss://x')",
            "@import url(//x)",
            "<img src=x onerror=alert(1)>",
            "eval(code)",
        ] {
            assert!(!banned_in(bad).is_empty(), "{bad}");
        }
        assert!(banned_in("el.textContent = 'ok'; const a = {};").is_empty());
    }

    /// SPEC-R12 H-1 ④: `index.html` 에 CSP 메타(문안 그대로)가 `<head>` 안, 첫 스크립트·스타일 참조보다 앞에 있다. 도구 탭(R12-T6) 단추·패널·화면 파일이
    /// 등록돼 있고, 도구 화면 파일은 열거 글자를 마크업으로 넣는 통로(`setAttribute('style'`·`.style.cssText`·`setAttribute('on`)가 없다.
    #[test]
    fn index_carries_the_csp_meta_and_the_tools_tab() {
        let html = text("/index.html");
        let meta = r#"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:">"#;
        let at = html.find(meta).expect("CSP 메타 문안");
        assert!(at < html.find("</head>").unwrap() && at < html.find("<link rel=\"stylesheet\"").unwrap(), "메타는 head 안, 스타일 참조보다 앞");
        assert!(html.contains("id=\"tab-tools\"") && html.contains("id=\"panel-tools\"") && html.contains("id=\"tools-root\""));
        for f in ["/tools-common.js", "/tools-startup.js", "/tools-tasks.js", "/tools-apps.js", "/tools-pcinfo.js", "/tools.js"] {
            let body = text(f);
            for bad in ["setAttribute('style'", ".style.cssText", "setAttribute('on", "style:"] {
                assert!(!body.contains(bad), "{f} 에 {bad}");
            }
        }
        // 이 PC 정보 화면은 보이기 시작·끝날 때 캡처 제외 명령을 보낸다(M-7 ①)
        assert!(text("/tools.js").contains("'dashboard.capture_view'"));
    }

    #[test]
    fn page_follows_the_spec_text() {
        let html = text("/index.html");
        // F-00.6: 설정 맨 첫 줄(설정 탭의 첫 요소)
        let settings = html.split("id=\"panel-settings\"").nth(1).unwrap();
        let first_p = settings.split("<p").nth(1).unwrap();
        assert!(first_p.contains("data-t=\"dash.settings.telemetry\""), "{first_p}");
        assert_eq!(ko("dash.settings.telemetry"), pcdeck_core::ipc::update::text::TELEMETRY);
        assert_eq!(ko("dash.settings.telemetry"), "텔레메트리: 꺼짐 — pcdeck 은 사용 정보를 보내지 않습니다"); // R6 S6 문구(SPEC-R6 §5)
        assert_eq!(en("dash.settings.telemetry"), "Telemetry: off — pcdeck does not send usage information");
        for id in ["in-capture_exclude", "in-presentation_mode", "in-bar_show_disk", "btn-safe-clear", "capture-warning"] {
            assert!(html.contains(&format!("id=\"{id}\"")), "{id}");
        }
        // 한국어 화면: 발표 모드 오탐 문구, 캡처 제외 설명 — 글자는 문구 표(키가 index.html 에 있다)
        assert!(html.contains("data-t=\"dash.settings.presentation_hint_auto\""));
        assert!(ko("dash.settings.presentation_hint_auto").contains("오탐"));
        assert!(ko("dash.settings.capture_hint").contains("내가 직접 찍는 스크린샷에도 막대가 찍히지 않습니다"));
        assert!(ko("dash.settings.capture_warning").contains("이 PC 에서는 화면 공유에 막대가 보일 수 있습니다"));
        assert!(html.contains("<html lang=\"ko\""));
    }

    /// 업데이트 화면(R6 S6)의 문구가 본체(코어 `ipc::update::text`)와 같은 글자다 — 고정 글자는 index.html, 바뀌는 글자는 `update-text.js`(`x.y.z` 자리표시자 그대로).
    /// 본체가 응답에 실어 보내는 문구(사유·메시지)는 화면 파일에 없어도 된다. 03 과의 대조는 코어 시험(`update_doc_strings`).
    #[test]
    fn update_texts_match_the_core() {
        use pcdeck_core::ipc::update::text as t;
        let html = text("/index.html");
        let js = text("/update-text.js");
        // 고정 글자는 index.html 의 키(data-t)이고 글자는 문구 표 — 코어 상수와 글자까지 같다(R13 T-B2)
        for (key, s) in [
            ("dash.settings.telemetry", t::TELEMETRY), ("dash.update.title", t::CARD_TITLE), ("dash.update.switch_label", t::SWITCH_LABEL),
            ("dash.update.switch_hint", t::SWITCH_HINT), ("dash.update.btn_check", t::BTN_CHECK), ("dash.update.btn_install", t::BTN_INSTALL),
            ("dash.update.btn_later", t::BTN_LATER), ("dash.update.btn_restart", t::BTN_RESTART), ("dash.update.banner", t::BANNER),
        ] {
            assert!(html.contains(&format!("data-t=\"{key}\"")), "index.html 에 키 없음: {key}");
            assert_eq!(ko(key), s, "{key}");
        }
        // 상태 글은 문구 표 키(update-text.js 가 지금 언어로 찾는다) — 한국어 열이 코어 상수와 글자까지 같다({version} = x.y.z)
        for (key, s) in [
            ("no_source", t::STATUS_NO_SOURCE), ("off", t::STATUS_OFF), ("never", t::STATUS_NEVER), ("checking", t::STATUS_CHECKING),
            ("up_to_date", t::STATUS_UP_TO_DATE), ("last_check", t::LAST_CHECK), ("available", t::STATUS_AVAILABLE), ("notes_label", t::NOTES_LABEL),
            ("downloading", t::STATUS_DOWNLOADING), ("ready", t::STATUS_READY), ("later", t::STATUS_LATER), ("running_version", t::RUNNING_VERSION),
            ("installed_version", t::INSTALLED_VERSION), ("not_installed", t::NOT_INSTALLED), ("elsewhere", t::ELSEWHERE),
        ] {
            assert!(js.contains(&format!("'{key}'")), "update-text.js 가 키를 쓰지 않음: {key}");
            assert_eq!(ko(&format!("dash.update.{key}")).replace("{version}", "x.y.z"), s, "{key}");
            assert!(!en(&format!("dash.update.{key}")).is_empty());
        }
        // 문구 표(`ALL`)의 나머지 = 본체가 응답에 싣는 글자 — 화면 파일 어디에도 중복 정의가 없다(둘 곳이 하나)
        let page: Vec<&str> = [html.as_str(), js.as_str()].into();
        let server_only = [t::LAUNCH_FAILED, t::CHECK_TOO_SOON, t::CHECK_BUSY, t::INSTALL_OFF, t::INSTALL_NOT_OFFERED, t::INSTALL_BUSY, t::RESTART_NOT_POSSIBLE, t::UNAVAILABLE];
        for s in server_only {
            assert!(page.iter().all(|p| !p.contains(s)), "본체 글자가 화면 파일에 복사돼 있음: {s}");
        }
        // 스위치 설명은 SPEC-R6 §4.4 원문: GitHub·IP 주소·전체 횟수, 그리고 pcdeck 의 정보는 보내지 않는다는 말
        for must in ["하루 한 번 GitHub 에 연결", "이 PC 의 IP 주소", "목록을 내려받은 전체 횟수", "pcdeck 의 정보는 보내지 않습니다"] {
            assert!(ko("dash.update.switch_hint").contains(must), "{must}");
        }
        for must in ["once a day", "IP address", "total number of times", "No information from pcdeck is sent"] {
            assert!(en("dash.update.switch_hint").contains(must), "{must}");
        }
        // 변경 내용은 textContent + pre-line 으로만(마크업 해석 없음), 스위치는 설정 키 `update_check_enabled` 하나
        let ujs = text("/update.js");
        assert!(ujs.contains("setText('upd-notes', notes ? PC.t.pick(s, 'notes') : '')") && ujs.contains("textContent"));
        let css = text("/style.css");
        assert!(css.contains(".upd-notes { white-space: pre-line;"));
        assert!(html.contains("id=\"in-update_check_enabled\"") && text("/settings.js").contains("'update_check_enabled'"));
        // 배너는 설정 탭 안이 아니라 탭 패널들 위에 있다(홈·설정 둘 다에서 보임)
        let banner_at = html.find("id=\"restart-banner\"").unwrap();
        assert!(html.find("<main>").unwrap() < banner_at && banner_at < html.find("id=\"panel-home\"").unwrap(), "배너는 탭 패널들 위");
        // 화면 안 `dialog` 를 이 기능이 새로 만들지 않는다(오버레이 클릭 흡수 함정)
        for f in ["/update.js", "/update-text.js"] {
            assert!(!text(f).contains("dialog") && !text(f).contains("showModal"), "{f}");
        }
    }

    /// `names.js` 의 사전이 Rust `text::KNOWN_NAMES` 와 같다 (두 곳에 있는 같은 사전의 어긋남 방지).
    #[test]
    fn name_dictionary_matches_rust() {
        let js = text("/names.js");
        // explorer.exe 는 Windows 가 언어마다 다르게 부르는 이름이라 두 쪽 모두 문구 표 키(native.name.file_explorer)에서 찾는다 — 사전의 값은 비교하지 않는다
        for (exe, shown) in crate::text::KNOWN_NAMES.iter().filter(|(exe, _)| *exe != "explorer.exe") {
            assert!(js.contains(&format!("'{exe}': '{shown}',")), "names.js 에 {exe} -> {shown} 없음");
        }
        assert!(js.contains("native.name.file_explorer") && !js.contains("'explorer.exe':"), "names.js 의 explorer.exe 는 문구 표 키");
        assert_eq!(
            js.lines().filter(|l| l.contains(".exe': '")).count(),
            crate::text::KNOWN_NAMES.len() - 1,
            "names.js 에만 있는 항목"
        );
    }

    /// 작업 모드 탭의 안전 규칙(F-02.1·F-02.18, 결재 F-D19)이 화면 파일에 그대로 있다. 화면 동작은 실행 중인 대시보드에서
    /// 따로 본다(AC-46) — 이 시험은 파일에서 바로 읽을 수 있는 약속만 지킨다.
    #[test]
    fn modes_tab_keeps_the_no_precheck_rules_and_core_texts() {
        use pcdeck_core::protect::ProtectReason;
        let html = text("/index.html");
        for id in ["tab-modes", "panel-modes", "btn-mode-new", "modes-edit-view", "runs-body", "prot-builtin", "prot-add"] {
            assert!(html.contains(&format!("id=\"{id}\"")), "{id}");
        }
        let info = text("/modes-info.js");
        // 본체와 같은 글자여야 하는 문구 두 곳(닫기 경고, 보호 근거 코드)
        assert_eq!(ko("dash.modes.warn_unsaved"), pcdeck_core::modes::plan::WARN_UNSAVED, "닫기 경고 = 코어 상수 글자까지");
        assert_eq!(ko("dash.modes.warn_cloud"), pcdeck_core::modes::plan::WARN_CLOUD);
        for r in [ProtectReason::MicOrCamera, ProtectReason::AudioCapture, ProtectReason::AudioPlayback] {
            assert!(info.contains(&format!("'{}'", r.code())), "modes-info.js 에 보호 근거 {} 없음", r.code());
        }
        assert_eq!(ko("dash.modes.skip_meeting"), "지금 회의·녹음 중이라 이번에는 건너뜁니다");
        assert_eq!(ko("dash.modes.warn_browser"), "브라우저를 닫으면 브라우저 안의 연결·확장도 끊깁니다");
        assert_eq!(ko("dash.modes.note_restore"), "복원은 프로그램을 다시 실행하는 것이지 이전 작업 내용을 되살리는 게 아닙니다");
        for k in ["dash.modes.warn_unsaved", "dash.modes.warn_browser", "dash.modes.note_restore", "dash.modes.skip_meeting"] {
            assert!(info.contains(k.trim_start_matches("dash.modes.")), "modes-info.js 가 {k} 를 찾는다");
        }
        // 미리 체크하는 코드와 일괄 체크 단추가 없다
        for a in ASSETS {
            let body = std::str::from_utf8(a.body).unwrap();
            for bad in ["checked: true", ".checked = true", "모두 체크", "전체 체크", "전체 선택", "모두 선택", "select-all", "check-all"] {
                // 예외 하나(R9-T4): Windows 설정의 위험 경고 창은 이미 사용자가 고른 위험 항목을 다시 확인하는 창이고, 03 §2.3·F-24.6 ④ 가 항목별 체크
                // 상자를 "기본 켬"(해제할 수 있음)으로 정한다 — 후보를 미리 골라 두는 것이 아니다. 목록(항목 표)의 체크 상자는 이 규칙 그대로(처음에는 하나도 안 켜짐).
                if a.path == "/winset-warn.js" && bad == "checked: true" {
                    continue;
                }
                assert!(!body.contains(bad), "{} 에 {bad}", a.path);
            }
        }
        let rows = text("/modes-rows.js");
        assert!(rows.contains("checked: r.selected"), "체크 상자는 사용자가 고른 행(selected)만 체크한다");
        assert!(rows.contains("selected: false"), "새 행의 기본값은 체크 안 됨");
        // R2-T3c: 화면은 적용·되돌리기 등을 본체의 모드 작업 줄로 보낸다. 카운트다운 취소는 막대 말풍선 몫이라 부르지 않고
        // (다리도 거부), 적용은 언제나 미리보기 토큰과 함께(다리는 토큰 없는 적용·자동 적용을 거부)
        for a in ASSETS.iter().filter(|a| a.path.starts_with("/modes")) {
            let body = std::str::from_utf8(a.body).unwrap();
            assert!(!body.contains("modes.countdown_cancel"), "{} 가 막대 몫 명령 countdown_cancel 을 부른다", a.path);
            assert!(!body.contains("'auto'") && !body.contains("trigger:"), "{} 가 적용 경로(trigger)를 고른다", a.path);
        }
        let modes = text("/modes.js");
        assert!(modes.contains("PC.bridge.call('modes.apply', { preset_id: p.id, preview_token: data.preview_token }"), "적용은 미리보기 토큰과 함께");
        let runs = text("/modes-runs.js");
        for cmd in ["modes.revert", "modes.keep", "modes.mark_done", "modes.relaunch"] {
            assert!(runs.contains(&format!("'{cmd}'")), "기록·복구 안내 단추 {cmd}");
        }
        let edit = text("/modes-edit.js");
        assert!(edit.contains("'modes.power_plans'") && edit.contains("r.selectable"), "전원 계획 칸은 본체가 고를 수 있다고 할 때만");
    }

    /// 일괄 최적화 탭(R2c-T3b)의 약속 — 화면 파일에서 바로 읽을 수 있는 것: ① 실행·되돌리기 명령을 보내지 않고 읽기·목록 저장
    /// 명령만 쓴다(본체 다리도 `optimize.apply` 를 거부한다 — `bridge/mode_tests.rs`) ② 본체가 주는 03 원문 문구를 JS 에
    /// 다시 적지 않는다 ③ 미리 체크·일괄 체크 없음 ④ 작업 모드 목록에는 optimize 모드가 나오지 않는다.
    #[test]
    fn optimize_tab_only_reads_and_saves_the_list_and_never_copies_core_phrases() {
        use pcdeck_core::modes::optimize::text;
        let html = text("/index.html");
        for id in [
            "tab-optimize", "panel-optimize", "opt-rows", "opt-save", "opt-reload", "opt-empty", "opt-browser-note", "opt-prot-notice", "opt-prot-body",
            "opt-prot-extra", "opt-prot-name", "opt-prot-add", "opt-runs-body",
        ] {
            assert!(html.contains(&format!("id=\"{id}\"")), "{id}");
        }
        let optimize: Vec<&Asset> = ASSETS.iter().filter(|a| a.path.starts_with("/optimize")).collect();
        assert_eq!(optimize.len(), 3, "optimize*.js 3개");
        let allowed = ["optimize.heavy_list", "optimize.heavy_save", "optimize.protected_list", "optimize.runs", "optimize.preview"];
        for a in &optimize {
            let body = std::str::from_utf8(a.body).unwrap();
            for bad in ["optimize.apply", "optimize_apply", "modes.apply", "modes.revert", "preview_token", "confirm_meeting", "trim_working_set"] {
                assert!(!body.contains(bad), "{} 가 실행 경로 {bad} 를 건드린다", a.path);
            }
            // 따옴표로 쓴 optimize.* 이름은 모두 허용 목록 안
            for part in body.split("'optimize.").skip(1) {
                let name = format!("optimize.{}", part.split('\'').next().unwrap());
                assert!(allowed.contains(&name.as_str()), "{} 가 허용 목록 밖 명령 {name} 을 보낸다", a.path);
            }
            assert!(!body.contains("selected: true") && !body.contains("'auto'"), "{} 에 미리 체크·자동 경로", a.path);
        }
        let list = text("/optimize-list.js");
        assert!(list.contains("selected: c.in_list === true"), "체크는 이미 저장된 항목(in_list)만");
        assert!(list.contains("checked: r.selected"), "체크 상자는 사용자가 고른 행(selected)만 체크한다");
        assert!(list.contains("'optimize.heavy_save'"), "저장은 본체의 목록 저장 명령으로");
        // 본체 응답의 *_ko 문구는 JS 에 다시 적지 않는다(화면 파일과 index.html 어디에도 없다)
        let mut files: Vec<String> = optimize.iter().map(|a| std::str::from_utf8(a.body).unwrap().to_owned()).collect();
        files.push(html);
        for phrase in [
            text::TRIM_TITLE, text::CLOSE_TITLE, text::TRIM_NOTICE, text::MEETING_WARNING, text::ROW_WARNING, text::EMPTY_LIST,
            text::PROTECTED_NOTICE, text::SKIP_MEETING, text::BROWSER_NOTE,
        ] {
            assert!(files.iter().all(|f| !f.contains(phrase)), "JS·HTML 에 본체 문구가 복사됨: {phrase}");
        }
        // 음성 대조군: 위 검사가 실제로 나쁜 표현을 잡는다
        let bad = "PC.bridge.call('optimize.apply', { step: 'close' })";
        assert!(bad.contains("optimize.apply"));
        let sent: Vec<String> = bad.split("'optimize.").skip(1).map(|p| format!("optimize.{}", p.split('\'').next().unwrap())).collect();
        assert!(sent.iter().any(|n| !allowed.contains(&n.as_str())), "허용 목록 검사가 optimize.apply 를 못 잡는다");
        // 작업 모드 탭의 목록에서는 optimize 모드가 계속 빠진다
        assert!(text("/modes.js").contains("p.kind !== 'optimize'"));
        assert!(text("/main.js").contains("optimize: () => PC.optimize.refresh()"));
    }

    /// "Claude Code 연결" 카드(R4-T4b)의 약속 — 화면 파일에서 바로 읽을 수 있는 것: ① 정적 HTML 에 카드·요소가 없다(F-04.1 — 폴더가
    /// 있다고 본체가 말한 뒤에만 JS 가 만든다) ② 보내는 명령은 4개뿐이고 모두 사용한다 ③ 쓰기 명령은 미리보기 토큰과 함께만
    /// ④ 대화상자는 닫을 때 DOM 에서 뺀다(오버레이 함정) ⑤ 응답 글자를 마크업으로 바꾸는 길이 없다 ⑥ 승인·거부를 대신하는 말이 없다.
    #[test]
    fn claude_card_is_built_only_on_demand_and_sends_only_the_four_hook_commands() {
        let html = text("/index.html");
        assert!(!html.contains("claude-card") && !html.contains("id=\"claude") && !html.contains("claude-headline"), "정적 HTML 에 Claude 카드 요소 없음");
        let mine: Vec<&Asset> = ASSETS.iter().filter(|a| a.path.starts_with("/claude")).collect();
        assert_eq!(mine.len(), 4, "claude*.js 4개");
        let allowed = ["claude.hook_status", "claude.hook_preview", "claude.hook_install", "claude.hook_remove"];
        let mut sent = Vec::new();
        for a in &mine {
            let body = std::str::from_utf8(a.body).unwrap();
            for part in body.split("'claude.").skip(1) {
                let name = format!("claude.{}", part.split('\'').next().unwrap());
                assert!(allowed.contains(&name.as_str()), "{} 가 허용 목록 밖 명령 {name} 을 보낸다", a.path);
                sent.push(name);
            }
            assert!(!body.contains("PostMessage") && !body.contains("textContent +=") && !body.contains(".html("), "{}", a.path);
        }
        for cmd in allowed {
            assert!(sent.iter().any(|s| s == cmd), "화면이 {cmd} 를 쓰지 않는다");
        }
        let main = text("/claude.js");
        assert!(main.contains("{ token: p.data.token }"), "연결·해제는 미리보기 토큰과 함께");
        assert!(main.contains("claude_home_found !== true") && main.contains("removeCard()"), "폴더 없음 → 카드를 지운다(만들지 않는다)");
        assert!(!main.contains("hidden = true") && !main.contains(".hidden ="), "카드를 숨기지 않는다 — 없거나 있거나");
        let dlg_file = text("/claude-dialog.js");
        let dlg = dlg_file.splitn(2, "*/").nth(1).expect("머리 설명 글 뒤의 코드"); // 머리 설명 글은 함정 이름을 말하므로 뺀다
        assert!(dlg.contains("removeChild(dlg)") && !dlg.contains("style.display") && !dlg.contains("inert") && !dlg.contains("pointer-events"));
        // F-04.9 안내 문구는 문구 표(`dash.hooks.no_approval` — 두 언어)에 있고 화면 파일은 그 키를 쓴다(R13 T-B3)
        let t = text("/claude-text.js");
        assert!(t.contains("no_approval") && ko("dash.hooks.no_approval").contains("승인·거부는 언제나 Claude Code 에서 직접 하세요"), "F-04.9 안내 문구");
        assert!(en("dash.hooks.no_approval").contains("Always approve or deny directly in Claude Code"), "F-04.9 안내 문구(영어)");
        // 음성 대조군: 검사가 실제로 나쁜 명령을 잡는다
        let bad = "PC.bridge.call('claude.hook_write_raw', {})";
        assert!(bad.split("'claude.").skip(1).any(|p| !allowed.contains(&format!("claude.{}", p.split('\'').next().unwrap()).as_str())));
        assert!(text("/main.js").contains("PC.claude.refresh()") && text("/main.js").contains("PC.claude.closeDialogs()"));
    }

    /// R5-T7a "내 기기" 탭: ① 화면이 보내는 명령은 IF-09 표 안의 것만, `peers.events`(T7b 알림 대기열)·`peers.set_fast_poll`(본체 몫)은
    /// 보내지 않는다 ② §21 — 상대 글자를 마크업으로 바꾸는 API 0 ③ 대화상자는 닫을 때 DOM 에서 뺀다(오버레이 함정) ④ 탭 이름이 정책과 같다.
    #[test]
    fn devices_tab_sends_only_contract_commands_and_never_turns_text_into_markup() {
        let mine: Vec<&Asset> = ASSETS.iter().filter(|a| a.path.starts_with("/peers")).collect();
        assert_eq!(mine.len(), 6, "peers*.js 6개");
        let contract = pcdeck_core::ipc::peers::PeersCommand::NAMES;
        let mut sent = Vec::new();
        for a in &mine {
            let body = std::str::from_utf8(a.body).unwrap();
            for prefix in ["'peers.", "'pairing."] {
                for part in body.split(prefix).skip(1) {
                    let name = format!("{}{}", &prefix[1..], part.split('\'').next().unwrap());
                    assert!(contract.contains(&name.as_str()), "{} 가 계약 밖 명령 {name} 을 보낸다", a.path);
                    assert!(name != "peers.events" && name != "peers.set_fast_poll", "{} 가 {name} 을 보낸다", a.path);
                    sent.push(name);
                }
            }
            for bad in ["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "setAttribute('href'", "setAttribute('src'",
                "setAttribute('style'", "setAttribute('on", ".html(", "DOMParser", "createContextualFragment"]
            {
                assert!(!body.contains(bad), "{} 에 {bad}", a.path);
            }
        }
        for cmd in contract.iter().filter(|c| !matches!(**c, "peers.events" | "peers.set_fast_poll")) {
            assert!(sent.iter().any(|s| s == cmd), "화면이 {cmd} 를 쓰지 않는다");
        }
        let dlg_file = text("/peers-dialog.js");
        let dlg = dlg_file.splitn(2, "*/").nth(1).expect("머리 설명 글 뒤의 코드");
        assert!(dlg.contains("removeChild(dlg)") && !dlg.contains("style.display") && !dlg.contains("inert") && !dlg.contains("pointer-events"));
        let html = text("/index.html");
        assert!(html.contains("id=\"tab-devices\"") && html.contains("id=\"panel-devices\""));
        assert!(text("/main.js").contains("'devices'") && text("/main.js").contains("PC.peers.closeDialogs()"));
        assert!(super::policy::TABS.iter().all(|t| text("/main.js").contains(&format!("'{t}'"))), "main.js TABS = policy::TABS");
    }

    /// R7 S4 설정 탭 "일정" 칸: 가려진 입력 칸·자동 완성 끔, 주소를 남기는 통로(저장소·콘솔·DOM 속성) 없음, 문구는 03 `[R7 S4 화면]` 원문.
    #[test]
    fn calendar_card_hides_the_address_and_follows_03() {
        let html = text("/index.html");
        let card = html.split("id=\"card-calendar\"").nth(1).unwrap().split("</article>").next().unwrap();
        let input = card.split("id=\"cal-address\"").nth(1).unwrap().split('>').next().unwrap();
        for a in ["autocomplete=\"off\"", "spellcheck=\"false\""] {
            assert!(input.contains(a), "주소 칸 속성 {a}: {input}");
        }
        assert!(card.contains("<input type=\"password\" id=\"cal-address\""), "주소 칸은 가려진다");
        for id in ["in-calendar_google_enabled", "st-calendar_google_enabled", "cal-save", "cal-clear", "cal-refresh", "cal-status", "cal-result", "cal-saved"] {
            assert!(card.contains(&format!("id=\"{id}\"")), "{id}");
        }
        assert!(card.contains("role=\"status\""));
        let js = text("/calendar.js");
        for bad in ["localStorage", "sessionStorage", "console.", "setAttribute", "dataset", ".value = v", "innerText ="] {
            assert!(!js.contains(bad), "calendar.js 가 주소를 남길 수 있는 통로 {bad} 를 쓴다");
        }
        assert!(js.contains("el.value = '';") && js.contains("{ address: takeInput() }"), "저장 즉시 칸 비움 — 주소는 요청 인자로만");
        assert!(js.contains("REFRESH_LOCK_MS = 10000"), "[지금 새로 고침] 10초 잠금");
        // 공개 소스 트리(내부 설계 문서 폴더 없음)에서는 None — 03 원문 대조만 건너뛰고 화면 쪽 단언은 그대로 돈다
        let doc = crate::design_docs::read("docs/plan/03-features.md");
        let s4 = doc.as_deref().map(|d| d.split("**R7 S4 화면 연결(2026-11-19, 앱)**").nth(1).unwrap().lines().next().unwrap());
        for w in [
            "구글 캘린더에서 오늘 일정 읽기",
            "켜면 이 PC 가 15분마다 구글 캘린더에 연결합니다.",
            "프록시가 필요한 망에서는 읽지 못합니다.",
            "구글 캘린더 비공개 주소(iCal)",
            "저장된 주소: 저장됨",
            "저장된 주소: 없음",
            "주소를 지웠습니다",
            "일정 상태를 읽지 못했습니다",
            pcdeck_core::i18n::ko(crate::dashboard::bridge::CALENDAR_UNAVAILABLE_KEY),
            crate::ui_text::text_in("native.agenda.all_day", pcdeck_core::i18n::Lang::Ko),
            crate::ui_text::text_in("native.agenda.source_google", pcdeck_core::i18n::Lang::Ko),
            crate::ui_text::text_in("native.agenda.source_pcdeck", pcdeck_core::i18n::Lang::Ko),
        ] {
            if let Some(s4) = s4 {
                assert!(s4.contains(w), "03 [R7 S4 화면] 줄에 없음: {w}");
            }
            assert!(on_screen(w) || html.contains(w) || js.contains(w) || w.len() < 12 || w == pcdeck_core::i18n::ko(crate::dashboard::bridge::CALENDAR_UNAVAILABLE_KEY), "화면(문구 표)에 없음: {w}");
        }
        assert!(card.contains("data-t=\"dash.calendar.hint_address\""));
        assert!(ko("dash.calendar.hint_address").contains("'iCal 형식의 비공개 주소' 를 복사해 붙여 넣으세요. 이 주소를 아는 사람은 일정을 읽을 수 있으니 다른 사람에게 보여 주지 마세요."));
    }

    /// R7 S7 홈 "나의 기록" 카드: ① 문구는 03 `[R7 S7]` 줄 원문(코어 오류 문구 포함) ② 화면이 보내는 명령은 `history.*` 계약 둘뿐이고
    /// 저장 경로를 보내지 않는다(위치는 사용자가 대화상자에서만 고른다) ③ SVG 는 DOM API 로(이름공간은 정적 <svg> 에서 — 주소 글자 없음)
    /// ④ 단추는 `aria-pressed`(체크 상자 아님), 점마다 <title>, 움직임 줄이기 설정 존중.
    #[test]
    fn history_card_follows_03_and_sends_only_the_two_history_commands() {
        use pcdeck_core::ipc::history::{HistoryCommand, text as core_text};
        let html = text("/index.html");
        let card = html.split("id=\"card-history\"").nth(1).unwrap().split("</article>").next().unwrap();
        for id in [
            "h-history", "hist-range-24h", "hist-range-7d", "hist-range-30d", "hist-metric-commit", "hist-metric-disk_free", "hist-metric-cpu",
            "hist-svg", "hist-empty", "hist-nometric", "hist-summary", "hist-presentation", "hist-runs", "hist-export", "hist-export-status", "hist-status",
        ] {
            assert!(card.contains(&format!("id=\"{id}\"")), "{id}");
        }
        assert_eq!(card.matches("aria-pressed=").count(), 6, "기간·항목 단추 6개는 눌림 상태 단추");
        assert!(card.contains("<svg id=\"hist-svg\"") && card.contains("role=\"img\""));
        let js = text("/history.js");
        // 공개 소스 트리(내부 설계 문서 폴더 없음)에서는 None — 03 원문 대조만 건너뛰고 화면 쪽 단언은 그대로 돈다
        let doc = crate::design_docs::read("docs/plan/03-features.md");
        let s7 = doc.as_deref().map(|d| d.split("**R7 S7 구현(2026-11-19, 코어+앱)**").nth(1).unwrap().lines().next().unwrap());
        for w in [
            "나의 기록", "24시간", "7일", "30일", "메모리", "디스크", "CPU", "커밋 차지 비율(%)", "디스크 여유(GB)", "CPU 사용률(%)", "최저", "평균", "최고",
            "표본", "기록 없음 구간", "끊김 표시", "아직 기록이 없습니다 — 측정이 쌓이면(표본 간격 기본 60초) 그래프가 보입니다.",
            "이 기간에 이 항목을 측정한 값이 없습니다.", "작업 모드 실행 구간", "이 기간에 작업 모드 실행이 없습니다", "진행 중",
            "발표 모드 — 모드 이름을 가렸습니다.", "불러오는 중…", "기록을 읽지 못했습니다", "CSV 내보내기", "저장 위치를 고르는 중…", "저장했습니다: ",
            "저장을 취소했습니다", "상한을 넘어 오래된 행 일부를 뺐습니다",
            "지난 24시간·7일·30일 동안의 메모리·디스크·CPU 추이입니다. 선이 끊긴 곳은 기록이 없는 구간입니다(그 사이 값을 지어내지 않습니다). 기록은 이 PC 에만 있고 30일까지 보관합니다.",
            "선택한 기간의 측정 기록과 이벤트 기록을 CSV 파일(UTF-8)로 저장합니다. 파일 경로·프로그램 이름·메모·모드 이름은 넣지 않습니다. 어디에도 자동으로 보내지 않습니다.",
        ] {
            if let Some(s7) = s7 {
                assert!(s7.contains(w.trim_end()), "03 [R7 S7] 줄에 없음: {w}");
            }
            assert!(on_screen(w) || card.contains(w) || js.contains(w), "화면(문구 표)에 없음: {w}");
        }
        // 코어가 보내는 오류 문구·대화상자 문구도 03 원문
        for w in [
            core_text::UNAVAILABLE, core_text::DIALOG_BUSY, core_text::INSIDE_DATA_FOLDER, core_text::WRITE_FAILED, core_text::READ_FAILED,
            "기록 CSV 저장", "CSV 파일 (*.csv)", pcdeck_core::history::MASKED_MODE_NAME,
        ] {
            if let Some(s7) = s7 {
                assert!(s7.contains(w), "03 [R7 S7] 줄에 없음: {w}");
            }
        }
        // 명령은 계약 둘뿐, 둘 다 쓰고, 내보내기 인자는 기간 하나
        let mut sent = Vec::new();
        for part in js.split("'history.").skip(1) {
            let name = format!("history.{}", part.split('\'').next().unwrap());
            assert!(HistoryCommand::NAMES.contains(&name.as_str()), "계약 밖 명령 {name}");
            sent.push(name);
        }
        for cmd in HistoryCommand::NAMES {
            assert!(sent.iter().any(|s| s == cmd), "화면이 {cmd} 를 쓰지 않는다");
        }
        assert!(js.contains("PC.bridge.call('history.export_csv', { range: state.range }, EXPORT_TIMEOUT_MS)"), "저장 경로를 보내지 않는다");
        // SVG 는 정적 요소의 이름공간으로 만든다 — 마크업 문자열·주소 글자 없음
        assert!(js.contains("document.createElementNS(root.namespaceURI, tag)"));
        for bad in ["innerHTML", "outerHTML", "insertAdjacentHTML", "DOMParser", "createContextualFragment", "xmlns", ".checked"] {
            assert!(!js.contains(bad), "history.js 에 {bad}");
        }
        assert!(js.contains("svgEl('title'"), "점·구간·끊김 표시에 <title>");
        let css = text("/style.css");
        let mine = css.split("R7 S7 홈 \"나의 기록\" 카드").nth(1).unwrap();
        assert!(mine.contains("@media (prefers-reduced-motion: no-preference)") && mine.contains("hist-anim"), "움직임은 줄이기 설정을 따른다");
        assert!(!mine.contains("transition: all"), "모든 속성 전환 없음");
    }

    /// R6 S2 요약 내보내기(F-17): ① 문구는 03 `[R6 S2]` 줄·F-17.3·F-17.5 원문 ② 화면이 보내는 명령은 `summary.*` 계약 둘뿐이고
    /// 내보내기는 토큰만 보낸다(내용·경로를 보내지 않는다) ③ 별칭 칸 바로 아래에 "실명을 넣지 마세요" ④ 대화상자는 닫을 때 DOM 에서 뺀다
    /// (오버레이 함정) ⑤ 홈을 떠나면 닫는다 ⑥ 응답 글자는 textContent 로만.
    #[test]
    fn summary_dialog_follows_03_and_sends_only_the_two_summary_commands() {
        use pcdeck_core::ipc::summary::SummaryCommand;
        let html = text("/index.html");
        let card = html.split("id=\"card-history\"").nth(1).unwrap().split("</article>").next().unwrap();
        for id in ["sum-open", "sum-status"] {
            assert!(card.contains(&format!("id=\"{id}\"")), "{id}");
        }
        assert!(card.contains("id=\"sum-open\" data-t=\"dash.summary.title\"") && ko("dash.summary.title") == "요약 내보내기");
        assert!(html.contains("<script src=\"summary.js\"></script>"));
        assert!(!html.contains("sum-dialog") && !html.contains("<dialog"), "대화상자는 정적 HTML 에 없다 — 열 때만 만든다");
        let js = text("/summary.js");
        // 공개 소스 트리(내부 설계 문서 폴더 없음)에서는 None — 03 원문 대조만 건너뛰고 화면 쪽 단언은 그대로 돈다
        let doc = crate::design_docs::read("docs/plan/03-features.md");
        let s2 = doc.as_deref().map(|d| d.split("**R6 S2 구현(2026-11-20, 코어+앱)**").nth(1).unwrap().lines().next().unwrap());
        for w in [
            "요약 내보내기", "별칭", "실명을 넣지 마세요", "저장될 내용 전체", "내용을 만드는 중…", "저장", "닫기", "저장 위치를 고르는 중…", "저장했습니다: ",
            "저장을 취소했습니다", "미리보기가 만료되어 다시 만들었습니다. 내용을 확인한 뒤 저장하세요", "요약을 만들지 못했습니다",
            "개수와 합계만 담은 요약 파일(JSON)을 저장합니다. 저장하기 전에 내용 전체를 먼저 보여 줍니다. 어디에도 자동으로 보내지 않습니다.",
        ] {
            if let Some(s2) = s2 {
                assert!(s2.contains(w.trim_end()), "03 [R6 S2] 줄에 없음: {w}");
            }
            assert!(on_screen(w) || card.contains(w) || js.contains(w), "화면(문구 표)에 없음: {w}");
        }
        // F-17.3 의 미리보기 안내문(03 이 원본)과 화면의 글자가 같다
        let notice = "이 파일에는 개수와 합계만 들어 있습니다. 경로·프로그램 이름·메모는 들어 있지 않습니다. 어디에도 자동으로 보내지 않습니다.";
        if let Some(doc) = &doc {
            assert!(doc.contains(&format!("\"{notice}\"")), "03 F-17.3 의 안내문");
        }
        assert_eq!(ko("dash.summary.notice"), notice, "화면(문구 표)의 미리보기 안내문");
        // 코어가 03 줄과 같은 오류·대화상자 문구를 쓴다(코어 쪽 대조는 tests/summary_export.rs — 여기서는 같은 글자가 화면 계약에 없음을 확인)
        for w in [pcdeck_core::ipc::summary::text::ALIAS_RULE, pcdeck_core::ipc::summary::text::TOKEN_GONE] {
            if let Some(s2) = s2 {
                assert!(s2.contains(w), "03 [R6 S2] 줄에 없음: {w}");
            }
            assert!(!js.contains(w), "본체가 주는 오류 문구를 JS 에 다시 적지 않는다: {w}");
        }
        // 명령은 계약 둘뿐, 둘 다 쓰고, 내보내기에는 토큰만(내용·경로 없음), 미리보기에는 별칭만
        let mut sent = Vec::new();
        for part in js.split("'summary.").skip(1) {
            let name = format!("summary.{}", part.split('\'').next().unwrap());
            assert!(SummaryCommand::NAMES.contains(&name.as_str()), "계약 밖 명령 {name}");
            sent.push(name);
        }
        for cmd in SummaryCommand::NAMES {
            assert!(sent.iter().any(|s| s == cmd), "화면이 {cmd} 를 쓰지 않는다");
        }
        assert!(js.contains("PC.bridge.call('summary.export', { token: token }, SAVE_TIMEOUT_MS)"), "내보내기는 토큰만 보낸다");
        assert!(js.contains("PC.bridge.call('summary.preview', { alias: state.el.alias.value }, PREVIEW_TIMEOUT_MS)"), "미리보기는 별칭만 보낸다");
        for bad in ["path:", "innerHTML", "outerHTML", "insertAdjacentHTML", "DOMParser", "localStorage", "sessionStorage"] {
            assert!(!js.contains(bad), "summary.js 에 {bad}");
        }
        // 별칭 칸 바로 아래에 "실명을 넣지 마세요"(F-17.5): 소스에서 칸(label) → 안내(hint) 순서이고 둘 사이에 다른 요소가 없다
        let label_at = js.find("h('label', { class: 'sum-field'").unwrap();
        let hint_at = js.find("h('p', { class: 'hint sum-alias-hint'").unwrap();
        assert!(label_at < hint_at && !js[label_at..hint_at].contains("h('pre'"), "별칭 칸 → 실명 안내 순서");
        if let Some(doc) = &doc {
            assert!(doc.contains("별칭 입력창 아래에 \"실명을 넣지 마세요\" 안내를 둔다"));
        }
        // 대화상자: 닫을 때 DOM 에서 뺀다(머리 설명 글은 함정 이름을 말하므로 뺀다), 덮개 흉내 없음
        let code = js.splitn(2, "*/").nth(1).expect("머리 설명 글 뒤의 코드");
        assert!(code.contains("removeChild(dlg)") && code.contains("showModal()"));
        for bad in ["style.display", "inert", "pointer-events", "hidden = true", ".hidden ="] {
            assert!(!code.contains(bad), "summary.js 에 {bad}");
        }
        // 홈 탭을 떠나면 닫는다
        assert!(text("/main.js").contains("if (tab !== 'home') PC.summary.close();"));
        // 별칭 글자 수 상한은 코어와 같다
        assert!(js.contains(&format!("maxlength: '{}'", pcdeck_core::summary::alias::MAX_CHARS)));
    }

    /// R9-T4 "Windows 설정" 탭: ① 탭·패널·설정 탭 두 칸의 자리가 있고 설정 탭 첫 요소는 그대로 텔레메트리 ② 화면이 보내는 명령은 `winset.*`·`i18n.table`
    /// 계약뿐(아홉 개 모두 쓴다)이고 `config.*` 는 화면 언어(`ui_language`) 하나 ③ 대화상자는 닫을 때 DOM 에서 뺀다(오버레이 함정) ④ 마크업 문자열 통로 없음.
    /// 화면 동작·문구 키(코드에 한국어 글자 없음)는 `tests/r9/winset_unit.js`(node)가 본다.
    #[test]
    fn winset_tab_sends_only_contract_commands() {
        use pcdeck_core::ipc::winset::WinsetCommand;
        let html = text("/index.html");
        for id in ["tab-winset", "panel-winset", "ws-root", "card-language", "card-winset-history"] {
            assert!(html.contains(&format!("id=\"{id}\"")), "{id}");
        }
        let settings = html.split("id=\"panel-settings\"").nth(1).unwrap();
        assert!(settings.split("<p").nth(1).unwrap().contains("dash.settings.telemetry"), "설정 탭 첫 요소는 텔레메트리 줄");
        let files: Vec<&Asset> = ASSETS.iter().filter(|a| a.path.starts_with("/winset")).collect();
        assert_eq!(files.len(), 10, "winset*.js 열 개(옛 보충 표 winset-strings.js 는 R13 T-B3 에서 격리, R13 T-C winset-drift.js): {:?}", files.iter().map(|a| a.path).collect::<Vec<_>>());
        let mut sent = Vec::new();
        let mut config = Vec::new();
        for a in &files {
            let body = std::str::from_utf8(a.body).unwrap();
            for part in body.split("call('").skip(1) {
                let name = part.split('\'').next().unwrap().to_owned();
                if name.starts_with("config.") { config.push(name) } else { sent.push(name) }
            }
            for bad in ["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "setAttribute('href'", "setAttribute('src'", "setAttribute('style'"] {
                assert!(!body.contains(bad), "{} 에 {bad}", a.path);
            }
        }
        sent.sort();
        sent.dedup();
        for name in &sent {
            assert!(WinsetCommand::NAMES.contains(&name.as_str()), "계약 밖 명령 {name}");
        }
        for cmd in WinsetCommand::NAMES {
            assert!(sent.iter().any(|s| s == cmd), "화면이 {cmd} 를 쓰지 않는다");
        }
        config.sort();
        config.dedup();
        assert_eq!(config, ["config.get", "config.set"], "config 는 화면 언어 하나(ui_language)에만");
        let lang = std::str::from_utf8(ASSETS.iter().find(|a| a.path == "/winset-lang.js").unwrap().body).unwrap();
        assert!(lang.contains("keys: ['ui_language']") && lang.contains("key: 'ui_language'"), "config 는 ui_language 만");
        // 대화상자는 닫을 때 DOM 에서 뺀다(표준 dialog + showModal, 화면을 덮는 껍데기 없음)
        let ui = std::str::from_utf8(ASSETS.iter().find(|a| a.path == "/winset-ui.js").unwrap().body).unwrap();
        assert!(ui.contains("dlg.parentNode.removeChild(dlg)") && ui.contains("showModal"), "닫으면 DOM 에서 뺀다");
        let css = text("/style.css");
        let mine = css.split("R9-T4 \"Windows 설정\" 탭").nth(1).unwrap();
        assert!(!mine.contains("position: fixed") && !mine.contains("inset: 0"), "화면을 덮는 껍데기 없음");
    }

    #[test]
    fn headers_carry_csp_and_nosniff() {
        let h = headers_for(HTML);
        assert!(h.contains("Content-Security-Policy: default-src 'none'"));
        assert!(h.contains("connect-src 'none'") && h.contains("script-src 'self'") && h.contains("frame-src 'none'"));
        assert!(h.contains("X-Content-Type-Options: nosniff"));
        assert!(!h.contains("unsafe-inline") && !h.contains("unsafe-eval") && !h.contains('*'));
    }
}
