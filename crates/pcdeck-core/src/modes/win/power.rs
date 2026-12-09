//! 전원 구성표 (F-02.8) — 문서화된 `PowerEnumerate`·`PowerGetActiveScheme`·`PowerSetActiveScheme` 만 쓴다.
//! Windows 11 "전원 모드" 오버레이 함수는 공식 문서가 없어(R0 S-10, 문서 페이지 404) 쓰지 않는다.
//!
//! 공식 문서 대조(2026-11-09, MicrosoftDocs/sdk-api 원문): 첫 인자(루트 키)는 예약 — NULL. `PowerEnumerate`
//! 는 `ACCESS_SCHEME` + 구성표 NULL 이면 구성표 GUID 를 차례로, 끝나면 `ERROR_NO_MORE_ITEMS`(259).
//! `PowerGetActiveScheme` 의 출력 GUID 는 `LocalFree` 로 푼다. 반환 0 = 성공. 권한: 문서에 요건 없음,
//! R0 S-10 실측 ACL `(A;CI;KRKW;;;BU)` = 일반 사용자 읽기·쓰기 → 관리자 불필요(실호출은 이 PC 가 구성표
//! 1개라 시험하지 않음 — 엔진은 2개 이상일 때만 바꾼다).
//!
//! 이름(R2-T3c, 편집 화면 선택칸): `PowerReadFriendlyName` — 공식 문서 대조(2026-11-09, MicrosoftDocs/sdk-api
//! `nf-powrprof-powerreadfriendlyname`): 첫 인자 예약(NULL), `Buffer` 가 NULL 이면 `ERROR_SUCCESS` 와 함께 필요한 크기
//! (바이트)를 돌려주고, 작으면 `ERROR_MORE_DATA`. 돌려주는 문자열은 와이드(UTF-16) 문자열. 구성표 자신의 이름은 하위
//! 그룹·설정 GUID 를 NULL 로 둔다. 읽기 전용이다.

use crate::modes::os::ActFail;
use crate::modes::types::reason;
use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, HLOCAL, LocalFree};
use windows::Win32::System::Power::{
    ACCESS_SCHEME, PowerEnumerate, PowerGetActiveScheme, PowerReadFriendlyName, PowerSetActiveScheme,
};
use windows::core::GUID;

pub fn guid_to_string(g: &GUID) -> String {
    let d = g.data4;
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1, g.data2, g.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
    )
}

pub fn parse_guid(s: &str) -> Option<GUID> {
    let hex: String = s.chars().filter(|c| *c != '-').collect();
    if s.len() != 36 || hex.len() != 32 {
        return None;
    }
    u128::from_str_radix(&hex, 16).ok().map(GUID::from_u128)
}

fn fail(code: u32) -> ActFail {
    if code == 5 { ActFail { reason: reason::ACCESS_DENIED, code: Some(5) } } else { ActFail::os(i64::from(code)) }
}

pub fn schemes() -> Result<Vec<String>, ActFail> {
    let mut out = Vec::new();
    for index in 0..64u32 {
        let mut buf = [0u8; 16];
        let mut size = buf.len() as u32;
        // SAFETY: buf 는 size 바이트, 나머지 인자는 NULL(문서: 예약·전체 열거).
        let r = unsafe { PowerEnumerate(None, None, None, ACCESS_SCHEME, index, Some(buf.as_mut_ptr()), &mut size) };
        if r == ERROR_NO_MORE_ITEMS {
            break;
        }
        if r.0 != 0 {
            return Err(fail(r.0));
        }
        let g = GUID::from_u128(u128::from_be_bytes(guid_bytes_be(&buf)));
        out.push(guid_to_string(&g));
    }
    Ok(out)
}

/// 메모리의 GUID(앞 세 필드 리틀 엔디언) → `from_u128` 에 넣을 빅 엔디언 바이트.
fn guid_bytes_be(b: &[u8; 16]) -> [u8; 16] {
    [b[3], b[2], b[1], b[0], b[5], b[4], b[7], b[6], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]]
}

pub fn active() -> Result<String, ActFail> {
    let mut p: *mut GUID = std::ptr::null_mut();
    // SAFETY: 출력 포인터 하나. 성공하면 시스템이 할당한 GUID 를 가리킨다.
    let r = unsafe { PowerGetActiveScheme(None, &mut p) };
    if r.0 != 0 || p.is_null() {
        return Err(fail(r.0));
    }
    // SAFETY: p 는 성공한 호출이 준 유효한 GUID 포인터, 읽은 뒤 LocalFree 로 한 번 푼다(문서).
    let g = unsafe { *p };
    unsafe {
        let _ = LocalFree(Some(HLOCAL(p.cast())));
    }
    Ok(guid_to_string(&g))
}

/// 이름 길이 상한(UTF-16 단위) — 화면 한 줄에 보이는 이름이라 이보다 길면 자른다.
const NAME_MAX_UNITS: usize = 128;

/// 구성표의 사용자에게 보이는 이름. 읽지 못하면 `None`(화면이 식별자를 보인다).
pub fn friendly_name(guid: &str) -> Option<String> {
    let g = parse_guid(guid)?;
    let mut size = 0u32;
    // SAFETY: 크기만 묻는 호출(Buffer NULL — 문서: ERROR_SUCCESS + 필요한 크기). g 는 지역 GUID.
    let r = unsafe { PowerReadFriendlyName(None, Some(&g), None, None, None, &mut size) };
    if r.0 != 0 || size < 2 || size > 64 * 1024 {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    // SAFETY: buf 는 size 바이트, size 는 그 크기를 담은 지역 변수.
    let r = unsafe { PowerReadFriendlyName(None, Some(&g), None, None, Some(buf.as_mut_ptr()), &mut size) };
    if r.0 != 0 {
        return None;
    }
    let filled = (size as usize).min(buf.len());
    let units: Vec<u16> = buf[..filled]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|u| *u != 0)
        .take(NAME_MAX_UNITS)
        .collect();
    let name = String::from_utf16_lossy(&units).trim().to_owned();
    (!name.is_empty()).then_some(name)
}

pub fn set(guid: &str) -> Result<(), ActFail> {
    let g = parse_guid(guid).ok_or(ActFail::new(reason::BAD_BEFORE_STATE))?;
    // SAFETY: g 는 지역 GUID, 첫 인자 NULL(문서: 예약).
    let r = unsafe { PowerSetActiveScheme(None, Some(&g)) };
    if r.0 != 0 { Err(fail(r.0)) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_roundtrip_and_memory_layout() {
        let s = "381b4222-f694-41f0-9685-ff5bb260df2e";
        let g = parse_guid(s).unwrap();
        assert_eq!(guid_to_string(&g), s);
        // 메모리 배치(앞 세 필드 리틀 엔디언)에서 다시 만든 값이 같다
        let mut mem = [0u8; 16];
        mem[0..4].copy_from_slice(&g.data1.to_le_bytes());
        mem[4..6].copy_from_slice(&g.data2.to_le_bytes());
        mem[6..8].copy_from_slice(&g.data3.to_le_bytes());
        mem[8..16].copy_from_slice(&g.data4);
        assert_eq!(GUID::from_u128(u128::from_be_bytes(guid_bytes_be(&mem))), g);
        assert!(parse_guid("xyz").is_none());
    }

    #[test]
    fn reads_schemes_and_active_without_changing() {
        let list = schemes().expect("PowerEnumerate");
        assert!(!list.is_empty());
        let cur = active().expect("PowerGetActiveScheme");
        assert!(list.contains(&cur), "활성 구성표가 목록에 있어야 함");
    }

    /// 실제 이 PC: 모든 구성표에 이름이 있다(기본 구성표는 Windows 가 이름을 준다). 없는 GUID 는 이름 없음.
    #[test]
    fn reads_friendly_names_without_changing() {
        for g in schemes().expect("PowerEnumerate") {
            let name = friendly_name(&g);
            assert!(name.as_deref().is_some_and(|n| !n.is_empty() && n.chars().count() <= NAME_MAX_UNITS), "{g} -> {name:?}");
        }
        assert_eq!(friendly_name("00000000-0000-0000-0000-000000000001"), None);
        assert_eq!(friendly_name("not-a-guid"), None);
    }
}
