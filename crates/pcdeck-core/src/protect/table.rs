//! 보호 이름 상수 — 03 §3.3.1 표(유일한 원본)와 F-02.2 시스템 보호 목록을 **이 파일 한 곳**에 옮긴다.
//!
//! 이름 비교는 대소문자 무시다(03 §3.3.1). 표가 바뀌면 이 파일만 고친다 — `tests/protect_table.rs`
//! 가 03 표를 읽어 이 상수와 글자 단위로 대조하므로, 한쪽만 고치면 시험이 실패한다.

/// ⓐ 이름 범주 (03 §3.3.1 "범주" 칸).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NameCategory {
    ClaudeCode,
    Node,
    TerminalShell,
    VideoMeeting,
    Recording,
}

impl NameCategory {
    /// 03 표의 범주 칸 글자 그대로(한국어 — 03 대조 시험).
    pub fn label(self) -> &'static str {
        self.label_in(crate::i18n::Lang::Ko)
    }

    /// 범주 칸 — 그 언어로(화면 표시). "Claude Code"·"Node" 는 제품 이름이라 두 언어 같다.
    pub fn label_in(self, lang: crate::i18n::Lang) -> &'static str {
        use crate::i18n::table::resp_protect as p;
        match self {
            NameCategory::ClaudeCode => "Claude Code",
            NameCategory::Node => "Node",
            NameCategory::TerminalShell => p::CAT_TERMINAL.get(lang),
            NameCategory::VideoMeeting => p::CAT_MEETING.get(lang),
            NameCategory::Recording => p::CAT_RECORDING.get(lang),
        }
    }

    /// F-18.10 "화상회의·녹화 범주 프로그램" 인가.
    pub fn is_meeting_or_recording(self) -> bool {
        matches!(self, NameCategory::VideoMeeting | NameCategory::Recording)
    }
}

/// 03 §3.3.1 ⓐ 이름 행 — 표의 행 순서·이름 순서 그대로.
pub const WORK_LINK_NAMES: &[(NameCategory, &[&str])] = &[
    (NameCategory::ClaudeCode, &["claude.exe"]),
    (NameCategory::Node, &["node.exe"]),
    (
        NameCategory::TerminalShell,
        &[
            "WindowsTerminal.exe",
            "OpenConsole.exe",
            "conhost.exe",
            "cmd.exe",
            "powershell.exe",
            "pwsh.exe",
            "wsl.exe",
            "wslhost.exe",
            "bash.exe",
            "ssh.exe",
        ],
    ),
    (NameCategory::VideoMeeting, &["Zoom.exe", "CptHost.exe", "ms-teams.exe", "Teams.exe", "CiscoCollabHost.exe"]),
    (NameCategory::Recording, &["obs64.exe", "obs32.exe", "bdcam.exe"]),
];

/// 03 §3.3.1 ⓑ 행동 행의 범주 칸 — 판정 갈래와 1:1 ([`super::ProtectReason`] 의
/// `MicOrCamera`·`AudioCapture`·`AudioPlayback`). 시험이 03 표와 대조한다.
pub const BEHAVIOR_ROWS: &[&str] = &[BEHAVIOR_TEXTS[0].ko, BEHAVIOR_TEXTS[1].ko, BEHAVIOR_TEXTS[2].ko];

/// [`BEHAVIOR_ROWS`] 의 문구 표 줄(`resp_protect.rs` — 화면은 지금 언어로).
pub const BEHAVIOR_TEXTS: [crate::i18n::Text; 3] = {
    use crate::i18n::table::resp_protect as p;
    [p::BEHAVIOR_MIC_CAMERA, p::BEHAVIOR_CAPTURE, p::BEHAVIOR_PLAYBACK]
};

/// F-02.2 의 시스템 보호 목록 중 03 이 이름으로 적은 6개 (문서 순서 그대로).
pub const SYSTEM_NAMES_F022: &[&str] =
    &["explorer.exe", "dwm.exe", "winlogon.exe", "csrss.exe", "services.exe", "lsass.exe"];

/// F-02.2 "보안 프로그램" — **03 에 이름이 없어** 여기서 정한 후보(Windows 기본 보안 = Microsoft
/// Defender·Windows 보안 앱). 대개 SYSTEM 소유라 일반 사용자는 어차피 열 수 없다(판정 실패 → 보호).
/// 다른 보안 제품 이름은 03 에 행이 생기면 더한다(R2-T1 보고).
pub const SECURITY_NAMES: &[&str] = &[
    "MsMpEng.exe",
    "NisSrv.exe",
    "MpDefenderCoreService.exe",
    "SecurityHealthService.exe",
    "SecurityHealthSystray.exe",
];

/// 비교용 정규화: 앞뒤 공백 제거 + 소문자.
pub fn normalize(name: &str) -> String {
    name.trim().to_lowercase()
}

/// ⓐ 이름이면 그 범주.
pub fn work_link_category(exe_name: &str) -> Option<NameCategory> {
    let n = normalize(exe_name);
    WORK_LINK_NAMES
        .iter()
        .find(|(_, names)| names.iter().any(|x| normalize(x) == n))
        .map(|(c, _)| *c)
}

/// F-02.2 시스템·보안 프로그램 이름인가.
pub fn is_system_name(exe_name: &str) -> bool {
    let n = normalize(exe_name);
    SYSTEM_NAMES_F022.iter().chain(SECURITY_NAMES.iter()).any(|x| normalize(x) == n)
}

/// ⓐ 이름 전부 (시험·화면 목록용, 표 순서).
pub fn all_work_link_names() -> impl Iterator<Item = (NameCategory, &'static str)> {
    WORK_LINK_NAMES.iter().flat_map(|(c, names)| names.iter().map(move |n| (*c, *n)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_insensitive_lookup() {
        assert_eq!(work_link_category("CLAUDE.EXE"), Some(NameCategory::ClaudeCode));
        assert_eq!(work_link_category("windowsterminal.exe"), Some(NameCategory::TerminalShell));
        assert_eq!(work_link_category(" zoom.exe "), Some(NameCategory::VideoMeeting));
        assert_eq!(work_link_category("chrome.exe"), None, "브라우저는 표에 없다(03 브라우저 주의)");
        assert!(is_system_name("Explorer.EXE"));
        assert!(is_system_name("msmpeng.exe"));
        assert!(!is_system_name("node.exe"));
    }

    #[test]
    fn no_duplicate_names() {
        let mut all: Vec<String> = all_work_link_names().map(|(_, n)| normalize(n)).collect();
        all.extend(SYSTEM_NAMES_F022.iter().chain(SECURITY_NAMES.iter()).map(|n| normalize(n)));
        let before = all.len();
        all.sort();
        all.dedup();
        assert_eq!(before, all.len(), "같은 이름이 두 번 들어 있음");
    }
}
