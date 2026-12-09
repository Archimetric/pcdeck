//! 계획 만들기 — 미리보기(F-02.3, DB 에 쓰지 않음)와 적용(F-02.4, 먼저 기록)이 같은 함수를 쓴다.
//!
//! 순서(= `seq`, 되돌리기는 역순): 모드 항목(닫기·효율 모드, 저장 순서) → 전원 구성표 → 절전 방지 → 동기화 앱.
//! 각 동작의 `before_state_json` 은 되돌리기의 **유일한 근거**(I3)라 계획 때 읽어 둔다. 읽지 못하면 그 동작은
//! 실행하지 않는다(`refused`).

use super::clearance::Clearance;
use super::judge::{JudgeInput, JudgeOutcome, JudgeSession, JudgeSnapshot};
use super::os::{ActFail, Instance, ModeOs, ProcInfo, cloud_spec, CLOUD_CLIENTS};
use super::types::*;
use crate::json::{self, Object, Value};
use crate::protect::ProtectAction;

/// 계획된 동작 한 개.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedAction {
    pub seq: i64,
    pub action_type: ActionType,
    /// `mode_run_actions.target`: 실행 파일 이름 / 전원 구성표 GUID / 고정 이름
    pub target: String,
    /// `before_state_json` 이 될 객체
    pub before: Object,
    /// `pending`(실행할 것) · `refused`(계획 때 거부) · `skipped`(할 것이 없음)
    pub status: ActionStatus,
    pub reason: Option<&'static str>,
    /// 화면 표시 이름(모드 항목의 표시 이름 또는 실행 파일 이름)
    pub label: String,
    /// 닫기 대상의 커밋 합계(**예상** 확보량 — 미리보기 표시용. 실제 확보량은 실행 때 닫힌 인스턴스만 센다:
    /// `mode_run_actions.commit_freed_bytes`, `engine/act.rs`)
    pub commit_bytes: Option<i64>,
    /// 보호 근거(보호로 거부된 경우)
    pub protect_label: Option<&'static str>,
}

impl PlannedAction {
    pub fn before_json(&self) -> String {
        json::to_string(&Value::Object(self.before.clone()))
    }
}

/// 전원 항목의 판단(미리보기 문구용).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PowerNote {
    /// 모드에 전원 설정이 없다
    NotRequested,
    /// 이 PC 의 전원 구성표가 1개뿐이라 바꾸지 않는다(03 §0 하드 규칙 — 2개 이상일 때만)
    SinglePlanOnly,
    /// 모드의 구성표가 이 PC 에 없다
    UnknownScheme,
    /// 이미 그 구성표다
    AlreadyActive,
    /// 바꾼다
    Change { from: String, to: String },
    /// 구성표를 읽지 못했다
    ReadFailed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub preset_id: i64,
    pub preset_name: String,
    pub actions: Vec<PlannedAction>,
    pub power: PowerNote,
}

/// 미리보기·편집 화면에 그대로 두는 문구 (F-02.18 ①, F-02.9, R0 S-4 §3-2) — 원본 = 문구 표 `native_modes.rs`, 여기는 그 한국어.
pub const WARN_UNSAVED: &str = crate::i18n::table::native_modes::WARN_UNSAVED.ko;
pub const WARN_CLOUD: &str = crate::i18n::table::native_modes::WARN_CLOUD.ko;
pub const NOTE_RESTORE: &str = crate::i18n::table::native_modes::NOTE_RESTORE.ko;

impl Plan {
    fn pending(&self, t: ActionType) -> impl Iterator<Item = &PlannedAction> {
        self.actions.iter().filter(move |a| a.action_type == t && a.status == ActionStatus::Pending)
    }

    /// 닫을 프로그램 N
    pub fn close_count(&self) -> usize {
        self.pending(ActionType::CloseApp).count()
    }

    /// 효율 모드 M
    pub fn throttle_count(&self) -> usize {
        self.pending(ActionType::ThrottleApp).count()
    }

    pub fn keep_awake(&self) -> bool {
        self.pending(ActionType::KeepAwake).count() > 0
    }

    /// 끌 동기화 앱 이름
    pub fn cloud_targets(&self) -> Vec<&str> {
        self.pending(ActionType::PauseCloud).map(|a| a.target.as_str()).collect()
    }

    /// 예상 확보 커밋 = 닫을 프로그램들의 커밋 합(읽은 것만).
    pub fn expected_freed_commit(&self) -> i64 {
        self.pending(ActionType::CloseApp).filter_map(|a| a.commit_bytes).sum()
    }

    /// 실행할 동작이 하나라도 있는가
    pub fn has_work(&self) -> bool {
        self.actions.iter().any(|a| a.status == ActionStatus::Pending)
    }

    pub fn protected_count(&self) -> usize {
        self.actions.iter().filter(|a| a.reason == Some(reason::PROTECTED_TARGET)).count()
    }

    pub fn warnings(&self) -> Vec<&'static str> {
        let mut w = Vec::new();
        if self.close_count() > 0 {
            w.push(WARN_UNSAVED);
        }
        if !self.cloud_targets().is_empty() {
            w.push(WARN_CLOUD);
        }
        w
    }
}

/// 보호 근거 중 "판정을 못 했다" 는 약한 근거 — 읽을 수 없는 인스턴스가 낼 수 있다(`protect::ProtectReason::JudgementFailed`).
pub const LABEL_JUDGEMENT_FAILED: &str = "protected_judgement_failed";

/// 같은 이름의 인스턴스 전부를 판정. 하나라도 보호면 그 근거. pcdeck 자신은 판정자와 무관하게 보호
/// (시험 판정자가 실수로 통과시켜도 자신을 닫지 않게 — 이중 잠금).
///
/// **근거의 우선순위 (R2-T4b D3)**: 인스턴스마다 근거가 다를 수 있다 — 읽을 수 있는 인스턴스는 "이름 보호·행동·관계"
/// 같은 진짜 근거를, 읽을 수 없는 인스턴스(관리자·다른 사용자 소유)는 "판정 실패" 를 낸다. 진짜 근거가 하나라도 있으면
/// 순서와 무관하게 그것을 돌려준다(자기 자신 > 첫 진짜 근거 > 판정 실패). 첫 번째 것만 돌려주면 읽을 수 없는 인스턴스가
/// 앞에 있을 때 보호 프로그램이 권한 문제(`elevated_process`)로 거부돼 보였다.
pub fn judge_all(
    instances: &[&ProcInfo],
    action: ProtectAction,
    self_pid: u32,
    snap: &dyn JudgeSnapshot,
) -> Option<&'static str> {
    let mut weak: Option<&'static str> = None;
    let mut strong: Option<&'static str> = None;
    for p in instances {
        if p.pid == self_pid {
            return Some("protected_self");
        }
        if let JudgeOutcome::Protected(label) = snap.judge(p, action) {
            if label == LABEL_JUDGEMENT_FAILED {
                weak.get_or_insert(label);
            } else {
                strong.get_or_insert(label);
            }
        }
    }
    strong.or(weak)
}

/// 모드 저장 때 지금 실행 중인 인스턴스가 보호 중인 항목 (R2-T4b D2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveProtected {
    pub exe_name: String,
    /// 보호 근거 코드(`protect::ProtectReason::code`)
    pub label: &'static str,
}

/// 저장하려는 항목 중 **지금 실행 중인 인스턴스의 행동·관계가 보호**인 것을 찾는다. 이름 보호는 `validate::check` 가
/// 먼저 거른다 — 여기서는 이름으로는 모르는 보호(마이크·카메라 사용 중, 보호 프로그램의 자식·부모, 사용자 목록의
/// 같은 인스턴스)를 잡는다. 판정 방식은 계획(`build`)과 같다: 같은 이름의 모든 인스턴스, 동작 종류별 보호 동작
/// (`protect_action`), `judge_all` 의 근거 우선순위.
///
/// 저장 검사는 **조언**이고 최종 결정은 실행 때의 재판정(I7)이다. 그래서 두 가지는 막지 않고 통과시킨다 — 실행이 그대로
/// 거부하므로 안전은 달라지지 않는다.
/// - 지금 실행 중이 아닌 항목(보호가 될지 알 수 없다)
/// - 근거가 "판정 실패" 뿐인 경우(읽을 수 없는 인스턴스·재료 수집 실패 — 사용자가 고칠 수 있는 이유가 아니다), 그리고
///   프로세스 목록을 못 읽은 경우
/// `items` = (실행 파일 이름, 동작 종류). 같은 실행 파일은 한 번만 보고한다. 항목이 없으면 판정 재료를 모으지 않는다.
pub fn live_protection(
    items: &[(&str, ActionType)],
    os: &dyn ModeOs,
    judge: &mut dyn JudgeSession,
    input: &JudgeInput,
) -> Vec<LiveProtected> {
    if items.is_empty() {
        return Vec::new();
    }
    let Ok(procs) = os.processes() else { return Vec::new() };
    let self_pid = os.self_pid();
    let snap = judge.snapshot(input);
    let mut out: Vec<LiveProtected> = Vec::new();
    for (exe_name, action_type) in items {
        if out.iter().any(|o| o.exe_name.eq_ignore_ascii_case(exe_name)) {
            continue;
        }
        let found = matching(&procs, exe_name);
        if found.is_empty() {
            continue;
        }
        if let Some(label) = judge_all(&found, protect_action(*action_type), self_pid, snap.as_ref())
            && label != LABEL_JUDGEMENT_FAILED
        {
            out.push(LiveProtected { exe_name: (*exe_name).to_owned(), label });
        }
    }
    out
}

fn instance_value(i: &Instance) -> Value {
    let mut pairs = vec![("pid", Value::from(i.pid)), ("created", Value::from(i.created as i64))];
    if let Some(p) = &i.path {
        pairs.push(("path", Value::from(p.as_str())));
    }
    Value::object(pairs)
}

/// `before_state_json` 의 `instances`(또는 `clients`) 배열 → 인스턴스.
pub fn instances_from(before: &Value, key: &str) -> Option<Vec<Instance>> {
    let arr = before.get(key)?.as_array()?;
    arr.iter()
        .map(|v| {
            Some(Instance {
                pid: u32::try_from(v.get("pid")?.as_i64()?).ok()?,
                created: u64::try_from(v.get("created")?.as_i64()?).ok()?,
                path: v.get("path").and_then(Value::as_str).map(str::to_owned),
            })
        })
        .collect()
}

fn matching<'a>(procs: &'a [ProcInfo], exe_name: &str) -> Vec<&'a ProcInfo> {
    procs.iter().filter(|p| p.exe_name.eq_ignore_ascii_case(exe_name)).collect()
}

/// 모드 → 계획. OS 를 읽기만 한다(아무것도 바꾸지 않는다). 판정은 부르는 쪽의 세션으로 한다 — 적용은 같은 세션을
/// 실행 직전 재확인([`recheck`])에도 쓴다(`judge` 모듈의 세션 설명).
pub fn build(
    preset: &Preset,
    os: &dyn ModeOs,
    judge: &mut dyn JudgeSession,
    input: &JudgeInput,
) -> Result<Plan, ActFail> {
    let procs = os.processes()?;
    let self_pid = os.self_pid();
    // 판정 재료는 계획 한 번에 한 번 모은다(첫 번째 판정)
    let snap = judge.snapshot(input);
    let mut actions = Vec::new();
    let mut seq = 0i64;
    let mut next_seq = || {
        seq += 1;
        seq
    };

    for item in preset.items.iter().filter(|i| i.enabled) {
        let action_type = item.item_type.action_type();
        let action_kind = protect_action(action_type);
        let label = item.display_name.clone().unwrap_or_else(|| item.exe_name.clone());
        let found = matching(&procs, &item.exe_name);
        let mut before = Object::new();
        let mut planned = PlannedAction {
            seq: next_seq(),
            action_type,
            target: item.exe_name.clone(),
            before: Object::new(),
            status: ActionStatus::Pending,
            reason: None,
            label,
            commit_bytes: None,
            protect_label: None,
        };
        if action_type == ActionType::CloseApp {
            before.insert("restore_policy".into(), Value::from(item.restore_policy.as_str()));
            if let Some(a) = &item.custom_args {
                before.insert("custom_args".into(), Value::from(a.as_str()));
            }
            if let Some(p) = &item.exe_path {
                before.insert("exe_path".into(), Value::from(p.as_str()));
            }
            before.insert("close_timeout_ms".into(), Value::from(item.close_timeout_ms));
        }

        if found.is_empty() {
            planned.status = ActionStatus::Skipped;
            planned.reason = Some(reason::NOT_RUNNING);
            before.insert("instances".into(), Value::Array(Vec::new()));
            planned.before = before;
            actions.push(planned);
            continue;
        }
        let elevated = found.iter().any(|p| p.access_denied || p.created.is_none());
        let protected = judge_all(&found, action_kind, self_pid, snap.as_ref());
        // 열 수 없는(관리자·다른 사용자) 인스턴스 때문에 판정 실패**만** 난 것이면 더 정확한 이유(권한)로 적는다.
        // 이름·행동·관계 보호는 인스턴스 중 하나라도 있으면 그대로 PROTECTED_TARGET(`judge_all` 의 우선순위, D3).
        if let Some(label) = protected.filter(|l| !(elevated && *l == LABEL_JUDGEMENT_FAILED)) {
            planned.status = ActionStatus::Refused;
            planned.reason = Some(reason::PROTECTED_TARGET);
            planned.protect_label = Some(label);
            before.insert("instances".into(), Value::Array(Vec::new()));
            before.insert("protected".into(), Value::from(label));
            planned.before = before;
            actions.push(planned);
            continue;
        }
        if elevated {
            planned.status = ActionStatus::Refused;
            planned.reason = Some(if action_type == ActionType::CloseApp {
                reason::ELEVATED_PROCESS
            } else {
                reason::ACCESS_DENIED
            });
            before.insert("instances".into(), Value::Array(Vec::new()));
            planned.before = before;
            actions.push(planned);
            continue;
        }

        let instances: Vec<Instance> = found
            .iter()
            .filter_map(|p| {
                let created = p.created?;
                Some(Instance { pid: p.pid, created, path: os.exe_path(p.pid, created) })
            })
            .collect();
        match action_type {
            ActionType::CloseApp => {
                let commit: i64 = found.iter().filter_map(|p| p.commit_bytes).sum();
                planned.commit_bytes = Some(commit);
                before.insert("commit_bytes".into(), Value::from(commit));
                before.insert("instances".into(), Value::Array(instances.iter().map(instance_value).collect()));
            }
            _ => {
                let mut rows = Vec::with_capacity(instances.len());
                let mut fail = None;
                for inst in &instances {
                    match os.throttle_read(inst) {
                        Ok(st) => rows.push(Value::object([
                            ("pid", Value::from(inst.pid)),
                            ("created", Value::from(inst.created as i64)),
                            ("priority", Value::from(st.priority)),
                            ("eco_control", Value::from(st.eco_control)),
                            ("eco_state", Value::from(st.eco_state)),
                        ])),
                        Err(e) => {
                            fail = Some(e);
                            break;
                        }
                    }
                }
                if let Some(e) = fail {
                    planned.status = ActionStatus::Refused;
                    planned.reason = Some(match e.reason {
                        reason::ACCESS_DENIED | reason::TARGET_GONE => e.reason,
                        _ => reason::BEFORE_UNREADABLE,
                    });
                    rows.clear();
                }
                before.insert("instances".into(), Value::Array(rows));
            }
        }
        planned.before = before;
        actions.push(planned);
    }

    // 전원 구성표 (F-02.8) — 구성표가 2개 이상이고 모드의 구성표가 이 PC 에 있을 때만
    let power = match &preset.power_plan_guid {
        None => PowerNote::NotRequested,
        Some(want) => {
            let want = want.to_ascii_lowercase();
            match os.power_schemes() {
                Err(_) => PowerNote::ReadFailed,
                Ok(schemes) if schemes.len() < 2 => PowerNote::SinglePlanOnly,
                Ok(schemes) if !schemes.iter().any(|s| s.eq_ignore_ascii_case(&want)) => PowerNote::UnknownScheme,
                Ok(_) => match os.active_scheme() {
                    Err(_) => PowerNote::ReadFailed,
                    Ok(cur) if cur.eq_ignore_ascii_case(&want) => PowerNote::AlreadyActive,
                    Ok(cur) => {
                        actions.push(PlannedAction {
                            seq: next_seq(),
                            action_type: ActionType::SetPowerPlan,
                            target: want.clone(),
                            before: Object::from([("scheme".to_owned(), Value::from(cur.as_str()))]),
                            status: ActionStatus::Pending,
                            reason: None,
                            label: crate::i18n::table::resp_modes::PLAN_POWER.now().to_owned(),
                            commit_bytes: None,
                            protect_label: None,
                        });
                        PowerNote::Change { from: cur, to: want }
                    }
                },
            }
        }
    };

    // 절전 방지 (F-02.8 후반) — 모드가 active 인 동안 코어가 쥔다
    if preset.keep_awake {
        actions.push(PlannedAction {
            seq: next_seq(),
            action_type: ActionType::KeepAwake,
            target: "system_display".to_owned(),
            before: Object::from([("held".to_owned(), Value::from(false))]),
            status: ActionStatus::Pending,
            reason: None,
            label: crate::i18n::table::resp_modes::PLAN_AWAKE.now().to_owned(),
            commit_bytes: None,
            protect_label: None,
        });
    }

    // 동기화 앱 (F-02.9, 실험적)
    if preset.pause_cloud {
        for spec in CLOUD_CLIENTS {
            let found = matching(&procs, spec.exe_name);
            let mut planned = PlannedAction {
                seq: next_seq(),
                action_type: ActionType::PauseCloud,
                target: spec.exe_name.to_owned(),
                before: Object::new(),
                status: ActionStatus::Pending,
                reason: None,
                label: crate::i18n::table::resp_modes::PLAN_ONEDRIVE.now().to_owned(),
                commit_bytes: None,
                protect_label: None,
            };
            let mut clients = Vec::new();
            if found.is_empty() {
                planned.status = ActionStatus::Skipped;
                planned.reason = Some(reason::NOT_RUNNING);
            } else if let Some(label) = judge_all(&found, ProtectAction::Close, self_pid, snap.as_ref()) {
                planned.status = ActionStatus::Refused;
                planned.reason = Some(reason::PROTECTED_TARGET);
                planned.protect_label = Some(label);
            } else {
                for p in &found {
                    let path = p.created.and_then(|c| os.exe_path(p.pid, c).map(|path| (c, path)));
                    match path {
                        Some((created, path)) if cloud_spec(spec.exe_name).is_some() => {
                            clients.push(instance_value(&Instance { pid: p.pid, created, path: Some(path) }))
                        }
                        _ => {
                            // 다시 실행할 경로를 모르면 끄지 않는다(되돌릴 근거 없음)
                            planned.status = ActionStatus::Refused;
                            planned.reason = Some(reason::NO_EXE_PATH);
                            clients.clear();
                            break;
                        }
                    }
                }
            }
            planned.before.insert("clients".into(), Value::Array(clients));
            actions.push(planned);
        }
    }

    Ok(Plan { preset_id: preset.id, preset_name: preset.name.clone(), actions, power })
}

/// 동작 종류 → 보호 판정의 동작 (03 §3.3.1 용도별 차이). 동기화 앱 끄기는 닫기와 같다.
pub fn protect_action(t: ActionType) -> ProtectAction {
    match t {
        ActionType::ThrottleApp => ProtectAction::Throttle,
        ActionType::TrimWorkingSet => ProtectAction::TrimWorkingSet,
        _ => ProtectAction::Close,
    }
}

/// 실행 직전에 살아 있는 기록된 인스턴스 한 개 + 그 순간의 커밋 차지(읽지 못하면 `None`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveInstance {
    pub inst: Instance,
    pub commit_bytes: Option<i64>,
}

/// 실행 직전 재확인(I7 의 두 번째 판정 — **새 스냅샷** + 번호 재사용 확인). 반환: 아직 살아 있는 기록된 인스턴스
/// (+ 실행 직전 커밋 — 닫기 확보량 계산용) 와 **그 인스턴스의 증서**(R2c-T1 — 동작 함수는 이 증서가 묶인 대상만
/// 받는다, `clearance` 모듈 설명). 증서는 이 판정이 만든 것이고 부르는 쪽이 곧바로 동작에 넘긴다.
/// 같은 이름의 **새** 인스턴스도 판정에 넣는다 — 계획 뒤 보호 대상이 그 프로그램의 자식·부모가 됐을 수 있다.
/// 스냅샷은 적용의 판정 세션이 새로 모은다(운영 세션은 카메라 갈래만 짧게 다시 쓴다 — `judge` 모듈 설명).
pub fn recheck(
    exe_name: &str,
    recorded: &[Instance],
    action: ProtectAction,
    os: &dyn ModeOs,
    judge: &mut dyn JudgeSession,
    input: &JudgeInput,
) -> Result<Vec<(LiveInstance, Clearance)>, ActFail> {
    let snap = judge.snapshot(input);
    let procs = os.processes()?;
    let current = matching(&procs, exe_name);
    if judge_all(&current, action, os.self_pid(), snap.as_ref()).is_some() {
        return Err(ActFail::new(reason::PROTECTED_TARGET));
    }
    let mut alive = Vec::new();
    for r in recorded {
        let Some(now) = current.iter().find(|p| p.pid == r.pid && p.created == Some(r.created)) else { continue };
        // 같은 스냅샷의 판정 — 위에서 통과했으니 보통 증서가 나온다. 안 나오면(증서를 못 만드는 판정자) 보호.
        let Ok(c) = snap.clear(now, action) else { return Err(ActFail::new(reason::PROTECTED_TARGET)) };
        alive.push((LiveInstance { inst: r.clone(), commit_bytes: now.commit_bytes }, c));
    }
    if alive.is_empty() {
        return Err(ActFail::new(reason::TARGET_GONE));
    }
    Ok(alive)
}
