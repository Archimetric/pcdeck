//! R7 S2 실측(SPEC-R7 §2.1·§2.4) — **실제 Windows 미디어 세션**을 만지므로 둘 다 `#[ignore]` 다. 그냥 `cargo test` 로는 돌지 않는다
//! (누구의 재생도 건드리지 않게). 수동 실행:
//!
//! ```text
//! cargo test -j 2 -p pcdeck-core --test media_r7_probe -- --ignored --nocapture --test-threads 1
//! ```
//!
//! - [`probe_real_session`]: (a) 패키지 아닌 이 프로세스에서 `RequestAsync` 가 되는가 · 세션 수 · 세션이 있으면 **식별되지 않는
//!   사실만**(상태, 제목이 비었는지, 출처 이름, 조작 가능 여부) 출력한다 — **곡 제목·아티스트는 출력·저장하지 않는다**.
//!   (b) 조작은 세션이 있고 **재생 중일 때만** 토글 → 1초 안에 토글로 되돌린다(되돌리기는 drop 가드 — 단언 실패·패닉에도 실행).
//!   일시정지 상태면 토글이 소리를 내므로 건너뛰고 "미실행" 으로 적는다. 음악을 새로 틀거나 브라우저를 열지 않는다.
//! - [`idle_cpu_30s`]: 실제 공급자로 작업 스레드를 띄우고 30초 동안 이 시험 프로세스의 CPU 시간을 잰다(`GetProcessTimes`).

use pcdeck_core::media::gsmtc::GsmtcProvider;
use pcdeck_core::media::{ControlResult, MediaAction, MediaHandle, MediaProvider, PlaybackStatus};
use std::time::{Duration, Instant};

/// 토글이 됐으면 버릴 때 한 번 더 토글해 되돌린다.
struct Restore<'a> {
    p: &'a mut GsmtcProvider,
    armed: bool,
}

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        if self.armed {
            let r = self.p.control(MediaAction::Toggle);
            println!("restore_toggle_on_drop={}", r.as_str());
        }
    }
}

#[test]
#[ignore = "실제 Windows 미디어 세션 실측 — 수동 실행(모듈 머리)"]
fn probe_real_session() {
    let lines = std::thread::spawn(|| {
        let mut out = Vec::new();
        let mut p = GsmtcProvider::new();
        out.push(format!("com_init_hresult=0x{:08X} (0=S_OK, 1=S_FALSE)", p.com_hresult() as u32));
        let t0 = Instant::now();
        let s = p.read();
        out.push(format!(
            "(a) request_async_ok={} last_error=0x{:08X} first_read_ms={}",
            s.available,
            p.last_error() as u32,
            t0.elapsed().as_millis()
        ));
        out.push(format!("session_count={} current_present={}", s.session_count, s.present));
        if !s.present {
            out.push("(b) control=미실행 — 세션 없음".to_owned());
            return out;
        }
        out.push(format!(
            "status={} title_nonempty={} artist_nonempty={} source_label={} can(prev,toggle,next)=({},{},{}) has_timeline={}",
            s.status.as_str(),
            !s.title.is_empty(),
            !s.artist.is_empty(),
            s.source_label,
            s.can_prev,
            s.can_toggle,
            s.can_next,
            s.duration_ms.is_some()
        ));
        if s.status != PlaybackStatus::Playing || !s.can_toggle {
            out.push(format!("(b) control=미실행 — 재생 중이 아님(status={}) 또는 토글 불가 — 소리를 내지 않으려고 건너뜀", s.status.as_str()));
            return out;
        }
        let mut g = Restore { p: &mut p, armed: false };
        let t1 = Instant::now();
        let r1 = g.p.control(MediaAction::Toggle);
        g.armed = r1 == ControlResult::Done;
        std::thread::sleep(Duration::from_millis(300));
        let mid = g.p.read().status;
        let r2 = if g.armed { g.p.control(MediaAction::Toggle) } else { ControlResult::Cancelled };
        if r2 == ControlResult::Done {
            g.armed = false;
        }
        let after = g.p.read().status;
        out.push(format!(
            "(b) toggle1={} status_after_toggle1={} toggle2={} status_after_toggle2={} elapsed_ms={}",
            r1.as_str(),
            mid.as_str(),
            r2.as_str(),
            after.as_str(),
            t1.elapsed().as_millis()
        ));
        drop(g);
        out
    })
    .join()
    .unwrap();
    for l in lines {
        println!("{l}");
    }
}

fn process_cpu_100ns() -> u64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: 현재 프로세스 의사 핸들과 유효한 출력 변수 넷.
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) }.unwrap();
    let f = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    f(k) + f(u)
}

#[test]
#[ignore = "30초 유휴 CPU 실측 — 수동 실행(모듈 머리)"]
fn idle_cpu_30s() {
    let h = MediaHandle::start_system(|| {}).unwrap();
    std::thread::sleep(Duration::from_secs(2)); // 첫 읽기(세션 관리자 얻기)가 끝나게
    let (c0, r0, t0) = (process_cpu_100ns(), h.reads(), Instant::now());
    std::thread::sleep(Duration::from_secs(30));
    let (c1, r1, el) = (process_cpu_100ns(), h.reads(), t0.elapsed());
    let s = h.snapshot();
    let t_sd = Instant::now();
    h.shutdown();
    let cpu_ms = (c1 - c0) as f64 / 10_000.0;
    let pct = cpu_ms / el.as_millis() as f64 * 100.0;
    println!(
        "idle_cpu_ms={cpu_ms:.1} over_ms={} pct_of_one_core={pct:.4} reads_in_window={} available={} present={} shutdown_ms={}",
        el.as_millis(),
        r1 - r0,
        s.available,
        s.present,
        t_sd.elapsed().as_millis()
    );
    assert!(pct < 0.5, "유휴 CPU {pct:.3}% — 바쁜 대기 의심");
}
