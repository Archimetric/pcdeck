//! 설치기 화면 문구 표 (SPEC-R13 D-5 · R-035) — 키 → 한국어·영어 한 줄. **이 파일이 `tools/check_hardcoded_text.py` 의 `TABLE_FILES`
//! 표 파일이다**(설치기는 앱·코어 크레이트에 기대지 않으므로 코어 표를 쓰지 않고 자기 표를 둔다).
//!
//! 한국어 열 = 03 §2.4 "설치기·제거 화면" 표의 글자 그대로(그 줄은 이 파일과 같은 커밋에서 고친다 — 아래 시험 `korean_matches_03`
//! 이 03 의 그 절과 대조한다. 03 에 아직 없는 새 줄은 `NOT_IN_03_YET`). 영어 열 = 새로 쓴 문장. 위험·되돌릴 수 없음 문구("바뀐 것은 없습니다"·
//! "아무것도 지우지 않았습니다"·"지우지 않습니다" 등)는 영어도 같은 세기로 쓴다(F-36.5).
//!
//! 쓰는 법: `text::TITLE_INSTALL.get()` — 지금 언어([`crate::lang::current`])의 글자. `{이름}` 자리는 `.fill(&[("이름", 값)])`
//! (자주 쓰는 것은 아래 함수). 언어는 `main` 이 시작할 때 한 번 정한다.

use crate::lang::{self, Lang};

/// 표의 한 줄.
#[derive(Clone, Copy, Debug)]
pub struct Msg {
    /// 문구 키(`setup.…`) — 시험이 형식·중복을 본다(화면 코드는 상수 이름으로 부른다)
    #[cfg_attr(not(test), allow(dead_code))]
    pub key: &'static str,
    pub ko: &'static str,
    pub en: &'static str,
}

impl Msg {
    /// 지금 언어의 글자.
    pub fn get(&self) -> &'static str {
        self.in_lang(lang::current())
    }

    pub fn in_lang(&self, l: Lang) -> &'static str {
        match l {
            Lang::Ko => self.ko,
            Lang::En => self.en,
        }
    }

    /// `{이름}` 자리를 채운 지금 언어의 글자(값 안의 `{` 는 다시 풀지 않는다 — 앞에서부터 한 번씩만).
    pub fn fill(&self, params: &[(&str, &str)]) -> String {
        fill_in(self.get(), params)
    }
}

fn fill_in(template: &str, params: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                let name = &after[..close];
                match params.iter().find(|(k, _)| *k == name) {
                    Some((_, v)) => out.push_str(v),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[close + 1..];
            }
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// 한 줄씩 `이름 = 키, 한국어, English;` — 상수 하나와 전체 목록 `ALL` 이 같은 곳에서 나온다(빠진 번역 = 컴파일 오류).
macro_rules! messages {
    ($($id:ident = $key:literal, $ko:literal, $en:literal;)*) => {
        $(pub const $id: Msg = Msg { key: $key, ko: $ko, en: $en };)*
        /// 표의 모든 줄(시험이 키·빈 글자·자리 표시자를 훑는다).
        #[cfg(test)]
        pub const ALL: &[Msg] = &[$($id),*];
    };
}

messages! {
    // ---- 창 제목·머리
    TITLE_INSTALL = "setup.title.install", "pcdeck 설치", "Install pcdeck";
    TITLE_UPDATE = "setup.title.update", "pcdeck 업데이트", "Update pcdeck";
    TITLE_UNINSTALL = "setup.title.uninstall", "pcdeck 제거", "Uninstall pcdeck";
    VERSION_LINE = "setup.version", "버전 {v}", "Version {v}";

    // ---- 설치 확인 화면
    LOCATION_LABEL = "setup.location.label", "설치 위치 (사용자 단위 — 바꿀 수 없음)", "Install location (per user — cannot be changed)";
    STATUS_LABEL = "setup.status.label", "상태", "Status";
    STATUS_FRESH = "setup.status.fresh", "이 PC 에 처음 설치합니다.", "pcdeck will be installed on this PC for the first time.";
    STATUS_REINSTALL = "setup.status.reinstall", "다시 설치(같은 버전 {v})", "Reinstall (same version {v})";
    STATUS_UPDATE = "setup.status.update", "업데이트(높은 버전) {old} → {new} — 내 데이터는 그대로입니다.", "Update (newer version) {old} → {new} — your data stays as it is.";
    STATUS_DOWNGRADE = "setup.status.downgrade", "이미 더 높은 버전({old})이 있습니다 — 설치하지 않음", "A newer version ({old}) is already installed — nothing will be installed";
    CHECK_AUTOSTART = "setup.check.autostart", "Windows 에 로그인하면 pcdeck 시작", "Start pcdeck when I sign in to Windows";
    UNSIGNED_NOTE = "setup.note.unsigned", "서명 없는 프로그램이라 처음 실행할 때 Windows 경고가 뜰 수 있습니다", "This program is not code-signed, so Windows may show a warning the first time you run it";
    DOCS_LINK = "setup.docs.link", "면책·개인정보·이용 조건 읽기", "Read the disclaimer, privacy notice and terms of use";
    DOCS_TITLE = "setup.docs.title", "면책·개인정보·이용 조건", "Disclaimer, privacy notice and terms of use";
    // 설치 폴더 LICENSE.txt 의 머리 안내(화면에는 나오지 않는 파일 글) — 주소(URL)·계정 이름은 넣지 않는다(공개 주소는 제품 소유자 결정 대기: 정하면 이 키와 코어 표 `host.docs_license_source` 두 키를 함께 고친다 — 시험 `license_note_matches_the_core_table` 이 대조)
    LICENSE_NOTE = "setup.license.note", "pcdeck 은 GNU General Public License 버전 3 으로 공개된 자유 소프트웨어입니다. 소스 코드는 pcdeck 공개 저장소에 있습니다(이 프로그램을 받은 내려받기 화면에 주소가 있습니다). 아래는 라이선스 원문입니다.", "pcdeck is free software released under the GNU General Public License version 3. The source code is in the pcdeck public repository (its address is on the download page where you got this program). The full license text follows.";

    // ---- 단추
    BTN_INSTALL = "setup.btn.install", "설치", "Install";
    BTN_CANCEL = "setup.btn.cancel", "취소", "Cancel";
    BTN_CLOSE = "setup.btn.close", "닫기", "Close";
    BTN_START = "setup.btn.start", "pcdeck 시작", "Start pcdeck";
    BTN_UNINSTALL = "setup.btn.uninstall", "제거", "Uninstall";

    // ---- 진행
    WORK_CLOSING = "setup.work.closing", "실행 중인 pcdeck 을 닫는 중…", "Closing the running pcdeck…";
    WORK_INSTALL = "setup.work.install", "설치하는 중…", "Installing…";
    WORK_UNINSTALL = "setup.work.uninstall", "제거하는 중…", "Uninstalling…";
    WORK_CLEANUP = "setup.work.cleanup", "Claude 설정에서 pcdeck 항목을 빼는 중…", "Removing the pcdeck entries from the Claude settings…";
    WORK_UPDATE = "setup.work.update", "새 버전({v})을 설치하는 중…", "Installing the new version ({v})…";

    // ---- 설치 끝
    DONE_INSTALL = "setup.done.install", "설치를 마쳤습니다.", "Installation complete.";
    WARN_SHORTCUT = "setup.warn.shortcut", "시작 메뉴 바로 가기를 만들지 못했습니다(다른 프로그램의 같은 이름 바로 가기가 있거나 쓰기 실패).", "Could not create the Start menu shortcut (a shortcut with the same name from another program exists, or writing failed).";
    WARN_AUTOSTART = "setup.warn.autostart", "자동 시작을 등록하지 못했습니다.", "Could not set pcdeck to start with Windows.";
    WARN_PENDING_OLD = "setup.warn.pending_old", "사용 중이던 이전 파일 일부는 다음 설치·제거 때 정리합니다.", "Some old files that were in use will be cleaned up at the next install or uninstall.";

    // ---- 실패 (종료 코드 2·3·4)
    ERR_CLOSE_APP = "setup.err.close_app", "pcdeck 을 닫지 못했습니다 — 트레이 메뉴의 [종료] 로 닫은 뒤 다시 시도", "Could not close pcdeck — close it with [Quit] in the tray menu, then try again";
    ERR_RENAME = "setup.err.rename", "파일을 바꾸지 못했습니다 — Claude Code 를 닫은 뒤 다시 시도하세요. 바뀐 것은 없습니다.", "Could not replace the files — close Claude Code and try again. Nothing was changed.";
    ERR_INSTALL = "setup.err.install", "설치하지 못했습니다. 바뀐 것은 없습니다.", "Could not install pcdeck. Nothing was changed.";
    ERR_NO_PAYLOAD = "setup.err.no_payload", "이 설치기에는 설치할 파일이 들어 있지 않습니다(개발 빌드).", "This installer does not contain the files to install (development build).";
    ERR_TOKEN = "setup.err.token", "관리자 권한으로 실행하지 마세요 — 일반 실행으로 다시 여세요.", "Do not run this as administrator — open it again with a normal run.";
    ERR_BUSY = "setup.err.busy", "다른 pcdeck 설치기가 이미 실행 중입니다.", "Another pcdeck installer is already running.";
    ERR_LOG_HINT = "setup.err.log_hint", "자세한 이유는 임시 폴더의 pcdeck-setup-<시각>.log 에 있습니다.", "The details are in pcdeck-setup-<time>.log in the temp folder.";
    // 업데이트(`/update`) 실패 뒤 설치돼 있던 앱을 다시 띄웠을 때 실패 화면 끝에 한 줄(R-045)
    UPDATE_RESTARTED = "setup.update.restarted", "설치돼 있던 pcdeck 을 다시 시작했습니다.", "The pcdeck that was already installed has been started again.";

    // ---- 제거 (SPEC-R6 §2.4)
    UNINSTALL_CONFIRM = "setup.uninstall.confirm", "pcdeck 을 제거합니다. 내 데이터(설정·기록)와 격리 보관함은 지우지 않습니다. Claude Code 설정에서 pcdeck 이 넣은 훅 항목을 뺍니다.", "pcdeck will be uninstalled. It does not delete your data (settings and history) or the quarantine vault. The hook entries that pcdeck added to the Claude Code settings are removed.";
    ERR_CLEANUP = "setup.err.cleanup", "Claude 설정에서 pcdeck 항목을 빼지 못해 제거를 멈췄습니다 — Claude Code 를 닫고 다시 시도하거나, pcdeck 대시보드 Claude 탭에서 [연결 해제] 뒤 다시 제거하세요.", "Uninstall stopped because the pcdeck entries could not be removed from the Claude settings — close Claude Code and try again, or choose [Disconnect] on the Claude tab of the pcdeck dashboard and then uninstall again.";
    ERR_MANIFEST = "setup.err.manifest", "설치 목록을 확인하지 못해 제거를 멈췄습니다 — 아무것도 지우지 않았습니다.", "Uninstall stopped because the install list could not be verified — nothing was deleted.";
    ERR_NOT_INSTALLED = "setup.err.not_installed", "pcdeck 이 설치돼 있지 않습니다.", "pcdeck is not installed.";
    ERR_APP_CHANGED = "setup.err.app_changed", "설치 폴더의 pcdeck.exe 가 설치 목록과 달라 실행하지 않았습니다.", "pcdeck.exe in the install folder differs from the install list, so it was not run.";
    ERR_UNINSTALL = "setup.err.uninstall", "제거를 끝내지 못했습니다.", "Could not finish uninstalling.";
    DONE_UNINSTALL = "setup.done.uninstall", "pcdeck 을 제거했습니다.", "pcdeck has been uninstalled.";
    LEFT_FILES = "setup.left_files", "지우지 않은 파일 {n}개: {names} — 설치한 뒤 바뀌었거나 사용 중인 파일입니다. 설치 폴더에서 직접 확인하세요.", "Files not deleted ({n}): {names} — they were changed after installation or are in use. Check them in the install folder yourself.";
    DATA_LABEL = "setup.data.label", "내 데이터 폴더", "Your data folder";
    QUARANTINE_LABEL = "setup.quarantine.label", "격리 보관함", "Quarantine vault";
    QUARANTINE_UNSET = "setup.quarantine.unset", "정한 위치 없음", "No location chosen";
    QUARANTINE_UNKNOWN = "setup.quarantine.unknown", "설정을 읽지 못함 — pcdeck 설정의 저장공간 탭에서 정한 폴더", "Could not read the setting — the folder chosen on the Storage tab of the pcdeck settings";
    RESTORE_NOTE = "setup.note.restore", "보관함의 파일은 pcdeck 을 다시 설치하면 복원할 수 있습니다.", "Files in the vault can be restored by installing pcdeck again.";
    SECRET_NOTE = "setup.note.secret", "이 폴더에는 연결한 기기 열쇠와 캘린더 주소(암호화)도 남아 있습니다. PC 를 넘기기 전에는 제거 전에 기기 연결을 해제하고 폴더를 직접 지우세요.", "This folder also still holds the keys of your connected devices and the calendar address (encrypted). Before you hand over this PC, disconnect your devices before uninstalling and delete the folder yourself.";
}

/// 03 §2.4 표에 아직 없는 줄(이번 Task 가 더한 문서 링크). 03 에 줄을 더하면 여기서 뺀다 — `korean_matches_03` 이 이 목록 밖 전부를 대조한다.
#[cfg(test)]
const NOT_IN_03_YET: &[&str] = &[]; // 2026-12-08 CTO: 03 §2.4 에 문서 링크 줄을 더함 — 비움

/// 한국어가 03 §2.4 와 일부러 다른 줄 — (키, 이유). 03 을 고치면 이 목록에서 뺀다(그러면 `korean_matches_03` 이 다시 글자를 대조한다).
#[cfg(test)]
const KO_DIFFERS_FROM_03: &[(&str, &str)] = &[
    // 2026-12-08 CTO: 03 §2.4 를 트레이 실제 문구 '[종료]' 로 고침 — 비움(이제 setup.err.close_app 도 글자 대조 대상)
];

// ---- 값이 들어가는 줄 (기존 호출 모양 그대로)

pub fn version_line(v: &str) -> String {
    VERSION_LINE.fill(&[("v", v)])
}

pub fn status_reinstall(v: &str) -> String {
    STATUS_REINSTALL.fill(&[("v", v)])
}

pub fn status_update(old: &str, new: &str) -> String {
    STATUS_UPDATE.fill(&[("old", old), ("new", new)])
}

pub fn status_downgrade(old: &str) -> String {
    STATUS_DOWNGRADE.fill(&[("old", old)])
}

pub fn work_update(v: &str) -> String {
    WORK_UPDATE.fill(&[("v", v)])
}

pub fn left_files(n: usize, names: &str) -> String {
    LEFT_FILES.fill(&[("n", &n.to_string()), ("names", names)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeSet, HashSet};

    fn has_hangul(s: &str) -> bool {
        s.chars().any(|c| matches!(c, '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' | '\u{AC00}'..='\u{D7A3}'))
    }

    fn placeholders(s: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut rest = s;
        while let Some(open) = rest.find('{') {
            let after = &rest[open + 1..];
            let close = after.find('}').expect("닫는 중괄호가 없다");
            out.insert(after[..close].to_owned());
            rest = &after[close + 1..];
        }
        assert!(!rest.contains('}'), "짝 안 맞는 닫는 중괄호: {s}");
        out
    }

    /// 키 형식·중복 없음, 두 언어 모두 비어 있지 않음, 자리 표시자 `{이름}` 집합이 두 언어에서 같음.
    #[test]
    fn keys_and_both_languages_complete() {
        let mut seen = HashSet::new();
        for m in ALL {
            assert!(m.key.starts_with("setup.") && m.key.len() <= 80, "{}", m.key);
            assert!(m.key.chars().all(|c| matches!(c, 'a'..='z' | '0'..='9' | '_' | '.')), "{}", m.key);
            assert!(seen.insert(m.key), "키가 두 번: {}", m.key);
            assert!(!m.ko.trim().is_empty(), "{} 한국어가 비었다", m.key);
            assert!(!m.en.trim().is_empty(), "{} 영어가 비었다", m.key);
            assert_eq!(placeholders(m.ko), placeholders(m.en), "{} 자리 표시자가 다르다", m.key);
            assert!(!m.en.contains('"') && !m.ko.contains('"'), "{} 큰따옴표", m.key);
        }
        assert_eq!(ALL.len(), 51,"문구 줄 수 — 줄을 더하거나 뺐으면 이 숫자와 보고를 함께 고친다");
    }

    /// 영어 열에는 한글이 없다(번역 빠짐 = 한국어를 그대로 둔 것을 잡는다). 한국어 열에는 한글이 있다(자리 표시자·고유 이름뿐인 줄 제외).
    #[test]
    fn english_has_no_hangul() {
        for m in ALL {
            assert!(!has_hangul(m.en), "{} 영어에 한글: {}", m.key, m.en);
            assert!(has_hangul(m.ko), "{} 한국어에 한글이 없다: {}", m.key, m.ko);
        }
    }

    /// 지금 언어를 따라 글자가 바뀐다 + 값 채우기.
    #[test]
    fn get_follows_language_and_fill_works() {
        // 프로세스 전역 언어를 바꾸므로 자물쇠를 잡는다(화면 그리기 시험도 같은 자물쇠 — `lang::test_lock`).
        let _g = lang::test_lock();
        lang::set_current(Lang::En);
        assert_eq!(TITLE_INSTALL.get(), "Install pcdeck");
        assert_eq!(status_update("0.1.0", "0.2.0"), "Update (newer version) 0.1.0 → 0.2.0 — your data stays as it is.");
        assert_eq!(left_files(2, "a, b"), "Files not deleted (2): a, b — they were changed after installation or are in use. Check them in the install folder yourself.");
        lang::set_current(Lang::Ko);
        assert_eq!(TITLE_INSTALL.get(), "pcdeck 설치");
        assert_eq!(version_line("1.2.3"), "버전 1.2.3");
        assert_eq!(left_files(1, "x"), "지우지 않은 파일 1개: x — 설치한 뒤 바뀌었거나 사용 중인 파일입니다. 설치 폴더에서 직접 확인하세요.");
        lang::set_current(Lang::Ko);
    }

    #[test]
    fn fill_leaves_unknown_and_unbalanced_braces_alone() {
        assert_eq!(fill_in("a {x} b {y}", &[("x", "1")]), "a 1 b {y}");
        assert_eq!(fill_in("a { b", &[]), "a { b");
        assert_eq!(fill_in("{x}", &[("x", "{y}")]), "{y}", "값 안의 중괄호는 다시 풀지 않는다");
        assert_eq!(fill_in("한글 {x}…", &[("x", "값")]), "한글 값…");
    }

    /// 위험·되돌릴 수 없음·지우지 않음 문구는 영어도 약해지지 않는다(F-36.5): 같은 뜻의 강한 낱말이 영어에 있다.
    #[test]
    fn english_keeps_risk_wording_strong() {
        let must = [
            ("setup.err.rename", "Nothing was changed"),
            ("setup.err.install", "Nothing was changed"),
            ("setup.err.manifest", "nothing was deleted"),
            ("setup.uninstall.confirm", "does not delete"),
            ("setup.left_files", "Files not deleted"),
            ("setup.status.downgrade", "nothing will be installed"),
            ("setup.note.secret", "delete the folder yourself"),
            ("setup.err.token", "Do not run this as administrator"),
        ];
        for (key, word) in must {
            let m = ALL.iter().find(|m| m.key == key).unwrap_or_else(|| panic!("{key} 없음"));
            assert!(m.en.contains(word), "{key}: 영어에 '{word}' 가 없다 — {}", m.en);
        }
    }

    /// R-045: `LICENSE.txt` 머리 안내는 앱 문서 화면의 라이선스 머리 안내(코어 문구 표 `host.docs_license_source`)와 두 언어 모두 글자까지
    /// 같다 — 설치기는 코어에 기대지 않으므로 코어 표 파일을 글로 읽어 대조한다.
    #[test]
    fn license_note_matches_the_core_table() {
        const CORE: &str = include_str!("../../pcdeck-core/src/i18n/table/resp_dashboard.rs");
        let at = CORE.find("\"host.docs_license_source\",").expect("코어 표에 키가 있다");
        let row = &CORE[at..];
        let row = &row[..row.find("),").expect("줄 끝")];
        let quoted: Vec<&str> = row.split('"').skip(1).step_by(2).collect();
        assert_eq!(quoted, ["host.docs_license_source", LICENSE_NOTE.ko, LICENSE_NOTE.en]);
    }

    /// 03 §2.4 의 그 절을 읽어, 한국어 열이 글자 그대로 들어 있는지 본다(`{이름}` 자리는 그 앞뒤 조각을 따로).
    #[test]
    fn korean_matches_03() {
        // 문서 없이도 되는 검사 — 공개 소스 트리(내부 설계 문서 폴더 없음)에서도 먼저 돈다
        for (key, tray_word) in KO_DIFFERS_FROM_03 {
            let m = ALL.iter().find(|m| m.key == *key).unwrap();
            assert!(m.ko.contains(tray_word), "{key}: 한국어에 {tray_word} 가 있어야 한다");
        }
        let Some(doc) = crate::design_docs::read("docs/plan/03-features.md") else { return };
        let start = doc.find("### 2.4 설치기·제거 화면").expect("03 §2.4 절");
        let rest = &doc[start..];
        let end = rest[4..].find("\n---").map_or(rest.len(), |i| i + 4);
        let section = &rest[..end];
        let mut checked = 0;
        for m in ALL.iter().filter(|m| !NOT_IN_03_YET.contains(&m.key) && !KO_DIFFERS_FROM_03.iter().any(|(k, _)| *k == m.key)) {
            for piece in m.ko.split(['{', '}']).enumerate().filter(|(i, _)| i % 2 == 0).map(|(_, p)| p.trim()) {
                if piece.is_empty() {
                    continue;
                }
                assert!(section.contains(piece), "{} — 03 §2.4 에 없는 조각 {piece:?} (글자가 03 과 달라졌다)", m.key);
                checked += 1;
            }
        }
        assert!(checked > 50, "대조한 조각 {checked}");
        // 예외 줄: 우리 한국어는 지금 트레이 문구를 쓰고, 03 에는 아직 옛 낱말이 있다(03 이 고쳐지면 이 단언이 깨져 예외를 빼게 한다)
        for (key, _) in KO_DIFFERS_FROM_03 {
            assert!(section.contains("[끝내기]"), "03 §2.4 가 고쳐졌다 — KO_DIFFERS_FROM_03 에서 {key} 를 뺀다");
        }
        for key in NOT_IN_03_YET {
            let m = ALL.iter().find(|m| m.key == *key).unwrap();
            assert!(!section.contains(m.ko), "{key} 가 03 에 들어갔다 — NOT_IN_03_YET 에서 뺀다");
        }
    }
}
