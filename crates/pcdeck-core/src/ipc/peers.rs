//! IF-09 내 기기 명령 (03 §5.10 기기 행 + MASTERPLAN-R5 D-12 + 사양 §17 P-18, R5-T6) — 요청 해석·처리·응답 모양. T7a 계약.
//!
//! | 명령 | 인자 | 응답 `ok` |
//! |---|---|---|
//! | `peers.list` | 없음 | `{self:{device_id, fingerprint, name, key_state, replace_offered}, listen:{open, port, lan_enabled, error}, devices:[기기]}` |
//! | `peers.events` | 없음 | `{events:[{kind, device_id, device_name, more, at_ms, …종류별 칸}]}` — 꺼내면 비워진다(T7b 계약) |
//! | `pairing.start_host` | `tailscale?`(기본 false — "Tailscale 주소로 받기", 그 대기 1회) | `{code, tag, expires_in_ms, tailscale}` |
//! | `pairing.new_code` | 없음 | 같음 — [새 코드 만들기](잠금 중에도) |
//! | `pairing.current_code` | 없음 | 같음 — 실패한 실행 뒤 새로 뜬 코드를 코드 대화상자가 다시 읽을 때 |
//! | `pairing.status` | 없음 | `{host:{phase, tag, tailscale, expires_in_ms, wrong_count, locked_remaining_ms, source, approval, last}, joiner:{phase, peer, approval, fail, fail_text, device_id, shared_address_warning}}` — **코드 없음** |
//! | `pairing.cancel` | `role?`(`host`/`joiner`, 없으면 둘 다) | `{}` |
//! | `pairing.discover` | 없음 | `{candidates:[{address, tag, selectable, warning}], empty_text}` |
//! | `pairing.join` | `address`(발견 목록의 `address`) 또는 `manual`(직접 입력 — 이름·IP·`:포트`) | 조이너 상태 |
//! | `pairing.enter_code` | `code`(6자리 문자열) | `{}` — 같은 값이 최근 실패면 `LOCAL_REFUSED`(조이너 실패 문구) |
//! | `pairing.approve` | `perm`(`view`/`relay`/`control`), `role?` | `{}` |
//! | `pairing.reject` | `role?` | `{}` |
//! | `peers.revoke` | `device_id` | `{changed}` |
//! | `peers.set_permission` | `device_id`, `perm` | `{}` |
//! | `peers.set_hq` | `device_id`(또는 `null` = 지움) | `{}` |
//! | `peers.wake` | `device_id` | `{route}` — 결과는 `peers.list` 의 `wake` 와 `peers.events` 의 `wake_result` |
//! | `peers.probe_power` | `device_id` | `{powered, route}` |
//! | `peers.refresh` | `device_id` | 상대 상태 요청 1회 결과 `{online}` |
//! | `peers.replace_key` | `confirm:true` | `{revoked, new_device_id}` — "읽을 수 없음" 상태에서만 |
//! | `peers.set_lan_listen` | `enabled` | `{}` — "같은 공유기에서도 연결 받기" — 설정 `peer_lan_listen` 에 저장·ack, 재시작해도 유지(R5-T6b) |
//! | `peers.retry_listen` | 없음 | `{}` — 포트 다시 시도 |
//! | `peers.set_fast_poll` | `on` | `{}` — 대시보드·패널 열림(30초 주기) |
//!
//! 기기 칸: `{device_id, fingerprint, name, trust_state, perm_peer_to_me, perm_me_to_peer, transport, is_hq, status, failures,
//! skew_min, last_error, last_seen_at_ms, paired_at_ms, revoked_at_ms, address, allows:{cleanup, power}, wake}`. `status` =
//! `connected`·`no_response`·`unknown`·`confirming`(pending)·`revoked`.
//!
//! **코드는 `pairing.start_host`·`pairing.new_code`·`pairing.current_code` 응답(호스트 코드 대화상자)과 `pairing.enter_code`
//! 요청에만 있다**(§6.6 I-P1). 코드가 든 인자 값의 `Debug` 는 값을 내지 않는다. R5b 명령(`peers.set_allow`·`peers.remote_*`)은
//! 이 회차에 `UNSUPPORTED_TYPE`. **이 명령들은 화면에서만 들어온다** — 기기 간 메시지 처리기(`peers::handler`)에는 이 파일로 오는
//! 경로가 없다(§15 G-3·G-7).

use super::modes::{only_keys, opt_bool, opt_str};
use super::request::{RequestError, envelope};
use crate::error::{CoreError, ErrorCode};
use crate::json::{Object, Value};
use crate::peers::handler::NoticeOut;
use crate::peers::pairing::joiner::{self, JoinTarget};
use crate::peers::pairing::{self, ApprovalInfo, Decision, host};
use crate::peers::types::{PermLevel, TrustState};
use crate::peers::{KeyStatus, PeerService, fingerprint, poll, revoke, store, wake};

/// 코드 인자 — `Debug` 에 값이 없고 버릴 때 지운다.
#[derive(Clone, PartialEq, Eq)]
pub struct CodeArg(String);

impl CodeArg {
    pub fn new(s: String) -> CodeArg {
        CodeArg(s)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for CodeArg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CodeArg(…)")
    }
}

impl Drop for CodeArg {
    fn drop(&mut self) {
        // SAFETY: 0 바이트로만 덮어 UTF-8 이 깨지지 않는다.
        crate::peers::crypto::wipe(unsafe { self.0.as_bytes_mut() });
    }
}

/// 승인·거절·취소를 어느 쪽에.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Host,
    Joiner,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeersCommand {
    List,
    Events,
    StartHost { tailscale: bool },
    NewCode,
    CurrentCode,
    PairingStatus,
    Cancel { side: Option<Side> },
    Discover,
    Join { target: JoinTarget },
    EnterCode { code: CodeArg },
    Approve { perm: PermLevel, side: Option<Side> },
    Reject { side: Option<Side> },
    Revoke { device_id: String },
    SetPermission { device_id: String, perm: PermLevel },
    SetHq { device_id: Option<String> },
    Wake { device_id: String },
    ProbePower { device_id: String },
    Refresh { device_id: String },
    ReplaceKey,
    SetLanListen { enabled: bool },
    RetryListen,
    SetFastPoll { on: bool },
}

impl PeersCommand {
    pub const NAMES: [&'static str; 22] = [
        "peers.list",
        "peers.events",
        "pairing.start_host",
        "pairing.new_code",
        "pairing.current_code",
        "pairing.status",
        "pairing.cancel",
        "pairing.discover",
        "pairing.join",
        "pairing.enter_code",
        "pairing.approve",
        "pairing.reject",
        "peers.revoke",
        "peers.set_permission",
        "peers.set_hq",
        "peers.wake",
        "peers.probe_power",
        "peers.refresh",
        "peers.replace_key",
        "peers.set_lan_listen",
        "peers.retry_listen",
        "peers.set_fast_poll",
    ];

    /// R5b 에 실행이 붙는 화면 명령 — 이 회차에는 `UNSUPPORTED_TYPE`(D-11).
    pub const R5B_NAMES: [&'static str; 5] =
        ["peers.set_allow", "peers.remote_mode", "peers.remote_cleanup_preview", "peers.remote_cleanup_execute", "peers.remote_power"];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeersRequest {
    pub id: i64,
    pub command: PeersCommand,
}

/// 이 묶음의 명령 이름인가(`peers.`·`pairing.` 로 시작).
pub fn is_peers_family(cmd: &str) -> bool {
    cmd.starts_with("peers.") || cmd.starts_with("pairing.")
}

impl PeersRequest {
    /// 다른 묶음이면 `Ok(None)`, 이 묶음인데 모르는 명령·인자 오류면 `UNSUPPORTED_TYPE`·`INVALID_REQUEST`.
    /// 해석한 인자(코드 글자 사본이 들 수 있다 — `pairing.enter_code`)는 명령을 만든 뒤 지운다(R5-T8b, T8 발견 1).
    pub fn decode(text: &str) -> Result<Option<PeersRequest>, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        Self::from_args(id, &cmd, args)
    }

    /// 다리가 봉투를 한 번만 풀고([`super::request::decode_envelope`]) 명령 이름으로 묶음을 고른 뒤 넘기는 길(보안 검토 S4-07). 이 묶음이
    /// 아니면 인자를 지우고 `Ok(None)`.
    pub fn from_parts(id: i64, cmd: &str, args: Object) -> Result<Option<PeersRequest>, RequestError> {
        Self::from_args(id, cmd, super::request::Args(args))
    }

    fn from_args(id: i64, cmd: &str, mut args: super::request::Args) -> Result<Option<PeersRequest>, RequestError> {
        if !is_peers_family(cmd) {
            return Ok(None); // `args` 는 버릴 때 지워진다
        }
        let command = parse(cmd, &args).map_err(|error| RequestError { id: Some(id), error });
        wipe_object(&mut args);
        Ok(Some(PeersRequest { id, command: command? }))
    }
}

/// 이 명령의 요청·응답에 6자리 코드가 실리는가(`pairing.start_host`·`new_code`·`current_code` 응답, `enter_code` 요청 — §6.6 I-P1).
pub fn carries_code(command: &PeersCommand) -> bool {
    matches!(
        command,
        PeersCommand::StartHost { .. } | PeersCommand::NewCode | PeersCommand::CurrentCode | PeersCommand::EnterCode { .. }
    )
}

/// JSON 값 안의 모든 글자(문자열 값)를 0 으로 덮는다 — 코드가 든 응답 값을 직렬화한 뒤 버리기 전에(R5-T8b, T8 발견 1).
/// 키(필드 이름)는 비밀이 아니라 그대로 둔다.
pub fn wipe_value(v: &mut Value) {
    match v {
        Value::String(s) => crate::peers::crypto::wipe_string(s),
        Value::Array(a) => a.iter_mut().for_each(wipe_value),
        Value::Object(o) => wipe_object(o),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

fn wipe_object(o: &mut Object) {
    o.values_mut().for_each(wipe_value);
}

fn device_arg(args: &Object) -> Result<String, CoreError> {
    match opt_str(args, "device_id")? {
        Some(d) if crate::peers::wire::is_id32(&d) => Ok(d),
        _ => Err(CoreError::invalid_text("request.device_id_shape")),
    }
}

fn perm_arg(args: &Object) -> Result<PermLevel, CoreError> {
    match opt_str(args, "perm")?.as_deref().and_then(PermLevel::parse) {
        Some(p) if p != PermLevel::None => Ok(p),
        _ => Err(CoreError::invalid_text("request.perm_values")),
    }
}

fn side_arg(args: &Object) -> Result<Option<Side>, CoreError> {
    match opt_str(args, "role")?.as_deref() {
        None => Ok(None),
        Some("host") => Ok(Some(Side::Host)),
        Some("joiner") => Ok(Some(Side::Joiner)),
        Some(_) => Err(CoreError::invalid_text("request.role_values")),
    }
}

fn parse(cmd: &str, args: &Object) -> Result<PeersCommand, CoreError> {
    let none = |c: PeersCommand| -> Result<PeersCommand, CoreError> {
        only_keys(args, &[])?;
        Ok(c)
    };
    match cmd {
        "peers.list" => none(PeersCommand::List),
        "peers.events" => none(PeersCommand::Events),
        "pairing.start_host" => {
            only_keys(args, &["tailscale"])?;
            Ok(PeersCommand::StartHost { tailscale: opt_bool(args, "tailscale", false)? })
        }
        "pairing.new_code" => none(PeersCommand::NewCode),
        "pairing.current_code" => none(PeersCommand::CurrentCode),
        "pairing.status" => none(PeersCommand::PairingStatus),
        "pairing.cancel" => {
            only_keys(args, &["role"])?;
            Ok(PeersCommand::Cancel { side: side_arg(args)? })
        }
        "pairing.discover" => none(PeersCommand::Discover),
        "pairing.join" => {
            only_keys(args, &["address", "manual"])?;
            let target = match (opt_str(args, "address")?, opt_str(args, "manual")?) {
                (Some(a), None) => JoinTarget::Candidate(
                    a.parse().map_err(|_| CoreError::invalid_text("request.address_found"))?,
                ),
                (None, Some(m)) => JoinTarget::Manual(m),
                _ => return Err(CoreError::invalid_text("request.address_or_manual")),
            };
            Ok(PeersCommand::Join { target })
        }
        "pairing.enter_code" => {
            only_keys(args, &["code"])?;
            let mut code = opt_str(args, "code")?.ok_or_else(|| CoreError::invalid_text("request.code_required"))?;
            if pairing::parse_code(&code).is_none() {
                crate::peers::crypto::wipe_string(&mut code);
                return Err(CoreError::invalid_text("peers.enter_six_digits"));
            }
            Ok(PeersCommand::EnterCode { code: CodeArg::new(code) })
        }
        "pairing.approve" => {
            only_keys(args, &["perm", "role"])?;
            Ok(PeersCommand::Approve { perm: perm_arg(args)?, side: side_arg(args)? })
        }
        "pairing.reject" => {
            only_keys(args, &["role"])?;
            Ok(PeersCommand::Reject { side: side_arg(args)? })
        }
        "peers.revoke" | "peers.wake" | "peers.probe_power" | "peers.refresh" => {
            only_keys(args, &["device_id"])?;
            let device_id = device_arg(args)?;
            Ok(match cmd {
                "peers.revoke" => PeersCommand::Revoke { device_id },
                "peers.wake" => PeersCommand::Wake { device_id },
                "peers.probe_power" => PeersCommand::ProbePower { device_id },
                _ => PeersCommand::Refresh { device_id },
            })
        }
        "peers.set_permission" => {
            only_keys(args, &["device_id", "perm"])?;
            Ok(PeersCommand::SetPermission { device_id: device_arg(args)?, perm: perm_arg(args)? })
        }
        "peers.set_hq" => {
            only_keys(args, &["device_id"])?;
            let device_id = match args.get("device_id") {
                Some(Value::Null) | None => None,
                Some(_) => Some(device_arg(args)?),
            };
            Ok(PeersCommand::SetHq { device_id })
        }
        "peers.replace_key" => {
            only_keys(args, &["confirm"])?;
            if !opt_bool(args, "confirm", false)? {
                return Err(CoreError::invalid_text("request.rekey_confirm"));
            }
            Ok(PeersCommand::ReplaceKey)
        }
        "peers.set_lan_listen" => {
            only_keys(args, &["enabled"])?;
            let v = args.get("enabled").and_then(Value::as_bool).ok_or_else(|| CoreError::invalid_text("request.enabled_required"))?;
            Ok(PeersCommand::SetLanListen { enabled: v })
        }
        "peers.retry_listen" => none(PeersCommand::RetryListen),
        "peers.set_fast_poll" => {
            only_keys(args, &["on"])?;
            let v = args.get("on").and_then(Value::as_bool).ok_or_else(|| CoreError::invalid_text("request.on_required"))?;
            Ok(PeersCommand::SetFastPoll { on: v })
        }
        _ => Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    }
}

fn obj(pairs: Vec<(&str, Value)>) -> Value {
    Value::object(pairs)
}

fn ok_empty() -> Value {
    Value::Object(Object::new())
}

fn u64v(v: u64) -> Value {
    Value::from(i64::try_from(v).unwrap_or(i64::MAX))
}

fn approval_value(a: &ApprovalInfo, now_ms: u64) -> Value {
    obj(vec![
        ("peer_name", Value::from(a.peer_name.as_str())),
        ("peer_app_version", Value::from(a.peer_app_version.as_str())),
        ("peer_device_id", Value::from(a.peer_device_id.as_str())),
        ("confirm", Value::from(a.confirm.as_str())),
        ("my_fingerprint", Value::from(a.my_fingerprint.as_str())),
        ("peer_fingerprint", Value::from(a.peer_fingerprint.as_str())),
        ("shared_address_warning", Value::from(a.shared_address_warning)),
        ("revoked_before_ms", Value::from(a.revoked_before_ms)),
        ("remaining_ms", u64v(a.deadline_ms.saturating_sub(now_ms))),
        ("default_perm", Value::from("view")),
    ])
}

fn code_value(v: &host::CodeView) -> Value {
    obj(vec![
        ("code", Value::from(v.code.as_str())),
        ("tag", Value::from(v.tag.as_str())),
        ("expires_in_ms", u64v(v.expires_in_ms)),
        ("tailscale", Value::from(v.tailscale)),
    ])
}

/// 명령 하나를 처리한다(화면 스레드에서 부르지 않는다 — 네트워크·DB).
pub fn handle(svc: &PeerService, command: PeersCommand) -> Result<Value, CoreError> {
    let core = svc.core();
    let err = |e: crate::peers::PeerError| e.to_core();
    match command {
        PeersCommand::List => Ok(list_value(svc)),
        PeersCommand::Events => Ok(events_value(svc, core.take_notices())),
        PeersCommand::StartHost { tailscale } => host::start_host(core, tailscale).map(|v| code_value(&v)).map_err(err),
        PeersCommand::NewCode => host::new_code(core).map(|v| code_value(&v)).map_err(err),
        PeersCommand::CurrentCode => host::current_code(core).map(|v| code_value(&v)).map_err(err),
        PeersCommand::PairingStatus => Ok(status_value(svc)),
        PeersCommand::Cancel { side } => {
            let h = matches!(side, None | Some(Side::Host)).then(|| host::cancel(core));
            let j = matches!(side, None | Some(Side::Joiner)).then(|| joiner::cancel(core));
            match (h, j) {
                (Some(Ok(())), _) | (_, Some(Ok(()))) => Ok(ok_empty()),
                (Some(Err(e)), _) | (_, Some(Err(e))) => Err(err(e)),
                (None, None) => Ok(ok_empty()),
            }
        }
        PeersCommand::Discover => joiner::discover(core).map_err(err).map(|cands| {
            let list: Vec<Value> = cands
                .iter()
                .map(|c| {
                    obj(vec![
                        ("address", Value::from(c.addr.to_string())),
                        ("tag", Value::from(c.tag.as_str())),
                        ("selectable", Value::from(c.selectable)),
                        ("warning", Value::from((!c.selectable).then(|| crate::i18n::table::resp_peers::DUPLICATE_TAG.now()))),
                    ])
                })
                .collect();
            obj(vec![("candidates", Value::Array(list)), ("empty_text", Value::from(crate::i18n::table::resp_peers::EMPTY_LIST.now()))])
        }),
        PeersCommand::Join { target } => joiner::join(core, target).map(|s| joiner_value(&s, core.mono_ms())).map_err(err),
        PeersCommand::EnterCode { code } => joiner::enter_code(core, code.as_str()).map(|()| ok_empty()).map_err(err),
        PeersCommand::Approve { perm, side } => {
            let p = perm.as_permission().ok_or_else(|| CoreError::invalid("perm"))?;
            decide(svc, side, Decision::Approve(p))
        }
        PeersCommand::Reject { side } => decide(svc, side, Decision::Reject),
        PeersCommand::Revoke { device_id } => {
            revoke::revoke_by_user(core, &device_id).map(|c| obj(vec![("changed", Value::from(c))])).map_err(err)
        }
        PeersCommand::SetPermission { device_id, perm } => revoke::set_permission(core, &device_id, perm).map(|()| ok_empty()).map_err(err),
        PeersCommand::SetHq { device_id } => revoke::set_hq(core, device_id.as_deref()).map(|()| ok_empty()).map_err(err),
        PeersCommand::Wake { device_id } => wake::wake(core, &device_id).map(|r| obj(vec![("route", Value::from(r))])).map_err(err),
        PeersCommand::ProbePower { device_id } => wake::probe_power(core, &device_id)
            .map(|(p, r)| obj(vec![("powered", Value::from(p.as_str())), ("route", Value::from(r))]))
            .map_err(err),
        PeersCommand::Refresh { device_id } => match poll::poll_now(core, &device_id) {
            Ok(_) => Ok(obj(vec![("online", Value::from(true))])),
            Err(crate::peers::PeerError::Unreachable) => Ok(obj(vec![("online", Value::from(false))])),
            Err(e) => Err(err(e)),
        },
        PeersCommand::ReplaceKey => revoke::replace_key(core)
            .map(|r| {
                obj(vec![
                    ("revoked", Value::from(i64::try_from(r.revoked).unwrap_or(i64::MAX))),
                    ("new_device_id", Value::from(r.new_device_id.as_str())),
                ])
            })
            .map_err(err),
        PeersCommand::SetLanListen { enabled } => {
            core.set_lan_enabled(enabled);
            Ok(ok_empty())
        }
        PeersCommand::RetryListen => {
            core.retry_listen();
            Ok(ok_empty())
        }
        PeersCommand::SetFastPoll { on } => {
            core.set_fast_poll(on);
            Ok(ok_empty())
        }
    }
}

fn decide(svc: &PeerService, side: Option<Side>, d: Decision) -> Result<Value, CoreError> {
    let core = svc.core();
    let r = match side {
        Some(Side::Host) => host::decide(core, d),
        Some(Side::Joiner) => joiner::decide(core, d),
        None => host::decide(core, d).or_else(|_| joiner::decide(core, d)),
    };
    r.map(|()| ok_empty()).map_err(|e| e.to_core())
}

/// `peers.list`.
pub fn list_value(svc: &PeerService) -> Value {
    let core = svc.core();
    let rows = core.with_db(|db| store::load_all(db.conn())).unwrap_or_default();
    let me = rows.iter().find(|r| r.is_self);
    let (key_state, replace) = match core.key_status() {
        KeyStatus::NotCreated => ("not_created", false),
        KeyStatus::Ready { .. } => ("ready", false),
        KeyStatus::Unreadable(_) => ("unreadable", true),
    };
    let self_v = obj(vec![
        ("device_id", Value::from(me.map(|m| m.device_id.clone()))),
        ("fingerprint", Value::from(me.map(|m| fingerprint(&m.device_id)))),
        ("name", Value::from(me.map(|m| m.display_name.clone()))),
        ("is_hq", Value::from(me.is_some_and(|m| m.is_hq))),
        ("key_state", Value::from(key_state)),
        ("replace_offered", Value::from(replace)),
    ]);
    let li = core.listen_info();
    let listen = obj(vec![
        ("open", Value::from(li.open)),
        ("port", Value::from(u32::from(li.port))),
        ("lan_enabled", Value::from(li.lan_enabled)),
        ("error", Value::from(li.error)),
    ]);
    let now = core.mono_ms();
    let devices: Vec<Value> = rows
        .iter()
        .filter(|r| !r.is_self)
        .map(|r| {
            let st = poll::status_of(core, &r.device_id);
            let status = match r.trust_state {
                TrustState::Revoked => "revoked",
                TrustState::Pending => "confirming",
                _ => match st.online {
                    Some(true) => "connected",
                    Some(false) => "no_response",
                    None => "unknown",
                },
            };
            let wake = crate::peers::lock(&core.wakes).get(&r.device_id).cloned().map(|w| {
                obj(vec![
                    ("route", Value::from(w.route)),
                    ("elapsed_ms", u64v(now.saturating_sub(w.started_ms))),
                    ("outcome", Value::from(w.outcome)),
                ])
            });
            obj(vec![
                ("device_id", Value::from(r.device_id.as_str())),
                ("fingerprint", Value::from(fingerprint(&r.device_id))),
                ("name", Value::from(r.display_name.as_str())),
                ("trust_state", Value::from(r.trust_state.as_str())),
                ("perm_peer_to_me", Value::from(r.perm_peer_to_me.as_str())),
                ("perm_me_to_peer", Value::from(r.perm_me_to_peer.as_str())),
                ("transport", Value::from(r.transport.as_str())),
                ("is_hq", Value::from(r.is_hq)),
                ("status", Value::from(status)),
                ("failures", Value::from(st.failures)),
                ("last_error", Value::from(st.last_error.map(|c| c.as_str()))),
                ("skew_min", Value::from(st.skew_ms.map(|s| s / 60_000))),
                ("paired_at_ms", Value::from(r.paired_at_ms)),
                ("revoked_at_ms", Value::from(r.revoked_at_ms)),
                ("address", Value::from(r.manual_address.clone().or_else(|| r.last_address.clone()))),
                (
                    "allows",
                    obj(vec![("cleanup", Value::from(r.allows.cleanup)), ("power", Value::from(r.allows.power))]),
                ),
                ("wake", Value::from(wake)),
            ])
        })
        .collect();
    obj(vec![("self", self_v), ("listen", listen), ("devices", Value::Array(devices))])
}

fn joiner_value(s: &joiner::JoinerStatus, now: u64) -> Value {
    obj(vec![
        ("phase", Value::from(s.phase)),
        ("peer", Value::from(s.peer.clone())),
        ("approval", Value::from(s.approval.as_ref().map(|a| approval_value(a, now)))),
        ("fail", Value::from(s.fail.map(|f| f.as_str()))),
        ("fail_text", Value::from(s.fail.map(|f| f.text()))),
        ("device_id", Value::from(s.device_id.clone())),
        ("shared_address_warning", Value::from(s.shared_address_warning)),
    ])
}

/// `pairing.status`(코드 없음).
pub fn status_value(svc: &PeerService) -> Value {
    let core = svc.core();
    let now = core.mono_ms();
    let h = host::status(core);
    let host_v = obj(vec![
        ("phase", Value::from(h.phase)),
        ("tag", Value::from(h.tag.clone())),
        ("tailscale", Value::from(h.tailscale)),
        ("expires_in_ms", Value::from(h.expires_in_ms.map(|v| i64::try_from(v).unwrap_or(i64::MAX)))),
        ("wrong_count", Value::from(h.wrong_count)),
        ("locked_remaining_ms", Value::from(h.locked_remaining_ms.map(|v| i64::try_from(v).unwrap_or(i64::MAX)))),
        ("source", Value::from(h.source.clone())),
        ("approval", Value::from(h.approval.as_ref().map(|a| approval_value(a, now)))),
        (
            "last",
            Value::from(h.last.as_ref().map(|l| {
                obj(vec![("result", Value::from(l.result.as_str())), ("device_id", Value::from(l.device_id.clone()))])
            })),
        ),
    ]);
    obj(vec![("host", host_v), ("joiner", joiner_value(&joiner::status(core), now))])
}

/// `peers.events`.
pub fn events_value(svc: &PeerService, events: Vec<NoticeOut>) -> Value {
    let core = svc.core();
    let rows = if events.iter().any(|e| e.device_id.is_some()) {
        core.with_db(|db| store::load_all(db.conn())).unwrap_or_default()
    } else {
        Vec::new()
    };
    let name_of = |id: &str| rows.iter().find(|r| r.device_id == id).map(|r| r.display_name.clone());
    let list: Vec<Value> = events
        .iter()
        .map(|e| {
            let mut pairs: Vec<(&str, Value)> = vec![
                ("kind", Value::from(e.notice.kind())),
                ("device_id", Value::from(e.device_id.clone())),
                ("device_name", Value::from(e.device_id.as_deref().and_then(name_of))),
                ("more", Value::from(e.more)),
                ("at_ms", u64v(e.at_ms)),
            ];
            pairs.extend(e.notice.fields());
            obj(pairs)
        })
        .collect();
    obj(vec![("events", Value::Array(list))])
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn dec(t: &str) -> Result<Option<PeersRequest>, RequestError> {
        PeersRequest::decode(t)
    }

    #[test]
    fn parses_and_rejects() {
        assert_eq!(dec(r#"{"v":1,"id":1,"cmd":"overview.get"}"#).unwrap(), None);
        let ok = |t: &str| dec(t).unwrap().unwrap().command;
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"pairing.start_host","args":{"tailscale":true}}"#), PeersCommand::StartHost {
            tailscale: true
        });
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"pairing.approve","args":{"perm":"relay"}}"#), PeersCommand::Approve {
            perm: PermLevel::Relay,
            side: None
        });
        for t in [
            r#"{"v":1,"id":1,"cmd":"pairing.enter_code","args":{"code":"12345"}}"#,
            r#"{"v":1,"id":1,"cmd":"pairing.enter_code","args":{"code":"12a456"}}"#,
            r#"{"v":1,"id":1,"cmd":"pairing.approve","args":{"perm":"none"}}"#,
            r#"{"v":1,"id":1,"cmd":"peers.revoke","args":{"device_id":"ABC"}}"#,
            r#"{"v":1,"id":1,"cmd":"pairing.join","args":{}}"#,
            r#"{"v":1,"id":1,"cmd":"peers.replace_key","args":{}}"#,
        ] {
            assert_eq!(dec(t).unwrap_err().error.code, ErrorCode::InvalidRequest, "{t}");
        }
        for name in PeersCommand::R5B_NAMES {
            let t = format!(r#"{{"v":1,"id":1,"cmd":"{name}"}}"#);
            assert_eq!(dec(&t).unwrap_err().error.code, ErrorCode::UnsupportedType, "{name}");
        }
        let code = ok(r#"{"v":1,"id":1,"cmd":"pairing.enter_code","args":{"code":"012345"}}"#);
        assert!(!format!("{code:?}").contains("012345"), "Debug 에 코드 없음(I-P1)");
    }

    /// 버퍼의 용량 전체(길이 밖 포함)를 읽는다 — 지운 뒤 아직 소유 중일 때(해제 전) 확인용.
    fn capacity_bytes(s: &mut String) -> Vec<u8> {
        // SAFETY: 읽기만. 용량 전체는 wipe_string 이 0 으로 쓴 초기화된 바이트다.
        let v = unsafe { s.as_mut_vec() };
        unsafe { std::slice::from_raw_parts(v.as_ptr(), v.capacity()) }.to_vec()
    }

    /// R5-T8b(T8 발견 1): 소유 저장소 지우기 — 문자열은 길이가 아니라 **용량 전체**가 0, 값 트리는 모든 글자 값이 0(키는 그대로).
    /// 덤프로는 "해제된 잔여" 와 "아직 소유 중" 을 가를 수 없으므로 지우기 자체를 여기서 결정적으로 본다.
    #[test]
    fn wipes_cover_the_whole_owned_allocation() {
        // 문자열: 길게 썼다가 줄인 뒤(용량 > 길이 — 줄인 자리에 옛 글자가 남아 있다) 지운다.
        let mut s = String::with_capacity(64);
        s.push_str("{\"code\":\"012345\",\"tag\":\"K7QD\"} 이어 붙인 글자");
        s.truncate(16);
        assert!(capacity_bytes(&mut s).windows(6).any(|w| w == b"K7QD\"}"), "대조: 줄인 자리에도 옛 글자가 남아 있다");
        let cap = s.capacity();
        crate::peers::crypto::wipe_string(&mut s);
        assert_eq!((s.len(), s.capacity()), (0, cap), "비우되 할당은 그대로(그 자리를 덮었다)");
        assert!(capacity_bytes(&mut s).iter().all(|b| *b == 0), "용량 전체 0");
        // 넓은 문자열.
        let mut w: Vec<u16> = Vec::with_capacity(40);
        w.extend("012345 코드".encode_utf16());
        w.truncate(3);
        let wcap = w.capacity();
        crate::peers::crypto::wipe_wide(&mut w);
        assert_eq!((w.len(), w.capacity()), (0, wcap));
        // SAFETY: 읽기만 — wipe_wide 가 용량 전체를 0 으로 썼다.
        let raw = unsafe { std::slice::from_raw_parts(w.as_ptr(), w.capacity()) };
        assert!(raw.iter().all(|u| *u == 0), "넓은 문자열 용량 전체 0");
        // 값 트리(응답 값): 깊은 곳의 글자까지, 숫자·키는 그대로.
        let mut v = Value::object([
            ("code", Value::from("012345")),
            ("nested", Value::object([("list", Value::Array(vec![Value::from("654321"), Value::from(7i64)]))])),
        ]);
        wipe_value(&mut v);
        let text = crate::json::to_string(&v);
        assert!(!text.contains("012345") && !text.contains("654321"), "{text}");
        assert!(text.contains("\"code\":\"\"") && text.contains("\"list\":[\"\",7]"), "키·숫자는 그대로: {text}");
        // 요청 해석: `enter_code` 의 인자 사본은 명령을 만든 뒤 지워진다(`CodeArg` 만 남는다).
        let r = PeersRequest::decode(r#"{"v":1,"id":1,"cmd":"pairing.enter_code","args":{"code":"012345"}}"#).unwrap().unwrap();
        assert!(carries_code(&r.command));
        match &r.command {
            PeersCommand::EnterCode { code } => assert_eq!(code.as_str(), "012345", "명령 값은 그대로"),
            other => panic!("{other:?}"),
        }
        assert!(!carries_code(&PeersCommand::List) && !carries_code(&PeersCommand::PairingStatus));
    }
}
