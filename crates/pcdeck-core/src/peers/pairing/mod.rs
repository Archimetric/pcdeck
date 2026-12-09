//! 페어링 (사양 §6). [`passkey`] = 코드 확인 20라운드 순수 상태 기계(R5-T3). [`host`]·[`joiner`] = 흐름(R5-T6 — 대기·코드·꼬리표·
//! 잠금·실패 계수·`hello`·승인·저장). 이 파일은 둘이 함께 쓰는 승인 창 정보·결정·읽기 도우미.
//!
//! 승인 창(§6.5 + CTO 결정 N-05): 상대 이름(코드 확인 뒤 `hello` 값 — §21 정규화), **세션 확인 값**(`HMAC(h, "pcdeck/1/confirm")`
//! 앞 40비트 base32 8글자 — [`crate::peers::confirm_value`]) — 두 화면이 같아야 한다, 정적 지문 두 개(이 PC·상대, 작게),
//! CGNAT·고유 로컬 경고, 같은 공개 키의 `revoked` 행이면 그 날짜, 남은 시간. 권한 기본 "보기만".

pub mod host;
pub mod joiner;
pub mod passkey;

use std::net::TcpStream;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use crate::peers::addr::Range;
use crate::peers::crypto::noise::Transport;
use crate::peers::net::frame::{self, FrameError};
use crate::peers::store;
use crate::peers::text::{PeerText, normalize_str};
use crate::peers::wire::{self, PairMsg};
use crate::peers::{Permission, PeerCore, PeerError, confirm_value, fingerprint};

/// 승인 창에 보이는 것(코드 없음). 화면 계약(T7a).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalInfo {
    /// 상대 이름(`hello`, 정규화 값).
    pub peer_name: String,
    pub peer_app_version: String,
    pub peer_device_id: String,
    /// 세션 확인 값 8글자 — 두 화면이 같을 때만 [연결](N-05).
    pub confirm: String,
    /// 이 PC 지문(`ab12 cd34`).
    pub my_fingerprint: String,
    /// 상대 지문.
    pub peer_fingerprint: String,
    /// CGNAT(100.64/10)·고유 로컬(fc00::/7) 주소 — F-05.6 경고.
    pub shared_address_warning: bool,
    /// 같은 공개 키로 전에 연결을 끊은 시각(유닉스 ms).
    pub revoked_before_ms: Option<i64>,
    /// 승인 창이 닫히는 단조 시각(ms).
    pub deadline_ms: u64,
}

/// 이 PC 사용자의 결정.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Approve(Permission),
    Reject,
}

/// 승인 창 정보를 만든다. `h` = XX 가 끝난 핸드셰이크 해시, `peer_pk` = 상대 정적 공개 키(정규 표현 검사 통과 값).
pub(crate) fn approval_info(
    core: &PeerCore,
    h: &[u8; 32],
    peer_pk: &[u8; 32],
    hello_name: &PeerText,
    hello_ver: &PeerText,
    range: Range,
) -> Result<ApprovalInfo, PeerError> {
    let peer_id = store::device_id_of(peer_pk).map_err(|_| PeerError::Internal("device_id"))?;
    let (my_id, _) = core.self_identity().ok_or(PeerError::Internal("self_row"))?;
    let revoked_before_ms = core.with_db(|db| store::revoked_at_for_key(db.conn(), peer_pk)).ok().flatten();
    Ok(ApprovalInfo {
        peer_name: hello_name.as_str().to_owned(),
        peer_app_version: hello_ver.as_str().to_owned(),
        peer_fingerprint: fingerprint(&peer_id),
        peer_device_id: peer_id,
        confirm: confirm_value(h).map_err(|_| PeerError::Internal("confirm"))?,
        my_fingerprint: fingerprint(&my_id),
        shared_address_warning: matches!(range, Range::Cgnat | Range::UniqueLocal),
        revoked_before_ms,
        deadline_ms: core.mono_ms() + crate::peers::APPROVAL_MS,
    })
}

/// `hello` 를 해석해 정규화(§21 — 잘못된 UTF-8 은 JSON 파서가 이미 거부).
pub(crate) fn decode_hello(pt: &[u8]) -> Option<(PeerText, PeerText)> {
    match PairMsg::decode(pt)? {
        PairMsg::Hello { name, app_version } => Some((normalize_str(&name), normalize_str(&app_version))),
        _ => None,
    }
}

/// 내 `hello`.
pub(crate) fn my_hello(core: &PeerCore) -> Vec<u8> {
    let name = core.self_identity().map(|(_, n)| n).unwrap_or_else(|| core.cfg.display_name.clone());
    PairMsg::Hello { name, app_version: crate::APP_VERSION.to_owned() }.encode()
}

/// 암호화해 한 프레임 쓰기.
pub(crate) fn send(s: &mut TcpStream, tr: &mut Transport, plain: &[u8], deadline: Instant) -> Result<(), PeerError> {
    let ct = tr.encrypt(plain).map_err(|_| PeerError::Internal("encrypt"))?;
    frame::write_message(s, &ct, deadline).map_err(|_| PeerError::Unreachable)
}

/// 한 프레임 읽어 복호.
pub(crate) fn recv(s: &mut TcpStream, tr: &mut Transport, deadline: Instant) -> Result<Vec<u8>, PeerError> {
    let ct = frame::read_message(s, deadline).map_err(|_| PeerError::Unreachable)?;
    tr.decrypt(&ct).map_err(|_| PeerError::Unreachable)
}

/// 승인을 기다리는 동안 상대 프레임 하나를 따로 읽는다(사용자 결정과 상대 메시지를 함께 기다리려고). 복호는 받는 쪽 스레드.
pub(crate) fn spawn_reader(s: &TcpStream, deadline: Instant) -> Option<Receiver<Result<Vec<u8>, FrameError>>> {
    let mut clone = s.try_clone().ok()?;
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("pcdeck-pair-read".into())
        .spawn(move || {
            let _ = tx.send(frame::read_message(&mut clone, deadline));
        })
        .ok()?;
    Some(rx)
}

/// `reject{code}`·`abort{code}` 보내기(실패해도 무시 — 닫을 연결).
pub(crate) fn send_quiet(s: &mut TcpStream, tr: &mut Transport, msg: &PairMsg) {
    let _ = send(s, tr, &msg.encode(), Instant::now() + std::time::Duration::from_secs(2));
}

/// 6자리 코드 문자열 해석(정확히 ASCII 숫자 6개).
pub fn parse_code(s: &str) -> Option<u32> {
    (s.len() == 6 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}

/// 코드 표시(앞 0 유지).
pub(crate) fn code_string(c: u32) -> String {
    format!("{c:06}")
}

/// `wire` 의 권한 문자열 — 화면 응답용.
pub fn perm_name(p: Permission) -> &'static str {
    wire::perm_str(p)
}
