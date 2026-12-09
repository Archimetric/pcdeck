//! R9-T5 `user_api` 동작과 레지스트리 방송 — 구조체·SHELLSTATE 의 다른 비트 보존, 방송 실패가 결과를 바꾸지 않음, "써도 안 바뀜"·쓰기
//! 실패·읽기 실패 주입, 전 값 JSON 변조 거부, 정적 검사 반증. 가짜 뒷단만 쓴다(RG5).

mod common;

use pcdeck_core::winset::backend::{Backend, RegLocation, RegRoot};
use pcdeck_core::winset::backend_fake::{FakeBackend, Write};
use pcdeck_core::winset::catalog::check::check_catalog;
use pcdeck_core::winset::catalog::user_api::{HOTKEYACTIVE, UserStore};
use pcdeck_core::winset::catalog::{Action, Item, Op, RegData, Target, UserOp, ValueSpec};
use pcdeck_core::winset::items::{ITEMS, custom_desktop, custom_shell, perf, ux};
use pcdeck_core::winset::types::{ChangeResult, ChangeState, Scope};
use pcdeck_core::winset::{ApplyRequest, BatchOutcome, Engine, RevertRequest, Selection, value};

fn apply(e: &Engine<FakeBackend>, db: &pcdeck_core::db::Database, key: &str, dir: &str) -> BatchOutcome {
    let sel = Selection { key: key.to_owned(), direction: dir.to_owned(), number: None };
    e.apply(db.conn(), &ApplyRequest { selections: vec![sel], confirm_token: None, excluded_risk: Vec::new() }, 1).unwrap()
}

fn revert(e: &Engine<FakeBackend>, db: &pcdeck_core::db::Database, id: i64) -> BatchOutcome {
    e.revert(db.conn(), &RevertRequest { change_ids: vec![id], all: false, confirm_token: None }, 2).unwrap()
}

/// SPEC-R9 §5: 구조체는 GET 으로 읽어 **해당 비트만** 바꾸고 나머지는 그대로 — 모든 비트가 켜진 자리 / 단축키 비트만 꺼진 자리 둘 다.
#[test]
fn spi_struct_items_change_only_the_hotkey_bit() {
    let db = common::open_test_db("winset-uapi-bits");
    let stores = [UserStore::StickyKeys, UserStore::FilterKeys, UserStore::ToggleKeys];
    for start in [u32::MAX, 0x0000_0000, 0xA5A5_A5A1] {
        let fake = FakeBackend::new();
        for s in stores {
            fake.put_user_raw(s, start);
        }
        let e = Engine::new(fake.clone()).unwrap();
        let (dir, want) = if start & HOTKEYACTIVE != 0 { ("off", start & !HOTKEYACTIVE) } else { ("on", start | HOTKEYACTIVE) };
        let out = apply(&e, &db, perf::ACCESSIBILITY_HOTKEYS.key, dir);
        assert_eq!(out.rows[0].result, ChangeResult::Ok);
        for s in stores {
            assert_eq!(fake.peek_user_raw(s), want, "{s:?} 시작 {start:#x} — 단축키 비트만");
        }
        revert(&e, &db, out.rows[0].change_id);
        for s in stores {
            assert_eq!(fake.peek_user_raw(s), start, "{s:?} 되돌린 뒤 원래 자리 전체");
        }
    }
}

/// `shell_state`: 확장자·숨김 파일 항목은 SHELLSTATE 의 자기 플래그만 바꾼다(서로도 건드리지 않음).
#[test]
fn shell_state_items_change_only_their_own_flag() {
    let db = common::open_test_db("winset-uapi-shell");
    let fake = FakeBackend::new();
    fake.put_user_raw(UserStore::ShellState, 0xFFFF_FFFC); // 확장자·숨김 둘 다 꺼짐, 나머지 전부 켜짐
    let e = Engine::new(fake.clone()).unwrap();
    let ext = apply(&e, &db, custom_shell::FILE_EXTENSIONS.key, "on");
    assert_eq!(fake.peek_user_raw(UserStore::ShellState), 0xFFFF_FFFE, "확장자 비트(0x2)만 켜짐");
    let hid = apply(&e, &db, custom_shell::HIDDEN_FILES.key, "on");
    assert_eq!(fake.peek_user_raw(UserStore::ShellState), 0xFFFF_FFFF, "숨김 비트(0x1)만 켜짐");
    revert(&e, &db, ext.rows[0].change_id);
    assert_eq!(fake.peek_user_raw(UserStore::ShellState), 0xFFFF_FFFD, "확장자만 되돌림 — 숨김은 그대로");
    revert(&e, &db, hid.rows[0].change_id);
    assert_eq!(fake.peek_user_raw(UserStore::ShellState), 0xFFFF_FFFC);
}

/// SPEC-R9 §5: 방송 실패는 값 쓰기 결과를 바꾸지 않는다(결과 메모 `broadcast_failed` 에만). 방송은 방송 항목에서만, 행마다 한 번.
#[test]
fn broadcast_failure_does_not_change_the_result() {
    let db = common::open_test_db("winset-uapi-broadcast");
    let fake = FakeBackend::new();
    let e = Engine::new(fake.clone()).unwrap();
    let ok = apply(&e, &db, custom_desktop::COLOR_MODE.key, "dark");
    assert_eq!((ok.rows[0].result, ok.rows[0].broadcast_failed), (ChangeResult::Ok, false));
    assert_eq!(fake.broadcasts(), 1, "두 값을 쓰는 행이라도 방송은 한 번");
    let _ = apply(&e, &db, ux::UI_EFFECTS.key, "off");
    let _ = apply(&e, &db, ux::START_RECENT_FILES.key, "off");
    assert_eq!(fake.broadcasts(), 1, "user_api·방송 없는 레지스트리 항목은 방송하지 않음");

    fake.fail_broadcast(1460);
    let out = apply(&e, &db, custom_desktop::TRANSPARENCY.key, "off");
    let row = &out.rows[0];
    assert_eq!((row.result, row.state, row.error_code.as_deref()), (ChangeResult::Ok, ChangeState::Applied, None), "결과는 그대로");
    assert!(row.broadcast_failed, "메모에만 남는다");
    let loc = custom_desktop::TRANSPARENCY.actions[0].target.registry().unwrap();
    assert_eq!(fake.peek(&loc), Some(pcdeck_core::winset::backend::RegValue::Dword(0)), "값은 쓰였다");
    let back = revert(&e, &db, row.change_id);
    assert_eq!((back.rows[0].result, back.rows[0].broadcast_failed), (ChangeResult::Ok, true), "되돌리기도 같은 규칙");
}

/// AC-78 의 `user_api` 판: 쓰기 성공·값 그대로 → `not_applied`(성공으로 세지 않음).
#[test]
fn user_api_write_without_effect_is_not_applied() {
    let db = common::open_test_db("winset-uapi-noeffect");
    let fake = FakeBackend::new();
    fake.user_no_effect(UserOp::ClientAreaAnimation);
    let e = Engine::new(fake.clone()).unwrap();
    let out = apply(&e, &db, ux::UI_EFFECTS.key, "off");
    assert_eq!((out.rows[0].result, out.counts.ok_count), (ChangeResult::NotApplied, 0));
    assert!(fake.writes().contains(&Write::User { op: UserOp::ClientAreaAnimation, value: 0 }), "쓰기는 호출됐다");
}

/// 쓰기 도중 실패: 그 행에서 먼저 쓴 자리는 전 값으로 돌려 둔다(고정 키 → 필터 키에서 실패 → 고정 키 원래대로).
#[test]
fn user_api_write_failure_restores_earlier_writes_in_the_row() {
    let db = common::open_test_db("winset-uapi-fail");
    let fake = FakeBackend::new();
    let sticky = fake.peek_user_raw(UserStore::StickyKeys);
    fake.user_fail_set(UserOp::FilterKeysHotkey, 5);
    let e = Engine::new(fake.clone()).unwrap();
    let out = apply(&e, &db, perf::ACCESSIBILITY_HOTKEYS.key, "off");
    assert_eq!((out.rows[0].result, out.rows[0].error_code.as_deref()), (ChangeResult::Failed, Some("5")));
    assert_eq!(fake.peek_user_raw(UserStore::StickyKeys), sticky, "먼저 쓴 고정 키는 되돌려 둠");
}

/// 지금 값을 읽지 못하면 바꾸지 않는다(되돌릴 값 없이 쓰지 않음).
#[test]
fn user_api_read_failure_blocks_the_row_without_writes() {
    let db = common::open_test_db("winset-uapi-readfail");
    let fake = FakeBackend::new();
    fake.user_fail_read(UserOp::WinArranging, 87);
    let e = Engine::new(fake.clone()).unwrap();
    let out = apply(&e, &db, custom_shell::WINDOW_ARRANGING.key, "off");
    assert_eq!((out.rows[0].result, out.rows[0].error_code.as_deref()), (ChangeResult::Failed, Some("87")));
    assert!(fake.writes().is_empty());
    // 문서 범위 밖 값은 가짜 뒷단도 OS 흉내 전에 거부
    assert!(fake.user_set(UserOp::KeyboardSpeed, 32).is_err() && fake.user_set(UserOp::StickyKeysHotkey, 1).is_err());
}

/// T6(변조된 전 값): `user_api` 전 값은 그 하위 동작의 이름·문서 범위만 받는다.
#[test]
fn tampered_user_api_values_are_refused() {
    let one = |item: &'static Item| item.actions_of(Scope::User);
    let ext = one(&custom_shell::FILE_EXTENSIONS);
    assert!(value::decode(&ext, r#"{"shell":1}"#).is_some());
    for bad in [r#"{"shell":2}"#, r#"{"spi":1}"#, r#"{"absent":true}"#, r#"{"dword":1}"#, r#"{"shell":-1}"#] {
        assert!(value::decode(&ext, bad).is_none(), "{bad}");
    }
    let hk = one(&perf::ACCESSIBILITY_HOTKEYS);
    assert!(value::decode(&hk, r#"[{"spi_flags":4},{"spi_flags":0},{"spi_flags":4}]"#).is_some());
    assert!(value::decode(&hk, r#"[{"spi_flags":1},{"spi_flags":0},{"spi_flags":4}]"#).is_none(), "단축키 비트 밖 값");
    assert!(value::decode(&hk, r#"[{"spi_flags":4},{"spi_flags":0}]"#).is_none(), "동작 수와 다름");
    let delay = one(&perf::KEYBOARD_REPEAT_DELAY);
    assert!(value::decode(&delay, r#"{"spi":3}"#).is_some() && value::decode(&delay, r#"{"spi":4}"#).is_none());
}

/// 정적 검사 반증: `user_api` 는 사용자 몫만, 연산은 문서 범위 안 `Set(Dword)`·`SetNumber` 만, 숫자 범위도 문서 안.
#[test]
fn static_check_refuses_malformed_user_api_items() {
    let leak = |items: Vec<Item>| -> &'static [Item] { Box::leak(items.into_boxed_slice()) };
    let whats = |items: &'static [Item]| check_catalog(items).into_iter().map(|i| i.what).collect::<Vec<_>>();
    static MACHINE: &[Action] = &[Action { scope: Scope::Machine, target: Target::UserApi(UserOp::UiEffects), ops: &[("on", Op::Set(RegData::Dword(1))), ("off", Op::Set(RegData::Dword(0)))] }];
    let w = whats(leak(vec![Item { actions: MACHINE, scope: pcdeck_core::winset::catalog::ItemScope::Machine, ..ux::UI_EFFECTS }]));
    assert!(w.contains(&"user_api is user scope only"), "{w:?}");
    static DELETE: &[Action] = &[Action { scope: Scope::User, target: Target::UserApi(UserOp::UiEffects), ops: &[("on", Op::Delete), ("off", Op::Set(RegData::Dword(2)))] }];
    let w = whats(leak(vec![Item { actions: DELETE, ..ux::UI_EFFECTS }]));
    assert!(w.contains(&"user_api operations are Set(Dword) and SetNumber only (within the documented range)"), "{w:?}");
    let w = whats(leak(vec![Item { value: ValueSpec::Number { min: 0, max: 4, step: 1, unit: "" }, ..perf::KEYBOARD_REPEAT_DELAY }]));
    assert!(w.contains(&"user_api number range outside the documented range"), "{w:?}");
    static MISSING: &[Action] = &[Action { scope: Scope::User, target: Target::UserApi(UserOp::UiEffects), ops: &[("on", Op::Set(RegData::Dword(1)))] }];
    let w = whats(leak(vec![Item { actions: MISSING, ..ux::UI_EFFECTS }]));
    assert!(w.contains(&"registry action missing a direction operation"), "{w:?}");
    static HKLM_NOTIFY: &[Action] = &[Action {
        scope: Scope::User,
        target: Target::RegistryNotify(RegLocation { root: RegRoot::LocalMachine, path: "Software\\x", name: "y" }),
        ops: &[("on", Op::Set(RegData::Dword(1))), ("off", Op::Set(RegData::Dword(0)))],
    }];
    let w = whats(leak(vec![Item { actions: HKLM_NOTIFY, ..ux::UI_EFFECTS }]));
    assert!(w.contains(&"user-scope action outside HKCU"), "{w:?}");
    assert_eq!(check_catalog(ITEMS), Vec::new(), "실제 카탈로그는 통과");
}
