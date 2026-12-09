//! IF-09 업데이트 명령 (03 §5.10 "업데이트" 행, SPEC-R6 §4.5·§5, 조각 S6) — 대시보드 설정 탭의 "업데이트" 칸과 재시작 배너만 쓴다.
//! 이 파일은 파일·레지스트리·네트워크·프로세스에 직접 닿지 않는다 — 해석, 응답 모양, 문구, "설치된 버전 ↔ 실행 중 버전" 판정(순수 함수)만.
//! 처리 대상은 [`crate::update::service::UpdateHandle`] 이고, 설치기 시작·앱 종료·다시 시작은 앱(`dashboard/update_job.rs`)이 한다.
//!
//! | 명령 | 인자 | 응답 `ok` | 오류 |
//! |---|---|---|---|
//! | `update.status` | 없음 | [`status_value`] — SPEC §4.5 의 `{enabled, source_set, state, current, offered?, notes_ko?, last_check_ms?, reason_ko?}` + `notice_ko`·`can_install`·`installed`·`placement`·`restart_needed`(S6 추가) | `LOCAL_REFUSED`(업데이트 서비스 없음 — 안전 모드·시작 실패) |
//! | `update.check` | 없음 | [`check_value`] `{result, message_ko}` — `result` = `started`·`off`·`no_source`·`too_soon`·`busy` | `LOCAL_REFUSED` |
//! | `update.install` | `version`(= `status.offered`) | [`install_value`] `{result, message_ko}` — `started`(내려받기 시작)·`launching`(설치 파일이 준비돼 설치기를 띄우고 앱이 종료한다)·`launch_failed`·`off`·`not_offered`·`busy` | `INVALID_REQUEST`(버전 모양)·`LOCAL_REFUSED` |
//! | `update.restart` | 없음 | [`restart_value`] `{result, message_ko}` — `restarting`(앱이 정상 종료한 뒤 설치 폴더의 `pcdeck.exe` 를 시작)·`not_possible` | `LOCAL_REFUSED` |
//!
//! **이 명령들은 화면에서만 들어온다** — 기기 간 메시지 처리기·패널에는 대응 경로가 없다(`peers::types::MsgType` 는 닫힌 열거형이고 이 이름이
//! 없다. 코어 `decode_any` 도 모르는 명령으로 거절한다). 경로·주소·배포처를 인자로 받지 않는다(`version` 뿐 — 모양 검사 통과한 `x.y.z`).
//! `update.install` 은 목록의 어떤 필드도 실행하지 않는다 — 앱은 **자기가 내려받아 대조를 마친 파일**만 설치기로 띄운다(F-00.15).

use super::modes::only_keys;
use super::request::{Args, RequestError, envelope};
use crate::error::{CoreError, ErrorCode};
use crate::json::{Object, Value};
use crate::update::service::{CheckRequest, InstallRequest};
use crate::update::state::{State, UpdateStatus};
use crate::update::version::Version;

/// 화면 문구 (03 `[R6 S6]` 줄 원문 — 시험이 03 과 대조한다). 원본 = 문구 표 `resp_update.rs`, 여기는 그 한국어(앱 크레이트 호환). `x.y.z` 는 버전 자리표시자.
pub mod text {
    use crate::i18n::table::resp_update as u;

    /// 설정 탭 맨 위 고정 줄(스위치 없음)
    pub const TELEMETRY: &str = u::TELEMETRY.ko;
    pub const CARD_TITLE: &str = u::CARD_TITLE.ko;
    pub const SWITCH_LABEL: &str = u::SWITCH_LABEL.ko;
    /// SPEC-R6 §4.4 `[R-9]` 원문
    pub const SWITCH_HINT: &str = u::SWITCH_HINT.ko;
    pub const STATUS_NO_SOURCE: &str = u::STATUS_NO_SOURCE.ko;
    pub const STATUS_OFF: &str = u::STATUS_OFF.ko;
    pub const STATUS_NEVER: &str = u::STATUS_NEVER.ko;
    pub const STATUS_CHECKING: &str = u::STATUS_CHECKING.ko;
    pub const STATUS_UP_TO_DATE: &str = u::STATUS_UP_TO_DATE.ko;
    pub const LAST_CHECK: &str = u::LAST_CHECK.ko;
    pub const STATUS_AVAILABLE: &str = u::STATUS_AVAILABLE.ko;
    pub const NOTES_LABEL: &str = u::NOTES_LABEL.ko;
    pub const STATUS_DOWNLOADING: &str = u::STATUS_DOWNLOADING.ko;
    pub const STATUS_READY: &str = u::STATUS_READY.ko;
    pub const STATUS_LATER: &str = u::STATUS_LATER.ko;
    /// 설치 파일은 받았는데 설치기를 시작하지 못함(앱은 종료하지 않는다)
    pub const LAUNCH_FAILED: &str = u::LAUNCH_FAILED.ko;
    pub const BTN_CHECK: &str = u::BTN_CHECK.ko;
    pub const BTN_INSTALL: &str = u::BTN_INSTALL.ko;
    pub const BTN_LATER: &str = u::BTN_LATER.ko;
    pub const BTN_RESTART: &str = u::BTN_RESTART.ko;
    pub const RUNNING_VERSION: &str = u::RUNNING_VERSION.ko;
    pub const INSTALLED_VERSION: &str = u::INSTALLED_VERSION.ko;
    pub const NOT_INSTALLED: &str = u::NOT_INSTALLED.ko;
    pub const ELSEWHERE: &str = u::ELSEWHERE.ko;
    /// 재시작 배너(N-18, SPEC-R6 §5)
    pub const BANNER: &str = u::BANNER.ko;
    pub const CHECK_TOO_SOON: &str = u::CHECK_TOO_SOON.ko;
    pub const CHECK_BUSY: &str = u::CHECK_BUSY.ko;
    pub const INSTALL_OFF: &str = u::INSTALL_OFF.ko;
    pub const INSTALL_NOT_OFFERED: &str = u::INSTALL_NOT_OFFERED.ko;
    pub const INSTALL_BUSY: &str = u::INSTALL_BUSY.ko;
    pub const RESTART_NOT_POSSIBLE: &str = u::RESTART_NOT_POSSIBLE.ko;
    /// 업데이트 서비스가 없는 실행(안전 모드·시작 실패)
    pub const UNAVAILABLE: &str = u::UNAVAILABLE.ko;

    /// 화면(`update-text.js`)이 같은 글자로 가진 문구 전부 — 시험이 03·JS 와 대조하는 표.
    pub const ALL: [&str; 34] = [
        TELEMETRY,
        CARD_TITLE,
        SWITCH_LABEL,
        SWITCH_HINT,
        STATUS_NO_SOURCE,
        STATUS_OFF,
        STATUS_NEVER,
        STATUS_CHECKING,
        STATUS_UP_TO_DATE,
        LAST_CHECK,
        STATUS_AVAILABLE,
        NOTES_LABEL,
        STATUS_DOWNLOADING,
        STATUS_READY,
        STATUS_LATER,
        LAUNCH_FAILED,
        BTN_CHECK,
        BTN_INSTALL,
        BTN_LATER,
        BTN_RESTART,
        RUNNING_VERSION,
        INSTALLED_VERSION,
        NOT_INSTALLED,
        ELSEWHERE,
        BANNER,
        CHECK_TOO_SOON,
        CHECK_BUSY,
        INSTALL_OFF,
        INSTALL_NOT_OFFERED,
        INSTALL_BUSY,
        RESTART_NOT_POSSIBLE,
        UNAVAILABLE,
        // 본체 응답이 싣는 사유 문구(`update/state.rs` — 03 IF-07 사용자 문구 행과 같은 글자)는 화면이 그대로 보여 주므로 여기 두지 않는다
        crate::update::state::text::DISK,
        crate::update::state::text::STREAK,
    ];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateCommand {
    Status,
    Check,
    Install { version: String },
    Restart,
}

impl UpdateCommand {
    pub const NAMES: [&'static str; 4] = ["update.status", "update.check", "update.install", "update.restart"];

    pub fn name(&self) -> &'static str {
        match self {
            UpdateCommand::Status => "update.status",
            UpdateCommand::Check => "update.check",
            UpdateCommand::Install { .. } => "update.install",
            UpdateCommand::Restart => "update.restart",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateRequest {
    pub id: i64,
    pub command: UpdateCommand,
}

/// 이 묶음의 명령 이름인가(`update.` 로 시작).
pub fn is_update_family(cmd: &str) -> bool {
    cmd.starts_with("update.")
}

impl UpdateRequest {
    /// 다른 묶음이면 `Ok(None)`, 이 묶음인데 모르는 명령·인자 오류면 `UNSUPPORTED_TYPE`·`INVALID_REQUEST`.
    pub fn decode(text: &str) -> Result<Option<UpdateRequest>, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        Self::from_args(id, &cmd, &args)
    }

    /// 다리가 봉투를 한 번만 풀고 명령 이름으로 묶음을 고른 뒤 넘기는 길.
    pub fn from_parts(id: i64, cmd: &str, args: Object) -> Result<Option<UpdateRequest>, RequestError> {
        let args = Args(args);
        Self::from_args(id, cmd, &args)
    }

    fn from_args(id: i64, cmd: &str, args: &Object) -> Result<Option<UpdateRequest>, RequestError> {
        if !is_update_family(cmd) {
            return Ok(None);
        }
        let command = parse(cmd, args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(Some(UpdateRequest { id, command }))
    }
}

fn parse(cmd: &str, args: &Object) -> Result<UpdateCommand, CoreError> {
    match cmd {
        "update.status" => only_keys(args, &[]).map(|()| UpdateCommand::Status),
        "update.check" => only_keys(args, &[]).map(|()| UpdateCommand::Check),
        "update.restart" => only_keys(args, &[]).map(|()| UpdateCommand::Restart),
        "update.install" => {
            only_keys(args, &["version"])?;
            match args.get("version") {
                Some(Value::String(s)) if Version::parse(s).is_some() => Ok(UpdateCommand::Install { version: s.clone() }),
                Some(Value::String(_)) => Err(CoreError::invalid_text("request.version_shape")),
                Some(_) => Err(CoreError::invalid_text("request.version_string")),
                None => Err(CoreError::invalid_text("request.version_required")),
            }
        }
        _ => Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    }
}

/// 업데이트 서비스가 없을 때(안전 모드·시작 실패) → `LOCAL_REFUSED`.
pub fn unavailable() -> CoreError {
    CoreError::text(ErrorCode::LocalRefused, crate::i18n::table::resp_update::UNAVAILABLE.key)
}

// ---------------------------------------------------------------- 설치된 버전 ↔ 실행 중 버전 (SPEC-R6 §5, N-18)

/// 앱이 읽어 온 사실(원문) — 레지스트리·실행 파일 경로를 읽는 일은 앱이 하고, 판정은 [`judge`] 가 한다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstallFacts {
    /// 제거 항목 `DisplayVersion`(없거나 못 읽으면 `None`)
    pub installed_version: Option<String>,
    /// 제거 항목 `InstallLocation`
    pub install_location: Option<String>,
    /// 지금 실행 중인 `pcdeck.exe` 가 든 폴더
    pub running_dir: Option<String>,
}

/// 실행 위치 판정.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// 설치 정보(제거 항목의 올바른 `DisplayVersion`)가 없다 — 직접 실행
    NoInfo,
    /// 설치 폴더에서 실행 중
    Here,
    /// 설치 정보는 있는데 다른 폴더에서 실행 중(개발 빌드·내려받은 폴더 등)
    Elsewhere,
}

impl Placement {
    pub fn as_str(self) -> &'static str {
        match self {
            Placement::NoInfo => "none",
            Placement::Here => "here",
            Placement::Elsewhere => "elsewhere",
        }
    }
}

/// 판정 결과(배너·버전 두 줄·"설치되지 않은 위치" 줄의 근거).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstallView {
    pub installed: Option<Version>,
    pub placement: Placement,
    /// 설치 폴더에서 실행 중인데 설치된 버전 ≠ 실행 중 버전 → "다시 시작해야 새 버전이 적용됩니다" 배너
    pub restart_needed: bool,
}

/// 폴더 경로 비교용 정규화 — `/`→`\`, `\\?\` 접두 제거, 끝 구분자 제거, 대소문자 무시.
fn norm_dir(s: &str) -> String {
    let t = s.replace('/', "\\");
    let t = t.strip_prefix(r"\\?\").unwrap_or(&t);
    t.trim_end_matches('\\').to_lowercase()
}

/// 배너 판정(SPEC-R6 §5): 설치된 버전은 제거 항목 `DisplayVersion`(모양이 `x.y.z` 일 때만 — 아니면 설치 정보 없음), 실행 중 버전은 빌드 상수.
/// 같은 폴더에서 실행 중이고 둘이 다를 때만 배너. 다른 폴더에서 실행 중이면 배너 대신 "설치되지 않은 위치에서 실행 중" 한 줄(`Placement::Elsewhere`).
pub fn judge(running: Version, facts: &InstallFacts) -> InstallView {
    let Some(installed) = facts.installed_version.as_deref().and_then(Version::parse) else {
        return InstallView { installed: None, placement: Placement::NoInfo, restart_needed: false };
    };
    let here = match (facts.install_location.as_deref(), facts.running_dir.as_deref()) {
        (Some(loc), Some(dir)) => {
            let (a, b) = (norm_dir(loc), norm_dir(dir));
            !a.is_empty() && a == b
        }
        _ => false,
    };
    if here {
        InstallView { installed: Some(installed), placement: Placement::Here, restart_needed: installed != running }
    } else {
        InstallView { installed: Some(installed), placement: Placement::Elsewhere, restart_needed: false }
    }
}

// ---------------------------------------------------------------- 응답 모양

/// 앱이 더하는 사실 — 설치기 시작에 실패해 준비 파일을 쥐고 있는가 + 설치 판정.
#[derive(Clone, Copy, Debug)]
pub struct StatusExtra {
    pub launch_failed: bool,
    pub view: InstallView,
}

/// `update.status` 응답. `launch_failed` 면 상태를 `failed`·사유를 [`text::LAUNCH_FAILED`] 로 보인다(준비 파일은 앱이 쥐고 있어 [지금 설치] 를 다시 누를 수 있다).
pub fn status_value(s: &UpdateStatus, x: &StatusExtra) -> Value {
    let (state, reason) = if x.launch_failed {
        ("failed", Some(crate::i18n::table::resp_update::LAUNCH_FAILED))
    } else {
        (s.state.as_str(), s.reason_text())
    };
    // 같은 사유 연속 안내는 한 가지뿐(`update::state::text::STREAK`)
    let notice = s.notice_ko.map(|_| crate::i18n::table::resp_update::STREAK);
    let can_install = s.offered.is_some() && (x.launch_failed || matches!(s.state, State::Available | State::Ready));
    Value::object([
        ("enabled", Value::from(s.enabled)),
        ("source_set", Value::from(s.source_set)),
        ("state", Value::from(state)),
        ("current", Value::from(s.current.to_string())),
        ("offered", Value::from(s.offered.map(|v| v.to_string()))),
        // 변경 내용은 배포 목록이 싣는 글(한국어 한 가지 — 매니페스트 `notes_ko`)이라 두 칸이 같은 글이다
        ("notes", Value::from(s.notes_ko.clone())),
        ("notes_ko", Value::from(s.notes_ko.clone())),
        ("last_check_ms", Value::from(s.last_check_ms)),
        ("reason", Value::from(reason.map(|t| t.now()))),
        ("reason_ko", Value::from(reason.map(|t| t.ko))),
        ("notice", Value::from(notice.map(|t| t.now()))),
        ("notice_ko", Value::from(s.notice_ko)),
        ("can_install", Value::from(can_install)),
        ("installed", Value::from(x.view.installed.map(|v| v.to_string()))),
        ("placement", Value::from(x.view.placement.as_str())),
        ("restart_needed", Value::from(x.view.restart_needed)),
    ])
}

fn result_value(result: &str, message: Option<crate::i18n::Text>) -> Value {
    Value::object([
        ("result", Value::from(result)),
        ("message", Value::from(message.map(|t| t.now()))),
        ("message_ko", Value::from(message.map(|t| t.ko))),
    ])
}

/// `update.check` 응답.
pub fn check_value(r: CheckRequest) -> Value {
    match r {
        CheckRequest::Started => result_value("started", None),
        CheckRequest::Off => result_value("off", Some(crate::i18n::table::resp_update::STATUS_OFF)),
        CheckRequest::NoSource => result_value("no_source", Some(crate::i18n::table::resp_update::STATUS_NO_SOURCE)),
        CheckRequest::TooSoon => result_value("too_soon", Some(crate::i18n::table::resp_update::CHECK_TOO_SOON)),
        CheckRequest::Busy => result_value("busy", Some(crate::i18n::table::resp_update::CHECK_BUSY)),
    }
}

/// `update.install` 응답. `Ready`(설치 파일이 이미 준비됨)는 앱이 설치기를 띄운 결과로 [`install_launch_value`] 를 쓴다 — 여기서는 `launching` 으로 둔다.
pub fn install_value(r: InstallRequest) -> Value {
    match r {
        InstallRequest::Started => result_value("started", None),
        InstallRequest::Ready => result_value("launching", None),
        InstallRequest::Off => result_value("off", Some(crate::i18n::table::resp_update::INSTALL_OFF)),
        InstallRequest::NotOffered => result_value("not_offered", Some(crate::i18n::table::resp_update::INSTALL_NOT_OFFERED)),
        InstallRequest::Busy => result_value("busy", Some(crate::i18n::table::resp_update::INSTALL_BUSY)),
    }
}

/// 설치기를 띄운 결과(앱이 알려 준다): 시작했으면 `launching`, 못 했으면 `launch_failed`(앱은 종료하지 않는다).
pub fn install_launch_value(started: bool) -> Value {
    if started { result_value("launching", None) } else { result_value("launch_failed", Some(crate::i18n::table::resp_update::LAUNCH_FAILED)) }
}

/// `update.restart` 응답.
pub fn restart_value(restarting: bool) -> Value {
    if restarting { result_value("restarting", None) } else { result_value("not_possible", Some(crate::i18n::table::resp_update::RESTART_NOT_POSSIBLE)) }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn dec(t: &str) -> Result<Option<UpdateRequest>, RequestError> {
        UpdateRequest::decode(t)
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn parses_commands_and_rejects_bad_args() {
        assert_eq!(dec(r#"{"v":1,"id":1,"cmd":"summary.preview"}"#).unwrap(), None);
        let ok = |t: &str| dec(t).unwrap().unwrap().command;
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"update.status"}"#), UpdateCommand::Status);
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"update.check"}"#), UpdateCommand::Check);
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"update.restart"}"#), UpdateCommand::Restart);
        assert_eq!(
            ok(r#"{"v":1,"id":2,"cmd":"update.install","args":{"version":"1.2.3"}}"#),
            UpdateCommand::Install { version: "1.2.3".to_owned() }
        );
        for t in [
            r#"{"v":1,"id":1,"cmd":"update.status","args":{"x":1}}"#,
            r#"{"v":1,"id":1,"cmd":"update.check","args":{"force":true}}"#,
            r#"{"v":1,"id":1,"cmd":"update.restart","args":{"path":"C:\\x"}}"#,
            r#"{"v":1,"id":1,"cmd":"update.install"}"#,
            r#"{"v":1,"id":1,"cmd":"update.install","args":{"version":7}}"#,
            r#"{"v":1,"id":1,"cmd":"update.install","args":{"version":"1.2"}}"#,
            r#"{"v":1,"id":1,"cmd":"update.install","args":{"version":"v1.2.3"}}"#,
            r#"{"v":1,"id":1,"cmd":"update.install","args":{"version":"1.2.3 "}}"#,
            r#"{"v":1,"id":1,"cmd":"update.install","args":{"version":"1.2.3","url":"https://x"}}"#,
            r#"{"v":1,"id":1,"cmd":"update.install","args":{"version":"1.2.3","path":"C:\\setup.exe"}}"#,
        ] {
            let e = dec(t).unwrap_err();
            assert_eq!((e.id, e.error.code), (Some(1), ErrorCode::InvalidRequest), "{t}");
        }
        assert_eq!(dec(r#"{"v":1,"id":1,"cmd":"update.apply"}"#).unwrap_err().error.code, ErrorCode::UnsupportedType);
    }

    #[test]
    fn the_core_decoder_and_the_peer_message_table_do_not_know_these_commands() {
        // 기기 간 경로: 메시지 종류는 닫힌 열거형이고 업데이트 명령 이름이 없다
        for name in UpdateCommand::NAMES {
            assert!(crate::peers::types::MsgType::parse(name).is_none(), "{name}");
        }
        // 막대·패널 쪽 해석기(`decode_any`)는 모르는 명령으로 거절한다
        for name in UpdateCommand::NAMES {
            let e = super::super::decode_any(&format!(r#"{{"v":1,"id":1,"cmd":"{name}"}}"#)).unwrap_err();
            assert_eq!(e.error.code, ErrorCode::UnsupportedType, "{name}");
        }
        // 패널(위젯) 해석기도 모른다
        for name in UpdateCommand::NAMES {
            let t = format!(r#"{{"v":1,"id":1,"cmd":"{name}"}}"#);
            let e = super::super::widgets::decode_widget_any(&t).unwrap_err();
            assert_eq!(e.error.code, ErrorCode::UnsupportedType, "{name}");
        }
    }

    fn facts(installed: Option<&str>, loc: Option<&str>, dir: Option<&str>) -> InstallFacts {
        InstallFacts { installed_version: installed.map(str::to_owned), install_location: loc.map(str::to_owned), running_dir: dir.map(str::to_owned) }
    }

    #[test]
    fn banner_rule() {
        let run = v("0.1.0");
        let here = r"C:\Users\x\AppData\Local\Programs\pcdeck";
        // 같은 폴더 + 같은 버전 = 배너 없음, 다르면 배너
        let same = judge(run, &facts(Some("0.1.0"), Some(here), Some(here)));
        assert_eq!((same.placement, same.restart_needed, same.installed), (Placement::Here, false, Some(v("0.1.0"))));
        let newer = judge(run, &facts(Some("0.2.0"), Some(here), Some(here)));
        assert_eq!((newer.placement, newer.restart_needed, newer.installed), (Placement::Here, true, Some(v("0.2.0"))));
        // 설치된 버전이 더 낮아도 "다르다" = 배너(실행 중 ≠ 설치됨)
        assert!(judge(v("0.3.0"), &facts(Some("0.2.0"), Some(here), Some(here))).restart_needed);
        // 대소문자·구분자·끝 `\`·`\\?\` 접두 무시
        assert!(judge(run, &facts(Some("0.2.0"), Some(&format!("{here}\\")), Some(&here.to_uppercase().replace('\\', "/")))).restart_needed);
        assert!(judge(run, &facts(Some("0.2.0"), Some(here), Some(&format!(r"\\?\{here}")))).restart_needed);
        // 다른 폴더에서 실행 중 = 배너 대신 "설치되지 않은 위치"
        let other = judge(run, &facts(Some("0.2.0"), Some(here), Some(r"C:\dev\pcdeck\target\debug")));
        assert_eq!((other.placement, other.restart_needed, other.installed), (Placement::Elsewhere, false, Some(v("0.2.0"))));
        // 접두사만 같은 폴더는 같은 폴더가 아니다
        assert_eq!(judge(run, &facts(Some("0.2.0"), Some(here), Some(&format!("{here}-old")))).placement, Placement::Elsewhere);
        assert_eq!(judge(run, &facts(Some("0.2.0"), Some(here), Some(&format!("{here}\\sub")))).placement, Placement::Elsewhere);
        // 설치 위치를 모르면(제거 항목에 없음·실행 파일 경로를 못 읽음) 다시 시작할 곳을 모른다 → 배너 없음
        assert_eq!(judge(run, &facts(Some("0.2.0"), None, Some(here))).placement, Placement::Elsewhere);
        assert_eq!(judge(run, &facts(Some("0.2.0"), Some(here), None)).placement, Placement::Elsewhere);
        assert_eq!(judge(run, &facts(Some("0.2.0"), Some(""), Some(""))).placement, Placement::Elsewhere);
        // 설치 정보 없음 = 제거 항목이 없거나 DisplayVersion 모양이 틀림 → 직접 실행, 배너 없음
        for bad in [None, Some(""), Some("2"), Some("v0.2.0"), Some("0.2.0.1"), Some("0.2.0\n"), Some("<script>")] {
            let n = judge(run, &facts(bad, Some(here), Some(here)));
            assert_eq!((n.placement, n.restart_needed, n.installed), (Placement::NoInfo, false, None), "{bad:?}");
        }
    }

    fn status(state: State, offered: Option<&str>) -> UpdateStatus {
        UpdateStatus {
            enabled: true,
            source_set: true,
            state,
            current: v("0.1.0"),
            offered: offered.map(v),
            notes_ko: offered.map(|_| "첫 줄\n둘째 줄".to_owned()),
            last_check_ms: Some(5),
            problem: None,
            notice_ko: None,
        }
    }

    fn view() -> InstallView {
        InstallView { installed: Some(v("0.1.0")), placement: Placement::Here, restart_needed: false }
    }

    #[test]
    fn status_reply_shape_and_launch_failure_override() {
        let s = status(State::Available, Some("0.2.0"));
        let ok = status_value(&s, &StatusExtra { launch_failed: false, view: view() });
        let get = |k: &str| ok.get(k).unwrap_or_else(|| panic!("키 {k} 없음"));
        assert_eq!(get("state").as_str(), Some("available"));
        assert_eq!(get("offered").as_str(), Some("0.2.0"));
        assert_eq!(get("notes_ko").as_str(), Some("첫 줄\n둘째 줄"));
        assert_eq!(get("can_install").as_bool(), Some(true));
        assert_eq!(get("installed").as_str(), Some("0.1.0"));
        assert_eq!(get("placement").as_str(), Some("here"));
        assert_eq!(get("restart_needed").as_bool(), Some(false));
        assert!(get("reason_ko").is_null());
        // 준비됐으면 [지금 설치] 가능, 확인 중·최신이면 불가
        assert_eq!(status_value(&status(State::Ready, Some("0.2.0")), &StatusExtra { launch_failed: false, view: view() }).get("can_install").and_then(Value::as_bool), Some(true));
        for (st, offered) in [(State::Checking, None), (State::Idle, None), (State::Downloading, Some("0.2.0")), (State::Failed, None)] {
            let can = status_value(&status(st, offered), &StatusExtra { launch_failed: false, view: view() });
            assert_eq!(can.get("can_install").and_then(Value::as_bool), Some(false), "{st:?}");
        }
        // 설치기 시작 실패: 상태 failed + 사유, 준비 파일을 쥐고 있으니 다시 누를 수 있다
        let failed = status_value(&status(State::Ready, Some("0.2.0")), &StatusExtra { launch_failed: true, view: view() });
        assert_eq!(failed.get("state").and_then(Value::as_str), Some("failed"));
        assert_eq!(failed.get("reason_ko").and_then(Value::as_str), Some(text::LAUNCH_FAILED));
        assert_eq!(failed.get("can_install").and_then(Value::as_bool), Some(true));
        // 주소·경로·배포처 이름 같은 값은 응답에 없다
        let keys: Vec<&str> = ok.as_object().unwrap().iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys.len(), 16, "{keys:?}"); // R13 T-B4a: 언어 중립 칸 notes·reason·notice 가 더해짐
        for k in keys {
            assert!(!k.contains("url") && !k.contains("path") && !k.contains("owner") && !k.contains("host"), "{k}");
        }
    }

    #[test]
    fn command_reply_messages() {
        let m = |v: &Value| (v.get("result").and_then(Value::as_str).map(str::to_owned), v.get("message_ko").and_then(Value::as_str).map(str::to_owned));
        assert_eq!(m(&check_value(CheckRequest::Started)), (Some("started".into()), None));
        assert_eq!(m(&check_value(CheckRequest::TooSoon)), (Some("too_soon".into()), Some(text::CHECK_TOO_SOON.into())));
        assert_eq!(m(&check_value(CheckRequest::NoSource)).1.as_deref(), Some(text::STATUS_NO_SOURCE));
        assert_eq!(m(&install_value(InstallRequest::Started)).0.as_deref(), Some("started"));
        assert_eq!(m(&install_value(InstallRequest::Ready)).0.as_deref(), Some("launching"));
        assert_eq!(m(&install_value(InstallRequest::NotOffered)).1.as_deref(), Some(text::INSTALL_NOT_OFFERED));
        assert_eq!(m(&install_launch_value(false)), (Some("launch_failed".into()), Some(text::LAUNCH_FAILED.into())));
        assert_eq!(m(&restart_value(true)), (Some("restarting".into()), None));
        assert_eq!(m(&restart_value(false)).0.as_deref(), Some("not_possible"));
        assert_eq!(unavailable().code, ErrorCode::LocalRefused);
    }

    #[test]
    fn texts_are_unique_and_clean() {
        let mut seen = std::collections::BTreeSet::new();
        for t in text::ALL {
            assert!(seen.insert(t), "중복 문구 {t}");
            assert!(!t.is_empty() && !t.contains('\n'), "{t}");
        }
        assert!(text::STATUS_AVAILABLE.contains("x.y.z") && text::RUNNING_VERSION.contains("x.y.z"));
    }
}
