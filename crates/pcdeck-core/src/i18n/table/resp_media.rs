//! 코어 응답의 구체 문구 — 음악 위젯 조작 결과(R7 S2) (R13 T-B4a, `media::ControlResult`). 재생 상태·단추 이름은 `native_common.rs` 의
//! 이름 붙은 줄(`MEDIA_*`)을 코어가 그대로 가리킨다. 한국어는 03 F-10.3 `[R7 S2]` 원문 그대로다(`tests/r7_doc_strings.rs`).

use crate::i18n::text::{Text, t};

pub const REFUSED: Text = t("media.refused", "음악 앱이 요청을 받지 않았습니다", "The music app did not accept the request");
pub const NOT_AVAILABLE: Text = t("media.not_available", "지금은 이 버튼을 쓸 수 없습니다", "This button cannot be used right now");
pub const FAILED: Text = t("media.failed", "음악 앱에 요청하지 못했습니다", "Could not send the request to the music app");

pub const ENTRIES: &[Text] = &[REFUSED, NOT_AVAILABLE, FAILED];
