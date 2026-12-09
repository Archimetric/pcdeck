//! 내 기기 `state_request`·`cleanup_summary_request` 응답의 로컬 상태 공급원(R5-T6b — 사양 §8.1, `peers::LocalInfo`).
//!
//! 코어 기본 공급원(`peers::SystemInfo`)은 메모리·디스크만 채운다. 이 공급원은 앱에 **이미 있는 값**을 더한다:
//!
//! | 칸 | 원천 | 없을 때 |
//! |---|---|---|
//! | `commit_ratio_milli`·`avail_phys_bytes`·`disk_*` | 그 자리에서 읽기(`SystemInfo::memory_and_disk` — 수집기와 같은 API) | null |
//! | `cpu_percent` | 수집기가 쓴 마지막 시스템 CPU 표본(`peers::local::latest_system_cpu` — 표본 간격 × 2 + 30초 안) | null |
//! | `active_mode_name` | 모드 엔진의 켜져 있는 실행 이름(`peers::local::active_mode_name`) | null = 켜진 모드 없음 |
//! | `protected_running` | 보호 판정 요약(`protect::ProtectionContext::capture` — F-19.2) 60초 캐시, 배경에서 새로 잼 | 판정 전·실패 = 참 |
//! | `os_build`·`open_window_count` | 앱에 아직 원천이 없다(R5-T6b 보고 — 새로 만들지 않음) | null |
//! | 저장공간 요약 | 저장공간 엔진의 마지막 완료 `rules` 스캔(`peers::local::last_rules_summary`). 원격 요청이 스캔을 시작하지 않는다 | 빈 목록 |
//!
//! **연결 스레드에서 불린다** — 화면 스레드 상태(`app::with` 는 스레드 지역)에 기대지 않고 자기 DB 연결만 읽는다(처음 쓸 때 연다 —
//! 연결된 기기가 없으면 아무도 부르지 않으므로 열지 않음). 쓰기 0. 보호 판정은 몇 초 걸릴 수 있어(카메라·오디오 확인) 응답을
//! 붙잡지 않게 배경 스레드 하나에서 잰다(동시에 하나만).

use pcdeck_core::db::Database;
use pcdeck_core::error::ErrorCode;
use pcdeck_core::home::DataHome;
use pcdeck_core::peers::{CategorySum, LocalInfo, LocalSnapshot, SystemInfo, local};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// 보호 판정 결과를 다시 쓰는 시간.
const PROTECT_TTL: Duration = Duration::from_secs(60);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// 앱 공급원.
pub(crate) struct AppPeerInfo {
    home: DataHome,
    db: Mutex<Option<Database>>,
    protect: Arc<ProtectCache>,
}

#[derive(Default)]
struct ProtectCache {
    /// (잰 시각, 결과).
    last: Mutex<Option<(Instant, bool)>>,
    measuring: AtomicBool,
}

/// 버려질 때 `measuring` 을 푼다(측정 스레드가 패닉으로 끝나도).
struct MeasuringDone(Arc<ProtectCache>);

impl Drop for MeasuringDone {
    fn drop(&mut self) {
        self.0.measuring.store(false, Ordering::SeqCst);
    }
}

impl AppPeerInfo {
    pub(crate) fn new(home: &DataHome) -> AppPeerInfo {
        AppPeerInfo { home: home.clone(), db: Mutex::new(None), protect: Arc::new(ProtectCache::default()) }
    }

    /// 자기 연결로 `f` — 처음 쓸 때 연다. 열지 못하면 `None`(그 칸들은 null, 다음 요청 때 다시 연다 — 래치 아님).
    fn with_db<R>(&self, f: impl FnOnce(&Database) -> R) -> Option<R> {
        let mut g = lock(&self.db);
        if g.is_none() {
            *g = Database::open(&self.home, pcdeck_core::APP_VERSION, pcdeck_core::now_ms()).ok();
        }
        g.as_ref().map(f)
    }

    /// 보호 대상 실행 중(F-19.2) — 캐시가 60초 안이면 그 값. 아니면 배경에서 새로 재고(동시에 하나), 지금은 마지막 값을 돌려준다
    /// (아직 잰 적이 없으면 참 = 판정 못 함 — 안전한 쪽).
    fn protected_running(&self) -> bool {
        let cached = *lock(&self.protect.last);
        let fresh = cached.is_some_and(|(at, _)| at.elapsed() < PROTECT_TTL);
        if !fresh && !self.protect.measuring.swap(true, Ordering::SeqCst) {
            let cache = Arc::clone(&self.protect);
            let spawned = std::thread::Builder::new().name("pcdeck-peer-protect".into()).spawn(move || {
                // 측정이 어떻게 끝나든(패닉 포함) "재는 중" 표시를 푼다 — 안 풀리면 다시 재지 않는 래치가 된다.
                let _done = MeasuringDone(Arc::clone(&cache));
                let ctx = pcdeck_core::protect::ProtectionContext::capture(&pcdeck_core::protect::CaptureOptions::default());
                *lock(&cache.last) = Some((Instant::now(), ctx.summary().protected_running()));
            });
            if spawned.is_err() {
                self.protect.measuring.store(false, Ordering::SeqCst);
            }
        }
        cached.is_none_or(|(_, v)| v)
    }
}

impl LocalInfo for AppPeerInfo {
    fn snapshot(&self) -> LocalSnapshot {
        let mut s = SystemInfo::memory_and_disk();
        let now = pcdeck_core::now_ms();
        if let Some((cpu, mode)) = self.with_db(|db| (local::latest_system_cpu(db, now), local::active_mode_name(db))) {
            s.cpu_percent = cpu;
            s.active_mode_name = mode;
        }
        // os_build·open_window_count: 앱에 원천이 없다 — null 그대로(0 으로 꾸미지 않음).
        s.protected_running = self.protected_running();
        s
    }

    fn cleanup_summary(&self) -> Result<Vec<CategorySum>, ErrorCode> {
        self.with_db(local::last_rules_summary).unwrap_or(Err(ErrorCode::Internal))
    }
}
