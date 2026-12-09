//! R7 S3 — 오늘 일정(SPEC-R7 §3.4) 코어 시험: 오늘 요일의 예약 모으기·시각 순, 캘린더 일정과 같은 분 합치기, 타일 줄(최대 4줄 +
//! "외 N개", 지난 일정 "끝", 다음 일정 하나만 "N분 뒤"/"지금"), 빈 타일 문구, 발표 모드 가림(캘린더 제목만), 막대 칩(60분 안),
//! 다시 그릴 시각(분 경계·자정). 캘린더 제목은 합성 값만 쓴다.

use pcdeck_core::agenda::{self, AgendaSource, CalendarEvent, MASK, next_refresh, next_within, seconds_until, text, today, view};
use pcdeck_core::modes::schedule::LocalDateTime;
use pcdeck_core::modes::types::*;

fn t(h: u8, mi: u8, s: u8) -> LocalDateTime {
    // 2026-11-16 = 월요일
    LocalDateTime::ymd_hms(2026, 11, 16, h, mi, s).unwrap()
}

fn mode(id: i64, name: &str, params: &[&str]) -> Preset {
    Preset {
        id,
        name: name.to_owned(),
        kind: PresetKind::Class,
        enabled: true,
        triggers: params.iter().map(|p| Trigger { kind: TriggerKind::Schedule, param: Some((*p).to_owned()) }).collect(),
        auto_apply: false,
        countdown_sec: 10,
        power_plan_guid: None,
        keep_awake: false,
        pause_cloud: false,
        created_at_ms: 0,
        updated_at_ms: 0,
        items: Vec::new(),
    }
}

fn cal(title: &str, h: u8, mi: u8, dur_min: i64) -> CalendarEvent {
    let start = t(h, mi, 0);
    CalendarEvent { title: title.to_owned(), start, end: LocalDateTime::from_local_seconds(start.local_seconds() + dur_min * 60) }
}

#[test]
fn today_collects_weekday_schedules_in_time_order() {
    let presets = vec![
        mode(1, "수업", &["days=1,3;at=10:00;before=10", "days=1;at=10:00;before=0", "days=2;at=09:00"]),
        mode(2, "녹화", &["days=1;at=08:30"]),
        Preset { enabled: false, ..mode(3, "꺼짐", &["days=1;at=07:00"]) },
        Preset { kind: PresetKind::Optimize, ..mode(4, "일괄", &["days=1;at=07:00"]) },
        mode(5, "고장", &["garbage"]),
    ];
    let items = today(t(7, 0, 0), &presets, &[]);
    let got: Vec<(String, String)> = items.iter().map(|i| (pcdeck_core::modes::schedule::hhmm(i.start.minute_of_day()), i.title.clone())).collect();
    assert_eq!(got, vec![("08:30".into(), "녹화".into()), ("10:00".into(), "수업".into())], "같은 모드·같은 at 은 한 줄, 화요일 예약 제외");
    assert!(items.iter().all(|i| i.mode_name.is_none() && matches!(i.source, AgendaSource::Mode { .. })));
    assert!(agenda::any_schedule(&presets));
    assert!(!agenda::any_schedule(&[mode(9, "없음", &[])]));
}

#[test]
fn calendar_merges_same_minute_and_sorts() {
    let presets = vec![mode(1, "수업", &["days=1;at=10:00;before=10"])];
    let events = vec![cal("합성 일정 B", 13, 0, 60), cal("합성 일정 A", 10, 0, 50), cal("다른 날", 10, 0, 50)];
    let mut events = events;
    events[2].start = LocalDateTime::ymd_hms(2026, 11, 17, 10, 0, 0).unwrap();
    let items = today(t(9, 0, 0), &presets, &events);
    assert_eq!(items.len(), 2, "같은 분의 예약은 캘린더 줄에 합친다, 다른 날 일정은 빠진다");
    assert_eq!(items[0].title, "합성 일정 A");
    assert_eq!(items[0].mode_name.as_deref(), Some("수업"));
    assert_eq!(items[0].source, AgendaSource::Calendar { preset_id: Some(1) });
    assert_eq!(items[1].title, "합성 일정 B");
    assert!(items[1].mode_name.is_none());
    // Debug 에 캘린더 제목이 없다
    let dbg = format!("{items:?}{events:?}");
    assert!(!dbg.contains("합성 일정"), "{dbg}");
}

#[test]
fn view_rows_past_next_more_and_presentation() {
    let presets = vec![mode(1, "아침", &["days=1;at=08:00"]), mode(2, "점심", &["days=1;at=12:00"]), mode(3, "저녁", &["days=1;at=18:00"])];
    let events = vec![cal("합성 회의", 9, 0, 30), cal("합성 수업", 14, 0, 90), cal("합성 운동", 20, 0, 60)];
    let items = today(t(13, 20, 30), &presets, &events);
    assert_eq!(items.len(), 6);
    let v = view(&items, t(13, 20, 30), false, true);
    // 다음 = 14:00 수업(39분 뒤 → 올림 40). 넘치면 오래된 지난 일정부터 뺀다: 08:00·09:00 빠지고 12:00(끝)부터
    let times: Vec<&str> = v.rows.iter().map(|r| r.time_text.as_str()).collect();
    assert_eq!(times, vec!["12:00", "14:00", "18:00", "20:00"]);
    assert_eq!(v.more, 2);
    assert_eq!(text::more(v.more), "외 2개");
    assert!(v.rows[0].past && v.rows[0].status_text.as_deref() == Some("끝"));
    assert!(v.rows[1].next && v.rows[1].status_text.as_deref() == Some("40분 뒤"));
    assert_eq!(v.rows.iter().filter(|r| r.next).count(), 1, "강조는 한 줄만");
    assert!(v.rows[2].status_text.is_none());
    assert_eq!(v.rows[1].title, "합성 수업");
    // 발표 모드: 캘린더 제목만 가림, 모드 이름은 그대로
    let p = view(&items, t(13, 20, 30), true, true);
    assert_eq!(p.rows[0].title, "점심");
    assert_eq!(p.rows[1].title, MASK);
    assert_eq!(p.rows[3].title, MASK);
    assert!(!format!("{p:?}").contains("합성"), "AgendaRow Debug 에 제목 없음");
    // 진행 중인 캘린더 일정(14:00~15:30)은 지난 것도 다음 것도 아니다 → 다음은 18:00
    let v = view(&items, t(14, 30, 0), false, true);
    let next = v.rows.iter().find(|r| r.next).unwrap();
    assert_eq!((next.time_text.as_str(), next.status_text.as_deref()), ("18:00", Some("210분 뒤")));
    let ongoing = v.rows.iter().find(|r| r.time_text == "14:00").unwrap();
    assert!(!ongoing.past && !ongoing.next);
}

#[test]
fn next_at_same_minute_is_now_and_past_after_minute() {
    let presets = vec![mode(1, "수업", &["days=1;at=10:00"])];
    let items = today(t(9, 0, 0), &presets, &[]);
    let v = view(&items, t(10, 0, 40), false, true);
    assert!(v.rows[0].next);
    assert_eq!(v.rows[0].status_text.as_deref(), Some(text::now()));
    let v = view(&items, t(10, 1, 0), false, true);
    assert!(v.rows[0].past && !v.rows[0].next);
    assert_eq!(text::in_minutes(5), "5분 뒤");
}

#[test]
fn empty_texts() {
    let v = view(&[], t(9, 0, 0), false, false);
    assert_eq!((v.empty_text, v.empty_hint), (Some(text::empty()), Some(text::empty_hint())));
    let v = view(&[], t(9, 0, 0), false, true);
    assert_eq!((v.empty_text, v.empty_hint), (Some(text::empty()), None), "예약이 있으면 안내 문구 없음");
    assert!(v.rows.is_empty());
}

#[test]
fn chip_only_within_60_minutes() {
    let presets = vec![mode(1, "수업", &["days=1;at=10:00"])];
    let items = today(t(8, 0, 0), &presets, &[]);
    assert_eq!(next_within(&items, t(8, 59, 0), agenda::CHIP_WITHIN_MIN), None, "61분 뒤");
    assert_eq!(next_within(&items, t(9, 0, 0), agenda::CHIP_WITHIN_MIN), Some((0, 60)));
    assert_eq!(next_within(&items, t(9, 59, 30), agenda::CHIP_WITHIN_MIN), Some((0, 1)));
    assert_eq!(next_within(&items, t(10, 1, 0), agenda::CHIP_WITHIN_MIN), None, "지난 뒤");
    assert_eq!(text::chip(12), "다음 일정 12분");
}

#[test]
fn refresh_on_minute_boundary_or_midnight() {
    let presets = vec![mode(1, "수업", &["days=1;at=10:00"])];
    let items = today(t(8, 0, 0), &presets, &[]);
    let now = t(9, 15, 42);
    assert_eq!(next_refresh(&items, now), t(9, 16, 0));
    assert_eq!(seconds_until(next_refresh(&items, now), now), 18);
    // 다 지났으면 다음 날 0시
    let late = t(22, 0, 5);
    let r = next_refresh(&items, late);
    assert_eq!(r, LocalDateTime::ymd_hms(2026, 11, 17, 0, 0, 0).unwrap());
    // 일정이 없어도 자정
    assert_eq!(next_refresh(&[], t(23, 59, 59)), LocalDateTime::ymd_hms(2026, 11, 17, 0, 0, 0).unwrap());
    assert_eq!(next_refresh(&items, t(23, 59, 30)).date().day(), 17);
}
