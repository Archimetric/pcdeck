//! IF-09 응답과 푸시.
//!
//! - 응답: `{"id":7,"ok":{...}}` 또는 `{"id":7,"error":{"code":"INVALID_REQUEST","message":"...","message_ko":"..."}}`
//!   (`message` = 현재 언어, `message_ko` = 호환 — R9-T3, 03 §5.14)
//!   (03 §5.10 규칙 ② — 결과는 언제나 ok 또는 error). 요청을 해석하지 못해 id 를 모르면 `"id":null`.
//! - 푸시: `{"event":"overview","data":{...}}` (`overview.subscribe` 이후 값이 바뀔 때).

use crate::collector::CollectorStats;
use crate::error::CoreError;
use crate::i18n::{self, Lang};
use crate::json::{self, Number, Object, Value};
use crate::model::{AppSelfSample, CapabilityStatus, Overview, ProcessGroup, ProcessSnapshot};
use crate::safemode;
use crate::settings::{ApplyState, SettingEntry};

/// `diagnostics.capabilities` 응답에 함께 싣는 실행 상태 (R1-T5 — 대시보드 홈·진단 화면이 안전 모드·수집기
/// 통계를 보여 주려면 IF-09 로 받을 길이 있어야 한다. 03 §5.10 의 진단 행에 "실행 상태" 로 더하는 정정 필요).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuntimeStatus {
    /// 이번 실행이 안전 모드로 시작했는가 (막대·수집기가 없다). 해제해도 이번 실행은 그대로다.
    pub safe_mode_this_run: bool,
    /// 판정 파일 기준 안전 모드 상태 (해제하면 `active=false`). 파일을 못 읽으면 `None`.
    pub safe_mode: Option<safemode::Status>,
    /// 수집기 통계 (수집기가 없으면 `None` — 안전 모드·가짜 공급원).
    pub collector: Option<CollectorStats>,
    /// 발표 모드가 지금 켜져 있는가 (켜져 있으면 응답의 프로그램 이름이 `●●●` 로 가려진다 — F-01.15).
    pub presentation_active: bool,
}

/// 성공 결과의 내용.
#[derive(Clone, Debug, PartialEq)]
pub enum Payload {
    Overview(Overview),
    ProcessesTop { snapshot_ts_ms: i64, groups: Vec<ProcessGroup>, unreadable_count: i64 },
    Config(Vec<SettingEntry>),
    ConfigSet(SettingEntry),
    Capabilities {
        items: Vec<CapabilityStatus>,
        self_sample: Option<AppSelfSample>,
        self_memory_limit_mib: u32,
        runtime: RuntimeStatus,
    },
    Subscribed { topic: &'static str },
    /// `safemode.clear` 결과. `was_active` = 해제 전 안전 모드였는가(아니면 아무것도 바뀌지 않음).
    SafeModeCleared { was_active: bool },
    /// 모드 명령(`modes.*`, R2) 결과 — 내용은 [`super::modes::ModePayload::to_value`].
    Mode(super::modes::ModePayload),
    /// 일괄 최적화 명령(`optimize.*`, R2c-T2) 결과 — 내용은 [`super::optimize::OptimizePayload::to_value`].
    Optimize(super::optimize::OptimizePayload),
    /// 위젯 명령(`widgets.*`, R2b) 결과 — 내용은 [`super::widgets::WidgetPayload::to_value`]. `Debug` 에 메모 본문 없음.
    Widget(super::widgets::WidgetPayload),
    /// 저장공간·격리·클라우드 명령(`storage.*`·`quarantine.*`·`cloud.*`, R3-T4) 결과 — 값은 [`super::storage::payload`] 가 만든다.
    Storage(crate::json::Value),
}

impl Payload {
    /// 프로세스 스냅숏에서 상위 n 개 응답을 만든다.
    pub fn processes_top(snap: &ProcessSnapshot, n: usize) -> Payload {
        Payload::ProcessesTop {
            snapshot_ts_ms: snap.ts_ms,
            groups: snap.top_by_commit(n).into_iter().cloned().collect(),
            unreadable_count: snap.unreadable_count,
        }
    }

    pub fn to_value(&self) -> Value {
        match self {
            Payload::Overview(o) => overview_value(o),
            Payload::ProcessesTop { snapshot_ts_ms, groups, unreadable_count } => Value::object([
                ("ts_ms", Value::from(*snapshot_ts_ms)),
                ("groups", Value::Array(groups.iter().map(group_value).collect())),
                ("unreadable_count", Value::from(*unreadable_count)),
            ]),
            Payload::Config(entries) => {
                Value::object([("entries", Value::Array(entries.iter().map(entry_value).collect()))])
            }
            Payload::ConfigSet(entry) => Value::object([("entry", entry_value(entry))]),
            Payload::Capabilities { items, self_sample, self_memory_limit_mib, runtime } => Value::object([
                ("capabilities", Value::Array(items.iter().map(capability_value).collect())),
                ("self_sample", self_sample.as_ref().map_or(Value::Null, self_sample_value)),
                ("self_memory_limit_mib", Value::from(*self_memory_limit_mib)),
                ("runtime", runtime_value(runtime)),
            ]),
            Payload::Subscribed { topic } => Value::object([("subscribed", Value::from(*topic))]),
            Payload::SafeModeCleared { was_active } => Value::object([
                ("was_active", Value::from(*was_active)),
                ("bar_on_next_start", Value::from(true)),
            ]),
            Payload::Mode(m) => m.to_value(),
            Payload::Optimize(o) => o.to_value(),
            Payload::Widget(w) => w.to_value(),
            Payload::Storage(v) => v.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Response {
    pub id: Option<i64>,
    pub result: Result<Payload, CoreError>,
}

impl Response {
    pub fn ok(id: i64, payload: Payload) -> Response {
        Response { id: Some(id), result: Ok(payload) }
    }

    pub fn error(id: Option<i64>, error: CoreError) -> Response {
        Response { id, result: Err(error) }
    }

    /// 지금 쓰는 언어(`i18n::current`)의 `message` 로 직렬화한다.
    pub fn to_json(&self) -> String {
        self.to_json_in(i18n::current())
    }

    /// 오류의 `message` 를 그 언어로 만든다(시험·언어를 명시하는 호출용).
    pub fn to_json_in(&self, lang: Lang) -> String {
        let mut o = Object::new();
        o.insert("id".into(), Value::from(self.id));
        match &self.result {
            Ok(p) => {
                o.insert("ok".into(), p.to_value());
            }
            Err(e) => {
                o.insert("error".into(), error_value(e, lang));
            }
        }
        json::to_string(&Value::Object(o))
    }
}

/// 오류 응답의 `error` 객체 — `{code, message, message_ko}` (03 §5.14: `message` = 현재 언어, `message_ko` = 호환, R13 에서 정리).
/// 문구 표의 문구로 만든 오류(`CoreError::localized`, SPEC-R13 D-2)는 `message` 가 그 문구를 응답 언어로 푼 것이다. 그렇지 않은 오류는
/// 한국어면 `message_ko`(구체적으로 바꾼 문구 포함)와 같고, 영어면 문구 표의 그 코드 영어 문구다 — 요청마다 바꾼 한국어 문구는
/// 영어로 옮기지 않는다(개발 오류 설명이라 03 §5.1 의 `INVALID_REQUEST` 도 "개발 오류, 기록"). 규칙은 `CoreError::message` 한 곳.
fn error_value(e: &CoreError, lang: Lang) -> Value {
    let message = e.message(lang);
    Value::object([
        ("code", Value::from(e.code.as_str())),
        ("message", Value::from(message)),
        ("message_ko", Value::from(e.message_ko.as_str())),
    ])
}

/// 구독 푸시.
#[derive(Clone, Debug, PartialEq)]
pub enum Push {
    Overview(Overview),
}

impl Push {
    pub fn to_json(&self) -> String {
        let (event, data) = match self {
            Push::Overview(o) => ("overview", overview_value(o)),
        };
        json::to_string(&Value::object([("event", Value::from(event)), ("data", data)]))
    }
}

fn float(v: Option<f64>) -> Value {
    Value::from(v.and_then(Number::from_f64))
}

fn overview_value(o: &Overview) -> Value {
    let level = o.level();
    Value::object([
        ("ts_ms", Value::from(o.ts_ms)),
        ("commit_used_bytes", Value::from(o.commit_used_bytes)),
        ("commit_limit_bytes", Value::from(o.commit_limit_bytes)),
        ("commit_ratio", float(o.commit_ratio())),
        ("level", Value::from(level.as_str())),
        // `level` 은 코드라 언어 중립 문구 칸은 `level_label`(SPEC-R13 D-2)
        ("level_label", Value::from(level.label_text().now())),
        ("level_ko", Value::from(level.label_ko())),
        ("avail_phys_min_5min_bytes", Value::from(o.avail_phys_min_5min_bytes)),
        ("disk_free_bytes", Value::from(o.disk_free_bytes)),
        ("disk_total_bytes", Value::from(o.disk_total_bytes)),
        ("open_alert_count", Value::from(o.open_alert_count)),
    ])
}

fn group_value(g: &ProcessGroup) -> Value {
    Value::object([
        ("exe_name", Value::from(g.exe_name.as_str())),
        ("process_count", Value::from(g.process_count)),
        ("commit_bytes", Value::from(g.commit_bytes)),
        ("working_set_bytes", Value::from(g.working_set_bytes)),
        ("cpu_percent_avg", float(g.cpu_percent_avg)),
    ])
}

fn entry_value(e: &SettingEntry) -> Value {
    let (state, applied_at, applied_by) = match &e.state {
        None => ("default", Value::Null, Value::Null),
        Some(ApplyState::Pending) => ("pending", Value::Null, Value::Null),
        Some(ApplyState::Applied { at_ms, by }) => ("applied", Value::from(*at_ms), Value::from(by.as_str())),
    };
    Value::object([
        ("key", Value::from(e.key.as_str())),
        ("value", Value::from(e.value.as_str())),
        ("is_default", Value::from(e.is_default)),
        ("consumer", Value::from(e.consumer.as_str())),
        ("updated_at_ms", Value::from(e.updated_at_ms)),
        ("state", Value::from(state)),
        ("applied_at_ms", applied_at),
        ("applied_by", applied_by),
    ])
}

fn capability_value(c: &CapabilityStatus) -> Value {
    Value::object([
        ("capability", Value::from(c.capability.as_str())),
        ("result", Value::from(c.result.as_str())),
        ("code", Value::from(c.code)),
    ])
}

fn runtime_value(r: &RuntimeStatus) -> Value {
    let safe = r.safe_mode.as_ref().map_or(Value::Null, |s| {
        Value::object([
            ("active", Value::from(s.active)),
            ("since_ms", Value::from(s.since_ms)),
            ("expires_at_ms", Value::from(s.expires_at_ms)),
            ("crashes_recorded", Value::from(s.crashes_recorded as i64)),
        ])
    });
    let collector = r.collector.as_ref().map_or(Value::Null, |c| {
        // 정수 u64 -> i64 (수집기 틱 수는 2^63 을 넘을 수 없다)
        let n = |v: u64| Value::from(i64::try_from(v).unwrap_or(i64::MAX));
        Value::object([
            ("ticks", n(c.ticks)),
            ("samples_written", n(c.samples_written)),
            ("process_rows_written", n(c.process_rows_written)),
            ("self_samples_written", n(c.self_samples_written)),
            ("capability_events_written", n(c.capability_events_written)),
            ("overview_signals", n(c.overview_signals)),
            ("read_failures", n(c.read_failures)),
            ("write_failures", n(c.write_failures)),
            ("last_tick_micros", n(c.last_tick_micros)),
            ("last_sample_micros", n(c.last_sample_micros)),
        ])
    });
    Value::object([
        ("safe_mode_this_run", Value::from(r.safe_mode_this_run)),
        ("safe_mode", safe),
        ("collector", collector),
        ("presentation_active", Value::from(r.presentation_active)),
    ])
}

fn self_sample_value(s: &AppSelfSample) -> Value {
    Value::object([
        ("ts_ms", Value::from(s.ts_ms)),
        ("core_private_bytes", Value::from(s.core_private_bytes)),
        ("child_private_bytes", Value::from(s.child_private_bytes)),
        ("total_private_bytes", Value::from(s.total_private_bytes)),
        ("private_working_set_bytes", Value::from(s.private_working_set_bytes)),
        ("cpu_percent", float(s.cpu_percent)),
        ("handle_count", Value::from(s.handle_count)),
        ("uptime_ms", Value::from(s.uptime_ms)),
        ("dashboard_open", Value::from(s.dashboard_open)),
        ("app_version", Value::from(s.app_version.as_str())),
    ])
}
