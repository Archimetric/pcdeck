//! 내 기기 알림 흐름(R5-T7b) — 코어 `peers.events` 대기열을 **앱이 한 곳에서** 꺼내 막대 아래 말풍선으로 띄운다. UI 스레드 + 작업 스레드 하나.
//!
//! - **꺼내기 = 작업 스레드 하나**(`pcdeck-peers-notices`, 1초마다). 서비스 호출은 DB 를 읽고(이름 풀기) 코어 상태 잠금을 잠깐씩
//!   쥐므로 UI 스레드에서 부르지 않는다(`app::with_peers` 의 자리 잠금은 R5-T7c 부터 꺼낼 때만 쥔다 — 다른 명령을 기다리지는 않음).
//!   꺼낸 알림은 [`QUEUE`] 에 넣는다 — 대시보드 다리는 `peers.events` 를
//!   받지 않는다(T7a), 그래서 이 스레드만 비운다. 서비스가 한 번도 없었으면(안전 모드·시작 실패) 느린 주기로 기다리다 안전 모드면 아예 안 켠다.
//! - **띄우기 = UI 틱**([`on_tick`], `app/main_window.rs::on_tick` 한 줄). 말풍선이 없고(패널 닫힘·막대 보임·발표 모드 아님)
//!   미룬 말풍선도 없을 때만 대기열 맨 앞 하나를 `flow::show_bubble` 로 보낸다. 알림 말풍선이 떠 있으면 기다린다.
//! - **대기열이 원본**: [닫기]·30초 초과·링크 클릭에서만 빠진다. 다른 말풍선이 덮거나 발표 모드·DPI 변경으로 닫힌 것은 대기열에 남아 다시 뜬다.
//!   발표 모드 동안은 띄우지 않고 쥐고 있다가(30분 지나면 버림) 풀리면 띄운다 — 기존 규칙(F-01.15, `supplier.rs` 가 발표 모드에서 떠 있는
//!   말풍선을 닫는다)을 뒤집지 않는다. 문구 함수의 `masked` 는 그래도 켜 둔다(모르면 가리는 쪽 — `app::presentation_active`).
//! - **[이 PC 도 맞추기]**(P-12): 링크를 눌러야만 작업 스레드에서 `peers.set_hq` 를 부른다. 알림이 오는 것만으로는 아무것도 적용하지 않는다.
//! - 로그에는 종류·개수만 — 이름·주소·기기 id 는 쓰지 않는다(§16).

use super::flow::close_bubble;
use super::peers_model::{self as model, PeerKind, PeerQueue};
use super::{ACT_CLOSE, ACT_DPI, ACT_OPTIMIZE, ACT_TIMEOUT};
use crate::app::{PendingBubble, log, with};
use crate::notify::model::{BubbleContent, BubbleSource};
use pcdeck_core::ipc::peers::{self as ipc_peers, PeersCommand};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

/// 아직 닫지 않은 내 기기 알림(원본).
static QUEUE: Mutex<PeerQueue> = Mutex::new(PeerQueue::new());
static POLLER_STARTED: AtomicBool = AtomicBool::new(false);
/// 서비스가 도는 동안 꺼내는 주기.
const POLL_MS: u64 = 1_000;
/// 서비스가 아직 없을 때(시작이 늦은 경우) 기다리는 주기.
const WAIT_MS: u64 = 5_000;

fn queue() -> MutexGuard<'static, PeerQueue> {
    QUEUE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// 단조 시각(ms) — 대기열 나이 계산용.
fn mono_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    u64::try_from(START.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// 대기열에 그 알림이 있는가(미뤄 둔 말풍선 `flush_pending_bubble` 판단).
pub fn contains(id: i64) -> bool {
    queue().get(id).is_some()
}

/// 말풍선 내용 — 발표 모드(모르면 가림)면 이름·주소를 가린다. 대기열에 없으면 `None`(이미 닫힘).
pub fn content_for(id: i64) -> Option<BubbleContent> {
    let masked = crate::app::presentation_active();
    queue().get(id).map(|n| model::content(n, masked))
}

// ---------------------------------------------------------------- 꺼내기 (작업 스레드)

/// 메인 틱(0.5초)마다 UI 스레드에서 부른다 — 꺼내기 스레드를 한 번 켜고, 대기열 맨 앞을 띄울 수 있으면 띄운다.
pub fn on_tick() {
    ensure_poller();
    show_next();
}

fn ensure_poller() {
    if POLLER_STARTED.load(Ordering::Relaxed) {
        return;
    }
    // 안전 모드에서는 내 기기 서비스가 없다 — 스레드도 만들지 않는다
    if with(|a| a.safe_mode()) != Some(false) {
        return;
    }
    if POLLER_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Err(e) = std::thread::Builder::new().name("pcdeck-peers-notices".into()).spawn(poll_loop) {
        POLLER_STARTED.store(false, Ordering::SeqCst);
        log(&format!("peer-notices thread-failed err={e}"));
    }
}

fn poll_loop() {
    let mut seen_service = false;
    loop {
        match crate::app::with_peers(drain) {
            Some((events, names)) => {
                seen_service = true;
                push_all(events, &names);
                std::thread::sleep(Duration::from_millis(POLL_MS));
            }
            // 돌던 서비스가 멈췄다(앱 종료) → 끝. 아직 한 번도 없었으면 시작이 늦은 것일 수 있어 느리게 기다린다.
            None if seen_service => {
                log("peer-notices poller-stopped (no service)");
                return;
            }
            None => std::thread::sleep(Duration::from_millis(WAIT_MS)),
        }
    }
}

/// 작업 스레드에서(서비스 자리 잠금 밖 — R5-T7c): 알림을 꺼내고, 이름을 풀 칸이 있을 때만 기기 목록을 한 번 읽는다(빈 홈에서는 DB 읽기 0).
fn drain(svc: &pcdeck_core::peers::PeerService) -> (Vec<model::RawEvent>, HashMap<String, String>) {
    let events = match ipc_peers::handle(svc, PeersCommand::Events) {
        Ok(v) => model::parse_events(&v),
        Err(e) => {
            log(&format!("peer-notices events-failed {e:?}"));
            return (Vec::new(), HashMap::new());
        }
    };
    if events.is_empty() {
        return (events, HashMap::new());
    }
    let names = if events.iter().any(model::needs_names) {
        ipc_peers::handle(svc, PeersCommand::List).map(|v| model::names_from_list(&v)).unwrap_or_default()
    } else {
        HashMap::new()
    };
    (events, names)
}

fn push_all(events: Vec<model::RawEvent>, names: &HashMap<String, String>) {
    for raw in events {
        match model::map_event(&raw, names) {
            Ok(notice) => {
                let kind = notice.kind;
                let more = notice.more;
                let (id, dropped, len) = {
                    let mut q = queue();
                    let (id, dropped) = q.push(notice, mono_ms());
                    (id, dropped, q.len())
                };
                log(&format!("peer-notice queued id={id} kind={} more={more} queue={len} dropped_old={dropped}", kind.as_str()));
            }
            // 대시보드 "내 기기" 탭이 이미 보여 주는 종류(paired·pending_failed·listen_failed·wake_result) — 말풍선 없음
            Err(kind) => log(&format!("peer-notice dashboard-only kind={kind}")),
        }
    }
}

// ---------------------------------------------------------------- 띄우기 (UI 스레드)

/// 맨 앞 알림을 띄울 수 있는 상태인가 — 말풍선 없음·미룬 것 없음·패널 닫힘·막대 보임·발표 모드 아님.
fn ready_to_show() -> bool {
    with(|a| {
        !a.quitting
            && !a.safe_mode()
            && !a.presentation_active
            && a.panel.is_none()
            && a.bubble.is_none()
            && a.pending_bubble.is_none()
            && a.bar.as_ref().is_some_and(|b| unsafe { IsWindowVisible(b.hwnd) }.as_bool())
    })
    .unwrap_or(false)
}

fn show_next() {
    let empty = queue().is_empty();
    if empty || !ready_to_show() {
        return;
    }
    let (front, stale) = queue().front(mono_ms());
    if stale > 0 {
        log(&format!("peer-notice expired count={stale} (could not be shown for over 30 minutes)"));
    }
    if let Some((id, kind)) = front {
        super::flow::show_bubble(PendingBubble { id, source: BubbleSource::Peer(kind), reminder: false });
    }
}

// ---------------------------------------------------------------- 말풍선 버튼 (`WM_APP_BUBBLE`)

/// 내 기기 말풍선의 [닫기]·30초 초과·DPI 변경·링크([이 PC 도 맞추기]). `flow::on_bubble_action` 이 보낸다.
pub fn on_bubble_action(act: usize, id: i64, kind: PeerKind) {
    match act {
        ACT_CLOSE | ACT_TIMEOUT => {
            let reason = if act == ACT_CLOSE { "user_close" } else { "timeout_30s" };
            queue().remove(id);
            log(&format!("bubble-action act={act} id={id} rule={} reason={reason}", kind.as_str()));
            close_bubble(reason);
        }
        ACT_OPTIMIZE => {
            let notice = queue().remove(id);
            log(&format!("bubble-action act=link id={id} rule={}", kind.as_str()));
            close_bubble("peer_link");
            if let (PeerKind::HqAnnounced, Some(hq)) = (kind, notice.and_then(|n| n.hq_device_id)) {
                apply_hq(hq);
            }
        }
        ACT_DPI => {
            // 대기열에 남긴다 — 막대가 새 DPI 로 다시 배치된 뒤 다음 틱에 다시 뜬다
            log(&format!("bubble-action act=dpi id={id} rule={}", kind.as_str()));
            close_bubble("dpi_changed");
        }
        _ => log(&format!("bubble-action act={act} id={id} rule={} ignored", kind.as_str())),
    }
}

/// [이 PC 도 맞추기](P-12) — 사용자가 눌렀을 때만. DB 쓰기가 있어 작업 스레드에서 한다(연결 기기에 알리기는 코어가 따로 스레드로).
fn apply_hq(hq_device_id: String) {
    let spawned = std::thread::Builder::new().name("pcdeck-peers-hq".into()).spawn(move || {
        let r = crate::app::with_peers(|svc| ipc_peers::handle(svc, PeersCommand::SetHq { device_id: Some(hq_device_id) }));
        match r {
            Some(Ok(_)) => log("peer-hq-apply ok"),
            Some(Err(e)) => log(&format!("peer-hq-apply failed err={e:?}")),
            None => log("peer-hq-apply skipped (no service)"),
        }
    });
    if let Err(e) = spawned {
        log(&format!("peer-hq-apply thread-failed err={e}"));
    }
}
