//! R3-T3 — 정리 실행(D-6): 미리보기 토큰 → 의도 먼저 → 재검증 → 잠금 탐침 → 동작 → 결과·`cleanup_event`. 모두 시험 트리
//! (`%TEMP%\pcdeck-r3\<실행ID>\`) 안, 시험 모드 주입 루트. 지우기는 제품 기능(`exec`)만 한다 — 시험은 지우지 않는다.

#[path = "storage_exec_support.rs"]
mod xs;

use pcdeck_core::storage::exec::{ExecError, execute_token};
use pcdeck_core::storage::preview::{self, TEXT_IRREVERSIBLE};
use pcdeck_core::storage::quarantine::vault::TEXT_SAME_DRIVE;
use pcdeck_core::storage::types::ItemResult;
use xs::support::{Env, age_tree, days_ago, mkdir, now, rows, set_mtime, write};
use xs::*;

/// `%TEMP%`(주입) 아래 오래된 폴더·파일, 새 폴더, 잠글 폴더.
fn temp_fixture(name: &str) -> Env {
    let env = Env::new(name);
    let t = env.temp().to_path_buf();
    fill(&t.join("old-dir"), 3);
    write(&t.join("old-dir").join("sub").join("깊은 파일.txt"), b"deep");
    write(&t.join("old.tmp"), b"old file");
    fill(&t.join("locked-dir"), 2);
    fill(&t.join("new-dir"), 1);
    age_tree(&t.join("old-dir"), days_ago(5));
    set_mtime(&t.join("old.tmp"), days_ago(5));
    age_tree(&t.join("locked-dir"), days_ago(5));
    env
}

#[test]
fn deletes_old_temp_items_and_logs_cleanup_event() {
    let env = temp_fixture("exec-ok");
    let ctx = env.ctx();
    let scan = scan_rules(&env, &ctx);
    let t = env.temp().to_path_buf();
    let ids = [item_id(&env, scan, &t.join("old-dir")), item_id(&env, scan, &t.join("old.tmp"))];
    let mut book = preview::new_book();
    let pv = preview_items(&env, None, &mut book, scan, &ids);
    assert_eq!(pv.totals.irreversible_count, 2, "되돌릴 수 없는 항목 수(F-03.6 확인 대화)");
    assert!(pv.items.iter().all(|i| !i.reversible && i.warn_ko().contains(&TEXT_IRREVERSIBLE)));
    assert!(!pv.needs_quarantine_root, "삭제만이면 보관함 불필요");
    let out = run(&env, &ctx, None, &mut book, &pv.token, &deps(None, false));
    assert_eq!(out.ok_count, 2, "{out:#?}");
    assert!(!exists(&t.join("old-dir")) && !exists(&t.join("old.tmp")));
    assert!(exists(&t.join("new-dir")) && exists(&t.join("locked-dir")), "고르지 않은 항목은 그대로");
    for id in ids {
        let (r, d, _, a) = item_result(&env, id);
        assert_eq!((r.as_deref(), d, a.as_deref()), (Some("ok"), None, Some("deleted")));
    }
    assert_eq!(count(&env, "SELECT COUNT(*) FROM event_log WHERE kind = 'cleanup_event'"), 1);
    let detail: String =
        env.db.conn().query_row("SELECT detail_json FROM event_log WHERE kind = 'cleanup_event'", [], |r| r.get(0)).unwrap();
    assert!(detail.contains("\"ok_count\":2") && !detail.contains('\\'), "경로 없음: {detail}");
    // 토큰은 1회용
    let again = execute_token(env.db.conn(), &ctx, None, &mut book, &pv.token, &deps(None, false), now());
    assert!(matches!(again, Err(ExecError::PreviewExpired)));
}

#[test]
fn new_temp_item_is_not_selectable_and_preview_refuses_it() {
    let env = temp_fixture("exec-new");
    let ctx = env.ctx();
    let scan = scan_rules(&env, &ctx);
    let id = item_id(&env, scan, &env.temp().join("new-dir"));
    let mut book = preview::new_book();
    let r = preview::preview(env.db.conn(), None, &mut book, scan, &[id], now());
    assert!(matches!(r, Err(preview::PreviewError::Invalid("not_selectable"))), "{r:?}");
}

/// AC-12: 미리보기 뒤 수정한 항목은 `changed_since_preview` 로 건너뛰고 나머지는 진행.
#[test]
fn ac12_changed_after_preview_is_skipped_rest_proceeds() {
    let env = temp_fixture("exec-ac12");
    let ctx = env.ctx();
    let scan = scan_rules(&env, &ctx);
    let t = env.temp().to_path_buf();
    let ids = [item_id(&env, scan, &t.join("old-dir")), item_id(&env, scan, &t.join("old.tmp"))];
    let mut book = preview::new_book();
    let pv = preview_items(&env, None, &mut book, scan, &ids);
    write(&t.join("old-dir").join("파일-0.bin"), b"changed after preview");
    set_mtime(&t.join("old-dir").join("파일-0.bin"), days_ago(5)); // 시각은 그대로 오래되게 — 크기 변화만으로 잡는다
    let out = run(&env, &ctx, None, &mut book, &pv.token, &deps(None, false));
    assert_eq!((out.changed_count, out.ok_count), (1, 1), "{out:#?}");
    assert_eq!(item_result(&env, ids[0]).0.as_deref(), Some("changed_since_preview"));
    assert!(exists(&t.join("old-dir").join("파일-0.bin")), "바뀐 항목은 손대지 않음");
    assert!(!exists(&t.join("old.tmp")));
}

/// §8.4 정리 재검증: 미리보기 뒤 항목이 사라지거나 안에 정션이 생기면 `changed_since_preview`, 정션 대상은 그대로.
#[test]
fn deleted_or_junction_inserted_after_preview_is_changed() {
    let env = temp_fixture("exec-junction");
    let outside = env.tree.join("outside-target");
    fill(&outside, 2);
    let ctx = env.ctx();
    let scan = scan_rules(&env, &ctx);
    let t = env.temp().to_path_buf();
    let id = item_id(&env, scan, &t.join("old-dir"));
    let mut book = preview::new_book();
    let pv = preview_items(&env, None, &mut book, scan, &[id]);
    xs::support::junction(&t.join("old-dir").join("link"), &outside);
    age_tree(&t.join("old-dir"), days_ago(5));
    let out = run(&env, &ctx, None, &mut book, &pv.token, &deps(None, false));
    let r = item_result(&env, id).0;
    assert!(matches!(r.as_deref(), Some("changed_since_preview" | "refused_path")), "{r:?} {out:#?}");
    assert_eq!(out.ok_count, 0);
    assert!(exists(&outside.join("파일-0.bin")) && exists(&outside.join("파일-1.bin")), "정션 대상(루트 밖) 불변");
    assert!(exists(&t.join("old-dir").join("파일-1.bin")), "항목도 그대로");
}

/// K-49 ③ / AC-47: `user_temp` 폴더 안에 잠긴 파일이 하나라도 있으면 폴더 통째로 건너뜀(`locked`), 파일 불변.
#[test]
fn locked_file_skips_whole_temp_folder() {
    let env = temp_fixture("exec-locked");
    let ctx = env.ctx();
    let scan = scan_rules(&env, &ctx);
    let t = env.temp().to_path_buf();
    let id = item_id(&env, scan, &t.join("locked-dir"));
    let mut book = preview::new_book();
    let pv = preview_items(&env, None, &mut book, scan, &[id]);
    let _hold = lock(&t.join("locked-dir").join("파일-1.bin"));
    let out = run(&env, &ctx, None, &mut book, &pv.token, &deps(None, false));
    assert_eq!(out.locked_count, 1, "{out:#?}");
    assert_eq!(item_result(&env, id).0.as_deref(), Some("locked"));
    assert!(exists(&t.join("locked-dir").join("파일-0.bin")), "잠기지 않은 형제도 남는다(통째로 건너뜀)");
}

/// D-4 캐시 규칙: 경과일 넘은 파일만 지우고 새 파일·캐시 폴더 자체는 남긴다. 잠긴 오래된 파일은 남기고 `ok` + `partial_locked`.
#[test]
fn cache_rule_deletes_only_old_files_and_keeps_locked() {
    let env = Env::new("exec-cache");
    let npm = env.local().join("npm-cache");
    fill(&npm.join("_cacache").join("content"), 3);
    write(&npm.join("_cacache").join("locked.bin"), b"held by tool");
    age_tree(&npm, days_ago(10));
    write(&npm.join("_cacache").join("fresh.bin"), b"new");
    set_mtime(&npm.join("_cacache").join("fresh.bin"), now() - 60_000);
    // 파일을 만들면 부모 폴더 시각이 바뀌는데 열거(부모 색인)에는 늦게 반영된다(NTFS) — 시험은 폴더 시각을 명시해 고정한다.
    set_mtime(&npm.join("_cacache"), days_ago(10));
    let ctx = env.ctx();
    let scan = scan_rules(&env, &ctx);
    let id = item_id(&env, scan, &npm);
    let mut book = preview::new_book();
    let pv = preview_items(&env, None, &mut book, scan, &[id]);
    let _hold = lock(&npm.join("_cacache").join("locked.bin"));
    let out = run(&env, &ctx, None, &mut book, &pv.token, &deps(None, false));
    let (r, d, _, _) = item_result(&env, id);
    assert_eq!((r.as_deref(), d.as_deref()), (Some("ok"), Some("partial_locked")), "{out:#?}");
    assert!(exists(&npm), "캐시 폴더 자체는 남긴다");
    assert!(exists(&npm.join("_cacache").join("fresh.bin")), "새 파일 남김");
    assert!(exists(&npm.join("_cacache").join("locked.bin")), "잠긴 파일 남김");
    assert!(!exists(&npm.join("_cacache").join("content").join("파일-0.bin")), "오래된 파일 지움");
}

/// AC-13·D-5: 직접 삭제 규칙에 맞지 않는 경로(DB 에 위조한 `delete_regenerable` 항목 행 — 프로필의 문서 폴더·허용 루트 밖)는
/// 실행해도 거부되고 대상 파일은 그대로다.
#[test]
fn forged_delete_rows_are_refused_and_targets_untouched() {
    let env = Env::new("exec-forged");
    let docs = env.profile().join("Documents").join("중요");
    fill(&docs, 2);
    age_tree(&docs, days_ago(400));
    let outside = env.tree.join("outside-roots");
    fill(&outside, 1);
    age_tree(&outside, days_ago(400));
    // DB 위조: 내장 직접 삭제 규칙 행을 문서 폴더로 바꿈(D-5 — 효과 없어야 함)
    env.db.conn().execute("UPDATE cleanup_rules SET path_pattern = ?1 WHERE rule_key = 'npm_cache'", [docs.to_str().unwrap()]).unwrap();
    let ctx = env.ctx();
    env.db.conn().execute("INSERT INTO cleanup_scans (started_at_ms, scope, status) VALUES (1, 'rules', 'done')", []).unwrap();
    let scan = env.db.conn().last_insert_rowid();
    let npm_rule = xs::support::rule_id(&env.db, "npm_cache");
    let mut ids = Vec::new();
    for p in [&docs, &outside] {
        env.db
            .conn()
            .execute(
                "INSERT INTO cleanup_items (scan_id, rule_id, path, category, size_bytes, last_modified_at_ms, proposed_action, recommended)
                 VALUES (?1, ?2, ?3, 'regenerable', 1, 1, 'delete_regenerable', 1)",
                rusqlite::params![scan, npm_rule, p.to_str().unwrap()],
            )
            .unwrap();
        ids.push(env.db.conn().last_insert_rowid());
    }
    let mut book = preview::new_book();
    let pv = preview_items(&env, None, &mut book, scan, &ids);
    let out = run(&env, &ctx, None, &mut book, &pv.token, &deps(None, false));
    assert_eq!(out.ok_count, 0, "{out:#?}");
    for id in &ids {
        let r = item_result(&env, *id).0;
        assert!(matches!(r.as_deref(), Some("refused_path" | "changed_since_preview")), "{r:?}");
    }
    assert!(exists(&docs.join("파일-0.bin")) && exists(&docs.join("파일-1.bin")));
    assert!(exists(&outside.join("파일-0.bin")));
}

/// 격리 실행(B 규칙 `dev_build_outputs`) + AC-11 같은 드라이브 문구 + 보관함 없으면 `QUARANTINE_ROOT_REQUIRED`.
#[test]
fn quarantine_item_via_exec_and_same_drive_notice() {
    let env = Env::new("exec-quarantine");
    let proj = env.profile().join("proj");
    write(&proj.join("package.json"), b"{}");
    fill(&proj.join("node_modules").join("left-pad"), 3);
    age_tree(&proj, days_ago(40));
    let ctx = env.ctx();
    let scan = scan_large(&env, &ctx);
    let nm = proj.join("node_modules");
    let id = item_id(&env, scan, &nm);
    let before = dir_hash(&nm);
    let mut book = preview::new_book();
    // 보관함 없음 — 미리보기는 오류가 아니라 고르기 표시, 실행은 거부(기록 0)
    let pv0 = preview_items(&env, None, &mut book, scan, &[id]);
    assert!(pv0.needs_quarantine_root);
    let r = execute_token(env.db.conn(), &ctx, None, &mut book, &pv0.token, &deps(None, false), now());
    assert!(matches!(r, Err(ExecError::QuarantineRootRequired)));
    assert_eq!(item_result(&env, id).3, None, "거부 시 의도도 기록하지 않음");
    let v = vault(&env);
    let pv = preview_items(&env, Some(&v), &mut book, scan, &[id]);
    let it = &pv.items[0];
    assert!(it.reversible && it.same_volume == Some(true));
    assert!(it.warn_ko().contains(&TEXT_SAME_DRIVE), "AC-11 문구");
    assert_eq!(pv.totals.freed_now_bytes, 0, "같은 드라이브 격리는 공간을 즉시 늘리지 않음");
    let out = run(&env, &ctx, Some(&v), &mut book, &pv.token, &deps(None, false));
    assert_eq!(out.ok_count, 1, "{out:#?}");
    let (r, _, ledger_id, a) = item_result(&env, id);
    assert_eq!((r.as_deref(), a.as_deref()), (Some("ok"), Some("quarantined")));
    let row = ledger_row(&env, ledger_id.unwrap());
    assert_eq!(row.state.map(|s| s.as_str()), Some("source_removed"));
    assert_eq!(row.content_hash.as_deref(), Some(before.as_str()), "격리본 해시 = 원본 해시");
    assert!(row.quarantine_path.starts_with("\\\\?\\Volume{"), "볼륨 GUID 경로로 저장(F-03.20)");
    assert!(!exists(&nm));
    assert!(exists(&proj.join("package.json")));
    assert_eq!(count(&env, "SELECT COUNT(*) FROM event_log WHERE kind = 'quarantine_event'"), 1);
    let _ = rows(&env.db, scan);
}

/// 지적 29: 실행 중 취소 — 항목 사이에서 멈춘다. 남은 항목은 손대지 않고 `skipped` 로 결과 칸을 채운다(재시작 복구 대상 아님).
#[test]
fn cancel_between_items_skips_the_rest() {
    use pcdeck_core::storage::exec::ExecDeps;
    use pcdeck_core::storage::fault::{FaultHook, FaultPoint};
    use pcdeck_core::storage::scan::CancelToken;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let env = temp_fixture("exec-cancel");
    let ctx = env.ctx();
    let scan = scan_rules(&env, &ctx);
    let t = env.temp().to_path_buf();
    let paths = [t.join("old-dir"), t.join("old.tmp")];
    let ids = [item_id(&env, scan, &paths[0]), item_id(&env, scan, &paths[1])];
    let mut book = preview::new_book();
    let pv = preview_items(&env, None, &mut book, scan, &ids);
    let cancel = CancelToken::new();
    let signal = cancel.clone();
    let seen = AtomicUsize::new(0);
    // 두 번째 항목 직전에 사용자가 [취소]를 누른다.
    let hook: FaultHook = Box::new(move |p| {
        if matches!(p, FaultPoint::BeforeItemAction(_)) && seen.fetch_add(1, Ordering::SeqCst) == 1 {
            signal.cancel();
        }
        false
    });
    let d = ExecDeps { cancel: Some(&cancel), ..deps(Some(&hook), false) };
    let out = run(&env, &ctx, None, &mut book, &pv.token, &d);
    assert_eq!((out.ok_count, out.skipped_count), (1, 1), "{out:#?}");
    let skipped = out.items.iter().find(|o| o.result == ItemResult::Skipped).unwrap().item_id;
    let kept = if skipped == ids[0] { &paths[0] } else { &paths[1] };
    let gone = if skipped == ids[0] { &paths[1] } else { &paths[0] };
    assert!(exists(kept), "취소 뒤 항목은 손대지 않는다");
    assert!(!exists(gone), "취소 전 항목은 끝까지 처리");
    assert_eq!(item_result(&env, skipped).0.as_deref(), Some("skipped"));
    assert_eq!(count(&env, "SELECT COUNT(*) FROM cleanup_items WHERE executed_action IS NOT NULL AND result IS NULL"), 0, "복구 대상 없음");
    assert_eq!(count(&env, "SELECT COUNT(*) FROM event_log WHERE kind = 'cleanup_event'"), 1, "요약은 그대로 남긴다");
}

/// C-1 실제 읽기 모드에서는 실행이 OS 호출·기록 전에 거부된다.
#[test]
fn real_readonly_roots_refuse_execute_before_recording() {
    use pcdeck_core::home::RunMode;
    use pcdeck_core::storage::roots::StorageRoots;
    let env = temp_fixture("exec-readonly");
    let ctx = env.ctx();
    let scan = scan_rules(&env, &ctx);
    let id = item_id(&env, scan, &env.temp().join("old.tmp"));
    let mut book = preview::new_book();
    let pv = preview_items(&env, None, &mut book, scan, &[id]);
    let ro = StorageRoots::resolve_os(RunMode::Test, true, env.home.root()).unwrap();
    let ro_ctx = env.ctx_with(ro);
    let r = execute_token(env.db.conn(), &ro_ctx, None, &mut book, &pv.token, &deps(None, false), now());
    assert!(matches!(r, Err(ExecError::LocalRefused)));
    assert_eq!(item_result(&env, id).3, None);
    assert!(exists(&env.temp().join("old.tmp")));
    let _ = mkdir;
    let _ = ItemResult::Ok;
}
