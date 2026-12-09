//! 모드 저장 검사 (F-02.1·F-02.2·F-02.14·AC-09). 걸리면 사용자에게 보일 이유를 돌려주고 DB 에는 아무것도
//! 쓰지 않는다. 이 검사의 보호 판정은 **이름**만이다. 지금 실행 중인 인스턴스의 행동·관계 보호는 프로세스 표본·카메라
//! 대기가 필요해 잠금 밖에서 해야 하므로 엔진의 저장(`Engine::save_preset` → `plan::live_protection`)이 이 검사 뒤에
//! 따로 하고, 최종 판정은 실행 때 다시 한다 — I7.

use super::judge::{JudgeInput, TargetJudge};
use super::schedule;
use super::store::{self, PresetInput};
use super::types::*;
use crate::i18n::Msg;
use rusqlite::Connection;

pub const NAME_MAX_CHARS: usize = 40;
pub const ITEMS_MAX: usize = 30;
pub const TRIGGERS_MAX: usize = 8;
pub const COUNTDOWN_MIN_SEC: u32 = 5;
pub const COUNTDOWN_MAX_SEC: u32 = 60;
pub const CLOSE_TIMEOUT_MIN_MS: u32 = 1000;
pub const CLOSE_TIMEOUT_MAX_MS: u32 = 60_000;
pub const TEXT_MAX: usize = 1024;

/// 실행 파일 이름 모양: `.exe` 로 끝나고 경로 구분자·제어 문자가 없다, 260자 이하.
pub fn is_exe_name(s: &str) -> bool {
    let n = s.chars().count();
    (5..=260).contains(&n)
        && s.to_ascii_lowercase().ends_with(".exe")
        && !s.chars().any(|c| c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
}

/// 소문자 GUID 모양 `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`.
pub fn is_guid(s: &str) -> bool {
    s.len() == 36
        && s.char_indices().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { c == '-' } else { c.is_ascii_hexdigit() })
}

fn plain_text(s: &str, max: usize) -> bool {
    s.chars().count() <= max && !s.chars().any(char::is_control)
}

pub fn check(
    conn: &Connection,
    p: &PresetInput,
    judge: &dyn TargetJudge,
    jinput: &JudgeInput,
) -> Result<(), Msg> {
    check_with(conn, p, judge, jinput, false)
}

/// 내장 일괄 최적화 모드의 이름(처음 읽을 때 만든다 — 이름이 이미 쓰이고 있으면 뒤에 번호를 붙인다).
pub const OPTIMIZE_PRESET_NAME: &str = "일괄 최적화"; // text-exempt: 내장 모드의 DB 저장 이름(식별 값 — 비교·번호 붙이기에 쓴다), 화면은 앱이 문구 표 이름으로 바꿔 보인다

/// [`check`] + 일괄 최적화 ② 목록 저장(`optimize = true`, R2c-T2): 그때는 `kind='optimize'` 만, 닫기 항목만, 트리거·자동
/// 적용·전원·절전 방지·동기화 앱 없음(F-18.5·F-18.9). `optimize = false` 면 `optimize` 종류와 내장 이름을 거부한다.
pub fn check_with(
    conn: &Connection,
    p: &PresetInput,
    judge: &dyn TargetJudge,
    jinput: &JudgeInput,
    optimize: bool,
) -> Result<(), Msg> {
    let name = p.name.trim();
    if name.is_empty() || !plain_text(name, NAME_MAX_CHARS) || name != p.name {
        return Err(Msg::new("modes.v.name").with("name_max_chars", NAME_MAX_CHARS.to_string()));
    }
    if store::preset_name_taken(conn, name, p.id).map_err(|_| Msg::new("modes.v.name_check_failed"))? {
        return Err(Msg::new("modes.v.name_taken"));
    }
    if optimize {
        let only_close = p.items.iter().all(|i| i.item_type == ItemType::CloseApp);
        let manual_only = p.triggers.is_empty() && !p.auto_apply;
        let nothing_else = p.power_plan_guid.is_none() && !p.keep_awake && !p.pause_cloud;
        if p.kind != PresetKind::Optimize || !only_close || !manual_only || !nothing_else {
            return Err(Msg::new("modes.v.optimize_close_only"));
        }
    } else {
        if p.kind == PresetKind::Optimize {
            return Err(Msg::new("modes.v.optimize_not_here"));
        }
        if name.starts_with(OPTIMIZE_PRESET_NAME) {
            return Err(Msg::new("modes.v.builtin_name").with("name", OPTIMIZE_PRESET_NAME));
        }
    }
    if !(COUNTDOWN_MIN_SEC..=COUNTDOWN_MAX_SEC).contains(&p.countdown_sec) {
        return Err(Msg::new("modes.v.countdown").with("min", COUNTDOWN_MIN_SEC.to_string()).with("max", COUNTDOWN_MAX_SEC.to_string()));
    }
    if let Some(g) = &p.power_plan_guid
        && !is_guid(g)
    {
        return Err(Msg::new("modes.v.power_guid"));
    }
    if p.triggers.len() > TRIGGERS_MAX {
        return Err(Msg::new("modes.v.triggers_max").with("max", TRIGGERS_MAX.to_string()));
    }
    let mut trigger_exes: Vec<String> = Vec::new();
    let mut schedules: Vec<schedule::Schedule> = Vec::new();
    for t in &p.triggers {
        match t.kind {
            // F-15.1 예약(R7 S3, SPEC-R7 §3.2): 문법 검사 + 같은 예약 두 번 거부 + 한 모드 8개까지. 요일 순서는 저장할 때 정규화
            // (`store::triggers_to_json`) — 여기서는 받을 수 있는지만 본다.
            TriggerKind::Schedule => match t.param.as_deref().map(schedule::parse) {
                Some(Ok(s)) if !schedules.contains(&s) && schedules.len() < schedule::SCHEDULES_MAX => schedules.push(s),
                _ => return Err(Msg::new(crate::i18n::table::resp_modes::SCHEDULE_INVALID.key)),
            },
            TriggerKind::Pressure => {
                if t.param.is_some() {
                    return Err(Msg::new("modes.v.pressure_no_value"));
                }
            }
            TriggerKind::ProcessStarted => match &t.param {
                Some(exe) if is_exe_name(exe) => trigger_exes.push(exe.to_ascii_lowercase()),
                _ => return Err(Msg::new("modes.v.process_trigger_exe")),
            },
        }
    }
    if p.auto_apply && p.triggers.is_empty() {
        return Err(Msg::new("modes.v.auto_needs_trigger"));
    }
    if p.items.len() > ITEMS_MAX {
        return Err(Msg::new("modes.v.items_max").with("max", ITEMS_MAX.to_string()));
    }
    let self_name = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()));
    let mut seen: Vec<(ItemType, String)> = Vec::new();
    for it in &p.items {
        if !is_exe_name(&it.exe_name) {
            return Err(Msg::new("modes.v.exe_name"));
        }
        let lower = it.exe_name.to_ascii_lowercase();
        if seen.iter().any(|(t, n)| *t == it.item_type && *n == lower) {
            return Err(Msg::new("modes.v.duplicate").with("exe", it.exe_name.clone()));
        }
        seen.push((it.item_type, lower.clone()));
        if lower == "pcdeck.exe" || self_name.as_deref() == Some(lower.as_str()) {
            return Err(Msg::new("modes.v.self").with("exe", it.exe_name.clone()));
        }
        if trigger_exes.contains(&lower) {
            return Err(Msg::new("modes.v.trigger_program").with("exe", it.exe_name.clone()));
        }
        if let Some(label) = judge.name_protected(&it.exe_name, jinput) {
            return Err(Msg::new("modes.v.protected").with("exe", it.exe_name.clone()).with("label", label.to_string()));
        }
        if let Some(d) = &it.display_name
            && !plain_text(d, 64)
        {
            return Err(Msg::new("modes.v.display_name"));
        }
        if let Some(path) = &it.exe_path
            && (!plain_text(path, TEXT_MAX) || !path.to_ascii_lowercase().ends_with(&lower))
        {
            return Err(Msg::new("modes.v.exe_path"));
        }
        if let Some(a) = &it.custom_args
            && !plain_text(a, TEXT_MAX)
        {
            return Err(Msg::new("modes.v.custom_args"));
        }
        if !(CLOSE_TIMEOUT_MIN_MS..=CLOSE_TIMEOUT_MAX_MS).contains(&it.close_timeout_ms) {
            return Err(Msg::new("modes.v.close_timeout"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_name_shape() {
        assert!(is_exe_name("chrome.exe"));
        assert!(is_exe_name("카카오톡.EXE"));
        assert!(!is_exe_name("C:\\x\\chrome.exe"));
        assert!(!is_exe_name("chrome"));
        assert!(!is_exe_name(".exe"));
        assert!(!is_exe_name("a\nb.exe"));
    }

    #[test]
    fn guid_shape() {
        assert!(is_guid("381b4222-f694-41f0-9685-ff5bb260df2e"));
        assert!(!is_guid("381b4222f69441f09685ff5bb260df2e"));
        assert!(!is_guid("381b4222-f694-41f0-9685-ff5bb260df2g"));
    }
}
