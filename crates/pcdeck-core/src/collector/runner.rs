//! 수집 스레드 — 주기 실행, DB 기록, 개요 신호, 설정 ack.
//!
//! 스레드는 **1개**(`pcdeck-collector`)이고 `Mutex<Inner>` + `Condvar` 위에서 잔다. 깨어나는 때:
//! 다음 틱(기본 5초, F-01.2), 또는 [`CollectorHandle`] 이 보낸 신호(설정 변경, 종료). 틱마다 하는 일은 이렇다.
//!
//! 1. [`Sampler::tick`]: 메모리·디스크·CPU 구간을 읽는다. PDH 는 표본 틱과 그 직전 틱에만 모은다
//!    (`plan_tick` — 비율 카운터는 두 수집 사이 구간 값이라 그 둘이면 충분하다).
//! 2. `Overview` 를 만들어 싱크(콜백)에 **그대로** 넘긴다. 막대 표시값(`BarView`)과 "값이 바뀔 때만
//!    다시 그리기"(`RedrawGate`)는 화면 쪽 한 곳에서만 한다(R1-T3 CTO 결정 ② — 표시 입력인 디스크 칩
//!    강제·발표 모드는 화면이 쥐고 있다). 싱크 호출은 틱마다 1번(5초) — 창 메시지 하나를 게시하는 비용이다.
//! 3. 표본 시각이 됐으면(`sample_interval_sec`, 기본 60) `resource_samples` + `process_snapshots` 를 한
//!    트랜잭션으로 쓴다(`process_snapshots` 는 표본당 커밋 상위 20 + 나머지 합 1 + 읽을 수 없음 1 행 —
//!    [`crate::model::ProcessSnapshot::db_rows`]). PDH 능력 상태가 바뀌었으면 `capability_probe` 이벤트를 쓴다.
//! 4. 자기 표본 시각이 됐으면(60초) `app_self_samples` 를 쓴다.
//! 5. 보존 정리 시각이 됐으면(시작 2분 뒤, 그 뒤 하루 1회) [`crate::db::retention::prune`] 을 부른다. 한 번에 지우는 양에
//!    상한이 있어, 남은 것이 있으면 다음 틱에 이어서 한다(틱이 오래 멈추지 않게).
//!
//! 종료: [`CollectorHandle::stop`] 또는 핸들 drop 이 종료 플래그를 세우고 깨운 뒤 `join` 한다.
//! 읽기·쓰기 실패는 멈추지 않고 [`CollectorStats`] 에 센다(값은 `None`).

use super::avail_window::AvailWindow;
use super::cap_track::CapabilityTracker;
use super::pdh::PdhPaths;
use super::sampler::{FullSample, Sampler, TickReading};
use super::selfmem::SelfTracker;
use super::{AVAIL_MIN_WINDOW_MS, BAR_INTERVAL_SEC, SELF_SAMPLE_INTERVAL_SEC};
use crate::db::{Database, retention, samples};
use crate::event_log;
use crate::modes::store as modes_store;
use crate::model::{AppSelfSample, CapabilityStatus, Overview, ProcessSnapshot};
use crate::settings::defs::CONSUMER_COLLECTOR;
use crate::settings::{Settings, store};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const SAMPLE_INTERVAL_KEY: &str = "sample_interval_sec";
/// 틱 간격 하한 (시험이 짧게 줄일 수 있게 하되 바쁜 루프는 막는다).
const MIN_TICK: Duration = Duration::from_millis(50);

pub struct CollectorOptions {
    /// 막대용 값을 읽는 주기 (F-01.2: 5초).
    pub bar_interval: Duration,
    /// `app_self_samples` 주기 (F-00.9: 60초). 시험이 줄여 쓴다.
    pub self_interval: Duration,
    /// 표본 간격을 설정이 아니라 이 값으로 고정한다 (시험 전용 — 설정 최솟값은 10초).
    pub sample_interval_override: Option<Duration>,
    pub pdh_paths: PdhPaths,
    /// `app_self_samples.app_version`
    pub app_version: String,
    /// 시작 뒤 첫 보존 정리까지 (03 §4.2 — 시작 직후의 막대 첫 표시와 겹치지 않게 조금 미룬다).
    pub retention_first_delay: Duration,
    /// 보존 정리 주기 (03 §4.2: 하루 1회).
    pub retention_interval: Duration,
}

/// 첫 보존 정리 지연 기본값.
pub const RETENTION_FIRST_DELAY: Duration = Duration::from_secs(120);
/// 보존 정리 주기 기본값 (하루).
pub const RETENTION_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

impl Default for CollectorOptions {
    fn default() -> Self {
        CollectorOptions {
            bar_interval: Duration::from_secs(BAR_INTERVAL_SEC),
            self_interval: Duration::from_secs(SELF_SAMPLE_INTERVAL_SEC),
            sample_interval_override: None,
            pdh_paths: PdhPaths::default(),
            app_version: crate::APP_VERSION.to_owned(),
            retention_first_delay: RETENTION_FIRST_DELAY,
            retention_interval: RETENTION_INTERVAL,
        }
    }
}

/// 틱마다 새 개요를 받는 콜백. 수집 스레드에서 불린다 — 오래 걸리면 안 된다(창 메시지를 게시하고
/// 돌아올 것). 다시 그릴지는 받는 쪽(화면)이 `BarView` + `RedrawGate` 로 정한다.
pub type Sink = Box<dyn Fn(Overview) + Send + 'static>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CollectorStats {
    pub ticks: u64,
    pub samples_written: u64,
    pub process_rows_written: u64,
    pub self_samples_written: u64,
    pub capability_events_written: u64,
    /// 싱크에 개요를 넘긴 횟수 (틱마다 1 — 메모리를 못 읽은 틱은 제외)
    pub overview_signals: u64,
    /// 읽기 실패(메모리를 못 읽어 표본을 못 만든 틱, 자기 표본 실패 등)
    pub read_failures: u64,
    /// DB 쓰기 실패
    pub write_failures: u64,
    pub last_tick_micros: u64,
    pub last_sample_micros: u64,
    /// 보존 정리(03 §4.2)를 끝까지 마친 횟수 / 지운 행 합계 / 실패 횟수(실패해도 다음 주기에 다시 — 래치 없음).
    pub retention_runs: u64,
    pub retention_rows_deleted: u64,
    pub retention_failures: u64,
}

struct Inner {
    stop: bool,
    settings_dirty: bool,
    dashboard_open: bool,
    open_alert_count: i64,
    latest_overview: Option<Overview>,
    latest_processes: Option<ProcessSnapshot>,
    latest_self: Option<AppSelfSample>,
    capabilities: Vec<CapabilityStatus>,
    stats: CollectorStats,
}

struct Shared {
    inner: Mutex<Inner>,
    cv: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// 수집기 핸들. drop 하면 수집 스레드를 멈추고 기다린다.
pub struct CollectorHandle {
    shared: Arc<Shared>,
    join: Option<JoinHandle<()>>,
}

/// 수집 스레드를 시작한다. `db` 는 수집기 전용 연결이다(화면 쪽 읽기는 `Database::open` 을 따로 한다).
/// `sink` = 틱마다 새 개요를 받는 콜백(없으면 `latest_*` 를 읽어 가면 된다).
pub fn spawn(db: Database, opts: CollectorOptions, sink: Option<Sink>) -> std::io::Result<CollectorHandle> {
    let shared = Arc::new(Shared {
        inner: Mutex::new(Inner {
            stop: false,
            settings_dirty: false,
            dashboard_open: false,
            open_alert_count: 0,
            latest_overview: None,
            latest_processes: None,
            latest_self: None,
            capabilities: Vec::new(),
            stats: CollectorStats::default(),
        }),
        cv: Condvar::new(),
    });
    let worker = Arc::clone(&shared);
    let join = std::thread::Builder::new()
        .name("pcdeck-collector".to_owned())
        .stack_size(1024 * 1024)
        .spawn(move || run(db, opts, worker, sink))?;
    Ok(CollectorHandle { shared, join: Some(join) })
}

impl CollectorHandle {
    fn poke(&self, f: impl FnOnce(&mut Inner)) {
        f(&mut self.shared.lock());
        self.shared.cv.notify_all();
    }

    /// 가장 최근 틱의 개요 (아직 없으면 `None`).
    pub fn latest_overview(&self) -> Option<Overview> {
        self.shared.lock().latest_overview.clone()
    }

    /// 가장 최근 표본 시각의 프로세스 묶음.
    pub fn latest_processes(&self) -> Option<ProcessSnapshot> {
        self.shared.lock().latest_processes.clone()
    }

    pub fn latest_self_sample(&self) -> Option<AppSelfSample> {
        self.shared.lock().latest_self.clone()
    }

    /// PDH 5종의 현재 능력 상태 (`diagnostics.capabilities` 용). 첫 표본 전에는 빈 목록.
    pub fn capabilities(&self) -> Vec<CapabilityStatus> {
        self.shared.lock().capabilities.clone()
    }

    pub fn stats(&self) -> CollectorStats {
        self.shared.lock().stats.clone()
    }

    /// 설정이 바뀌었다 — 다시 읽고, 수집기 소비 설정이 적용 대기였으면 ack 한다 (IF-08).
    pub fn settings_changed(&self) {
        self.poke(|i| i.settings_dirty = true);
    }

    /// 대시보드가 열려 있는지 (`app_self_samples.dashboard_open`). 다음 자기 표본부터 반영된다
    /// (깨우지 않는다 — 표본 주기를 앞당길 이유가 없다).
    pub fn set_dashboard_open(&self, open: bool) {
        self.shared.lock().dashboard_open = open;
    }

    /// 열린 알림 수 (`Overview.open_alert_count`) — 알림 엔진(화면 스레드)이 바뀔 때 부른다.
    /// 다음 틱의 개요부터 반영된다(깨우지 않는다).
    pub fn set_open_alert_count(&self, n: i64) {
        self.shared.lock().open_alert_count = n.max(0);
    }

    /// 수집 스레드를 멈추고 끝날 때까지 기다린다.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.shared.lock().stop = true;
        self.shared.cv.notify_all();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for CollectorHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// ---------------------------------------------------------------------------------------------
// 수집 스레드 본체
// ---------------------------------------------------------------------------------------------

struct Flags {
    settings_dirty: bool,
    dashboard_open: bool,
    open_alert_count: i64,
}

/// 신호를 기다린다. `None` = 종료.
fn wait_for_event(shared: &Shared, next_tick: Instant) -> Option<Flags> {
    let mut guard = shared.lock();
    loop {
        if guard.stop {
            return None;
        }
        let now = Instant::now();
        if guard.settings_dirty || now >= next_tick {
            break;
        }
        guard = shared.cv.wait_timeout(guard, next_tick - now).unwrap_or_else(|e| e.into_inner()).0;
    }
    let flags = Flags {
        settings_dirty: std::mem::take(&mut guard.settings_dirty),
        dashboard_open: guard.dashboard_open,
        open_alert_count: guard.open_alert_count,
    };
    Some(flags)
}

/// 설정을 읽고, 수집기 소비 설정이 적용 대기이면 ack (IF-08). 저장된 값이 잘못돼 기본값으로 동작하면
/// ack 의 값이 저장 값과 달라 `Mismatch` 가 되고 대기 상태가 남는다(화면이 "적용 안 됨" 으로 안내).
fn load_and_ack(db: &mut Database, shared: &Shared) -> Settings {
    let settings = match store::load(db.conn()) {
        Ok((s, _issues)) => s,
        Err(_) => {
            shared.lock().stats.read_failures += 1;
            return Settings::default();
        }
    };
    let pending = matches!(store::entry(db.conn(), SAMPLE_INTERVAL_KEY), Ok(e) if e.state == Some(store::ApplyState::Pending));
    if pending {
        let effective = settings.sample_interval_sec.to_string();
        if store::ack(db.conn_mut(), SAMPLE_INTERVAL_KEY, &effective, CONSUMER_COLLECTOR, crate::now_ms()).is_err() {
            shared.lock().stats.write_failures += 1;
        }
    }
    settings
}

fn sample_interval(settings: &Settings, opts: &CollectorOptions) -> Duration {
    opts.sample_interval_override.unwrap_or_else(|| Duration::from_secs(u64::from(settings.sample_interval_sec)))
}

struct Ctx {
    db: Database,
    opts: CollectorOptions,
    shared: Arc<Shared>,
    sink: Option<Sink>,
    settings: Settings,
    caps: CapabilityTracker,
    flags: Flags,
    avail: AvailWindow,
}

/// 다음 시각을 한 간격 뒤로 민다. 이미 지났으면(늦은 틱·절전 복귀) 지금부터 한 간격 뒤.
fn advance(next: &mut Instant, now: Instant, interval: Duration) {
    *next += interval;
    if *next <= now {
        *next = now + interval;
    }
}

/// 이번 틱에 할 일 중 시각으로 정해지는 것.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TickPlan {
    /// 표본을 쓴다 (PDH 를 모아 읽는다 — [`Sampler::full_sample`]).
    sample: bool,
    /// 표본은 아니지만 다음 틱이 표본 틱이다 — PDH 를 모아 비율 구간의 시작점을 잡는다.
    pdh_baseline: bool,
}

/// `now` 에 도는 틱의 계획을 세우고 다음 틱·표본 시각을 민다. PDH 수집은 표본 틱과 그 직전 틱에만 한다:
/// 표본 틱의 수집이 다음 표본의 시작점도 되므로(표본 간격 = 틱 간격이면 틱마다 한 번) 한 틱에 두 번 모으는 일은
/// 없다. 직전 틱을 놓쳐도(늦은 틱, 표본 간격 변경) 값은 조금 더 긴 구간의 올바른 비율이다.
fn plan_tick(
    now: Instant,
    next_tick: &mut Instant,
    next_sample: &mut Instant,
    bar_interval: Duration,
    sample_interval: Duration,
) -> TickPlan {
    advance(next_tick, now, bar_interval);
    let sample = now >= *next_sample;
    if sample {
        advance(next_sample, now, sample_interval);
    }
    TickPlan { sample, pdh_baseline: !sample && *next_sample <= *next_tick }
}

impl Ctx {
    /// 개요를 저장하고 싱크에 넘긴다 (다시 그릴지는 화면이 정한다 — 머리말 2).
    fn publish(&mut self, overview: Overview) {
        {
            let mut inner = self.shared.lock();
            inner.latest_overview = Some(overview.clone());
            inner.stats.overview_signals += 1;
        }
        if let Some(sink) = &self.sink {
            sink(overview);
        }
    }

    fn on_tick(&mut self, tick: &TickReading) {
        {
            let mut inner = self.shared.lock();
            inner.stats.ticks += 1;
            inner.stats.last_tick_micros = tick.micros;
        }
        let Ok(mem) = tick.memory else {
            self.shared.lock().stats.read_failures += 1;
            return;
        };
        // 최근 5분 가용 메모리 최소 = 창 안 틱 값의 최소 (F-01.4). 시작 직후 창이 아직 틱으로 차지 않은 동안만
        // 기록된 표본(앱을 켜기 전 값)의 최소를 함께 본다 — avail_window 머리말.
        self.avail.push(tick.ts_ms, mem.avail_phys_bytes);
        let mut avail_min = self.avail.min().unwrap_or(mem.avail_phys_bytes);
        if self.avail.needs_recorded(tick.ts_ms)
            && let Ok(Some(recorded)) = samples::min_avail_phys_since(self.db.conn(), tick.ts_ms - AVAIL_MIN_WINDOW_MS)
        {
            avail_min = avail_min.min(recorded);
        }
        let disk = tick.disk.ok();
        let overview = Overview {
            ts_ms: tick.ts_ms,
            commit_used_bytes: mem.commit_used_bytes,
            commit_limit_bytes: mem.commit_limit_bytes,
            avail_phys_min_5min_bytes: Some(avail_min),
            disk_free_bytes: disk.map(|d| d.free_bytes),
            disk_total_bytes: disk.map(|d| d.total_bytes),
            open_alert_count: self.flags.open_alert_count,
        };
        self.publish(overview);
    }

    /// 표본에 붙일 활성 모드 실행 번호 (`resource_samples.active_run_id`, D1). 엔진은 다른 연결·스레드이므로 엔진
    /// 신호를 받지 않고 **쓰는 순간 DB 에서 읽는다**: 엔진 코드와 결합이 없고, 앱을 다시 시작한 뒤에도 DB 의 `mode_runs`
    /// 가 맞는 답이다. 트랜잭션 **밖**의 짧은 읽기다(읽기→쓰기로 올리는 트랜잭션이 엔진의 쓰기와 겹쳐 표본째 잃지 않게).
    /// 읽지 못하면 `None` 으로 쓰되 읽기 실패로 센다(표본 자체를 버리지는 않는다).
    fn active_run(&mut self) -> Option<i64> {
        match modes_store::active_run_for_sample(self.db.conn()) {
            Ok(id) => id,
            Err(_) => {
                self.shared.lock().stats.read_failures += 1;
                None
            }
        }
    }

    fn write_sample(&mut self, full: &FullSample) {
        let mut sample = full.sample.clone();
        sample.active_run_id = self.active_run();
        let result = (|| -> rusqlite::Result<usize> {
            let tx = self.db.conn_mut().transaction()?;
            let id = samples::insert_resource_sample(&tx, &sample)?;
            let rows = match &full.processes {
                Some(p) => samples::insert_process_snapshot(&tx, p, Some(id))?,
                None => 0,
            };
            tx.commit()?;
            Ok(rows)
        })();
        let changed = self.caps.changed(&full.capabilities);
        let mut events_ok = 0u64;
        let mut events_failed = 0u64;
        for status in &changed {
            let Some(rec) = status.to_event(full.sample.ts_ms) else { continue };
            match event_log::write(self.db.conn(), &rec) {
                Ok(_) => events_ok += 1,
                Err(_) => events_failed += 1,
            }
        }
        let mut inner = self.shared.lock();
        match result {
            Ok(rows) => {
                inner.stats.samples_written += 1;
                inner.stats.process_rows_written += rows as u64;
            }
            Err(_) => inner.stats.write_failures += 1,
        }
        inner.stats.capability_events_written += events_ok;
        inner.stats.write_failures += events_failed;
        inner.stats.last_sample_micros = full.micros;
        inner.capabilities = full.capabilities.clone();
        if let Some(p) = &full.processes {
            inner.latest_processes = Some(p.clone());
        }
    }

    /// 보존 정리 한 번(03 §4.2). 반환: 지울 것이 남아 곧 다시 불러야 하는가.
    fn prune(&mut self) -> bool {
        let result = retention::prune(self.db.conn_mut(), crate::now_ms(), retention::DEFAULT_BUDGET);
        let mut inner = self.shared.lock();
        match result {
            Ok(report) => {
                inner.stats.retention_rows_deleted += report.total() as u64;
                if !report.more {
                    inner.stats.retention_runs += 1;
                }
                report.more
            }
            Err(_) => {
                inner.stats.retention_failures += 1;
                false
            }
        }
    }

    fn write_self(&mut self, sample: AppSelfSample) {
        let ok = samples::insert_app_self_sample(self.db.conn(), &sample).is_ok();
        let mut inner = self.shared.lock();
        if ok {
            inner.stats.self_samples_written += 1;
        } else {
            inner.stats.write_failures += 1;
        }
        inner.latest_self = Some(sample);
    }
}

fn run(db: Database, opts: CollectorOptions, shared: Arc<Shared>, sink: Option<Sink>) {
    let mut db = db;
    let settings = load_and_ack(&mut db, &shared);
    // 이 스레드 안에서 만든다: PDH 질의 핸들이 스레드 사이를 오가지 않는다.
    let mut sampler = Sampler::new(&opts.pdh_paths);
    let mut self_tracker = SelfTracker::new();
    let bar_interval = opts.bar_interval.max(MIN_TICK);
    let self_interval = opts.self_interval.max(MIN_TICK);

    let t0 = Instant::now();
    let mut next_tick = t0;
    // 첫 표본·첫 자기 표본은 한 틱 뒤 — 그때 비율 카운터·CPU 구간이 생긴다.
    let mut next_sample = t0 + bar_interval;
    let mut last_sample_at: Option<Instant> = None;
    let mut next_self = t0 + bar_interval;
    let mut next_prune = t0 + opts.retention_first_delay;
    let retention_interval = opts.retention_interval.max(MIN_TICK);
    let flags = Flags { settings_dirty: false, dashboard_open: false, open_alert_count: 0 };
    let mut ctx = Ctx {
        db,
        opts,
        shared: Arc::clone(&shared),
        sink,
        settings,
        caps: CapabilityTracker::new(),
        flags,
        avail: AvailWindow::new(AVAIL_MIN_WINDOW_MS),
    };

    while let Some(flags) = wait_for_event(&shared, next_tick) {
        ctx.flags = flags;
        if ctx.flags.settings_dirty {
            let before = sample_interval(&ctx.settings, &ctx.opts);
            ctx.settings = load_and_ack(&mut ctx.db, &shared);
            let after = sample_interval(&ctx.settings, &ctx.opts);
            // 간격이 실제로 바뀌었고 이미 표본을 쓴 뒤일 때만 다시 잡는다. 화면이 시작할 때 설정을 알려도
            // (값 그대로) 첫 표본(한 틱 뒤)이 60초 뒤로 밀리지 않게.
            if after != before
                && let Some(last) = last_sample_at
            {
                next_sample = last + after;
            }
        }

        let now = Instant::now();
        if now >= next_tick {
            let interval = sample_interval(&ctx.settings, &ctx.opts);
            let plan = plan_tick(now, &mut next_tick, &mut next_sample, bar_interval, interval);
            let tick = sampler.tick();
            ctx.on_tick(&tick);

            if plan.sample {
                last_sample_at = Some(now);
                match sampler.full_sample(&tick) {
                    Ok(full) => ctx.write_sample(&full),
                    Err(_) => shared.lock().stats.read_failures += 1,
                }
            } else if plan.pdh_baseline {
                sampler.collect_pdh();
            }
            if now >= next_self {
                advance(&mut next_self, now, self_interval);
                let dashboard_open = ctx.flags.dashboard_open;
                match self_tracker.sample(crate::now_ms(), dashboard_open, &ctx.opts.app_version) {
                    Ok(s) => ctx.write_self(s),
                    Err(_) => shared.lock().stats.read_failures += 1,
                }
            }
            if now >= next_prune {
                // 남은 것이 있으면 다음 틱에 이어서, 다 지웠거나 실패했으면 다음 주기에.
                next_prune = if ctx.prune() { now + bar_interval } else { now + retention_interval };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    /// `run` 과 같은 순서로 틱을 흉내 낸다. 틱은 예정 시각(`next_tick`)에 돌되 `late(i)` 만큼 늦을 수 있다.
    /// `change = Some((i, 새 간격))` 이면 i 번째 틱 직전에 표본 간격 설정이 바뀐다(`run` 의 settings_dirty 처리와 같다).
    /// 반환: (틱 시각 오프셋, 계획).
    fn simulate(
        bar: Duration,
        sample: Duration,
        n: usize,
        late: impl Fn(usize) -> Duration,
        change: Option<(usize, Duration)>,
    ) -> Vec<(Duration, TickPlan)> {
        let t0 = Instant::now();
        let mut next_tick = t0;
        let mut next_sample = t0 + bar;
        let mut interval = sample;
        let mut last_sample_at: Option<Instant> = None;
        let mut out = Vec::new();
        for i in 0..n {
            let now = next_tick + late(i);
            if let Some((at, after)) = change
                && at == i
            {
                if after != interval
                    && let Some(last) = last_sample_at
                {
                    next_sample = last + after;
                }
                interval = after;
            }
            let plan = plan_tick(now, &mut next_tick, &mut next_sample, bar, interval);
            assert!(!(plan.sample && plan.pdh_baseline), "한 틱에 두 번 모으지 않는다");
            if plan.sample {
                last_sample_at = Some(now);
            }
            out.push((now - t0, plan));
        }
        out
    }

    fn collects(p: &TickPlan) -> bool {
        p.sample || p.pdh_baseline
    }

    /// 표본 틱마다 바로 앞 틱이 PDH 를 모았는가 — 구간이 한 틱이다 (`skip` 개의 앞쪽 표본은 보지 않는다).
    fn every_sample_has_baseline_one_tick_before(run: &[(Duration, TickPlan)], skip: usize) {
        let samples: Vec<usize> = (1..run.len()).filter(|&i| run[i].1.sample).collect();
        for &i in samples.iter().skip(skip) {
            assert!(collects(&run[i - 1].1), "표본 틱 {:?} 의 앞 틱 {:?} 이 모으지 않았다", run[i].0, run[i - 1].0);
        }
    }

    #[test]
    fn default_intervals_collect_pdh_twice_per_sample_instead_of_every_tick() {
        // 5초 틱 · 60초 표본, 한 시간 = 720 틱
        let run = simulate(secs(5), secs(60), 720, |_| Duration::ZERO, None);
        let samples = run.iter().filter(|(_, p)| p.sample).count();
        let collected = run.iter().filter(|(_, p)| collects(p)).count();
        assert_eq!(samples, 60);
        assert_eq!(collected, 120, "틱마다(720) 가 아니라 표본당 두 번");
        // 첫 표본은 한 틱 뒤(5초) — 첫 틱(0초)이 그 시작점을 잡는다
        assert_eq!(run[0].1, TickPlan { sample: false, pdh_baseline: true });
        assert_eq!(run[1].1, TickPlan { sample: true, pdh_baseline: false });
        every_sample_has_baseline_one_tick_before(&run, 0);
    }

    #[test]
    fn sample_interval_equal_to_tick_collects_once_every_tick() {
        let run = simulate(secs(5), secs(5), 100, |_| Duration::ZERO, None);
        assert!(run.iter().all(|(_, p)| collects(p)), "틱마다 한 번");
        assert_eq!(run.iter().filter(|(_, p)| p.sample).count(), 99);
    }

    #[test]
    fn late_tick_still_samples_with_a_longer_but_valid_window() {
        // 12번째 틱(표본 직전 틱 자리)이 7초 늦어 표본 시각을 넘긴다 — 그 틱이 표본을 쓰고, 이후 다시 제자리
        let run = simulate(secs(5), secs(60), 200, |i| if i == 12 { secs(7) } else { Duration::ZERO }, None);
        assert!(run[12].1.sample, "{:?}", run[12]);
        let samples = run.iter().filter(|(_, p)| p.sample).count();
        assert!(samples >= 15, "{samples}");
        every_sample_has_baseline_one_tick_before(&run, 2);
    }

    #[test]
    fn sample_interval_change_keeps_two_collects_per_sample() {
        // 60초로 돌다가 16번째 틱에 10초로 바뀐다 -> 이후 표본 틱마다 앞 틱이 시작점을 잡는다
        let run = simulate(secs(5), secs(60), 200, |_| Duration::ZERO, Some((16, secs(10))));
        let after: Vec<_> = run[16..].to_vec();
        let samples = after.iter().filter(|(_, p)| p.sample).count();
        let collected = after.iter().filter(|(_, p)| collects(p)).count();
        assert!(samples >= 90, "{samples}");
        assert!(collected <= samples * 2 + 1, "{collected} / {samples}");
        // 바뀐 직후 첫 표본은 시작점 없이 더 긴 구간일 수 있다 — 그 뒤로는 한 틱 구간
        every_sample_has_baseline_one_tick_before(&after, 1);
    }

    #[test]
    fn advance_skips_missed_slots_instead_of_catching_up() {
        let t0 = Instant::now();
        let mut next = t0 + secs(5);
        advance(&mut next, t0 + secs(5), secs(5));
        assert_eq!(next, t0 + secs(10));
        // 절전 복귀처럼 여러 칸을 놓쳤으면 지금부터 한 간격 뒤 (밀린 틱을 몰아서 돌지 않는다)
        advance(&mut next, t0 + secs(100), secs(5));
        assert_eq!(next, t0 + secs(105));
    }
}
