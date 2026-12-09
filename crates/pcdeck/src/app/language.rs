//! 화면 언어가 바뀌면 네이티브 창을 다시 그린다 (SPEC-R13 D-4, F-36.1 "다시 시작 없이").
//!
//! 길: 대시보드 `config.set ui_language` → `dashboard/host.rs` `refresh_ui_language` → `winset_job::refresh_language`(코어
//! `i18n::setting::refresh_current` 가 지금 언어를 바꿈) → 실제 언어가 바뀌었으면 [`notify_language_changed`] 가 주 창에 `WM_APP_LANGUAGE`
//! 를 게시 → 주 창이 [`on_language_changed`]: 표시값을 다시 계산하고(`view::refresh` — 막대·덱 창 텍스트), 트레이 툴팁을 고치고,
//! 앱이 가진 네이티브 창 전부(`App::own_hwnds` — 막대·덱·알림 말풍선·작업 모드 카드 둘·세션 카드, 주 창 빼고)에 다시 그리기를 보낸다.
//! 그리기는 문구를 그때마다 `ui_text::text` 로 찾으므로(붙잡아 두지 않음) 새 언어로 그려진다. 대시보드는 응답을 받은 뒤 스스로 `i18n.table`
//! 을 다시 읽는다(이 길과 무관). 트레이 메뉴는 열 때마다 만든다.
//!
//! 게시(비동기)로 넘기는 이유: 호출하는 쪽(대시보드 다리)이 앱 상태를 막 놓은 자리라 동기 그리기·창 메시지를 섞지 않는다(`app.rs`
//! 머리말 규칙 1). 다시 그리기는 화면 테마와 같은 길(`redraw.rs` — `RedrawWindow(RDW_INVALIDATE | RDW_ALLCHILDREN)`, 문서 대조는 그 파일).

use super::main_window::WM_APP_LANGUAGE;
use super::redraw::redraw_own_windows;
use super::{log, post_main};
use pcdeck_core::i18n::Lang;

/// 언어를 다시 정한 앞뒤 값으로, 네이티브 창을 다시 그려야 하는가(같으면 — 예: `ko` → `auto`(한국어) — 아무것도 하지 않는다).
pub fn changed(before: Lang, after: Lang) -> bool {
    before != after
}

/// 주 창에 "언어 바뀜" 을 게시한다(상태를 빌리지 않는다 — 어느 자리에서 불러도 된다).
pub fn notify_language_changed() {
    post_main(WM_APP_LANGUAGE, 0);
}

/// 주 창의 `WM_APP_LANGUAGE` 처리(상태 빌림 중이면 주 창이 다시 게시한다 — `main_window.rs`).
pub(super) fn on_language_changed() {
    // 막대·덱의 창 텍스트(접근성 이름)와 표시값을 지금 언어로 다시 만든다(세션 칩 글자는 값이 아니라 글자라 먼저 다시 만든다)
    crate::claude_ui::on_language_changed();
    super::view::refresh();
    super::view::refresh_tray();
    // 열려 있는 대시보드 창의 제목(창 텍스트 — 그리기가 아니라 다시 그리기로는 바뀌지 않는다)
    crate::dashboard::on_language_changed();
    let Some(n) = redraw_own_windows() else {
        // 빌림 중 — 주 창이 이 메시지를 미뤄 두므로 여기 오지 않지만, 오더라도 다음 언어 바뀜에서 다시 그린다
        log("ui-language-redraw skipped=busy");
        return;
    };
    log(&format!("ui-language-redraw lang={} windows={n}", pcdeck_core::i18n::current().as_str()));
}

#[cfg(test)]
mod tests {
    use super::*;

    // 다시 그리기 대상 시험은 `redraw.rs`(언어·테마 공용 길)로 옮겼다.

    #[test]
    fn redraw_only_when_the_effective_language_changes() {
        assert!(changed(Lang::Ko, Lang::En));
        assert!(changed(Lang::En, Lang::Ko));
        assert!(!changed(Lang::Ko, Lang::Ko), "ko → auto(한국어) 는 그대로");
        assert!(!changed(Lang::En, Lang::En));
    }
}
