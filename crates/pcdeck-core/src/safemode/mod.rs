//! 안전 모드 (F-01.10, AC-04, F-00.10) — 3분 안에 비정상 종료 3번이면 다음 시작을 막대 없이.
//!
//! # 비정상 종료 판정
//!
//! 시작할 때 데이터 폴더의 `run-state.txt` 에 "실행 중" 표식(`running=<pid>:<시작 시각>`)을 쓰고, 정상 종료
//! 경로(메시지 루프가 끝남, `WM_ENDSESSION`)가 지운다. 다음 시작 때 표식이 남아 있으면 지난 실행은 비정상
//! 종료다(`panic = "abort"`, 외부 강제 종료, 전원 끊김 모두 여기에 든다).
//!
//! **DB 가 아니라 파일인 이유**: ①`settings` 키와 `event_log` kind 는 03 §4.6·§4.5 표가 유일한 원본이라 새
//! 키·kind 를 코드에서 먼저 만들 수 없다(doc_contract 시험) ②DB 가 깨졌거나 마이그레이션이 실패해 죽는
//! 경우에도 판정이 돌아야 한다 — DB 를 열기 **전에** 읽는다 ③표식은 매 시작·종료마다 바뀌는 작은 값이라
//! WAL 체크포인트·사본과 엮을 이유가 없다. 쓰기는 `run-state.txt.tmp` 에 쓰고 이름을 바꿔 덮는다(반쯤 쓴
//! 파일이 남지 않게). 파일을 못 읽거나 깨졌으면 **보통 시작**이다(안전 모드 쪽으로 잠기지 않는다).
//!
//! 비정상 종료 시각은 알 수 없으므로 **그것을 발견한 시각(다음 시작 시각)** 을 기록한다. 짧게 죽고 바로 다시
//! 시작하는 반복(안전 모드가 막으려는 것)에서는 두 시각이 거의 같다.
//!
//! # 탈출구 (차단 래치 플레이북 — 처방 C "외부 개입" + 시간 만료)
//!
//! | # | 길 | 호출자 |
//! |---|---|---|
//! | ① | 트레이 메뉴 "안전 모드 해제 (다음 시작에 막대 표시)" | bin `app.rs` → [`SafeModeFile::clear`] |
//! | ② | IF-09 `safemode.clear` (대시보드 설정 — R1-T5 가 연결) | bin `app::clear_safe_mode` → [`SafeModeFile::clear`] |
//! | ③ | 시간 만료: 들어간 지 24시간 뒤의 시작은 보통 시작 | [`state::on_start`] (시작마다 — 안전 모드와 무관하게 도는 주기) |
//! | ④ | 시계가 5분 넘게 되돌아가면 만료로 본다 | 같음 |
//!
//! 카운터: 안전 모드에 들어갈 때, 정상 종료할 때, 사용자가 풀 때 비운다. 그래서 풀고 나서 다시 3분 안에 3번
//! 죽어야 다시 들어간다. 진입 사실은 `event_log safe_mode_entered`(1회, 들어갈 때만)로 남긴다. 해제·만료에는
//! 03 §4.5 어휘에 kind 가 없다 — 시험 모드 events.log 에만 남고, 문서에 kind 를 더하는 정정이 필요하다(R1-T4 보고).

pub mod state;

pub use state::{CRASH_THRESHOLD, CRASH_WINDOW_MS, ExitReason, RunState, SAFE_MODE_EXPIRY_MS, StartOutcome};

use crate::home::{DataHome, HomeError};
use std::io;
use std::path::PathBuf;

pub const FILE_NAME: &str = "run-state.txt";

/// 안전 모드 상태 (진단·대시보드용).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub active: bool,
    pub since_ms: Option<i64>,
    /// 시간 만료 시각 (이 시각 뒤의 시작은 보통 시작)
    pub expires_at_ms: Option<i64>,
    pub crashes_recorded: usize,
}

/// 데이터 폴더의 `run-state.txt`.
#[derive(Clone, Debug)]
pub struct SafeModeFile {
    path: PathBuf,
    tmp: PathBuf,
}

impl SafeModeFile {
    /// 시험 모드면 운영 경로가 아닌지 core `home` 이 확인한다(03 §8.2).
    pub fn for_home(home: &DataHome) -> Result<SafeModeFile, HomeError> {
        let path = home.root().join(FILE_NAME);
        home.guard_path(&path)?;
        let tmp = home.root().join(format!("{FILE_NAME}.tmp"));
        Ok(SafeModeFile { path, tmp })
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// 없거나 못 읽으면 빈 상태 (보통 시작 쪽).
    pub fn read(&self) -> RunState {
        match std::fs::read(&self.path) {
            Ok(bytes) => state::parse(&String::from_utf8_lossy(&bytes)),
            Err(_) => RunState::default(),
        }
    }

    pub fn write(&self, s: &RunState) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&self.tmp, state::serialize(s))?;
        std::fs::rename(&self.tmp, &self.path)
    }

    /// 시작 판정 + 실행 중 표식 쓰기. 쓰기에 실패해도 판정 결과는 돌려준다(이번 실행은 그대로 진행).
    pub fn start(&self, now: i64, pid: u32) -> (StartOutcome, io::Result<()>) {
        let (next, outcome) = state::on_start(&self.read(), now, pid);
        (outcome, self.write(&next))
    }

    /// 정상 종료 (표식 지움 + 카운터 초기화).
    pub fn clean_exit(&self, pid: u32) -> io::Result<()> {
        let next = state::on_clean_exit(&self.read(), pid);
        self.write(&next)
    }

    /// 사용자 해제 (탈출구 ①②). 반환 = 해제 전 안전 모드였나. 실행 중 표식은 그대로 둔다.
    pub fn clear(&self) -> io::Result<bool> {
        let (next, was) = state::clear(&self.read());
        self.write(&next)?;
        Ok(was)
    }

    pub fn status(&self) -> Status {
        let s = self.read();
        Status {
            active: s.safe_since.is_some(),
            since_ms: s.safe_since,
            expires_at_ms: s.safe_since.map(|t| t.saturating_add(SAFE_MODE_EXPIRY_MS)),
            crashes_recorded: s.crashes.len(),
        }
    }
}
