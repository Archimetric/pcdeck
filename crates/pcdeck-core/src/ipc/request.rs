//! IF-09 요청 — 화면(막대·대시보드)이 코어에 보내는 명령.
//!
//! 봉투: `{"v":1,"id":<정수>,"cmd":"<이름>","args":{...}}`
//! - `v`: 프로토콜 버전. 1 이 아니면 `UNSUPPORTED_VERSION`.
//! - `id`: 0 ~ 2^53-1 (JavaScript 가 정확히 다루는 범위). 응답에 그대로 돌아간다.
//! - `cmd`: R1 이 구현한 명령만. 그 밖은 `UNSUPPORTED_TYPE` (03 §5.10 의 다른 명령은 해당 회차가 더한다).
//! - `args`: 객체. 인자가 없는 명령은 생략 가능. 모르는 키는 `INVALID_REQUEST`.
//! - 봉투에 모르는 키가 있어도 `INVALID_REQUEST` (엄격 — 화면과 코어가 같이 배포된다).
//! - 크기 상한 256 KiB, 깊이 상한 8.

use crate::error::{CoreError, ErrorCode};
use crate::json::{self, Object, ParseOptions, Value};
use crate::settings;

pub const PROTOCOL_VERSION: i64 = 1;
pub const MAX_REQUEST_BYTES: usize = 256 * 1024;
pub const MAX_REQUEST_DEPTH: usize = 8;
/// JavaScript `Number.MAX_SAFE_INTEGER`.
pub const MAX_ID: i64 = (1 << 53) - 1;
pub const PROCESSES_TOP_DEFAULT: u8 = 5;
pub const PROCESSES_TOP_MAX: u8 = 50;

/// R1 명령 (03 §5.10 표의 개요·프로세스·설정·진단 묶음 중 R1 화면이 쓰는 것).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// `overview.get`
    OverviewGet,
    /// `overview.subscribe` — 이후 값이 바뀔 때 `{"event":"overview",...}` 푸시
    OverviewSubscribe,
    /// `processes.top` — 인자 `n` (1~50, 기본 5)
    ProcessesTop { n: u8 },
    /// `config.get` — 인자 `keys` (생략 시 전체)
    ConfigGet { keys: Option<Vec<String>> },
    /// `config.set` — 인자 `key`, `value`(저장 문자열 그대로)
    ConfigSet { key: String, value: String },
    /// `diagnostics.capabilities`
    DiagnosticsCapabilities,
    /// `safemode.clear` — 안전 모드 해제(다음 시작에 막대 표시, F-01.10 "설정에서 해제"). 인자 없음.
    /// 응답 [`super::Payload::SafeModeCleared`]. 안전 모드가 아니어도 성공(멱등) — `was_active` 로 구분.
    /// 03 §5.10 표에는 아직 없는 명령이다(R1-T1 CTO 결정 ⑦로 R1-T4 가 추가 — 문서 행 추가 대기).
    SafeModeClear,
    /// `config.set` 의 `key = "quarantine_root"` — 소비 모듈(저장공간 엔진)이 금지 위치·분리·이동식 확인을 **저장 전에** 판정하고
    /// 통과하면 저장 + ack 한다(MASTERPLAN-R3 D-10 — 이동식이면 `confirm_removable:true` 필요, 03 정정 대기). 명령 이름은
    /// 그대로 `config.set`(R3-T4). 빈 값 = 보관함 해제.
    ConfigSetQuarantineRoot { value: String, confirm_removable: bool },
}

impl Command {
    pub const NAMES: [&'static str; 7] = [
        "overview.get",
        "overview.subscribe",
        "processes.top",
        "config.get",
        "config.set",
        "diagnostics.capabilities",
        "safemode.clear",
    ];

    pub fn name(&self) -> &'static str {
        match self {
            Command::OverviewGet => "overview.get",
            Command::OverviewSubscribe => "overview.subscribe",
            Command::ProcessesTop { .. } => "processes.top",
            Command::ConfigGet { .. } => "config.get",
            Command::ConfigSet { .. } => "config.set",
            Command::DiagnosticsCapabilities => "diagnostics.capabilities",
            Command::SafeModeClear => "safemode.clear",
            Command::ConfigSetQuarantineRoot { .. } => "config.set",
        }
    }

    fn args(&self) -> Option<Object> {
        let mut o = Object::new();
        match self {
            Command::OverviewGet
            | Command::OverviewSubscribe
            | Command::DiagnosticsCapabilities
            | Command::SafeModeClear => {
                return None;
            }
            Command::ProcessesTop { n } => {
                o.insert("n".into(), Value::from(u32::from(*n)));
            }
            Command::ConfigGet { keys } => {
                let Some(keys) = keys else { return None };
                o.insert("keys".into(), Value::Array(keys.iter().map(|k| Value::from(k.as_str())).collect()));
            }
            Command::ConfigSet { key, value } => {
                o.insert("key".into(), Value::from(key.as_str()));
                o.insert("value".into(), Value::from(value.as_str()));
            }
            Command::ConfigSetQuarantineRoot { value, confirm_removable } => {
                o.insert("key".into(), Value::from(crate::settings::defs::QUARANTINE_ROOT_KEY));
                o.insert("value".into(), Value::from(value.as_str()));
                if *confirm_removable {
                    o.insert("confirm_removable".into(), Value::from(true));
                }
            }
        }
        Some(o)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub id: i64,
    pub command: Command,
}

/// 해석 실패. `id` 를 읽었으면 응답에 실어 보낸다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestError {
    pub id: Option<i64>,
    pub error: CoreError,
}

impl Request {
    pub fn to_json(&self) -> String {
        let mut o = Object::new();
        o.insert("v".into(), Value::from(PROTOCOL_VERSION));
        o.insert("id".into(), Value::from(self.id));
        o.insert("cmd".into(), Value::from(self.command.name()));
        if let Some(args) = self.command.args() {
            o.insert("args".into(), Value::Object(args));
        }
        json::to_string(&Value::Object(o))
    }

    pub fn decode(text: &str) -> Result<Request, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        super::tools::refuse_off_dashboard(id, &cmd, &args)?; // 대시보드 전용 문지기(R12 M-6)
        let command = parse_command(&cmd, &args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(Request { id, command })
    }
}

/// 해석한 인자 — 버릴 때 모든 글자 값을 0 으로 덮는다(보안 검토 S4-07). 묶음 해석기가 "내 것 아님"·인자 오류로 돌아가도 사본이
/// 남지 않게 코어의 모든 해석기는 [`envelope`] 로 이것을 받는다. 명령은 필요한 값을 복사해 가므로 지워도 된다.
pub struct Args(pub Object);

impl std::ops::Deref for Args {
    type Target = Object;
    fn deref(&self) -> &Object {
        &self.0
    }
}

impl std::ops::DerefMut for Args {
    fn deref_mut(&mut self) -> &mut Object {
        &mut self.0
    }
}

impl Args {
    /// 모든 글자 값을 0 으로 덮는다(키는 그대로) — `Drop` 이 부른다.
    pub fn wipe(&mut self) {
        for v in self.0.values_mut() {
            super::peers::wipe_value(v);
        }
    }
}

impl Drop for Args {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// [`decode_envelope`] 와 같되 인자를 [`Args`](버릴 때 지움)로 준다 — 코어의 묶음 해석기용.
pub fn envelope(text: &str) -> Result<(i64, String, Args), RequestError> {
    decode_envelope(text).map(|(id, cmd, args)| (id, cmd, Args(args)))
}

/// 봉투 검사(크기·깊이·`v`·`id`·`cmd`·`args`) — 모든 명령 묶음이 같이 쓴다. 반환: (id, cmd, args). 봉투가 틀려 오류로 돌아갈 때는 이미
/// 풀어 둔 값(인자 포함)을 지운다(S4-07). 성공 때 돌려준 인자의 위생은 받는 쪽 몫 — 코어 해석기는 [`envelope`] 를 쓴다.
pub fn decode_envelope(text: &str) -> Result<(i64, String, Object), RequestError> {
    let opts = ParseOptions { max_depth: MAX_REQUEST_DEPTH, max_bytes: MAX_REQUEST_BYTES, allow_bom: false };
    let mut value =
        json::parse_with(text, &opts).map_err(|e| RequestError { id: None, error: CoreError::invalid_text(e.kind.key()) })?;
    let r = envelope_parts(&mut value);
    // 성공이면 남은 값은 v·id·cmd 뿐(인자는 꺼냈다), 실패면 인자까지 남아 있을 수 있다 — 어느 쪽이든 지운다
    super::peers::wipe_value(&mut value);
    r
}

fn envelope_parts(value: &mut Value) -> Result<(i64, String, Object), RequestError> {
    let bad = |id: Option<i64>, key: &'static str| RequestError { id, error: CoreError::invalid_text(key) };
    let Value::Object(env) = value else {
        return Err(bad(None, "request.not_object"));
    };
    let id = match env.get("id") {
        Some(v) => match v.as_i64() {
            Some(n) if (0..=MAX_ID).contains(&n) => n,
            _ => return Err(bad(None, "request.id_range")),
        },
        None => return Err(bad(None, "request.id_missing")),
    };
    let id_some = Some(id);
    if env.keys().any(|k| !matches!(k.as_str(), "v" | "id" | "cmd" | "args")) {
        return Err(bad(id_some, "request.unknown_field"));
    }
    if env.get("v").and_then(Value::as_i64) != Some(PROTOCOL_VERSION) {
        return Err(RequestError {
            id: id_some,
            error: CoreError::text(ErrorCode::UnsupportedVersion, "request.unsupported_version"),
        });
    }
    let Some(cmd) = env.get("cmd").and_then(Value::as_str) else {
        return Err(bad(id_some, "request.cmd_string"));
    };
    let cmd = cmd.to_owned();
    let args = match env.remove("args") {
        None => Object::new(),
        Some(Value::Object(o)) => o,
        Some(mut other) => {
            super::peers::wipe_value(&mut other);
            return Err(bad(id_some, "request.args_object"));
        }
    };
    Ok((id, cmd, args))
}

fn only_keys(args: &Object, allowed: &[&str]) -> Result<(), CoreError> {
    if args.keys().any(|k| !allowed.contains(&k.as_str())) {
        return Err(CoreError::invalid_text("request.args_unknown_key"));
    }
    Ok(())
}

fn parse_command(cmd: &str, args: &Object) -> Result<Command, CoreError> {
    match cmd {
        "overview.get" | "overview.subscribe" | "diagnostics.capabilities" | "safemode.clear" => {
            only_keys(args, &[])?;
            Ok(match cmd {
                "overview.get" => Command::OverviewGet,
                "overview.subscribe" => Command::OverviewSubscribe,
                "safemode.clear" => Command::SafeModeClear,
                _ => Command::DiagnosticsCapabilities,
            })
        }
        "processes.top" => {
            only_keys(args, &["n"])?;
            let n = match args.get("n") {
                None => PROCESSES_TOP_DEFAULT,
                Some(v) => match v.as_i64() {
                    Some(n) if (1..=i64::from(PROCESSES_TOP_MAX)).contains(&n) => n as u8,
                    _ => return Err(CoreError::invalid_text("request.n_50")),
                },
            };
            Ok(Command::ProcessesTop { n })
        }
        "config.get" => {
            only_keys(args, &["keys"])?;
            let keys = match args.get("keys") {
                None => None,
                Some(Value::Array(items)) => {
                    let mut keys = Vec::with_capacity(items.len());
                    for item in items {
                        match item.as_str() {
                            Some(k) if settings::def(k).is_some() => keys.push(k.to_owned()),
                            _ => return Err(CoreError::invalid_text("settings.unknown_key")),
                        }
                    }
                    Some(keys)
                }
                Some(_) => return Err(CoreError::invalid_text("request.keys_string_array")),
            };
            Ok(Command::ConfigGet { keys })
        }
        "config.set" => {
            only_keys(args, &["key", "value", "confirm_removable"])?;
            let key = args.get("key").and_then(Value::as_str);
            let value = args.get("value").and_then(Value::as_str);
            let confirm = match args.get("confirm_removable") {
                None => None,
                Some(Value::Bool(b)) => Some(*b),
                Some(_) => return Err(CoreError::invalid_text("request.confirm_removable_bool")),
            };
            match (key, value) {
                (Some(k), Some(v)) if k == crate::settings::defs::QUARANTINE_ROOT_KEY => {
                    Ok(Command::ConfigSetQuarantineRoot { value: v.to_owned(), confirm_removable: confirm.unwrap_or(false) })
                }
                (Some(_), Some(_)) if confirm.is_some() => {
                    Err(CoreError::invalid_text("request.confirm_removable_root_only"))
                }
                (Some(k), Some(v)) => Ok(Command::ConfigSet { key: k.to_owned(), value: v.to_owned() }),
                _ => Err(CoreError::invalid_text("request.key_value_string")),
            }
        }
        _ => Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    }
}
