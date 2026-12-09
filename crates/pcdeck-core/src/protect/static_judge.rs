//! 정적 보호 판정 (SPEC-R12 §10 M-5 · 불변식 2 · 03 F-24.13 · §3.3.1) — **실행 중이 아닌 대상**(시작 항목·예약 작업)의 보호 판정.
//!
//! 기존 [`super::judge`] 는 실행 중인 프로세스(PID·생성 시각·부모 관계·행동)를 본다. 시작 항목·예약 작업은 대개 실행 중이 아니므로 이
//! 파일은 **명령줄·경로에서 뽑은 후보 이름**만 본다. 갈래는 둘뿐이다: §3.3.1 ⓐ 이름([`super::table::WORK_LINK_NAMES`] — 새 목록 없음)과
//! pcdeck 자신. 행동(ⓑ)·관계 갈래는 실행 중 프로세스에만 해당해 여기서는 보지 않는다.
//!
//! ## 후보 만들기 (M-5 문안)
//! ① 명령줄을 펼친 뒤(`ExpandEnvironmentStringsW` — 부르는 쪽이 한다) `CommandLineToArgvW` 로 나눈 **모든 토큰** 중 `.exe` 로 끝나는 것
//! ② 첫 토큰이 따옴표 없는 공백 경로면 `CreateProcess` 가 해석하는 순서대로 왼쪽부터 늘려 가는 접두 후보(확장자가 없으면 `.exe` 를 붙인 것도)
//! ③ 바로 가기는 `IShellLinkW::GetPath(SLGP_RAWPATH)` 대상 + `GetArguments` 인자를 같은 규칙으로([`shortcut_candidates`]) ④ 예약 작업은
//! **모든** `Exec` 동작의 `Path`·`Arguments`(T2 가 [`command_line_candidates`] 를 동작마다 부르고 결과를 합친다).
//! 덧붙여 첫 토큰은 확장자와 관계없이 늘 후보이고(확장자가 없으면 `.exe` 를 붙인 것도 — `cmd /c …` → `cmd.exe`), 토큰 안의 마지막 `=` 뒤
//! 조각도 후보다(`--processStart=Teams.exe` 꼴). 후보가 많아지는 쪽(과잉 보호)으로만 틀린다.
//!
//! ## R12-T8 보강 (구현 보안 검토 R12I-M3)
//! - `.exe` 외에 셸·스크립트 실행기가 해석하는 확장자([`SCRIPT_EXTS`] — `.cmd .bat .com .ps1 .vbs .js .wsf .lnk .msc .cpl .scr` 등)로 끝나는
//!   토큰도 후보이고, 그 **줄기**(확장자를 뗀 이름)를 ⓐ 이름과 대조한다(`%APPDATA%\npm\claude.cmd` → `claude` → Claude Code).
//!   `.cmd`·`.bat` 은 실제로 `cmd.exe` 가 돌므로 ⓐ 터미널·셸로도 본다(M-5 "셸 실행기도 잠금").
//! - 실행기([`RUNNER_NAMES`] — `rundll32`·`mshta`·`wscript`·`cscript`·`regsvr32`)의 인자 토큰도 후보(줄기 대조).
//! - 짧은 이름(8.3, 조각에 `~숫자`)은 [`judge_static_resolving`] 이 뒷단의 `GetLongPathNameW`(고정 드라이브만)로 펼친 경로를 더해 본다 —
//!   펼치지 못하면 보호. 바로 가기의 대상이 다시 `.lnk` 면 한 단계 더 따라가는 것은 부르는 쪽(시작 프로그램 열거) 몫이다(최대 2단계).
//!
//! ## 판정
//! 후보 중 하나라도 ⓐ 이름(파일 이름, 대소문자 무시)이거나 pcdeck 자신(파일 이름이 `pcdeck.exe`·지금 실행 파일 이름이거나 전체 경로가 지금
//! 실행 파일 경로와 같음)이면 **보호**. 후보 0(명령줄을 나눌 수 없음·바로 가기를 읽을 수 없음·`ComHandler` 같은 Exec 아닌 동작 — 부르는
//! 쪽이 후보를 만들지 못해 빈 목록을 넘긴다)이면 **보호**(§3.3.1 '판정 실패 = 보호'). `cmd.exe`·`powershell.exe` 같은 셸 실행기는 ⓐ
//! 터미널·셸 이름이라 그 항목은 잠긴다(화면 이유 '터미널·셸로 시작하는 항목').
//!
//! ## 공식 문서 (learn.microsoft.com, 2026-11-30 대조)
//! - `CommandLineToArgvW`(shellapi.h): 빈 문자열이면 지금 실행 파일 경로를 돌려준다 → 빈 줄은 부르기 전에 걸러 낸다. 앞에 공백이 있으면 첫
//!   인자가 빈 문자열이 된다 → 앞 공백을 지우고 부른다. 결과 배열은 `LocalFree` 한 번으로 푼다. 2n 역슬래시 + 따옴표 = n 역슬래시 + 따옴표
//!   모드 바꿈, 2n+1 = n 역슬래시 + 따옴표 글자. 직접 다시 짜지 않고 그 함수를 그대로 부른다(규칙을 옮겨 적다 틀리지 않게).
//! - `CreateProcessW`: 응용 프로그램 이름이 NULL 이면 명령줄의 첫 공백 구분 토큰이 모듈 이름이고, 따옴표 없는 공백 경로
//!   `c:\program files\sub dir\program name` 은 `c:\program.exe` → `c:\program files\sub.exe` → … 순서로 해석된다. 확장자가 없으면 `.exe`
//!   를 붙인다.

use super::table::{self, NameCategory};

/// pcdeck 자신의 실행 파일 이름(설치본). 지금 실행 파일 이름도 함께 본다([`judge_static_with`]).
pub const SELF_EXE_NAMES: &[&str] = &["pcdeck.exe"];

/// 정적 보호 이유.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaticReason {
    /// §3.3.1 ⓐ 이름 — 그 범주
    BuiltinName(NameCategory),
    /// pcdeck 자신(F-24.13 끝 문장)
    SelfProgram,
    /// 후보를 만들지 못함 → 보호 쪽
    JudgementFailed,
}

impl StaticReason {
    /// 화면·응답용 코드(영어 소문자, 값이 바뀌지 않는다). 범주별로 나눠 화면이 이유를 고른다.
    pub fn code(self) -> &'static str {
        match self {
            StaticReason::BuiltinName(NameCategory::ClaudeCode) => "protected_claude_code",
            StaticReason::BuiltinName(NameCategory::Node) => "protected_node",
            StaticReason::BuiltinName(NameCategory::TerminalShell) => "protected_terminal_shell",
            StaticReason::BuiltinName(NameCategory::VideoMeeting) => "protected_video_meeting",
            StaticReason::BuiltinName(NameCategory::Recording) => "protected_recording",
            StaticReason::SelfProgram => "protected_self",
            StaticReason::JudgementFailed => "protected_judgement_failed",
        }
    }

    /// 모든 코드(시험·문구 표 대조용).
    pub const ALL_CODES: [&'static str; 7] = [
        "protected_claude_code",
        "protected_node",
        "protected_terminal_shell",
        "protected_video_meeting",
        "protected_recording",
        "protected_self",
        "protected_judgement_failed",
    ];
}

/// 정적 판정 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaticVerdict {
    /// 보호 대상이 아님(끄기·켜기를 막지 않는다)
    Cleared,
    /// 보호 — 변경 요청은 `PROTECTED_TARGET`·변경 0
    Protected(StaticReason),
}

impl StaticVerdict {
    pub fn is_protected(self) -> bool {
        matches!(self, StaticVerdict::Protected(_))
    }

    pub fn reason(self) -> Option<StaticReason> {
        match self {
            StaticVerdict::Cleared => None,
            StaticVerdict::Protected(r) => Some(r),
        }
    }
}

/// 셸·스크립트 실행기가 해석하는 파일 확장자(소문자, 점 없음) — 이 파일 이름에서 확장자를 뗀 **줄기**도 ⓐ 이름과 대조한다(`claude.cmd` →
/// `claude`, `zoom.lnk` → `zoom`). 토큰이 이 확장자로 끝나면 `.exe` 처럼 후보가 된다(R12-T8 · 구현 검토 R12I-M3).
pub const SCRIPT_EXTS: &[&str] = &["cmd", "bat", "com", "ps1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "lnk", "url", "pif", "msc", "cpl", "scr", "hta"];

/// `cmd.exe` 가 해석하는 확장자 — 그 항목을 시작하면 실제로 도는 프로세스는 `cmd.exe`(ⓐ 터미널·셸 이름)다. M-5 "셸 실행기도 잠금".
pub const CMD_EXTS: &[&str] = &["cmd", "bat"];

/// 인자로 받은 파일·DLL 을 실행하는 실행기 — 그 인자 토큰도(확장자와 관계없이) 후보다(줄기도 대조).
pub const RUNNER_NAMES: &[&str] = &["rundll32.exe", "mshta.exe", "wscript.exe", "cscript.exe", "regsvr32.exe"];

/// 정적 판정(M-5 시그니처). pcdeck 자신은 지금 실행 파일 경로(`std::env::current_exe`)로 본다 — 못 구하면 이름(`pcdeck.exe`)만 본다.
/// 짧은 이름(8.3) 후보는 펼칠 수단이 없으므로 보호(판정 실패) — 펼치려면 [`judge_static_resolving`].
pub fn judge_static(candidates: &[String]) -> StaticVerdict {
    let me = std::env::current_exe().ok().map(|p| p.to_string_lossy().into_owned());
    judge_static_with(candidates, me.as_deref())
}

/// [`judge_static`] 와 같고 pcdeck 자신의 경로를 인자로 받는다(시험·가짜 뒷단). 짧은 이름 후보 = 보호.
pub fn judge_static_with(candidates: &[String], self_exe: Option<&str>) -> StaticVerdict {
    judge_static_resolving(candidates, self_exe, &|_| None)
}

/// 파일 이름의 확장자(소문자, 점 없음). 없으면 `None`.
pub fn extension(name: &str) -> Option<String> {
    let n = file_name(name);
    match n.rfind('.') {
        None | Some(0) => None,
        Some(i) => Some(n[i + 1..].to_ascii_lowercase()),
    }
}

/// 파일 이름에서 확장자를 뗀 줄기(확장자가 없으면 이름 그대로).
pub fn stem(name: &str) -> &str {
    let n = file_name(name);
    match n.rfind('.') {
        None | Some(0) => n,
        Some(i) => &n[..i],
    }
}

/// 경로 조각 하나라도 짧은 이름(8.3 — `~` 뒤 숫자) 꼴인가. 공식 문서: 짧은 이름이 늘 `~` 를 담는 것은 아니다(그 경우는 잡지 못한다 — 한계).
pub fn has_short_name(path: &str) -> bool {
    path.split(['\\', '/']).any(|part| part.as_bytes().windows(2).any(|w| w[0] == b'~' && w[1].is_ascii_digit()))
}

/// 후보 하나(정리된 경로)의 ⓐ 범주: 파일 이름 그대로 → 스크립트 확장자면 줄기 + `.exe` → `.cmd`·`.bat` 면 `cmd.exe`.
fn category_of(path: &str) -> Option<NameCategory> {
    let name = table::normalize(file_name(path));
    if let Some(c) = table::work_link_category(&name) {
        return Some(c);
    }
    let ext = extension(path)?;
    if SCRIPT_EXTS.contains(&ext.as_str())
        && let Some(c) = table::work_link_category(&format!("{}.exe", stem(path)))
    {
        return Some(c);
    }
    if CMD_EXTS.contains(&ext.as_str()) {
        return table::work_link_category("cmd.exe");
    }
    None
}

/// [`judge_static_with`] + 짧은 이름 펼치기(R12-T8 · 구현 검토 R12I-M3). `long_path` = 고정 드라이브 경로만 `GetLongPathNameW` 로 펼치는
/// 함수(뒷단 — 네트워크·이동식은 `None`). 짧은 이름 후보를 펼치지 못하면 **보호**(판정 실패), 펼친 경로도 같은 규칙으로 본다.
pub fn judge_static_resolving(candidates: &[String], self_exe: Option<&str>, long_path: &dyn Fn(&str) -> Option<String>) -> StaticVerdict {
    let self_path = self_exe.map(normalize_path);
    let self_name = self_exe.map(|p| table::normalize(file_name(p)));
    let mut seen = 0usize;
    let mut builtin: Option<NameCategory> = None;
    let mut expanded: Vec<String> = Vec::new();
    for c in candidates {
        let path = c.trim().trim_matches('"').trim();
        if path.is_empty() {
            continue;
        }
        if has_short_name(path) {
            match long_path(path) {
                Some(long) if !long.trim().is_empty() => expanded.push(long),
                _ => return StaticVerdict::Protected(StaticReason::JudgementFailed),
            }
        }
        expanded.push(path.to_owned());
    }
    for path in &expanded {
        let path = path.trim().trim_matches('"').trim();
        if path.is_empty() {
            continue;
        }
        seen += 1;
        let name = table::normalize(file_name(path));
        let stem_exe = table::normalize(&format!("{}.exe", stem(path)));
        let is_self = SELF_EXE_NAMES.iter().any(|n| table::normalize(n) == name)
            || self_name.as_deref().is_some_and(|s| !s.is_empty() && s == name)
            || self_path.as_deref().is_some_and(|s| !s.is_empty() && s == normalize_path(path))
            || (extension(path).is_some_and(|e| SCRIPT_EXTS.contains(&e.as_str())) && SELF_EXE_NAMES.iter().any(|n| table::normalize(n) == stem_exe));
        if is_self {
            return StaticVerdict::Protected(StaticReason::SelfProgram);
        }
        if builtin.is_none() {
            builtin = category_of(path);
        }
    }
    if seen == 0 {
        return StaticVerdict::Protected(StaticReason::JudgementFailed);
    }
    match builtin {
        Some(c) => StaticVerdict::Protected(StaticReason::BuiltinName(c)),
        None => StaticVerdict::Cleared,
    }
}

/// `GetLongPathNameW` — 짧은 이름(8.3)을 긴 이름으로(learn.microsoft.com 2026-11-30 R12-T8 대조: 성공 = NUL 뺀 글자 수, 버퍼가 작으면 NUL 포함
/// 필요한 크기, 실패(파일 없음 등) 0. 긴 이름이 없으면 받은 글자를 그대로 복사하며 성공. SMB 경로도 지원한다 → **부르는 쪽이 고정
/// 드라이브 경로만 넘긴다**(M-9 — 네트워크 시도 0)). 실패 `None`.
pub fn long_path_name(path: &str) -> Option<String> {
    let p = path.trim().trim_matches('"');
    if p.is_empty() || p.contains('\0') {
        return None;
    }
    let wide: Vec<u16> = p.encode_utf16().chain(std::iter::once(0)).collect();
    let mut buf = vec![0u16; 1024];
    for _ in 0..2 {
        // SAFETY: NUL 로 끝나는 UTF-16 경로와 길이를 함께 넘기는 출력 버퍼(감싼 함수가 슬라이스 길이를 cchBuffer 로 넘긴다).
        let n = unsafe { windows::Win32::Storage::FileSystem::GetLongPathNameW(windows::core::PCWSTR(wide.as_ptr()), Some(&mut buf)) } as usize;
        if n == 0 {
            return None;
        }
        if n < buf.len() {
            return String::from_utf16(&buf[..n]).ok();
        }
        if n > 32_768 {
            return None;
        }
        buf.resize(n, 0);
    }
    None
}

/// 경로의 마지막 조각(파일 이름). 구분자는 `\`·`/`.
pub fn file_name(path: &str) -> &str {
    let p = path.trim().trim_matches('"');
    p.rsplit(['\\', '/']).next().unwrap_or(p)
}

/// 확장자가 없는 파일 이름인가(마지막 `.` 이 없거나 이름 맨 앞뿐). 끝이 `.` 이면 확장자가 있는 것으로 본다(CreateProcess: 붙이지 않음).
pub fn lacks_extension(name: &str) -> bool {
    match name.rfind('.') {
        None => true,
        Some(0) => true,
        Some(_) => false,
    }
}

fn ends_with_exe(name: &str) -> bool {
    name.len() >= 4 && name.is_char_boundary(name.len() - 4) && name[name.len() - 4..].eq_ignore_ascii_case(".exe")
}

/// 비교용 경로: 앞뒤 공백·따옴표 제거, `/` → `\`, `\\?\` 접두 제거, 소문자.
fn normalize_path(p: &str) -> String {
    let t = p.trim().trim_matches('"').replace('/', "\\");
    let t = t.strip_prefix(r"\\?\").unwrap_or(&t).to_owned();
    t.to_lowercase()
}

/// `CommandLineToArgvW` 로 나눈 토큰. 앞 공백은 지우고 부른다(문서: 앞 공백이 있으면 첫 인자가 빈 문자열). 빈 줄·NUL 포함·실패면 `None`.
pub fn split_command_line(line: &str) -> Option<Vec<String>> {
    let line = line.trim_start();
    if line.trim().is_empty() || line.contains('\0') {
        return None;
    }
    let wide: Vec<u16> = line.encode_utf16().chain(std::iter::once(0)).collect();
    let mut n: i32 = 0;
    // SAFETY: NUL 로 끝나는 UTF-16 한 줄과 개수 출력 변수. 빈 줄은 위에서 걸렀다(빈 줄이면 지금 실행 파일 경로를 돌려준다 — 문서).
    let argv = unsafe { windows::Win32::UI::Shell::CommandLineToArgvW(windows::core::PCWSTR(wide.as_ptr()), &mut n) };
    if argv.is_null() {
        return None;
    }
    let mut out = Vec::new();
    let count = usize::try_from(n).unwrap_or(0);
    for i in 0..count {
        // SAFETY: 함수가 돌려준 배열은 n 개의 NUL 로 끝나는 문자열 포인터를 담는다(문서). 풀기 전에 복사한다.
        let s = unsafe { (*argv.add(i)).to_string() };
        match s {
            Ok(s) => out.push(s),
            Err(_) => {
                out.clear();
                break;
            }
        }
    }
    // SAFETY: 문서 — "To free the memory, use a single call to the LocalFree function." 배열 하나를 한 번만 푼다.
    unsafe {
        let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(argv.cast())));
    }
    if out.is_empty() { None } else { Some(out) }
}

/// `.exe` 이거나 스크립트 확장자([`SCRIPT_EXTS`])로 끝나는 이름인가.
fn is_program_like(name: &str) -> bool {
    ends_with_exe(name) || extension(name).is_some_and(|e| SCRIPT_EXTS.contains(&e.as_str()))
}

fn push_token_candidates(out: &mut Vec<String>, token: &str) {
    let name = file_name(token);
    if is_program_like(name) {
        out.push(token.to_owned());
    }
    if let Some((_, tail)) = token.rsplit_once('=')
        && is_program_like(file_name(tail))
    {
        out.push(tail.to_owned());
    }
}

/// 실행기([`RUNNER_NAMES`])의 인자 토큰: 그 토큰, `,` 앞 조각(`rundll32 x.dll,Entry`), 그리고 확장자와 관계없이 줄기 + `.exe`(줄기 대조).
fn push_runner_arg(out: &mut Vec<String>, token: &str) {
    let t = token.trim();
    if t.is_empty() {
        return;
    }
    out.push(t.to_owned());
    let head = t.split(',').next().unwrap_or(t).trim();
    if !head.is_empty() {
        if head != t {
            out.push(head.to_owned());
        }
        let s = stem(head);
        if !s.is_empty() {
            out.push(format!("{s}.exe"));
        }
    }
}

/// 프로그램이 실행기인가(파일 이름, 확장자가 없으면 `.exe` 를 붙여 본다).
fn is_runner(program: &str) -> bool {
    let name = table::normalize(file_name(program));
    let name = if lacks_extension(&name) { format!("{name}.exe") } else { name };
    RUNNER_NAMES.iter().any(|r| table::normalize(r) == name)
}

fn push_program(out: &mut Vec<String>, program: &str) {
    let p = program.trim();
    if p.is_empty() {
        return;
    }
    out.push(p.to_owned());
    if lacks_extension(file_name(p)) {
        out.push(format!("{p}.exe"));
    }
}

/// 이미 펼친 명령줄 → 후보(M-5 ①②). 나눌 수 없으면 `None`(부르는 쪽은 빈 후보로 판정 → 보호).
pub fn command_line_candidates(expanded: &str) -> Option<Vec<String>> {
    let line = expanded.trim();
    let tokens = split_command_line(line)?;
    let mut out = Vec::new();
    push_program(&mut out, &tokens[0]);
    for t in &tokens {
        push_token_candidates(&mut out, t);
    }
    // 실행기(rundll32·mshta·wscript·cscript·regsvr32)는 인자도 후보(R12-T8 · R12I-M3)
    if is_runner(&tokens[0]) {
        for t in tokens.iter().skip(1) {
            push_runner_arg(&mut out, t);
        }
    }
    // ② 따옴표 없는 첫 토큰 — CreateProcess 의 왼쪽부터 늘려 가는 해석 순서(공백마다 끊은 접두 + 줄 전체)
    if !line.starts_with('"') {
        for (i, ch) in line.char_indices() {
            if ch == ' ' || ch == '\t' {
                push_program(&mut out, &line[..i]);
            }
        }
        push_program(&mut out, line);
    }
    Some(out)
}

/// 바로 가기(M-5 ③): 펼친 대상 경로 + 펼친 인자. 대상이 비면 `None`(보호).
pub fn shortcut_candidates(expanded_target: &str, expanded_args: &str) -> Option<Vec<String>> {
    let target = expanded_target.trim().trim_matches('"').trim();
    if target.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    push_program(&mut out, target);
    if !expanded_args.trim().is_empty() {
        // 인자만 나누려고 앞에 자리 토큰을 둔다(CommandLineToArgvW 는 첫 인자를 프로그램 이름 규칙으로 읽는다)
        let tokens = split_command_line(&format!("x {expanded_args}"))?;
        let runner = is_runner(target);
        for t in tokens.iter().skip(1) {
            push_token_candidates(&mut out, t);
            if runner {
                push_runner_arg(&mut out, t);
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn split_follows_the_documented_rules() {
        assert_eq!(split_command_line(r#""C:\Program Files\A\a.exe" -x "y z""#).unwrap(), s(&[r"C:\Program Files\A\a.exe", "-x", "y z"]));
        assert_eq!(split_command_line(r#"a.exe \\"q\" b"#).unwrap(), s(&["a.exe", r#"\q" b"#]));
        assert_eq!(split_command_line("   lead.exe  x  ").unwrap(), s(&["lead.exe", "x"]), "앞 공백을 지우고 부른다");
        assert!(split_command_line("").is_none() && split_command_line("   ").is_none() && split_command_line("a\0b").is_none());
    }

    #[test]
    fn unquoted_space_path_yields_createprocess_prefixes() {
        let c = command_line_candidates(r"C:\Program Files\Zoom\bin\Zoom.exe --autostart").unwrap();
        assert!(c.iter().any(|x| x == r"C:\Program.exe"));
        assert!(c.iter().any(|x| x == r"C:\Program Files\Zoom\bin\Zoom.exe"));
        assert!(judge_static_with(&c, None) == StaticVerdict::Protected(StaticReason::BuiltinName(NameCategory::VideoMeeting)));
    }

    #[test]
    fn launchers_and_shells_are_caught() {
        let teams = command_line_candidates(r#""C:\U\AppData\Local\Microsoft\Teams\Update.exe" --processStart "Teams.exe""#).unwrap();
        assert!(judge_static_with(&teams, None).is_protected());
        let eq = command_line_candidates(r"C:\x\Update.exe --processStart=ms-teams.exe").unwrap();
        assert!(judge_static_with(&eq, None).is_protected());
        let cmd = command_line_candidates("cmd /c start x").unwrap();
        assert_eq!(judge_static_with(&cmd, None), StaticVerdict::Protected(StaticReason::BuiltinName(NameCategory::TerminalShell)));
        let ps = command_line_candidates(r"C:\Windows\System32\WindowsPowerShell\v1.0\POWERSHELL.EXE -w hidden").unwrap();
        assert!(judge_static_with(&ps, None).is_protected());
    }

    #[test]
    fn ordinary_programs_are_cleared() {
        let c = command_line_candidates(r#""C:\Program Files\Vendor\tray.exe" /background"#).unwrap();
        assert_eq!(judge_static_with(&c, None), StaticVerdict::Cleared);
        let sc = shortcut_candidates(r"C:\Tools\notes.exe", "--min").unwrap();
        assert_eq!(judge_static_with(&sc, None), StaticVerdict::Cleared);
    }

    #[test]
    fn shortcut_target_and_arguments_are_both_seen() {
        assert!(judge_static_with(&shortcut_candidates(r"C:\nvm\node.exe", "server.js").unwrap(), None).is_protected());
        assert!(judge_static_with(&shortcut_candidates(r"C:\x\launcher.exe", r#"--run "C:\a b\claude.exe""#).unwrap(), None).is_protected());
        assert!(shortcut_candidates("  ", "x").is_none());
    }

    #[test]
    fn nothing_to_judge_is_protected() {
        assert_eq!(judge_static_with(&[], None), StaticVerdict::Protected(StaticReason::JudgementFailed));
        assert_eq!(judge_static_with(&s(&["", "  ", "\"\""]), None), StaticVerdict::Protected(StaticReason::JudgementFailed));
    }

    #[test]
    fn self_is_protected_by_name_or_path() {
        assert_eq!(judge_static_with(&s(&[r"D:\Apps\pcdeck\PCDECK.EXE"]), None), StaticVerdict::Protected(StaticReason::SelfProgram));
        let me = r"C:\Users\u\AppData\Local\Programs\pcdeck\renamed.exe";
        assert_eq!(judge_static_with(&s(&[r"c:/users/u/appdata/local/programs/pcdeck/renamed.exe"]), Some(me)), StaticVerdict::Protected(StaticReason::SelfProgram));
        assert_eq!(judge_static_with(&s(&[r"E:\other\renamed.exe"]), Some(me)), StaticVerdict::Protected(StaticReason::SelfProgram), "이름만 같아도 보호(과잉 보호 쪽)");
    }

    #[test]
    fn codes_are_listed() {
        let mut codes: Vec<&str> = [
            StaticReason::BuiltinName(NameCategory::ClaudeCode),
            StaticReason::BuiltinName(NameCategory::Node),
            StaticReason::BuiltinName(NameCategory::TerminalShell),
            StaticReason::BuiltinName(NameCategory::VideoMeeting),
            StaticReason::BuiltinName(NameCategory::Recording),
            StaticReason::SelfProgram,
            StaticReason::JudgementFailed,
        ]
        .iter()
        .map(|r| r.code())
        .collect();
        codes.sort_unstable();
        let mut all = StaticReason::ALL_CODES.to_vec();
        all.sort_unstable();
        assert_eq!(codes, all);
    }
}
