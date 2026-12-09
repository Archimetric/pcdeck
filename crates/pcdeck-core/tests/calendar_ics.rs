//! R7 S4 — iCal 해석·오늘 판정(SPEC-R7 §4.7 1~4). 고정 자료는 지어낸 이름만 담은 합성 파일(`tests/fixtures/calendar/*.ics`,
//! 저장은 LF — 시험이 CRLF 로 바꿔 넣는다). "현지 시간대" 는 주입한다(`Asia/Seoul`·`America/New_York`) — 이 PC 설정과 무관.
//! 네트워크·파일 쓰기 없음.

use pcdeck_core::calendar::ics::{self, CalendarItem, NoZones, TodayResult};
use pcdeck_core::calendar::tz::Zones;
use pcdeck_core::modes::schedule::LocalDate;
use std::time::{Duration, Instant};

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/calendar/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path).unwrap()
}

fn crlf(s: &str) -> Vec<u8> {
    s.replace('\n', "\r\n").into_bytes()
}

fn day(y: i32, m: u8, d: u8) -> LocalDate {
    LocalDate::new(y, m, d).unwrap()
}

fn on(src: &str, local: &str, d: LocalDate) -> TodayResult {
    let parsed = ics::parse(&crlf(src));
    let mut z = Zones::open(local).unwrap();
    ics::today(&parsed, d, &mut z)
}

fn hm(min: u16) -> String {
    format!("{:02}:{:02}", min / 60, min % 60)
}

/// (시작, 끝, 종일, 제목)
fn rows(r: &TodayResult) -> Vec<(String, String, bool, String)> {
    r.items.iter().map(|i: &CalendarItem| (hm(i.start_local_min), hm(i.end_local_min), i.all_day, i.title.clone())).collect()
}

fn row(s: &str, e: &str, title: &str) -> (String, String, bool, String) {
    (s.to_owned(), e.to_owned(), false, title.to_owned())
}

fn all_day(title: &str) -> (String, String, bool, String) {
    ("00:00".to_owned(), "24:00".to_owned(), true, title.to_owned())
}

// ---------------- 1. 매주 반복 수업 (합격 기준) ----------------

#[test]
fn weekly_class_shows_on_mon_wed_fri_only() {
    let src = fixture("weekly_class.ics");
    let class = row("10:00", "11:15", "자료구조 수업");
    // 월·수·금(평범한 주)
    for d in [day(2026, 11, 9), day(2026, 11, 11), day(2026, 11, 13), day(2026, 9, 7), day(2026, 12, 18)] {
        assert_eq!(rows(&on(&src, "Asia/Seoul", d)), vec![class.clone()], "{d}");
    }
    // 화·목·토·일
    for d in [day(2026, 11, 10), day(2026, 11, 12), day(2026, 11, 14), day(2026, 11, 15), day(2026, 11, 19)] {
        assert!(on(&src, "Asia/Seoul", d).items.is_empty(), "{d}");
    }
    // DTSTART 앞
    assert!(on(&src, "Asia/Seoul", day(2026, 9, 4)).items.is_empty());
}

#[test]
fn weekly_class_exdate_override_and_until() {
    let src = fixture("weekly_class.ics");
    // EXDATE 로 뺀 월요일
    assert!(on(&src, "Asia/Seoul", day(2026, 11, 16)).items.is_empty());
    // RECURRENCE-ID 로 같은 날 다른 시각(제목도 바뀜)
    assert_eq!(rows(&on(&src, "Asia/Seoul", day(2026, 11, 18))), vec![row("14:00", "15:15", "자료구조 수업 (보강 시간 변경)")]);
    // RECURRENCE-ID 로 금요일 회차가 토요일로 — 금요일에서 빠지고 토요일에 들어옴(제목은 원본을 물려받음)
    assert!(on(&src, "Asia/Seoul", day(2026, 11, 20)).items.is_empty());
    assert_eq!(rows(&on(&src, "Asia/Seoul", day(2026, 11, 21))), vec![row("13:00", "14:15", "자료구조 수업")]);
    // UNTIL(2026-12-18 23:59:59 KST) 지난 뒤
    for d in [day(2026, 12, 21), day(2026, 12, 23), day(2027, 1, 4)] {
        assert!(on(&src, "Asia/Seoul", d).items.is_empty(), "{d}");
    }
    let r = on(&src, "Asia/Seoul", day(2026, 11, 9));
    assert_eq!((r.unparsed, r.more), (0, 0));
}

#[test]
fn weekly_class_seen_from_new_york_moves_to_the_previous_evening() {
    // 10:00 KST = 전날 20:00 EST — 시간대 변환이 날짜까지 옮긴다
    let src = fixture("weekly_class.ics");
    assert_eq!(rows(&on(&src, "America/New_York", day(2026, 11, 8))), vec![row("20:00", "21:15", "자료구조 수업")]);
    assert!(on(&src, "America/New_York", day(2026, 11, 9)).items.is_empty());
}

// ---------------- 2. 시간대 ----------------

#[test]
fn utc_and_new_york_events_in_seoul_across_dst_end() {
    let src = fixture("zones.ics");
    let r = on(&src, "Asia/Seoul", day(2026, 11, 19));
    assert_eq!(rows(&r), vec![row("10:30", "11:00", "UTC 회의")]);
    assert_eq!(r.unparsed, 1, "모르는 시간대 일정 1개");
    // 뉴욕 09:00 EDT(10/30) = 22:00 KST, 서머타임이 끝난 뒤 09:00 EST(11/6) = 23:00 KST
    assert_eq!(rows(&on(&src, "Asia/Seoul", day(2026, 10, 30))), vec![row("22:00", "23:00", "뉴욕 주간 회의")]);
    assert_eq!(rows(&on(&src, "Asia/Seoul", day(2026, 11, 6))), vec![row("23:00", "24:00", "뉴욕 주간 회의")]);
    // COUNT=6 → 11/27 이 마지막
    assert_eq!(rows(&on(&src, "Asia/Seoul", day(2026, 11, 27))), vec![row("23:00", "24:00", "뉴욕 주간 회의")]);
    assert!(on(&src, "Asia/Seoul", day(2026, 12, 4)).items.is_empty());
}

#[test]
fn new_york_as_local_keeps_wall_clock_across_dst() {
    let src = fixture("zones.ics");
    // 반복은 그 시간대 벽시계로 펼친다 — 서머타임 전후 모두 09:00
    assert_eq!(rows(&on(&src, "America/New_York", day(2026, 10, 30))), vec![row("09:00", "10:00", "뉴욕 주간 회의")]);
    assert_eq!(rows(&on(&src, "America/New_York", day(2026, 11, 6))), vec![row("09:00", "10:00", "뉴욕 주간 회의")]);
    // UTC 01:30 = 전날 20:30 EST
    assert_eq!(rows(&on(&src, "America/New_York", day(2026, 11, 18))), vec![row("20:30", "21:00", "UTC 회의")]);
}

// ---------------- 3. 종일·자정 넘김·DURATION·떠 있는 시각 ----------------

#[test]
fn shapes_on_one_day() {
    let src = fixture("shapes.ics");
    let r = on(&src, "Asia/Seoul", day(2026, 11, 19));
    assert_eq!(
        rows(&r),
        vec![
            all_day("기념일"),
            all_day("사흘 학회"),
            all_day("종일 일정"),
            row("00:00", "02:00", "밤샘 작업"),
            row("15:00", "16:30", "길이로 적은 일정"),
            row("18:00", "18:30", "떠 있는 시각"),
            row("19:00", "20:00", "셋째 목요일 모임"),
            row("20:00", "21:00", "접힌 줄, 쉼표; 쌍반점 그리고 \\역슬래시 그리고 아주 긴 제목이 다음 줄로 이어집니다"),
        ]
    );
    assert_eq!(r.unparsed, 0);
    // 자정 넘김: 전날에는 23:00~24:00
    let prev = on(&src, "Asia/Seoul", day(2026, 11, 18));
    assert!(rows(&prev).contains(&row("23:00", "24:00", "밤샘 작업")));
    // 떠 있는 시각은 현지 시간대가 바뀌어도 18:00
    assert!(rows(&on(&src, "America/New_York", day(2026, 11, 19))).contains(&row("18:00", "18:30", "떠 있는 시각")));
}

#[test]
fn multi_day_events_show_on_every_day_they_cover() {
    let src = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:v@example.invalid\nSUMMARY:일주일 휴가\nDTSTART;VALUE=DATE:20261110\nDTEND;VALUE=DATE:20261117\nEND:VEVENT\n\
               BEGIN:VEVENT\nUID:t@example.invalid\nSUMMARY:닷새 워크숍\nDTSTART;TZID=Asia/Seoul:20261110T090000\nDTEND;TZID=Asia/Seoul:20261115T090000\nEND:VEVENT\n\
               BEGIN:VEVENT\nUID:y@example.invalid\nSUMMARY:해마다 닷새 축제\nDTSTART;VALUE=DATE:20201110\nDTEND;VALUE=DATE:20201115\nRRULE:FREQ=YEARLY\nEND:VEVENT\n\
               BEGIN:VEVENT\nUID:w@example.invalid\nSUMMARY:매주 사흘 출장\nDTSTART;TZID=Asia/Seoul:20261102T080000\nDURATION:P2DT10H\nRRULE:FREQ=WEEKLY\nEND:VEVENT\nEND:VCALENDAR\n";
    let titles = |d: LocalDate| -> Vec<String> { on(src, "Asia/Seoul", d).items.iter().map(|i| i.title.clone()).collect() };
    // 7일 종일(DTEND 는 끝 날짜를 포함하지 않음): 11/10~16 매일, 11/17·11/9 없음
    for day_n in 10..=16 {
        assert!(titles(day(2026, 11, day_n)).contains(&"일주일 휴가".to_owned()), "11/{day_n}");
    }
    assert!(!titles(day(2026, 11, 17)).contains(&"일주일 휴가".to_owned()));
    assert!(!titles(day(2026, 11, 9)).contains(&"일주일 휴가".to_owned()));
    // 닷새 시각 일정: 나흘째는 하루 전체, 마지막 날은 09:00 까지, 그다음 날 없음
    let r14 = on(src, "Asia/Seoul", day(2026, 11, 14));
    assert!(rows(&r14).contains(&row("00:00", "24:00", "닷새 워크숍")));
    assert!(rows(&on(src, "Asia/Seoul", day(2026, 11, 15))).contains(&row("00:00", "09:00", "닷새 워크숍")));
    assert!(!titles(day(2026, 11, 16)).contains(&"닷새 워크숍".to_owned()));
    // 해마다 닷새(반복) — 2026 년의 닷새째(11/14)에도, 엿새째(11/15)는 없음
    assert!(titles(day(2026, 11, 14)).contains(&"해마다 닷새 축제".to_owned()));
    assert!(!titles(day(2026, 11, 15)).contains(&"해마다 닷새 축제".to_owned()));
    // 매주 월 08:00 + 2일 10시간 → 수 18:00 까지: 수요일 00:00~18:00, 목요일 없음
    assert!(rows(&on(src, "Asia/Seoul", day(2026, 11, 18))).contains(&row("00:00", "18:00", "매주 사흘 출장")));
    assert!(!titles(day(2026, 11, 19)).contains(&"매주 사흘 출장".to_owned()));
    // 자정 재계산 경로: 모델을 그날 기준으로 정리해도 걸친 일정은 남고, 끝난 뒤 정리하면 빠진다
    let mut p = ics::parse(&crlf(src));
    let n = p.event_count();
    let mut z = Zones::open("Asia/Seoul").unwrap();
    p.prune_before(day(2026, 11, 14));
    assert_eq!(p.event_count(), n);
    assert!(ics::today(&p, day(2026, 11, 14), &mut z).items.iter().any(|i| i.title == "일주일 휴가"));
    p.prune_before(day(2026, 11, 24));
    assert_eq!(p.event_count(), n - 2, "끝난 단발 일정 둘(휴가·워크숍)만 빠지고 반복 일정은 남음");
}

#[test]
fn unsupported_rule_shows_only_on_dtstart_and_is_counted() {
    let src = fixture("shapes.ics");
    let parsed = ics::parse(&crlf(&src));
    assert_eq!(parsed.unsupported_recurrence, 1);
    let mut z = Zones::open("Asia/Seoul").unwrap();
    let on_start = ics::today(&parsed, day(2026, 11, 2), &mut z);
    assert!(rows(&on_start).contains(&row("09:00", "09:30", "달의 마지막 평일")));
    // 11월의 마지막 평일(11/30)에도 보이지 않는다 — 틀린 날에 보이지 않게
    let last = ics::today(&parsed, day(2026, 11, 30), &mut z);
    assert!(!rows(&last).iter().any(|r| r.3 == "달의 마지막 평일"));
}

#[test]
fn rrule_parts_and_counts() {
    let base = |rule: &str, dt: &str| {
        format!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:r@example.invalid\nSUMMARY:규칙\nDTSTART;TZID=Asia/Seoul:{dt}\nDTEND;TZID=Asia/Seoul:{dt}\n{rule}\nEND:VEVENT\nEND:VCALENDAR\n"
        )
    };
    let shown = |src: &str, d: LocalDate| !on(src, "Asia/Seoul", d).items.is_empty();
    // DAILY;INTERVAL=3 from 11/1 → 11/1, 4, 7, …, 19
    let s = base("RRULE:FREQ=DAILY;INTERVAL=3", "20261101T080000");
    assert!(shown(&s, day(2026, 11, 19)) && !shown(&s, day(2026, 11, 20)));
    // WEEKLY;INTERVAL=2;BYDAY=TU,TH;WKST=SU from Tue 11/3 → 11/3, 11/5, 11/17, 11/19
    let s = base("RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,TH;WKST=SU", "20261103T080000");
    for (d, want) in [(5, true), (10, false), (12, false), (17, true), (19, true), (24, false)] {
        assert_eq!(shown(&s, day(2026, 11, d)), want, "11/{d}");
    }
    // MONTHLY;BYDAY=-1FR → 11/27, 12/25
    let s = base("RRULE:FREQ=MONTHLY;BYDAY=-1FR", "20260925T080000");
    assert!(shown(&s, day(2026, 11, 27)) && shown(&s, day(2026, 12, 25)) && !shown(&s, day(2026, 11, 20)));
    // MONTHLY;BYMONTHDAY=-1 → 말일
    let s = base("RRULE:FREQ=MONTHLY;BYMONTHDAY=-1", "20260131T080000");
    assert!(shown(&s, day(2026, 2, 28)) && shown(&s, day(2026, 11, 30)) && !shown(&s, day(2026, 11, 29)));
    // MONTHLY 31일 — 31일이 없는 달은 건너뜀(RFC: ignored)
    let s = base("RRULE:FREQ=MONTHLY", "20260131T080000");
    assert!(shown(&s, day(2026, 3, 31)) && !shown(&s, day(2026, 4, 30)) && !shown(&s, day(2026, 2, 28)));
    // COUNT=3 (DTSTART 가 첫 회차)
    let s = base("RRULE:FREQ=DAILY;COUNT=3", "20261117T080000");
    assert!(shown(&s, day(2026, 11, 19)) && !shown(&s, day(2026, 11, 20)));
    // YEARLY;BYMONTH=11;BYDAY=4TH (넷째 목요일)
    let s = base("RRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=4TH", "20251127T080000");
    assert!(shown(&s, day(2026, 11, 26)) && !shown(&s, day(2026, 11, 19)));
    // DAILY;BYDAY=MO,TU,WE,TH,FR (평일 필터)
    let s = base("RRULE:FREQ=DAILY;BYDAY=MO,TU,WE,TH,FR", "20261101T080000");
    assert!(shown(&s, day(2026, 11, 19)) && !shown(&s, day(2026, 11, 21)));
    // 지원 밖·잘못된 규칙 → DTSTART 당일에만
    for rule in [
        "RRULE:FREQ=MONTHLY;BYSETPOS=1;BYDAY=MO",
        "RRULE:FREQ=YEARLY;BYWEEKNO=20",
        "RRULE:FREQ=YEARLY;BYYEARDAY=100",
        "RRULE:FREQ=DAILY;BYHOUR=9,17",
        "RRULE:FREQ=HOURLY",
        "RRULE:FREQ=DAILY;COUNT=5;UNTIL=20261130T000000Z",
        "RRULE:FREQ=WEEKLY;BYDAY=2MO",
        "RRULE:FREQ=WEEKLY;BYMONTHDAY=3",
        "RRULE:FREQ=YEARLY;BYDAY=20MO",
        "RRULE:FREQ=DAILY;FREQ=DAILY",
        "RRULE:INTERVAL=2",
        "RRULE:FREQ=DAILY;INTERVAL=0",
        "RRULE:FREQ=DAILY;X-NAME=1",
    ] {
        let s = base(rule, "20261117T080000");
        let parsed = ics::parse(&crlf(&s));
        assert_eq!(parsed.unsupported_recurrence, 1, "{rule}");
        assert!(shown(&s, day(2026, 11, 17)), "{rule} DTSTART 당일");
        assert!(!shown(&s, day(2026, 11, 18)), "{rule} 다음 날");
    }
}

#[test]
fn utc_until_with_zoned_start_and_date_exdate() {
    let src = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:u@example.invalid\nSUMMARY:매일\nDTSTART;TZID=America/New_York:20261101T230000\nDURATION:PT30M\nRRULE:FREQ=DAILY;UNTIL=20261105T040000Z\nEXDATE;VALUE=DATE:20261103\nEND:VEVENT\nEND:VCALENDAR\n";
    let ny = |d| on(src, "America/New_York", d).items.len();
    // UNTIL 04:00Z(11/5) = 11/4 23:00 EST → 11/4 포함, 11/5 없음. 11/3 은 날짜 EXDATE 로 빠짐
    assert_eq!([ny(day(2026, 11, 1)), ny(day(2026, 11, 2)), ny(day(2026, 11, 3)), ny(day(2026, 11, 4)), ny(day(2026, 11, 5))], [1, 1, 0, 1, 0]);
}

#[test]
fn cancelled_override_removes_one_instance() {
    let src = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:c@example.invalid\nRECURRENCE-ID;TZID=Asia/Seoul:20261119T090000\nSTATUS:CANCELLED\nDTSTART;TZID=Asia/Seoul:20261119T090000\nEND:VEVENT\nBEGIN:VEVENT\nUID:c@example.invalid\nSUMMARY:아침 회의\nDTSTART;TZID=Asia/Seoul:20261116T090000\nDTEND;TZID=Asia/Seoul:20261116T093000\nRRULE:FREQ=DAILY\nEND:VEVENT\nEND:VCALENDAR\n";
    assert!(on(src, "Asia/Seoul", day(2026, 11, 19)).items.is_empty(), "취소된 회차(파일에서 원본보다 앞에 있어도)");
    assert_eq!(on(src, "Asia/Seoul", day(2026, 11, 20)).items.len(), 1);
}

#[test]
fn fifty_item_cap_and_agenda_conversion() {
    let mut s = String::from("BEGIN:VCALENDAR\n");
    for i in 0..60 {
        s.push_str(&format!(
            "BEGIN:VEVENT\nUID:m{i}@example.invalid\nSUMMARY:일정 {i:02}\nDTSTART:20261119T{:02}{:02}00\nDTEND:20261119T{:02}{:02}00\nEND:VEVENT\n",
            i / 4,
            (i % 4) * 15,
            i / 4,
            (i % 4) * 15 + 10
        ));
    }
    s.push_str("BEGIN:VEVENT\nUID:ad@example.invalid\nSUMMARY:종일\nDTSTART;VALUE=DATE:20261119\nEND:VEVENT\nEND:VCALENDAR\n");
    let r = on(&s, "Asia/Seoul", day(2026, 11, 19));
    assert_eq!((r.items.len(), r.more), (50, 11));
    assert!(r.items[0].all_day, "종일이 맨 위");
    let ag = ics::to_agenda(&r.items, day(2026, 11, 19));
    assert_eq!(ag.len(), 50);
    assert_eq!(ag[0].start.minute_of_day(), 0);
    assert_eq!(ag[0].end.unwrap().date(), day(2026, 11, 20), "종일 끝 = 다음 날 0시");
    assert_eq!(ag[1].start.minute_of_day(), 0);
    assert_eq!(ag[1].end.unwrap().minute_of_day(), 10);
    // Debug 에 제목이 없다
    assert!(!format!("{:?}", r.items[1]).contains("일정 00"));
}

// ---------------- 4. 견고성 ----------------

fn time_limit() -> Duration {
    // 디버그 빌드 기준의 넉넉한 상한(무한 루프·지수 시간 검출용)
    Duration::from_secs(20)
}

#[test]
fn hostile_inputs_never_panic_and_finish_in_time() {
    let t0 = Instant::now();
    let mut z = Zones::open("Asia/Seoul").unwrap();
    let d = day(2026, 11, 19);
    let mut cases: Vec<(&str, Vec<u8>)> = Vec::new();
    cases.push(("빈 파일", Vec::new()));
    let class = crlf(&fixture("weekly_class.ics"));
    cases.push(("잘린 파일", class[..class.len() / 2].to_vec()));
    cases.push(("이상한 인코딩", vec![0xFF, 0xFE, 0x42, 0x00, 0x45, 0x00, 0xC3, 0x28, 0x00, 0x0D, 0x0A, 0xE2, 0x82]));
    cases.push(("NUL·제어 문자", b"BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nSUMMARY:\x00\x01\x1b[31m\r\nDTSTART:20261119T090000\r\nEND:VEVENT\r\n".to_vec()));
    let mut nested = String::new();
    for i in 0..200 {
        nested.push_str(&format!("BEGIN:X{i}\r\n"));
    }
    nested.push_str("BEGIN:VEVENT\r\nDTSTART:20261119T090000\r\nEND:VEVENT\r\n");
    cases.push(("중첩 BEGIN 200", nested.into_bytes()));
    cases.push(("중첩 VEVENT", b"BEGIN:VEVENT\r\nDTSTART:20261119T090000\r\nBEGIN:VEVENT\r\nDTSTART:20261119T100000\r\nSUMMARY:x\r\nEND:VEVENT\r\nEND:VEVENT\r\n".to_vec()));
    cases.push(("짝 없는 END", b"END:VEVENT\r\nEND:VCALENDAR\r\nBEGIN:VEVENT\r\nEND:VALARM\r\n".to_vec()));
    let long_line = format!("BEGIN:VEVENT\r\nDTSTART:20261119T090000\r\nSUMMARY:{}\r\nEND:VEVENT\r\n", "가".repeat(30_000));
    cases.push(("64 KiB 넘는 줄", long_line.into_bytes()));
    cases.push(("끝없는 RRULE(1601 부터 매일)", b"BEGIN:VEVENT\r\nUID:e\r\nDTSTART:16010101T090000\r\nRRULE:FREQ=DAILY\r\nEND:VEVENT\r\n".to_vec()));
    cases.push(("만들 수 없는 날(2/30)", b"BEGIN:VEVENT\r\nUID:f\r\nDTSTART:20260101T090000\r\nRRULE:FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30\r\nEND:VEVENT\r\n".to_vec()));
    cases.push(("이상한 값들", b"BEGIN:VEVENT\r\nDTSTART;TZID=\"a:b;c\":20261119T250000\r\nDTEND:2026\r\nDURATION:P-1D\r\nRRULE:FREQ=DAILY;COUNT=99999999999999999999\r\nEXDATE:,,,\r\nEND:VEVENT\r\n".to_vec()));
    // 8 MiB 넘는 본문(받기 상한은 fetch 몫 — 해석기는 어떤 크기든 선형)
    let mut big = String::from("BEGIN:VCALENDAR\r\n");
    while big.len() < 9 * 1024 * 1024 {
        big.push_str("X-FILLER:0123456789012345678901234567890123456789012345678901234567890123456789\r\n");
    }
    big.push_str("BEGIN:VEVENT\r\nUID:last\r\nSUMMARY:끝\r\nDTSTART:20261119T090000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
    cases.push(("9 MiB 본문", big.into_bytes()));
    for (name, bytes) in &cases {
        let t = Instant::now();
        let p = ics::parse(bytes);
        let r = ics::today(&p, d, &mut z);
        let _ = ics::today(&p, d, &mut NoZones);
        assert!(r.items.len() <= ics::MAX_ITEMS, "{name}");
        assert!(t.elapsed() < time_limit(), "{name}: {:?}", t.elapsed());
    }
    // 끝없는 RRULE 은 회차 상한에 걸려 "판정하지 못함" 으로 센다
    let endless = ics::parse(b"BEGIN:VEVENT\r\nUID:e\r\nDTSTART:16010101T090000\r\nRRULE:FREQ=DAILY\r\nEND:VEVENT\r\n");
    let r = ics::today(&endless, d, &mut z);
    assert_eq!((r.items.len(), r.unparsed), (0, 1));
    // 중첩 VEVENT 의 안쪽 속성은 바깥 일정에 섞이지 않는다
    let nv = ics::parse(b"BEGIN:VEVENT\r\nDTSTART:20261119T090000\r\nBEGIN:VEVENT\r\nDTSTART:20261119T100000\r\nSUMMARY:x\r\nEND:VEVENT\r\nEND:VEVENT\r\n");
    let r = ics::today(&nv, d, &mut z);
    assert_eq!(rows(&r), vec![row("09:00", "09:00", "제목 없음")]);
    // 64 KiB 넘는 줄이 든 일정은 건너뛴다
    assert_eq!(ics::parse(&cases[7].1).skipped, 1);
    // 마지막 일정까지 읽었다(9 MiB)
    assert_eq!(ics::today(&ics::parse(&cases[11].1), d, &mut z).items.len(), 1);
    assert!(t0.elapsed() < time_limit() * 2);
}

#[test]
fn more_than_twenty_thousand_events_is_truncated() {
    let mut s = String::from("BEGIN:VCALENDAR\r\n");
    for i in 0..20_001 {
        s.push_str(&format!("BEGIN:VEVENT\r\nUID:n{i}\r\nSUMMARY:e{i}\r\nDTSTART:20261119T090000\r\nEND:VEVENT\r\n"));
    }
    s.push_str("END:VCALENDAR\r\n");
    let p = ics::parse(s.as_bytes());
    assert!(p.truncated);
    assert_eq!(p.event_count(), ics::MAX_EVENTS);
    let mut z = Zones::open("Asia/Seoul").unwrap();
    let r = ics::today(&p, day(2026, 11, 19), &mut z);
    assert_eq!((r.items.len(), r.more), (50, ics::MAX_EVENTS - 50));
}

#[test]
fn worst_case_recurrence_load_is_bounded_by_the_step_budget() {
    // 20,000 개 모두 1601 년부터 매주 반복 — 단계 예산(2,000,000)에서 멈추고 나머지는 "판정하지 못함"
    let mut s = String::from("BEGIN:VCALENDAR\r\n");
    for i in 0..20_000 {
        s.push_str(&format!("BEGIN:VEVENT\r\nUID:w{i}\r\nDTSTART:16010101T090000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR,SA,SU\r\nEND:VEVENT\r\n"));
    }
    let p = ics::parse(s.as_bytes());
    let mut z = Zones::open("Asia/Seoul").unwrap();
    let t = Instant::now();
    let r = ics::today(&p, day(2026, 11, 19), &mut z);
    assert!(t.elapsed() < time_limit(), "{:?}", t.elapsed());
    assert_eq!(r.unparsed, 20_000);
    assert!(r.items.is_empty());
}

#[test]
fn deterministic_mutation_loop_never_panics() {
    let seeds: Vec<Vec<u8>> =
        ["weekly_class.ics", "zones.ics", "shapes.ics"].iter().map(|f| crlf(&fixture(f))).collect();
    let mut z = Zones::open("Asia/Seoul").unwrap();
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let alphabet: &[u8] = b":;=,\"\\\r\n TZ0123456789-+PWDHMSRRULEFREQBYDAYVALUEDATEBEGINENDVEVENT\xFF\x00";
    let t = Instant::now();
    for i in 0..3000u64 {
        let mut b = seeds[(i % 3) as usize].clone();
        let edits = 1 + next() % 8;
        for _ in 0..edits {
            if b.is_empty() {
                break;
            }
            let pos = (next() % b.len() as u64) as usize;
            match next() % 5 {
                0 => b[pos] = alphabet[(next() % alphabet.len() as u64) as usize],
                1 => {
                    b.remove(pos);
                }
                2 => b.insert(pos, alphabet[(next() % alphabet.len() as u64) as usize]),
                3 => {
                    let len = (next() % 64) as usize;
                    let end = (pos + len).min(b.len());
                    let chunk = b[pos..end].to_vec();
                    b.splice(pos..pos, chunk);
                }
                _ => b.truncate(pos),
            }
        }
        let p = ics::parse(&b);
        let d = LocalDate::new(2026, 9 + (i % 4) as u8, 1 + (i % 28) as u8).unwrap();
        let r = ics::today(&p, d, &mut z);
        assert!(r.items.len() <= ics::MAX_ITEMS);
    }
    assert!(t.elapsed() < time_limit() * 3, "{:?}", t.elapsed());
}
