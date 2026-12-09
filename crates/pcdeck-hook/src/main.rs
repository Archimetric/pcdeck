//! `pcdeck-hook.exe` — Claude Code 훅 중계기 (원장 R-006, MASTERPLAN-R4 D-1·D-2, 03 IF-01).
//!
//! Claude Code 가 훅 이벤트마다 이 프로그램을 `command` = 이 실행 파일 절대 경로, `args` = `["--event","<이벤트>"]` 로
//! 셸 없이 띄운다(DOC-ORACLE A-4 exec form — Windows 는 실제 `.exe` 여야 함, A-8). 하는 일:
//! 표준 입력(훅 JSON)을 16 MiB 까지 읽음 → 허용 필드만 꺼냄(`extract.rs`) → 입력 버퍼를 0 으로 덮음 →
//! `--event` 와 `hook_event_name` 이 같을 때만 → `run/hook.pipe` 의 파이프로 메시지 하나(토큰 포함)를 보냄 → 끝.
//!
//! ## 절대 규칙 (MASTERPLAN-R4 §0 "Claude Code 를 막지 않음", F-04.9 "승인 대리 금지")
//! - **종료 코드는 언제나 0.** 종료 코드 2(차단)를 만드는 경로가 없다. 모든 끝은 [`finish`] 하나(`exit(0)`)로 간다.
//! - **표준 출력·표준 오류 0바이트.** 출력 매크로·`stdout()`·`stderr()` 를 쓰지 않는다(시험 `source_rules.rs` 가 소스를
//!   검사). UserPromptSubmit·SessionStart 의 표준 출력은 Claude 문맥에 들어가므로(DOC-ORACLE A-8) 한 바이트도 내면 안 된다.
//!   패닉 기본 처리기는 표준 오류에 쓰므로 시작하자마자 [`finish`] 로 바꾼다.
//! - **800 ms 자체 상한.** 감시 스레드가 800 ms 뒤 [`finish`] 를 부른다(입력이 닫히지 않음·파이프 응답 없음 등).
//!   Claude Code 의 `timeout`(초 단위, DOC-ORACLE A-5)보다 훨씬 짧다.
//! - **패닉해도 0.** 릴리스는 `panic = "abort"`(작업 공간 공통 — 패키지별로 바꿀 수 없음)라 되감기 대신 패닉 처리기가
//!   `exit(0)` 으로 끝낸다. 시험 빌드(되감기)에서는 `catch_unwind` 도 같이 잡는다.
//! - 허용·거부 결정 필드를 내는 코드 없음, 키 입력 보내기 없음 — 표시까지만(AC-66 ④ 검색 낱말 목록은
//!   `tests/source_rules.rs` 에만 둔다 — 이 소스에는 그 낱말 자체가 없어야 검사가 의미 있다).
//!
//! 한계(숨기지 않음): 할당 실패·스택 넘침은 패닉이 아니라 즉시 중단이라 종료 코드가 0 이 아닐 수 있다. 입력 상한(16 MiB)과
//! 반복문 스캐너(재귀 없음)로 두 경우를 막는다. 그래도 그때 Claude Code 는 "비차단 오류" 로 진행한다(DOC-ORACLE A-8 —
//! `onFailure:"block"` 을 쓰지 않으므로).
//!
//! 시험 전용 고장 주입: 시험 모드(`PCDECK_TEST_MODE=1` + `PCDECK_HOME`)에서만 `PCDECK_HOOK_FAULT=panic` 이면 일부러
//! 패닉한다 — 릴리스 결과물의 "패닉해도 0" 을 실제로 재기 위해. 운영 모드에서는 이 변수를 보지 않는다.

#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::unreachable,
        clippy::todo,
        clippy::unimplemented,
        clippy::print_stdout,
        clippy::print_stderr,
        clippy::dbg_macro
    )
)]

mod extract;
mod input;

use pcdeck_core::claude::receiver::{self, client, sec::wipe, wire};
use pcdeck_core::claude::state::HookEvent;
use pcdeck_core::claude::token;
use pcdeck_core::home::{DataHome, ProcessEnv, RunMode};
use std::time::Duration;

/// 전체 실행 상한(ms, D-1).
pub const DEADLINE_MS: u64 = 800;
/// 이벤트 인자.
pub const ARG_EVENT: &str = "--event";
/// 시험 전용 고장 주입 환경 변수(시험 모드에서만 읽음).
pub const ENV_FAULT: &str = "PCDECK_HOOK_FAULT";

/// 유일한 끝: 종료 코드 0.
#[allow(clippy::exit)]
fn finish() -> ! {
    std::process::exit(0)
}

fn main() {
    // 1. 상한 감시 — 무엇에 막혀도 800 ms 에 끝난다.
    let _ = std::thread::Builder::new()
        .name("deadline".into())
        .stack_size(64 * 1024)
        .spawn(|| {
            std::thread::sleep(Duration::from_millis(DEADLINE_MS));
            finish();
        });
    // 2. 패닉 처리기 교체 — 표준 오류에 쓰지 않고 0 으로 끝낸다(릴리스 = abort 전에 불림).
    std::panic::set_hook(Box::new(|_| finish()));
    // 3. 되감기 빌드(시험)용 이중 잠금.
    let _ = std::panic::catch_unwind(run);
    finish();
}

/// 인자: `--event <이벤트>` (+ 선택 `--test-mode`). 그 밖이면 `None`.
fn parse_args(args: &[String]) -> Option<HookEvent> {
    let mut event = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            ARG_EVENT => {
                if event.is_some() {
                    return None;
                }
                event = Some(HookEvent::parse(it.next()?)?);
            }
            pcdeck_core::home::ARG_TEST_MODE => {}
            _ => return None,
        }
    }
    event
}

fn run() {
    // 인자가 유니코드가 아니면(가능성 거의 없음) 끝 — `env::args()` 는 그때 패닉하므로 쓰지 않는다.
    let args: Option<Vec<String>> = std::env::args_os().skip(1).map(|a| a.into_string().ok()).collect();
    let Some(args) = args else { return };
    let event = parse_args(&args);
    let mode = RunMode::detect(args.iter(), &ProcessEnv);
    if mode == RunMode::Test && std::env::var_os(ENV_FAULT).is_some_and(|v| v == "panic") {
        std::panic::panic_any("pcdeck-hook fault injection");
    }

    // 입력은 이벤트 인자가 틀려도 끝까지 읽는다(파이프를 막지 않게 — DOC-ORACLE A-14 미문서, 방어 코드).
    let facts = {
        let input = input::read_all(std::io::stdin().lock(), input::STDIN_MAX);
        if input.overflow { None } else { extract::extract(input.bytes()) }
        // input 은 여기서 drop → 버퍼 전체가 0 으로 덮인다.
    };
    let Some(event) = event else { return };
    let Some(facts) = facts else { return };
    if facts.hook_event_name.as_deref() != Some(event.as_str()) {
        return;
    }
    let Some(sig) = facts.to_signal(event, pcdeck_core::now_ms()) else { return };
    drop(facts);

    let Ok(home) = DataHome::resolve_os(mode) else { return };
    let run_dir = receiver::run_dir(home.root());
    if home.guard_path(&run_dir).is_err() {
        return;
    }
    let Some(pipe) = receiver::read_pipe_name(&run_dir) else { return };
    let Ok(tok) = token::load(&run_dir) else { return };
    let Some(mut msg) = wire::encode(&tok, &sig) else { return };
    drop(tok);
    let _ = client::send(&pipe, &msg);
    wipe(&mut msg);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn args_shape() {
        assert_eq!(parse_args(&s(&["--event", "Stop"])), Some(HookEvent::Stop));
        assert_eq!(parse_args(&s(&["--test-mode", "--event", "SessionEnd"])), Some(HookEvent::SessionEnd));
        assert_eq!(parse_args(&s(&[])), None);
        assert_eq!(parse_args(&s(&["--event"])), None);
        assert_eq!(parse_args(&s(&["--event", "stop"])), None, "대소문자 구분");
        assert_eq!(parse_args(&s(&["--event", "Stop", "--event", "Stop"])), None);
        assert_eq!(parse_args(&s(&["--event", "Stop", "extra"])), None);
    }
}
