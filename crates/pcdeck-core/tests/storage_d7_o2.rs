//! R3-D7 O-2 원인 측정(관측 전용 — 판정 없음, `#[ignore]` + `PCDECK_O2=1`). "재시작 복구·점검의 해시가 실행 중보다 약 10배 느림"
//! 의 후보를 같은 프로세스·같은 폴더에서 하나씩 바꿔 잰다:
//!   ① 보통 스레드 ② `THREAD_MODE_BACKGROUND_BEGIN` 스레드(I/O·메모리 우선순위 매우 낮음) ③ EcoQoS 스레드
//!   (`ThreadPowerThrottling` 실행 속도 조절 켬 — 창이 앞에 없는 프로세스에 Windows 가 거는 것과 같은 꼴) ④ 디스크 경쟁(다른
//!   스레드가 큰 파일을 계속 쓰는 동안 — 다른 작업자의 빌드 대역) 아래 ①·② ⑤ 파일마다 드는 고정 비용(CNG 공급자 열기·
//!   메타데이터 열기)만 따로.
//!
//!   PCDECK_O2=1 cargo test --release -p pcdeck-core --test storage_d7_o2 -j 2 -- --ignored --nocapture
//!
//! 시험 트리 `%TEMP%\pcdeck-r3\<실행ID>\` 안에 파일 N개(기본 12,000 × 32 KiB = 375 MiB, `PCDECK_O2_FILES`·`PCDECK_O2_KIB`)를
//! 만든다 — 시험이 끝나면 `Env` 가드가 그 트리를 정리한다(R-018). 경쟁 쓰기 파일도 트리 안(같은 파일을 덮어씀, 최대 1 GiB).
//! 시작 전 C: 여유가 20 GiB + 예상 크기 미만이면 거부한다. 출력은 숫자만(경로 없음).

#[path = "storage_scan_support.rs"]
mod support;

use pcdeck_core::storage::fsops::hash::{Sha256, dir_manifest};
use pcdeck_core::storage::fsops::read;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadInformation, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN, THREAD_MODE_BACKGROUND_END,
    THREAD_POWER_THROTTLING_CURRENT_VERSION, THREAD_POWER_THROTTLING_EXECUTION_SPEED, THREAD_POWER_THROTTLING_STATE,
    ThreadPowerThrottling,
};

#[derive(Clone, Copy, Debug)]
enum Mode {
    Normal,
    Background,
    EcoQos,
}

fn in_mode<T: Send + 'static>(mode: Mode, f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(move || {
        match mode {
            Mode::Normal => {}
            // SAFETY: 이 스레드 자신의 의사 핸들, 문서상 이 스레드에만 영향.
            Mode::Background => unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) }.expect("background begin"),
            Mode::EcoQos => {
                let st = THREAD_POWER_THROTTLING_STATE {
                    Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
                    ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
                    StateMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
                };
                // SAFETY: 이 스레드의 의사 핸들, 구조체 크기를 정확히 넘긴다(learn.microsoft.com SetThreadInformation).
                unsafe {
                    SetThreadInformation(
                        GetCurrentThread(),
                        ThreadPowerThrottling,
                        (&st as *const THREAD_POWER_THROTTLING_STATE).cast(),
                        std::mem::size_of::<THREAD_POWER_THROTTLING_STATE>() as u32,
                    )
                }
                .expect("ecoqos");
            }
        }
        let r = f();
        if let Mode::Background = mode {
            // SAFETY: 위에서 켠 배경 모드를 같은 스레드에서 끈다.
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END) };
        }
        r
    })
    .join()
    .unwrap()
}

fn hash_secs(dir: &Path, mode: Mode) -> (f64, u64) {
    let d = dir.to_path_buf();
    in_mode(mode, move || {
        let t = Instant::now();
        let m = dir_manifest(&d, &mut |_| true).expect("manifest");
        (t.elapsed().as_secs_f64(), m.files)
    })
}

fn per_file_fixed(dir: &Path, mode: Mode, n: usize) -> (f64, f64) {
    let d = dir.to_path_buf();
    in_mode(mode, move || {
        let t = Instant::now();
        for _ in 0..n {
            let h = Sha256::new().unwrap();
            let _ = h.finish().unwrap();
        }
        let cng = t.elapsed().as_secs_f64() * 1e3 / n as f64;
        let mut files: Vec<PathBuf> = Vec::new();
        read::walk(&d, &mut |ev| {
            if let read::WalkEvent::Entry { path, entry, .. } = ev
                && !entry.is_dir()
                && files.len() < n
            {
                files.push(path.to_path_buf());
            }
            read::Visit::Descend
        })
        .unwrap();
        let t = Instant::now();
        for f in &files {
            let _ = read::stat_no_follow(f).unwrap();
        }
        let stat = t.elapsed().as_secs_f64() * 1e3 / files.len().max(1) as f64;
        (cng, stat)
    })
}

/// 다른 스레드가 큰 파일을 계속 쓴다(경쟁 대역). 반환 = 멈춤 신호·쓴 바이트.
fn contention(path: PathBuf) -> (Arc<AtomicBool>, Arc<AtomicU64>, std::thread::JoinHandle<()>) {
    let stop = Arc::new(AtomicBool::new(false));
    let written = Arc::new(AtomicU64::new(0));
    let (s2, w2) = (stop.clone(), written.clone());
    let h = std::thread::spawn(move || {
        let buf = vec![0x5au8; 4 << 20];
        while !s2.load(Ordering::SeqCst) {
            let mut f = std::fs::File::create(&path).unwrap();
            for _ in 0..256 {
                if s2.load(Ordering::SeqCst) {
                    break;
                }
                f.write_all(&buf).unwrap();
                f.sync_data().unwrap();
                w2.fetch_add(buf.len() as u64, Ordering::SeqCst);
            }
        }
    });
    (stop, written, h)
}

#[test]
#[ignore = "O-2 측정 — PCDECK_O2=1 일 때만"]
fn o2_hash_speed_by_thread_mode() {
    if std::env::var("PCDECK_O2").ok().as_deref() != Some("1") {
        eprintln!("PCDECK_O2=1 이 아니라 건너뜀");
        return;
    }
    // 이미 있는 폴더(앱 시험이 격리한 격리본 — 시험 트리 안)만 해시해 "앱 프로세스냐 파일이냐" 를 가른다
    if let Ok(existing) = std::env::var("PCDECK_O2_DIR") {
        let dir = PathBuf::from(existing);
        assert!(dir.to_string_lossy().to_lowercase().contains("pcdeck-r3"), "시험 트리 안 폴더만");
        for (label, mode) in [("existing normal#1", Mode::Normal), ("existing normal#2", Mode::Normal), ("existing background", Mode::Background)] {
            let (s, n) = hash_secs(&dir, mode);
            println!("O2 hash mode={label} files={n} secs={s:.2} ms_per_file={:.3}", s * 1e3 / n.max(1) as f64);
        }
        return;
    }
    let files: usize = std::env::var("PCDECK_O2_FILES").ok().and_then(|v| v.parse().ok()).unwrap_or(12_000);
    let kib: usize = std::env::var("PCDECK_O2_KIB").ok().and_then(|v| v.parse().ok()).unwrap_or(32);
    // R-018 ④: 합성 파일(files × kib) + 경쟁 쓰기 파일(최대 1 GiB) 만큼 + 하한 20 GiB 여유가 없으면 거부
    support::require_free_disk((files as u64) * (kib as u64) * 1024 + (1 << 30), "O-2 합성 파일 + 경쟁 쓰기");
    let env = support::Env::new("o2");
    let dir = env.tree.join("payload");
    let t = Instant::now();
    let body: Vec<u8> = (0..kib * 1024).map(|i| (i % 251) as u8).collect();
    for i in 0..files {
        let p = dir.join(format!("d{:03}", i / 100)).join(format!("파일{i:05}.bin"));
        if i % 100 == 0 {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        }
        let mut b = body.clone();
        b[0] = (i % 256) as u8;
        std::fs::write(&p, &b).unwrap();
    }
    println!("O2 write files={files} kib={kib} secs={:.1}", t.elapsed().as_secs_f64());
    let ms_per = |s: f64, n: u64| s * 1e3 / n.max(1) as f64;
    for (label, mode) in [("normal#1", Mode::Normal), ("normal#2", Mode::Normal), ("background", Mode::Background), ("ecoqos", Mode::EcoQos), ("normal#3", Mode::Normal)] {
        let (s, n) = hash_secs(&dir, mode);
        println!("O2 hash mode={label} files={n} secs={s:.2} ms_per_file={:.3}", ms_per(s, n));
    }
    for (label, mode) in [("normal", Mode::Normal), ("background", Mode::Background), ("ecoqos", Mode::EcoQos)] {
        let (cng, stat) = per_file_fixed(&dir, mode, files.min(4000));
        println!("O2 fixed mode={label} cng_open_ms={cng:.4} stat_ms={stat:.4}");
    }
    for (label, mode) in [("normal", Mode::Normal), ("background", Mode::Background)] {
        let (stop, written, h) = contention(env.tree.join("contention.bin"));
        std::thread::sleep(std::time::Duration::from_secs(2));
        let (s, n) = hash_secs(&dir, mode);
        stop.store(true, Ordering::SeqCst);
        h.join().unwrap();
        println!(
            "O2 hash+contention mode={label} files={n} secs={s:.2} ms_per_file={:.3} contention_mib={}",
            ms_per(s, n),
            written.load(Ordering::SeqCst) >> 20
        );
    }
}
