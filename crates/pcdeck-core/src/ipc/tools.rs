//! IF-09 도구 명령 (03 §5.10 "도구 `[v1.2]`" 행, SPEC-R12) — 요청 해석과 처리. **대시보드 전용**(F-00.18): 해석은 대시보드 다리만 부르고,
//! 막대·패널·시험 제어·기기 간 쪽에서 `tools.*` 가 들어오면 [`gate`] 가 엔진 전에 `LOCAL_REFUSED` 로 거부한다.
//!
//! 이 파일의 [`ToolsRequest`] 는 이 PC 정보 둘(R12-T4)만 맡는다. 시작 프로그램 `tools.startup.*`(R12-T1)은 [`startup`] 의 해석기·처리기가
//! 맡는다(DB·서비스 손잡이가 필요해 이 PC 정보와 처리기 모양이 다르다) — 다리는 `startup::StartupRequest` 를 이 해석기보다 **먼저** 부른다.
//! 이 해석기에 `tools.startup.*` 가 오면 지금처럼 `UNSUPPORTED_TYPE`. 기본 앱 `tools.apps.*`(R12-T3)는 [`apps`] 의 해석기·처리기가 맡고
//! 다리는 그것도 이 해석기보다 먼저 부른다(이 해석기는 `tools.apps.*` 도 `UNSUPPORTED_TYPE`). 예약 작업 `tools.tasks.*`(R12-T2)도 [`tasks`] 의
//! 해석기·처리기가 맡고 다리는 이 해석기보다 먼저 부른다.
//!
//! | 명령 | 인자 | 응답 `ok` |
//! |---|---|---|
//! | `tools.pcinfo.get` | 없음 | [`crate::tools::pcinfo::get_value`] — `{cpu{name,logical_cores,altered}, memory_bytes, gpus[{name,vram_bytes,altered}], drives[{letter,total_bytes,free_bytes,fs,altered}], os{edition,build,display_version,altered}, device_name, serial_masked, altered}`. 03 IF-09 의 이름(`cpu`·`memory_bytes`·`gpus`·`drives`·`os{edition,build}`·`device_name`·`serial_masked`)은 그대로, 안쪽 모양과 `display_version`·`altered` 는 덧붙임. 발표 모드면 `device_name` = `●●●` |
//! | `tools.pcinfo.reveal_serial` | 없음 | `{serial, altered}` — 일련번호 원문은 이 응답에만. 발표 모드면 `LOCAL_REFUSED`("발표 모드에서는 보이지 않습니다") |
//!
//! 모든 칸은 칸마다 독립이라 하나가 실패하면 그 칸만 `null`(전체 실패 아님). 어떤 값도 DB·`event_log`·요약·진단 내보내기에 쓰지 않는다
//! (AC-108 — 이 처리기는 DB·로그 손잡이를 받지 않는다). 발표 모드 여부는 호출자(대시보드 다리가 화면 스레드에서 읽어 작업에 싣는다)가
//! 넘긴다. 봉투는 [`super::request::decode_envelope`] 와 같고, 모르는 인자는 `INVALID_REQUEST`.

pub mod gate;
pub mod apps;
pub mod startup;
pub mod tasks;

pub use gate::{Bridge, REFUSED_MESSAGE, check, check_text, is_dashboard_only, is_tools_family, refuse_off_dashboard};

use super::modes::only_keys;
use super::request::{Args, RequestError, envelope};
use crate::error::{CoreError, ErrorCode};
use crate::json::{Object, Value};
use crate::tools::pcinfo::model::presentation_refused;
use crate::tools::pcinfo::{Probe, collect, get_value, reveal_value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolsCommand {
    PcinfoGet,
    PcinfoRevealSerial,
}

impl ToolsCommand {
    pub const NAMES: [&'static str; 2] = ["tools.pcinfo.get", "tools.pcinfo.reveal_serial"];

    pub fn name(&self) -> &'static str {
        match self {
            ToolsCommand::PcinfoGet => "tools.pcinfo.get",
            ToolsCommand::PcinfoRevealSerial => "tools.pcinfo.reveal_serial",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolsRequest {
    pub id: i64,
    pub command: ToolsCommand,
}

impl ToolsRequest {
    /// 다른 묶음이면 `Ok(None)`, `tools.` 인데 모르는 명령·인자 오류면 `UNSUPPORTED_TYPE`·`INVALID_REQUEST`.
    pub fn decode(text: &str) -> Result<Option<ToolsRequest>, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        Self::from_args(id, &cmd, &args)
    }

    /// 다리가 봉투를 한 번만 풀고 명령 이름으로 묶음을 고른 뒤 넘기는 길(`winset` 과 같다).
    pub fn from_parts(id: i64, cmd: &str, args: Object) -> Result<Option<ToolsRequest>, RequestError> {
        Self::from_args(id, cmd, &Args(args))
    }

    fn from_args(id: i64, cmd: &str, args: &Object) -> Result<Option<ToolsRequest>, RequestError> {
        if !is_tools_family(cmd) {
            return Ok(None);
        }
        let command = parse(cmd, args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(Some(ToolsRequest { id, command }))
    }
}

fn parse(cmd: &str, args: &Object) -> Result<ToolsCommand, CoreError> {
    let command = match cmd {
        "tools.pcinfo.get" => ToolsCommand::PcinfoGet,
        "tools.pcinfo.reveal_serial" => ToolsCommand::PcinfoRevealSerial,
        _ => return Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    };
    only_keys(args, &[])?;
    Ok(command)
}

/// 명령 처리 — 부르는 스레드에서 조회한다(대시보드 작업 스레드). `presentation` = 발표 모드가 켜져 있는가(모르면 참).
pub fn handle(probe: &dyn Probe, command: ToolsCommand, presentation: bool) -> Result<Value, CoreError> {
    match command {
        ToolsCommand::PcinfoGet => Ok(get_value(&collect(probe), presentation)),
        ToolsCommand::PcinfoRevealSerial => {
            // 발표 모드면 펌웨어 표를 읽기 전에 거절한다
            if presentation {
                return Err(presentation_refused());
            }
            reveal_value(&collect(probe), presentation)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(text: &str) -> Result<Option<ToolsRequest>, RequestError> {
        ToolsRequest::decode(text)
    }

    #[test]
    fn parses_the_two_pcinfo_commands_and_nothing_else() {
        for name in ToolsCommand::NAMES {
            let r = decode(&format!(r#"{{"v":1,"id":3,"cmd":"{name}"}}"#)).unwrap().unwrap();
            assert_eq!((r.id, r.command.name()), (3, name));
        }
        // 다른 묶음
        assert_eq!(decode(r#"{"v":1,"id":1,"cmd":"modes.list"}"#).unwrap(), None);
        // 앞으로 생길 이름 — 이 회차에는 없다
        for cmd in ["tools.startup.list", "tools.anything", "tools.pcinfo", "tools.pcinfo.get.extra"] {
            let e = decode(&format!(r#"{{"v":1,"id":1,"cmd":"{cmd}"}}"#)).unwrap_err();
            assert_eq!(e.error.code, ErrorCode::UnsupportedType, "{cmd}");
        }
    }

    #[test]
    fn unknown_arguments_are_rejected() {
        let e = decode(r#"{"v":1,"id":1,"cmd":"tools.pcinfo.get","args":{"all":true}}"#).unwrap_err();
        assert_eq!(e.error.code, ErrorCode::InvalidRequest);
        assert!(decode(r#"{"v":1,"id":1,"cmd":"tools.pcinfo.get","args":{}}"#).unwrap().is_some());
    }
}
