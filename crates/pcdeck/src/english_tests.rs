//! R13 T-B1 시험 — 네이티브 화면이 **영어로 바꾸면 영어 문구를 내는가**(다시 시작 없이: 그릴 때마다 지금 언어로 찾는다 — SPEC-R13 D-4)와
//! 문구 키가 전부 표에 있는가. 지금 언어(프로세스 전역)는 바꾸지 않는다 — `ui_text::with_lang` 이 이 시험 스레드에서만 덮어쓴다.

use crate::args::FakeScenario;
use crate::feed::fake_update;
use crate::modes_ui::model as mm;
use crate::notify::model as nm;
use crate::panel::model as pm;
use crate::ui_text::with_lang;
use crate::widgets_ui::model as wm;
use pcdeck_core::i18n::Lang;
use pcdeck_core::model::GaugeLevel;

fn english<R>(f: impl FnOnce() -> R) -> R {
    with_lang(Lang::En, f)
}

/// 덱: 같은 개요가 영어로 — 한 줄 문구·프로그램 행·접근성 이름·타일 머리글·단추.
#[test]
fn deck_content_and_accessible_text_in_english() {
    let u = fake_update(FakeScenario::Normal, 0, 1);
    english(|| {
        let c = pm::build(Some(&u), false, "C:");
        assert_eq!(c.commit_line, "Commit charge 21.5 / 34.7 GB (62%) · Normal");
        assert_eq!(c.avail_line, "Lowest free (5 min) 0.7 GB");
        assert_eq!(c.disk_line, "C: 170 GB free");
        assert_eq!(c.programs[0], ("Chrome".to_owned(), "34 processes · 4.7 GB".to_owned()));
        assert_eq!(c.unreadable_line.as_deref(), Some("47 unreadable"));
        let t = pm::accessible_text(&c, Some(18));
        assert!(t.starts_with("pcdeck panel | PC status | System | Memory 62% Normal | CPU 18% | Disk usage 66% Normal | "), "{t}");
        assert!(t.contains("Top apps | Chrome 34 processes · 4.7 GB"), "{t}");
        assert!(t.ends_with("Dashboard · Mark lag · Settings"), "{t}");
        assert_eq!((pm::sys_header(), pm::agenda_header(), pm::music_header(), pm::modes_header()), ("System", "Today", "Music", "Work modes"));
        assert_eq!((pm::pin_label(), pm::pinned_label(), pm::optimize_label()), ("Pin", "Pinned", "Free memory"));
        // 값이 아직 없을 때의 줄
        let none = pm::build(None, false, "C:");
        assert_eq!(none.commit_line, "Commit charge — (no value yet)");
        assert_eq!(none.programs_note.as_deref(), Some("Apps — no value yet"));
    });
    // 같은 값을 한국어로 다시 만들면 한국어(언어를 바꾸면 다음 그리기부터 바뀐다 — 붙잡아 둔 글자가 없다)
    with_lang(Lang::Ko, || {
        let c = pm::build(Some(&u), false, "C:");
        assert_eq!(c.commit_line, "커밋 차지 21.5 / 34.7 GB (62%) · 정상");
    });
}

/// 막대 접근성 이름·모드 자리·타이머 칩 — 영어.
#[test]
fn bar_texts_in_english() {
    english(|| {
        let view = pcdeck_core::model::BarView { commit_percent: Some(62), level: GaugeLevel::Caution, disk_chip_free_gb: None, presentation_mode: false };
        assert_eq!(crate::text::bar_memory(&view), "Memory 62%");
        assert_eq!(crate::text::level_label(view.level), "Caution");
        let timer = wm::worst_bar_timer();
        assert_eq!((timer.text.as_str(), timer.short.as_deref()), ("180 min left", Some("180m")));
        assert_eq!(wm::minutes_label(25), "25 min");
        assert_eq!(wm::note_save_label(), "Save");
        assert_eq!(wm::NoteStatus::Saved.text(), "Saved");
        // 막대 자기 검사의 최악 폭 글자도 같은 만드는 길(영어가 한국어보다 길어도 검사가 같은 글자를 잰다)
        assert_eq!(mm::elapsed_text_bar(&mm::optimize_close_title(), 999), "Free memory ② 999m");
        assert_eq!(mm::elapsed_text(&mm::optimize_close_title(), 12), "Free memory ② 12 min", "덱은 풀어 쓴다");
    });
}

/// 작업 모드: 버튼·막대 글자·빈 모드 카드·결과 요약·이유·트리거 카드 — 영어. 위험·손실 문장은 단정(F-36.5).
#[test]
fn work_mode_texts_in_english() {
    use pcdeck_core::modes::PresetKind;
    english(|| {
        let panel = mm::panel_view(&[], None, None, None, None, 0, false);
        let labels: Vec<&str> = panel.buttons.iter().map(|(_, l)| l.as_str()).collect();
        assert_eq!(labels, ["Class", "Recording", "Dev"]);
        assert_eq!(mm::builtin_label(PresetKind::Dev), "Dev");
        assert_eq!(mm::mode_title("Class"), "Class mode");
        assert_eq!(mm::mode_title("Dev mode"), "Dev mode", "이미 mode 로 끝나면 그대로");
        assert_eq!(mm::bracket_name("Dev mode"), "Dev");
        assert_eq!(mm::bracket_name(""), "Work");
        // 저장된 일괄 최적화 이름(한국어)도 영어로 보인다
        assert_eq!(mm::mode_title(pcdeck_core::modes::validate::OPTIMIZE_PRESET_NAME), "Free memory");
        assert_eq!(mm::empty_mode_sentence("Class"), "No apps to close in [Class] mode yet — Choose them in the dashboard");
        let busy = mm::panel_view(&[], None, Some(&mm::Busy::Applying("Class".into())), None, None, 0, false);
        assert_eq!(busy.line.as_deref(), Some("Applying Class mode — waiting for apps to close"));
        assert_eq!(mm::Busy::Reverting("Class".into()).bar_text(), "Undoing Class mode");
        assert_eq!(
            mm::Busy::Optimizing(pcdeck_core::modes::optimize::Step::Trim).panel_line(),
            "Freeing memory — step ① · other modes on hold"
        );
        assert_eq!(mm::attention_text(&["pcdeck-fixture-dialog.exe".into()], false), "pcdeck-fixture-dialog.exe appears to be waiting for your confirmation");
        // 이유 코드: 코어가 한국어로 만든 글자 대신 같은 코드의 영어
        assert_eq!(mm::reason_text(pcdeck_core::modes::reason::PROTECTED_TARGET), "On the protected list — left untouched");
        assert_eq!(mm::reason_text("no_such_code"), "Windows refused the request");
        let c = mm::trigger_text("Class", Some("zoom.exe"), false);
        assert_eq!((c.title.as_str(), c.lines[0].0.as_str()), ("Turn on Class mode?", "Zoom started"));
        assert_eq!(mm::schedule_title("Class", 10), "Class — scheduled in 10 min");
        assert_eq!(mm::schedule_title("Class", 0), "Class — scheduled for now");
        let c = mm::countdown_text("Class", 7, true, Some("zoom.exe"), false);
        assert_eq!(c.title, "Turning off Class mode in 7 s");
    });
}

/// 알림 말풍선: 규칙 제목·본문·링크·접근성 이름·타이머 끝 — 영어.
#[test]
fn bubble_texts_in_english() {
    use pcdeck_core::alerts::RuleKey;
    english(|| {
        let c = nm::content(RuleKey::PressureCommit, true);
        assert_eq!(c.title, "Memory critical (reminder)");
        assert_eq!(c.body, "Memory use (commit charge) has stayed at 85% or more for over a minute.");
        assert_eq!(c.link, Some("Free memory…"));
        assert_eq!(nm::accessible_text(&c), "pcdeck notice — Memory critical (reminder) | Memory use (commit charge) has stayed at 85% or more for over a minute. | Free memory… · In 1 hour · Close");
        let t = nm::content_for(nm::BubbleSource::Timer { minutes: 25 }, false);
        assert_eq!((t.title.as_str(), t.body.as_str()), ("Timer done", "Your 25-minute timer has ended"));
        let d = nm::content(RuleKey::DiskLow, false);
        assert_eq!(d.title, "Low disk space");
    });
}

/// 세션 칩·카드: 상태 글자와 "N분 전" — 영어(칩 점의 모양 단서도 같이).
#[test]
fn session_chip_and_card_in_english() {
    use crate::claude_ui::model::{ChipTone, Counts, chip};
    english(|| {
        let c = chip(Counts { waiting: 1, working: 1, ..Counts::default() });
        assert_eq!(c.accessible, "Claude 2 — Waiting for input 1, Working 1");
        assert_eq!(chip(Counts::default()).accessible, "Claude 0 — No open sessions");
        assert_eq!(crate::claude_ui::model::ago(10 * 60_000, 0), "10 min ago");
        assert_eq!(crate::claude_ui::model::ago(3_000, 0), "Just now");
    });
    // D-10: 점 모양이 상태마다 다르다(색을 못 가려도 구분)
    assert_eq!([ChipTone::Waiting, ChipTone::Working, ChipTone::Quiet].map(ChipTone::glyph), ["▲", "●", "○"]);
}

/// 음악 타일의 출처 이름 — 코어가 못 만들 때 주는 한국어 "알 수 없는 앱" 은 영어에서 "Unknown app".
#[test]
fn unknown_music_source_is_translated() {
    use pcdeck_core::media::{MediaSnapshot, text::UNKNOWN_SOURCE};
    let snap = MediaSnapshot { available: true, present: true, source_label: UNKNOWN_SOURCE.to_owned(), ..MediaSnapshot::default() };
    english(|| assert_eq!(pm::MusicView::from_snapshot(&snap, false).artist_line, "Unknown app"));
    with_lang(Lang::Ko, || assert_eq!(pm::MusicView::from_snapshot(&snap, false).artist_line, UNKNOWN_SOURCE));
}

/// 한국어 열이 코어가 한국어로 만들던 글자와 같다(옮긴 문구가 글자 단위로 같아 화면이 달라지지 않는다).
#[test]
fn korean_column_matches_the_core_texts_it_replaces() {
    use pcdeck_core::alerts::{EventRuleKey, RuleKey};
    use pcdeck_core::modes::plan::{NOTE_RESTORE, WARN_CLOUD, WARN_UNSAVED};
    with_lang(Lang::Ko, || {
        for r in [RuleKey::PressureCommit, RuleKey::DiskLow] {
            let c = nm::content(r, false);
            assert_eq!((c.title.as_str(), c.body.as_str()), (r.spec().title_ko(), r.spec().message_ko()));
        }
        for r in [EventRuleKey::LedgerMismatch, EventRuleKey::QuarantineVolumeDetached] {
            let c = nm::content_for(nm::BubbleSource::Storage(r), false);
            assert_eq!((c.title.as_str(), c.body.as_str()), (r.spec().title_ko(), r.spec().message_ko()));
        }
        let key = |k: &'static str| crate::ui_text::text(k);
        assert_eq!(key("native.modes.warn.unsaved"), WARN_UNSAVED);
        assert_eq!(key("native.modes.warn.cloud"), WARN_CLOUD);
        assert_eq!(key("native.modes.note.restore"), NOTE_RESTORE);
        assert_eq!(wm::note_warning(), pcdeck_core::widgets::notes::WARNING_KO);
        // 이유 코드 전부 — 코어 `reason_ko` 와 같은 글자
        use pcdeck_core::modes::reason;
        for code in [
            reason::PROTECTED_TARGET,
            reason::TIMEOUT,
            reason::DIALOG_SUSPECTED,
            reason::ACCESS_DENIED,
            reason::ELEVATED_PROCESS,
            reason::INTERRUPTED,
            reason::NO_WINDOW,
            reason::INTERRUPTED_MIDWAY,
            reason::NOT_RUNNING,
            reason::TARGET_GONE,
            reason::ALREADY_RUNNING,
            reason::RESTORE_NONE,
            reason::ASK_USER,
            reason::NO_EXE_PATH,
            reason::BEFORE_UNREADABLE,
            reason::NOT_SUPPORTED,
            reason::BAD_BEFORE_STATE,
            reason::FOREGROUND_WINDOW,
            "unknown_code",
        ] {
            assert_eq!(mm::reason_text(code), pcdeck_core::modes::reason_ko(code), "{code}");
        }
        assert_eq!(mm::summary_text(&sample_summary()), sample_summary_core_text());
    });
}

fn sample_summary() -> pcdeck_core::modes::summary::ResultSummary {
    pcdeck_core::modes::summary::ResultSummary {
        success: 2,
        refused: 1,
        failed: 0,
        skipped: 3,
        asked: 1,
        items: Vec::new(),
        needs_attention: Vec::new(),
        restore_note: None,
        ask_user: Vec::new(),
    }
}

fn sample_summary_core_text() -> String {
    sample_summary().text_ko()
}

/// 앱 소스가 쓰는 `native.*` 문구 키가 전부 표에 있다(없으면 화면에 키 글자가 그대로 보인다). 키 모양 글자만 본다 — 주석의 설명 글자는 `.`
/// 뒤가 영숫자로 이어지는 것만 키로 센다.
#[test]
fn every_native_key_used_in_the_app_is_in_the_table() {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).expect("폴더") {
            let p = e.expect("항목").path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    let mut checked = 0;
    for f in files {
        let src = std::fs::read_to_string(&f).expect("읽기");
        for (i, _) in src.match_indices("\"native.") {
            let rest = &src[i + 1..];
            let end = rest.find('"').expect("닫는 따옴표");
            let key = &rest[..end];
            if key.ends_with('.') || !key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.') {
                continue; // 앞부분만 적은 것("native.")이나 키 모양이 아닌 글자
            }
            assert!(pcdeck_core::i18n::lookup(key).is_some(), "{}: 문구 표에 없는 키 {key}", f.display());
            checked += 1;
        }
    }
    assert!(checked > 150, "키를 너무 적게 찾았다({checked}) — 찾는 방식이 깨졌다");
}

/// 실패 상태 문구(읽지 못함·표본 없음)는 시스템 타일 둘째 줄의 두 칸(왼쪽 64% · 오른쪽 36%)에 말줄임 없이 들어갈 만큼 짧다 — 영어는 "n/a".
#[test]
fn failure_lines_are_short_in_english() {
    english(|| {
        assert_eq!(crate::text::panel_avail_min(None), "Lowest free (5 min) — n/a");
        assert_eq!(crate::text::panel_disk("C:", None), "C: free — n/a");
        let o = pcdeck_core::model::Overview {
            ts_ms: 1,
            commit_used_bytes: 0,
            commit_limit_bytes: 0,
            avail_phys_min_5min_bytes: None,
            disk_free_bytes: None,
            disk_total_bytes: None,
            open_alert_count: 0,
        };
        assert_eq!(crate::text::panel_commit(&o), "Commit charge — n/a");
        // 줄 길이: 영어 실패 문구가 한국어 정상 문구(같은 칸에 이미 들어가던 것)보다 길지 않다
        assert!(crate::text::panel_disk("C:", None).chars().count() <= 20);
        assert!(crate::text::panel_avail_min(None).chars().count() <= 28);
    });
}

/// 영어 내장 모드 버튼("Recording")이 글자 수에 맞춰 넓어지고, 버튼들이 서로 겹치거나 줄 밖으로 나가지 않는다(모든 DPI).
#[test]
fn english_mode_buttons_fit_the_row() {
    use crate::modes_ui::model::ModePanel;
    use crate::panel::model::mode_buttons;
    use crate::win::px;
    english(|| {
        let m = ModePanel { buttons: mm::panel_view(&[], None, None, None, None, 0, false).buttons, enabled: true, optimize: true, ..ModePanel::default() };
        for dpi in [96, 120, 144, 192] {
            let l = crate::panel::model::layout(dpi, None, true);
            let b = mode_buttons(&l, &m);
            assert_eq!(b.len(), 4, "[Class] [Recording] [Dev] [+]");
            let rec = &b[1].1;
            assert!(rec.right - rec.left >= px(dpi, 70.0), "dpi {dpi}: Recording 은 48 DIP 보다 넓다");
            for w in b.windows(2) {
                assert!(w[0].1.right <= w[1].1.left, "dpi {dpi}: 겹침");
            }
            assert!(b.last().expect("버튼").1.right <= l.mode_row.right, "dpi {dpi}: 줄 밖");
        }
    });
    // 한국어는 예전 너비 그대로(48 DIP)
    with_lang(Lang::Ko, || {
        let m = ModePanel { buttons: mm::panel_view(&[], None, None, None, None, 0, false).buttons, enabled: true, optimize: true, ..ModePanel::default() };
        let l = crate::panel::model::layout(96, None, true);
        let b = mode_buttons(&l, &m);
        assert_eq!(b[0].1.right - b[0].1.left, 48);
    });
}

/// 재감사 A: 일괄 최적화 이름을 `{name}` 틀에 끼우면 깨지던 영어 문장이 별도 문장이 된다. 한국어는 그대로.
#[test]
fn free_memory_sentences_read_as_sentences() {
    use pcdeck_core::modes::optimize::Step;
    english(|| {
        assert_eq!(mm::Busy::Optimizing(Step::Trim).bar_text(), "Freeing memory — step ①");
        assert_eq!(crate::modes_ui::optimize_model::running_card(Step::Close).text.title, "Freeing memory — step ②");
        assert_eq!(crate::notify::model::optimize_label(), "Free memory…", "누르면 미리보기가 열린다 — 말줄임표");
        assert_eq!(crate::ui_text::format("native.optimize.result.title", &[("step", "①")]), "Free memory step ① result");
        assert_eq!(crate::ui_text::format("native.optimize.result.line", &[("step", "②"), ("s", "x")]), "Free memory step ②: x");
        assert_eq!(crate::ui_text::format("native.optimize.run_failed", &[("step", "①"), ("why", "x")]), "Could not run step ① — x");
    });
    with_lang(Lang::Ko, || {
        assert_eq!(mm::Busy::Optimizing(Step::Trim).bar_text(), "일괄 최적화 ① 실행 중");
        assert_eq!(crate::ui_text::format("native.optimize.result.title", &[("step", "①")]), "일괄 최적화 ① 결과");
        assert_eq!(crate::notify::model::optimize_label(), "일괄 최적화 열기");
    });
}

/// 재감사 B: 막대 디스크 칩 단위 — 두 언어 모두 덱처럼 "12 GB"(숫자와 단위 사이 공백 — T-B4b 가 한국어 "12GB" 를 맞춤).
#[test]
fn disk_chip_unit_follows_the_language() {
    english(|| assert_eq!(crate::text::disk_chip("C:", 12), "C: 12 GB"));
    with_lang(Lang::Ko, || assert_eq!(crate::text::disk_chip("C:", 12), "C: 12 GB"));
}

/// 재감사 D: 모드 이름 — 기본 이름은 지금 언어의 버튼 이름으로(상태 줄·제목·빈 모드 카드가 버튼과 같다), 사용자 이름은 그대로.
#[test]
fn default_mode_names_follow_the_button_language() {
    english(|| {
        assert_eq!(mm::mode_title("수업"), "Class mode");
        assert_eq!(mm::mode_title("수업 모드"), "Class mode");
        assert_eq!(mm::mode_title("녹화"), "Recording mode");
        assert_eq!(mm::mode_title("Dev"), "Dev mode");
        assert_eq!(mm::bracket_name("개발 모드"), "Dev");
        assert_eq!(mm::mode_title("내 발표"), "내 발표 mode", "사용자가 지은 이름은 그대로");
        assert_eq!(mm::Busy::Applying("수업".into()).panel_line(), "Applying Class mode — waiting for apps to close");
    });
    with_lang(Lang::Ko, || {
        assert_eq!(mm::mode_title("Class"), "수업 모드");
        assert_eq!(mm::mode_title("Recording"), "녹화 모드");
        assert_eq!(mm::mode_title("수업 모드"), "수업 모드");
        assert_eq!(mm::mode_title("My focus"), "My focus 모드");
        assert_eq!(mm::Busy::Applying("Class".into()).panel_line(), "수업 모드 적용 중 — 프로그램이 닫히기를 기다립니다");
    });
}
