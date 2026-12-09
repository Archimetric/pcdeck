//! "내 기기" 탭(R5-T7a) — IF-09 `peers.*`·`pairing.*` 를 앱의 내 기기 서비스(`app::with_peers`)로 넘긴다.
//!
//! - **모두 작업 스레드**(`bridge::Routed::Mode` 길, `jobs.rs` — 명령마다 스레드 하나): 처리기가 네트워크·DB 를 만난다(발견 약
//!   6초, 걸기·XX 최대 5초). 화면 스레드에서는 서비스 자리 잠금도 잡지 않는다. `with_peers` 는 자리 잠금을 서비스를 꺼내는 동안만
//!   쥐므로(R5-T7c — `app/startup/peer_slot.rs`), 발견 중에도 다른 `peers.*` 명령(`peers.list`·`pairing.status` 폴링)은 기다리지
//!   않는다. 같은 기기로 가는 요청끼리만 코어가 차례를 맞춘다(사양 요청자 규칙).
//! - 서비스가 없으면(안전 모드·시작 실패) `LOCAL_REFUSED` — 화면은 "쓸 수 없음" 을 보인다.
//! - **대시보드가 받지 않는 명령**: `peers.events`(꺼내면 비워지는 막대·패널 알림 대기열 — T7b 계약, 대시보드가 비우면 알림이
//!   사라진다), `peers.set_fast_poll`(대시보드가 열려 있는 동안 본체가 켜고 끈다 — [`dashboard_opened`]·[`dashboard_closed`]).
//! - 코드(I-P1)는 `pairing.start_host`·`new_code`·`current_code` 응답 문자열 안에만 있고, 여기서 기록하지 않는다(명령 이름만).

use pcdeck_core::error::{CoreError, ErrorCode};
use pcdeck_core::ipc::peers::{self as ipc_peers, PeersCommand};
use pcdeck_core::json::Value;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// 서비스가 없을 때의 이유(문구 표 키).
pub const UNAVAILABLE_KEY: &str = "host.peers_unavailable";

/// 대시보드가 받지 않는 명령이면 그 이유(문구 표 키).
pub fn refused(command: &PeersCommand) -> Option<&'static str> {
    match command {
        PeersCommand::Events => Some("host.peers_events_bar_only"),
        PeersCommand::SetFastPoll { .. } => Some("host.peers_fast_poll_host"),
        _ => None,
    }
}

/// 명령 이름(작업 스레드 기록용 — 인자 값 없음).
pub fn name(command: &PeersCommand) -> &'static str {
    match command {
        PeersCommand::List => "peers.list",
        PeersCommand::Events => "peers.events",
        PeersCommand::StartHost { .. } => "pairing.start_host",
        PeersCommand::NewCode => "pairing.new_code",
        PeersCommand::CurrentCode => "pairing.current_code",
        PeersCommand::PairingStatus => "pairing.status",
        PeersCommand::Cancel { .. } => "pairing.cancel",
        PeersCommand::Discover => "pairing.discover",
        PeersCommand::Join { .. } => "pairing.join",
        PeersCommand::EnterCode { .. } => "pairing.enter_code",
        PeersCommand::Approve { .. } => "pairing.approve",
        PeersCommand::Reject { .. } => "pairing.reject",
        PeersCommand::Revoke { .. } => "peers.revoke",
        PeersCommand::SetPermission { .. } => "peers.set_permission",
        PeersCommand::SetHq { .. } => "peers.set_hq",
        PeersCommand::Wake { .. } => "peers.wake",
        PeersCommand::ProbePower { .. } => "peers.probe_power",
        PeersCommand::Refresh { .. } => "peers.refresh",
        PeersCommand::ReplaceKey => "peers.replace_key",
        PeersCommand::SetLanListen { .. } => "peers.set_lan_listen",
        PeersCommand::RetryListen => "peers.retry_listen",
        PeersCommand::SetFastPoll { .. } => "peers.set_fast_poll",
    }
}

/// 작업 스레드에서 명령 하나(몇 초 걸릴 수 있다 — 그동안 다른 명령을 막지 않는다).
pub fn run(command: PeersCommand) -> Result<Value, CoreError> {
    crate::app::with_peers(|svc| ipc_peers::handle(svc, command))
        .unwrap_or_else(|| Err(CoreError::text(ErrorCode::LocalRefused, UNAVAILABLE_KEY)))
}

/// 대시보드가 빠른 상태 확인(30초, 사양 §11)을 켜 두었는가.
static FAST_POLL_ON: AtomicBool = AtomicBool::new(false);

/// [`FAST_POLL_ON`] 읽기 + 적용을 한 덩어리로 묶는 잠금. 서비스 자리 잠금은 이제 꺼내는 동안만 쥐므로(R5-T7c) 그것으로는 차례가
/// 맞지 않는다 — 이 잠금이 없으면 열기 스레드가 참을 읽은 뒤 닫기 스레드가 거짓을 적용하고, 그다음 열기 스레드가 참을 적용해
/// 낡은 값이 마지막에 남을 수 있다.
static FAST_POLL_APPLY: Mutex<()> = Mutex::new(());

/// 화면 스레드가 기다리지 않게 짧은 스레드에서 켜고 끈다. 열고 닫기가 빨라 스레드 둘의 앞뒤가 바뀌어도 되게, 값은 넘기지 않고
/// **[`FAST_POLL_APPLY`] 를 잡은 뒤** 지금의 [`FAST_POLL_ON`] 을 읽어 적용한다(마지막 적용 = 최신 값). 적용은 원자 값 하나를
/// 바꾸는 일이라 이 잠금을 오래 쥐지 않는다.
fn set_fast_poll() {
    let spawned = std::thread::Builder::new().name("pcdeck-dash-peers-poll".into()).spawn(|| {
        let _order = FAST_POLL_APPLY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let done = crate::app::with_peers(|svc| {
            let on = FAST_POLL_ON.load(Ordering::SeqCst);
            (on, ipc_peers::handle(svc, PeersCommand::SetFastPoll { on }).is_ok())
        });
        match done {
            Some((on, ok)) => crate::app::log(&format!("dashboard-peers fast_poll={on} applied={ok}")),
            None => crate::app::log("dashboard-peers fast_poll applied=false (no service)"),
        }
    });
    if let Err(e) = spawned {
        crate::app::log(&format!("dashboard-peers fast_poll spawn-failed {e}"));
    }
}

/// 대시보드 창을 열었을 때 — 열려 있는 동안 연결 기기 상태를 30초마다 확인(사양 §11 "대시보드·패널이 열려 있으면 30초").
pub fn dashboard_opened() {
    if !FAST_POLL_ON.swap(true, Ordering::SeqCst) {
        set_fast_poll();
    }
}

/// 대시보드 창이 파괴될 때 — 페이지는 이때 아무것도 보낼 수 없으므로 본체가 끈다.
pub fn dashboard_closed() {
    if FAST_POLL_ON.swap(false, Ordering::SeqCst) {
        set_fast_poll();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pcdeck_core::ipc::peers::PeersRequest;

    #[test]
    fn every_command_has_its_wire_name_and_only_events_and_fast_poll_are_refused() {
        for n in PeersCommand::NAMES {
            const ID: &str = "0123456789abcdef0123456789abcdef";
            let args = match n {
                "pairing.join" => r#","args":{"manual":"pc"}"#.to_owned(),
                "pairing.enter_code" => r#","args":{"code":"012345"}"#.to_owned(),
                "pairing.approve" => r#","args":{"perm":"view"}"#.to_owned(),
                "peers.set_permission" => format!(r#","args":{{"perm":"view","device_id":"{ID}"}}"#),
                "peers.revoke" | "peers.wake" | "peers.probe_power" | "peers.refresh" | "peers.set_hq" => {
                    format!(r#","args":{{"device_id":"{ID}"}}"#)
                }
                "peers.replace_key" => r#","args":{"confirm":true}"#.to_owned(),
                "peers.set_lan_listen" => r#","args":{"enabled":true}"#.to_owned(),
                "peers.set_fast_poll" => r#","args":{"on":true}"#.to_owned(),
                _ => String::new(),
            };
            let text = format!(r#"{{"v":1,"id":1,"cmd":"{n}"{args}}}"#);
            let req = PeersRequest::decode(&text).unwrap_or_else(|e| panic!("{n}: {e:?}")).expect("peers 묶음");
            assert_eq!(name(&req.command), n);
            assert_eq!(refused(&req.command).is_some(), matches!(n, "peers.events" | "peers.set_fast_poll"), "{n}");
        }
    }

    /// 시험 빌드에는 서비스가 없다 — 거부(앱 상태를 건드리지 않음).
    #[test]
    fn without_a_service_commands_are_locally_refused() {
        let e = run(PeersCommand::List).unwrap_err();
        assert_eq!(e.code, ErrorCode::LocalRefused);
        assert_eq!(e.message_ko, pcdeck_core::i18n::ko(UNAVAILABLE_KEY));
        assert_eq!(e.message(pcdeck_core::i18n::Lang::En), pcdeck_core::i18n::text(UNAVAILABLE_KEY, pcdeck_core::i18n::Lang::En).unwrap());
    }
}
