//! R9-T2 문구 표 — AC-79 의 정적 부분(키 형식·중복·빈 문자열·자리 표시자·카탈로그 키)과 언어 결정(OS 언어는 함수 입력으로 주입).
//! 지금 쓰는 언어(프로세스 전역)는 건드리지 않는다 — 그 시험은 `i18n_setting.rs`·`ipc_error_message.rs` 에 따로 있다.

mod winset_support;

use pcdeck_core::error::ErrorCode;
use pcdeck_core::i18n::{self, Lang, UiLanguage, lang_from_langid, placeholders, render, resolve};
use pcdeck_core::winset::catalog::{ApplyEffect, Category};
use pcdeck_core::winset::status::{ConditionMiss, State};
use pcdeck_core::winset::types::{ChangeResult, ChangeState, Grade, Scope};
use pcdeck_core::winset::{Blocked, items};
use std::collections::BTreeSet;

#[test]
fn every_entry_has_valid_key_unique_nonempty_texts_and_same_placeholders() {
    let mut seen = BTreeSet::new();
    for e in i18n::entries() {
        assert!(i18n::is_key(e.key), "키 형식 [a-z0-9_.] ≤80: {}", e.key);
        assert!(seen.insert(e.key), "같은 키 두 번: {}", e.key);
        assert!(!e.ko.trim().is_empty(), "한국어 비어 있음: {}", e.key);
        assert!(!e.en.trim().is_empty(), "영어 비어 있음: {}", e.key);
        let ko = placeholders(e.ko).unwrap_or_else(|| panic!("한국어 자리 표시자 형식 위반: {}", e.key));
        let en = placeholders(e.en).unwrap_or_else(|| panic!("영어 자리 표시자 형식 위반: {}", e.key));
        assert_eq!(ko, en, "자리 표시자 집합이 다름: {}", e.key);
    }
    assert!(seen.len() >= 80, "v1.2 공통 문구: 오류 코드 31 + 언어 3 + Windows 설정 공통 줄");
}

#[test]
fn negative_controls_are_detected_by_the_rust_side_rules_too() {
    assert_eq!(placeholders("{n}개 {name}").unwrap().len(), 2);
    for bad in ["{n", "n}", "{}", "{N}", "{a b}", "{a}}"] {
        assert!(placeholders(bad).is_none(), "{bad}");
    }
    assert_ne!(placeholders("{n}개"), placeholders("{count} items"));
    assert!(!i18n::is_key("Bad.Key") && !i18n::is_key("") && !i18n::is_key(&"x".repeat(81)) && i18n::is_key(&"x".repeat(80)));
}

#[test]
fn every_error_code_has_a_pair_and_korean_equals_the_code_default_message() {
    for code in ErrorCode::ALL {
        let key = i18n::error_key(code);
        let e = i18n::lookup(&key).unwrap_or_else(|| panic!("오류 코드 문구 키 없음: {key}"));
        assert_eq!(e.ko, code.message_ko(), "{key}: 한국어가 ErrorCode::message_ko() 와 다름");
        assert_eq!(i18n::error_message(code, Lang::Ko), code.message_ko());
        assert_eq!(i18n::error_message(code, Lang::En), e.en);
    }
    let error_keys = i18n::entries().filter(|e| e.key.starts_with("error.")).count();
    assert_eq!(error_keys, ErrorCode::ALL.len(), "표에 코드 없는 error.* 키가 없다");
}

/// 03 §5.1 이 두 언어를 함께 적은 v1.2 행은 글자까지 같다(문구 SSOT 는 03).
#[test]
fn error_pairs_written_in_03_match_the_table() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/plan/03-features.md");
    let doc = std::fs::read_to_string(path).expect("03 을 읽을 수 있어야 함");
    let start = doc.find("### 5.1 공통 에러 코드").expect("03 §5.1");
    let section = &doc[start..start + doc[start..].find("### 5.2").expect("03 §5.2")];
    let mut checked = 0;
    for code in ErrorCode::ALL {
        let Some(line) = section.lines().find(|l| l.starts_with(&format!("| `{}`", code.as_str()))) else { continue };
        let cols: Vec<&str> = line.split('|').map(str::trim).collect();
        let Some(pair) = cols.get(3).filter(|c| c.contains("\" / \"")) else { continue };
        let (ko, en) = pair.trim_matches('"').split_once("\" / \"").expect("쌍");
        let e = i18n::lookup(&i18n::error_key(code)).unwrap();
        assert_eq!((e.ko, e.en), (ko, en), "{} — 03 §5.1 쌍과 다름", code.as_str());
        checked += 1;
    }
    assert!(checked >= 2, "03 이 쌍으로 적은 v1.2 행(RISK_NOT_CONFIRMED·ELEVATION_DECLINED) 대조: {checked}");
}

#[test]
fn v12_error_codes_are_all_in_the_table() {
    for code in [
        ErrorCode::RiskNotConfirmed,
        ErrorCode::ElevationDeclined,
        ErrorCode::HelperRejected,
        ErrorCode::HelperUnavailable,
        ErrorCode::CatalogMismatch,
        ErrorCode::NotApplied,
        ErrorCode::UnsupportedHere,
        ErrorCode::ProtectedTarget,
    ] {
        let e = i18n::lookup(&i18n::error_key(code)).unwrap_or_else(|| panic!("{}", code.as_str()));
        assert!(!e.ko.is_empty() && !e.en.is_empty());
    }
}

/// 엔진이 돌려주는 상태·결과·등급·몫·반영 시점·실행하지 않은 이유 이름 전부가 표에 있다(이름이 늘면 이 시험이 실패한다).
#[test]
fn every_winset_engine_name_has_a_text() {
    let has = |key: String| assert!(i18n::lookup(&key).is_some(), "문구 표에 없음: {key}");
    State::ALL.iter().for_each(|s| has(format!("winset.status.{}", s.as_str())));
    ChangeResult::ALL.iter().for_each(|r| has(format!("winset.result.{}", r.as_str())));
    ChangeState::ALL.iter().for_each(|s| has(format!("winset.state.{}", s.as_str())));
    Grade::ALL.iter().for_each(|g| has(format!("winset.grade.{}", g.as_str())));
    Scope::ALL.iter().for_each(|s| has(format!("winset.scope.{}", s.as_str())));
    for e in [ApplyEffect::Immediate, ApplyEffect::ExplorerRestart, ApplyEffect::Relogin, ApplyEffect::Reboot] {
        has(format!("winset.effect.{}", e.as_str()));
    }
    for k in ["s", "i", "b"] {
        has(format!("winset.risk.{k}"));
    }
    let blocked = [Blocked::MachineScope, Blocked::IgnoredHere, Blocked::BeforeUnrecordable, Blocked::ReadFailed("1".into()), Blocked::ExcludedRisk]
        .into_iter()
        .chain(ConditionMiss::ALL.map(Blocked::Condition));
    for b in blocked {
        has(format!("winset.blocked.{}", b.code()));
    }
    for k in [
        "title",
        "irreversible_first_line",
        "button_cancel",
        "button_run",
        "cancel_ask",
        "cancel_all",
        "skip_risk",
    ] {
        has(format!("winset.warn.{k}"));
    }
}

/// AC-79 뒷절: 카탈로그의 모든 `name/desc/loss/warn` 문구 키가 표에 있다. R9-T5 가 항목을 넣으면 그 항목 전부에 돈다.
#[test]
fn catalog_text_keys_are_all_in_the_table() {
    let missing = i18n::catalog_keys::missing_in_table(items::ITEMS);
    assert!(missing.is_empty(), "표에 없는 카탈로그 문구 키: {missing:?}");
    // 음성 대조군: 시험용 가짜 카탈로그의 키(`fake.name` 등)는 표에 없으므로 검사가 잡는다
    let fake = i18n::catalog_keys::missing_in_table(winset_support::FAKE);
    assert!(fake.iter().any(|m| m.ends_with("fake.name")) && fake.iter().any(|m| m.contains("warn.fake.risk.on")), "{fake:?}");
    let risk = &winset_support::RISK;
    assert!(i18n::catalog_keys::text_keys(risk).contains(&"warn.fake.risk.wipe"));
}

#[test]
fn render_fills_named_placeholders_only() {
    assert_eq!(render("{ok}개 적용됨", &[("ok", "3")]), "3개 적용됨");
    assert_eq!(render("{a} {b}", &[("a", "x")]), "x {b}", "모르는 이름은 그대로");
    assert_eq!(render("{a}", &[("a", "{b}"), ("b", "no")]), "{b}", "값 안의 중괄호는 다시 풀지 않는다");
    assert_eq!(render("no braces", &[]), "no braces");
    assert_eq!(render("끝에 {", &[]), "끝에 {");
    let line = i18n::format("winset.result_line", Lang::En, &[("ok", "2"), ("not_applied", "1"), ("failed", "0"), ("skipped", "4")]);
    assert_eq!(line, "2 applied · 1 not applied · 0 failed · 4 skipped");
    let auto = i18n::format("i18n.language.auto", Lang::Ko, &[("language", "한국어")]);
    assert_eq!(auto, "자동(한국어)");
    assert_eq!(i18n::text_or_key("no.such.key", Lang::En), "no.such.key");
    assert_eq!(i18n::text("no.such.key", Lang::En), None);
}

/// 언어 결정 — OS 표시 언어를 실제로 바꾸지 않고 언어 식별자(LANGID)를 입력으로 준다.
#[test]
fn auto_resolves_from_the_injected_windows_display_language() {
    const KO_KR: u16 = 0x0412;
    const KO_NEUTRAL: u16 = 0x0012;
    const EN_US: u16 = 0x0409;
    const EN_GB: u16 = 0x0809;
    const JA_JP: u16 = 0x0411;
    const ZH_CN: u16 = 0x0804;
    for id in [KO_KR, KO_NEUTRAL] {
        assert_eq!(lang_from_langid(id), Lang::Ko, "{id:#06x}");
        assert_eq!(resolve(UiLanguage::Auto, id), Lang::Ko);
    }
    for id in [EN_US, EN_GB, JA_JP, ZH_CN, 0] {
        assert_eq!(lang_from_langid(id), Lang::En, "{id:#06x}");
        assert_eq!(resolve(UiLanguage::Auto, id), Lang::En);
    }
    // 명시 설정은 OS 언어를 보지 않는다
    assert_eq!(resolve(UiLanguage::Ko, EN_US), Lang::Ko);
    assert_eq!(resolve(UiLanguage::En, KO_KR), Lang::En);
    // 설정 값 문자열 왕복
    for l in UiLanguage::ALL {
        assert_eq!(UiLanguage::parse(l.as_str()), Some(l));
    }
    assert_eq!(UiLanguage::parse("fr"), None);
    assert_eq!(Lang::parse("ko"), Some(Lang::Ko));
    assert_eq!(Lang::parse("auto"), None, "Lang 은 실제 언어만");
}

/// OS 에서 실제로 읽는 함수는 읽기만 하고(설정을 바꾸지 않음) 0 이 아닌 식별자를 돌려준다.
#[test]
fn os_language_read_is_a_plain_langid() {
    let id = i18n::os_ui_language_id();
    assert_ne!(id, 0, "GetUserDefaultUILanguage 가 0 을 돌려줌");
    let _ = lang_from_langid(id);
}

#[test]
fn category_names_round_trip() {
    for c in Category::ALL {
        assert_eq!(Category::parse(c.as_str()), Some(c));
    }
    assert_eq!(Category::parse("nope"), None);
}
