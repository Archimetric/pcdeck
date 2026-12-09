//! 판정 재료 모으기 — 프로세스 트리 + ⓑ 행동 판정을 한 번에 읽어 [`ProtectionContext`] 를 만든다.
//!
//! - 오디오·카메라 판정은 **각자 전용 스레드**에서 돈다(COM MTA 를 그 스레드에서만 초기화 — 화면
//!   스레드의 COM 상태를 건드리지 않는다). 그동안 호출 스레드는 프로세스 트리를 읽는다.
//! - 각 판정은 `probe_timeout` 안에 끝나야 한다. 넘으면 그 갈래는 `Failed("시간 초과")` → 보호
//!   (fail-closed). 늦게 끝난 스레드는 결과를 버리고 혼자 끝난다(기다리지 않는다).
//! - 스레드를 못 만들거나 스레드가 패닉하면 그 갈래도 `Failed`.
//!
//! # 카메라 결과 다시 쓰기 ([`CameraReuse`], R2-T3c)
//!
//! 카메라 갈래는 보고를 기다리느라(첫 보고 + 100 ms, 보고가 없으면 최대 1초) 판정 비용의 대부분이다. 짧은 시간 안에
//! 여러 번 판정하는 쪽(모드 엔진의 적용 한 번 — 계획 판정 + 동작마다 실행 직전 재판정)은 앞선 capture 의 카메라 결과
//! ([`ProtectionContext::camera_reading`])를 다음 capture 에 넘겨 그 갈래만 건너뛸 수 있다. 약속:
//! - 다시 쓸 수 있는 것은 **판정에 성공한(`Probe::Ok`) 결과뿐**이다 — [`CameraReading`] 은 이 모듈만 만들고, 성공한
//!   결과로만 만든다. 실패·불가·미실행 결과는 넘길 길이 없으므로 다음 capture 가 새로 잰다(판정 실패 = 보호 그대로).
//! - 나이는 **그 카메라 판정을 시작한 시각**부터 잰다. 다시 쓴 결과도 원래 시각을 그대로 가지고 다니므로 재사용을
//!   거듭해도 상한([`CameraReuse::max_age`])이 늘어나지 않는다. 시각이 거꾸로 보이면(나이를 모름) 다시 쓰지 않는다.
//! - 다시 쓰는 것은 카메라 갈래뿐이다. 프로세스 트리·오디오 캡처/재생·사용자 목록·트리거는 이 capture 가 새로 읽는다.
//!   카메라를 쓰던 프로세스의 번호는 새 트리로 대상·자식·부모 관계를 다시 따지므로, 그 사이 번호가 재사용됐다면 더
//!   넓게 보호될 뿐이다.
//! - 시험용 강제 실패(`fault.fail_camera`)가 켜져 있으면 다시 쓰지 않는다(강제 실패가 이긴다 — 보호 쪽).
//! - 남는 틈: 상한 안에 **새로** 카메라만 켠 이름 모를 프로그램은 카메라 갈래로 잡히지 않는다(마이크를 함께 열면
//!   오디오 캡처 갈래가, 알려진 회의·녹화 프로그램이면 이름 갈래가 잡는다). 상한은 부르는 쪽이 정한다 — 모드 엔진은
//!   `modes::judge::CAMERA_REUSE_MAX`(3초).

use super::behavior::{BehaviorReport, Probe};
use super::tree::ProcessTree;
use super::{ProtectionContext, audio, camera, user_list};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// 판정에 성공한 카메라 결과 한 건 + 그 판정을 시작한 시각. [`ProtectionContext::camera_reading`] 으로만 얻는다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraReading {
    probe: Probe,
    started: Instant,
}

impl CameraReading {
    /// 성공한 결과로만 만든다(그 밖은 `None`).
    fn from_probe(probe: &Probe, started: Instant) -> Option<CameraReading> {
        matches!(probe, Probe::Ok(_)).then(|| CameraReading { probe: probe.clone(), started })
    }

    pub fn probe(&self) -> &Probe {
        &self.probe
    }

    /// 그 카메라 판정을 시작한 시각.
    pub fn started(&self) -> Instant {
        self.started
    }

    /// `now` 에 다시 쓸 수 있는가 — 시작 시각부터 `max_age` 이하. 시각이 거꾸로 보이면 아니다.
    pub fn usable_at(&self, now: Instant, max_age: Duration) -> bool {
        now.checked_duration_since(self.started).is_some_and(|age| age <= max_age)
    }
}

/// capture 에 넘기는 "이 카메라 결과를 다시 써도 된다" (모듈 설명).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraReuse {
    pub reading: CameraReading,
    /// 다시 쓸 수 있는 최대 나이(판정을 시작한 시각부터)
    pub max_age: Duration,
}

/// 시험 전용 강제 실패 (판정 함수가 실패하면 보호인지 반증하는 데 쓴다).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FaultInjection {
    pub fail_tree: bool,
    pub fail_audio: bool,
    pub fail_camera: bool,
    /// 오디오 판정 스레드가 시간 초과보다 오래 걸리게 한다
    pub hang_audio: bool,
}

#[derive(Clone, Debug)]
pub struct CaptureOptions {
    /// pcdeck 자신의 PID (기본: 현재 프로세스). 시험에서는 `None` 으로 끈다.
    pub self_pid: Option<u32>,
    /// 이 모드의 트리거 프로그램 이름 (F-02.2)
    pub trigger_names: Vec<String>,
    /// 설정 `protected_extra_json` 값 (없으면 `None` = 기본값 `[]`)
    pub user_list_json: Option<String>,
    /// 판정 스레드 하나의 시간 상한
    pub probe_timeout: Duration,
    /// 카메라 보고를 기다리는 시간
    pub camera_wait: Duration,
    /// 앞선 capture 의 카메라 결과를 다시 쓴다(모듈 설명 "카메라 결과 다시 쓰기"). 기본 `None` = 매번 새로 잰다.
    pub reuse_camera: Option<CameraReuse>,
    pub fault: FaultInjection,
}

impl Default for CaptureOptions {
    fn default() -> CaptureOptions {
        CaptureOptions {
            self_pid: Some(std::process::id()),
            trigger_names: Vec::new(),
            user_list_json: None,
            probe_timeout: Duration::from_secs(3),
            camera_wait: Duration::from_millis(DEFAULT_CAMERA_WAIT_MS),
            reuse_camera: None,
            fault: FaultInjection::default(),
        }
    }
}

/// 카메라 보고 대기 상한 — 첫 콜백이 오면 그 뒤 100ms 만 더 기다리고 끝나므로 보통은 이보다 훨씬 짧다
/// (이 PC 실측은 R2-T1 보고). 상한 안에 콜백이 없으면 판정 실패(보호).
pub const DEFAULT_CAMERA_WAIT_MS: u64 = 1000;

/// 한 번 모으는 데 든 시간·규모 (기록·측정용).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaptureStats {
    pub process_count: usize,
    pub unreadable_count: usize,
    pub tree_us: u64,
    pub audio_us: u64,
    pub camera_us: u64,
    pub total_us: u64,
    pub audio_endpoints: (u32, u32),
    pub audio_sessions: u32,
    pub camera_callbacks: u32,
    pub camera_reports: u32,
    pub camera_first_callback_us: Option<u64>,
    /// 카메라 갈래를 재지 않고 넘겨받은 결과를 다시 썼다([`CameraReuse`])
    pub camera_reused: bool,
}

fn micros(d: Duration) -> u64 {
    u64::try_from(d.as_micros()).unwrap_or(u64::MAX)
}

/// 전용 스레드에서 `f` 를 돌리고 `timeout` 안에 결과를 받는다.
fn run_bounded<T: Send + 'static>(name: &str, timeout: Duration, f: impl FnOnce() -> T + Send + 'static) -> Result<(T, Duration), String> {
    let (tx, rx) = mpsc::channel();
    let start = Instant::now();
    let spawned = std::thread::Builder::new().name(name.to_owned()).spawn(move || {
        let out = f();
        let _ = tx.send(out); // 받는 쪽이 이미 포기했으면 버린다
    });
    if let Err(e) = spawned {
        return Err(format!("probe thread spawn failed: {e}"));
    }
    match rx.recv_timeout(timeout) {
        Ok(v) => Ok((v, start.elapsed())),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(format!("timed out ({} ms)", timeout.as_millis())),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err("probe thread ended abnormally".into()),
    }
}

impl ProtectionContext {
    /// 지금 PC 의 판정 재료를 모은다. 실패한 부분은 보호 쪽 값으로 채운다(이 함수는 실패하지 않는다).
    pub fn capture(opts: &CaptureOptions) -> ProtectionContext {
        let total = Instant::now();
        let fault = opts.fault;

        let (audio_tx, camera_tx) = (opts.probe_timeout, opts.probe_timeout);
        let camera_wait = opts.camera_wait;
        // 두 판정을 먼저 띄우고 그동안 트리를 읽는다.
        let audio_handle = std::thread::Builder::new().name("pcdeck-protect-audio-wait".into()).spawn(move || {
            run_bounded("pcdeck-protect-audio", audio_tx, move || {
                if fault.hang_audio {
                    std::thread::sleep(audio_tx + Duration::from_secs(2));
                }
                if fault.fail_audio {
                    return None;
                }
                Some(audio::probe())
            })
        });
        // 넘겨받은 카메라 결과를 지금 다시 쓸 수 있으면 카메라 갈래는 재지 않는다(시험용 강제 실패가 켜져 있으면 다시 쓰지 않음)
        let reused = if fault.fail_camera {
            None
        } else {
            opts.reuse_camera
                .as_ref()
                .filter(|r| r.reading.usable_at(Instant::now(), r.max_age))
                .map(|r| r.reading.clone())
        };
        let camera_started = Instant::now();
        let camera_handle = match reused {
            Some(_) => None,
            None => Some(std::thread::Builder::new().name("pcdeck-protect-camera-wait".into()).spawn(move || {
                run_bounded("pcdeck-protect-camera", camera_tx + camera_wait, move || {
                    if fault.fail_camera { None } else { Some(camera::probe(camera_wait)) }
                })
            })),
        };

        let t = Instant::now();
        let tree = if fault.fail_tree { None } else { ProcessTree::capture().ok() };
        let tree_us = micros(t.elapsed());

        let mut stats = CaptureStats { tree_us, ..CaptureStats::default() };
        let mut behavior = BehaviorReport::default();

        match audio_handle.map_err(|e| e.to_string()).and_then(|h| h.join().map_err(|_| "probe thread panicked".to_owned())) {
            Ok(Ok((Some(a), took))) => {
                stats.audio_us = micros(took);
                stats.audio_endpoints = a.endpoints;
                stats.audio_sessions = a.sessions_seen;
                behavior.audio_capture = a.capture;
                behavior.audio_playback = a.playback;
            }
            Ok(Ok((None, _))) => {
                behavior.audio_capture = Probe::Failed("forced failure (test)".into());
                behavior.audio_playback = Probe::Failed("forced failure (test)".into());
            }
            Ok(Err(e)) | Err(e) => {
                behavior.audio_capture = Probe::Failed(e.clone());
                behavior.audio_playback = Probe::Failed(e);
            }
        }
        let camera_reading = match (reused, camera_handle) {
            (Some(reading), _) => {
                stats.camera_reused = true;
                behavior.camera = reading.probe.clone();
                // 원래 판정 시각을 그대로 — 재사용을 거듭해도 상한이 늘어나지 않는다
                Some(reading)
            }
            (None, handle) => {
                let joined = match handle {
                    Some(h) => h.map_err(|e| e.to_string()).and_then(|h| h.join().map_err(|_| "probe thread panicked".to_owned())),
                    None => Err("could not start the camera probe".to_owned()),
                };
                match joined {
                    Ok(Ok((Some(c), took))) => {
                        stats.camera_us = micros(took);
                        stats.camera_callbacks = c.callbacks;
                        stats.camera_reports = c.reports;
                        stats.camera_first_callback_us = c.first_callback_us;
                        behavior.camera = c.probe;
                    }
                    Ok(Ok((None, _))) => behavior.camera = Probe::Failed("forced failure (test)".into()),
                    Ok(Err(e)) | Err(e) => behavior.camera = Probe::Failed(e),
                }
                CameraReading::from_probe(&behavior.camera, camera_started)
            }
        };

        let (user_names, user_list_error) = match opts.user_list_json.as_deref() {
            None => (Vec::new(), None),
            Some(j) => match user_list::parse(j) {
                Ok(v) => (v, None),
                Err(e) => (Vec::new(), Some(e)),
            },
        };

        if let Some(t) = &tree {
            stats.process_count = t.len();
            stats.unreadable_count = t.nodes().filter(|n| n.created.is_none()).count();
        }
        stats.total_us = micros(total.elapsed());

        ProtectionContext {
            parent_of: tree.as_ref().map(ProcessTree::raw_parent_pairs).unwrap_or_default(),
            user_names,
            user_list_error,
            tree,
            behavior,
            self_pid: opts.self_pid,
            trigger_names: opts.trigger_names.clone(),
            camera_reading,
            stats,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn reading(probe: Probe, started: Instant) -> Option<CameraReading> {
        CameraReading::from_probe(&probe, started)
    }

    #[test]
    fn only_successful_camera_results_become_readings() {
        let t0 = Instant::now();
        assert!(reading(Probe::Ok(BTreeSet::from([42])), t0).is_some());
        for bad in [Probe::Failed("x".into()), Probe::Unavailable("x".into()), Probe::NotRun] {
            assert_eq!(reading(bad, t0), None, "실패·불가·미실행은 넘길 길이 없다");
        }
    }

    #[test]
    fn reading_is_usable_only_within_max_age_from_its_start() {
        let t0 = Instant::now();
        let r = reading(Probe::Ok(BTreeSet::from([42])), t0).unwrap();
        let max = Duration::from_secs(3);
        assert!(r.usable_at(t0 + Duration::from_millis(2999), max));
        assert!(r.usable_at(t0 + max, max));
        assert!(!r.usable_at(t0 + max + Duration::from_millis(1), max));
        // 시각이 거꾸로 보이면(저장 시각이 지금보다 뒤) 나이를 모르므로 다시 쓰지 않는다
        let future = reading(Probe::Ok(BTreeSet::new()), t0 + Duration::from_secs(1)).unwrap();
        assert!(!future.usable_at(t0, max));
    }

    fn opts(reuse: Option<CameraReuse>, fault: FaultInjection) -> CaptureOptions {
        CaptureOptions { self_pid: None, reuse_camera: reuse, fault, probe_timeout: Duration::from_secs(3), ..CaptureOptions::default() }
    }

    /// 다시 쓰면 카메라를 재지 않고 넘겨받은 값(원래 시각 그대로)을 쓴다. 트리는 새로 읽는다.
    #[test]
    fn capture_reuses_a_fresh_reading_and_keeps_its_original_start() {
        let t0 = Instant::now();
        let r = reading(Probe::Ok(BTreeSet::from([4_000_000_001])), t0).unwrap();
        let ctx = ProtectionContext::capture(&opts(Some(CameraReuse { reading: r.clone(), max_age: Duration::from_secs(60) }), FaultInjection::default()));
        assert!(ctx.stats.camera_reused);
        assert_eq!(ctx.behavior.camera, Probe::Ok(BTreeSet::from([4_000_000_001])));
        assert_eq!(ctx.camera_reading.as_ref().map(CameraReading::started), Some(t0), "재사용해도 시각이 늘어나지 않는다");
        assert!(ctx.tree.is_some(), "트리는 이번 capture 가 새로 읽는다");
    }

    /// 상한을 넘긴 결과·시험용 강제 실패 때는 다시 쓰지 않는다(강제 실패가 이긴다 — 보호 쪽).
    #[test]
    fn capture_does_not_reuse_an_old_reading_or_override_a_forced_failure() {
        let old = reading(Probe::Ok(BTreeSet::from([7])), Instant::now()).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let ctx = ProtectionContext::capture(&opts(
            Some(CameraReuse { reading: old.clone(), max_age: Duration::from_millis(1) }),
            FaultInjection::default(),
        ));
        assert!(!ctx.stats.camera_reused, "상한을 넘긴 결과는 다시 쓰지 않고 새로 잰다");
        assert_ne!(ctx.camera_reading.as_ref().map(CameraReading::started), Some(old.started()));
        let ctx = ProtectionContext::capture(&opts(
            Some(CameraReuse { reading: old, max_age: Duration::from_secs(60) }),
            FaultInjection { fail_camera: true, ..FaultInjection::default() },
        ));
        assert!(!ctx.stats.camera_reused && ctx.behavior.camera.is_failed(), "상한 안이어도 강제 실패가 이긴다");
        assert_eq!(ctx.camera_reading, None, "실패한 결과는 다음에 넘길 수 없다");
    }
}
