//! pcdeck-setup 빌드 스크립트 (SPEC-R6 §2.6·§3-7).
//!
//! ## 1. 링크 인자 (이 실행 파일에만 — `cargo:rustc-link-arg-bin`)
//! - `/DEPENDENTLOADFLAG:0x800` = `LOAD_LIBRARY_SEARCH_SYSTEM32` — 정적 가져오기 DLL 도 System32 에서만 찾는다(M-3: 내려받기
//!   폴더에 놓인 같은 이름 DLL 끼워 넣기 방지). 시작 즉시 부르는 `SetDefaultDllDirectories` 는 그 뒤의 동적 적재를 맡는다.
//! - `/MANIFEST:EMBED /MANIFESTINPUT:setup.manifest /MANIFESTUAC:NO` — 응용 프로그램 매니페스트를 실행 파일 자원으로 넣는다
//!   (리소스 컴파일러 없이). UAC 항목(asInvoker)은 매니페스트 파일 안에 있으므로 링커가 따로 만들지 않게 `/MANIFESTUAC:NO`.
//!
//! ## 2. 담을 앱 파일 (`include_bytes!`)
//! 환경 변수 네 개를 **모두** 주거나 **모두** 주지 않는다(일부만 = 빌드 실패):
//! `PCDECK_SETUP_APP_EXE`·`PCDECK_SETUP_APP_SHA256`(pcdeck.exe), `PCDECK_SETUP_HOOK_EXE`·`PCDECK_SETUP_HOOK_SHA256`(pcdeck-hook.exe).
//! - 주면: 파일을 읽어 SHA-256 을 계산하고 넘겨받은 값과 다르면 빌드 실패. 같으면 cfg `pcdeck_setup_payload` 를 켜고 경로를
//!   `rustc-env` 로 넘긴다(경로 문자열은 `include_bytes!` 안에서만 쓰여 실행 파일에 들어가지 않는다).
//! - 안 주면: **설치 파일이 없는 개발 빌드** — 실행하면 "이 설치기에는 설치할 파일이 들어 있지 않습니다" 로 거부(종료 코드 2).
//!   그 빌드에는 표식 `PCDECK_SETUP_NO_PAYLOAD` 가 남고 `build_release.py --setup` 이 그 표식과 앱 바이트 포함 여부를 검사한다.
//!   (빌드 자체를 실패시키지 않는 이유: 작업 공간 전체 `cargo build`·`cargo test` 가 이 크레이트 때문에 깨지지 않게 — S5-RESULT §판단.)
//!
//! ## 3. 시험 기능 `test-root` 의 버전
//! 설치기 버전 = 작업 공간 버전(`CARGO_PKG_VERSION`). 시험 기능 빌드만 실행 인자 `/test-version` 으로 바꿀 수 있다(src/args.rs).

#[path = "src/sha256.rs"]
mod sha256;

use std::path::PathBuf;

const PAYLOAD_VARS: [(&str, &str); 2] = [
    ("PCDECK_SETUP_APP_EXE", "PCDECK_SETUP_APP_SHA256"),
    ("PCDECK_SETUP_HOOK_EXE", "PCDECK_SETUP_HOOK_SHA256"),
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/sha256.rs");
    println!("cargo:rerun-if-changed=setup.manifest");
    println!("cargo:rustc-check-cfg=cfg(pcdeck_setup_payload)");
    for (p, h) in PAYLOAD_VARS {
        println!("cargo:rerun-if-env-changed={p}");
        println!("cargo:rerun-if-env-changed={h}");
    }

    link_args();
    payload();
}

fn link_args() {
    // MSVC 링커 인자. 다른 대상(gnu)은 이 저장소에서 쓰지 않는다 — 대상이 msvc 가 아니면 멈춘다(조용히 빠뜨리지 않음).
    let target = std::env::var("TARGET").unwrap_or_default();
    if !target.ends_with("-windows-msvc") {
        panic!("pcdeck-setup supports only *-windows-msvc targets (link args /DEPENDENTLOADFLAG and /MANIFEST:EMBED). target = {target}");
    }
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let manifest = dir.join("setup.manifest");
    if !manifest.is_file() {
        panic!("setup.manifest is missing");
    }
    for arg in [
        "/DEPENDENTLOADFLAG:0x800".to_owned(),
        "/MANIFEST:EMBED".to_owned(),
        format!("/MANIFESTINPUT:{}", manifest.display()),
        "/MANIFESTUAC:NO".to_owned(),
    ] {
        println!("cargo:rustc-link-arg-bin=pcdeck-setup={arg}");
    }
}

fn payload() {
    let read = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let given: Vec<(Option<String>, Option<String>)> = PAYLOAD_VARS.iter().map(|(p, h)| (read(p), read(h))).collect();
    let all = given.iter().all(|(p, h)| p.is_some() && h.is_some());
    let none = given.iter().all(|(p, h)| p.is_none() && h.is_none());
    if none {
        // 설치 파일 없는 개발 빌드(머리말 §2)
        return;
    }
    if !all {
        panic!(
            "pcdeck-setup: set all four of PCDECK_SETUP_APP_EXE, PCDECK_SETUP_APP_SHA256, PCDECK_SETUP_HOOK_EXE and \
             PCDECK_SETUP_HOOK_SHA256, or none of them (only some were given). Release builds are made only with tools/build_release.py --setup."
        );
    }
    for ((path_var, hash_var), (path, hash)) in PAYLOAD_VARS.iter().zip(given) {
        let (Some(path), Some(hash)) = (path, hash) else { unreachable!() };
        let p = PathBuf::from(&path);
        if !p.is_absolute() || !p.is_file() {
            panic!("pcdeck-setup: {path_var} must be an absolute path to an existing file");
        }
        if !sha256::is_hex64(&hash) {
            panic!("pcdeck-setup: {hash_var} must be 64 lowercase hex characters");
        }
        let bytes = std::fs::read(&p).unwrap_or_else(|e| panic!("pcdeck-setup: could not read the file given by {path_var}: {e}"));
        let actual = sha256::hex_of(&bytes);
        if actual != hash {
            panic!("pcdeck-setup: the SHA-256 of the file given by {path_var} differs from {hash_var} (the file changed or the value is wrong)");
        }
        println!("cargo:rerun-if-changed={path}");
        let short = path_var.trim_end_matches("_EXE");
        println!("cargo:rustc-env={short}_PATH={path}");
        println!("cargo:rustc-env={short}_HASH={hash}");
    }
    println!("cargo:rustc-cfg=pcdeck_setup_payload");
}
