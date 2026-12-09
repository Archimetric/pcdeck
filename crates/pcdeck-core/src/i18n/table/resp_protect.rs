//! 코어 응답의 구체 문구 — 작업 연결 보호 판정(03 §3.3.1) (R13 T-B4a, `protect`·`protect::table`).
//!
//! 한국어는 03 §3.3.1 표의 범주 칸·행동 행 원문과 옮기기 전 코어 글자 그대로다(`tests/protect_*.rs` 가 03 과 대조).
//! 보호 이유 문장은 `{via}`(보호 대상 프로그램 이름 — 사용자 PC 의 실행 파일 이름)·`{label}`(범주)을 채운다.

use crate::i18n::text::{Text, t};

// 범주 칸(03 §3.3.1 ⓐ — "Claude Code"·"Node" 는 제품 이름이라 표에 두지 않는다)
pub const CAT_TERMINAL: Text = t("protect.cat.terminal", "터미널·셸", "Terminals and shells");
pub const CAT_MEETING: Text = t("protect.cat.meeting", "화상회의", "Video meetings");
pub const CAT_RECORDING: Text = t("protect.cat.recording", "녹화·방송", "Recording and streaming");
// 행동 행(03 §3.3.1 ⓑ)
pub const BEHAVIOR_MIC_CAMERA: Text = t("protect.behavior.mic_camera", "마이크·카메라 사용 중", "Using the microphone or camera");
pub const BEHAVIOR_CAPTURE: Text = t("protect.behavior.capture", "오디오 녹음·캡처 중", "Recording or capturing audio");
pub const BEHAVIOR_PLAYBACK: Text = t("protect.behavior.playback", "소리를 내는 중", "Playing sound");
// 보호 이유 문장(`ProtectDetail::message`)
pub const VIA_DEFAULT: Text = t("protect.via_default", "보호 대상", "a protected app");
pub const LABEL_DEFAULT: Text = t("protect.label_default", "작업 연결", "Protected app");
pub const MSG_BUILTIN: Text = t(
    "protect.msg.builtin",
    "{label} 프로그램이라 건드리지 않습니다 (작업 연결 보호 목록)",
    "{label} — left untouched (Always-protected apps)",
);
pub const MSG_CHILD: Text = t("protect.msg.child", "{via} 이(가) 띄운 프로세스라 건드리지 않습니다", "Started by {via} — left untouched");
pub const MSG_PARENT: Text = t(
    "protect.msg.parent",
    "안에서 {via} 이(가) 돌고 있어 닫으면 함께 끝나므로 건드리지 않습니다",
    "{via} runs inside it and would end with it — left untouched",
);
pub const MSG_TRIGGER: Text = t("protect.msg.trigger", "이 모드를 시작하게 한 프로그램이라 건드리지 않습니다", "The app that started this mode — left untouched");

pub const ENTRIES: &[Text] = &[
    CAT_TERMINAL,
    CAT_MEETING,
    CAT_RECORDING,
    BEHAVIOR_MIC_CAMERA,
    BEHAVIOR_CAPTURE,
    BEHAVIOR_PLAYBACK,
    VIA_DEFAULT,
    LABEL_DEFAULT,
    MSG_BUILTIN,
    MSG_CHILD,
    MSG_PARENT,
    MSG_TRIGGER,
];
