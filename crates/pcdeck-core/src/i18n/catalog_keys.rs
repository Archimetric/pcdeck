//! 카탈로그 항목이 가리키는 문구 키 (AC-79 뒷절 — "카탈로그의 모든 `name/desc/loss/warn` 문구 키가 표에 있음").
//!
//! 정적 검사 도구(`tools/check_text_keys.py`)는 항목 소스의 글자를, 이 함수는 컴파일된 카탈로그 값을 본다 — 같은 규칙을 두 방향에서
//! 확인한다. R9-T5 가 실제 항목을 넣으면 `tests/i18n_table.rs` 가 `winset::items::ITEMS` 전체에 이것을 돌린다(손으로 고른 표본 금지).

use crate::winset::catalog::Item;

/// 한 항목의 문구 키 전부(이름·설명·되돌리는 법·잃는 것·방향별 경고·권장 이유).
pub fn text_keys(item: &Item) -> Vec<&'static str> {
    let mut keys = vec![item.text.name_key, item.text.desc_key, item.text.revert_key];
    keys.extend(item.text.loss_key);
    keys.extend(item.directions.iter().filter_map(|d| d.warn_key));
    if item.recommended.flag {
        keys.push(item.recommended.reason_key);
    }
    keys
}

/// 문구 표에 없는 키 — `"<항목 키>: <문구 키>"` 목록(비어 있으면 통과).
pub fn missing_in_table(items: &[Item]) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        for key in text_keys(item) {
            if super::table::lookup(key).is_none() {
                out.push(format!("{}: {key}", item.key));
            }
        }
    }
    out
}
