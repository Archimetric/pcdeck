//! 문구 표 본체 (IF-13) — 키(`[a-z0-9_.]`, ≤80) → `{ko, en}` 코드 상수. 묶음별 파일이 [`GROUPS`] 에 등록된다.
//!
//! 새 문구는 해당 묶음 파일에 `t("키", "한국어", "English")` 한 줄로 더하고, `tools/check_text_keys.py`(키 집합·빈 문자열·자리 표시자·
//! 키 형식)와 시험이 통과해야 한다. 같은 키가 두 번 나오면 실패한다. 항목별 문구는 R9-T5, 기존 화면 문구 이전은 R13 이다.
//!
//! ## 묶음 파일 이름 규칙 (SPEC-R13 D-1 — 문구 표는 이 폴더 하나)
//!
//! | 파일 이름 | 무엇 | 누가 채우나 |
//! |---|---|---|
//! | 접두어 없음(`errors`·`language`·`winset`·`winset_items`·`tools`·`tools_ui`) | 여러 화면과 코어가 함께 쓰는 공통 문구(R9·R12 부터 있던 묶음) | 그대로 |
//! | `dash_<화면>.rs` | 대시보드만 쓰는 화면 문구 — 화면(탭) 하나에 파일 하나 | T-A1a(`dash_winset`·`dash_memory`) · T-B2(`dash_shell`·`dash_home`·`dash_modes`·`dash_optimize`·`dash_settings`·`dash_diag`·`dash_storage`(index 고정 글자만)) · T-B3(`dash_storage_view`·`dash_quarantine`·`dash_cloud`·`dash_peers`·`dash_hooks`) |
//! | `native_<화면>.rs` | 네이티브 창(막대·덱·작업 모드 카드·세션 카드·위젯·트레이)의 문구 — `native_common`(여러 창이 함께 쓰는 문구)·`native_bar`·`native_panel`·`native_modes`·`native_optimize`·`native_widgets`·`native_session`·`native_tray` | T-B1(끝) |
//! | `notify.rs` | 알림 말풍선·알림 규칙 문구(D-3 키 저장 포함) | T-B1(말풍선 문구 — 끝)·T-B4(DB 키 저장) |
//! | `resp_<모듈>.rs` | 코어 응답·오류의 구체 문구(D-2 `message`) — 코어 모듈 하나에 파일 하나 | T-A1a(`resp_calendar`) · T-B4a(`resp_request`·`resp_storage`·`resp_modes`·`resp_optimize`·`resp_protect`·`resp_peers`·`resp_tools`·`resp_update`·`resp_history`·`resp_settings`·`resp_winset`·`resp_widgets`·`resp_media`·`resp_hooks`·`resp_json`) · T-B4b(`resp_dashboard` — 앱 쪽 응답·거부·대화상자, 키 접두어 `host.`) |
//!
//! 키는 파일 이름이 아니라 화면·기능 이름으로 짓는다(옮긴 키는 예전 키 그대로 — 화면 코드가 바뀌지 않게). 새 파일은 아래 두 곳에
//! 등록한다: `pub mod <이름>;` 과 [`GROUPS`] 의 `<이름>::ENTRIES`. 폴더의 파일이 둘 다에 들어 있는지는 `tests/i18n_groups.rs` 가 확인한다
//! (등록을 빠뜨리면 검사 도구는 그 파일을 읽는데 앱은 모르는 어긋남이 생긴다). 파일 이름과 키에 `claude` 를 새로 넣지 않는다(R4 F-04.1).

pub mod dash_cloud;
pub mod dash_diag;
pub mod dash_hooks;
pub mod dash_home;
pub mod dash_memory;
pub mod dash_modes;
pub mod dash_optimize;
pub mod dash_peers;
pub mod dash_quarantine;
pub mod dash_settings;
pub mod dash_shell;
pub mod dash_storage;
pub mod dash_storage_view;
pub mod dash_winset;
pub mod errors;
pub mod language;
pub mod native_bar;
pub mod native_common;
pub mod native_modes;
pub mod native_optimize;
pub mod native_panel;
pub mod native_session;
pub mod native_tray;
pub mod native_widgets;
pub mod notify;
pub mod resp_calendar;
pub mod resp_dashboard;
pub mod resp_hooks;
pub mod resp_json;
pub mod resp_winset;
pub mod resp_widgets;
pub mod resp_update;
pub mod resp_tools;
pub mod resp_storage;
pub mod resp_settings;
pub mod resp_request;
pub mod resp_protect;
pub mod resp_peers;
pub mod resp_optimize;
pub mod resp_modes;
pub mod resp_media;
pub mod resp_history;
pub mod tools;
pub mod tools_ui;
pub mod winset;
pub mod winset_items;

use super::lang::Lang;
use super::text::{Text, render};
use std::collections::HashMap;
use std::sync::OnceLock;

/// 표의 판 번호 — 문구를 더하거나 고치면 올린다. 화면이 자기 쪽 판과 비교한다(03 §5.10 `i18n.table`).
/// 2 = R9-T5(항목별 문구·방향 이름·경고 창 제목 03 §2.3). 3 = R12-T1(도구 탭 시작 프로그램 문구 `tools.startup.*`).
/// 4 = R12-T1b(오류 `error.tools_timeout`·되돌리기 결과 `tools.startup.original_state.*`).
/// 5 = R12-T3(오류 `error.app_running`·`error.app_remove_failed`, 기본 앱 문구 `tools.apps.*`).
/// 6 = R12-T2(예약 작업 문구 `tools.tasks.*` — 새 오류 코드 없음).
/// 7 = R12-T6(도구 탭·저장공간 새 규칙의 화면 문구 `tools.ui.*` — `tools_ui.rs`).
/// 8 = R13-T-A1a(묶음 파일 이름 규칙 · 대시보드 보충 표 114키를 `dash_winset`·`dash_memory` 로 · 응답 문구 `resp_calendar`).
/// 9 = R13-T-B1(네이티브 화면 문구 — `native_*`·`notify` 묶음 9개).
/// 10 = R13-T-B2(대시보드 1부 — 틀·홈·작업 모드·일괄 최적화·설정·진단·저장공간 고정 글자 — `dash_*` 묶음 7개).
/// 11 = R13-T-B3(대시보드 2부 — 저장공간·격리 보관함·클라우드·내 기기·Claude 연결 카드의 그려지는 글자 — `dash_storage_view`·`dash_quarantine`·`dash_cloud`·`dash_peers`·`dash_hooks`).
/// 12 = R13-T-B4a(코어 응답·오류 문구 — `resp_*` 묶음 14개 더함, 막대·패널 묶음 일부 줄에 이름을 붙여 코어가 같은 줄을 가리킴).
/// 13 = R13-T-B4b(앱 대시보드 호스트의 응답·거부·대화상자 문구 — `resp_dashboard`, 알림 행은 키로 저장).
/// 14 = R13-T-P(설정 탭 "Windows 설정 점검" 칸·"문서" 칸 `dash.settings.drift_*`·`docs_*` 12키 + 문서 명령 오류 `request.doc_values`).
/// 15 = R13-T-F(결함 묶음 — 되돌려짐 용어 "원래대로 돌아간"/"changed back"·옛 용어 정리·크기 칸 `{size}`·새 키 `dash.peers.lan_default` 1개·뺀 키 `memory.claude.no_children` 1개).
/// 16 = R-044(문서 칸 [라이선스 (GPL-3.0)] 단추 `dash.settings.docs_license` · 라이선스 머리 안내 `host.docs_license_source` · `request.doc_values` 에 license).
pub const TABLE_VERSION: i64 = 16;

/// 모든 묶음(검사 도구가 읽는 파일과 같은 목록 — 폴더의 `mod.rs` 밖 파일 전부).
pub static GROUPS: &[&[Text]] = &[
    errors::ENTRIES,
    language::ENTRIES,
    winset::ENTRIES,
    winset_items::ENTRIES,
    tools::ENTRIES,
    tools_ui::ENTRIES,
    dash_winset::ENTRIES,
    dash_memory::ENTRIES,
    dash_shell::ENTRIES,
    dash_home::ENTRIES,
    dash_modes::ENTRIES,
    dash_optimize::ENTRIES,
    dash_settings::ENTRIES,
    dash_diag::ENTRIES,
    dash_storage::ENTRIES,
    dash_storage_view::ENTRIES,
    dash_quarantine::ENTRIES,
    dash_cloud::ENTRIES,
    dash_peers::ENTRIES,
    dash_hooks::ENTRIES,
    resp_calendar::ENTRIES,
    resp_dashboard::ENTRIES,
    resp_hooks::ENTRIES,
    resp_json::ENTRIES,
    resp_winset::ENTRIES,
    resp_widgets::ENTRIES,
    resp_update::ENTRIES,
    resp_tools::ENTRIES,
    resp_storage::ENTRIES,
    resp_settings::ENTRIES,
    resp_request::ENTRIES,
    resp_protect::ENTRIES,
    resp_peers::ENTRIES,
    resp_optimize::ENTRIES,
    resp_modes::ENTRIES,
    resp_media::ENTRIES,
    resp_history::ENTRIES,
    native_bar::ENTRIES,
    native_common::ENTRIES,
    native_modes::ENTRIES,
    native_optimize::ENTRIES,
    native_panel::ENTRIES,
    native_session::ENTRIES,
    native_tray::ENTRIES,
    native_widgets::ENTRIES,
    notify::ENTRIES,
];

/// 모든 줄.
pub fn entries() -> impl Iterator<Item = &'static Text> {
    GROUPS.iter().flat_map(|g| g.iter())
}

/// 키 → 줄 찾아보기(처음 찾을 때 한 번 만든다). 네이티브 화면은 그릴 때마다 문구를 찾으므로(D-4) 줄 수에 비례하는 순차 찾기를 피한다.
/// 같은 키가 두 번 있으면 먼저 나온 줄 — 순차 찾기와 같다(그런 표는 시험이 실패시킨다).
static INDEX: OnceLock<HashMap<&'static str, &'static Text>> = OnceLock::new();

/// 키로 찾는다.
pub fn lookup(key: &str) -> Option<&'static Text> {
    INDEX
        .get_or_init(|| {
            let mut map = HashMap::new();
            for e in entries() {
                map.entry(e.key).or_insert(e);
            }
            map
        })
        .get(key)
        .copied()
}

/// 그 언어의 문구. 키가 표에 없으면 `None`.
pub fn text(key: &str, lang: Lang) -> Option<&'static str> {
    lookup(key).map(|e| e.get(lang))
}

/// 그 언어의 문구, 표에 없으면 키 그대로(화면이 빈 칸 대신 키를 보이게 — 개발 중 누락이 눈에 띈다).
pub fn text_or_key(key: &str, lang: Lang) -> String {
    text(key, lang).map_or_else(|| key.to_owned(), str::to_owned)
}

/// 자리 표시자를 채운 문구(표에 없으면 키 그대로).
pub fn format(key: &str, lang: Lang, params: &[(&str, &str)]) -> String {
    text(key, lang).map_or_else(|| key.to_owned(), |t| render(t, params))
}
