//! 화면이 받는 값의 **유일한 입구**.
//!
//! 공급원은 자기 스레드에서 [`UiUpdate`] 를 만들어 [`FeedSender::send`] 로 넣는다. `send` 는 채널에 넣고
//! 주 창에 `WM_APP_FEED` 를 게시해 UI 스레드를 깨운다. UI 스레드는 쌓인 것 중 **마지막 값만** 쓰고, 막대 표시값
//! (`BarView`)을 **여기 한 곳**(`app.rs` `refresh_views`)에서 만들어 core [`pcdeck_core::model::RedrawGate`] 가
//! `true` 일 때만 다시 그린다(F-01.2 — 같은 표시 값이면 그리지 않음).
//!
//! 공급원 두 가지 (`app.rs` `start_source` 한 곳에서 고른다):
//! - 실제 수집기(기본): core `collector::spawn` 의 싱크가 틱(5초)마다 `UiUpdate { overview, processes: None }` 을
//!   보낸다. 프로세스 표는 UI 가 받을 때 `CollectorHandle::latest_processes()`(마지막 표본 시각의 묶음)로 채운다.
//! - `--fake-data[=…]`: 시험·데모용 [`FakeSource`] (프로세스 표 포함).

use crate::args::FakeScenario;
use crate::text::gib_bytes;
use pcdeck_core::model::{Overview, ProcessGroup, ProcessSnapshot};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// 한 번의 갱신 묶음.
#[derive(Clone, Debug, PartialEq)]
pub struct UiUpdate {
    pub overview: Overview,
    /// 프로세스 묶음 (없으면 패널 표가 "아직 없음").
    pub processes: Option<ProcessSnapshot>,
}

#[derive(Clone)]
pub struct FeedSender {
    tx: Sender<UiUpdate>,
    hwnd: isize,
    msg: u32,
}

impl FeedSender {
    /// 반환: UI 쪽이 이미 닫혔으면 false (공급원은 멈추면 된다).
    pub fn send(&self, update: UiUpdate) -> bool {
        if self.tx.send(update).is_err() {
            return false;
        }
        let hwnd = HWND(self.hwnd as *mut core::ffi::c_void);
        // 게시 실패(창이 이미 없음)는 종료 중이라는 뜻이다.
        unsafe { PostMessageW(Some(hwnd), self.msg, WPARAM(0), LPARAM(0)) }.is_ok()
    }
}

/// UI 스레드가 쥔 받는 쪽.
pub struct FeedReceiver {
    rx: Receiver<UiUpdate>,
}

impl FeedReceiver {
    /// 쌓인 값 중 마지막 것.
    pub fn latest(&self) -> Option<UiUpdate> {
        let mut last = None;
        while let Ok(u) = self.rx.try_recv() {
            last = Some(u);
        }
        last
    }
}

pub fn channel_for(hwnd: HWND, msg: u32) -> (FeedSender, FeedReceiver) {
    let (tx, rx) = channel();
    (FeedSender { tx, hwnd: hwnd.0 as isize, msg }, FeedReceiver { rx })
}

/// 값 공급원. `run` 은 자기 스레드에서 돌고 `stop` 이 켜지면 돌아온다.
pub trait Source: Send + 'static {
    fn name(&self) -> &'static str;
    fn run(self: Box<Self>, out: FeedSender, stop: Arc<AtomicBool>);
}

/// 실행 중인 공급원 스레드.
pub struct Running {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Running {
    pub fn spawn(source: Box<dyn Source>, out: FeedSender) -> std::io::Result<Running> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = std::thread::Builder::new()
            .name(format!("pcdeck-feed-{}", source.name()))
            .spawn(move || source.run(out, flag))?;
        Ok(Running { stop, handle: Some(handle) })
    }

    /// 멈춤 신호 후 스레드가 끝나기를 기다린다 (공급원은 100 ms 단위로 신호를 본다).
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 멈춤 신호를 보며 `total` 만큼 잔다. 신호가 오면 false.
pub fn sleep_unless_stopped(total: Duration, stop: &AtomicBool) -> bool {
    let step = Duration::from_millis(100);
    let mut slept = Duration::ZERO;
    while slept < total {
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        std::thread::sleep(step);
        slept += step;
    }
    !stop.load(Ordering::SeqCst)
}

/// 시험·데모용 가짜 공급원 (`--fake-data`). 5초마다 값을 보낸다(F-01.2 의 읽기 주기).
pub struct FakeSource {
    pub scenario: FakeScenario,
    pub interval: Duration,
}

impl FakeSource {
    pub fn new(scenario: FakeScenario) -> FakeSource {
        FakeSource { scenario, interval: Duration::from_secs(5) }
    }
}

fn group(exe: &str, count: i64, commit_gb: f64) -> ProcessGroup {
    ProcessGroup {
        exe_name: exe.to_owned(),
        process_count: count,
        commit_bytes: Some(gib_bytes(commit_gb)),
        working_set_bytes: None,
        cpu_percent_avg: None,
    }
}

/// 가짜 값 한 묶음 (GB = 2^30, `text` 머리말). `step` 은 `Cycle` 에서만 쓴다.
pub fn fake_update(scenario: FakeScenario, step: u64, ts_ms: i64) -> UiUpdate {
    let limit = gib_bytes(34.7);
    let used = match scenario {
        FakeScenario::Normal => gib_bytes(21.5),
        FakeScenario::Caution => gib_bytes(27.0),
        FakeScenario::Danger => gib_bytes(31.0),
        FakeScenario::Unknown | FakeScenario::Blind => 0,
        FakeScenario::DiskLow => gib_bytes(21.5),
        FakeScenario::Cycle => [gib_bytes(21.5), gib_bytes(27.0), gib_bytes(31.0)][(step % 3) as usize],
    };
    let overview = Overview {
        ts_ms,
        commit_used_bytes: used,
        commit_limit_bytes: if matches!(scenario, FakeScenario::Unknown | FakeScenario::Blind) { 0 } else { limit },
        avail_phys_min_5min_bytes: (scenario != FakeScenario::Blind).then(|| gib_bytes(0.7)),
        disk_free_bytes: match scenario {
            FakeScenario::Blind => None,
            FakeScenario::DiskLow => Some(gib_bytes(12.0)),
            _ => Some(gib_bytes(170.0)),
        },
        disk_total_bytes: (scenario != FakeScenario::Blind).then(|| gib_bytes(500.0)),
        open_alert_count: 0,
    };
    let processes = ProcessSnapshot {
        ts_ms,
        groups: vec![
            group("chrome.exe", 34, 4.7),
            group("claude.exe", 6, 2.9),
            group("Code.exe", 12, 1.8),
            group("msedgewebview2.exe", 9, 1.1),
            group("Zoom.exe", 3, 0.6),
            group("explorer.exe", 1, 0.2),
        ],
        unreadable_count: 47,
    };
    UiUpdate { overview, processes: Some(processes) }
}

impl Source for FakeSource {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn run(self: Box<Self>, out: FeedSender, stop: Arc<AtomicBool>) {
        let mut step = 0u64;
        loop {
            if !out.send(fake_update(self.scenario, step, pcdeck_core::now_ms())) {
                return;
            }
            step += 1;
            if !sleep_unless_stopped(self.interval, &stop) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pcdeck_core::model::{BarView, GaugeLevel, RedrawGate};

    #[test]
    fn fake_scenarios_have_expected_levels() {
        let lv = |s| fake_update(s, 0, 1).overview.level();
        assert_eq!(lv(FakeScenario::Normal), GaugeLevel::Normal);
        assert_eq!(lv(FakeScenario::Caution), GaugeLevel::Caution);
        assert_eq!(lv(FakeScenario::Danger), GaugeLevel::Danger);
        assert_eq!(lv(FakeScenario::Unknown), GaugeLevel::Unknown);
        let u = fake_update(FakeScenario::Normal, 0, 1);
        assert_eq!(BarView::from_overview(&u.overview, false, false).commit_percent, Some(62));
        assert_eq!(u.processes.map(|p| p.unreadable_count), Some(47));
    }

    /// 같은 값이 5초마다 와도 다시 그리기 신호는 처음 한 번뿐 (F-01.2).
    #[test]
    fn identical_updates_redraw_once() {
        let mut gate = RedrawGate::new();
        let mut redraws = 0;
        for i in 0..5 {
            let u = fake_update(FakeScenario::Normal, 0, i);
            if gate.offer(BarView::from_overview(&u.overview, false, false)) {
                redraws += 1;
            }
        }
        assert_eq!(redraws, 1);
        let mut gate = RedrawGate::new();
        let mut redraws = 0;
        for i in 0..6 {
            let u = fake_update(FakeScenario::Cycle, i, i as i64);
            if gate.offer(BarView::from_overview(&u.overview, false, false)) {
                redraws += 1;
            }
        }
        assert_eq!(redraws, 6);
    }
}
