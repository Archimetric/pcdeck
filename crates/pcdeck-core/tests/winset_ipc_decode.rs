//! R9-T3 IPC 명령 해석 — 모든 명령의 인자 모양, 모르는 키·허용 밖 값의 `INVALID_REQUEST`(불변식 5), 다른 묶음 통과, 구현하지 않는 이름의
//! `UNSUPPORTED_TYPE`. 엔진·DB 를 만나지 않는다.

use pcdeck_core::error::ErrorCode;
use pcdeck_core::i18n::Lang;
use pcdeck_core::ipc::winset::{RevertTarget, RiskTarget, WinsetCommand, WinsetRequest};
use pcdeck_core::winset::Selection;

fn dec(cmd: &str, args: &str) -> Result<Option<WinsetCommand>, ErrorCode> {
    let text = format!(r#"{{"v":1,"id":1,"cmd":"{cmd}","args":{args}}}"#);
    WinsetRequest::decode(&text).map(|r| r.map(|r| r.command)).map_err(|e| e.error.code)
}

// ---------------------------------------------------------------- 해석

#[test]
fn decode_accepts_every_command_shape() {
    let ok = |cmd: &str, args: &str| dec(cmd, args).unwrap().unwrap();
    assert_eq!(ok("winset.catalog", "{}"), WinsetCommand::Catalog);
    assert_eq!(ok("winset.status", "{}"), WinsetCommand::Status { category: None });
    assert!(matches!(ok("winset.status", r#"{"category":"privacy"}"#), WinsetCommand::Status { category: Some(_) }));
    assert_eq!(
        ok("winset.preview", r#"{"items":[{"key":"a","direction":"on"},{"key":"b","direction":"set","number":15}]}"#),
        WinsetCommand::Preview {
            items: vec![
                Selection { key: "a".into(), direction: "on".into(), number: None },
                Selection { key: "b".into(), direction: "set".into(), number: Some(15) }
            ]
        }
    );
    assert_eq!(
        ok("winset.confirm_risk", r#"{"preview_token":"t","keys":["a"]}"#),
        WinsetCommand::ConfirmRisk { target: RiskTarget::Preview("t".into()), keys: vec!["a".into()] }
    );
    assert_eq!(
        ok("winset.confirm_risk", r#"{"revert":{"batch_id":3},"keys":["a"]}"#),
        WinsetCommand::ConfirmRisk { target: RiskTarget::Revert(RevertTarget::Batch(3)), keys: vec!["a".into()] }
    );
    assert_eq!(
        ok("winset.apply", r#"{"preview_token":"t","risk_token":"r","restore_point":"skip"}"#),
        WinsetCommand::Apply { preview_token: "t".into(), risk_token: Some("r".into()) }
    );
    assert_eq!(ok("winset.apply", r#"{"preview_token":"t"}"#), WinsetCommand::Apply { preview_token: "t".into(), risk_token: None });
    assert_eq!(ok("winset.history", "{}"), WinsetCommand::History { limit: 50, revertible_only: false });
    assert_eq!(
        ok("winset.history", r#"{"filter":{"limit":7,"revertible_only":true}}"#),
        WinsetCommand::History { limit: 7, revertible_only: true }
    );
    assert_eq!(ok("winset.revert", r#"{"change_ids":[1,2]}"#), WinsetCommand::Revert { target: RevertTarget::Changes(vec![1, 2]), risk_token: None });
    assert_eq!(ok("winset.revert", r#"{"batch_id":4,"risk_token":"r"}"#), WinsetCommand::Revert { target: RevertTarget::Batch(4), risk_token: Some("r".into()) });
    assert_eq!(ok("winset.revert", r#"{"all":true}"#), WinsetCommand::Revert { target: RevertTarget::All, risk_token: None });
    assert_eq!(ok("winset.mark_revert_done", r#"{"change_id":9}"#), WinsetCommand::MarkRevertDone { change_id: 9 });
    assert_eq!(ok("i18n.table", "{}"), WinsetCommand::I18nTable { lang: None });
    assert_eq!(ok("i18n.table", r#"{"lang":"en"}"#), WinsetCommand::I18nTable { lang: Some(Lang::En) });
    // R13 T-C: 되돌려짐 목록·무시 + 미리보기의 `reapply` 형
    assert_eq!(ok("winset.drift_list", "{}"), WinsetCommand::DriftList);
    assert_eq!(ok("winset.drift_dismiss", r#"{"change_ids":[3,4]}"#), WinsetCommand::DriftDismiss { change_ids: vec![3, 4] });
    assert_eq!(ok("winset.preview", r#"{"reapply":[7]}"#), WinsetCommand::PreviewReapply { change_ids: vec![7] });
    assert_eq!(WinsetCommand::PreviewReapply { change_ids: vec![7] }.name(), "winset.preview");
    assert_eq!(WinsetCommand::NAMES.len(), 11);
    for n in WinsetCommand::NAMES {
        assert!(pcdeck_core::ipc::winset::is_winset_family(n));
    }
}

#[test]
fn decode_rejects_unknown_keys_and_bad_values_as_invalid_request() {
    let bad: &[(&str, &str)] = &[
        ("winset.catalog", r#"{"x":1}"#),
        ("winset.status", r#"{"category":"nope"}"#),
        ("winset.status", r#"{"category":7}"#),
        ("winset.status", r#"{"y":1}"#),
        ("winset.preview", "{}"),
        ("winset.preview", r#"{"items":[]}"#),
        ("winset.preview", r#"{"items":"a"}"#),
        ("winset.preview", r#"{"items":[{"key":"a"}]}"#),
        ("winset.preview", r#"{"items":[{"key":"a","direction":"on","path":"HKCU"}]}"#),
        ("winset.preview", r#"{"items":[{"key":"a","direction":"on","number":"5"}]}"#),
        ("winset.preview", r#"{"items":[{"key":"","direction":"on"}]}"#),
        ("winset.preview", r#"{"items":[1]}"#),
        ("winset.preview", r#"{"items":[{"key":"a","direction":"on"}],"actor":"remote"}"#),
        ("winset.confirm_risk", r#"{"keys":["a"]}"#),
        ("winset.confirm_risk", r#"{"preview_token":"t","keys":[]}"#),
        ("winset.confirm_risk", r#"{"preview_token":"t","keys":[1]}"#),
        ("winset.confirm_risk", r#"{"preview_token":"t","revert":{"all":true},"keys":["a"]}"#),
        ("winset.confirm_risk", r#"{"revert":{"all":true,"batch_id":1},"keys":["a"]}"#),
        ("winset.apply", "{}"),
        ("winset.apply", r#"{"preview_token":""}"#),
        ("winset.apply", r#"{"preview_token":"t","restore_point":"create"}"#),
        ("winset.apply", r#"{"preview_token":"t","trigger":"auto"}"#),
        ("winset.history", r#"{"filter":{"limit":0}}"#),
        ("winset.history", r#"{"filter":{"limit":201}}"#),
        ("winset.history", r#"{"filter":{"limit":"5"}}"#),
        ("winset.history", r#"{"filter":{"x":1}}"#),
        ("winset.history", r#"{"filter":[]}"#),
        ("winset.history", r#"{"limit":5}"#),
        ("winset.revert", "{}"),
        ("winset.revert", r#"{"change_ids":[]}"#),
        ("winset.revert", r#"{"change_ids":[0]}"#),
        ("winset.revert", r#"{"change_ids":[1],"batch_id":1}"#),
        ("winset.revert", r#"{"all":false}"#),
        ("winset.revert", r#"{"batch_id":-1}"#),
        ("winset.mark_revert_done", "{}"),
        ("winset.mark_revert_done", r#"{"change_id":0}"#),
        ("winset.drift_list", r#"{"all":true}"#),
        ("winset.drift_dismiss", "{}"),
        ("winset.drift_dismiss", r#"{"change_ids":[]}"#),
        ("winset.drift_dismiss", r#"{"change_ids":[0]}"#),
        ("winset.drift_dismiss", r#"{"change_ids":[1,1]}"#),
        ("winset.drift_dismiss", r#"{"change_ids":[1],"all":true}"#),
        ("winset.preview", r#"{"reapply":[]}"#),
        ("winset.preview", r#"{"reapply":[1],"items":[{"key":"a","direction":"on"}]}"#),
        ("winset.preview", r#"{"reapply":["1"]}"#),
        ("winset.preview", r#"{"reapply":[2,2]}"#),
        ("i18n.table", r#"{"lang":"fr"}"#),
        ("i18n.table", r#"{"lang":"auto"}"#),
        ("i18n.table", r#"{"x":1}"#),
    ];
    for (cmd, args) in bad {
        assert_eq!(dec(cmd, args), Err(ErrorCode::InvalidRequest), "{cmd} {args}");
    }
}

#[test]
fn decode_leaves_other_families_alone_and_refuses_unimplemented_names() {
    assert_eq!(dec("overview.get", "{}"), Ok(None));
    assert_eq!(dec("modes.list", "{}"), Ok(None));
    assert_eq!(dec("config.set", "{}"), Ok(None));
    // 03 이 이름을 적었지만 R9 에 없는 것 + 모르는 이름
    for cmd in ["winset.restore_point_create", "winset.nope", "i18n.nope"] {
        assert_eq!(dec(cmd, "{}"), Err(ErrorCode::UnsupportedType), "{cmd}");
    }
    // 봉투 오류는 그대로
    let e = WinsetRequest::decode(r#"{"v":2,"id":1,"cmd":"winset.catalog"}"#).unwrap_err();
    assert_eq!(e.error.code, ErrorCode::UnsupportedVersion);
    assert!(WinsetCommand::I18nTable { lang: None }.is_instant() && !WinsetCommand::Catalog.is_instant());
}
