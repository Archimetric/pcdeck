//! 등록할 조각의 모양([`HookPlan`])과 "우리 것" 식별, 그리고 내용 동치 비교(정규화).
//!
//! **식별 규칙(D-5, S-9):** 핸들러 객체의 `command` 가 현재 설치의 `pcdeck-hook.exe` 절대 경로와 **문자열이 정확히 같을
//! 때만** 우리 것이다. 부분 문자열 일치로 지우지 않는다 — `echo pcdeck-hook` 같은 남의 항목(미끼)을 보호한다.
//! 경로가 다르지만 파일 이름이 `pcdeck-hook.exe` 인 절대 경로 핸들러는 "이전 위치의 pcdeck 항목"([`Who::Legacy`]) —
//! 미리보기에 따로 보이고 사용자가 고를 때만 지운다.
//!
//! **조각 모양(DOC-ORACLE 반영):** `{"type":"command","command":"<exe>","args":[("--test-mode",)"--event","<이벤트>"],
//! "timeout":<초>}` (+ `PermissionRequest` 만 `"async":true`). `onFailure` 는 **절대 넣지 않는다**(A-8 — 넣으면 pcdeck 이
//! 없거나 실패할 때 Claude 작업이 막힌다). 토큰·파이프 이름은 넣지 않는다(D-3).

use super::frag::Frag;
use crate::claude::state::HookEvent;
use crate::json::{Object, Value};

/// 우리 핸들러의 `timeout`(초 — DOC-ORACLE A-5 "Seconds before canceling"). 중계기는 800 ms 에 스스로 끝나므로 이 값은
/// 최악 방어선일 뿐이다. `SessionEnd` 는 Claude Code 쪽 전체 예산(1.5초)이 따로 있다.
pub const HANDLER_TIMEOUT_SEC: i64 = 5;
/// 중계기 실행 파일 이름(Windows exec form 은 진짜 `.exe` 여야 한다 — A-8).
pub const HOOK_EXE_NAME: &str = "pcdeck-hook.exe";

/// 이벤트 하나의 등록 방식.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlannedEvent {
    pub event: HookEvent,
    /// `"async": true` — 결정권 없는 알림용(A-6). `PermissionRequest` 만.
    pub is_async: bool,
}

/// 무엇을 어떤 모양으로 등록할지.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookPlan {
    pub events: Vec<PlannedEvent>,
    pub timeout_sec: i64,
    /// 시험 모드 설치면 `args` 앞에 `--test-mode`(중계기가 `PCDECK_HOME` 시험 폴더를 따르게)
    pub test_mode_arg: bool,
}

impl HookPlan {
    /// D-4 표의 8개 이벤트(`PermissionRequest` 는 async).
    pub fn r4_default() -> HookPlan {
        HookPlan {
            events: HookEvent::ALL
                .iter()
                .map(|&event| PlannedEvent { event, is_async: event == HookEvent::PermissionRequest })
                .collect(),
            timeout_sec: HANDLER_TIMEOUT_SEC,
            test_mode_arg: false,
        }
    }

    /// F-04.5 축소안 — `PreToolUse` 를 등록하지 않는다(T5 지연 판정이 정한다).
    pub fn without_pre_tool_use(mut self) -> HookPlan {
        self.events.retain(|p| p.event != HookEvent::PreToolUse);
        self
    }

    pub fn with_test_mode_arg(mut self, on: bool) -> HookPlan {
        self.test_mode_arg = on;
        self
    }

    /// 이벤트 하나의 묶음 `{"hooks":[핸들러]}`.
    pub fn group(&self, exe: &str, p: PlannedEvent) -> Frag {
        let mut args = Vec::new();
        if self.test_mode_arg {
            args.push(Frag::Str(crate::home::ARG_TEST_MODE.to_owned()));
        }
        args.push(Frag::Str("--event".to_owned()));
        args.push(Frag::Str(p.event.as_str().to_owned()));
        let mut handler = vec![
            ("type".to_owned(), Frag::Str("command".to_owned())),
            ("command".to_owned(), Frag::Str(exe.to_owned())),
            ("args".to_owned(), Frag::Arr(args)),
            ("timeout".to_owned(), Frag::Int(self.timeout_sec)),
        ];
        if p.is_async {
            handler.push(("async".to_owned(), Frag::Bool(true)));
        }
        Frag::Obj(vec![("hooks".to_owned(), Frag::Arr(vec![Frag::Obj(handler)]))])
    }
}

/// 핸들러가 누구 것인가.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    /// 현재 설치 경로와 정확히 같음
    Ours,
    /// 다른 절대 경로의 `pcdeck-hook.exe`
    Legacy,
    Other,
}

/// `command` 문자열 판정. `exe` = 현재 설치의 절대 경로.
pub fn classify_command(command: &str, exe: &str) -> Who {
    if command == exe {
        return Who::Ours;
    }
    if is_abs_windows_path(command) && file_name(command).eq_ignore_ascii_case(HOOK_EXE_NAME) {
        return Who::Legacy;
    }
    Who::Other
}

/// 핸들러 객체(이미 읽은 값)의 판정 — `type` 이 없거나 `"command"` 이고 `command` 가 문자열일 때만 볼 대상.
pub fn classify_handler(handler: &Value, exe: &str) -> Who {
    let Some(o) = handler.as_object() else { return Who::Other };
    match o.get("type") {
        None => {}
        Some(t) if t.as_str() == Some("command") => {}
        Some(_) => return Who::Other,
    }
    match o.get("command").and_then(Value::as_str) {
        Some(c) => classify_command(c, exe),
        None => Who::Other,
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// `X:\…` 또는 `\\server\share\…`. 공백이 든 셸 문자열(`"C:\x\pcdeck-hook.exe" --event Stop`)은 마지막 조각이 파일 이름이
/// 아니므로 위 파일 이름 검사에서 떨어진다.
pub fn is_abs_windows_path(p: &str) -> bool {
    let b = p.as_bytes();
    let drive = matches!(b, [d, b':', s, ..] if d.is_ascii_alphabetic() && (*s == b'\\' || *s == b'/'));
    drive || p.starts_with("\\\\")
}

/// 내용 동치 비교용 정규화(S-9 `remove_obj` 와 같은 뜻):
/// ① `hooks.<이벤트>[].hooks[]` 에서 `remove` 가 참인 핸들러를 뺀다 ② 그 때문에 비게 된 묶음은 뺀다(원래 비어 있던 묶음은
/// 둔다) ③ 빈 이벤트 배열·빈 `hooks` 객체는 없는 것과 같게 본다.
/// ③ 은 S-9 의 "우리가 비웠을 때만" 보다 넓다 — 값 나무에서는 누가 비웠는지 모르므로, 동치 비교에서는 빈 컨테이너를
/// 없음과 같게 둔다(Claude Code 에서 둘 다 "훅 없음" — 미대조 가정 H-A3).
pub fn canonical(v: &Value, remove: &dyn Fn(&Value) -> bool) -> Value {
    let Some(root) = v.as_object() else { return v.clone() };
    let mut out: Object = root.clone();
    let Some(Value::Object(hooks)) = root.get("hooks") else { return v.clone() };
    let mut new_hooks = Object::new();
    for (ev, groups) in hooks {
        let Value::Array(groups) = groups else {
            new_hooks.insert(ev.clone(), groups.clone());
            continue;
        };
        let mut kept_groups = Vec::new();
        for g in groups {
            match g.as_object().and_then(|o| o.get("hooks")).and_then(Value::as_array) {
                Some(handlers) => {
                    let kept: Vec<Value> = handlers.iter().filter(|h| !remove(h)).cloned().collect();
                    if kept.len() == handlers.len() {
                        kept_groups.push(g.clone());
                    } else if !kept.is_empty() {
                        let mut go = g.as_object().cloned().unwrap_or_default();
                        go.insert("hooks".to_owned(), Value::Array(kept));
                        kept_groups.push(Value::Object(go));
                    }
                }
                None => kept_groups.push(g.clone()),
            }
        }
        if !kept_groups.is_empty() {
            new_hooks.insert(ev.clone(), Value::Array(kept_groups));
        }
    }
    if new_hooks.is_empty() {
        out.remove("hooks");
    } else {
        out.insert("hooks".to_owned(), Value::Object(new_hooks));
    }
    Value::Object(out)
}

/// 이벤트별 우리 핸들러 수(값 나무 기준).
pub fn count_ours(v: &Value, exe: &str, event: &str) -> usize {
    handlers_of(v, event).filter(|h| classify_handler(h, exe) == Who::Ours).count()
}

/// 이전 위치 항목 수(모든 이벤트).
pub fn count_legacy(v: &Value, exe: &str) -> usize {
    let Some(hooks) = v.get("hooks").and_then(Value::as_object) else { return 0 };
    hooks.keys().map(|ev| handlers_of(v, ev).filter(|h| classify_handler(h, exe) == Who::Legacy).count()).sum()
}

fn handlers_of<'a>(v: &'a Value, event: &str) -> impl Iterator<Item = &'a Value> {
    v.get("hooks")
        .and_then(|h| h.get(event))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|g| g.get("hooks").and_then(Value::as_array))
        .flatten()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\fake-install\pcdeck\pcdeck-hook.exe";

    #[test]
    fn exact_match_only() {
        assert_eq!(classify_command(EXE, EXE), Who::Ours);
        assert_eq!(classify_command("echo pcdeck-hook", EXE), Who::Other, "미끼");
        assert_eq!(classify_command(r"C:\old\PCDECK-HOOK.EXE", EXE), Who::Legacy);
        assert_eq!(classify_command(r"\\srv\share\pcdeck-hook.exe", EXE), Who::Legacy);
        assert_eq!(classify_command(r#""C:\x\pcdeck-hook.exe" --event Stop"#, EXE), Who::Other, "셸 문자열");
        assert_eq!(classify_command("pcdeck-hook.exe", EXE), Who::Other, "상대 경로");
        assert_eq!(classify_command(r"C:\fake-install\pcdeck\pcdeck-hook.exe2", EXE), Who::Other);
    }

    #[test]
    fn group_has_no_on_failure_and_explicit_type_timeout() {
        let plan = HookPlan::r4_default();
        for p in &plan.events {
            let text = plan.group(EXE, *p).compact_text();
            assert!(!text.contains("onFailure") && !text.contains("block"), "{text}");
            assert!(text.contains("\"type\":\"command\"") && text.contains("\"timeout\":5"), "{text}");
            assert_eq!(text.contains("\"async\":true"), p.event == HookEvent::PermissionRequest);
        }
        assert_eq!(plan.events.len(), 8);
        assert_eq!(plan.clone().without_pre_tool_use().events.len(), 7);
    }
}
