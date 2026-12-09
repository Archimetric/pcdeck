//! `--acl-probe` — 정책 자리 두 곳에 **쓰기 권한이 있는지만** 본다(SPEC-R9 §5 "옮김" 표: 보통 사용자가 정책 자리에 쓸 수 있는지 원격 시험 PC
//! 표준 계정에서 실측). 값은 쓰지 않고 키도 만들지 않는다:
//! - `RegOpenKeyExW(HKEY_CURRENT_USER, 경로, 0, KEY_SET_VALUE)` → 열리면 `ok`(바로 닫음), `ERROR_ACCESS_DENIED`(5) = `denied`,
//!   키가 없으면(2·3) `absent`.
//! - 키가 없으면 가장 가까운 있는 윗 키를 `KEY_CREATE_SUB_KEY` 로 열어 본다(하위 키를 만들 권한만 확인 — 만들지 않는다).
//!
//! 공식 문서: RegOpenKeyExW — https://learn.microsoft.com/en-us/windows/win32/api/winreg/nf-winreg-regopenkeyexw (`samDesired` 에
//! 요청한 권한이 키의 보안 기술자에 없으면 `ERROR_ACCESS_DENIED`). 출력은 자리 이름표(`policies`·`explorer_policies`)뿐 — 경로 원문 없음.

use pcdeck_core::json::{self, Value};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_CREATE_SUB_KEY, KEY_SET_VALUE, REG_SAM_FLAGS, RegCloseKey, RegOpenKeyExW};
use windows::core::PCWSTR;

/// (이름표, HKCU 아래 경로).
const PROBES: [(&str, &str); 2] = [
    ("policies", "Software\\Policies"),
    ("explorer_policies", "Software\\Microsoft\\Windows\\CurrentVersion\\Policies\\Explorer"),
];

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 키를 그 권한으로 열어 보고 바로 닫는다. 반환 = 결과 이름.
fn try_open(path: &str, access: REG_SAM_FLAGS) -> String {
    let sub = wide(path);
    let mut key = HKEY::default();
    // SAFETY: NUL 로 끝나는 UTF-16 경로, 출력 핸들 하나. 성공하면 아래에서 닫는다.
    let rc: WIN32_ERROR = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), Some(0), access, &mut key) };
    if rc == ERROR_SUCCESS {
        // SAFETY: 방금 연 키를 한 번 닫는다.
        unsafe {
            let _ = RegCloseKey(key);
        }
        "ok".to_owned()
    } else if rc == ERROR_ACCESS_DENIED {
        "denied".to_owned()
    } else if rc == ERROR_FILE_NOT_FOUND || rc == ERROR_PATH_NOT_FOUND {
        "absent".to_owned()
    } else {
        format!("error:{}", rc.0)
    }
}

pub fn run() -> i32 {
    for (label, path) in PROBES {
        let set_value = try_open(path, KEY_SET_VALUE);
        let mut pairs: Vec<(&str, Value)> = vec![("probe", Value::from(label)), ("open_set_value", Value::from(set_value.as_str()))];
        if set_value == "absent" {
            // 가장 가까운 있는 윗 키에서 하위 키를 만들 권한(만들지 않음)
            let mut parent = path;
            let mut depth = 0i64;
            let mut result = "absent".to_owned();
            while let Some((up, _)) = parent.rsplit_once('\\') {
                parent = up;
                depth += 1;
                result = try_open(parent, KEY_CREATE_SUB_KEY);
                if result != "absent" {
                    break;
                }
            }
            pairs.push(("parent_levels_up", Value::from(depth)));
            pairs.push(("parent_create_sub_key", Value::from(result.as_str())));
        }
        println!("{}", json::to_string(&Value::object(pairs)));
    }
    0
}
