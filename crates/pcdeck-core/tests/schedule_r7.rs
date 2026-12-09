//! R7 S3 — 모드 예약(F-15.1, SPEC-R7 §3.2·§3.3·§3.6) 코어 시험: `param` 문법·거부 목록, 저장 왕복(정규화)·IPC 왕복,
//! 가짜 시계 판정(요일·자정 넘김·늦은 알림·`at` 지난 뒤 무알림·중복 없음·시계 역행·0분 전), 기존 판정 함수 경로, 그리고
//! 모든 요일 × 자정 앞뒤 시각의 성질 시험.

mod common;
mod modes_support;

use modes_support::{CloseBehavior, FakeJudge, World};
use pcdeck_core::db::Database;
use pcdeck_core::home::{DataHome, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::json::{self, Value};
use pcdeck_core::modes::handler::handle_text;
use pcdeck_core::modes::schedule::{
    self, Fired, INVALID_KO, LocalClock, LocalDate, LocalDateTime, ManualLocalClock, Schedule, ScheduleEntry, ScheduleError,
    ScheduleTracker, due,
};
use pcdeck_core::modes::store::PresetInput;
use pcdeck_core::modes::trigger::{TriggerDecision, TriggerEvent, auto_source, decide_apply};
use pcdeck_core::modes::types::*;
use pcdeck_core::modes::{Engine, ModeError};
use std::sync::Arc;

fn t(y: i32, mo: u8, d: u8, h: u8, mi: u8, s: u8) -> LocalDateTime {
    LocalDateTime::ymd_hms(y, mo, d, h, mi, s).unwrap()
}

fn sch(p: &str) -> Schedule {
    schedule::parse(p).unwrap()
}

fn entry(id: i64, p: &str) -> ScheduleEntry {
    ScheduleEntry { preset_id: id, schedule: sch(p) }
}

// 2026-11-16 = 월요일, 11-22 = 일요일, 11-23 = 월요일
const MON: (i32, u8, u8) = (2026, 11, 16);

// ---------------- 문법 ----------------

#[test]
fn param_accepts_and_normalises() {
    assert_eq!(LocalDate::new(MON.0, MON.1, MON.2).unwrap().weekday_iso(), 1, "시험 기준일은 월요일");
    for (input, canon) in [
        ("days=1,3,5;at=10:00;before=10", "days=1,3,5;at=10:00;before=10"),
        ("days=5,3,1;at=10:00;before=10", "days=1,3,5;at=10:00;before=10"),
        ("days=7;at=00:00", "days=7;at=00:00;before=0"),
        ("days=1,2,3,4,5,6,7;at=23:59;before=120", "days=1,2,3,4,5,6,7;at=23:59;before=120"),
        ("days=2;at=09:05;before=0", "days=2;at=09:05;before=0"),
    ] {
        let s = schedule::parse(input).unwrap_or_else(|e| panic!("{input}: {e:?}"));
        assert_eq!(s.to_param(), canon, "{input}");
        assert_eq!(schedule::normalize(input).as_deref(), Some(canon));
        assert_eq!(schedule::parse(canon).unwrap(), s, "정규형 왕복");
    }
    let s = sch("days=6,1;at=07:30;before=15");
    assert_eq!((s.days(), s.at_min(), s.before_min()), (vec![1, 6], 7 * 60 + 30, 15));
}

#[test]
fn param_rejection_list() {
    use ScheduleError::*;
    let cases: &[(&str, ScheduleError)] = &[
        ("", Empty),
        ("days=1;at=10:00;before=10;days=2", Shape),
        ("days=1", Shape),
        ("at=10:00;days=1", Shape),
        ("days=1;before=10;at=10:00", Shape),
        ("days=1;at=10:00;", Shape),
        (";days=1;at=10:00", Shape),
        ("day=1;at=10:00", Shape),
        ("days=1;at=10:00;b=1", Shape),
        ("days=1; at=10:00", BadChar),
        ("DAYS=1;at=10:00", BadChar),
        ("days=1;at=10:00;before=-1", BadChar),
        ("days=１;at=10:00", BadChar),
        ("days=1;at=10:00\n", BadChar),
        ("days=;at=10:00", BadDays),
        ("days=0;at=10:00", BadDays),
        ("days=8;at=10:00", BadDays),
        ("days=1,,2;at=10:00", BadDays),
        ("days=12;at=10:00", BadDays),
        ("days=1,;at=10:00", BadDays),
        ("days=01;at=10:00", BadDays),
        ("days=1,1;at=10:00", DuplicateDay),
        ("days=3,1,3;at=10:00", DuplicateDay),
        ("days=1;at=24:00", BadAt),
        ("days=1;at=10:60", BadAt),
        ("days=1;at=9:00", BadAt),
        ("days=1;at=10:0", BadAt),
        ("days=1;at=1000", BadAt),
        ("days=1;at=10-00", BadChar),
        ("days=1;at=10;00", Shape),
        ("days=1;at=", BadAt),
        ("days=1;at=10:00;before=121", BadBefore),
        ("days=1;at=10:00;before=05", BadBefore),
        ("days=1;at=10:00;before=", BadBefore),
        ("days=1;at=10:00;before=1000", BadBefore),
    ];
    for (p, want) in cases {
        let got = schedule::parse(p).unwrap_err();
        assert_eq!(got, *want, "{p:?}");
        assert_eq!(got.message_ko(), INVALID_KO);
    }
    let long = format!("days=1;at=10:00;before=10{}", "0".repeat(60));
    assert_eq!(schedule::parse(&long).unwrap_err(), ScheduleError::TooLong);
}

// ---------------- 저장 왕복 ----------------

/// 엔진 + 시험 폴더 가드. 필드 순서대로 버려진다 — 엔진(DB 닫힘)이 먼저, 그다음 폴더 정리(실패·패닉으로 풀릴 때도 — R-018).
struct Rig {
    engine: Engine,
    _dir: common::TestDir,
}

fn rig(name: &str) -> Rig {
    let world = Arc::new(World::new());
    world.spawn("alpha.exe", CloseBehavior::Obey);
    let judge = Arc::new(FakeJudge::with_names(&["explorer.exe"]));
    let dir = common::fresh_guard(name);
    let env = MapEnv::default().with("PCDECK_HOME", dir.path().as_os_str());
    let home = DataHome::resolve(RunMode::Test, &env, ProtectedRoots::from_os().unwrap()).unwrap();
    let db = Database::open(&home, "0.7.0-test", 1).unwrap();
    Rig { engine: Engine::new(db, world, judge), _dir: dir }
}

fn preset(name: &str, triggers: Vec<Trigger>) -> PresetInput {
    PresetInput {
        id: None,
        name: name.into(),
        kind: PresetKind::Class,
        enabled: true,
        triggers,
        auto_apply: false,
        countdown_sec: 10,
        power_plan_guid: None,
        keep_awake: false,
        pause_cloud: false,
        items: Vec::new(),
    }
}

fn sched_trigger(p: &str) -> Trigger {
    Trigger { kind: TriggerKind::Schedule, param: Some(p.into()) }
}

#[test]
fn save_normalises_and_roundtrips_with_other_triggers() {
    let r = rig("r7s3-save");
    let e = &r.engine;
    let id = e
        .save_preset(&preset(
            "수업",
            vec![
                Trigger { kind: TriggerKind::Pressure, param: None },
                sched_trigger("days=5,1;at=09:00"),
                Trigger { kind: TriggerKind::ProcessStarted, param: Some("Zoom.exe".into()) },
                sched_trigger("days=3;at=14:30;before=10"),
            ],
        ))
        .unwrap();
    let got = e.presets().unwrap().into_iter().find(|p| p.id == id).unwrap();
    assert_eq!(
        got.triggers,
        vec![
            Trigger { kind: TriggerKind::Pressure, param: None },
            sched_trigger("days=1,5;at=09:00;before=0"),
            Trigger { kind: TriggerKind::ProcessStarted, param: Some("Zoom.exe".into()) },
            sched_trigger("days=3;at=14:30;before=10"),
        ],
        "예약은 정규형으로 저장되고 다른 트리거는 그대로·순서 유지"
    );
    // 다시 저장해도(편집 화면이 그대로 돌려보냄) 같은 문자열
    let again = PresetInput { id: Some(id), ..preset("수업", got.triggers.clone()) };
    e.save_preset(&again).unwrap();
    let got2 = e.presets().unwrap().into_iter().find(|p| p.id == id).unwrap();
    assert_eq!(got2.triggers, got.triggers);
}

#[test]
fn save_rejects_bad_schedules_and_writes_nothing() {
    let r = rig("r7s3-reject");
    let e = &r.engine;
    let cases: Vec<Vec<Trigger>> = vec![
        vec![Trigger { kind: TriggerKind::Schedule, param: None }],
        vec![sched_trigger("days=1;at=25:00")],
        vec![sched_trigger("days=1;at=10:00;before=200")],
        vec![sched_trigger("days=1,3;at=10:00"), sched_trigger("days=3,1;at=10:00;before=0")],
        vec![sched_trigger("weekly")],
    ];
    for triggers in cases {
        let err = e.save_preset(&preset("예약", triggers.clone())).unwrap_err();
        match err {
            ModeError::Invalid(m) => assert_eq!(m.render(pcdeck_core::i18n::Lang::Ko), INVALID_KO, "{triggers:?}"),
            other => panic!("{triggers:?}: {other:?}"),
        }
    }
    // 9개 = 트리거 상한(8)에서 먼저 걸린다
    let nine: Vec<Trigger> = (0..9).map(|i| sched_trigger(&format!("days=1;at=1{i}:00"))).collect();
    assert!(matches!(e.save_preset(&preset("많음", nine)).unwrap_err(), ModeError::Invalid(_)));
    // 8개는 된다
    let eight: Vec<Trigger> = (0..8).map(|i| sched_trigger(&format!("days=1;at=1{i}:00"))).collect();
    e.save_preset(&preset("여덟", eight)).unwrap();
    assert_eq!(e.presets().unwrap().iter().filter(|p| p.kind != PresetKind::Optimize).count(), 1, "거부된 저장은 DB 에 행을 만들지 않는다");
}

#[test]
fn ipc_save_and_list_keep_type_param_shape() {
    let r = rig("r7s3-ipc");
    let e = &r.engine;
    let call = |id: i64, cmd: &str, args: &str| {
        let text = format!(r#"{{"v":1,"id":{id},"cmd":"{cmd}","args":{args}}}"#);
        json::parse(&handle_text(e, &text)).unwrap()
    };
    let r = call(
        1,
        "modes.save",
        r#"{"preset":{"name":"수업","triggers":[{"type":"schedule","param":"days=3,1;at=10:00;before=10"},{"type":"pressure"}]}}"#,
    );
    assert!(r.get("ok").is_some(), "{r:?}");
    let list = call(2, "modes.list", "{}");
    let presets = list.get("ok").and_then(|o| o.get("presets")).and_then(Value::as_array).unwrap();
    let mine = presets.iter().find(|p| p.get("name").and_then(Value::as_str) == Some("수업")).unwrap();
    let trig = mine.get("triggers").and_then(Value::as_array).unwrap();
    let keys: Vec<Vec<String>> = trig
        .iter()
        .map(|v| match v {
            Value::Object(o) => o.keys().cloned().collect(),
            _ => panic!(),
        })
        .collect();
    assert_eq!(keys, vec![vec!["param".to_owned(), "type".to_owned()]; 2], "키 집합은 type·param 그대로");
    assert_eq!(trig[0].get("type").and_then(Value::as_str), Some("schedule"));
    assert_eq!(trig[0].get("param").and_then(Value::as_str), Some("days=1,3;at=10:00;before=10"));
    // 잘못된 예약 → INVALID_REQUEST(저장 검사 문구)
    let bad = call(3, "modes.save", r#"{"preset":{"name":"나쁨","triggers":[{"type":"schedule","param":"days=9;at=10:00"}]}}"#);
    assert_eq!(bad.get("error").and_then(|e| e.get("code")).and_then(Value::as_str), Some("INVALID_REQUEST"), "{bad:?}");
    // 키를 넓히지 않았다
    let wide = call(4, "modes.save", r#"{"preset":{"name":"넓음","triggers":[{"type":"schedule","param":"days=1;at=10:00","days":[1]}]}}"#);
    assert_eq!(wide.get("error").and_then(|e| e.get("code")).and_then(Value::as_str), Some("INVALID_REQUEST"));
}

// ---------------- 판정 (가짜 시계) ----------------

#[test]
fn weekday_match_and_mismatch() {
    let es = [entry(1, "days=1;at=10:00;before=10")];
    // 월요일 09:49:59 → 09:50:01: 울림
    let f = due(&es, Some(t(2026, 11, 16, 9, 49, 59)), t(2026, 11, 16, 9, 50, 1));
    assert_eq!(f.len(), 1);
    assert_eq!((f[0].preset_id, f[0].date, f[0].alert_at, f[0].late), (1, LocalDate::new(2026, 11, 16).unwrap(), t(2026, 11, 16, 9, 50, 0), false));
    assert_eq!(f[0].start, t(2026, 11, 16, 10, 0, 0));
    // 화요일 같은 시각: 안 울림
    assert!(due(&es, Some(t(2026, 11, 17, 9, 49, 59)), t(2026, 11, 17, 9, 50, 1)).is_empty());
    // 알림 시각 직전: 아직
    assert!(due(&es, Some(t(2026, 11, 16, 9, 49, 50)), t(2026, 11, 16, 9, 49, 59)).is_empty());
}

#[test]
fn before_crosses_midnight_into_previous_day() {
    // 월요일 00:05, 10분 전 → 일요일 23:55 에 알림(요일은 일정이 있는 날 기준)
    let es = [entry(7, "days=1;at=00:05;before=10")];
    let f = due(&es, Some(t(2026, 11, 22, 23, 54, 58)), t(2026, 11, 22, 23, 55, 0));
    assert_eq!(f.len(), 1, "일요일 23:55");
    assert_eq!(f[0].date, LocalDate::new(2026, 11, 23).unwrap(), "예약이 있는 날 = 월요일");
    assert_eq!(f[0].start, t(2026, 11, 23, 0, 5, 0));
    // 토요일 23:55 → 일요일 00:05 는 예약 요일(일)이 아니다
    assert!(due(&es, Some(t(2026, 11, 21, 23, 54, 58)), t(2026, 11, 21, 23, 55, 0)).is_empty());
    // 2시간 전, 연말을 넘김: 2027-01-01(금) 01:00, before=120 → 2026-12-31 23:00
    let es = [entry(8, "days=5;at=01:00;before=120")];
    let f = due(&es, Some(t(2026, 12, 31, 22, 59, 59)), t(2026, 12, 31, 23, 0, 0));
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].date, LocalDate::new(2027, 1, 1).unwrap());
}

#[test]
fn late_alert_after_start_only_before_at() {
    let es = [entry(1, "days=1;at=10:00;before=10")];
    // 앱 시작(prev 없음) 09:55 → 늦은 알림 1회
    let f = due(&es, None, t(2026, 11, 16, 9, 55, 0));
    assert_eq!(f.len(), 1);
    assert!(f[0].late);
    assert_eq!(f[0].minutes_left(t(2026, 11, 16, 9, 55, 0)), 5);
    assert_eq!(f[0].card_title("수업", t(2026, 11, 16, 9, 55, 0)), "수업 — 예약 시각 5분 전");
    // 시작 분(10:00:xx)까지는 낸다 — "예약 시각입니다"
    let f = due(&es, None, t(2026, 11, 16, 10, 0, 30));
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].card_title("수업", t(2026, 11, 16, 10, 0, 30)), "수업 — 예약 시각입니다");
    // `at` 의 분이 지났으면(10:01:00) 내지 않는다
    assert!(due(&es, None, t(2026, 11, 16, 10, 1, 0)).is_empty());
    // 알림 시각 전에 시작했으면 아무것도 없다(정시 알림은 나중 판정에서)
    assert!(due(&es, None, t(2026, 11, 16, 9, 49, 0)).is_empty());
    // 절전에서 깸: prev = 잠들기 전 09:30, now = 09:58 → 늦은 알림
    let f = due(&es, Some(t(2026, 11, 16, 9, 30, 0)), t(2026, 11, 16, 9, 58, 0));
    assert_eq!((f.len(), f[0].late), (1, true));
    // 깬 때가 at 지난 뒤면 무알림
    assert!(due(&es, Some(t(2026, 11, 16, 9, 30, 0)), t(2026, 11, 16, 10, 20, 0)).is_empty());
}

#[test]
fn zero_lead_fires_on_two_second_tick() {
    // before=0: 화면의 2초 판정에서 now 는 10:00:01 — 분 단위 마감이라 울린다
    let es = [entry(1, "days=1;at=10:00")];
    let f = due(&es, Some(t(2026, 11, 16, 9, 59, 59)), t(2026, 11, 16, 10, 0, 1));
    assert_eq!(f.len(), 1);
    assert!(!f[0].late);
    assert_eq!(f[0].card_title("녹화", t(2026, 11, 16, 10, 0, 1)), "녹화 — 예약 시각입니다");
    assert_eq!(schedule::card_title("녹화", 10), "녹화 — 예약 시각 10분 전");
}

#[test]
fn tracker_fires_once_and_survives_clock_going_backwards() {
    let es = [entry(1, "days=1;at=10:00;before=10"), entry(2, "days=1;at=10:00;before=10")];
    let clock = ManualLocalClock::new(t(2026, 11, 16, 9, 49, 0));
    let mut tr = ScheduleTracker::new();
    let mut fired: Vec<Fired> = Vec::new();
    for _ in 0..120 {
        fired.extend(tr.poll(&es, clock.now_local()));
        clock.advance(2);
    }
    assert_eq!(fired.iter().map(|f| f.preset_id).collect::<Vec<_>>(), vec![1, 2], "모드마다 한 번");
    // 시계가 5분 거꾸로 → 같은 알림 시각을 다시 지나도 두 번 내지 않는다
    clock.advance(-600);
    let mut again = Vec::new();
    for _ in 0..400 {
        again.extend(tr.poll(&es, clock.now_local()));
        clock.advance(2);
    }
    assert!(again.is_empty(), "{again:?}");
    // 앱 시작 직후 늦은 알림도 기록으로 한 번
    let mut tr2 = ScheduleTracker::new();
    assert_eq!(tr2.poll(&es, t(2026, 11, 16, 9, 55, 0)).len(), 2);
    assert!(tr2.poll(&es, t(2026, 11, 16, 9, 55, 2)).is_empty());
    assert!(tr2.poll(&es, t(2026, 11, 16, 9, 55, 0)).is_empty(), "다시 앞 시각");
    // 다음 주 월요일은 새로 낸다, 사흘 지난 기록은 버린다
    assert_eq!(tr2.poll(&es, t(2026, 11, 23, 9, 51, 0)).len(), 2);
    assert_eq!(tr2.fired_count(), 2);
}

#[test]
fn entries_skip_disabled_optimize_and_bad_params() {
    let mk = |id: i64, kind: PresetKind, enabled: bool, params: &[&str]| Preset {
        id,
        name: format!("m{id}"),
        kind,
        enabled,
        triggers: params.iter().map(|p| sched_trigger(p)).collect(),
        auto_apply: false,
        countdown_sec: 10,
        power_plan_guid: None,
        keep_awake: false,
        pause_cloud: false,
        created_at_ms: 0,
        updated_at_ms: 0,
        items: Vec::new(),
    };
    let presets = vec![
        mk(1, PresetKind::Class, true, &["days=1;at=10:00", "garbage", "days=1;at=10:00;before=0"]),
        mk(2, PresetKind::Class, false, &["days=1;at=10:00"]),
        mk(3, PresetKind::Optimize, true, &["days=1;at=10:00"]),
    ];
    let es = schedule::entries_from_presets(&presets);
    assert_eq!(es, vec![entry(1, "days=1;at=10:00")]);
}

// ---------------- 기존 판정 함수 경로 ----------------

fn preset_with(id: i64, auto_apply: bool, triggers: Vec<Trigger>) -> Preset {
    Preset {
        id,
        name: format!("m{id}"),
        kind: PresetKind::Class,
        enabled: true,
        triggers,
        auto_apply,
        countdown_sec: 10,
        power_plan_guid: None,
        keep_awake: false,
        pause_cloud: false,
        created_at_ms: 0,
        updated_at_ms: 0,
        items: Vec::new(),
    }
}

#[test]
fn fired_schedule_goes_through_decide_apply() {
    let p1 = preset_with(1, false, vec![sched_trigger("days=1;at=10:00;before=10")]);
    let p2 = preset_with(2, true, vec![sched_trigger("days=1;at=10:00;before=10")]);
    let p3 = preset_with(3, true, vec![Trigger { kind: TriggerKind::Pressure, param: None }]);
    let es = schedule::entries_from_presets(&[p1.clone(), p2.clone(), p3.clone()]);
    let fired = due(&es, Some(t(2026, 11, 16, 9, 49, 59)), t(2026, 11, 16, 9, 50, 1));
    assert_eq!(fired.len(), 2);
    let f1 = fired.iter().find(|f| f.preset_id == 1).unwrap();
    let f2 = fired.iter().find(|f| f.preset_id == 2).unwrap();
    // 알림만 / 카운트다운 — F-02.14 와 같이
    assert_eq!(decide_apply(&p1, TriggerEvent::Schedule(f1), None), TriggerDecision::NotifyOnly);
    assert_eq!(decide_apply(&p2, TriggerEvent::Schedule(f2), None), TriggerDecision::Countdown { sec: 10 });
    // 다른 모드의 예약 사건은 해당 없음(같은 예약 문자열이어도)
    assert_eq!(decide_apply(&p1, TriggerEvent::Schedule(f2), None), TriggerDecision::Ignore);
    assert_eq!(decide_apply(&p3, TriggerEvent::Schedule(f2), None), TriggerDecision::Ignore);
    // 이미 적용 중이면 무시, 꺼진 모드·일괄 최적화는 무시
    assert_eq!(decide_apply(&p2, TriggerEvent::Schedule(f2), Some(RunState::Active)), TriggerDecision::Ignore);
    let off = Preset { enabled: false, ..p2.clone() };
    assert_eq!(decide_apply(&off, TriggerEvent::Schedule(f2), None), TriggerDecision::Ignore);
    let opt = Preset { kind: PresetKind::Optimize, ..p2.clone() };
    assert_eq!(decide_apply(&opt, TriggerEvent::Schedule(f2), None), TriggerDecision::Ignore);
    // 사건 뒤 모드의 예약이 바뀌었으면(편집) 옛 사건은 해당 없음
    let edited = preset_with(2, true, vec![sched_trigger("days=1;at=11:00;before=10")]);
    assert_eq!(decide_apply(&edited, TriggerEvent::Schedule(f2), None), TriggerDecision::Ignore);
    // 기존 사건은 예약 모드에 반응하지 않는다
    assert_eq!(decide_apply(&p2, TriggerEvent::PressureAlert, None), TriggerDecision::Ignore);
    // 기록할 trigger_source
    assert_eq!(auto_source(TriggerEvent::Schedule(f2)), TriggerSource::Schedule);
    assert_eq!(auto_source(TriggerEvent::PressureAlert), TriggerSource::Auto);
}

// ---------------- 성질: 모든 요일 × 자정 앞뒤 ----------------

/// 모든 요일 × `at`(자정 앞뒤 포함) × `before` 조합을 한 추적기에 넣고 30초 간격으로 8일을 돈다. 각 예약은 그 요일마다 정확히
/// 한 번, 알림 시각 이후 첫 판정에서(30초 안), 그 요일의 날짜로 울린다.
#[test]
fn property_every_weekday_around_midnight_fires_exactly_once_per_occurrence() {
    let ats = [0u16, 1, 59, 12 * 60, 23 * 60, 23 * 60 + 59];
    let befores = [0u16, 1, 10, 60, 120];
    let mut es = Vec::new();
    let mut id = 0;
    for d in 1..=7u8 {
        for &a in &ats {
            for &b in &befores {
                id += 1;
                es.push(ScheduleEntry { preset_id: id, schedule: Schedule::new(&[d], a, b).unwrap() });
            }
        }
    }
    let start = t(2026, 11, 15, 12, 0, 7); // 일요일 정오(초를 어긋나게)
    let step = 30i64;
    let span_days = 8i64;
    let mut tr = ScheduleTracker::new();
    let mut all: Vec<(Fired, LocalDateTime)> = Vec::new();
    let mut s = start.local_seconds();
    let end = s + span_days * 86_400;
    while s <= end {
        let now = LocalDateTime::from_local_seconds(s).unwrap();
        for f in tr.poll(&es, now) {
            all.push((f, now));
        }
        s += step;
    }
    for e in &es {
        let mine: Vec<&(Fired, LocalDateTime)> = all.iter().filter(|(f, _)| f.preset_id == e.preset_id).collect();
        // 기대 횟수: 첫 판정(늦은 알림 포함) 이후 끝까지 알림 시각이 들어오는 그 요일 수
        let mut expect = 0;
        for off in -1..=span_days + 1 {
            let date = start.date().add_days(off).unwrap();
            if !e.schedule.has_day(date.weekday_iso()) {
                continue;
            }
            let st = date.day_number() * 86_400 + i64::from(e.schedule.at_min()) * 60;
            let alert = st - i64::from(e.schedule.before_min()) * 60;
            let first = start.local_seconds();
            let fires = if alert <= first { first < st + 60 } else { alert <= end };
            expect += i32::from(fires);
        }
        assert_eq!(mine.len() as i32, expect, "{:?}", e.schedule);
        for (f, at) in mine {
            assert_eq!(f.date.weekday_iso(), e.schedule.days()[0], "요일 = 일정이 있는 날");
            assert_eq!(f.start.minute_of_day(), e.schedule.at_min());
            assert_eq!(f.start.local_seconds() - f.alert_at.local_seconds(), i64::from(e.schedule.before_min()) * 60);
            let lag = at.local_seconds() - f.alert_at.local_seconds();
            if !f.late {
                assert!((0..step).contains(&lag), "알림 시각 뒤 첫 판정: lag={lag} {:?}", e.schedule);
            }
            assert!(at.local_seconds() < f.start.local_seconds() + 60, "at 의 분이 지난 뒤에는 안 낸다");
        }
    }
}

/// 앱 시작(prev 없음) 시각을 하루 전체(자정 앞뒤 촘촘히)로 바꿔 가며: 울리면 알림 시각 ≤ 지금 < at+60초, 아니면 그 밖.
#[test]
fn property_startup_late_alert_window() {
    let es: Vec<ScheduleEntry> = (1..=7u8)
        .flat_map(|d| {
            [(0u16, 10u16), (5, 10), (23 * 60 + 55, 0), (23 * 60 + 59, 120), (12 * 60, 30)]
                .into_iter()
                .map(move |(a, b)| ScheduleEntry { preset_id: i64::from(d) * 100 + i64::from(a), schedule: Schedule::new(&[d], a, b).unwrap() })
        })
        .collect();
    let base = t(2026, 11, 16, 0, 0, 0).local_seconds(); // 월요일 0시
    let mut s = base - 3 * 3600;
    while s < base + 7 * 86_400 + 3 * 3600 {
        let now = LocalDateTime::from_local_seconds(s).unwrap();
        let got = due(&es, None, now);
        for e in &es {
            let hit = got.iter().filter(|f| f.preset_id == e.preset_id).count();
            let mut want = 0;
            for off in -1..=1 {
                let date = now.date().add_days(off).unwrap();
                if !e.schedule.has_day(date.weekday_iso()) {
                    continue;
                }
                let st = date.day_number() * 86_400 + i64::from(e.schedule.at_min()) * 60;
                let alert = st - i64::from(e.schedule.before_min()) * 60;
                want += usize::from(alert <= s && s < st + 60);
            }
            assert_eq!(hit, want, "now={now} {:?}", e.schedule);
        }
        s += 7 * 60 + 13; // 자정 앞뒤를 고르게 훑도록 소수 간격
    }
}

#[test]
fn system_clock_reads_a_valid_local_time() {
    let a = schedule::SystemLocalClock.now_local();
    assert!(a.date().year() >= 2024, "{a}");
    let b = schedule::system_local_now();
    assert!(b >= a);
}
