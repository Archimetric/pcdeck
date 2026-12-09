//! 이름 조각 추출 시험 — 실제로 보이는 MCP 실행 모양과, 비밀이 섞인 명령줄에서 비밀이 결과에 절대 나오지 않음.

use super::*;

fn l(cmd: &str) -> Option<String> {
    label_from_command_line(cmd)
}

#[test]
fn npx_family_takes_the_package_and_drops_the_version() {
    assert_eq!(l("npx -y figma-console-mcp@latest").as_deref(), Some("figma-console-mcp"));
    assert_eq!(l("npx.cmd --yes @figma/mcp-server@1.2.3 --stdio").as_deref(), Some("@figma/mcp-server"));
    assert_eq!(l(r#""C:\Program Files\nodejs\npx.cmd" -y tradingview-mcp"#).as_deref(), Some("tradingview-mcp"));
    assert_eq!(l("npx -p figma-developer-mcp figma-developer-mcp --stdio").as_deref(), Some("figma-developer-mcp"));
    assert_eq!(l("npx --package=figma-developer-mcp run").as_deref(), Some("figma-developer-mcp"));
    assert_eq!(l("uvx mcp-server-fetch").as_deref(), Some("mcp-server-fetch"));
    assert_eq!(l("uvx --from mcp-server-git mcp-server-git").as_deref(), Some("mcp-server-git"));
    assert_eq!(l("uv tool run mcp-server-time").as_deref(), Some("mcp-server-time"));
    assert_eq!(l("npm exec -- figma-console-mcp").as_deref(), Some("figma-console-mcp"));
    assert_eq!(l("pnpm dlx @scope/x").as_deref(), Some("@scope/x"));
    assert_eq!(l("npm run build"), None);
}

#[test]
fn cmd_wrappers_are_unwrapped() {
    assert_eq!(l(r#"C:\WINDOWS\system32\cmd.exe /d /s /c "npx -y figma-console-mcp@latest""#).as_deref(), Some("figma-console-mcp"));
    assert_eq!(l("cmd /c figma-console-mcp").as_deref(), Some("figma-console-mcp"));
    assert_eq!(l(r#"cmd.exe /d /s /c "C:\Users\alice\AppData\Local\npm-cache\_npx\4f9a\node_modules\.bin\figma-console-mcp.cmd""#).as_deref(), Some("figma-console-mcp"));
    assert_eq!(l("cmd /c call npx -y tradingview-mcp").as_deref(), Some("tradingview-mcp"));
    assert_eq!(l(r#"cmd /c "C:\tools\tradingview-mcp\start.cmd""#).as_deref(), Some("tradingview-mcp"));
    // 내장 명령·스위치 없음·너무 깊은 겹침
    assert_eq!(l("cmd /c set X=1 && npx -y figma-console-mcp"), None);
    assert_eq!(l("cmd"), None);
    assert_eq!(l("cmd /q"), None);
    assert_eq!(l("cmd /c cmd /c cmd /c cmd /c npx -y deep-mcp"), None);
}

#[test]
fn node_scripts_use_the_package_folder_or_a_meaningful_name() {
    let npx_cli = r#""C:\Program Files\nodejs\node.exe" "C:\Program Files\nodejs\node_modules\npm\bin\npx-cli.js" -y figma-console-mcp@latest"#;
    assert_eq!(l(npx_cli).as_deref(), Some("figma-console-mcp"));
    let npm_cli = r#"node "C:\Program Files\nodejs\node_modules\npm\bin\npm-cli.js" exec -y figma-developer-mcp"#;
    assert_eq!(l(npm_cli).as_deref(), Some("figma-developer-mcp"));
    assert_eq!(l(r"node C:\Users\alice\AppData\Local\npm-cache\_npx\4f9a\node_modules\figma-console-mcp\dist\index.js").as_deref(), Some("figma-console-mcp"));
    assert_eq!(l(r"node C:\x\node_modules\.bin\..\@figma\mcp\dist\cli.js").as_deref(), Some("@figma/mcp"));
    assert_eq!(l(r"node --max-old-space-size=4096 C:\code\tradingview-mcp\src\server.js").as_deref(), Some("tradingview-mcp"));
    assert_eq!(l(r"node -r dotenv/config D:\work\my-bridge.mjs").as_deref(), Some("my-bridge"));
    assert_eq!(l("node relative/thing/index.js").as_deref(), Some("thing"));
    // 코드를 직접 받으면 고르지 않는다
    assert_eq!(l(r#"node -e "require('x')""#), None);
    assert_eq!(l("node --eval=1"), None);
    assert_eq!(l("node"), None);
}

#[test]
fn python_module_or_script() {
    assert_eq!(l("python -m mcp_server_fetch --ignore-robots-txt").as_deref(), Some("mcp_server_fetch"));
    assert_eq!(l(r"C:\Python312\python.exe -X utf8 C:\srv\quant-mcp\main.py").as_deref(), Some("quant-mcp"));
    assert_eq!(l(r#"py -c "print(1)""#), None);
}

#[test]
fn user_and_system_folders_are_never_labels() {
    // 흔한 파일 이름이라 위로 올라가도 사용자 폴더 이름(alice)·드라이브·UNC 기기 이름에서 멈춘다
    assert_eq!(l(r"node C:\Users\alice\server.js"), None);
    assert_eq!(l(r"node C:\Users\alice\src\index.js"), None);
    assert_eq!(l(r"node C:\index.js"), None);
    assert_eq!(l(r"node \\FILESERVER\share\index.js"), None);
    assert_eq!(l(r"node C:\Users\alice\AppData\Roaming\index.js"), None);
    assert_eq!(l(r#"node "C:\Program Files\app\main.js""#), None);
}

#[test]
fn other_programs_read_directly_give_nothing() {
    // 실행기가 아닌 프로그램의 명령줄은 고르지 않는다(화면은 실행 파일 이름)
    assert_eq!(l(r"C:\tools\figma-developer-mcp.exe --stdio"), None);
    assert_eq!(l(r"C:\Windows\System32\conhost.exe 0xffffffff -ForceV1"), None);
    assert_eq!(l(""), None);
    assert_eq!(l("   "), None);
}

#[test]
fn check_label_rules() {
    for ok in ["figma-console-mcp", "@figma/mcp", "mcp_server_fetch", "a", "x.y-z", "modelcontextprotocol", "@modelcontextprotocol/server-filesystem"] {
        assert!(check_label(ok).is_some(), "{ok}");
    }
    assert_eq!(check_label("Figma-MCP").as_deref(), Some("figma-mcp"));
    for bad in [
        "", "a=b", "c:", "http//x", "x..y", "-flag", ".hidden", "www.example.com", "a b", "한글", "a\"b", "a?b", "@a@b", "a/b", "@a/b/c", "@a/",
        "sk-ant-api03-AbCdEfGhIjKlMn0123456789", "ghp_0123456789abcdefghij", "deadbeefdeadbeefdeadbeef", "AbCdEfGhIjKlMnOpQrStUv",
        "abcdefghijklmnopqrstuvwxyzabcdefgh",
    ] {
        assert_eq!(check_label(bad), None, "{bad}");
    }
    assert_eq!(check_label(&"abc-".repeat(MAX_LABEL_CHARS / 4)).map(|s| s.len()), Some(MAX_LABEL_CHARS));
    assert_eq!(check_label(&format!("{}x", "abc-".repeat(MAX_LABEL_CHARS / 4))), None, "64자 넘음");
}

/// 비밀 꼴 문자열 — 어떤 결과에도 나오면 안 된다.
pub const SECRETS: [&str; 7] = [
    "sk-ant-api03-ZZSECRETzz0123456789abcdef",
    "figd_SECRETTOKENvalue123456789",
    "ghp_SECRET0123456789abcdefghijklmn",
    "hunter2pass",
    "token=SECRETQUERY",
    "example.invalid",
    "AKIASECRETKEY12345678",
];

/// 결과(소문자 이름·JSON)에서 찾을 비밀의 특징 조각 — 모든 [`SECRETS`] 는 이 중 하나를 품는다.
pub const SECRET_NEEDLES: [&str; 5] = ["secret", "hunter2", "example.invalid", "token=", "api-key"];

/// 비밀이 섞인 명령줄들(시험 데이터 — 다른 시험 파일도 쓴다).
pub fn secret_command_lines() -> Vec<String> {
    vec![
        format!("npx -y figma-developer-mcp --figma-api-key={} --stdio", SECRETS[1]),
        format!("npx -y --api-key {} @scope/after-unknown-flag", SECRETS[0]),
        format!("FIGMA_TOKEN={} npx -y figma-console-mcp", SECRETS[1]),
        format!("npx -y https://{}/pkg.tgz?{}", SECRETS[5], SECRETS[4]),
        format!(r"node C:\Users\alice\AppData\Local\npm-cache\_npx\4f9a\node_modules\figma-console-mcp\dist\index.js --token {}", SECRETS[2]),
        format!("npx -y {}", SECRETS[0]),
        format!("npx -y {}", SECRETS[6]),
        format!(r#"cmd /d /s /c "set PASSWORD={} && npx -y x""#, SECRETS[3]),
        format!("python -m {}", SECRETS[2]),
        format!(r"node C:\srv\{}\index.js", SECRETS[0]),
        format!("node https://{}/index.js?{}", SECRETS[5], SECRETS[4]),
        format!("uvx --api-key={} mcp-server-fetch", SECRETS[6]),
    ]
}

#[test]
fn secrets_never_appear_in_any_label() {
    let mut labels = Vec::new();
    for cmd in secret_command_lines() {
        let got = l(&cmd);
        if let Some(g) = &got {
            for needle in SECRET_NEEDLES {
                assert!(!g.contains(needle), "{cmd:?} → {g:?} 에 비밀 조각 {needle}");
            }
        }
        labels.push(got);
    }
    // 안전한 이름은 그대로 뽑힌다(비밀만 빠진다)
    assert_eq!(labels[0].as_deref(), Some("figma-developer-mcp"));
    assert_eq!(labels[1], None, "모르는 옵션 뒤는 포기");
    assert_eq!(labels[2], None, "환경 변수 꼴 첫 토큰");
    assert_eq!(labels[3], None, "URL");
    assert_eq!(labels[4].as_deref(), Some("figma-console-mcp"));
    assert_eq!(labels[5], None, "토큰 꼴 패키지 이름");
    assert_eq!(labels[6], None, "토큰 꼴 패키지 이름");
    assert_eq!(labels[7], None, "set 내장 명령");
    assert_eq!(labels[8], None, "토큰 꼴 모듈 이름");
    assert_eq!(labels[11].as_deref(), Some("mcp-server-fetch"), "--x=y 한 토큰 옵션은 건너뜀");
}
