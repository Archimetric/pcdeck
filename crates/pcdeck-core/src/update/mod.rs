//! 업데이트 채널 (03 IF-07 · SPEC-R6 §4, 조각 S4) — 배포 전용 GitHub 저장소에서 서명된 목록을 **읽어 오기만** 하고, 설치 파일은
//! 사용자가 [지금 설치] 를 누른 뒤에만 받는다. 기본 켬(F-D7)·끄면 요청 0·배포처 상수가 빈 빌드도 요청 0(F-00.6 ①). 어떤 목록 필드도
//! 앱 동작으로 해석하지 않는다(F-00.15·AC-63).
//!
//! | 모듈 | 내용 |
//! |---|---|
//! | [`source`] | 배포처 `const`(설정됨 — 빈 값이면 배포처 없음 = 요청 0)·허용 호스트 2개 |
//! | [`keys`] | 공개 키 2개(현재·다음 — 둘 다 있음, 둘 다 비우면 모든 서명 거부)·키링. 시험 키는 기능 `test-keys` 에서만 |
//! | [`verify`] | CNG ECDSA P-256 검증(P1363 `r ‖ s`) |
//! | [`b64`] | 엄격한 표준 base64 |
//! | [`version`] | `x.y.z` 모양·비교 |
//! | [`manifest`] | `update.json` — 원문 바이트 서명 → payload 해석(중복 키 거부·필드 모양) |
//! | [`transport`] | 전송자 계약(한 홉) |
//! | [`redirect`] | `Location` 해석·직접 따라가기(4번까지)·상한 |
//! | [`fetch`] | WinHTTP 전송자 — **밖으로 나가는 HTTPS 의 두 번째 허용 위치** |
//! | [`files`] | `updates\` — `.part` 쓰기·해시·재대조·핸들 쥔 이름 바꾸기·시작 정리(**업데이트 파일 삭제의 유일한 위치**) |
//! | [`check`] | 검증 순서(§4.3) — 확인·내려받기 한 번 |
//! | [`record`] | `update_rejected`(24시간 1행)·검증 통과 최고 버전(내부 설정 키) |
//! | [`osbuild`] | 이 PC 의 OS 빌드(`RtlGetVersion`) — `OS_TOO_OLD` 비교 |
//! | [`state`] | 상태·사유·사용자 문구 |
//! | [`service`] | 작업 스레드(2분 뒤·24시간·[지금 확인] 10초)·손잡이 |
//!
//! 앱 연결(S6): 시작 = [`service::UpdateHandle::start_app`]`(home, read_enabled(conn), notify)` — 운영 모드는 [`service::UpdateHandle::start_system`]
//! 그대로, **시험 모드는 운영 배포처로 가지 않는다**(시험 기능 빌드의 시험 입구 폴더 또는 배포처 없음). 손잡이·설정 탭·IF-09 `update.*`(코어
//! `ipc/update.rs`)·[지금 설치] 뒤 설치기 시작·종료·재시작은 앱 `dashboard/update_job.rs`. 설치기 시작 인자는 `/update <버전>` 하나
//! (시험 입구만 [`installer_extra_args`] 로 시험 위치 인자를 덧붙인다).

pub mod b64;
pub mod check;
pub mod fetch;
pub mod files;
pub mod keys;
pub mod manifest;
pub mod osbuild;
pub mod record;
pub mod redirect;
pub mod service;
pub mod source;
pub mod state;
pub mod transport;
pub mod verify;
pub mod version;

pub use version::Version;

use crate::home::DataHome;
use crate::settings::defs::{CONSUMER_UPDATE, UPDATE_CHECK_ENABLED_KEY};
use crate::settings::store::{self, AckOutcome, SettingError};
use rusqlite::Connection;

/// 설정 키(03 §4.6).
pub const ENABLED_KEY: &str = UPDATE_CHECK_ENABLED_KEY;

/// 시험 전용 기능 빌드 표시(`test-keys`) — `tools/check_forbidden_calls.py` 가 release 결과물에서 이 문자열을 찾는다. 늘 링크되는
/// 자리 = `settings/defs.rs` 의 `update_check_enabled` 검사 함수.
#[cfg(feature = "test-keys")]
pub const TEST_KEYS_BUILD_MARKER: &str = "PCDECK_TEST_KEYS_BUILD";

/// 저장된 켬·끔(행이 없으면 기본 1 = 켬, F-D7). 읽기 실패·잘못된 값은 **끔**(요청 0 쪽).
pub fn read_enabled(conn: &Connection) -> bool {
    store::entry(conn, ENABLED_KEY).is_ok_and(|e| e.value == "1")
}

/// 작업 스레드에 반영한 뒤의 적용 확인(IF-08 #3 — 소비 모듈 `update`).
pub fn ack_enabled(conn: &mut Connection, on: bool, now_ms: i64) -> Result<AckOutcome, SettingError> {
    store::ack(conn, ENABLED_KEY, if on { "1" } else { "0" }, CONSUMER_UPDATE, now_ms)
}

/// 설치기를 `/update <버전>` 으로 띄울 때 **덧붙이는 인자**(S6). 운영 모드·release 결과물에서는 늘 비어 있다 — 설치기 명령줄은 `/update <버전>` 하나다
/// (SPEC-R6 §2.1). 기능 `test-keys` 빌드 + 시험 모드에서만 시험 입구 폴더의 `installer-args.txt`(한 줄에 인자 하나)를 읽는다 — 시험 설치기가
/// 시험 위치(`/test-root`·`/test-reg`·`/test-version`)를 쓰게 하려는 것이다.
pub fn installer_extra_args(home: &DataHome) -> Vec<String> {
    #[cfg(feature = "test-keys")]
    if home.mode() == crate::home::RunMode::Test {
        return app_seam::extra_args(home);
    }
    let _ = home;
    Vec::new()
}

/// 앱 시험 입구(S6, 기능 `test-keys` 에서만 — release 결과물에 없다. `tools/check_forbidden_calls.py` 의 `test-keys` 규칙).
///
/// 시험 모드 앱이 **운영 배포처·실제 인터넷 없이** 업데이트 흐름을 끝까지 돌리게 한다: 시험 데이터 폴더에 `update-test\` 폴더가 있으면
/// (시험 하네스가 만든다) 그 안의 파일을 "배포처" 로 삼는다 — 목록 요청은 `update.json`, 설치 파일 요청은 `url` 의 마지막 이름의 파일. 서명은
/// 시험 공개 키로만 검증한다(운영 키링에는 섞이지 않는다 — `keys.rs`). 첫 확인은 시작 1초 뒤.
#[cfg(feature = "test-keys")]
pub mod app_seam {
    use super::service::{Seam, ServiceOptions};
    use super::transport::{Hop, HopOutcome, NetFail, Transport};
    use super::{keys, osbuild, source};
    use crate::home::DataHome;
    use std::path::PathBuf;

    /// 시험 데이터 폴더 안의 입구 폴더 이름.
    pub const DIR: &str = "update-test";
    const ARGS_FILE: &str = "installer-args.txt";
    const MAX_ARGS: usize = 16;
    const MAX_ARG_LEN: usize = 1024;

    /// 입구 폴더가 있으면 시험 이음매.
    pub fn from_home(home: &DataHome) -> Option<Seam> {
        let dir = home.root().join(DIR);
        if !dir.is_dir() {
            return None;
        }
        Some(Seam {
            transport: Box::new(move || Box::new(FileTransport { dir: dir.clone() })),
            keys: test_keyring(),
            source: source::Source::new("pcdeck-test", "pcdeck-test"),
            current: super::Version::parse(crate::APP_VERSION).unwrap_or(super::Version(0, 0, 0)),
            os_build: osbuild::current(),
            options: ServiceOptions { first_delay_ms: 1_000, interval_ms: 60 * 60_000, manual_gap_ms: 10_000, max_wait_ms: 60 * 60_000 },
        })
    }

    /// 시험 키링(시험 공개 키 하나 — 운영 키링에는 섞이지 않는다). 문지기 검사기가 이름 줄 바로 위의 cfg 줄을 보므로 따로 둔다.
    #[cfg(feature = "test-keys")]
    fn test_keyring() -> keys::Keyring { keys::Keyring::for_test(&[keys::TEST_PUBLIC_KEY]) }

    /// `installer-args.txt` 의 줄들(빈 줄 제외, 개수·길이 상한, NUL 있으면 전부 버림).
    pub fn extra_args(home: &DataHome) -> Vec<String> {
        let Ok(text) = std::fs::read_to_string(home.root().join(DIR).join(ARGS_FILE)) else { return Vec::new() };
        let args: Vec<String> = text.lines().map(str::trim_end).filter(|l| !l.is_empty()).map(str::to_owned).collect();
        if args.len() > MAX_ARGS || args.iter().any(|a| a.len() > MAX_ARG_LEN || a.contains('\0')) {
            return Vec::new();
        }
        args
    }

    /// 요청 경로의 마지막 조각을 이름으로 보고 입구 폴더의 그 파일을 돌려주는 전송자(네트워크 0). 이름 모양이 틀리거나 파일이 없으면 404.
    struct FileTransport {
        dir: PathBuf,
    }

    impl Transport for FileTransport {
        fn hop(&mut self, hop: &Hop<'_>, body: &mut dyn FnMut(&[u8]) -> bool) -> Result<HopOutcome, NetFail> {
            let name = hop.path.rsplit('/').next().unwrap_or("");
            let ok = !name.is_empty() && name.len() <= 128 && !name.contains("..") && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
            let Some(bytes) = ok.then(|| std::fs::read(self.dir.join(name)).ok()).flatten() else { return Ok(HopOutcome::Status(404)) };
            for chunk in bytes.chunks(64 * 1024) {
                if !body(chunk) {
                    return Ok(HopOutcome::Stopped);
                }
            }
            Ok(HopOutcome::Complete)
        }
    }
}
