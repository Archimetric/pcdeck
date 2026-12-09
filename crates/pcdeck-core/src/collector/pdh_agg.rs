//! PDH 인스턴스 배열을 한 숫자로 줄이는 규칙 — OS 호출 없는 순수 함수 (시험 가능).
//!
//! 근거 (S-10 행 20·21, 2026-11-06):
//! - GPU: 작업 관리자는 "가장 바쁜 엔진 하나" 를 GPU 사용률로 쓴다. 인스턴스 이름
//!   `pid_<pid>_luid_<luid>_phys_<n>_eng_<m>_engtype_<종류>` 에서 `_luid_` 뒤가 **엔진**이고, 같은
//!   엔진의 프로세스별 값을 합친 뒤 엔진들 중 최댓값을 쓴다(전체 단순 합은 100 을 넘을 수 있다).
//! - 디스크 큐: `PhysicalDisk` 인스턴스 이름은 `<디스크번호> <드라이브 문자들>`(예 `0 C:`)이다.
//!   시스템 드라이브 문자가 들어 있는 인스턴스를 고른다.
//! - 네트워크: 가상 어댑터(VPN·터널·Hyper-V·루프백)를 합산하면 같은 트래픽이 이중으로 잡힌다.
//!   물리 어댑터만 합산한다.

use std::collections::BTreeMap;

pub type Items = [(String, f64)];

fn finite_nonneg(v: f64) -> bool {
    v.is_finite() && v >= 0.0
}

/// GPU 사용률 0~100: 엔진별 합의 최댓값. 엔진을 식별할 수 있는 인스턴스가 하나도 없으면 `None`.
pub fn gpu_busiest_engine_percent(items: &Items) -> Option<f64> {
    let mut per_engine: BTreeMap<&str, f64> = BTreeMap::new();
    for (name, value) in items {
        if !finite_nonneg(*value) {
            continue;
        }
        if let Some((_, engine)) = name.split_once("_luid_") {
            *per_engine.entry(engine).or_insert(0.0) += *value;
        }
    }
    per_engine.values().copied().reduce(f64::max).map(|v| v.clamp(0.0, 100.0))
}

/// 시스템 드라이브(`letter`)가 들어 있는 `PhysicalDisk` 인스턴스의 큐 길이. 여럿이면 최댓값.
/// 맞는 인스턴스가 없으면 `None` (`_Total` 로 대신하지 않는다 — 다른 디스크가 섞인 값이다).
pub fn disk_queue_for_drive(items: &Items, letter: char) -> Option<f64> {
    let want = format!("{}:", letter.to_ascii_uppercase());
    items
        .iter()
        .filter(|(name, v)| finite_nonneg(*v) && name.split_whitespace().any(|t| t.eq_ignore_ascii_case(&want)))
        .map(|(_, v)| *v)
        .reduce(f64::max)
}

/// 가상·터널 어댑터로 보이는 이름 표지 (소문자로 비교).
const VIRTUAL_MARKERS: &[&str] = &[
    "loopback",
    "isatap",
    "teredo",
    "6to4",
    "pseudo",
    "tunnel",
    "tailscale",
    "wintun",
    "wireguard",
    "zerotier",
    "tap-windows",
    "vpn",
    "hyper-v",
    "vethernet",
    "vmware",
    "virtualbox",
    "wsl",
    "virtual",
    "wan miniport",
    "bluetooth",
    "kernel debug",
];

pub fn looks_virtual(instance: &str) -> bool {
    let lower = instance.to_lowercase();
    VIRTUAL_MARKERS.iter().any(|m| lower.contains(m))
}

/// 어댑터 설명(`MIB_IF_ROW2.Description`)을 PDH 인스턴스 이름 모양으로: `(`→`[`, `)`→`]`,
/// `#`·`/`·`\`→`_`. 소문자로 맞춰 비교에 쓴다.
pub fn pdh_sanitize(description: &str) -> String {
    description
        .chars()
        .map(|c| match c {
            '(' => '[',
            ')' => ']',
            '#' | '/' | '\\' => '_',
            other => other,
        })
        .collect::<String>()
        .to_lowercase()
}

/// 합산할 네트워크 인스턴스를 고른다.
/// - `hardware`(`pdh_sanitize` 된 물리 어댑터 이름)가 있고 PDH 이름과 하나라도 맞으면 → 맞는 것
///   (거기에 터널 표지가 붙은 것은 뺀다).
/// - 없거나 하나도 안 맞으면(이름 변환이 어긋난 경우 포함) → 이름 표지로만 가상 어댑터를 거른다.
pub fn physical_network_instances<'a>(names: &'a [String], hardware: &[String]) -> Vec<&'a str> {
    if !hardware.is_empty() {
        let matched: Vec<&str> = names
            .iter()
            .map(String::as_str)
            .filter(|n| hardware.iter().any(|h| h == &n.to_lowercase()) && !looks_virtual(n))
            .collect();
        if !matched.is_empty() {
            return matched;
        }
    }
    names.iter().map(String::as_str).filter(|n| !looks_virtual(n)).collect()
}

/// 선택된 인스턴스의 합 (바이트/초, 반올림). 선택된 인스턴스가 없으면 `None`.
pub fn network_total(items: &Items, chosen: &[&str]) -> Option<i64> {
    if chosen.is_empty() {
        return None;
    }
    let mut sum = 0.0;
    let mut any = false;
    for (name, value) in items {
        if finite_nonneg(*value) && chosen.iter().any(|c| c == name) {
            sum += *value;
            any = true;
        }
    }
    if !any {
        return None;
    }
    // f64 -> i64 변환은 포화한다(상한 초과는 i64::MAX). 음수는 위에서 걸러졌다.
    Some(sum.round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(v: &[(&str, f64)]) -> Vec<(String, f64)> {
        v.iter().map(|(n, x)| ((*n).to_owned(), *x)).collect()
    }

    #[test]
    fn gpu_takes_busiest_engine_not_total() {
        let v = items(&[
            ("pid_100_luid_0x0_0xA_phys_0_eng_0_engtype_3D", 30.0),
            ("pid_200_luid_0x0_0xA_phys_0_eng_0_engtype_3D", 25.0), // 같은 엔진: 합 55
            ("pid_100_luid_0x0_0xA_phys_0_eng_1_engtype_Copy", 40.0),
            ("pid_300_luid_0x0_0xB_phys_0_eng_0_engtype_3D", 20.0), // 다른 어댑터
        ]);
        assert_eq!(gpu_busiest_engine_percent(&v), Some(55.0));
    }

    #[test]
    fn gpu_clamps_over_100_and_ignores_garbage() {
        let v = items(&[
            ("pid_1_luid_0x0_0xA_phys_0_eng_0_engtype_3D", 70.0),
            ("pid_2_luid_0x0_0xA_phys_0_eng_0_engtype_3D", 70.0),
            ("pid_3_luid_0x0_0xA_phys_0_eng_1_engtype_3D", f64::NAN),
            ("pid_4_luid_0x0_0xA_phys_0_eng_1_engtype_3D", -5.0),
            ("no_engine_here", 99.0),
        ]);
        assert_eq!(gpu_busiest_engine_percent(&v), Some(100.0));
    }

    #[test]
    fn gpu_with_no_engine_instances_is_none() {
        assert_eq!(gpu_busiest_engine_percent(&[]), None);
        assert_eq!(gpu_busiest_engine_percent(&items(&[("junk", 5.0)])), None);
    }

    #[test]
    fn gpu_idle_is_zero_not_none() {
        let v = items(&[("pid_1_luid_0x0_0xA_phys_0_eng_0_engtype_3D", 0.0)]);
        assert_eq!(gpu_busiest_engine_percent(&v), Some(0.0));
    }

    #[test]
    fn disk_queue_picks_system_drive_instance() {
        let v = items(&[("0 C:", 0.25), ("1 D:", 3.0), ("2 G:", 1.0), ("_Total", 4.25)]);
        assert_eq!(disk_queue_for_drive(&v, 'C'), Some(0.25));
        assert_eq!(disk_queue_for_drive(&v, 'c'), Some(0.25));
        assert_eq!(disk_queue_for_drive(&v, 'D'), Some(3.0));
    }

    #[test]
    fn disk_queue_handles_multi_letter_and_missing() {
        let v = items(&[("0 C: E:", 2.0), ("1 F:", 7.0), ("2", 9.0)]);
        assert_eq!(disk_queue_for_drive(&v, 'E'), Some(2.0));
        assert_eq!(disk_queue_for_drive(&v, 'Z'), None); // _Total 로 대신하지 않는다
        assert_eq!(disk_queue_for_drive(&[], 'C'), None);
        // "C:" 가 다른 단어의 일부인 경우는 맞지 않는다
        assert_eq!(disk_queue_for_drive(&items(&[("0 ABC:", 1.0)]), 'C'), None);
    }

    #[test]
    fn virtual_markers() {
        for n in ["Tailscale Tunnel", "Hyper-V Virtual Ethernet Adapter", "TAP-Windows Adapter V9", "Microsoft Wi-Fi Direct Virtual Adapter", "isatap.{ABC}", "WAN Miniport (IP)", "Bluetooth Device (Personal Area Network)"] {
            assert!(looks_virtual(n), "{n}");
        }
        for n in ["Intel[R] Wi-Fi 6 AX201 160MHz", "Realtek PCIe GbE Family Controller", "Realtek USB FE Family Controller", "한글 어댑터"] {
            assert!(!looks_virtual(n), "{n}");
        }
    }

    #[test]
    fn sanitize_matches_pdh_naming() {
        assert_eq!(pdh_sanitize("Intel(R) Wi-Fi 6 AX201 160MHz"), "intel[r] wi-fi 6 ax201 160mhz");
        assert_eq!(pdh_sanitize("Realtek USB FE Family Controller #2"), "realtek usb fe family controller _2");
        assert_eq!(pdh_sanitize("A/B\\C"), "a_b_c");
    }

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn network_prefers_hardware_list() {
        let all = names(&["Intel[R] Wi-Fi 6 AX201 160MHz", "Acme Secure Link", "Realtek PCIe GbE Family Controller"]);
        let hw = names(&["intel[r] wi-fi 6 ax201 160mhz", "realtek pcie gbe family controller"]);
        let chosen = physical_network_instances(&all, &hw);
        // "Acme Secure Link" 는 이름 표지로는 못 거르지만 하드웨어 목록에 없어 빠진다
        assert_eq!(chosen, vec!["Intel[R] Wi-Fi 6 AX201 160MHz", "Realtek PCIe GbE Family Controller"]);
    }

    #[test]
    fn network_falls_back_to_name_markers() {
        let all = names(&["Intel[R] Wi-Fi", "Tailscale Tunnel", "Hyper-V Virtual Ethernet Adapter"]);
        assert_eq!(physical_network_instances(&all, &[]), vec!["Intel[R] Wi-Fi"]);
        // 하드웨어 목록이 있어도 하나도 안 맞으면(이름 변환 어긋남) 이름 표지로
        let hw = names(&["something else"]);
        assert_eq!(physical_network_instances(&all, &hw), vec!["Intel[R] Wi-Fi"]);
    }

    #[test]
    fn network_hardware_match_still_drops_tunnel_markers() {
        let all = names(&["Acme VPN Adapter", "Real NIC"]);
        let hw = names(&["acme vpn adapter", "real nic"]);
        assert_eq!(physical_network_instances(&all, &hw), vec!["Real NIC"]);
    }

    #[test]
    fn network_total_sums_chosen_only() {
        let v = items(&[("A", 1000.4), ("B", 2000.4), ("Tailscale Tunnel", 99999.0)]);
        assert_eq!(network_total(&v, &["A", "B"]), Some(3001));
        assert_eq!(network_total(&v, &[]), None);
        assert_eq!(network_total(&v, &["not-there"]), None);
        // 0 은 "측정했더니 0" 이다
        assert_eq!(network_total(&items(&[("A", 0.0)]), &["A"]), Some(0));
    }
}
