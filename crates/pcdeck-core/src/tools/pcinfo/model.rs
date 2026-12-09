//! 이 PC 정보(F-34, R-036)의 값 모양·정규화·가림. **Win32 호출이 없다** — 조회는 [`Probe`] 뒤에 있고 실제 조회기
//! ([`super::SystemProbe`])는 `pcinfo.rs` 에 있다. 시험은 가짜 조회기를 넣어 이 파일의 규칙만 본다(AC-107·108).
//!
//! ## 규칙 (SPEC-R12 §3 불변식 7, §10 M-7·H-1, 03 F-34.2)
//! - 조회기가 준 글자(CPU·GPU 이름, Windows 판 이름·버전, 파일 시스템 이름, 기기 이름, 일련번호)는 모두 **장치·펌웨어·시스템이 정한 글자**라
//!   신뢰하지 않는 표시용 데이터다. [`collect`] 가 `peers::text::normalize_display`(제어·방향·제로폭·태그 글자 제거 → NFC → 공백 정리,
//!   128바이트 상한)를 거친 [`DisplayText`] 로만 [`PcInfo`] 에 담는다 — 정규화를 건너뛸 길이 타입으로 막혀 있다. 지운 글자가 있으면
//!   그 칸(과 전체)에 `altered:true`.
//! - 일련번호 원문은 [`reveal_value`] 의 응답에만 있다. [`get_value`] 는 [`mask_serial`] 결과(앞 2·뒤 2글자만, 나머지 `•`, 4글자 이하는
//!   전부 `•`)만 싣는다.
//! - 발표 모드: [`get_value`] 의 `device_name` = `●●●`, [`reveal_value`] = `LOCAL_REFUSED`("발표 모드에서는 보이지 않습니다").
//! - **어떤 값도 DB·`event_log`·요약·진단 내보내기에 쓰지 않는다**(AC-108) — 이 파일은 DB·로그 타입을 가져오지 않고, `Debug` 출력에는
//!   값이 없다(개수·길이만). 값이 든 [`PcInfo`] 는 버릴 때 글자 칸을 0 으로 덮는다.
//! - 각 조회는 실패해도 그 칸만 `null`(전체 실패로 만들지 않는다).

use crate::error::{CoreError, ErrorCode};
use crate::json::Value;
use crate::peers::text::{DisplayText, normalize_display};
use std::fmt;

/// 장치가 정한 이름의 상한(바이트) — 넘으면 글자 경계에서 자르고 `…`(H-1).
pub const NAME_MAX_BYTES: usize = 128;
/// 가림 글자(일련번호의 가려진 자리).
pub const MASK_CHAR: char = '•';
/// 발표 모드의 기기 이름 자리.
pub const PRESENTATION_DEVICE_NAME: &str = "●●●";
/// 발표 모드에서 일련번호 보이기를 거절할 때의 문구(`LOCAL_REFUSED`).
pub const PRESENTATION_REFUSED: &str = crate::i18n::table::resp_tools::PCINFO_PRESENTATION_REFUSED.ko;
/// Windows 11 의 첫 빌드 번호(10.0.22000 — learn.microsoft.com Windows 11 release information 의 가장 앞 판 22000.x).
pub const WIN11_FIRST_BUILD: u32 = 22_000;
/// 어댑터·드라이브 개수 상한(비정상 조회기가 응답을 부풀리지 못하게).
pub const LIST_MAX: usize = 32;

/// 조회기가 준 GPU 한 개.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawGpu {
    pub name: String,
    pub vram_bytes: Option<u64>,
}

/// 조회기가 준 고정 드라이브 한 개.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawDrive {
    /// 드라이브 문자(`C`)
    pub letter: char,
    pub total_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    pub fs: Option<String>,
}

/// 조회기가 준 Windows 판 정보(레지스트리 `CurrentVersion` 의 값).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawOs {
    pub product_name: Option<String>,
    pub display_version: Option<String>,
    /// `CurrentBuild`(예: 26200)
    pub build: Option<u32>,
    /// `UBR`(업데이트 빌드 개정, 예: 7171)
    pub ubr: Option<u32>,
}

/// 이 PC 의 값을 읽는 곳. 칸마다 독립이라 하나가 `None` 이어도 다른 칸은 그대로 채워진다.
pub trait Probe {
    fn cpu_name(&self) -> Option<String>;
    fn logical_cores(&self) -> Option<u32>;
    /// 물리 메모리 총량(바이트)
    fn memory_total_bytes(&self) -> Option<u64>;
    /// 하드웨어 GPU(소프트웨어 어댑터 제외). 조회 자체가 안 되면 `None`.
    fn gpus(&self) -> Option<Vec<RawGpu>>;
    /// 고정 드라이브만(네트워크·이동식은 열지 않는다)
    fn drives(&self) -> Option<Vec<RawDrive>>;
    fn os(&self) -> Option<RawOs>;
    fn device_name(&self) -> Option<String>;
    /// 일련번호 원문
    fn serial(&self) -> Option<String>;
}

#[derive(Clone, Debug)]
struct Gpu {
    name: DisplayText,
    vram_bytes: Option<u64>,
}

#[derive(Clone, Debug)]
struct Drive {
    letter: char,
    total_bytes: Option<u64>,
    free_bytes: Option<u64>,
    fs: Option<DisplayText>,
}

#[derive(Clone, Debug, Default)]
struct Os {
    edition: Option<DisplayText>,
    build: Option<String>,
    display_version: Option<DisplayText>,
}

/// 정규화를 거친 이 PC 의 값. 필드가 비공개라 [`collect`] 밖에서 만들 수 없다.
pub struct PcInfo {
    cpu_name: Option<DisplayText>,
    logical_cores: Option<u32>,
    memory_bytes: Option<u64>,
    gpus: Vec<Gpu>,
    drives: Vec<Drive>,
    os: Os,
    device_name: Option<DisplayText>,
    serial: Option<DisplayText>,
}

/// 값 없이 개수·존재 여부만(로그·패닉 메시지로 값이 새지 않게).
impl fmt::Debug for PcInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PcInfo")
            .field("cpu", &self.cpu_name.is_some())
            .field("gpus", &self.gpus.len())
            .field("drives", &self.drives.len())
            .field("device_name", &self.device_name.is_some())
            .field("serial", &self.serial.is_some())
            .finish()
    }
}

/// 조회기 글자 → 정규화한 칸. 빈 글자는 `None`. 받은 원문 사본은 지운다.
fn clean(mut raw: String) -> Option<DisplayText> {
    let text = normalize_display(&raw, NAME_MAX_BYTES);
    crate::peers::crypto::wipe_string(&mut raw);
    (!text.is_empty()).then_some(text)
}

fn positive_u32(n: Option<u32>) -> Option<u32> {
    n.filter(|v| *v > 0)
}

fn positive_u64(n: Option<u64>) -> Option<u64> {
    n.filter(|v| *v > 0)
}

/// 이 PC 의 값을 읽어 정규화한다. 어느 칸이 실패해도 그 칸만 비고 나머지는 채워진다.
pub fn collect(probe: &dyn Probe) -> PcInfo {
    let gpus = probe
        .gpus()
        .unwrap_or_default()
        .into_iter()
        .take(LIST_MAX)
        .filter_map(|g| clean(g.name).map(|name| Gpu { name, vram_bytes: g.vram_bytes }))
        .collect();
    let drives = probe
        .drives()
        .unwrap_or_default()
        .into_iter()
        .take(LIST_MAX)
        .filter(|d| d.letter.is_ascii_alphabetic())
        .map(|d| Drive {
            letter: d.letter.to_ascii_uppercase(),
            total_bytes: d.total_bytes,
            free_bytes: d.free_bytes,
            fs: d.fs.and_then(clean),
        })
        .collect();
    PcInfo {
        cpu_name: probe.cpu_name().and_then(clean),
        logical_cores: positive_u32(probe.logical_cores()),
        memory_bytes: positive_u64(probe.memory_total_bytes()),
        gpus,
        drives,
        os: probe.os().map(os_of).unwrap_or_default(),
        device_name: probe.device_name().and_then(clean),
        serial: probe.serial().and_then(clean),
    }
}

fn os_of(raw: RawOs) -> Os {
    Os {
        edition: raw.product_name.map(|name| fix_edition(&name, raw.build)).and_then(clean),
        build: raw.build.map(|b| match raw.ubr {
            Some(u) => format!("{b}.{u}"),
            None => b.to_string(),
        }),
        display_version: raw.display_version.and_then(clean),
    }
}

/// Windows 11 이 `ProductName` 에 "Windows 10 …" 을 적어 두는 알려진 현상을 고친다.
///
/// 근거: Windows 10 과 11 은 주 버전이 같은 10.0 이라(learn.microsoft.com `operating-system-version`) 이름 앞머리만으로는 구별이 안 되고,
/// Windows 11 은 빌드 22000 부터다(learn.microsoft.com Windows 11 release information — 가장 앞 판이 22000.x). 그래서 빌드 번호가
/// [`WIN11_FIRST_BUILD`] 이상인데 이름이 "Windows 10" 으로 시작하면 그 앞머리만 "Windows 11" 로 바꾼다(뒤의 판 이름 — Home·Pro 등 — 은 그대로).
pub fn fix_edition(product_name: &str, build: Option<u32>) -> String {
    const OLD: &str = "Windows 10";
    match build {
        Some(b) if b >= WIN11_FIRST_BUILD && product_name.starts_with(OLD) => format!("Windows 11{}", &product_name[OLD.len()..]),
        _ => product_name.to_owned(),
    }
}

/// 일련번호 가림: 앞 2·뒤 2글자만 두고 나머지는 `•`, 4글자 이하면 전부 `•`(글자 수는 유니코드 글자 기준).
pub fn mask_serial(serial: &str) -> String {
    let chars: Vec<char> = serial.chars().collect();
    let n = chars.len();
    if n <= 4 {
        return std::iter::repeat_n(MASK_CHAR, n).collect();
    }
    let mut out = String::with_capacity(serial.len());
    out.extend(&chars[..2]);
    out.extend(std::iter::repeat_n(MASK_CHAR, n - 4));
    out.extend(&chars[n - 2..]);
    out
}

impl PcInfo {
    /// 지운 글자가 있었는가(어느 칸이든).
    pub fn altered(&self) -> bool {
        let text = |t: &Option<DisplayText>| t.as_ref().is_some_and(DisplayText::altered);
        text(&self.cpu_name)
            || text(&self.device_name)
            || text(&self.serial)
            || text(&self.os.edition)
            || text(&self.os.display_version)
            || self.gpus.iter().any(|g| g.name.altered())
            || self.drives.iter().any(|d| text(&d.fs))
    }
}

fn text_value(t: &Option<DisplayText>) -> Value {
    Value::from(t.as_ref().map(|t| t.as_str().to_owned()))
}

fn altered_of(t: &Option<DisplayText>) -> bool {
    t.as_ref().is_some_and(DisplayText::altered)
}

fn bytes_value(n: Option<u64>) -> Value {
    Value::from(n.map(|v| i64::try_from(v).unwrap_or(i64::MAX)))
}

/// `tools.pcinfo.get` 응답(03 §5.10 IF-09: `{cpu, memory_bytes, gpus[], drives[], os:{edition, build}, device_name, serial_masked}`).
/// 03 에 없는 덧붙임(모두 추가 칸 — 03 이름은 그대로): `cpu.{name, logical_cores}`·`gpus[].{name, vram_bytes}`·`drives[].{letter, total_bytes,
/// free_bytes, fs}` 의 안쪽 모양, `os.display_version`, 칸별·전체 `altered`(H-1).
pub fn get_value(info: &PcInfo, presentation: bool) -> Value {
    let cpu = Value::object([
        ("name", text_value(&info.cpu_name)),
        ("logical_cores", Value::from(info.logical_cores)),
        ("altered", Value::from(altered_of(&info.cpu_name))),
    ]);
    let gpus: Vec<Value> = info
        .gpus
        .iter()
        .map(|g| {
            Value::object([
                ("name", Value::from(g.name.as_str())),
                ("vram_bytes", bytes_value(g.vram_bytes)),
                ("altered", Value::from(g.name.altered())),
            ])
        })
        .collect();
    let drives: Vec<Value> = info
        .drives
        .iter()
        .map(|d| {
            Value::object([
                ("letter", Value::from(format!("{}:", d.letter))),
                ("total_bytes", bytes_value(d.total_bytes)),
                ("free_bytes", bytes_value(d.free_bytes)),
                ("fs", text_value(&d.fs)),
                ("altered", Value::from(altered_of(&d.fs))),
            ])
        })
        .collect();
    let os = Value::object([
        ("edition", text_value(&info.os.edition)),
        ("build", Value::from(info.os.build.clone())),
        ("display_version", text_value(&info.os.display_version)),
        ("altered", Value::from(altered_of(&info.os.edition) || altered_of(&info.os.display_version))),
    ]);
    let device_name = match (&info.device_name, presentation) {
        (Some(_), true) => Value::from(PRESENTATION_DEVICE_NAME),
        (name, _) => text_value(name),
    };
    let serial_masked = Value::from(info.serial.as_ref().map(|s| mask_serial(s.as_str())));
    Value::object([
        ("cpu", cpu),
        ("memory_bytes", bytes_value(info.memory_bytes)),
        ("gpus", Value::from(gpus)),
        ("drives", Value::from(drives)),
        ("os", os),
        ("device_name", device_name),
        ("serial_masked", serial_masked),
        ("altered", Value::from(info.altered())),
    ])
}

/// 발표 모드에서 일련번호 보이기를 거절하는 오류(`LOCAL_REFUSED`). 처리기는 펌웨어를 읽기 **전에** 이것으로 거절한다.
pub fn presentation_refused() -> CoreError {
    CoreError::text(ErrorCode::LocalRefused, crate::i18n::table::resp_tools::PCINFO_PRESENTATION_REFUSED.key)
}

/// `tools.pcinfo.reveal_serial` 응답 `{serial, altered}`(`serial` = 정규화한 원문, 없으면 `null`). 발표 모드면 `LOCAL_REFUSED`.
/// 이 응답은 어디에도 기록하지 않는다(AC-108) — 화면으로 가서 보이는 것이 전부다.
pub fn reveal_value(info: &PcInfo, presentation: bool) -> Result<Value, CoreError> {
    if presentation {
        return Err(presentation_refused());
    }
    Ok(Value::object([("serial", text_value(&info.serial)), ("altered", Value::from(altered_of(&info.serial)))]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        cpu: Option<String>,
        serial: Option<String>,
        name: Option<String>,
        os: Option<RawOs>,
        drives: Option<Vec<RawDrive>>,
    }

    impl Probe for Fake {
        fn cpu_name(&self) -> Option<String> {
            self.cpu.clone()
        }
        fn logical_cores(&self) -> Option<u32> {
            Some(8)
        }
        fn memory_total_bytes(&self) -> Option<u64> {
            Some(16 << 30)
        }
        fn gpus(&self) -> Option<Vec<RawGpu>> {
            None
        }
        fn drives(&self) -> Option<Vec<RawDrive>> {
            self.drives.clone()
        }
        fn os(&self) -> Option<RawOs> {
            self.os.clone()
        }
        fn device_name(&self) -> Option<String> {
            self.name.clone()
        }
        fn serial(&self) -> Option<String> {
            self.serial.clone()
        }
    }

    #[test]
    fn serial_mask_rules() {
        assert_eq!(mask_serial(""), "");
        assert_eq!(mask_serial("AB12"), "••••");
        assert_eq!(mask_serial("ABC"), "•••");
        assert_eq!(mask_serial("ABCDE"), "AB•DE");
        assert_eq!(mask_serial("ABCD1234WXYZ"), "AB••••••••YZ");
        // 글자 수는 유니코드 글자 기준(바이트가 아님)
        assert_eq!(mask_serial("가나다라마"), "가나•라마");
    }

    #[test]
    fn edition_fix_applies_only_from_build_22000_and_only_to_the_prefix() {
        assert_eq!(fix_edition("Windows 10 Home", Some(26200)), "Windows 11 Home");
        assert_eq!(fix_edition("Windows 10 Pro", Some(22000)), "Windows 11 Pro");
        assert_eq!(fix_edition("Windows 10 Pro", Some(21999)), "Windows 10 Pro");
        assert_eq!(fix_edition("Windows 10 Pro", None), "Windows 10 Pro");
        assert_eq!(fix_edition("Windows 11 Home", Some(26200)), "Windows 11 Home");
        assert_eq!(fix_edition("Windows Server 2025 Standard", Some(26100)), "Windows Server 2025 Standard");
        // 이름 가운데의 "Windows 10" 은 건드리지 않는다
        assert_eq!(fix_edition("Foo Windows 10", Some(26200)), "Foo Windows 10");
    }

    #[test]
    fn os_build_joins_the_revision_and_each_field_is_independent() {
        let probe = Fake {
            os: Some(RawOs {
                product_name: Some("Windows 10 Home".into()),
                display_version: Some("25H2".into()),
                build: Some(26200),
                ubr: Some(7171),
            }),
            ..Fake::default()
        };
        let v = get_value(&collect(&probe), false);
        let os = v.get("os").unwrap();
        assert_eq!(os.get("edition").and_then(Value::as_str), Some("Windows 11 Home"));
        assert_eq!(os.get("build").and_then(Value::as_str), Some("26200.7171"));
        assert_eq!(os.get("display_version").and_then(Value::as_str), Some("25H2"));
        // 판 정보가 통째로 실패해도 다른 칸은 그대로
        let none = get_value(&collect(&Fake { cpu: Some("CPU".into()), ..Fake::default() }), false);
        assert!(none.get("os").unwrap().get("edition").unwrap().is_null());
        assert!(none.get("os").unwrap().get("build").unwrap().is_null());
        assert_eq!(none.get("cpu").unwrap().get("name").and_then(Value::as_str), Some("CPU"));
        assert_eq!(none.get("memory_bytes").and_then(Value::as_i64), Some(16 << 30));
    }

    #[test]
    fn device_chosen_text_is_normalized_and_marked_altered() {
        let probe = Fake {
            cpu: Some("Fake\u{202E}CPU\u{200B} 9000\u{7}  ".into()),
            serial: Some("S\u{202E}N\u{200B}12345".into()),
            ..Fake::default()
        };
        let info = collect(&probe);
        assert!(info.altered());
        let v = get_value(&info, false);
        let cpu = v.get("cpu").unwrap();
        assert_eq!(cpu.get("name").and_then(Value::as_str), Some("FakeCPU 9000"));
        assert_eq!(cpu.get("altered").and_then(Value::as_bool), Some(true));
        assert_eq!(v.get("altered").and_then(Value::as_bool), Some(true));
        assert_eq!(v.get("serial_masked").and_then(Value::as_str), Some("SN•••45"));
    }

    #[test]
    fn long_names_are_cut_with_an_ellipsis_within_the_cap() {
        let long = "가".repeat(100); // 300 바이트
        let info = collect(&Fake { cpu: Some(long), ..Fake::default() });
        let v = get_value(&info, false);
        let name = v.get("cpu").unwrap().get("name").and_then(Value::as_str).unwrap().to_owned();
        assert!(name.len() <= NAME_MAX_BYTES, "{}", name.len());
        assert!(name.ends_with('…'));
        // 자른 것은 "지운 글자" 가 아니다
        assert_eq!(v.get("altered").and_then(Value::as_bool), Some(false));
    }

    #[test]
    fn presentation_masks_the_device_name_and_refuses_reveal() {
        let info = collect(&Fake { name: Some("TOMS-PC".into()), serial: Some("SER12345".into()), ..Fake::default() });
        assert_eq!(get_value(&info, false).get("device_name").and_then(Value::as_str), Some("TOMS-PC"));
        let masked = get_value(&info, true);
        assert_eq!(masked.get("device_name").and_then(Value::as_str), Some(PRESENTATION_DEVICE_NAME));
        assert!(!crate::json::to_string(&masked).contains("TOMS-PC"));
        let err = reveal_value(&info, true).unwrap_err();
        assert_eq!(err.code, ErrorCode::LocalRefused);
        assert_eq!(err.message_ko, PRESENTATION_REFUSED);
        let ok = reveal_value(&info, false).unwrap();
        assert_eq!(ok.get("serial").and_then(Value::as_str), Some("SER12345"));
        // 이름이 원래 없으면 발표 모드에서도 null(가릴 값이 없다)
        let empty = collect(&Fake::default());
        assert!(get_value(&empty, true).get("device_name").unwrap().is_null());
    }

    #[test]
    fn drives_are_labelled_and_lists_are_capped() {
        let drives: Vec<RawDrive> = (0..100)
            .map(|i| RawDrive {
                letter: if i == 0 { 'c' } else { 'D' },
                total_bytes: Some(100),
                free_bytes: Some(40),
                fs: Some("NTFS".into()),
            })
            .collect();
        let v = get_value(&collect(&Fake { drives: Some(drives), ..Fake::default() }), false);
        let list = v.get("drives").and_then(|d| if let Value::Array(a) = d { Some(a) } else { None }).unwrap();
        assert_eq!(list.len(), LIST_MAX);
        assert_eq!(list[0].get("letter").and_then(Value::as_str), Some("C:"));
        assert_eq!(list[0].get("fs").and_then(Value::as_str), Some("NTFS"));
    }

    #[test]
    fn debug_output_has_no_values() {
        let info = collect(&Fake { name: Some("SECRET-PC".into()), serial: Some("SECRETSERIAL".into()), ..Fake::default() });
        let shown = format!("{info:?}");
        assert!(!shown.contains("SECRET"), "{shown}");
    }
}
