//! 일괄 최적화 화면 문구 — **03-features.md 원문 글자 그대로**를 이 파일 한 곳에 둔다. 패널(R2c-T3a)·대시보드(T3b)는
//! 이 상수를 IF-09 응답으로 받아 그대로 보인다. `tests/optimize_text.rs` 가 03 을 읽어 글자 단위로 대조한다 — 한쪽만
//! 고치면 시험이 실패한다.
//!
//! 03 의 굵은 글씨 표시(`**`)는 글자가 아니라 꾸밈이라 상수에서 뺐다. 굵게 보일 부분은 [`TRIM_NOTICE_EMPHASIS`].

// 원본 = 문구 표(`native_optimize.rs` 의 이름 붙은 줄 — 막대·패널과 같은 줄, `resp_optimize.rs`). 여기 `&str` 상수는 그 한국어
// (03 대조 시험·앱 크레이트 호환), 응답은 표 줄로 두 언어를 싣는다(`ipc::optimize::payload`).
use crate::i18n::Text;
use crate::i18n::table::{native_optimize as n, resp_optimize as r};

/// F-18.1 ① 버튼 제목.
pub const TRIM_TITLE: &str = n::TRIM_TITLE.ko;

/// F-18.1 ② 버튼 제목.
pub const CLOSE_TITLE: &str = n::CLOSE_TITLE.ko;

/// F-18.4 — ① 버튼과 결과 화면에 그대로 둔다(정직 안내).
pub const TRIM_NOTICE: &str = n::TRIM_NOTICE.ko;

/// F-18.4 원문에서 굵게 표시된 부분(화면이 강조할 곳 — [`TRIM_NOTICE`] 안에 그대로 들어 있다).
pub const TRIM_NOTICE_EMPHASIS: &str = r::TRIM_NOTICE_EMPHASIS.ko;

/// F-18.10 — 회의·녹화 중(또는 판정 실패) ① 버튼 경고. 이 경고가 보이면 한 번 더 확인을 받는다.
pub const MEETING_WARNING: &str = n::MEETING_WARNING.ko;

/// F-18.8 — ② 목록 고르기 화면의 각 행.
pub const ROW_WARNING: &str = n::ROW_WARNING.ko;

/// F-18.8 — ② 목록이 비어 있을 때(버튼 비활성).
pub const EMPTY_LIST: &str = n::EMPTY_LIST.ko;

/// F-18.2 — 보호 목록 화면.
pub const PROTECTED_NOTICE: &str = r::PROTECTED_NOTICE.ko;

/// 03 §3.3.1 브라우저 주의 — 행동 보호(회의·녹음 중)로 이번에 건너뛰는 항목의 이유.
pub const SKIP_MEETING: &str = n::P_MEETING.ko;

/// 03 §3.3.1 브라우저 주의 — ② 목록 화면.
pub const BROWSER_NOTE: &str = r::BROWSER_NOTE.ko;

/// [수업]·[녹화] 가 켜져 있어 ① 을 쓸 수 없을 때(F-18.10 후반 — 03 에 문구가 없어 여기서 정함, 한국어).
pub fn trim_blocked_by_mode(preset_name: &str) -> String {
    n::BLOCKED_BY_MODE.ko_with(&[("name", preset_name)])
}

/// ② 미리보기·목록 화면에서 건너뛰는 이유(보호 근거 코드 → 쉬운 말, 한국어). 행동 보호는 브라우저 주의 원문([`SKIP_MEETING`]).
pub fn protect_label_ko(label: &str) -> &'static str {
    protect_label_text(label).ko
}

/// 건너뛰는 이유의 표 줄.
pub fn protect_label_text(label: &str) -> Text {
    match label {
        "protected_camera_in_use" | "protected_audio_capture" => n::P_MEETING,
        "protected_audio_playback" => n::P_PLAYBACK,
        "protected_child" => n::P_CHILD,
        "protected_parent" => n::P_PARENT,
        "protected_user_name" => n::P_USER_NAME,
        "protected_system" => n::P_SYSTEM,
        "protected_self" => n::P_SELF,
        "protected_trigger" => n::P_TRIGGER,
        "protected_builtin_name" => n::P_BUILTIN_NAME,
        _ => n::P_OTHER,
    }
}
