//! 보호 판정 접점 — 엔진은 [`TargetJudge`] 로만 묻는다. 운영 경로는 [`ProtectJudge`] =
//! `protect::ProtectionContext::capture` + `protect::judge` (R2-T1). 시험은 판정자를 주입한다.
//!
//! 엔진의 약속 (I7): 프로세스 대상 동작은 **계획 때 한 번, 실행 직전 한 번** 새 스냅샷으로 판정한다. 대상 실행
//! 파일의 인스턴스 중 **하나라도** 보호면 그 동작 전체를 거부한다(`PROTECTED_TARGET`) — 예: 마이크를 쓰는 탭이
//! 있는 브라우저의 본체를 닫으면 그 탭도 끝나기 때문이다.
//!
//! # 한 적용 안의 판정 세션 (R2-T2b, R2-T3c)
//!
//! 적용 한 번(run)은 [`TargetJudge::session`] 하나로 계획 판정과 동작마다의 재판정을 한다. 기본 세션은 매번
//! [`TargetJudge::snapshot`] 그대로다. 운영 세션([`ProtectJudge`])은 판정 재료 중 **카메라 갈래만** 앞선
//! 결과를 [`CAMERA_REUSE_MAX`] 안에서 다시 쓰고, 프로세스 트리·오디오 캡처/재생·사용자 목록·트리거는 매번 새로
//! 읽는다. 카메라 갈래는 보고를 기다리느라(첫 보고 + 100 ms, 보고가 없으면 최대 1초) 판정 비용의 대부분이다.
//!
//! 다시 쓰기는 `protect` 의 정식 선택지(`CaptureOptions::reuse_camera` = 앞선 결과 [`CameraReading`] + 상한)로 한다
//! (R2-T3c — 그 전에는 시험용 강제 실패 스위치로 카메라 갈래를 건너뛰고 값을 바꿔 넣었다). 안전 근거·남는 틈은
//! `protect::capture` 머리말 "카메라 결과 다시 쓰기" 가 원본이다. 요약:
//! - 다시 쓰는 것은 **판정에 성공한(`Probe::Ok`) 결과뿐**이다(`CameraReading` 은 성공한 결과로만 만들어진다). 실패·불가
//!   결과는 넘길 길이 없으므로 다음 판정이 새로 잰다 — 판정 실패 = 보호 원칙은 그대로다.
//! - 카메라를 쓰던 프로세스의 번호는 다음 판정의 **새 트리**로 대상·자식·부모 관계를 다시 따진다. 그 사이 끝나서
//!   번호가 재사용됐다면 더 넓게 보호될 뿐이다(덜 보호되는 방향이 아니다).
//! - 남는 틈: 재사용 시간 안에 **새로** 카메라를 켠 프로세스는 카메라 갈래로는 잡히지 않는다. 같은 시점에 마이크를
//!   열면 오디오 캡처 갈래(매번 새로 읽음)가, 알려진 회의·녹화 프로그램이면 이름 갈래가 잡는다. 카메라만 켜는 이름
//!   모를 프로그램이 몇 초 안에 시작하는 경우만 남는다 — 실행 직전 판정과 실제 `WM_CLOSE` 사이에도 원래 같은
//!   크기의 틈이 있고(닫기 대기는 최대 8초), 시간 상한이 그 틈을 몇 초로 묶는다.
//!
//! # 증서 (R2c-T1)
//!
//! 판정은 두 가지 답을 한다.
//! - [`JudgeSnapshot::judge`] → [`JudgeOutcome`] (통과·보호 근거) — **계획 때**(I7 첫 번째)·저장 때 검사·미리보기용.
//!   이 답으로는 아무 동작도 할 수 없다.
//! - [`JudgeSnapshot::clear`] → [`Clearance`] 증서 — **실행 직전**(I7 두 번째, `plan::recheck`)에만 부른다. 그
//!   증서가 곧바로 그 인스턴스에 묶여(`ClearedInstance::bind` — 번호·생성 시각이 다르면 `PROTECTED_TARGET`) 동작
//!   함수(`ModeOs::close_cleared`·`throttle_apply`·`cloud_stop_cleared`, R2c 의 작업 집합 줄이기 자리)에 들어간다.
//!   동작 함수는 증서 없이 부를 수 없다(`clearance` 모듈 설명).
//!
//! 증서를 만드는 길은 둘뿐이다.
//! 1. 운영 판정자 [`ProtectJudge`] — `protect::judge` 의 `ClearedTarget` 을 `Clearance::from_cleared` 로 바꾼다.
//! 2. 주입 판정자(시험) — `clear` 를 직접 구현하지 않은 판정자는 기본 구현을 쓴다. 기본 구현은 `judge` 가 통과일 때
//!    cargo 기능 `fake-judge` 가 켜진 빌드에서만 시험 증서를 만들고, 그 밖의 빌드에서는 **언제나 거부**한다(판정
//!    실패 = 보호). 그래서 운영 빌드에서 증서를 만드는 판정자는 `ProtectJudge` 하나뿐이다.
//!
//! 카메라 재사용([`CAMERA_REUSE_MAX`])·잠금 밖 판정·토큰 소모 시점은 R2 그대로다 — 증서는 이미 하던 실행 직전
//! 판정의 결과를 버리지 않고 동작까지 들고 가는 것일 뿐 판정 횟수·재료를 바꾸지 않는다.

use super::clearance::Clearance;
use super::os::ProcInfo;
use crate::protect::{
    self, CameraReading, CameraReuse, CaptureOptions, ProcessIdentity, ProtectAction, ProtectionContext,
    ProtectionSummary, Verdict, table, user_list,
};
use std::time::Duration;
#[cfg(test)]
use std::time::Instant;

/// 한 적용 안에서 카메라 판정 결과를 다시 쓸 수 있는 최대 시간(판정을 시작한 시각부터).
pub const CAMERA_REUSE_MAX: Duration = Duration::from_secs(3);

/// 판정 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JudgeOutcome {
    Cleared,
    /// 보호 — 근거 코드(`protect::ProtectReason::code`, 짧은 영문 식별자)
    Protected(&'static str),
}

/// 판정 재료를 모을 때 넘기는 것.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JudgeInput {
    /// 설정 `protected_extra_json` 원문(없으면 `None` = `[]`). 깨져 있으면 판정자가 모두 보호로 다룬다.
    pub user_list_json: Option<String>,
    /// 이 모드의 트리거 프로그램 이름(F-02.2 — 대상이 될 수 없다)
    pub trigger_names: Vec<String>,
}

/// 한 시점의 판정 재료.
pub trait JudgeSnapshot {
    fn judge(&self, target: &ProcInfo, action: ProtectAction) -> JudgeOutcome;

    /// 실행 직전 판정 — 통과면 증서, 보호면 근거 코드. 기본 구현은 모듈 설명 "증서" 2번(운영 빌드에서는 언제나 거부).
    fn clear(&self, target: &ProcInfo, action: ProtectAction) -> Result<Clearance, &'static str> {
        match self.judge(target, action) {
            JudgeOutcome::Protected(label) => Err(label),
            JudgeOutcome::Cleared => injected_judge_clearance(target, action),
        }
    }

    /// F-18.10 요약(회의·녹화 이름 실행 중·행동 보호 프로세스 있음·판정 실패) — 일괄 최적화 ① 의 경고 판단에 쓴다
    /// (R2c-T2). `None` = 요약을 모름 → 경고(판정 실패 = 경고 쪽). 기본 구현은 `None`.
    fn summary(&self) -> Option<ProtectionSummary> {
        None
    }
}

// 주입 판정자의 "통과" → 시험 증서(기능 `fake-judge` 빌드에서만).
#[cfg(feature = "fake-judge")]
use super::clearance::fake_judge::fake_judge_from_outcome as injected_judge_clearance;

/// 운영 빌드: 주입 판정자는 증서를 만들 수 없다 — 판정 실패(보호).
#[cfg(not(feature = "fake-judge"))]
fn injected_judge_clearance(_: &ProcInfo, _: ProtectAction) -> Result<Clearance, &'static str> {
    Err(protect::ProtectReason::JudgementFailed.code())
}

/// 한 적용(run) 안에서 쓰는 판정 — 부를 때마다 판정 재료를 새로 모은다(어느 갈래를 다시 쓸지는 구현이 정하되,
/// 실패한 재료를 다시 쓰지 않는다).
pub trait JudgeSession {
    fn snapshot(&mut self, input: &JudgeInput) -> Box<dyn JudgeSnapshot>;
}

/// 엔진이 판정에 쓰는 것.
pub trait TargetJudge: Send + Sync {
    /// 지금 PC 의 판정 재료를 모은다(실패한 재료는 보호 쪽 — 판정자 책임).
    fn snapshot(&self, input: &JudgeInput) -> Box<dyn JudgeSnapshot>;

    /// 적용 한 번 동안 쓰는 판정 세션. 기본 = 매번 [`TargetJudge::snapshot`].
    fn session(&self) -> Box<dyn JudgeSession + '_> {
        Box::new(FreshSession(self))
    }

    /// 모드 저장 때의 **이름** 판정(AC-09). 보호면 근거 코드. 지금 실행 중인 인스턴스의 행동·관계 보호는 저장 때
    /// 엔진이 [`TargetJudge::session`] 으로 따로 판정하고(`plan::live_protection`), 실행 때 다시 판정한다(I7).
    fn name_protected(&self, exe_name: &str, input: &JudgeInput) -> Option<&'static str>;
}

/// 기본 세션 — 매번 판정자의 새 스냅샷.
struct FreshSession<'a, J: ?Sized>(&'a J);

impl<J: TargetJudge + ?Sized> JudgeSession for FreshSession<'_, J> {
    fn snapshot(&mut self, input: &JudgeInput) -> Box<dyn JudgeSnapshot> {
        self.0.snapshot(input)
    }
}

/// 운영 판정자 — `protect` 를 그대로 부른다.
#[derive(Clone, Copy, Debug, Default)]
pub struct ProtectJudge;

struct ProtectSnapshot(ProtectionContext);

fn identity_of(target: &ProcInfo) -> ProcessIdentity {
    ProcessIdentity {
        pid: target.pid,
        exe_name: target.exe_name.clone(),
        parent_pid: Some(target.ppid),
        created_filetime: target.created,
    }
}

impl JudgeSnapshot for ProtectSnapshot {
    fn judge(&self, target: &ProcInfo, action: ProtectAction) -> JudgeOutcome {
        match protect::judge(&identity_of(target), action, &self.0) {
            Verdict::Cleared(_) => JudgeOutcome::Cleared,
            Verdict::Protected(r) => JudgeOutcome::Protected(r.code()),
        }
    }

    /// 운영 증서 — `protect` 의 `ClearedTarget` 을 그대로 `Clearance` 로 바꾼다(버리지 않는다).
    fn clear(&self, target: &ProcInfo, action: ProtectAction) -> Result<Clearance, &'static str> {
        match protect::judge(&identity_of(target), action, &self.0) {
            Verdict::Cleared(t) => Clearance::from_cleared(t).ok_or(protect::ProtectReason::JudgementFailed.code()),
            Verdict::Protected(r) => Err(r.code()),
        }
    }

    fn summary(&self) -> Option<ProtectionSummary> {
        Some(self.0.summary())
    }
}

fn capture_options(input: &JudgeInput) -> CaptureOptions {
    CaptureOptions {
        trigger_names: input.trigger_names.clone(),
        user_list_json: input.user_list_json.clone(),
        ..CaptureOptions::default()
    }
}

/// 운영 세션 — 카메라 갈래만 [`CAMERA_REUSE_MAX`] 안에서 다시 쓴다(모듈 설명). 재사용 규칙(성공한 결과만, 원래 판정
/// 시각부터 상한, 시각이 거꾸로면 안 씀)은 `protect` 의 정식 선택지 [`CameraReuse`] 가 지킨다.
struct ProtectSession {
    /// 앞선 판정의 카메라 결과 — 판정에 성공했을 때만 있다
    camera: Option<CameraReading>,
}

impl JudgeSession for ProtectSession {
    fn snapshot(&mut self, input: &JudgeInput) -> Box<dyn JudgeSnapshot> {
        let opts = CaptureOptions {
            reuse_camera: self.camera.clone().map(|reading| CameraReuse { reading, max_age: CAMERA_REUSE_MAX }),
            ..capture_options(input)
        };
        let ctx = ProtectionContext::capture(&opts);
        // 다시 쓴 결과면 원래 시각 그대로, 새로 쟀으면 새 결과, 실패면 None(다음 판정이 새로 잰다)
        self.camera = ctx.camera_reading.clone();
        Box::new(ProtectSnapshot(ctx))
    }
}

impl TargetJudge for ProtectJudge {
    fn snapshot(&self, input: &JudgeInput) -> Box<dyn JudgeSnapshot> {
        Box::new(ProtectSnapshot(ProtectionContext::capture(&capture_options(input))))
    }

    fn session(&self) -> Box<dyn JudgeSession + '_> {
        Box::new(ProtectSession { camera: None })
    }

    fn name_protected(&self, exe_name: &str, input: &JudgeInput) -> Option<&'static str> {
        if exe_name.eq_ignore_ascii_case("pcdeck.exe") {
            return Some(protect::ProtectReason::SelfProcess.code());
        }
        if table::is_system_name(exe_name) {
            return Some(protect::ProtectReason::SystemProcess.code());
        }
        if table::work_link_category(exe_name).is_some() {
            return Some(protect::ProtectReason::BuiltinName.code());
        }
        let n = table::normalize(exe_name);
        if input.trigger_names.iter().any(|t| table::normalize(t) == n) {
            return Some(protect::ProtectReason::TriggerProgram.code());
        }
        match input.user_list_json.as_deref().map(user_list::parse) {
            None => None,
            Some(Ok(names)) if names.iter().any(|u| table::normalize(u) == n) => {
                Some(protect::ProtectReason::UserName.code())
            }
            Some(Ok(_)) => None,
            Some(Err(_)) => Some(protect::ProtectReason::JudgementFailed.code()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 운영 세션은 앞선 판정의 카메라 결과(성공했을 때만)를 다음 판정에 넘긴다 — 다시 쓴 결과는 원래 판정 시각을
    /// 그대로 가진다(재사용 규칙 자체의 시험은 `protect::capture` 쪽). 이 PC 에서 카메라 판정이 불가·실패면 넘길 것이
    /// 없다(그것도 약속대로) — 그 경우는 "넘기지 않음"만 확인한다.
    #[test]
    fn production_session_hands_the_camera_reading_to_the_next_capture() {
        let mut s = ProtectSession { camera: None };
        let _ = s.snapshot(&JudgeInput::default());
        let first = s.camera.clone();
        let _ = s.snapshot(&JudgeInput::default());
        match first {
            Some(r) if r.usable_at(Instant::now(), CAMERA_REUSE_MAX) => {
                assert_eq!(s.camera.as_ref().map(CameraReading::started), Some(r.started()), "다시 쓴 결과는 원래 시각 그대로");
            }
            Some(_) => {} // 바쁜 PC 에서 상한을 넘김 — 새로 잰 결과
            None => println!("이 PC 의 카메라 판정은 성공하지 못함 — 넘길 결과 없음(약속대로)"),
        }
    }

    /// 운영 스냅샷의 실행 직전 판정은 `protect::judge` 의 증서를 버리지 않고 그 프로세스의 `Clearance` 로 준다.
    /// 보호 대상·생성 시각 모름은 증서 없이 근거 코드.
    #[test]
    fn production_snapshot_turns_the_protect_verdict_into_a_clearance() {
        use crate::protect::{BehaviorReport, ProcNode, ProcessTree, Probe};
        use std::collections::BTreeSet;
        let node = |pid: u32, ppid: u32, name: &str| ProcNode { pid, ppid, exe_name: name.into(), created: Some(u64::from(pid) * 10) };
        let snap = ProtectSnapshot(ProtectionContext {
            tree: Some(ProcessTree::from_nodes(vec![node(4, 0, "System"), node(1, 4, "explorer.exe"), node(200, 1, "alpha.exe"), node(300, 1, "zoom.exe")])),
            behavior: BehaviorReport {
                camera: Probe::Ok(BTreeSet::new()),
                audio_capture: Probe::Ok(BTreeSet::new()),
                audio_playback: Probe::Ok(BTreeSet::new()),
            },
            ..ProtectionContext::default()
        });
        let info = |pid: u32, name: &str, created: Option<u64>| ProcInfo {
            pid,
            ppid: 1,
            exe_name: name.into(),
            created,
            commit_bytes: None,
            access_denied: false,
        };
        let c = snap.clear(&info(200, "alpha.exe", Some(2000)), ProtectAction::Throttle).unwrap();
        assert_eq!((c.pid(), c.created(), c.action()), (200, 2000, ProtectAction::Throttle));
        assert_eq!(snap.clear(&info(300, "zoom.exe", Some(3000)), ProtectAction::Close).unwrap_err(), "protected_builtin_name");
        assert_eq!(snap.clear(&info(200, "alpha.exe", None), ProtectAction::Close).unwrap_err(), "protected_judgement_failed");
    }

    #[test]
    fn default_session_takes_a_fresh_snapshot_every_time() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct Counting(AtomicUsize);
        struct Snap;
        impl JudgeSnapshot for Snap {
            fn judge(&self, _: &ProcInfo, _: ProtectAction) -> JudgeOutcome {
                JudgeOutcome::Cleared
            }
        }
        impl TargetJudge for Counting {
            fn snapshot(&self, _: &JudgeInput) -> Box<dyn JudgeSnapshot> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Box::new(Snap)
            }
            fn name_protected(&self, _: &str, _: &JudgeInput) -> Option<&'static str> {
                None
            }
        }
        let j = Counting(AtomicUsize::new(0));
        let mut s = j.session();
        for _ in 0..3 {
            let _ = s.snapshot(&JudgeInput::default());
        }
        assert_eq!(j.0.load(Ordering::SeqCst), 3);
    }
}
