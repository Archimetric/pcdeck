//! `pcdeck-release` — pcdeck 업데이트 서명 도구(개발 전용, 배포물에 없음). 명령·절차 = `docs/r6/RELEASE-HOWTO.md`.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(pcdeck_release::cmd::run(&args));
}
