//! 수집 스레드 — 주기 실행, DB 기록, 개요 신호, 설정 ack.
//!
//! 스레드는 **1개**(`pcdeck-collector`)이고 `Mutex<Inner>` + `Condvar` 위에서 잔다. 깨어나는 때:
//! 다음 틱(기본 5초, F-01.2), 또는 [`CollectorHandle`] 이 보낸 신호(설정 변경, 종료). 틱마다 하는 일은 이렇다.
//!
//! 1. [`Sampler::tick`]: 메모리·디스크·CPU 구간을 읽고 PDH 를 한 번 수집한다.
//! 2. `Overview` 를 만들어 싱크(콜백)에 **그대로** 넘긴다. 막대 표시값(`BarView`)과 "값이 바뀔 때만
//!    다시 그리기"(`RedrawGate`)는 화면 쪽 한 곳에서만 한다(R1-T3 CTO 결정 ② — 표시 입력인 디스크 칩
//!    강제·발표 모드는 화면이 쥐고 있다). 싱크 호출은 틱마다 1번(5초) — 창 메시지 하나를 게시하는 비용이다.
//! 3. 표본 시각이 됐으면(`sample_interval_sec`, 기본 60) `resource_samples` + `process_snapshots` 를 한
//!    트랜잭션으로 쓴다(`process_snapshots` 는 표본당 커밋 상위 20 + 나머지 합 1 + 읽을 수 없음 1 행 —
//!    [`crate::model::ProcessSnapshot::db_rows`]). PDH 능력 상태가 바뀌었으면 `capability_probe` 이벤트를 쓴다.
//! 4. 자기 표본 시각이 됐으면(60초) `app_self_samples` 를 쓴다.
//!
//! 종료: [`CollectorHandle::stop`] 또는 핸들 drop 이 종료 플래그를 세우고 깨운 뒤 `join` 한다.
//! 읽기·쓰기 실패는 멈추지 않고 [`CollectorStats`] 에 센다(값은 `None`).

use super::cap_track::CapabilityTracker;
use super::pdh::PdhPaths;
use super::sampler::{FullSample, Sampler, TickReading};
use super::selfmem::SelfTracker;
use super::{AVAIL_MIN_WINDOW_MS, BAR_INTERVAL_SEC, SELF_SAMPLE_INTERVAL_SEC};
use crate::db::{Database, samples};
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
}

impl Default for CollectorOptions {
    fn default() -> Self {
        CollectorOptions {
            bar_interval: Duration::from_secs(BAR_INTERVAL_SEC),
            self_interval: Duration::from_secs(SELF_SAMPLE_INTERVAL_SEC),
            sample_interval_override: None,
            pdh_paths: PdhPaths::default(),
            app_version: crate::APP_VERSION.to_owned(),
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

    /// 가장 최근 표본 시각의 프로세스 묶음. 더 신선한 표가 필요하면 [`super::snapshot_processes_now`].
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
        // 최근 5분 가용 메모리 최소 = 기록된 표본의 최소와 지금 값 중 작은 쪽 (F-01.4)
        let recorded = samples::min_avail_phys_since(self.db.conn(), tick.ts_ms - AVAIL_MIN_WINDOW_MS).ok().flatten();
        let avail_min = recorded.map_or(mem.avail_phys_bytes, |m| m.min(mem.avail_phys_bytes));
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
    let flags = Flags { settings_dirty: false, dashboard_open: false, open_alert_count: 0 };
    let mut ctx = Ctx { db, opts, shared: Arc::clone(&shared), sink, settings, caps: CapabilityTracker::new(), flags };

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
            next_tick += bar_interval;
            if next_tick <= now {
                next_tick = now + bar_interval;
            }
            let tick = sampler.tick();
            ctx.on_tick(&tick);

            if now >= next_sample {
                last_sample_at = Some(now);
                let interval = sample_interval(&ctx.settings, &ctx.opts);
                next_sample += interval;
                if next_sample <= now {
                    next_sample = now + interval;
                }
                match sampler.full_sample(&tick) {
                    Ok(full) => ctx.write_sample(&full),
                    Err(_) => shared.lock().stats.read_failures += 1,
                }
            }
            if now >= next_self {
                next_self += self_interval;
                if next_self <= now {
                    next_self = now + self_interval;
                }
                let dashboard_open = ctx.flags.dashboard_open;
                match self_tracker.sample(crate::now_ms(), dashboard_open, &ctx.opts.app_version) {
                    Ok(s) => ctx.write_self(s),
                    Err(_) => shared.lock().stats.read_failures += 1,
                }
            }
        }
    }
}
