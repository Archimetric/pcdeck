//! 작업 연결 보호 판정 (AP-4 "어디서나", 03 §3.3.1 · F-02.2 · F-18.2 · F-18.10, R2-T1).
//!
//! 약속: 프로세스를 대상으로 하는 모든 동작(닫기·효율 모드·작업 집합 줄이기)은 [`ClearedTarget`] 을
//! 인자로 받는다. `ClearedTarget` 은 이 모듈의 [`judge`]/[`explain`] 만 만들 수 있다(필드가 비공개).
//! 그래서 판정을 거치지 않은 동작 코드는 컴파일되지 않는다. 판정 재료가 모자라면 언제나 **보호**
//! (fail-closed, 03 §3.3.1 마지막 행 "기본 거부").
//!
//! # 쓰는 법 (R2-T2 엔진·R2c 일괄 최적화)
//!
//! ```ignore
//! let ctx = ProtectionContext::capture(&CaptureOptions { user_list_json: Some(setting), ..Default::default() });
//! let who = ctx.identity(pid)?;                 // PID + 이름 + 생성 시각 (고를 때 저장해 둔다)
//! match protect::judge(&who, ProtectAction::Close, &ctx) {
//!     Verdict::Cleared(t) => close_app(t),      // 동작 함수는 ClearedTarget 만 받는다
//!     Verdict::Protected(r) => refuse(r.code()),// 기록: PROTECTED_TARGET + r.code()
//! }
//! ```
//! 03 IF-06 I7: 고를 때 한 번, **실행 직전에 새 `capture` 로 한 번 더** 판정한다(그 사이 트리가 바뀜).
//! 화면 문구가 필요하면 [`explain`] 이 [`ProtectDetail::message`] 를 준다.
//!
//! # 구성
//!
//! | 파일 | 내용 | OS 호출 |
//! |---|---|---|
//! | [`table`] | §3.3.1 ⓐ 이름·F-02.2 시스템 이름 상수 (유일한 코드 사본) | 없음 |
//! | [`tree`] | 프로세스 트리(PID·부모·생성 시각) | Toolhelp, `OpenProcess`(조회 전용), `GetProcessTimes` |
//! | [`behavior`] | ⓑ 갈래 결과 값(`Ok`/`Unavailable`/`Failed`) | 없음 |
//! | [`audio`] | 오디오 캡처·재생 세션 | WASAPI(`IMMDeviceEnumerator`·`IAudioSessionManager2`) |
//! | [`camera`] | 카메라 스트리밍 중 | Media Foundation 센서 활동 모니터(동적 적재) |
//! | [`user_list`] | `protected_extra_json` 읽기 | 없음 |
//! | [`capture`] | 위 재료를 모아 [`ProtectionContext`] 로 | 전용 스레드 2개(시간 상한) |
//! | `judge` | 판정 본체 (순수 함수) | 없음 |
//! | [`static_judge`] | **실행 중이 아닌 대상**(시작 항목·예약 작업)의 정적 판정 `judge_static`(ⓐ 이름·pcdeck 자신만, R12 M-5) + 명령줄·바로 가기 후보 | `CommandLineToArgvW`(나누기만) |
//!
//! 이 모듈은 **판정만** 한다 — 프로세스를 닫거나 줄이는 호출이 없다.
//!
//! # 용도별 차이 (03 §3.3.1)
//!
//! | 갈래 | Close | Throttle | TrimWorkingSet | RemoteRequest |
//! |---|---|---|---|---|
//! | 시스템·pcdeck·트리거·ⓐ·사용자 이름 | 보호 | 보호 | 보호 | 보호 |
//! | ⓑ 카메라·오디오 캡처 | 보호 | 보호 | 보호 | 보호 |
//! | ⓑ 소리 재생 | - | - | 보호 | 보호 |
//! | 자식·부모 관계 | 보호 | 보호 | 보호(03: ①에서도 부모 제외) | 보호 |
//!
//! `RemoteRequest` 는 원격 요청 경로라 가장 넓게(① 전용 갈래까지) 본다.

pub mod audio;
pub mod behavior;
pub mod camera;
pub mod capture;
mod judge;
pub mod static_judge;
pub mod table;
pub mod tree;
pub mod user_list;

pub use behavior::{BehaviorReport, Probe};
pub use capture::{CameraReading, CameraReuse, CaptureOptions, CaptureStats, FaultInjection};
pub use static_judge::{StaticReason, StaticVerdict, command_line_candidates, judge_static, judge_static_with, shortcut_candidates};
pub use table::NameCategory;
pub use tree::{ProcNode, ProcessTree};

/// 03 §5.1 에러 코드 — 보호 대상을 동작에 넣으면 이 코드로 거부한다. 세부 이유는 [`ProtectReason::code`].
pub const ERROR_CODE: &str = "PROTECTED_TARGET";

/// 판정 대상 프로세스. 이름은 대소문자 무시 비교(03 §3.3.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessIdentity {
    pub pid: u32,
    /// 실행 파일 이름 (예: `node.exe`). 경로가 아니다.
    pub exe_name: String,
    /// 참고용. 판정은 스냅샷의 검증된 부모 연결을 쓴다.
    pub parent_pid: Option<u32>,
    /// 생성 시각(FILETIME, 100ns). **PID 재사용을 가리는 열쇠** — 고를 때의 값을 그대로 넘긴다.
    /// `None` 이면 판정 실패(보호). [`ProtectionContext::identity`] 가 채워 준다.
    pub created_filetime: Option<u64>,
}

/// 하려는 동작.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtectAction {
    /// 작업 모드·일괄 최적화 ② 의 정상 종료 요청
    Close,
    /// 작업 모드의 효율 모드(EcoQoS·낮은 우선순위)
    Throttle,
    /// 일괄 최적화 ① (F-18)
    TrimWorkingSet,
    /// 원격 요청으로 들어온 동작 (F-12.3·F-19) — 가장 넓게 본다
    RemoteRequest,
}

impl ProtectAction {
    /// "소리를 내는 중" 갈래가 걸리는가 (03: ① 에서만 — 원격은 넓게).
    pub fn includes_playback(self) -> bool {
        matches!(self, ProtectAction::TrimWorkingSet | ProtectAction::RemoteRequest)
    }
}

/// 판정 근거 (03 §3.3.1 의 갈래 + F-02.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtectReason {
    /// ⓐ 내장 이름 목록
    BuiltinName,
    /// 사용자가 더한 이름 (`protected_extra_json`)
    UserName,
    /// ⓑ 카메라 사용 중 (마이크는 오디오 캡처 세션으로 잡힌다 — `AudioCapture`)
    MicOrCamera,
    /// ⓑ 오디오 녹음·캡처 중 (마이크 포함)
    AudioCapture,
    /// ⓑ 소리를 내는 중 (①·원격에서만)
    AudioPlayback,
    /// 관계: 보호 대상의 자식
    ChildOfProtected,
    /// 관계: 보호 대상을 자식으로 품은 부모
    ParentOfProtected,
    /// 판정 실패 → 보호 쪽
    JudgementFailed,
    /// R1 자리 — 더 이상 돌려주지 않는다(호환용으로 남김)
    NotYetImplemented,
    /// F-02.2 시스템·보안 프로그램
    SystemProcess,
    /// F-02.2 pcdeck 자신(과 그 자식·부모)
    SelfProcess,
    /// F-02.2 해당 모드의 트리거 프로그램
    TriggerProgram,
}

impl ProtectReason {
    /// 기록용 코드 (`mode_run_actions.reason`·`event_log` — 영어 소문자, 값이 바뀌지 않는다).
    pub fn code(self) -> &'static str {
        match self {
            ProtectReason::BuiltinName => "protected_builtin_name",
            ProtectReason::UserName => "protected_user_name",
            ProtectReason::MicOrCamera => "protected_camera_in_use",
            ProtectReason::AudioCapture => "protected_audio_capture",
            ProtectReason::AudioPlayback => "protected_audio_playback",
            ProtectReason::ChildOfProtected => "protected_child",
            ProtectReason::ParentOfProtected => "protected_parent",
            ProtectReason::JudgementFailed | ProtectReason::NotYetImplemented => "protected_judgement_failed",
            ProtectReason::SystemProcess => "protected_system",
            ProtectReason::SelfProcess => "protected_self",
            ProtectReason::TriggerProgram => "protected_trigger",
        }
    }
}

/// 보호 이유의 자세한 내용 — 화면 문구와 기록에 쓴다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtectDetail {
    pub reason: ProtectReason,
    /// ⓐ 범주 (대상 자신 또는 관계 상대가 ⓐ 이름일 때)
    pub category: Option<NameCategory>,
    /// 관계 보호일 때 상대 프로세스 (PID, 실행 파일 이름)
    pub via: Option<(u32, String)>,
    /// 판정 실패일 때 기록용 설명 (경로·사용자 값 없음)
    pub note: Option<String>,
}

impl ProtectDetail {
    fn new(reason: ProtectReason) -> ProtectDetail {
        ProtectDetail { reason, category: None, via: None, note: None }
    }

    fn failed(note: &str) -> ProtectDetail {
        ProtectDetail { note: Some(note.to_owned()), ..ProtectDetail::new(ProtectReason::JudgementFailed) }
    }

    fn related(reason: ProtectReason, category: Option<NameCategory>, pid: u32, name: String) -> ProtectDetail {
        ProtectDetail { category, via: Some((pid, name)), ..ProtectDetail::new(reason) }
    }

    /// 화면용 쉬운 말 (03 §3.3.1 브라우저 주의: 조용히 빠지지 않고 이유를 보인다) — 지금 언어.
    pub fn message(&self) -> String {
        self.message_in(crate::i18n::current())
    }

    /// 화면용 쉬운 말 — 그 언어로(문구 표 `resp_protect.rs`·`native_optimize.rs`).
    pub fn message_in(&self, lang: crate::i18n::Lang) -> String {
        use crate::i18n::render;
        use crate::i18n::table::{native_optimize as n, resp_protect as p};
        let via = self.via.as_ref().map(|(_, n)| n.as_str()).unwrap_or(p::VIA_DEFAULT.get(lang));
        let via_label = match self.category {
            Some(c) => format!("{via}({})", c.label_in(lang)),
            None => via.to_owned(),
        };
        match self.reason {
            ProtectReason::BuiltinName => {
                let label = self.category.map_or(p::LABEL_DEFAULT.get(lang), |c| c.label_in(lang));
                render(p::MSG_BUILTIN.get(lang), &[("label", label)])
            }
            ProtectReason::UserName => n::P_USER_NAME.get(lang).to_owned(),
            ProtectReason::MicOrCamera | ProtectReason::AudioCapture => n::P_MEETING.get(lang).to_owned(),
            ProtectReason::AudioPlayback => n::P_PLAYBACK.get(lang).to_owned(),
            ProtectReason::ChildOfProtected => render(p::MSG_CHILD.get(lang), &[("via", &via_label)]),
            ProtectReason::ParentOfProtected => render(p::MSG_PARENT.get(lang), &[("via", &via_label)]),
            ProtectReason::JudgementFailed | ProtectReason::NotYetImplemented => n::P_OTHER.get(lang).to_owned(),
            ProtectReason::SystemProcess => n::P_SYSTEM.get(lang).to_owned(),
            ProtectReason::SelfProcess => n::P_SELF.get(lang).to_owned(),
            ProtectReason::TriggerProgram => p::MSG_TRIGGER.get(lang).to_owned(),
        }
    }
}

/// 판정에 쓰는 이 시점의 프로세스 관계·행동 정보. [`ProtectionContext::capture`] 가 채운다.
/// `Default` 는 재료가 하나도 없는 상태라 모든 판정이 보호(판정 실패)가 된다.
#[derive(Clone, Debug, Default)]
pub struct ProtectionContext {
    /// (pid, 부모 pid) 목록 — R1 호환용 사본. **판정에는 쓰지 않는다**(생성 시각 검증이 없으므로).
    pub parent_of: Vec<(u32, u32)>,
    /// 사용자가 더한 보호 이름 (`protected_extra_json`)
    pub user_names: Vec<String>,
    /// `protected_extra_json` 을 읽지 못한 이유 — 있으면 모든 판정이 보호
    pub user_list_error: Option<String>,
    /// 프로세스 트리 — `None`(못 읽음)이면 모든 판정이 보호
    pub tree: Option<ProcessTree>,
    /// ⓑ 행동 판정
    pub behavior: BehaviorReport,
    /// pcdeck 자신의 PID
    pub self_pid: Option<u32>,
    /// 이 모드의 트리거 프로그램 이름 (F-02.2)
    pub trigger_names: Vec<String>,
    /// 카메라 판정에 성공했으면 그 결과 — 다음 capture 에 [`CameraReuse`] 로 넘겨 다시 쓸 수 있다(`capture` 모듈 설명).
    /// 실패·불가면 `None`(넘길 수 없다 — 다음 capture 가 새로 잰다).
    pub camera_reading: Option<CameraReading>,
    /// 모으는 데 든 시간 (측정용)
    pub stats: CaptureStats,
}

/// F-18.10·F-19.2 에 쓰는 요약.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProtectionSummary {
    /// ⓐ 화상회의·녹화 범주 프로그램이 실행 중 (F-18.10)
    pub meeting_or_recording_running: bool,
    /// ⓐ 이름 프로그램이 하나라도 실행 중 (F-19.2 `protected_running`)
    pub work_link_running: bool,
    /// ⓑ 카메라·오디오 캡처 중인 프로세스가 있음
    pub behavior_active: bool,
    /// 이 PC 에서 불가능한 ⓑ 갈래 (`camera`·`audio_capture`·`audio_playback`)
    pub behavior_unavailable: Vec<&'static str>,
    /// 이번에 판정에 실패한 ⓑ 갈래
    pub behavior_failed: Vec<&'static str>,
    /// 프로세스 트리를 못 읽음
    pub snapshot_failed: bool,
}

impl ProtectionSummary {
    /// F-18.10: ① 버튼에 경고를 보이고 한 번 더 확인을 받아야 하는가.
    /// 회의·녹화 범주 실행 중 / 카메라·캡처 중 / 그 판정을 못 함(불가·실패·스냅샷 없음).
    pub fn trim_needs_warning(&self) -> bool {
        let capture_branch_problem = |v: &Vec<&'static str>| v.iter().any(|b| *b == "camera" || *b == "audio_capture");
        self.meeting_or_recording_running
            || self.behavior_active
            || capture_branch_problem(&self.behavior_unavailable)
            || capture_branch_problem(&self.behavior_failed)
            || self.snapshot_failed
    }

    /// F-19.2 `state_request.protected_running` — 보호 대상이 돌고 있거나 판정을 못 하면 참.
    pub fn protected_running(&self) -> bool {
        self.work_link_running || self.trim_needs_warning()
    }
}

impl ProtectionContext {
    /// 스냅샷에서 그 PID 의 판정용 신원(이름·부모·생성 시각). 없으면 `None`.
    pub fn identity(&self, pid: u32) -> Option<ProcessIdentity> {
        let n = self.tree.as_ref()?.get(pid)?;
        Some(ProcessIdentity { pid, exe_name: n.exe_name.clone(), parent_pid: Some(n.ppid), created_filetime: n.created })
    }

    /// 스냅샷의 모든 프로세스를 `action` 으로 판정한다 (미리보기·제안 목록용 — 보호는 결과에서 빠진다).
    pub fn judge_all(&self, action: ProtectAction) -> Vec<(ProcessIdentity, Result<(), ProtectDetail>)> {
        let Some(tree) = self.tree.as_ref() else { return Vec::new() };
        tree.nodes()
            .filter_map(|n| self.identity(n.pid))
            .map(|id| {
                let r = judge::decide(&id, action, self);
                (id, r)
            })
            .collect()
    }

    /// F-18.10·F-19.2 요약.
    pub fn summary(&self) -> ProtectionSummary {
        let mut s = ProtectionSummary {
            behavior_unavailable: self.behavior.unavailable_branches(),
            behavior_failed: self.behavior.failed_branches(),
            snapshot_failed: self.tree.is_none(),
            ..ProtectionSummary::default()
        };
        if let Some(tree) = &self.tree {
            for n in tree.nodes() {
                if let Some(c) = table::work_link_category(&n.exe_name) {
                    s.work_link_running = true;
                    s.meeting_or_recording_running |= c.is_meeting_or_recording();
                }
            }
            for p in [&self.behavior.camera, &self.behavior.audio_capture] {
                if let Some(set) = p.pids() {
                    s.behavior_active |= set.iter().any(|pid| tree.get(*pid).is_some());
                }
            }
        }
        s
    }
}

/// 판정을 통과한 대상. 프로세스 동작 함수는 이것만 받는다.
#[derive(Debug)]
pub struct ClearedTarget {
    identity: ProcessIdentity,
    action: ProtectAction,
}

impl ClearedTarget {
    pub fn identity(&self) -> &ProcessIdentity {
        &self.identity
    }

    pub fn action(&self) -> ProtectAction {
        self.action
    }
}

#[derive(Debug)]
pub enum Verdict {
    Cleared(ClearedTarget),
    Protected(ProtectReason),
}

/// 판정 결과 + 보호 이유의 자세한 내용.
#[derive(Debug)]
pub enum Judgement {
    Cleared(ClearedTarget),
    Protected(ProtectDetail),
}

/// 보호 목록 판정 (03 §3.3.1). 재료가 모자라면 `Protected(JudgementFailed)`.
pub fn judge(target: &ProcessIdentity, action: ProtectAction, ctx: &ProtectionContext) -> Verdict {
    match explain(target, action, ctx) {
        Judgement::Cleared(t) => Verdict::Cleared(t),
        Judgement::Protected(d) => Verdict::Protected(d.reason),
    }
}

/// [`judge`] 와 같고, 보호면 화면 문구·기록용 세부를 함께 준다.
pub fn explain(target: &ProcessIdentity, action: ProtectAction, ctx: &ProtectionContext) -> Judgement {
    match judge::decide(target, action, ctx) {
        Ok(()) => Judgement::Cleared(ClearedTarget { identity: target.clone(), action }),
        Err(d) => Judgement::Protected(d),
    }
}
