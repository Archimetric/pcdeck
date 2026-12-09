//! pcdeck-hook 빌드 스크립트 — 링크 인자 하나(R6 S8-FIX2, 보안 검토 발견 3 심층 방어).
//!
//! `/DEPENDENTLOADFLAG:0x800` = `LOAD_LIBRARY_SEARCH_SYSTEM32` — 정적 가져오기 DLL 도 System32 에서만 찾는다. 훅은 Claude Code 가
//! 훅마다 띄우는 실행 파일이라 작업 폴더가 프로젝트 폴더(사용자 코드가 있는 곳)일 수 있다 — 그 폴더에 놓인 같은 이름 DLL 이
//! 끼어들지 못하게 한다. 설치기(`crates/pcdeck-setup/build.rs`)와 같은 방식이고 **이 실행 파일에만** 붙인다
//! (`cargo:rustc-link-arg-bin`) — 시험 실행 파일·다른 크레이트에는 영향이 없다.
//!
//! 앱(`pcdeck.exe`) 자체의 0x800 은 넣지 않는다: WebView2 적재 시험이 먼저다(다음 회차).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // MSVC 링커 인자. 대상이 msvc 가 아니면 멈춘다(조용히 빠뜨리지 않음 — 설치기와 같은 규칙).
    let target = std::env::var("TARGET").unwrap_or_default();
    if !target.ends_with("-windows-msvc") {
        panic!("pcdeck-hook 은 *-windows-msvc 대상만 지원합니다(링크 인자 /DEPENDENTLOADFLAG). 대상 = {target}");
    }
    println!("cargo:rustc-link-arg-bin=pcdeck-hook=/DEPENDENTLOADFLAG:0x800");
}
