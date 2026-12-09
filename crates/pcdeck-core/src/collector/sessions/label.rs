//! 명령줄에서 **이름 조각 하나만** 뽑는다 (R-042 — "figma-console-mcp" 같은 MCP 서버 이름). 순수 함수, OS 호출 없음.
//!
//! # 지키는 것 (개인정보 — 원장 R-042 ③)
//! - 받은 명령줄은 빌려 읽기만 한다(`&str`). 조각을 고를 때도 원문의 **조각(슬라이스)** 만 보고 사본을 만들지 않는다 — 새로 만드는
//!   문자열은 검사를 모두 통과한 최종 이름 하나뿐이다. 원문 버퍼를 지우는 일은 부르는 쪽(`os.rs`)이 한다.
//! - 결과는 `[a-z0-9@/._-]` 1~64자. 그 밖의 글자가 하나라도 있으면 고쳐 쓰지 않고 **버린다**(`None`).
//! - `=`·`:`(URL·드라이브·`키:값`)·`//`·`..` 가 든 후보, 토큰처럼 보이는 후보(영숫자 20자 이상 연속 중 숫자가 섞였거나 대소문자가 섞였거나
//!   16진수뿐인 것, 또는 32자 이상), `www.` 로 시작하는 후보는 버린다.
//! - 모르는 옵션 뒤의 값은 이름으로 오인할 수 있으므로(`--api-key sk-…`) **모르는 옵션을 만나면 그 자리에서 포기**한다(`None`).
//! - 사용자 폴더 이름(`C:\Users\<이름>`)·알려진 시스템 폴더는 이름으로 쓰지 않는다.
//!
//! # 고르는 규칙 (순서대로)
//! 1. `cmd /c …` (`/k` 포함) → `/c` 뒤 나머지를 다시 본다(두 겹까지). `call x` 도 같다. `set`·`echo` 같은 내장 명령이면 `None`.
//! 2. `npx`·`pnpx`·`bunx`·`uvx`, `npm exec|x`, `uv tool run` → 옵션 다음 첫 인자 = 패키지 이름(`@버전` 은 뗀다).
//!    `-p`/`--package <이름>`·`--package=<이름>` 은 그 이름. 알려진 참/거짓 옵션(`-y` 등)만 건너뛴다.
//! 3. `node`·`bun`·`deno` → 첫 스크립트 경로. 그것이 npm 의 `npx-cli.js` 면 2 와 같이, `npm-cli.js exec` 도 2.
//!    `-e`/`--eval`/`-p`/`--print` 처럼 코드를 직접 받으면 `None`.
//! 4. `python`·`py` → `-m <모듈>` 이면 모듈 이름, 아니면 스크립트 경로. `-c` 면 `None`.
//! 5. 경로 → `node_modules\` 바로 뒤 패키지 폴더(`@범위\이름`·`.bin\이름` 포함). 없으면 파일 이름(확장자 뺌) — `index`·`server`·`main`
//!    처럼 흔한 이름이면 위 폴더로 올라가되(최대 3단계, `src`·`dist` 같은 폴더는 건너뜀) 사용자·시스템 폴더에서 멈춘다.
//! 6. 그 밖의 프로그램 → `cmd /c` 뒤에 온 것일 때만 그 프로그램 이름(경로면 5). 아니면 `None` — 화면은 실행 파일 이름을 보인다.

/// 최종 이름 길이 상한(글자).
pub const MAX_LABEL_CHARS: usize = 64;
/// 토큰으로 볼 영숫자 연속 길이.
const TOKEN_RUN: usize = 20;
/// 이 길이 이상 영숫자가 이어지면 무조건 토큰으로 본다.
const TOKEN_RUN_ALWAYS: usize = 32;
/// 살펴보는 토큰 수 상한(아주 긴 명령줄에서 일을 묶어 둔다).
const MAX_TOKENS: usize = 64;

/// 명령줄 → 이름 조각(없으면 `None`).
pub fn label_from_command_line(command_line: &str) -> Option<String> {
    label_at(command_line, 0)
}

fn label_at(cmd: &str, depth: u8) -> Option<String> {
    if depth > 2 {
        return None;
    }
    let toks = tokens(cmd);
    let (first, rest) = toks.split_first()?;
    let prog = program_stem(first.text);
    let is = |name: &str| prog.eq_ignore_ascii_case(name);
    if is("cmd") {
        return cmd_remainder(cmd, &toks).and_then(|r| label_at(r, depth + 1));
    }
    if is("npx") || is("pnpx") || is("bunx") || is("uvx") {
        return package_after(rest);
    }
    if is("npm") || is("pnpm") {
        return match rest.first() {
            Some(t) if t.text == "exec" || t.text == "x" || t.text == "dlx" => package_after(&rest[1..]),
            _ => None,
        };
    }
    if is("uv") {
        return match rest {
            [a, b, more @ ..] if a.text == "tool" && b.text == "run" => package_after(more),
            _ => None,
        };
    }
    if is("node") || is("bun") || is("deno") {
        return node_script(rest);
    }
    if is("python") || is("python3") || is("pythonw") || is("py") {
        return python_target(rest);
    }
    if depth == 0 {
        // 직접 읽은 프로그램이 위 실행기가 아니면 고르지 않는다(실행 파일 이름으로 충분)
        return None;
    }
    // `cmd /c` 뒤의 프로그램
    if looks_like_path(first.text) {
        return path_label(first.text); // `C:\…\start.cmd` 의 `start` 는 내장 명령이 아니다
    }
    if is("call") {
        return rest_from(cmd, &toks, 1).and_then(|r| label_at(r, depth + 1));
    }
    if CMD_BUILTINS.iter().any(|b| is(*b)) {
        return None;
    }
    check_label(prog)
}

/// cmd 내장 명령 — 이름 조각이 아니다.
const CMD_BUILTINS: [&str; 12] = ["set", "echo", "cd", "chdir", "if", "for", "start", "title", "type", "dir", "rem", "setlocal"];

#[derive(Clone, Copy, Debug)]
struct Tok<'a> {
    /// 바깥 따옴표를 뗀 글자(원문 조각)
    text: &'a str,
    /// 원문에서 이 토큰이 끝난 바이트 위치
    end: usize,
}

/// 공백으로 나누고 큰따옴표 안의 공백은 잇는다. 토큰 전체가 `"…"` 이면 바깥 따옴표를 뗀다. 사본 없음.
fn tokens(cmd: &str) -> Vec<Tok<'_>> {
    let b = cmd.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() && out.len() < MAX_TOKENS {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let start = i;
        let mut quoted = false;
        while i < b.len() && (quoted || !b[i].is_ascii_whitespace()) {
            if b[i] == b'"' {
                quoted = !quoted;
            }
            i += 1;
        }
        let raw = &cmd[start..i];
        let text = if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') { &raw[1..raw.len() - 1] } else { raw };
        out.push(Tok { text, end: i });
    }
    out
}

/// 경로·따옴표를 떼고 끝의 실행 확장자를 뗀 프로그램 이름(원문 조각).
fn program_stem(t: &str) -> &str {
    let base = t.rsplit(['\\', '/']).next().unwrap_or(t);
    strip_ext(base, &["exe", "cmd", "bat", "com", "ps1", "js", "mjs", "cjs"])
}

fn strip_ext<'a>(name: &'a str, exts: &[&str]) -> &'a str {
    match name.rfind('.') {
        Some(dot) if dot > 0 && exts.iter().any(|e| name[dot + 1..].eq_ignore_ascii_case(e)) => &name[..dot],
        _ => name,
    }
}

/// `cmd` 의 `/c`·`/k` 뒤 나머지(바깥 따옴표 한 겹을 뗀 원문 조각). `/d`·`/s`·`/q` 같은 앞 스위치는 건너뛴다.
fn cmd_remainder<'a>(cmd: &'a str, toks: &[Tok<'a>]) -> Option<&'a str> {
    for (i, t) in toks.iter().enumerate().skip(1) {
        if t.text.eq_ignore_ascii_case("/c") || t.text.eq_ignore_ascii_case("/k") {
            return rest_from(cmd, toks, i + 1);
        }
        if !t.text.starts_with('/') {
            return None;
        }
    }
    None
}

/// `toks[i]` 부터 끝까지의 원문 조각(바깥 따옴표 한 겹을 뗀다).
fn rest_from<'a>(cmd: &'a str, toks: &[Tok<'a>], i: usize) -> Option<&'a str> {
    let start = if i == 0 { 0 } else { toks.get(i - 1)?.end };
    toks.get(i)?;
    let r = cmd[start..].trim();
    let r = if r.len() >= 2 && r.starts_with('"') && r.ends_with('"') { &r[1..r.len() - 1] } else { r };
    (!r.is_empty()).then_some(r)
}

/// npx 류: 알려진 참/거짓 옵션만 건너뛰고 첫 인자를 패키지로 본다.
fn package_after(rest: &[Tok<'_>]) -> Option<String> {
    const FLAGS: [&str; 12] = [
        "-y", "--yes", "-q", "--quiet", "-s", "--silent", "--no", "--no-install", "--ignore-existing", "--prefer-offline", "--prefer-online", "--",
    ];
    let mut it = rest.iter();
    while let Some(t) = it.next() {
        let s = t.text;
        if s == "-p" || s == "--package" || s == "--from" {
            return package_name(it.next()?.text);
        }
        if let Some(v) = s.strip_prefix("--package=").or_else(|| s.strip_prefix("--from=")) {
            return package_name(v);
        }
        if s.starts_with('-') {
            if FLAGS.contains(&s) || (s.starts_with("--") && s.contains('=')) {
                continue; // 값이 붙은 옵션(`--x=y`)은 한 토큰이라 건너뛰어도 다음 토큰을 값으로 오인하지 않는다
            }
            return None; // 모르는 옵션 — 다음 토큰이 그 값일 수 있다
        }
        return package_name(s);
    }
    None
}

/// `이름@버전`·`@범위/이름@버전` → 이름. 경로처럼 보이면 경로 규칙.
fn package_name(s: &str) -> Option<String> {
    if s.contains("://") {
        return None;
    }
    if looks_like_path(s) {
        return path_label(s);
    }
    let cut = if let Some(stripped) = s.strip_prefix('@') { stripped.find('@').map(|i| i + 1) } else { s.find('@') };
    check_label(match cut {
        Some(i) => &s[..i],
        None => s,
    })
}

fn node_script(rest: &[Tok<'_>]) -> Option<String> {
    const VALUE_OPTS: [&str; 8] = ["-r", "--require", "--import", "--loader", "--experimental-loader", "--env-file", "--title", "--conditions"];
    const CODE_OPTS: [&str; 6] = ["-e", "--eval", "-p", "--print", "-", "-i"];
    let mut i = 0;
    while let Some(t) = rest.get(i) {
        let s = t.text;
        if CODE_OPTS.contains(&s) || s.starts_with("--eval=") || s.starts_with("--print=") {
            return None;
        }
        if VALUE_OPTS.contains(&s) {
            i += 2;
            continue;
        }
        if s.starts_with('-') {
            i += 1;
            continue;
        }
        let file = s.rsplit(['\\', '/']).next().unwrap_or(s);
        if file.eq_ignore_ascii_case("npx-cli.js") {
            return package_after(&rest[i + 1..]);
        }
        if file.eq_ignore_ascii_case("npm-cli.js") {
            return match rest.get(i + 1) {
                Some(n) if n.text == "exec" || n.text == "x" => package_after(&rest[i + 2..]),
                _ => None,
            };
        }
        return path_label(s);
    }
    None
}

fn python_target(rest: &[Tok<'_>]) -> Option<String> {
    let mut i = 0;
    while let Some(t) = rest.get(i) {
        let s = t.text;
        match s {
            "-c" | "-" => return None,
            "-m" => return check_label(rest.get(i + 1)?.text),
            "-W" | "-X" => i += 2,
            _ if s.starts_with('-') => i += 1,
            _ => return path_label(s),
        }
    }
    None
}

fn looks_like_path(s: &str) -> bool {
    s.contains('\\') || (s.contains('/') && !s.starts_with('@')) || s.as_bytes().get(1) == Some(&b':')
}

/// 흔해서 이름이 되지 못하는 파일 이름(확장자 뺀 것).
const GENERIC_STEMS: [&str; 13] = ["index", "main", "server", "cli", "app", "start", "run", "mcp", "bin", "__main__", "entry", "launch", "stdio"];
/// 올라가며 건너뛰는 폴더.
const GENERIC_DIRS: [&str; 10] = ["src", "dist", "build", "lib", "bin", "out", "scripts", ".bin", "server", "app"];
/// 여기서는 멈춘다(이름이 아니라 사용자·시스템 자리).
const STOP_DIRS: [&str; 14] = [
    "users", "appdata", "local", "roaming", "program files", "program files (x86)", "windows", "temp", "tmp", "desktop", "documents",
    "downloads", "onedrive", "home",
];

fn path_label(path: &str) -> Option<String> {
    if path.contains("://") {
        return None; // URL 은 이름 후보가 아니다
    }
    // UNC(`\\서버\공유\…`)의 앞 두 조각은 기기·공유 이름이라 쓰지 않는다
    let unc = path.starts_with("\\\\") || path.starts_with("//");
    let mut comps: Vec<&str> = Vec::new();
    for c in path.split(['\\', '/']) {
        match c {
            "" | "." => {}
            ".." => {
                comps.pop(); // `.bin\..\pkg` 같은 npm 바로 가기 경로를 펼친다
            }
            _ => comps.push(c),
        }
    }
    if let Some(i) = comps.iter().position(|c| c.eq_ignore_ascii_case("node_modules")) {
        let next = *comps.get(i + 1)?;
        if next == ".bin" {
            return check_label(strip_ext(comps.get(i + 2)?, &["cmd", "ps1", "js", "exe"]));
        }
        if next.starts_with('@') {
            let name = *comps.get(i + 2)?;
            // 범위 이름은 두 조각을 이어야 해서 여기서만 새 문자열을 만든다 — 두 조각을 먼저 각각 검사한다
            check_label(next)?;
            check_label(name)?;
            return check_label(&format!("{next}/{name}"));
        }
        return check_label(next);
    }
    let file = *comps.last()?;
    let stem = strip_ext(file, &["js", "mjs", "cjs", "ts", "py", "cmd", "bat", "ps1", "exe"]);
    if !GENERIC_STEMS.iter().any(|g| stem.eq_ignore_ascii_case(g)) {
        return check_label(stem);
    }
    // 흔한 파일 이름 → 위 폴더로 (최대 3단계)
    let dirs = &comps[..comps.len() - 1];
    for (k, dir) in dirs.iter().enumerate().rev().take(3) {
        let parent = if k > 0 { Some(dirs[k - 1]) } else { None };
        if is_stop_dir(dir) || parent.is_some_and(|p| p.eq_ignore_ascii_case("users")) || (unc && k <= 1) {
            return None; // 드라이브·사용자 폴더 바로 아래·시스템 폴더·UNC 기기 이름
        }
        if GENERIC_DIRS.iter().any(|g| dir.eq_ignore_ascii_case(g)) {
            continue;
        }
        return check_label(dir);
    }
    None
}

fn is_stop_dir(d: &str) -> bool {
    STOP_DIRS.iter().any(|s| d.eq_ignore_ascii_case(s)) || d.ends_with(':')
}

/// 최종 검사 + 소문자. 통과한 것만 새 문자열이 된다.
pub fn check_label(s: &str) -> Option<String> {
    let n = s.chars().count();
    if n == 0 || n > MAX_LABEL_CHARS {
        return None;
    }
    if s.contains('=') || s.contains(':') || s.contains("//") || s.contains("..") || s.starts_with('-') || s.starts_with('.') {
        return None;
    }
    // `get` — 한글 등 여러 바이트 글자가 앞에 있어도 글자 경계 밖을 자르지 않는다(아래 글자 검사에서 어차피 버려진다)
    if s.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("www.")) {
        return None;
    }
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, '@' | '/' | '.' | '_' | '-');
    if !s.chars().all(allowed) {
        return None;
    }
    // `@` 는 맨 앞에만, `/` 는 `@범위/이름` 의 하나만
    if s[1..].contains('@') || s.matches('/').count() > usize::from(s.starts_with('@')) || s.ends_with('/') {
        return None;
    }
    if looks_like_token(s) {
        return None;
    }
    Some(s.to_ascii_lowercase())
}

/// 영숫자 연속 구간 중 토큰처럼 보이는 것이 있는가.
fn looks_like_token(s: &str) -> bool {
    s.split(|c: char| !c.is_ascii_alphanumeric()).any(|run| {
        let n = run.len();
        if n >= TOKEN_RUN_ALWAYS {
            return true;
        }
        if n < TOKEN_RUN {
            return false;
        }
        let digit = run.bytes().any(|b| b.is_ascii_digit());
        let upper = run.bytes().any(|b| b.is_ascii_uppercase());
        let lower = run.bytes().any(|b| b.is_ascii_lowercase());
        let hex = run.bytes().all(|b| b.is_ascii_hexdigit());
        digit || (upper && lower) || hex
    })
}

#[cfg(test)]
#[path = "label_tests.rs"]
pub(crate) mod tests;
