//! 동작 한 개 실행 — 실행 직전 재판정(I7 두 번째) + OS 호출 + 결과 분류.
//!
//! 이 파일에도 프로세스를 강제로 끝내는 호출이 없다(I5·I8). 닫기는 `ModeOs::close_cleared`(WM_CLOSE + 제한 시간)뿐이고,
//! 거부되면 `refused` 로 남는다.

use super::super::clearance::{Clearance, ClearedInstance};
use super::super::judge::{JudgeInput, JudgeSession};
use super::super::os::{ActFail, CLOUD_STOP_TIMEOUT_MS, Instance, ModeOs};
use super::super::plan::LiveInstance;
use super::super::plan;
use super::super::types::*;
use super::{DEFAULT_CLOSE_TIMEOUT_MS, Engine, Requester};
use crate::event_log::{self, Actor, EventKind, EventRecord, Level};
use crate::json::Value;

/// 실행 결과 한 건.
pub(super) struct Exec {
    pub(super) status: ActionStatus,
    pub(super) reason: Option<&'static str>,
    pub(super) after: Option<Value>,
    pub(super) freed: Option<i64>,
}

impl Exec {
    pub(super) fn done(after: Option<Value>, freed: Option<i64>) -> Exec {
        Exec { status: ActionStatus::Done, reason: None, after, freed }
    }

    pub(super) fn from_fail(f: ActFail) -> Exec {
        let (status, reason) = classify(f.reason);
        let after = f.code.map(|c| Value::object([("os_code", Value::from(c))]));
        Exec { status, reason: Some(reason), after, freed: None }
    }
}

/// 실패 이유 → 상태. 거부(프로그램·권한·보호가 막음) / 건너뜀(대상 없음) / 실패(그 밖).
fn classify(r: &'static str) -> (ActionStatus, &'static str) {
    match r {
        reason::PROTECTED_TARGET
        | reason::TIMEOUT
        | reason::DIALOG_SUSPECTED
        | reason::NO_WINDOW
        | reason::ELEVATED_PROCESS
        | reason::ACCESS_DENIED
        | reason::NO_EXE_PATH
        | reason::BEFORE_UNREADABLE
        | reason::NOT_SUPPORTED
        | reason::FOREGROUND_WINDOW => (ActionStatus::Refused, r),
        reason::TARGET_GONE | reason::NOT_RUNNING => (ActionStatus::Skipped, r),
        _ => (ActionStatus::Failed, r),
    }
}

/// 실행 직전 판정의 증서를 각 인스턴스에 묶는다(R2c-T1). 다른 프로세스의 증서가 하나라도 있으면 전체 거부
/// (`PROTECTED_TARGET`) — 그 동작은 OS 를 부르지 않는다.
fn bind_all(cleared: Vec<(LiveInstance, Clearance)>) -> Result<(Vec<LiveInstance>, Vec<ClearedInstance>), ActFail> {
    let mut live = Vec::with_capacity(cleared.len());
    let mut targets = Vec::with_capacity(cleared.len());
    for (l, c) in cleared {
        targets.push(ClearedInstance::bind(l.inst.clone(), c)?);
        live.push(l);
    }
    Ok((live, targets))
}

/// 닫기 뒤: (실제로 끝난 인스턴스 수, 그 인스턴스들의 실행 직전 커밋 합). 끝난 인스턴스의 커밋을 하나도 모르면 `None`.
fn closed_commit(live: &[LiveInstance], os: &dyn ModeOs) -> (i64, Option<i64>) {
    let mut closed = 0i64;
    let mut freed: Option<i64> = None;
    for l in live.iter().filter(|l| !os.is_alive(l.inst.pid, l.inst.created)) {
        closed += 1;
        if let Some(c) = l.commit_bytes {
            freed = Some(freed.unwrap_or(0) + c);
        }
    }
    (closed, freed)
}

impl Engine {
    /// 동작 한 개 실행. 프로세스 대상은 실행 직전에 다시 판정하고(I7 두 번째) 그 판정의 증서가 묶인 대상만 동작
    /// 함수에 넘긴다(R2c-T1 — `os` 모듈 설명 "증서가 있어야 하는 동작").
    pub(super) fn run_action(
        &self,
        run_id: i64,
        t: ActionType,
        target: &str,
        before: &Value,
        req: &Requester,
        jinput: &JudgeInput,
        session: &mut dyn JudgeSession,
    ) -> Exec {
        match t {
            ActionType::CloseApp => {
                let Some(recorded) = plan::instances_from(before, "instances") else {
                    return Exec::from_fail(ActFail::new(reason::BAD_BEFORE_STATE));
                };
                let timeout = before
                    .get("close_timeout_ms")
                    .and_then(Value::as_i64)
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(DEFAULT_CLOSE_TIMEOUT_MS);
                let (live, targets) = match self.recheck(t, target, &recorded, jinput, session).and_then(bind_all) {
                    Ok(a) => a,
                    Err(f) => return Exec::from_fail(f),
                };
                match self.os.close_cleared(&targets, timeout) {
                    Ok(()) => {
                        // 확보량 = 실제로 끝난 인스턴스의 실행 직전 커밋 합(계획 때 합이 아니다 — 창 없는 같은 이름
                        // 인스턴스는 남을 수 있고, 계획 뒤 커밋이 바뀌었을 수 있다). 적용 전후 커밋(F-02.10)과는 다른 값이다.
                        let (closed, freed) = closed_commit(&live, self.os.as_ref());
                        Exec::done(
                            Some(Value::object([
                                ("closed", Value::from(closed)),
                                ("still_running", Value::from(live.len() as i64 - closed)),
                            ])),
                            freed,
                        )
                    }
                    Err(f) => Exec::from_fail(f),
                }
            }
            ActionType::ThrottleApp => {
                let Some(recorded) = plan::instances_from(before, "instances") else {
                    return Exec::from_fail(ActFail::new(reason::BAD_BEFORE_STATE));
                };
                let targets = match self.recheck(t, target, &recorded, jinput, session).and_then(bind_all) {
                    Ok((_, targets)) => targets,
                    Err(f) => return Exec::from_fail(f),
                };
                let mut ok = 0i64;
                let mut last_fail = None;
                for c in &targets {
                    match self.os.throttle_apply(c) {
                        Ok(()) => ok += 1,
                        Err(f) => last_fail = Some(f),
                    }
                }
                match (ok, last_fail) {
                    (0, Some(f)) => Exec::from_fail(f),
                    (_, f) => Exec::done(
                        Some(Value::object([
                            ("applied", Value::from(ok)),
                            ("not_applied", Value::from(i64::from(f.is_some()))),
                        ])),
                        None,
                    ),
                }
            }
            ActionType::SetPowerPlan => match self.os.set_scheme(target) {
                Ok(()) => Exec::done(None, None),
                Err(f) => Exec::from_fail(f),
            },
            ActionType::KeepAwake => match self.os.keep_awake(run_id, true) {
                Ok(()) => Exec::done(Some(Value::object([("held", Value::from(true))])), None),
                Err(f) => Exec::from_fail(f),
            },
            ActionType::PauseCloud => {
                let Some(recorded) = plan::instances_from(before, "clients") else {
                    return Exec::from_fail(ActFail::new(reason::BAD_BEFORE_STATE));
                };
                let targets = match self.recheck(t, target, &recorded, jinput, session).and_then(bind_all) {
                    Ok((_, targets)) => targets,
                    Err(f) => return Exec::from_fail(f),
                };
                let mut result = Ok(());
                for c in &targets {
                    if let Err(f) = self.os.cloud_stop_cleared(c, CLOUD_STOP_TIMEOUT_MS) {
                        result = Err(f);
                        break;
                    }
                }
                self.log_cloud(req, run_id, "stop_client", result.is_ok());
                match result {
                    Ok(()) => Exec::done(None, None),
                    Err(f) => Exec::from_fail(f),
                }
            }
            // 일괄 최적화 ① 은 작업 모드 계획에 들어오지 않는다(`plan::build` 가 만들지 않음). ① 의 실행은
            // `optimize_trim_run` 한 곳 — 거기도 실행 직전 재판정 → 증서 묶기 → `ModeOs::trim_cleared` 순서다(R2c-T2).
            ActionType::TrimWorkingSet => Exec::from_fail(ActFail::new(reason::NOT_SUPPORTED)),
        }
    }

    /// 실행 직전 두 번째 판정(새 스냅샷) — 그 사이 프로세스 트리·행동이 바뀌었을 수 있다(I7). 스냅샷은 이 적용의
    /// 판정 세션이 모은다.
    fn recheck(
        &self,
        t: ActionType,
        exe_name: &str,
        recorded: &[Instance],
        jinput: &JudgeInput,
        session: &mut dyn JudgeSession,
    ) -> Result<Vec<(LiveInstance, Clearance)>, ActFail> {
        plan::recheck(exe_name, recorded, plan::protect_action(t), self.os.as_ref(), session, jinput)
    }

    /// 동기화 앱 끄기·다시 켜기 기록(`cloud_event`). 기록 실패는 동작 결과를 바꾸지 않는다.
    pub(super) fn log_cloud(&self, req: &Requester, run_id: i64, event: &str, ok: bool) {
        // cloud_event 의 행위자는 user·auto 만(03 §4.5). 원격 요청은 mode_event(remote)가 남긴다.
        if !matches!(req.actor, Actor::User | Actor::Auto) {
            return;
        }
        let rec = EventRecord::new(
            EventKind::CloudEvent,
            if ok { Level::Info } else { Level::Warn },
            req.actor,
            crate::now_ms(),
        )
        .detail("event", event)
        .detail("result", if ok { "ok" } else { "refused" })
        .run(run_id);
        let _ = event_log::write(self.db().conn(), &rec);
    }
}
