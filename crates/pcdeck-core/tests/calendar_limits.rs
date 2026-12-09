//! R7 S4 보안 검토 반영(SECURITY-REVIEW-S4 S4-01·02·03·04) — 해석기·오늘 계산의 메모리·시간 상한 고정 시험.
//! 입력은 전부 코드로 만든 합성 본문(네트워크·파일 쓰기 없음). 시간 상한은 디버그 빌드 기준의 넉넉한 값(무한·지수 시간 검출용).

use pcdeck_core::calendar::ics::{self, MAX_ITEMS, MAX_LINES_PER_EVENT, MAX_MODEL_BYTES, MAX_TOTAL_EXCLUSIONS, MAX_ZONES};
use pcdeck_core::calendar::tz::Zones;
use pcdeck_core::modes::schedule::LocalDate;
use std::time::{Duration, Instant};

fn day(y: i32, m: u8, d: u8) -> LocalDate {
    LocalDate::new(y, m, d).unwrap()
}

fn limit() -> Duration {
    Duration::from_secs(30)
}

/// S4-01 재현 모양: 1년 넘게 이어지는 매일 반복 일정 약 2,700개(본문 약 1.3 MiB) — 예전에는 오늘 계산이 겹치는 줄 약 100만 개를
/// 모은 뒤 50개로 잘랐다. 이제 들고 있는 줄은 `MAX_ITEMS + 1` 을 넘지 않는다.
#[test]
fn s4_01_long_daily_events_keep_the_collected_lines_bounded() {
    let mut s = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n");
    let filler = "가".repeat(100);
    for i in 0..2_700 {
        s.push_str(&format!(
            "BEGIN:VEVENT\r\nUID:long-{i}@example.invalid\r\nSUMMARY:긴 일정 {i:04} {filler}\r\nDTSTART:20251110T090000\r\nDTEND:20261114T090000\r\nRRULE:FREQ=DAILY\r\nEND:VEVENT\r\n"
        ));
    }
    s.push_str("END:VCALENDAR\r\n");
    assert!((1_000_000..2_000_000).contains(&s.len()), "본문 {} 바이트", s.len());
    let p = ics::parse(s.as_bytes());
    assert_eq!(p.event_count(), 2_700);
    let mut z = Zones::open("Asia/Seoul").unwrap();
    let t = Instant::now();
    let r = ics::today(&p, day(2026, 11, 19), &mut z);
    assert!(t.elapsed() < limit(), "{:?}", t.elapsed());
    assert_eq!(r.items.len(), MAX_ITEMS);
    assert!(r.peak_collected <= MAX_ITEMS + 1, "모으는 줄 수 상한: {}", r.peak_collected);
    assert!(r.more > 0);
    // 같은 일정이 겹쳐 내는 줄은 4개까지 — 앞선 50줄의 제목은 일정당 4번 이하
    let mut counts = std::collections::HashMap::new();
    for it in &r.items {
        *counts.entry(it.title.clone()).or_insert(0usize) += 1;
    }
    assert!(counts.values().all(|n| *n <= MAX_LINES_PER_EVENT), "{counts:?}");
}

#[test]
fn s4_01_one_event_overlapping_today_many_times_gives_four_lines() {
    // 매시간 대신 매일 + 열흘 길이 → 오늘과 겹치는 회차 약 10개 → 줄은 4개, 나머지는 `more`
    let src = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:o\r\nSUMMARY:겹침\r\nDTSTART:20261101T080000\r\nDURATION:P10D\r\nRRULE:FREQ=DAILY\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let p = ics::parse(src.as_bytes());
    let mut z = Zones::open("Asia/Seoul").unwrap();
    let r = ics::today(&p, day(2026, 11, 19), &mut z);
    assert_eq!(r.items.len(), MAX_LINES_PER_EVENT);
    assert!(r.more >= 6, "{}", r.more);
}

/// S4-02: 줄바꿈만 든 8 MiB 본문·잘못된 UTF-8 본문 — 흘려 읽으므로 줄 벡터를 만들지 않고, 물리 줄 상한에서 멈춘다.
#[test]
fn s4_02_line_flood_and_bad_utf8_are_streamed_and_capped() {
    let t = Instant::now();
    let newlines = vec![b'\n'; 8 * 1024 * 1024];
    let p = ics::parse(&newlines);
    assert!(p.truncated, "물리 줄 400,000 개 넘으면 일부만");
    assert_eq!(p.event_count(), 0);
    let mut bad = b"BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:b\r\nSUMMARY:".to_vec();
    bad.extend(std::iter::repeat_n(0xFFu8, 60_000));
    bad.extend_from_slice(b"\r\nDTSTART:20261119T090000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
    let p = ics::parse(&bad);
    assert_eq!(p.event_count(), 1, "잘못된 바이트는 그 줄만 대체 문자로");
    // 400,000 줄 바로 아래는 끝까지 읽는다
    let mut ok = String::from("BEGIN:VCALENDAR\r\n");
    for _ in 0..ics::MAX_PHYSICAL_LINES - 10 {
        ok.push_str("X:\r\n");
    }
    ok.push_str("BEGIN:VEVENT\r\nUID:l\r\nDTSTART:20261119T090000\r\nEND:VEVENT\r\n");
    let p = ics::parse(ok.as_bytes());
    assert!(!p.truncated && p.event_count() == 1);
    assert!(t.elapsed() < limit(), "{:?}", t.elapsed());
}

/// S4-03: 빼는 회차는 시간대 색인만 들고, 시간대 이름 표·빼는 회차 전체·모델 크기에 상한이 있다.
#[test]
fn s4_03_exclusions_share_zone_names_and_the_model_is_budgeted() {
    // 일정 4,000개 × EXDATE 20개(모두 같은 시간대) → 빼는 회차 80,000 > 50,000 → 일부만
    let mut s = String::from("BEGIN:VCALENDAR\r\n");
    for i in 0..4_000 {
        s.push_str(&format!("BEGIN:VEVENT\r\nUID:x{i}\r\nDTSTART;TZID=America/New_York:20260101T090000\r\nRRULE:FREQ=DAILY\r\nEXDATE;TZID=America/New_York:"));
        let vals: Vec<String> = (1..=20).map(|d| format!("202602{d:02}T090000")).collect();
        s.push_str(&vals.join(","));
        s.push_str("\r\nEND:VEVENT\r\n");
    }
    let p = ics::parse(s.as_bytes());
    assert!(p.truncated);
    assert!(p.event_count() * 20 <= MAX_TOTAL_EXCLUSIONS);
    assert_eq!(p.zone_count(), 1, "이름은 한 번만");
    assert!(p.model_bytes() <= MAX_MODEL_BYTES);
    assert!(!format!("{p:?}").contains("America/New_York"), "Debug 에 시간대 이름 없음");
    // 시간대 이름 표는 64개까지 — 65번째 이름을 쓴 일정은 잘못된 값으로 건너뜀
    let mut s = String::from("BEGIN:VCALENDAR\r\n");
    for i in 0..(MAX_ZONES + 3) {
        s.push_str(&format!("BEGIN:VEVENT\r\nUID:z{i}\r\nDTSTART;TZID=Zone/N{i}:20261119T090000\r\nEND:VEVENT\r\n"));
    }
    let p = ics::parse(s.as_bytes());
    assert_eq!(p.zone_count(), MAX_ZONES);
    assert_eq!(p.event_count(), MAX_ZONES);
    assert_eq!(p.skipped, 3);
    // 모양이 틀린 시간대 이름(따옴표 안 공백·역슬래시)은 받지 않는다
    let p = ics::parse(b"BEGIN:VEVENT\r\nUID:q\r\nDTSTART;TZID=\"A B\":20261119T090000\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:r\r\nDTSTART;TZID=A\\B:20261119T090000\r\nEND:VEVENT\r\n");
    assert_eq!((p.event_count(), p.zone_count(), p.skipped), (0, 0, 2));
}

#[test]
fn s4_03_model_budget_truncates_big_but_valid_files() {
    // 일정 20,000개 × 긴 제목(정규화 뒤 120자) + 빼는 회차 2개 — 모델이 예산 안에 든다(넘으면 일부만)
    let title = "긴제목".repeat(60);
    let mut s = String::from("BEGIN:VCALENDAR\r\n");
    for i in 0..20_000 {
        s.push_str(&format!("BEGIN:VEVENT\r\nUID:m{i}\r\nSUMMARY:{title}\r\nDTSTART:20261119T090000\r\nRRULE:FREQ=DAILY\r\nEXDATE:20261120T090000,20261121T090000\r\nEND:VEVENT\r\n"));
    }
    let p = ics::parse(s.as_bytes());
    assert!(p.model_bytes() <= MAX_MODEL_BYTES, "{}", p.model_bytes());
    assert!(p.event_count() > 0);
}

/// S4-04: 오늘과 무관한 일정의 빼는 회차는 정규화하지 않는다 — 시간대가 다른 EXDATE 수십만 개라도 시간이 묶인다.
#[test]
fn s4_04_exclusions_of_far_events_are_not_normalized() {
    let mut s = String::from("BEGIN:VCALENDAR\r\n");
    for i in 0..2_500 {
        // 2020 년에 끝난 반복 일정(오늘 창에 닿지 않음) + 다른 시간대 EXDATE 20개
        s.push_str(&format!("BEGIN:VEVENT\r\nUID:f{i}\r\nDTSTART;TZID=Asia/Seoul:20200101T090000\r\nRRULE:FREQ=DAILY;UNTIL=20200301T000000Z\r\nEXDATE;TZID=Europe/Paris:"));
        let vals: Vec<String> = (1..=20).map(|d| format!("202002{d:02}T020000")).collect();
        s.push_str(&vals.join(","));
        s.push_str("\r\nEND:VEVENT\r\n");
    }
    let p = ics::parse(s.as_bytes());
    let mut z = Zones::open("Asia/Seoul").unwrap();
    let t = Instant::now();
    let r = ics::today(&p, day(2026, 11, 19), &mut z);
    assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
    assert!(r.items.is_empty());
}
