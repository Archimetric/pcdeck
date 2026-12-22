//! 시험 제어 — 시험 모드 `control\command.txt` 명령 해석([`run_command`])과 상태 전체 기록([`dump`]).
//!
//! 명령 목록은 `harness.rs` 머리말. 운영 모드에는 제어 파일이 없어 여기로 들어오지 않는다(`App::control` = None).

use super::actions::{Action, GlitchSource, perform};
use super::safe_mode::safe_mode_status;
use super::settings_apply::apply_settings;
use super::supplier::Supplier;
use super::visibility::open_panel;
use super::{BUSY_SKIPS, log, with};
use crate::bar;
use crate::links::DashboardTab;
use crate::notify;
use crate::notify::flow::on_bubble_action;
use crate::win;
use pcdeck_core::alerts::RuleKey;
use pcdeck_core::settings::store;
use std::sync::atomic::Ordering;

/// 명령 줄 기록 — 메모 명령(`widget req` 의 `widgets.notes.*`)은 본문이 들어 있을 수 있어 원문을 남기지 않는다(F-10.2).
fn loggable(cmd: &str) -> &str {
    if cmd.contains("widgets.notes") {
        "widget req (메모 명령 — 원문 기록 안 함)" // text-exempt: 시험 제어 로그·dump(시험 하네스가 읽는 글자 — 화면 아님)
    } else if cmd.contains("calendar") || cmd.contains("cal-address") {
        // R7 S4: 캘린더 주소가 든 시험 명령(대시보드 입력 칸에 붙여 넣는 `dashboard eval` 등)은 원문을 남기지 않는다(요구 5)
        "(캘린더 관련 명령 — 원문 기록 안 함)" // text-exempt: 시험 제어 로그·dump(시험 하네스가 읽는 글자 — 화면 아님)
    } else {
        cmd
    }
}

pub(super) fn run_command(cmd: &str) {
    log(&format!("command {:?}", loggable(cmd)));
    let mut parts = cmd.splitn(2, ' ');
    let head = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("").trim();
    match (head, rest) {
        ("quit", _) => perform(Action::Quit),
        ("dpi", n) => match n.parse::<u32>() {
            Ok(dpi) if (48..=480).contains(&dpi) => bar::inject_dpi(dpi),
            _ => log("command-error dpi 값은 48~480"), // text-exempt: 시험 제어 로그·dump(시험 하네스가 읽는 글자 — 화면 아님)
        },
        ("display", _) => bar::inject_display_change(),
        // R13-T-A2a(S-22): `theme os hc=<0|1> light=<0|1>` = Windows 상태 대신 쓸 값(실제 고대비·앱 모드를 바꾸지 않음), `theme os real` = 실제 상태로
        ("theme", r) if r.starts_with("os ") || r == "os" => {
            if let Err(e) = super::theme_switch::set_test_os(r.trim_start_matches("os").trim()) {
                log(&format!("command-error {e}"));
            }
        }
        // R7 S6: `monitors` = 지금 모니터 목록 기록 · `appbar fullscreen on|off` = 셸의 ABN_FULLSCREENAPP 을 막대에 게시(띠 등록 중일 때만)
        ("monitors", _) => log(&format!("monitors list=[{}]", bar::monitor::describe(&bar::monitor::list()))),
        ("appbar", "fullscreen on") | ("appbar", "fullscreen off") => {
            let ok = bar::inject_abn_fullscreen(rest.ends_with("on"));
            log(&format!("appbar-inject posted={ok}"));
        }
        ("set", kv) => {
            let Some((k, v)) = kv.split_once('=') else {
                log("command-error set key=value");
                return;
            };
            let r = with(|a| store::set(a.db.conn(), k.trim(), v.trim(), pcdeck_core::now_ms()).map(|e| e.value));
            match r {
                Some(Ok(v)) => {
                    log(&format!("setting-saved key={} value={v} state=pending", k.trim()));
                    apply_settings("command_set");
                    // R13 T-B1: `set ui_language=…` 는 대시보드 길(`config.set`)과 같게 지금 언어를 바꾸고 바뀌었으면 네이티브 창을 다시 그린다
                    if k.trim() == pcdeck_core::settings::defs::UI_LANGUAGE_KEY {
                        let before = pcdeck_core::i18n::current();
                        let _ = with(|a| {
                            pcdeck_core::i18n::setting::refresh_current(a.db.conn_mut(), pcdeck_core::i18n::os_ui_language_id(), pcdeck_core::now_ms())
                        });
                        if super::language::changed(before, pcdeck_core::i18n::current()) {
                            super::language::notify_language_changed();
                        }
                    }
                }
                Some(Err(e)) => log(&format!("setting-rejected key={} err={e}", k.trim())),
                None => {}
            }
        }
        ("panel", "open") => open_panel("command"),
        ("panel", "close") => perform(Action::ClosePanel),
        ("panel", "pin") => perform(Action::TogglePin),
        ("bar", "hide") => perform(Action::HideBar),
        ("bar", "show") => perform(Action::ShowBar),
        ("bar", "retry") => perform(Action::RetryBar),
        ("glitch", _) => perform(Action::Glitch(GlitchSource::Button)),
        // 시험 전용 하위 명령: `dashboard open [tab]` · `dashboard close` · `dashboard eval <js>` (dashboard::test_command)
        ("dashboard", rest) if !rest.is_empty() => crate::dashboard::test_command(rest),
        ("dashboard", _) => perform(Action::OpenDashboard(DashboardTab::Home)),
        ("settings", _) => perform(Action::OpenDashboard(DashboardTab::Settings)),
        ("presentation", "toggle") => perform(Action::TogglePresentation),
        ("selfcheck", _) => perform(Action::SelfCheck),
        // 트레이 메뉴 항목과 같은 동작 (시험이 메뉴를 띄우지 않고 같은 경로를 탄다)
        ("safemode", "clear") => perform(Action::ClearSafeMode),
        ("alerts", "release") => perform(Action::ReleaseAlertBlocks),
        // R13 T-B1 캡처용(시험 모드 전용): `bubble show pressure|disk|timer` = 그 말풍선을 띄운다 · `modes busy on|off` = 작업 모드가 진행 중인 것처럼
        // 덱의 모드 버튼을 누를 수 없게 한다(누를 수 없는 버튼 모양을 보려고)
        ("bubble", r) if r.starts_with("show ") => bubble_show(r.trim_start_matches("show ")),
        ("modes", "busy on") | ("modes", "busy off") | ("modes", "busy opt") => {
            use crate::modes_ui::model::Busy;
            let busy = match rest {
                "busy on" => Some(Busy::Applying("수업".into())), // text-exempt: 저장된 내장 모드 기본 이름(한국어로 만든 모드)을 영어 화면에서 보는 시험
                "busy opt" => Some(Busy::Optimizing(pcdeck_core::modes::optimize::Step::Trim)),
                _ => None,
            };
            with(|a| a.modes.busy = busy);
            crate::app::refresh();
        }
        ("bubble", "close") => on_bubble_action(notify::ACT_CLOSE),
        ("bubble", "later") => on_bubble_action(notify::ACT_LATER),
        ("bubble", "optimize") => on_bubble_action(notify::ACT_OPTIMIZE),
        ("optimize", rest) => optimize_command(rest),
        ("dump", _) => dump(),
        ("mode", rest) => mode_command(rest),
        ("click", rest) => click_command(rest),
        ("widget", rest) => widget_command(rest),
        // R3-T4: `storage check`(24시간 예약 점검을 지금 — 알림 행·말풍선 그대로) · `storage status`
        ("storage", rest) => super::storage::test_command(rest),
        // R4-T4a: `claude dump|card open|card close|chipclick|reload` (claude_ui::test_command)
        ("claude", rest) => crate::claude_ui::test_command(rest),
        // R7-S1: `media fake none|playing|paused|unavailable` · `media dump` (시험 모드 가짜 공급자 — media_ui 머리말)
        ("media", rest) => media_command(rest),
        // R7-S3: `clock set YYYY-MM-DD HH:MM:SS` · `clock advance <초>` · `clock off` (시험 모드 현지 시각 — agenda_ui 머리말)
        ("clock", rest) => clock_command(rest),
        // R7 S4 시험 기능 빌드에서만: `calendar inject <파일>`(가짜 가져오기가 돌려줄 일정 파일) · `calendar inject none`
        #[cfg(feature = "test-calendar")]
        ("calendar", rest) => calendar_command(rest),
        // R13 T-P 시험 기능 빌드에서만: `drift inject <n>` — 가짜 Windows 설정 뒷단에서 적용된 항목 n 개를 "되돌려진" 상태로 만들고 점검을 지금 한 번
        // (`test_drift.rs` 머리말 — 운영 결과물에는 이 갈래도 없다. 실제 레지스트리·Windows 설정은 건드리지 않는다)
        #[cfg(any(test, feature = "test-winset"))]
        ("drift", rest) => super::test_drift::drift_command(rest),
        ("fgoverride", v) => {
            let parsed = if v == "off" { Some(None) } else { v.parse::<isize>().ok().map(Some) };
            match parsed {
                Some(o) => {
                    with(|a| a.fg_override = o);
                    log(&format!("fgoverride set={o:?}"));
                }
                None => log("command-error fgoverride <hwnd 10진>|off"), // text-exempt: 시험 제어 로그·dump(시험 하네스가 읽는 글자 — 화면 아님)
            }
        }
        _ => log("command-error unknown"),
    }
}

/// `mode …` (R2-T3a 시험 전용):
/// - `mode req <IF-09 요청 JSON 한 줄>` — 대시보드와 **같은 입구**(`links::mode_request`)로 보내고 응답 JSON 을 `mode-reply` 로 남긴다
/// - `mode revert` — 트레이 "모드 되돌리기" 와 같은 동작
/// - `mode crashat <지점>|off` — 엔진 경계에서 이 프로세스가 스스로 끝난다(`modes_ui::worker` 머리말, AC-08)
/// - `mode dump` — 모드 상태
fn bubble_show(what: &str) {
    use crate::notify::model::BubbleSource;
    let source = match what {
        "pressure" => BubbleSource::Alert(pcdeck_core::alerts::RuleKey::PressureCommit),
        "disk" => BubbleSource::Alert(pcdeck_core::alerts::RuleKey::DiskLow),
        "timer" => BubbleSource::Timer { minutes: 25 },
        _ => return log("command-error bubble show pressure|disk|timer"),
    };
    crate::notify::flow::show_bubble(crate::app::PendingBubble { id: 9001, source, reminder: false });
}

fn mode_command(rest: &str) {
    let (sub, arg) = rest.split_once(' ').map(|(a, b)| (a, b.trim())).unwrap_or((rest, ""));
    match sub {
        "req" => match pcdeck_core::ipc::ModeRequest::decode(arg) {
            Ok(req) => {
                let id = req.id;
                let name = req.command.name();
                crate::links::mode_request(
                    req.command,
                    Box::new(move |r| {
                        let json = match r {
                            Ok(p) => pcdeck_core::ipc::Response::ok(id, pcdeck_core::ipc::Payload::Mode(p)).to_json(),
                            Err(e) => pcdeck_core::ipc::Response::error(Some(id), e).to_json(),
                        };
                        log(&format!("mode-reply id={id} cmd={name} json={json}"));
                    }),
                );
            }
            Err(e) => log(&format!("command-error mode req decode code={:?} msg={}", e.error.code, e.error.message_ko)),
        },
        "revert" => perform(Action::RevertMode),
        "crashat" => {
            let p = (arg != "off" && !arg.is_empty()).then(|| arg.to_owned());
            log(&format!("mode-crashat set={p:?}"));
            crate::modes_ui::worker::set_crash_at(p);
        }
        "dump" => mode_dump(),
        _ => log("command-error mode req|revert|crashat|dump"),
    }
}

/// `optimize …` (R2c-T3a 시험 전용):
/// - `optimize open` — 압박 알림 [일괄 최적화 열기] 와 같은 동작(패널 + 미리보기 카드, 실행 없음)
/// - `optimize req <IF-09 요청 JSON 한 줄>` — 미리보기·목록·저장·보호 목록·기록만 보낸다(대시보드가 쓰는 것과 같은 처리기).
///   **실행 명령은 받지 않는다** — 실행은 카드 버튼(`click preview ① 실행`)으로만(F-18.9, 사람이 누르는 길과 같게).
///   응답은 `optimize-reply id=… cmd=… json=…`
///   기준 상태(R-048)는 `optimize.baseline_info`·`optimize.baseline_preview` 만 받는다(저장·실행은 카드 버튼으로만).
/// - `optimize dump` — 일괄 최적화 카드 상태 + 카드의 버튼·누를 수 있는 앱 줄의 화면 좌표(`optimize-targets …`)
fn optimize_command(rest: &str) {
    use pcdeck_core::ipc::optimize::{OptimizeCommand, OptimizeRequest};
    let (sub, arg) = rest.split_once(' ').map(|(a, b)| (a, b.trim())).unwrap_or((rest, ""));
    match sub {
        "open" => perform(Action::OpenOptimize),
        "req" => match OptimizeRequest::decode(arg) {
            Ok(req) => {
                let allowed = matches!(
                    req.command,
                    OptimizeCommand::Preview { .. }
                        | OptimizeCommand::HeavyList
                        | OptimizeCommand::HeavySave { .. }
                        | OptimizeCommand::ProtectedList
                        | OptimizeCommand::Runs { .. }
                        | OptimizeCommand::BaselineInfo
                        | OptimizeCommand::BaselinePreview
                );
                let (id, name) = (req.id, req.command.name());
                if !allowed {
                    return log(&format!("command-error optimize req cmd={name} (실행은 카드 버튼으로만)")); // text-exempt: 시험 제어 로그·dump(시험 하네스가 읽는 글자 — 화면 아님)
                }
                let changes = matches!(req.command, OptimizeCommand::HeavySave { .. });
                crate::modes_ui::worker::submit_optimize(
                    req.command,
                    Box::new(move |r| {
                        let json = match r {
                            Ok(p) => pcdeck_core::ipc::Response::ok(id, pcdeck_core::ipc::Payload::Optimize(p)).to_json(),
                            Err(e) => pcdeck_core::ipc::Response::error(Some(id), e).to_json(),
                        };
                        log(&format!("optimize-reply id={id} cmd={name} json={json}"));
                        if changes {
                            crate::modes_ui::flow::refresh_state();
                        }
                    }),
                );
            }
            Err(e) => log(&format!("command-error optimize req decode code={:?} msg={}", e.error.code, e.error.message_ko)),
        },
        "dump" => {
            let line = with(|a| a.modes.optimize.as_ref().map(|c| c.describe())).flatten();
            log(&format!("dump optimize ctx={line:?}"));
            let targets = with(|a| {
                a.modes.preview.as_ref().map(|c| {
                    let r = crate::win::window_rect(c.hwnd);
                    crate::modes_ui::card::describe_targets(&c.layout, &c.card, (r.left, r.top))
                })
            })
            .flatten();
            log(&format!("optimize-targets {}", targets.unwrap_or_default()));
        }
        _ => log("command-error optimize open|req|dump"),
    }
}

/// `widget …` (R2b 시험 전용):
/// - `widget req <IF-09 요청 JSON 한 줄>` — 패널 버튼과 **같은 입구**(`widgets_ui::run`). 응답: 타이머는 `widget-reply … json=…`,
///   메모는 본문이 있을 수 있어 JSON 대신 `widget-reply … notes=N` / `saved id=… chars=…` 만 남긴다.
/// - `widget check` — 분 경계 깨우기와 같은 동작(만료 확인·다시 그리기·다시 걸기)
/// - `widget dump` — 위젯 상태(메모 본문 없음) + 입력 칸
fn widget_command(rest: &str) {
    use pcdeck_core::ipc::widgets::{WidgetAnyRequest, WidgetPayload, decode_widget_any};
    let (sub, arg) = rest.split_once(' ').map(|(a, b)| (a, b.trim())).unwrap_or((rest, ""));
    match sub {
        "req" => match decode_widget_any(arg) {
            // R7-S2: `widgets.media.*` — 덱 음악 버튼과 같은 입구(`media_ui::run`). 목록 응답은 곡 제목이 실려 JSON 원문을 남기지 않는다
            Ok(WidgetAnyRequest::Media(req)) => {
                let (id, name) = (req.id, req.command.name());
                match crate::media_ui::run(req.command) {
                    Some(p) if req.command.carries_title() => {
                        let what = match &p {
                            pcdeck_core::ipc::widgets::MediaWidgetPayload::List { snapshot, last_control, .. } => {
                                format!("snapshot={snapshot:?} last_control={last_control:?}")
                            }
                            _ => String::new(),
                        };
                        log(&format!("widget-reply id={id} cmd={name} ok (곡 제목 — 원문 기록 안 함) {what}")); // text-exempt: 시험 제어 로그·dump(시험 하네스가 읽는 글자 — 화면 아님)
                    }
                    Some(p) => {
                        let json = pcdeck_core::ipc::Response::ok(id, pcdeck_core::ipc::Payload::Storage(p.to_value())).to_json();
                        log(&format!("widget-reply id={id} cmd={name} json={json}"));
                    }
                    None => log(&format!("widget-reply id={id} cmd={name} busy")),
                }
            }
            Ok(WidgetAnyRequest::Widget(req)) => {
                let (id, name, notes) = (req.id, req.command.name(), req.command.is_notes());
                match crate::widgets_ui::run(req.command, "test_control") {
                    Some(Ok(p)) if notes => {
                        let what = match &p {
                            WidgetPayload::Notes(list) => format!("notes={}", list.len()),
                            WidgetPayload::NoteSaved { id, chars, .. } => format!("saved id={id} chars={chars}"),
                            WidgetPayload::Timer { .. } => "timer".to_owned(),
                        };
                        log(&format!("widget-reply id={id} cmd={name} ok {what}"));
                    }
                    Some(Ok(p)) => {
                        let json = pcdeck_core::ipc::Response::ok(id, pcdeck_core::ipc::Payload::Widget(p)).to_json();
                        log(&format!("widget-reply id={id} cmd={name} json={json}"));
                    }
                    Some(Err(e)) => log(&format!("widget-reply id={id} cmd={name} error={} msg={}", e.code.as_str(), e.message_ko)),
                    None => log(&format!("widget-reply id={id} cmd={name} busy")),
                }
            }
            Err(e) => log(&format!("command-error widget req decode code={:?} msg={}", e.error.code, e.error.message_ko)),
        },
        "check" => crate::widgets_ui::on_wake(),
        "dump" => widget_dump(),
        _ => log("command-error widget req|check|dump"),
    }
}

fn widget_dump() {
    let line = with(|a| a.widgets.describe(pcdeck_core::now_ms()));
    if let Some(l) = line {
        log(&l);
    }
    match crate::widgets_ui::note_edit::current() {
        Some(e) => {
            let pc = crate::widgets_ui::note_edit::password_char(e);
            let text = crate::widgets_ui::note_edit::text(e);
            let fg = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
            let panel = with(|a| a.panel.as_ref().map(|p| p.hwnd)).flatten();
            log(&format!(
                "dump note-edit hwnd=0x{:x} hwnd_dec={} rect={} password_char=0x{pc:x} text_chars={} class={} panel_is_foreground={}",
                win::raw(e),
                win::raw(e),
                win::rect_str(&win::window_rect(e)),
                text.chars().count(),
                win::class_name(e),
                panel.is_some_and(|p| p == fg)
            ));
        }
        None => log("dump note-edit none"),
    }
}

/// `media …` (R7-S1 시험 전용 — 가짜 공급자만 바꾼다. 실제 세션에는 손대지 않는다):
/// - `media fake none|playing|paused|unavailable` — 가짜 세션 상태를 바꾸고 작업 스레드를 깨운다
/// - `media dump` — 스냅숏(제목 없음 — 글자 수만)·조작 수
fn media_command(rest: &str) {
    let (sub, arg) = rest.split_once(' ').map(|(a, b)| (a, b.trim())).unwrap_or((rest, ""));
    match sub {
        "fake" => match crate::media_ui::FakeMode::parse(arg) {
            Some(m) => {
                let ok = with(|a| a.media.fake.as_ref().map(|f| f.set(m)).is_some()).unwrap_or(false);
                log(&format!("media-fake set={m:?} applied={ok}"));
            }
            None => log("command-error media fake none|playing|paused|unavailable"),
        },
        "dump" => media_dump(),
        _ => log("command-error media fake|dump"),
    }
}

fn media_dump() {
    let line = with(|a| {
        let m = &a.media;
        format!(
            "dump media handle={} running={} snap={:?} version={:?} last_control={:?} fake={:?} messages={} controls={}",
            m.handle.is_some(),
            m.handle.as_ref().is_some_and(|h| h.is_running()),
            m.snap,
            m.handle.as_ref().map(|h| h.version()),
            m.handle.as_ref().and_then(|h| h.last_control()),
            m.fake.as_ref().map(|f| f.mode()),
            m.messages,
            m.controls
        )
    });
    if let Some(l) = line {
        log(&l);
    }
}

/// `calendar …` (R7 S4 — cargo 기능 `test-calendar` 빌드의 시험 모드에서만. release 결과물에는 이 함수가 없다).
#[cfg(feature = "test-calendar")]
fn calendar_command(rest: &str) {
    let Some(arg) = rest.strip_prefix("inject ").map(str::trim) else {
        return log("command-error calendar inject <파일>|none"); // text-exempt: 시험 제어 로그·dump(시험 하네스가 읽는 글자 — 화면 아님)
    };
    let body = if arg == "none" { None } else { std::fs::read(arg).ok() };
    let n = body.as_ref().map(Vec::len);
    crate::calendar_ui::test_seam::set_body(body);
    log(&format!("calendar-inject bytes={n:?}"));
}

/// `clock …` (R7-S3 시험 전용): 현지 시각을 손으로 맞춘다(예약 판정·오늘 일정이 같이 쓴다). `set`·`off` 는 예약 기록을 새로 시작한다.
fn clock_command(rest: &str) {
    let (sub, arg) = rest.split_once(' ').map(|(a, b)| (a, b.trim())).unwrap_or((rest, ""));
    let ok = match sub {
        "set" => match crate::agenda_ui::parse_local(arg) {
            Some(t) => {
                crate::agenda_ui::set_test_clock(Some(t));
                true
            }
            None => {
                log("command-error clock set YYYY-MM-DD HH:MM:SS");
                return;
            }
        },
        "advance" => match arg.parse::<i64>() {
            Ok(s) => crate::agenda_ui::advance_test_clock(s),
            Err(_) => {
                log("command-error clock advance <초>"); // text-exempt: 시험 제어 로그·dump(시험 하네스가 읽는 글자 — 화면 아님)
                return;
            }
        },
        "off" => {
            crate::agenda_ui::set_test_clock(None);
            true
        }
        _ => {
            log("command-error clock set|advance|off");
            return;
        }
    };
    // `advance` 는 앞 시각에서 이어서 판정한다(그래야 "prev < 알림 시각 <= now" 를 탄다) — 기록을 새로 시작하는 것은 `set`·`off` 만
    if sub != "advance" {
        with(|a| {
            a.modes.sched.reset();
            a.agenda.armed_for = None;
        });
    }
    log(&format!("clock {sub} ok={ok} now={} test_clock={}", crate::agenda_ui::now_local(), crate::agenda_ui::test_clock_active()));
    super::view::refresh();
}

/// `click <panel|preview|bubble|alert> <버튼 글자>` — 그 창의 버튼 가운데에 `WM_LBUTTONUP` 을 **게시**한다(실제 마우스를 쓰지 않음).
/// 창 프로시저의 적중 판정·동작이 사람이 누를 때와 같은 길을 탄다. `alert` = 알림 말풍선(R1-T4), `bubble` = 작업 모드 말풍선.
fn click_command(rest: &str) {
    use crate::modes_ui::card::{self, CardKind};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_LBUTTONUP};
    let Some((target, label)) = rest.split_once(' ').map(|(a, b)| (a, b.trim().to_owned())) else {
        return log("command-error click <panel|preview|bubble|alert> <label>");
    };
    let found = with(|a| match target {
        "panel" => a.panel.as_ref().and_then(|p| {
            crate::panel::model::widget_button_center(&p.layout, &p.content.widgets, &label)
                .or_else(|| crate::panel::model::button_center(&p.layout, &p.content.modes, &label))
                .map(|pt| (p.hwnd, pt))
        }),
        "alert" => a.bubble.as_ref().and_then(|b| notify::model::button_center(&b.layout, &b.content, &label).map(|pt| (b.hwnd, pt))),
        "preview" | "bubble" => {
            let kind = if target == "preview" { CardKind::Preview } else { CardKind::Bubble };
            a.modes.card_mut(kind).as_ref().and_then(|c| {
                card::button_center(&c.layout, &c.card, &label)
                    .or_else(|| card::line_center(&c.layout, &c.card, &label)) // 누를 수 있는 앱 줄(R-048)
                    .map(|pt| (c.hwnd, pt))
            })
        }
        "claude" => crate::claude_ui::button_target(a, &label), // R4-T4a Claude 카드
        // R7-S1 덱 음악·Claude 타일: `click deck prev|toggle|next|youtube|claude` (글자가 타이머 [일시정지] 와 겹치지 않게 이름으로)
        "deck" => a.panel.as_ref().and_then(|p| crate::panel::model::deck_button_center(&p.layout, &p.content, &label).map(|pt| (p.hwnd, pt))),
        _ => None,
    })
    .flatten();
    match found {
        Some((hwnd, pt)) => {
            log(&format!("click-posted target={target} label={label} at={},{}", pt.x, pt.y));
            let lp = ((pt.y as u32 & 0xffff) << 16) | (pt.x as u32 & 0xffff);
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), LPARAM(lp as isize));
            }
        }
        None => log(&format!("command-error click target={target} label={label} (창 또는 버튼 없음)")), // text-exempt: 시험 제어 로그·dump(시험 하네스가 읽는 글자 — 화면 아님)
    }
}

fn mode_dump() {
    let lines = with(|a| {
        let now = pcdeck_core::now_ms();
        let m = &a.modes;
        let mut out = vec![format!(
            "dump modes unavailable={:?} loaded={} busy={:?} presets={:?} current={:?} recovery={:?} attention={:?} last_line={:?} queue={:?} bubble={:?} preview={:?} slow_busy={}",
            crate::modes_ui::worker::unavailable(),
            m.loaded,
            m.busy,
            m.presets.iter().map(|p| (p.id, p.name.clone(), p.kind.as_str(), p.items.len(), p.auto_apply, p.triggers.len())).collect::<Vec<_>>(),
            m.current_run().map(|r| (r.run.id, r.run.preset_name.clone(), r.run.state.as_str(), r.run.applied_at_ms)),
            m.recovery.iter().map(|r| (r.run_id, r.found_state.as_str(), r.can_keep)).collect::<Vec<_>>(),
            m.attention,
            m.last_line,
            m.queue.iter().map(|s| s.kind_name()).collect::<Vec<_>>(),
            m.bubble_spec.as_ref().map(|s| s.kind_name()),
            m.preview_ctx.as_ref().map(|c| (c.generation, c.preset_id, c.phase.clone())),
            crate::modes_ui::worker::slow_busy()
        )];
        out.push(format!(
            "dump modes bar={:?} panel={:?} watch={:?} sched=(polls={} fired={} last_now={:?} tracked={})",
            m.bar_mode(a.presentation_active, now),
            m.panel_view(now),
            m.watch,
            m.sched.polls,
            m.sched.fired,
            m.sched.last_now.map(|t| t.to_string()),
            m.sched.tracker.fired_count()
        ));
        out.push(format!(
            "dump optimize preset={:?} current_is_optimize={} ctx={:?}",
            m.optimize_preset_id,
            m.current_is_optimize(),
            m.optimize.as_ref().map(|c| c.describe())
        ));
        for c in [m.preview.as_ref(), m.bubble.as_ref()].into_iter().flatten() {
            let (kind, rbox) = win::region_box(c.hwnd);
            out.push(format!(
                "dump mode-card kind={:?} hwnd=0x{:x} rect={} rgn_type={kind} rgn_box={} {} affinity_readback={:?} wintext={:?}",
                c.kind,
                win::raw(c.hwnd),
                win::rect_str(&win::window_rect(c.hwnd)),
                win::rect_str(&rbox),
                win::describe_styles(c.hwnd),
                win::affinity_readback(c.hwnd),
                bar::window_text(c.hwnd)
            ));
        }
        let items: Vec<String> = a
            .menu_items()
            .into_iter()
            .filter_map(|i| match i {
                crate::tray::MenuItem::Item { text, enabled, .. } => Some(format!("{text}{}", if enabled { "" } else { "(비활성)" })), // text-exempt: 시험 제어 로그·dump(시험 하네스가 읽는 글자 — 화면 아님)
                crate::tray::MenuItem::Separator => None,
            })
            .collect();
        out.push(format!("dump tray-menu {items:?}"));
        out
    });
    for l in lines.unwrap_or_default() {
        log(&l);
    }
}

/// 기록용: 덱 창 텍스트에서 구글 일정 제목을 표시로 바꾼다(R7 S4 요구 5 — 일정 제목은 기록하지 않는다). 줄 출처를 맞추지 못했으면
/// 오늘 일정 줄의 제목을 모두 바꾼다(모드 이름도 같이 가려지지만 기록용이라 상관없다).
fn redact_calendar(text: &str, c: &crate::panel::model::PanelContent) -> String {
    const MARK: &str = "(일정 제목 — 기록 안 함)"; // text-exempt: 시험 제어 로그·dump(시험 하네스가 읽는 글자 — 화면 아님)
    let mut out = text.to_owned();
    for (i, row) in c.agenda.rows.iter().enumerate() {
        let google = c.agenda_meta.get(i).is_none_or(|m| m.source == crate::agenda_ui::RowSource::Google);
        if google && !row.title.is_empty() && row.title != pcdeck_core::agenda::MASK {
            out = out.replace(&row.title, MARK);
        }
    }
    out
}

/// 덱 버튼·타일 자리 (화면 좌표 — 실제 마우스 시험이 누를 곳). 이름 = `PanelButton` (시험 명령 `click deck …`·`click panel …`).
fn deck_dump(p: &crate::panel::PanelState) -> String {
    use crate::panel::model;
    let l = &p.layout;
    let c = &p.content;
    let wr = win::window_rect(p.hwnd);
    let at = |r: &windows::Win32::Foundation::RECT| format!("{},{}", wr.left + (r.left + r.right) / 2, wr.top + (r.top + r.bottom) / 2);
    let mut btns: Vec<String> = Vec::new();
    for (b, r, _) in model::mode_buttons(l, &c.modes) {
        btns.push(format!("{b:?}@{}", at(&r)));
    }
    for (b, r, _) in model::widget_buttons(l, &c.widgets) {
        btns.push(format!("{b:?}@{}", at(&r)));
    }
    for (b, r, ok) in model::music_buttons(l, &c.music) {
        btns.push(format!("{b:?}{}@{}", if ok { "" } else { "(off)" }, at(&r)));
    }
    for (b, r) in &l.buttons {
        btns.push(format!("{b:?}@{}", at(r)));
    }
    btns.push(format!("Pin@{}", at(&l.pin)));
    if c.modes.optimize {
        btns.push(format!("Optimize@{}", at(&l.optimize)));
    }
    if let (Some(t), Some(_)) = (&l.claude, &c.claude) {
        btns.push(format!("ClaudeTile@{}", at(&t.tile)));
    }
    let mut tiles = vec![
        ("sys", l.sys.tile),
        ("agenda", l.agenda.tile),
        ("music", l.music.tile),
        ("timer", l.timer.tile),
        ("modes", l.modes_tile),
        ("programs", l.programs_tile),
        ("memo", l.memo_tile),
        ("footer", l.footer),
    ];
    if let Some(t) = &l.claude {
        tiles.push(("claude", t.tile));
    }
    let tiles: Vec<String> = tiles.iter().map(|(n, r)| format!("{n}={}", win::rect_str(r))).collect();
    format!(
        "dump deck buttons=[{}] tiles=[{}] note_box={} music={:?} agenda_rows={} cpu={:?}",
        btns.join(" "),
        tiles.join(" "),
        win::rect_str(&l.note_box),
        c.music,
        c.agenda.rows.len(),
        p.cpu
    )
}

/// 상태 전체를 events.log 에 (시험 확인용).
fn dump() {
    mode_dump();
    widget_dump();
    media_dump();
    log(&crate::calendar_ui::describe());
    crate::claude_ui::dump();
    let lines = with(|a| {
        let mut out = Vec::new();
        if let Some(b) = &a.bar {
            // 곡 제목은 기록하지 않는다(F-10.3 ⑤) — 막대 창 텍스트의 칩을 표시로 바꿔 적는다
            out.push(crate::media_ui::redact(&bar::describe(b), &a.media.snap));
        } else {
            out.push(format!("dump bar none error={:?}", a.bar_error));
        }
        if let Some(p) = &a.panel {
            let (kind, rbox) = win::region_box(p.hwnd);
            let l = &p.layout;
            out.push(format!(
                "dump panel hwnd=0x{:x} rect={} deck_w={} deck_h={} cols={} rgn_type={kind} rgn_box={} {} pinned={} affinity={:?} wintext={:?}",
                win::raw(p.hwnd),
                win::rect_str(&win::window_rect(p.hwnd)),
                l.w,
                l.h,
                l.cols,
                win::rect_str(&rbox),
                win::describe_styles(p.hwnd),
                p.pinned,
                a.capture.panel.map(|x| x.describe()),
                // 최근 메모 본문·곡 제목은 기록하지 않는다(F-10.2·F-10.3) — 창 텍스트에 있으면 표시로 바꿔 적는다
                redact_calendar(&crate::media_ui::redact(&crate::widgets_ui::redact(&bar::window_text(p.hwnd), &a.widgets), &a.media.snap), &p.content)
            ));
            out.push(deck_dump(p));
        } else {
            out.push("dump panel none".into());
        }
        out.push(format!(
            "dump state hide={:?} presentation_mode={:?} presentation_active={} capture_exclude={} bar_show_disk={} \
             fullscreen_last={:?} hotkeys={:?} busy_skips={} tray_added={}",
            a.hide,
            a.settings.presentation_mode,
            a.presentation_active,
            a.settings.capture_exclude,
            a.settings.bar_show_disk,
            a.last_fullscreen,
            a.hotkeys.iter().map(|r| (r.id, r.combo.map(|c| c.label), r.failures.clone())).collect::<Vec<_>>(),
            BUSY_SKIPS.load(Ordering::Relaxed),
            a.tray.as_ref().is_some_and(|t| t.added)
        ));
        match &a.bubble {
            Some(b) => out.push(format!(
                "dump bubble id={} rule={} hwnd=0x{:x} rect={} {} affinity={:?} wintext={:?}",
                b.id,
                b.source.name(),
                win::raw(b.hwnd),
                win::rect_str(&win::window_rect(b.hwnd)),
                win::describe_styles(b.hwnd),
                a.capture.bubble.map(|x| x.describe()),
                bar::window_text(b.hwnd)
            )),
            None => out.push(format!("dump bubble none pending={:?}", a.pending_bubble)),
        }
        let now = pcdeck_core::now_ms();
        for rule in RuleKey::ALL {
            let s = a.alerts.state(rule);
            out.push(format!(
                "dump alert rule={} armed={} open={:?} last_created_ms={:?} in_cooldown={} suppressed_in_cooldown={}",
                rule.as_str(),
                s.armed,
                s.open,
                s.last_created_ms,
                s.in_cooldown(&rule.spec(), now),
                s.suppressed_in_cooldown
            ));
        }
        out.push(format!(
            "dump alerts open_count={} disk_chip_forced={} has_blocks={} write_failures={}",
            a.alerts.open_count(),
            a.alerts.disk_chip_forced(),
            a.alerts.has_blocks(now),
            a.alerts.write_failures
        ));
        out.push(format!("dump safemode outcome={:?} cleared_this_run={} file={:?}", a.safe, a.safe_cleared, safe_mode_status()));
        match a.supplier.as_ref() {
            Some(Supplier::Collector(c)) => out.push(format!(
                "dump source collector stats={:?} latest_overview={:?} processes_groups={:?}",
                c.stats(),
                c.latest_overview(),
                c.latest_processes().map(|p| (p.groups.len(), p.unreadable_count))
            )),
            Some(Supplier::Fake(_)) => out.push("dump source fake".into()),
            None => out.push("dump source none".into()),
        }
        out
    });
    for l in lines.unwrap_or_default() {
        log(&l);
    }
}
