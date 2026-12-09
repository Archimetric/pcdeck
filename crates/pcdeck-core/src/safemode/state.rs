//! 안전 모드 판정 — **순수** (파일·시계 없음). 형식·전이는 [`super`] 머리말.

/// 이 시간 안에 비정상 종료가 [`CRASH_THRESHOLD`] 번이면 안전 모드 (F-01.10 "3분 안에 3번").
pub const CRASH_WINDOW_MS: i64 = 3 * 60_000;
pub const CRASH_THRESHOLD: usize = 3;
/// 시간 만료 (F-00.10): 들어간 지 24시간이 지난 뒤의 시작은 보통 시작이다.
pub const SAFE_MODE_EXPIRY_MS: i64 = 24 * 3_600_000;
/// 들어간 시각이 지금보다 이만큼 넘게 미래면 시계가 크게 되돌아간 것 — 만료로 본다(영원히 안 풀리는 일 방지).
pub const FUTURE_TOLERANCE_MS: i64 = 5 * 60_000;
/// 기록해 두는 비정상 종료 시각 상한 (파일이 끝없이 커지지 않게).
const MAX_CRASHES_KEPT: usize = 16;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunState {
    /// 실행 중 표식 (pid, 시작 시각). 시작할 때 쓰고 정상 종료가 지운다.
    pub running: Option<(u32, i64)>,
    /// 비정상 종료를 **발견한 시각**들 (다음 시작 시각 — 실제 종료 시각은 알 수 없다, 머리말).
    pub crashes: Vec<i64>,
    /// 안전 모드에 들어간 시각. `Some` = 안전 모드.
    pub safe_since: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitReason {
    /// 들어간 지 24시간이 지남
    Expired,
    /// 시계가 크게 되돌아감
    ClockSkew,
}

/// 시작 판정 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartOutcome {
    /// 이번 실행을 안전 모드로 (막대 없음)
    pub safe_mode: bool,
    /// 이번 시작에서 새로 들어감 (`safe_mode_entered` 이벤트를 1회 쓴다)
    pub entered_now: bool,
    /// 이번 시작에서 시간 만료로 나옴
    pub left_now: Option<ExitReason>,
    /// 지난 실행이 정상 종료 표식 없이 끝났다
    pub previous_crashed: bool,
    /// 판정 창 안의 비정상 종료 수 (들어갈 때의 값)
    pub crashes_in_window: usize,
    pub safe_since: Option<i64>,
}

/// 시작 판정. 반환 = (새 상태 — 실행 중 표식 포함, 결과).
pub fn on_start(prev: &RunState, now: i64, pid: u32) -> (RunState, StartOutcome) {
    let mut next = prev.clone();
    let previous_crashed = prev.running.is_some();
    if previous_crashed {
        next.crashes.push(now);
    }
    // 창 밖(그리고 미래로 튄) 기록은 버린다
    next.crashes.retain(|&t| t <= now && now - t <= CRASH_WINDOW_MS);
    if next.crashes.len() > MAX_CRASHES_KEPT {
        let cut = next.crashes.len() - MAX_CRASHES_KEPT;
        next.crashes.drain(..cut);
    }
    let crashes_in_window = next.crashes.len();

    let mut left_now = None;
    if let Some(since) = next.safe_since {
        if since > now.saturating_add(FUTURE_TOLERANCE_MS) {
            left_now = Some(ExitReason::ClockSkew);
        } else if now.saturating_sub(since) >= SAFE_MODE_EXPIRY_MS {
            left_now = Some(ExitReason::Expired);
        }
        if left_now.is_some() {
            next.safe_since = None;
        }
    }
    let mut entered_now = false;
    if next.safe_since.is_none() && crashes_in_window >= CRASH_THRESHOLD {
        next.safe_since = Some(now);
        next.crashes.clear(); // 카운터 초기화 — 안전 모드를 풀고 다시 3번이어야 다시 들어간다
        entered_now = true;
        left_now = None;
    }
    next.running = Some((pid, now));
    let outcome = StartOutcome {
        safe_mode: next.safe_since.is_some(),
        entered_now,
        left_now,
        previous_crashed,
        crashes_in_window,
        safe_since: next.safe_since,
    };
    (next, outcome)
}

/// 정상 종료: 실행 중 표식을 지우고 비정상 종료 기록도 비운다(깨끗한 실행 1회 = 카운터 초기화).
/// 다른 pid 의 표식이면 건드리지 않는다.
pub fn on_clean_exit(prev: &RunState, pid: u32) -> RunState {
    let mut next = prev.clone();
    if next.running.is_some_and(|(p, _)| p == pid) {
        next.running = None;
        next.crashes.clear();
    }
    next
}

/// 사용자 해제. 반환 = (새 상태, 해제 전 안전 모드였나). 비정상 종료 기록도 비운다.
pub fn clear(prev: &RunState) -> (RunState, bool) {
    let mut next = prev.clone();
    let was = next.safe_since.take().is_some();
    next.crashes.clear();
    (next, was)
}

/// 파일 내용 → 상태. 모르는 줄은 무시하고, 값이 깨진 줄은 그 칸만 비운다(실패 시 보통 시작 쪽 — 머리말).
pub fn parse(text: &str) -> RunState {
    let mut s = RunState::default();
    for line in text.lines() {
        let Some((k, v)) = line.trim().split_once('=') else { continue };
        let v = v.trim();
        match k.trim() {
            "running" => {
                s.running = v.split_once(':').and_then(|(p, t)| Some((p.parse().ok()?, t.parse().ok()?)));
            }
            "crashes" => {
                s.crashes = v.split(',').filter_map(|x| x.trim().parse().ok()).take(MAX_CRASHES_KEPT).collect();
            }
            "safe_mode_since" => s.safe_since = v.parse().ok(),
            _ => {}
        }
    }
    s
}

pub fn serialize(s: &RunState) -> String {
    let mut out = String::from("version=1\n");
    if let Some((pid, t)) = s.running {
        out.push_str(&format!("running={pid}:{t}\n"));
    }
    if !s.crashes.is_empty() {
        let list: Vec<String> = s.crashes.iter().map(i64::to_string).collect();
        out.push_str(&format!("crashes={}\n", list.join(",")));
    }
    if let Some(t) = s.safe_since {
        out.push_str(&format!("safe_mode_since={t}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AC-04 의 판정 쪽: 시작·비정상 종료 3번(3분 안) -> 4번째 시작이 안전 모드.
    #[test]
    fn three_crashes_in_three_minutes_enter_safe_mode() {
        let mut s = RunState::default();
        let mut t = 1_000_000;
        let (n, o) = on_start(&s, t, 10);
        assert!(!o.safe_mode && !o.previous_crashed);
        s = n; // 1번째 실행 -> 비정상 종료(표식 남음)
        for (i, pid) in [11u32, 12].into_iter().enumerate() {
            t += 30_000;
            let (n, o) = on_start(&s, t, pid);
            assert!(o.previous_crashed && !o.safe_mode, "{i}");
            assert_eq!(o.crashes_in_window, i + 1);
            s = n;
        }
        t += 30_000;
        let (n, o) = on_start(&s, t, 13);
        assert!(o.safe_mode && o.entered_now && o.previous_crashed);
        assert_eq!(o.crashes_in_window, 3);
        assert_eq!(n.safe_since, Some(t));
        assert!(n.crashes.is_empty(), "들어가면 카운터 초기화");
        // 안전 모드 실행을 정상 종료해도 안전 모드는 남는다(사용자가 풀거나 시간 만료)
        let s2 = on_clean_exit(&n, 13);
        let (_, o) = on_start(&s2, t + 10_000, 14);
        assert!(o.safe_mode && !o.entered_now);
    }

    #[test]
    fn crashes_spread_beyond_window_do_not_count() {
        let mut s = RunState::default();
        let mut t = 0;
        for pid in 1..=6u32 {
            let (n, o) = on_start(&s, t, pid);
            assert!(!o.safe_mode, "pid {pid}");
            s = n;
            t += 100_000; // 100초 간격 -> 3분 창에 많아야 2개
        }
    }

    #[test]
    fn clean_exit_resets_counter() {
        let (s, _) = on_start(&RunState::default(), 0, 1);
        let (s, _) = on_start(&s, 10_000, 2); // 1 crash
        let (s, _) = on_start(&s, 20_000, 3); // 2 crashes
        let s = on_clean_exit(&s, 3);
        assert!(s.running.is_none() && s.crashes.is_empty());
        let (s, o) = on_start(&s, 30_000, 4);
        assert!(!o.previous_crashed && !o.safe_mode);
        let (_, o) = on_start(&s, 40_000, 5);
        assert!(!o.safe_mode && o.crashes_in_window == 1);
        // 다른 pid 의 표식은 지우지 않는다
        let (s, _) = on_start(&RunState::default(), 0, 7);
        assert_eq!(on_clean_exit(&s, 8).running, Some((7, 0)));
    }

    /// 탈출구: ①②사용자 해제(clear) ③시간 만료 ④시계 되돌림.
    #[test]
    fn every_exit_from_safe_mode() {
        let on = RunState { running: None, crashes: vec![], safe_since: Some(1_000_000) };
        let (cleared, was) = clear(&on);
        assert!(was && cleared.safe_since.is_none());
        let (_, o) = on_start(&cleared, 1_000_100, 1);
        assert!(!o.safe_mode);
        assert!(!clear(&RunState::default()).1, "안전 모드가 아니면 was=false");

        let (_, o) = on_start(&on, 1_000_000 + SAFE_MODE_EXPIRY_MS - 1, 1);
        assert!(o.safe_mode && o.left_now.is_none(), "만료 직전");
        let (n, o) = on_start(&on, 1_000_000 + SAFE_MODE_EXPIRY_MS, 1);
        assert!(!o.safe_mode && o.left_now == Some(ExitReason::Expired) && n.safe_since.is_none());

        let (_, o) = on_start(&on, 1_000_000 - FUTURE_TOLERANCE_MS - 1, 1);
        assert_eq!((o.safe_mode, o.left_now), (false, Some(ExitReason::ClockSkew)));
        let (_, o) = on_start(&on, 1_000_000 - 1_000, 1);
        assert!(o.safe_mode, "작은 되돌림은 그대로");
    }

    #[test]
    fn file_format_roundtrip_and_corruption_is_fail_open() {
        let s = RunState { running: Some((42, 1_700)), crashes: vec![1, 2, 3], safe_since: Some(9) };
        assert_eq!(parse(&serialize(&s)), s);
        assert_eq!(parse(&serialize(&RunState::default())), RunState::default());
        let junk = parse("garbage\nrunning=abc\ncrashes=x,5,\nsafe_mode_since=??\n\u{feff}zz=1");
        assert_eq!(junk, RunState { running: None, crashes: vec![5], safe_since: None });
        assert_eq!(parse("crashes=".to_owned().as_str()).crashes, Vec::<i64>::new());
        let many: Vec<String> = (0..100).map(|i| i.to_string()).collect();
        assert_eq!(parse(&format!("crashes={}", many.join(","))).crashes.len(), MAX_CRASHES_KEPT);
    }
}
