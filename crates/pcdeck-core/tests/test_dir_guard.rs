//! 시험 임시 폴더 가드(`common/test_dir.rs`, R-018) 자체의 시험 — 만든 것만 지우는지, 패닉에서도 지우는지, 남김 표시·잠긴 파일·
//! 모양이 틀린 경로에서 어떻게 구는지. 모든 폴더는 `%TEMP%\pcdeck-guard-selftest\` 아래 이 시험이 만든 것뿐이다.

#[path = "common/test_dir.rs"]
mod test_dir;

use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use test_dir::{TestDir, is_removable_shape, own, retire};

// 이 파일의 시험은 모두 `%TEMP%\pcdeck-guard-selftest\` 또는 `%TEMP%\pcdeck-guard-stale-…`(이 시험이 만든 묶음 폴더) 아래에서만 돈다.
// `own()` 은 첫 호출 때 낡은 폴더 청소(`startup_sweep`)도 돌린다 — 그 청소 자체의 시험은 아래 `stale_sweep_*`.

const GROUP: &str = "pcdeck-guard-selftest";

fn fill(dir: &Path) {
    std::fs::create_dir_all(dir.join("a").join("b")).unwrap();
    std::fs::write(dir.join("a").join("b").join("x.bin"), vec![7u8; 4096]).unwrap();
    std::fs::write(dir.join("root.txt"), b"x").unwrap();
}

#[test]
fn guard_removes_the_tree_when_dropped() {
    let g = TestDir::new(GROUP, "drop");
    let p = g.path().to_path_buf();
    fill(&p);
    assert!(p.is_dir());
    drop(g);
    assert!(!p.exists(), "가드가 버려지면 폴더(안의 파일 포함)가 사라진다");
}

#[test]
fn guard_removes_the_tree_even_when_the_test_panics() {
    let p = std::sync::Mutex::new(None);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let g = TestDir::new(GROUP, "panic");
        fill(g.path());
        *p.lock().unwrap() = Some(g.path().to_path_buf());
        panic!("시험 중 패닉(의도)");
    }));
    assert!(r.is_err());
    let path = p.lock().unwrap().clone().unwrap();
    assert!(!path.exists(), "패닉으로 풀릴 때도 지워진다");
}

#[test]
fn keep_flag_leaves_the_folder_and_a_later_normal_retire_removes_it() {
    let g = TestDir::new(GROUP, "keep");
    let p = g.path().to_path_buf();
    fill(&p);
    retire(&p, true); // PCDECK_KEEP_TEST_DIRS=1 과 같은 경로 — 등록만 풀고 지우지 않는다
    assert!(p.is_dir(), "남김 표시면 지우지 않는다");
    own(&p);
    retire(&p, false);
    assert!(!p.exists(), "다시 등록하고 보통 정리하면 지워진다(이 시험의 뒷정리)");
    drop(g); // 이미 지워짐 — 조용히 넘어간다
}

#[test]
fn a_folder_recreated_after_the_guard_is_swept_at_process_end_not_forgotten() {
    // 가드가 먼저 지운 폴더를 늦게 도는 서비스가 다시 만들어도 등록이 남아 있어 끝 청소가 치운다(storage_ipc 의 `support_home` 사례).
    let g = TestDir::new(GROUP, "recreated");
    let p = g.path().to_path_buf();
    drop(g);
    assert!(!p.exists());
    std::fs::create_dir_all(&p).unwrap();
    std::fs::write(p.join("late.db"), b"x").unwrap();
    retire(&p, false); // 끝 청소가 하는 일과 같은 호출 — 등록이 남아 있으므로 지운다
    assert!(!p.exists());
}

#[test]
fn a_path_nobody_registered_is_never_removed() {
    let g = TestDir::new(GROUP, "unowned-parent");
    let stranger = g.path().join("not-registered");
    std::fs::create_dir_all(&stranger).unwrap();
    std::fs::write(stranger.join("keep.txt"), b"x").unwrap();
    retire(&stranger, false); // 등록 안 된 경로 — 아무것도 하지 않는다
    assert!(stranger.join("keep.txt").exists());
}

#[test]
fn locked_file_makes_the_cleanup_fail_quietly_not_the_test() {
    let g = TestDir::new(GROUP, "locked");
    let p = g.path().to_path_buf();
    let f = p.join("held.bin");
    let lock = std::fs::OpenOptions::new().write(true).create(true).share_mode(0).open(&f).unwrap();
    retire(&p, false); // 잠긴 파일 때문에 실패 — 패닉하지 않고 stderr 한 줄
    assert!(p.exists(), "잠겨 있으면 남는다");
    drop(lock);
    own(&p);
    retire(&p, false);
    assert!(!p.exists(), "잠금이 풀리면 지워진다(이 시험의 뒷정리)");
}

#[test]
fn removable_shape_is_temp_only_with_a_pcdeck_first_component() {
    let temp = Path::new(r"C:\Users\u\AppData\Local\Temp");
    assert!(is_removable_shape(&temp.join("pcdeck-r3").join("t1-1"), temp));
    assert!(is_removable_shape(&temp.join("PCDECK-bin-unit-modes-1-2-3"), temp), "대소문자 무관");
    assert!(!is_removable_shape(temp, temp), "임시 폴더 자신");
    assert!(!is_removable_shape(&temp.join("other").join("pcdeck-r3"), temp), "첫 조각이 pcdeck 가 아님");
    assert!(!is_removable_shape(Path::new(r"C:\Users\u\Documents\pcdeck-r3"), temp), "임시 폴더 밖");
    assert!(!is_removable_shape(Path::new(r"C:\Users\u\AppData\Local\Temp\..\Documents"), temp), "상위 경로 조각");
    assert!(!is_removable_shape(Path::new(r"pcdeck-r3\x"), temp), "상대 경로");
    assert!(!is_removable_shape(Path::new(r"C:\Users\u\AppData\Local\Temp2\pcdeck-r3"), temp), "접두 글자만 같은 형제");
    assert!(!is_removable_shape(&temp.join("pcdeckfoo").join("x"), temp), "`pcdeck-` 가 아니라 글자만 같은 첫 조각");
    assert!(!is_removable_shape(&temp.join("pcdeck"), temp), "하이픈 없는 `pcdeck`");
}

// ---------------------------------------------------------------- 패닉 중 정리

#[test]
fn nested_guards_all_clean_up_when_a_helper_thread_panics() {
    // 시험 스레드가 패닉하면 그 스레드가 쥔 가드들이 풀리면서(위에서 아래로) 폴더가 모두 지워진다 — 가드가 패닉 중에도 도는지의 증거.
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    let r = std::thread::spawn(move || {
        let a = TestDir::new(GROUP, "panic-a");
        let b = TestDir::new(GROUP, "panic-b");
        fill(a.path());
        fill(b.path());
        seen2.lock().unwrap().extend([a.path().to_path_buf(), b.path().to_path_buf()]);
        let _unused: u32 = "x".parse().expect("시험 중 패닉(의도)");
    })
    .join();
    assert!(r.is_err(), "스레드는 패닉으로 끝난다");
    let paths = seen.lock().unwrap().clone();
    assert_eq!(paths.len(), 2);
    for p in paths {
        assert!(!p.exists(), "패닉 뒤에도 지워진다: {}", p.display());
    }
}

// ---------------------------------------------------------------- 낡은 폴더 청소(시작 때)

const HOUR_MS: u128 = 60 * 60 * 1000;

fn now_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis()
}

/// 파일이든 폴더든 마지막 수정 시각을 `ago_ms` 만큼 과거로 돌린다(폴더는 백업 의미 열기 플래그가 필요).
fn age(path: &Path, ago_ms: u128) {
    let f = std::fs::OpenOptions::new().write(true).custom_flags(0x0200_0000).open(path).unwrap();
    f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_millis(ago_ms as u64)).unwrap();
}

/// 이미 끝난 프로세스의 pid(시험이 직접 띄웠다 끝난 것).
fn dead_pid() -> u32 {
    let mut c = std::process::Command::new("cmd").args(["/C", "exit", "0"]).spawn().unwrap();
    let pid = c.id();
    c.wait().unwrap();
    pid
}

/// 묶음 폴더(`%TEMP%` 바로 아래 `pcdeck-guard-stale-…`) 하나를 가드로 만든다.
fn stale_top(tag: &str) -> TestDir {
    let top = std::env::temp_dir().join(format!("pcdeck-guard-stale-{tag}-{}-{}", std::process::id(), now_ms()));
    let g = TestDir::adopt(top.clone());
    std::fs::create_dir_all(&top).unwrap();
    g
}

/// 묶음 폴더 아래에 `<이름>-<pid>-<ms>-<n>` 폴더(파일 하나 포함)를 만들고 마지막 수정을 `ago_ms` 전으로 돌린다.
fn run_dir(top: &Path, name: &str, pid: u32, ago_ms: u128, n: u32) -> std::path::PathBuf {
    let made = now_ms() - ago_ms;
    let d = top.join(format!("{name}-{pid}-{made}-{n}"));
    std::fs::create_dir_all(&d).unwrap();
    let f = d.join("data.bin");
    std::fs::write(&f, vec![1u8; 2048]).unwrap();
    age(&f, ago_ms);
    age(&d, ago_ms);
    d
}

fn sweep(top: &Path, keep_recent: Option<usize>, alive: &dyn Fn(u32) -> bool) -> Vec<std::path::PathBuf> {
    let temp = std::env::temp_dir();
    test_dir::sweep_stale_top(top, &temp, now_ms(), test_dir::STALE_MIN_AGE, keep_recent, alive)
}

#[test]
fn run_suffix_parsing_reads_pid_and_made_time_only_from_the_tail() {
    assert_eq!(test_dir::parse_run_suffix("ac30-1268-1796008999326-0"), Some((1268, 1796008999326)));
    assert_eq!(test_dir::parse_run_suffix("a-b-c-77-1796008999326-12"), Some((77, 1796008999326)));
    assert_eq!(test_dir::parse_run_suffix("t7b-results"), None);
    assert_eq!(test_dir::parse_run_suffix("x-12-34-5"), None, "만든 시각이 10자리 미만");
    assert_eq!(test_dir::parse_run_suffix("-12-1796008999326-0"), None, "앞 이름 조각 없음");
    assert_eq!(test_dir::parse_run_suffix("x-ab-1796008999326-0"), None, "pid 가 숫자가 아님");
}

#[test]
fn pid_alive_tells_a_running_child_from_an_ended_one() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    assert!(test_dir::pid_alive(std::process::id()), "자기 자신");
    assert!(!test_dir::pid_alive(0));
    // stdin 이 닫힐 때까지 기다리는 자식 — 강제 종료 없이 우리가 stdin 을 닫아 끝낸다.
    let mut child = Command::new("findstr").arg("x").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
    let pid = child.id();
    assert!(test_dir::pid_alive(pid), "도는 자식");
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"x\n").unwrap();
    drop(stdin);
    child.wait().unwrap();
    assert!(!test_dir::pid_alive(pid), "끝난 자식");
    assert!(!test_dir::pid_alive(dead_pid()));
}

#[test]
fn stale_sweep_removes_dead_old_runs_and_keeps_live_young_foreign_and_unshaped_ones() {
    let top = stale_top("basic");
    let dead = dead_pid();
    let live = 424_242u32; // 시험이 "살아 있다" 고 답하게 하는 가짜 pid(`alive` 를 바꿔 끼움)
    let old = 2 * HOUR_MS;

    let gone = run_dir(top.path(), "dead-old", dead, old, 0);
    let live_old = run_dir(top.path(), "live-old", live, old, 1);
    let young = run_dir(top.path(), "dead-young", dead, 60_000, 2); // 1분 전 — 아직 낡지 않음
    let mine = run_dir(top.path(), "mine-old", std::process::id(), old, 3); // 이 프로세스 폴더는 오래돼도 건드리지 않음
    let unshaped = top.path().join("t7b-results");
    std::fs::create_dir_all(&unshaped).unwrap();
    std::fs::write(unshaped.join("keep.json"), b"{}").unwrap();
    age(&unshaped.join("keep.json"), old);
    age(&unshaped, old);
    let stray_file = top.path().join("loose-1-1796008999326-0");
    std::fs::write(&stray_file, b"x").unwrap();
    age(&stray_file, old);

    // 오래된 폴더지만 안에 방금 쓴 파일이 있으면(폴더 mtime 이 아니라 항목 mtime) 낡은 것이 아니다
    let busy = run_dir(top.path(), "dead-busy", dead, old, 4);
    std::fs::write(busy.join("fresh.log"), b"now").unwrap();
    age(&busy, old);

    let removed = sweep(top.path(), None, &|pid| pid == live);
    assert_eq!(removed, vec![gone.clone()], "지운 것은 죽은 pid·오래된 폴더 하나뿐");
    assert!(!gone.exists());
    for kept in [&live_old, &young, &mine, &unshaped, &stray_file, &busy] {
        assert!(kept.exists(), "건드리지 않는다: {}", kept.display());
    }
}

#[test]
fn stale_sweep_leaves_the_folder_of_a_really_running_process_alone() {
    use std::process::{Command, Stdio};
    let top = stale_top("live");
    let mut child = Command::new("findstr").arg("x").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
    let live_dir = run_dir(top.path(), "other-run", child.id(), 3 * HOUR_MS, 0);
    let dead_dir = run_dir(top.path(), "gone-run", dead_pid(), 3 * HOUR_MS, 1);
    let removed = sweep(top.path(), None, &test_dir::pid_alive); // 진짜 프로세스 조회
    drop(child.stdin.take()); // 자식이 끝나게 stdin 을 닫는다
    child.wait().unwrap();
    assert!(live_dir.exists(), "살아 있는 다른 시험 프로세스의 폴더는 오래돼도 남는다");
    assert!(!dead_dir.exists(), "죽은 프로세스의 낡은 폴더는 지워진다");
    assert_eq!(removed, vec![dead_dir]);
}

#[test]
fn stale_sweep_with_keep_flag_spares_the_newest_five_only() {
    let top = stale_top("keep");
    let dead = dead_pid();
    let dirs: Vec<_> = (0..8u32).map(|i| run_dir(top.path(), "k", dead, (2 + u128::from(i)) * HOUR_MS, i)).collect();
    // i=0 이 가장 최근(2시간 전) … i=7 이 가장 오래됨(9시간 전)
    let removed = sweep(top.path(), Some(test_dir::KEEP_RECENT), &|_| false);
    assert_eq!(removed.len(), 3);
    for d in &dirs[..5] {
        assert!(d.exists(), "최근 5개는 남는다: {}", d.display());
    }
    for d in &dirs[5..] {
        assert!(!d.exists(), "나머지는 지워진다: {}", d.display());
    }
}

// ---------------------------------------------------------------- 접두어 밖·재분석 지점

/// 정션 `link` → `target`(관리자 권한이 필요 없다). 만들지 못하면 시험을 실패시킨다.
fn junction(link: &Path, target: &Path) {
    let out = std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(link).arg(target).output().unwrap();
    assert!(out.status.success(), "정션 만들기 실패: {}", String::from_utf8_lossy(&out.stdout));
}

#[test]
fn canonical_check_rejects_a_junction_that_points_outside_the_pcdeck_temp_area() {
    let temp = std::env::temp_dir();
    let g = TestDir::new(GROUP, "canon");
    let inside = g.path().join("plain");
    std::fs::create_dir_all(&inside).unwrap();
    assert!(test_dir::is_canonically_inside_pcdeck_temp(&inside, &temp));
    assert!(!test_dir::is_canonically_inside_pcdeck_temp(&g.path().join("missing"), &temp), "없는 경로");
    assert!(!test_dir::is_canonically_inside_pcdeck_temp(&temp, &temp), "임시 폴더 자신");

    // 접두어(`pcdeck-`) 밖을 가리키는 정션: 임시 폴더 자신 · 그 부모(`…\Local`)
    let to_temp = g.path().join("to-temp");
    junction(&to_temp, &temp);
    assert!(!test_dir::is_canonically_inside_pcdeck_temp(&to_temp, &temp), "정션 → 임시 폴더");
    if let Some(parent) = temp.parent() {
        let to_parent = g.path().join("to-parent");
        junction(&to_parent, parent);
        assert!(!test_dir::is_canonically_inside_pcdeck_temp(&to_parent, &temp), "정션 → 임시 폴더의 부모");
        assert!(!test_dir::is_canonically_inside_pcdeck_temp(&to_parent.join("Temp"), &temp), "정션을 거쳐 임시 폴더 자신");
    }
}

#[test]
fn a_junction_is_never_followed_by_the_guard_or_the_stale_sweep() {
    let g = TestDir::new(GROUP, "junction");
    // 바깥(접두어는 맞지만 이 시험이 따로 보관하는) 표적 — 정션을 따라가 지우면 여기 파일이 사라진다
    let decoy = g.path().join("decoy");
    std::fs::create_dir_all(&decoy).unwrap();
    std::fs::write(decoy.join("precious.txt"), b"keep me").unwrap();

    // ① 등록한 경로 자체가 정션이면 거부 — 정션도 표적도 그대로
    let link = g.path().join("link");
    junction(&link, &decoy);
    own(&link);
    retire(&link, false);
    assert!(link.exists() && decoy.join("precious.txt").exists(), "정션 자체를 지우라는 요청은 거부된다");

    // ② 등록한 폴더 안에 정션이 있으면 정션만 사라지고 표적은 그대로(따라가지 않음)
    let victim = g.path().join("victim");
    std::fs::create_dir_all(&victim).unwrap();
    junction(&victim.join("inner-link"), &decoy);
    own(&victim);
    retire(&victim, false);
    assert!(!victim.exists(), "폴더는 지워지고");
    assert_eq!(std::fs::read(decoy.join("precious.txt")).unwrap(), b"keep me", "정션 표적의 파일은 그대로");

    // ③ 시작 청소: 묶음 폴더가 정션이면 아무것도 안 하고, 묶음 아래 정션 항목은 건드리지 않는다
    let temp = std::env::temp_dir();
    let dead = dead_pid();
    let stale_in_decoy = run_dir(&decoy, "d", dead, 3 * HOUR_MS, 0);
    // 이 시험이 예전에 실패하며 남긴 정션(`pcdeck-guard-stale-link-…`)이 있으면 먼저 걷는다(정션 자체만)
    if let Ok(rd) = std::fs::read_dir(&temp) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with("pcdeck-guard-stale-link-") {
                let _ = test_dir::remove_link(&e.path());
            }
        }
    }
    let top_link = temp.join(format!("pcdeck-guard-stale-link-{}-{}", std::process::id(), now_ms()));
    junction(&top_link, &decoy);
    let _link_cleanup = LinkCleanup(top_link.clone()); // 가드는 정션 자체를 지우지 않으므로(거부) 정션만 따로 걷는다
    assert!(sweep(&top_link, None, &|_| false).is_empty(), "정션인 묶음 폴더는 따라가지 않는다");
    assert!(stale_in_decoy.exists());

    // 묶음 폴더 아래 항목이 정션이면 지우지 않는다(이름이 낡은 실행 모양이어도)
    let top = stale_top("junction-child");
    let inner = top.path().join(format!("j-{dead}-{}-0", now_ms() - 3 * HOUR_MS));
    junction(&inner, &decoy);
    assert!(sweep(top.path(), None, &|_| false).is_empty());
    assert!(inner.exists() && stale_in_decoy.exists());
}

/// 시험이 만든 정션(`%TEMP%` 바로 아래)을 정션 자체만 걷는다.
struct LinkCleanup(std::path::PathBuf);

impl Drop for LinkCleanup {
    fn drop(&mut self) {
        let _ = test_dir::remove_link(&self.0);
    }
}

#[test]
fn remove_link_only_touches_a_junction_itself() {
    let g = TestDir::new(GROUP, "remove-link");
    let decoy = g.path().join("decoy");
    std::fs::create_dir_all(&decoy).unwrap();
    std::fs::write(decoy.join("x.txt"), b"x").unwrap();
    assert!(!test_dir::remove_link(&decoy), "보통 폴더는 안 지운다");
    let link = g.path().join("l");
    junction(&link, &decoy);
    assert!(test_dir::remove_link(&link));
    assert!(!link.exists() && decoy.join("x.txt").exists(), "정션만 사라지고 표적은 그대로");
    assert!(!test_dir::remove_link(Path::new(r"C:\Windows")), "임시 폴더 밖은 거부");
}
