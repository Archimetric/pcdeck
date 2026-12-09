//! SMBIOS 원본 표(`GetSystemFirmwareTable('RSMB')` 가 준 바이트)에서 System Information(Type 1)의 Serial Number 를 꺼내는 **순수
//! 파서**(OS 호출 없음 — 조회는 `pcinfo.rs`). 펌웨어가 준 바이트는 믿지 않는다: 모든 읽기에 경계 검사, 구조 개수 상한, 이상하면 `None`
//! (패닉·무한 반복 없음).
//!
//! ## 근거 (구현 전 대조 — evidence 2)
//! - learn.microsoft.com `nf-sysinfoapi-getsystemfirmwaretable` Remarks: `'RSMB'` 공급자의 버퍼는
//!   `struct RawSMBIOSData { BYTE Used20CallingMethod; BYTE SMBIOSMajorVersion; BYTE SMBIOSMinorVersion; BYTE DmiRevision; DWORD Length;
//!   BYTE SMBIOSTableData[]; }` — 머리 8바이트 뒤가 구조 표, `Length` 가 그 바이트 수.
//! - DMTF DSP0134 SMBIOS Reference Specification 3.7.0 (2023-07-21):
//!   - §6.1.2 Table 3 구조 머리 4바이트 — `00h` Type(BYTE), `01h` Length(BYTE, **서식 영역** 길이·문자열 집합은 포함하지 않음), `02h` Handle(WORD).
//!   - §6.1.3 "Each structure shall be terminated by a double-null (0000h), either directly following the formatted area (if no strings
//!     are present) or directly following the last string" — 문자열은 각각 NUL 로 끝나고 집합은 NUL 하나가 더 붙는다. 문자열 번호는 1 부터,
//!     0 은 문자열 없음.
//!   - §7.2 Table 10 System Information(Type 1): `04h` Manufacturer·`05h` Product Name·`06h` Version·**`07h` Serial Number**(BYTE, 문자열 번호)·
//!     `08h` UUID(2.1+) …, Length 는 2.0 에서 08h.
//!   - Type 127(7Fh) = End-of-Table.

/// 원본 표 머리(`RawSMBIOSData` 의 `SMBIOSTableData` 앞) 바이트 수.
const RAW_HEADER: usize = 8;
/// 구조 개수 상한(정상 표는 수백 개 — 비정상 표가 오래 돌지 못하게).
const MAX_STRUCTS: usize = 8192;
const TYPE_SYSTEM_INFORMATION: u8 = 1;
const TYPE_END_OF_TABLE: u8 = 127;
/// Type 1 에서 Serial Number 문자열 번호가 있는 자리(서식 영역 안 offset 07h) — Length 가 8 이상이어야 있다.
const SERIAL_OFFSET: usize = 7;

/// `RawSMBIOSData` 전체 바이트에서 System Information 의 일련번호(원문 바이트). 없거나 표가 이상하면 `None`.
pub fn serial_from_raw(raw: &[u8]) -> Option<Vec<u8>> {
    let table = table_data(raw)?;
    type1_serial(table)
}

/// 머리를 떼고 구조 표만 — `Length` 가 실제 바이트보다 크면 실제 바이트까지만(잘린 표는 `type1_serial` 이 경계에서 멈춘다).
fn table_data(raw: &[u8]) -> Option<&[u8]> {
    let body = raw.get(RAW_HEADER..)?;
    let declared = u32::from_le_bytes(raw.get(4..8)?.try_into().ok()?);
    let declared = usize::try_from(declared).ok()?;
    Some(&body[..declared.min(body.len())])
}

/// 구조 표를 처음부터 걸어 첫 Type 1 의 일련번호 문자열을 돌려준다.
pub fn type1_serial(table: &[u8]) -> Option<Vec<u8>> {
    let mut pos = 0usize;
    for _ in 0..MAX_STRUCTS {
        let header = table.get(pos..pos.checked_add(4)?)?;
        let (kind, formatted_len) = (header[0], usize::from(header[1]));
        if formatted_len < 4 {
            return None; // 머리보다 짧은 서식 영역 — 표가 깨졌다
        }
        let strings_at = pos.checked_add(formatted_len)?;
        if strings_at > table.len() {
            return None;
        }
        // 문자열 집합 끝 = 서식 영역 뒤에서 처음 만나는 연속 NUL 둘의 다음
        let set_end = double_nul_end(table, strings_at)?;
        if kind == TYPE_END_OF_TABLE {
            return None;
        }
        if kind == TYPE_SYSTEM_INFORMATION {
            if formatted_len <= SERIAL_OFFSET {
                return None; // Length 08h 미만(7 이하)인 판 — 일련번호 칸 없음
            }
            let index = usize::from(*table.get(pos + SERIAL_OFFSET)?);
            if index == 0 {
                return None;
            }
            // 집합의 마지막 NUL 둘을 뺀 문자열 구간을 NUL 로 쪼개 index 번째(1부터)
            let strings = table.get(strings_at..set_end.saturating_sub(2).max(strings_at))?;
            return strings.split(|b| *b == 0).nth(index - 1).filter(|s| !s.is_empty()).map(<[u8]>::to_vec);
        }
        pos = set_end;
    }
    None
}

/// `from` 부터 처음 나오는 `00 00` 의 끝 위치(둘째 NUL 다음). 없으면 `None`(끝나지 않은 표).
fn double_nul_end(table: &[u8], from: usize) -> Option<usize> {
    let mut i = from;
    while i + 1 < table.len() {
        if table[i] == 0 && table[i + 1] == 0 {
            return Some(i + 2);
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 서식 영역(`formatted` 바이트 수 = Length) + 문자열 집합.
    fn structure(kind: u8, formatted: &[u8], strings: &[&str]) -> Vec<u8> {
        let mut v = vec![kind, u8::try_from(formatted.len() + 4).unwrap(), 0x34, 0x12];
        v.extend_from_slice(formatted);
        if strings.is_empty() {
            v.extend_from_slice(&[0, 0]);
        } else {
            for s in strings {
                v.extend_from_slice(s.as_bytes());
                v.push(0);
            }
            v.push(0);
        }
        v
    }

    /// Type 1: Manufacturer=1, Product=2, Version=3, Serial=`serial_index`, UUID 16바이트
    fn type1(serial_index: u8, strings: &[&str]) -> Vec<u8> {
        let mut formatted = vec![1, 2, 3, serial_index];
        formatted.extend_from_slice(&[0u8; 16]);
        formatted.extend_from_slice(&[6, 0, 0]); // wake-up, sku, family
        structure(TYPE_SYSTEM_INFORMATION, &formatted, strings)
    }

    fn raw(table: &[u8]) -> Vec<u8> {
        let mut v = vec![0, 3, 4, 0];
        v.extend_from_slice(&u32::try_from(table.len()).unwrap().to_le_bytes());
        v.extend_from_slice(table);
        v
    }

    fn sample_table() -> Vec<u8> {
        let mut t = structure(0, &[1, 2, 0xF0, 0xE0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], &["Vendor", "1.0", "01/01/2025"]);
        t.extend(structure(2, &[1, 2, 3, 4, 5], &["Board", "Maker"])); // 문자열 있는 다른 구조
        t.extend(structure(11, &[0], &[])); // 문자열 없는 구조(00 00 만)
        t.extend(type1(4, &["Acme", "Box", "v2", "SN-ABC-123456"]));
        t.extend(structure(TYPE_END_OF_TABLE, &[], &[]));
        t
    }

    #[test]
    fn finds_the_serial_after_other_structures() {
        assert_eq!(serial_from_raw(&raw(&sample_table())).as_deref(), Some(b"SN-ABC-123456".as_slice()));
    }

    #[test]
    fn serial_index_zero_or_out_of_range_or_empty_is_none() {
        assert_eq!(serial_from_raw(&raw(&type1(0, &["A", "B", "C", "S"]))), None);
        assert_eq!(serial_from_raw(&raw(&type1(9, &["A", "B", "C", "S"]))), None);
        assert_eq!(serial_from_raw(&raw(&type1(4, &["A", "B", "C"]))), None);
        // 번호가 가리키는 문자열이 빈 문자열(NUL 만) — 이어지는 문자열이 있어도 "없음"
        assert_eq!(serial_from_raw(&raw(&type1(1, &["", "B", "C", "S"]))), None);
    }

    #[test]
    fn old_length_08h_structure_has_no_serial_slot() {
        // 2.0 판: 서식 영역이 머리 4 + 4바이트(Length 08h) — Serial Number(offset 07h)는 서식 영역의 마지막 바이트
        let t = structure(TYPE_SYSTEM_INFORMATION, &[1, 2, 3, 4], &["A", "B", "C", "SER"]);
        assert_eq!(serial_from_raw(&raw(&t)).as_deref(), Some(b"SER".as_slice()));
        // Length 07h(비정상) — 칸이 없다
        let t = structure(TYPE_SYSTEM_INFORMATION, &[1, 2, 3], &["A", "B", "C", "SER"]);
        assert_eq!(serial_from_raw(&raw(&t)), None);
    }

    #[test]
    fn no_type1_before_end_of_table_is_none() {
        let mut t = structure(0, &[1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], &["V"]);
        t.extend(structure(TYPE_END_OF_TABLE, &[], &[]));
        t.extend(type1(4, &["A", "B", "C", "AFTER-END"])); // 끝 표시 뒤의 것은 보지 않는다
        assert_eq!(serial_from_raw(&raw(&t)), None);
    }

    #[test]
    fn every_truncation_of_a_valid_table_is_handled_without_panic() {
        let full = raw(&sample_table());
        for len in 0..full.len() {
            let _ = serial_from_raw(&full[..len]); // 패닉 없음이 시험
        }
        // 선언 길이가 실제보다 큰 경우·작은 경우
        let mut big = full.clone();
        big[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(serial_from_raw(&big).is_some());
        let mut small = full.clone();
        small[4..8].copy_from_slice(&10u32.to_le_bytes());
        assert_eq!(serial_from_raw(&small), None);
    }

    #[test]
    fn malformed_structures_end_the_walk() {
        // Length 가 머리(4)보다 짧다
        assert_eq!(type1_serial(&[1, 3, 0, 0, 0, 0]), None);
        // 서식 영역이 표 밖으로 나간다
        assert_eq!(type1_serial(&[1, 200, 0, 0, 0, 0]), None);
        // 문자열 집합이 끝나지 않는다(연속 NUL 없음)
        let mut t = type1(4, &["A", "B", "C", "S"]);
        t.truncate(t.len() - 1);
        assert_eq!(type1_serial(&t), None);
        // 아무 바이트도 없다
        assert_eq!(type1_serial(&[]), None);
        assert_eq!(serial_from_raw(&[]), None);
        assert_eq!(serial_from_raw(&[0, 3, 4, 0, 5, 0, 0]), None);
    }

    #[test]
    fn endless_chain_of_empty_structures_stops_at_the_cap() {
        // 4바이트 머리 + 00 00 = 6바이트 구조를 MAX_STRUCTS 보다 많이 이어 붙인다 — 끝나지 않고 None
        let one = structure(200, &[], &[]);
        let table: Vec<u8> = one.iter().copied().cycle().take(one.len() * (MAX_STRUCTS + 10)).collect();
        assert_eq!(type1_serial(&table), None);
    }
}
