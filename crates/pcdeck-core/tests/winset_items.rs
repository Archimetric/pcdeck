//! R9-T5 실제 항목 13개(SPEC-R9 §5) — 카탈로그 정적 검사(근거·문구 키·등급·범위)와 항목마다 적용 → 다시 읽기 → 되돌리기 왕복
//! (AC-76 확장). 가짜 뒷단만 쓴다(RG5 — 실제 HKCU·실제 Windows 설정 0). DB 는 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더(끝나면 정리).

mod common;

use pcdeck_core::i18n::{self, Lang};
use pcdeck_core::winset::backend::RegValue;
use pcdeck_core::winset::backend_fake::FakeBackend;
use pcdeck_core::winset::catalog::check::check_catalog;
use pcdeck_core::winset::catalog::user_api::UserStore;
use pcdeck_core::winset::catalog::{ActionKind, Item, ItemScope, Target, UserOp, ValueSpec};
use pcdeck_core::winset::items::{CATALOG_VERSION, ITEMS};
use pcdeck_core::winset::types::{ChangeResult, Grade, Scope};
use pcdeck_core::winset::{ApplyRequest, Engine, RevertRequest, Selection};

/// SPEC-R9 §5 "R9 에 넣는 항목" — (키, 대조 ID). P-05 는 숫자가 둘이라 두 항목.
const EXPECTED: [(&str, &str); 13] = [
    ("perf.keyboard_repeat_delay", "P-05"),
    ("perf.keyboard_repeat_speed", "P-05"),
    ("perf.accessibility_hotkeys", "P-06"),
    ("ux.menu_show_delay", "U-02"),
    ("ux.start_recent_files", "U-03"),
    ("ux.ui_effects", "U-05"),
    ("privacy.inking_typing_personalization", "S-05"),
    ("privacy.feedback_frequency", "S-01"),
    ("custom_desktop.color_mode", "C-14"),
    ("custom_desktop.transparency", "C-15"),
    ("custom_shell.window_arranging", "C-21"),
    ("custom_shell.file_extensions", "C-23"),
    ("custom_shell.hidden_files", "C-24"),
];

/// 근거 URL 허용 목록 — R9-ITEMS.md "열어 본 URL" 표의 해당 행 URL + SHGetSetSettings 의 SHELLSTATE 문서(C-23·C-24).
const EVIDENCE_URLS: [&str; 4] = [
    "https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-systemparametersinfow",
    "https://learn.microsoft.com/en-us/windows/apps/develop/settings/settings-common",
    "https://learn.microsoft.com/en-us/windows/privacy/manage-connections-from-windows-operating-system-components-to-microsoft-services",
    "https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/ns-shlobj_core-shellstatea",
];

#[test]
fn catalog_is_the_spec_list_and_passes_static_checks() {
    assert_eq!(check_catalog(ITEMS), Vec::new());
    assert_eq!(CATALOG_VERSION, 2);
    let got: Vec<(&str, &str)> = ITEMS.iter().map(|i| (i.key, i.compare_id)).collect();
    assert_eq!(got, EXPECTED.to_vec());
    for item in ITEMS {
        assert_eq!(item.scope, ItemScope::User, "{} — R9 는 사용자 몫만", item.key);
        assert!(item.actions.iter().all(|a| a.scope == Scope::User), "{}", item.key);
        assert!(EVIDENCE_URLS.contains(&item.evidence_ref.url), "{} 근거 URL", item.key);
        assert_eq!(item.evidence_ref.checked, "2026-11-29");
        assert!(!item.policy_managed_notice.flag, "{} — 정책 자리에 쓰는 항목 없음", item.key);
        for d in item.directions {
            assert!(!d.irreversible && d.warn_key.is_none(), "{}:{} — 13개 전부 되돌릴 수 있고 위험 아님", item.key, d.name);
            let want = if item.compare_id == "S-01" { Grade::Caution } else { Grade::Safe };
            assert_eq!(d.grade, want, "{}:{} 등급(S-01 은 03 §3.9.2 '주의')", item.key, d.name);
            let key = format!("winset.direction.{}", d.name);
            assert!(i18n::lookup(&key).is_some(), "방향 이름 문구 키 {key}");
        }
    }
}

#[test]
fn every_item_text_key_is_in_the_table_in_both_languages() {
    assert_eq!(i18n::catalog_keys::missing_in_table(ITEMS), Vec::<String>::new());
    for item in ITEMS {
        for k in i18n::catalog_keys::text_keys(item) {
            let (ko, en) = (i18n::text(k, Lang::Ko).unwrap(), i18n::text(k, Lang::En).unwrap());
            assert!(!ko.trim().is_empty() && !en.trim().is_empty() && ko != en, "{k}");
        }
    }
    // P-06 은 접근성 안내(고정 키를 쓰는 사람은 끄지 말 것)를 잃는 것 칸에 둔다 — 두 언어 모두
    let loss = |l| i18n::text("item.perf.accessibility_hotkeys.loss", l).unwrap();
    assert!(loss(Lang::Ko).contains("끄지 마세요") && loss(Lang::En).contains("leave this on"));
    assert_eq!(i18n::text("winset.warn.title", Lang::Ko), Some("위험 항목을 실행할까요?"), "03 §2.3 경고 창 제목");
    assert_eq!(i18n::text("winset.warn.title", Lang::En), Some("Run high-risk items?"));
}

#[test]
fn user_api_kind_and_broadcast_targets_follow_the_spec() {
    let find = |k: &str| ITEMS.iter().find(|i| i.key == k).unwrap();
    for key in ["custom_desktop.color_mode", "custom_desktop.transparency", "privacy.inking_typing_personalization", "privacy.feedback_frequency"] {
        assert!(find(key).actions.iter().all(|a| a.target.broadcasts()), "{key} — SPEC '즉시' 레지스트리 항목은 방송");
    }
    assert!(!find("ux.start_recent_files").actions.iter().any(|a| a.target.broadcasts()), "U-03 은 '시작 메뉴 다시 열 때' — 방송 없음");
    for item in ITEMS.iter().filter(|i| matches!(i.actions[0].target, Target::UserApi(_))) {
        assert_eq!(item.actions[0].kind_for(item.directions[0].name), Some(ActionKind::UserApi), "{}", item.key);
    }
    assert_eq!(ActionKind::UserApi.as_str(), "user_api");
}

/// 항목 하나가 건드리는 가짜 상태 전체(레지스트리 값 + `user_api` 자리의 원래 값 통째로 — 다른 비트까지).
fn snapshot(fake: &FakeBackend, item: &Item) -> Vec<String> {
    item.actions
        .iter()
        .map(|a| match a.target {
            Target::UserApi(op) => format!("{:?}={:#x}", op.store(), fake.peek_user_raw(op.store())),
            t => format!("{:?}", t.registry().map(|l| fake.peek(&l))),
        })
        .collect()
}

/// 선택 목록 — 숫자 항목은 범위의 양 끝과 가운데, 나머지는 모든 방향.
fn selections(item: &Item) -> Vec<Selection> {
    match item.value {
        ValueSpec::Number { min, max, .. } => [min, (min + max) / 2, max]
            .into_iter()
            .map(|n| Selection { key: item.key.to_owned(), direction: "set".to_owned(), number: Some(n) })
            .collect(),
        _ => item.directions.iter().map(|d| Selection { key: item.key.to_owned(), direction: d.name.to_owned(), number: None }).collect(),
    }
}

/// AC-76 확장: 13개 항목 × 모든 방향(숫자는 세 값) × 시작 상태 둘(가짜 기본값 / 레지스트리 값 없음·다른 비트가 모두 켜진 자리)에서
/// 적용 = `ok` 이고 다시 읽은 값 = 바꿀 값, 되돌리기 = `ok` 이고 자리 전체가 시작과 바이트 일치.
#[test]
fn every_item_round_trips_exactly_on_the_fake_backend() {
    let db = common::open_test_db("winset-items-roundtrip");
    let mut checked = 0;
    for item in ITEMS {
        for sel in selections(item) {
            for start in 0..2 {
                let fake = FakeBackend::new();
                if start == 1 {
                    for a in item.actions {
                        match a.target {
                            Target::UserApi(op) if op.mask().is_some() => fake.put_user_raw(op.store(), u32::MAX),
                            Target::UserApi(_) => {}
                            t => fake.put(&t.registry().unwrap(), Some(RegValue::Dword(1))),
                        }
                    }
                }
                let e = Engine::new(fake.clone()).unwrap();
                let before = snapshot(&fake, item);
                let req = ApplyRequest { selections: vec![sel.clone()], confirm_token: None, excluded_risk: Vec::new() };
                let out = e.apply(db.conn(), &req, 1).unwrap();
                let row = &out.rows[0];
                assert_eq!(row.result, ChangeResult::Ok, "{}:{} 시작 {start} 적용 {:?}", item.key, sel.direction, row.error_code);
                let back = e.revert(db.conn(), &RevertRequest { change_ids: vec![row.change_id], all: false, confirm_token: None }, 2).unwrap();
                assert_eq!(back.rows[0].result, ChangeResult::Ok, "{}:{} 되돌리기", item.key, sel.direction);
                assert_eq!(snapshot(&fake, item), before, "{}:{} 시작 {start} — 왕복 뒤 자리 전체 일치", item.key, sel.direction);
                checked += 1;
            }
        }
    }
    // 숫자 3항목 × 3값 + 켬/끔 8항목 × 2방향 + C-14 4방향 + S-01 3방향 = 9 + 16 + 4 + 3 = 32 선택 × 시작 2
    assert_eq!(checked, 32 * 2);
}

/// `user_api` 의 전 값 JSON 모양(SPEC-R9 §5): `{"spi":N}` · `{"spi_flags":N}` · `{"shell":0|1}`. 경로·값 이름 없음.
#[test]
fn user_api_before_json_uses_the_spec_shapes() {
    let db = common::open_test_db("winset-items-json");
    let fake = FakeBackend::new();
    fake.put_user_raw(UserStore::StickyKeys, 0x1FE);
    fake.put_user_raw(UserStore::ShellState, 0b01);
    let e = Engine::new(fake.clone()).unwrap();
    let sel = |k: &str, d: &str, n: Option<i64>| Selection { key: k.to_owned(), direction: d.to_owned(), number: n };
    let req = ApplyRequest {
        selections: vec![
            sel("perf.keyboard_repeat_delay", "set", Some(0)),
            sel("perf.accessibility_hotkeys", "off", None),
            sel("custom_shell.file_extensions", "on", None),
        ],
        confirm_token: None,
        excluded_risk: Vec::new(),
    };
    let out = e.apply(db.conn(), &req, 1).unwrap();
    let before = |id: i64| -> String {
        db.conn().query_row("SELECT before_json FROM setting_changes WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    };
    assert_eq!(before(out.rows[0].change_id), r#"{"spi":1}"#);
    assert_eq!(before(out.rows[1].change_id), r#"[{"spi_flags":4},{"spi_flags":4},{"spi_flags":4}]"#);
    assert_eq!(before(out.rows[2].change_id), r#"{"shell":0}"#);
    assert_eq!(fake.peek_user_raw(UserStore::StickyKeys), 0x1FA, "고정 키 구조체는 단축키 비트만 꺼짐");
    assert_eq!(fake.peek_user_raw(UserStore::ShellState), 0b11, "SHELLSTATE 는 확장자 비트만 켜짐");
    let _ = UserOp::ALL; // 하위 동작 목록은 공개 상수(시험·실측 실행 파일이 쓴다)
}
