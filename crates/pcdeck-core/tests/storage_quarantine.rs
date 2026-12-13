//! R3-T3 — 격리 보관함(D-8): 이동 2방식(같은 볼륨 이름 바꾸기 / 복사 → 해시 → 원본 제거 — 다른 볼륨은 시험 트리 밖에 둘
//! 수 없어 "복사 방식" 주입으로), 사이드카, 볼륨 GUID 경로, 복원(AC-14 — 덮어쓰지 않음), 보존·비우기(AC-15), 원장 점검
//! (AC-16), 분리(AC-43 주입), 금지 위치·ack. 보관함은 `<시험 트리>\vault`.

#[path = "storage_exec_support.rs"]
mod xs;

use pcdeck_core::settings::defs::QUARANTINE_ROOT_KEY;
use pcdeck_core::settings::store::{self as settings, AckOutcome};
use pcdeck_core::storage::fsops::remove::PURGE_CONFIRM_TEXT;
use pcdeck_core::storage::pathguard::normalize;
use pcdeck_core::storage::quarantine::check::{self, CheckOptions, MismatchKind};
use pcdeck_core::storage::quarantine::ledger::{self, note};
use pcdeck_core::storage::quarantine::r#move::{MoveRequest, quarantine_item};
use pcdeck_core::storage::quarantine::sidecar::{self, Method};
use pcdeck_core::storage::quarantine::vault::{self, Vault, VaultRefusal};
use pcdeck_core::storage::quarantine::{QuarantineError, QuarantineOptions, purge, restore};
use pcdeck_core::storage::types::LedgerState;
use std::path::Path;
use xs::support::{Env, now, write};
use xs::*;

fn put(env: &Env, v: &Vault, p: &Path, o: &QuarantineOptions<'_>) -> pcdeck_core::storage::quarantine::r#move::MoveOutcome {
    let n = normalize(p).unwrap();
    quarantine_item(env.db.conn(), v, MoveRequest { item_id: None, source: &n, size_bytes: 1 }, o, now()).unwrap()
}

fn state(env: &Env, id: i64) -> Option<LedgerState> {
    ledger_row(env, id).state
}

/// AC-14: 파일 1·폴더 1, 같은 볼륨(이름 바꾸기)·복사 방식, 원위치 비었음/점유 — 해시가 격리 전과 같고 덮어쓰지 않는다.
#[test]
fn ac14_quarantine_and_restore_both_methods_never_overwrite() {
    let env = Env::new("q-ac14");
    let v = vault(&env);
    for force_copy in [false, true] {
        let base = env.profile().join(if force_copy { "copy" } else { "rename" });
        let file = base.join("보고서 v1.docx");
        write(&file, "한글 내용".repeat(500).as_bytes());
        let dir = base.join("프로젝트 폴더");
        fill(&dir.join("하위"), 4);
        let fh = file_hash(&file);
        let dh = dir_hash(&dir);
        let o = opts(None, force_copy);
        let fo = put(&env, &v, &file, &o);
        let dout = put(&env, &v, &dir, &o);
        for (out, h) in [(&fo, &fh), (&dout, &dh)] {
            assert_eq!(out.state, LedgerState::SourceRemoved);
            assert_eq!(out.method, if force_copy { Method::Copy } else { Method::Rename });
            assert!(out.same_volume, "시험 트리 = 같은 볼륨(same_volume 칸은 실제 비교값)");
            let row = ledger_row(&env, out.ledger_id);
            assert_eq!(row.content_hash.as_deref(), Some(h.as_str()));
            assert!(exists(&row.payload_path()));
            let sc = sidecar::read(&row.item_dir().unwrap()).unwrap();
            assert_eq!((sc.ledger_id, sc.content_hash.as_deref()), (out.ledger_id, Some(h.as_str())), "사이드카에 해시(갱신됨)");
            assert!(row.retention_until_ms == Some(row.moved_at_ms + 30 * 86_400_000), "보존 30일");
        }
        assert!(!exists(&file) && !exists(&dir));
        // 파일: 원위치 비었음 → 원위치
        let r = restore::restore(env.db.conn(), fo.ledger_id, &env.roots(), &o, now()).unwrap();
        assert!(!r.renamed);
        assert_eq!(file_hash(&file), fh);
        assert_eq!(state(&env, fo.ledger_id), Some(LedgerState::Restored));
        // 폴더: 원위치 점유 → 새 이름, 점유한 것은 그대로
        fill(&dir, 1);
        let occupant = file_hash(&dir.join("파일-0.bin"));
        let r = restore::restore(env.db.conn(), dout.ledger_id, &env.roots(), &o, now()).unwrap();
        assert!(r.renamed);
        let restored = base.join("프로젝트 폴더 (복원 1)");
        assert_eq!(Path::new(&r.restore_path), restored);
        assert_eq!(dir_hash(&restored), dh);
        assert_eq!(file_hash(&dir.join("파일-0.bin")), occupant, "덮어쓰지 않음");
        let row = ledger_row(&env, dout.ledger_id);
        assert_eq!(row.restore_path.as_deref(), Some(restored.to_str().unwrap()));
        assert!(!exists(&row.payload_path()), "복원 뒤 보관함에 사본 없음");
    }
    assert_eq!(count(&env, "SELECT COUNT(*) FROM event_log WHERE kind = 'quarantine_event'"), 8);
}

/// 긴 경로(>260, 한글)·읽기 전용 파일도 격리·복원 왕복(복사 방식은 읽기 전용 사본을 비우기·원본 제거에서 지운다).
#[test]
fn long_korean_path_and_readonly_round_trip() {
    let env = Env::new("q-long");
    let v = vault(&env);
    let mut deep = env.profile().join("긴경로");
    for i in 0..12 {
        deep = deep.join(format!("가나다라마바사아자차카타파하-{i:02}"));
    }
    let f = deep.join("읽기 전용.txt");
    write(&f, b"readonly");
    let mut perm = std::fs::metadata(&f).unwrap().permissions();
    perm.set_readonly(true);
    std::fs::set_permissions(&f, perm).unwrap();
    assert!(f.to_str().unwrap().chars().count() > 260);
    let root = env.profile().join("긴경로");
    let h = dir_hash(&root);
    let o = opts(None, true);
    let out = put(&env, &v, &root, &o);
    assert_eq!(out.state, LedgerState::SourceRemoved, "읽기 전용 원본도 확인 뒤 제거");
    assert!(!exists(&root));
    restore::restore(env.db.conn(), out.ledger_id, &env.roots(), &o, now()).unwrap();
    assert_eq!(dir_hash(&root), h);
}

/// AC-15: 보존 기간(시험 1분)이 지나면 "영구 삭제 후보" 배지만, 파일 그대로. 확인 문구가 다르면 비우지 않는다.
#[test]
fn ac15_retention_badge_only_and_purge_needs_confirm_text() {
    let env = Env::new("q-ac15");
    let v = vault(&env);
    let f = env.profile().join("old.iso");
    write(&f, b"iso");
    let o = QuarantineOptions { retention_ms: 60_000, ..QuarantineOptions::default() };
    let out = put(&env, &v, &f, &o);
    let later = now() + 61_000;
    let rep = check::check(env.db.conn(), Some(&v), CheckOptions::default(), later).unwrap();
    assert_eq!(rep.purge_candidates, 1);
    assert_eq!(rep.mismatch_total(), 0, "{rep:?}");
    let list = check::list(env.db.conn(), 0, 50, later).unwrap();
    assert!(list[0].purge_candidate && list[0].restorable && list[0].purgeable);
    let row = ledger_row(&env, out.ledger_id);
    assert!(exists(&row.payload_path()), "시간 경과 자동 삭제 없음");
    let mut book = purge::new_book();
    let pv = purge::purge_preview(env.db.conn(), &mut book, &[out.ledger_id], later).unwrap();
    assert_eq!(pv.count, 1);
    let wrong = purge::purge(env.db.conn(), &mut book, &pv.token, "삭제", &env.roots(), &o, later);
    assert!(matches!(wrong, Err(QuarantineError::ConfirmText)));
    assert!(exists(&row.payload_path()));
    let done = purge::purge(env.db.conn(), &mut book, &pv.token, PURGE_CONFIRM_TEXT, &env.roots(), &o, later).unwrap();
    assert_eq!(done.purged, 1);
    assert!(!exists(&row.item_dir().unwrap()), "항목 폴더(격리본 + 사이드카) 비움");
    assert_eq!(state(&env, out.ledger_id), Some(LedgerState::Purged));
    let again = purge::purge(env.db.conn(), &mut book, &pv.token, PURGE_CONFIRM_TEXT, &env.roots(), &o, later);
    assert!(matches!(again, Err(QuarantineError::PreviewExpired)), "토큰 1회용");
}

/// AC-16: 원장 행 삭제 / 격리 파일 없음 / 격리 파일 내용 변조(같은 크기) → 모두 "원장 불일치", 파일·원장 자동 변경 없음.
#[test]
fn ac16_mismatches_reported_never_fixed() {
    let env = Env::new("q-ac16");
    let v = vault(&env);
    let mk = |name: &str| {
        let f = env.profile().join(name);
        write(&f, b"0123456789");
        put(&env, &v, &f, &QuarantineOptions::default())
    };
    let a = mk("a.bin");
    let b = mk("b.bin");
    let c = mk("c.bin");
    // a: 원장 행 삭제(시험 DB) → 장부 없는 폴더
    env.db.conn().execute("DELETE FROM quarantine_ledger WHERE id = ?1", [a.ledger_id]).unwrap();
    // b: 격리 파일이 없음 — 시험은 지우지 않으므로 원장이 가리키는 곳을 없는 이름으로 바꿔 같은 상황을 만든다
    let b_row = ledger_row(&env, b.ledger_id);
    let gone = format!("{}-없음", b_row.quarantine_path);
    env.db.conn().execute("UPDATE quarantine_ledger SET quarantine_path = ?2 WHERE id = ?1", rusqlite::params![b.ledger_id, gone]).unwrap();
    // c: 같은 크기로 내용 변조
    let c_row = ledger_row(&env, c.ledger_id);
    write(&c_row.payload_path(), b"9876543210");
    let snapshot = |env: &Env| -> Vec<(i64, String, Option<String>, Option<String>)> {
        let mut st = env.db.conn().prepare("SELECT id, state, content_hash, note FROM quarantine_ledger ORDER BY id").unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap().map(Result::unwrap).collect()
    };
    let before = snapshot(&env);
    let c_before = file_hash(&c_row.payload_path());
    let rep = check::check(env.db.conn(), Some(&v), CheckOptions::default(), now()).unwrap();
    assert_eq!((rep.missing_ledger, rep.missing_file, rep.hash_mismatch), (1, 1, 1), "{rep:?}");
    assert!(rep.details.iter().any(|m| m.ledger_id == a.ledger_id && m.kind == MismatchKind::MissingLedger));
    assert_eq!(snapshot(&env), before, "원장 자동 변경 없음");
    assert_eq!(file_hash(&c_row.payload_path()), c_before, "파일 자동 변경 없음");
    assert!(exists(&ledger_row(&env, c.ledger_id).payload_path()));
    assert_eq!(count(&env, "SELECT COUNT(*) FROM alerts WHERE rule_key = 'ledger_mismatch' AND severity = 'warn'"), 1);
    let detail: String = env.db.conn().query_row("SELECT detail_json FROM event_log WHERE kind = 'ledger_mismatch'", [], |r| r.get(0)).unwrap();
    assert!(detail.contains("\"hash_mismatch\":1") && detail.contains("\"missing_file\":1") && detail.contains("\"missing_ledger\":1"));
    // 쿨다운 24시간: 바로 다시 점검하면 새 알림 행 없이 생략 횟수만
    check::check(env.db.conn(), Some(&v), CheckOptions::default(), now()).unwrap();
    assert_eq!(count(&env, "SELECT COUNT(*) FROM alerts WHERE rule_key = 'ledger_mismatch'"), 1);
    assert_eq!(count(&env, "SELECT suppressed_count FROM alerts WHERE rule_key = 'ledger_mismatch'"), 1);
    // 변조된 격리본은 복원하지 않는다(restore_failed hash_mismatch)
    let r = restore::restore(env.db.conn(), c.ledger_id, &env.roots(), &QuarantineOptions::default(), now());
    assert!(matches!(r, Err(QuarantineError::HashMismatch)));
    assert_eq!(count(&env, "SELECT COUNT(*) FROM event_log WHERE kind = 'restore_failed'"), 1);
}

/// AC-43(주입): 원장의 볼륨이 연결되어 있지 않으면 불일치 0·`ledger_mismatch` 0, "분리됨" 따로, [복원] 비활성·거부.
/// 연결(실제 볼륨 id 로 되돌림)하면 다시 복원된다 — 드라이브 문자가 아니라 볼륨 GUID 로 찾는다.
#[test]
fn ac43_detached_volume_is_not_a_mismatch() {
    let env = Env::new("q-ac43");
    let v = vault(&env);
    let f = env.profile().join("usb에 둔 것.bin");
    write(&f, b"data");
    let out = put(&env, &v, &f, &QuarantineOptions::default());
    let row = ledger_row(&env, out.ledger_id);
    let real_vol = row.quarantine_volume_id.clone().unwrap();
    let fake = "\\\\?\\Volume{00000000-0000-0000-0000-00000000dead}\\";
    let fake_path = row.quarantine_path.replacen(&real_vol, fake, 1);
    env.db
        .conn()
        .execute("UPDATE quarantine_ledger SET quarantine_volume_id = ?2, quarantine_path = ?3 WHERE id = ?1", rusqlite::params![out.ledger_id, fake, fake_path])
        .unwrap();
    let rep = check::check(env.db.conn(), Some(&v), CheckOptions::default(), now()).unwrap();
    assert_eq!((rep.detached_rows, rep.mismatch_total()), (1, 0), "{rep:?}");
    assert_eq!(count(&env, "SELECT COUNT(*) FROM alerts WHERE rule_key = 'ledger_mismatch'"), 0);
    assert_eq!(count(&env, "SELECT COUNT(*) FROM alerts WHERE rule_key = 'quarantine_volume_detached' AND severity = 'info'"), 1);
    let list = check::list(env.db.conn(), 0, 10, now()).unwrap();
    assert!(!list[0].volume_attached && !list[0].restorable && !list[0].purgeable);
    let r = restore::restore(env.db.conn(), out.ledger_id, &env.roots(), &QuarantineOptions::default(), now());
    assert!(matches!(r, Err(QuarantineError::VolumeDetached)));
    let mut book = purge::new_book();
    assert!(matches!(purge::purge_preview(env.db.conn(), &mut book, &[out.ledger_id], now()), Err(QuarantineError::VolumeDetached)));
    // 다시 연결
    env.db
        .conn()
        .execute("UPDATE quarantine_ledger SET quarantine_volume_id = ?2, quarantine_path = ?3 WHERE id = ?1", rusqlite::params![out.ledger_id, real_vol, row.quarantine_path])
        .unwrap();
    assert!(check::list(env.db.conn(), 0, 10, now()).unwrap()[0].restorable, "매 요청 새로 판정(래치 없음)");
    restore::restore(env.db.conn(), out.ledger_id, &env.roots(), &QuarantineOptions::default(), now()).unwrap();
    assert!(exists(&f));
}

/// D-8 금지 위치 + `quarantine_root` ack(IF-08).
#[test]
fn vault_forbidden_locations_and_ack() {
    let env = Env::new("q-vault");
    let roots = env.roots();
    let refuse = |p: &Path| Vault::resolve(p.to_str().unwrap(), &roots, &[]).unwrap_err();
    assert_eq!(refuse(&env.temp().join("q")), VaultRefusal::InsideTemp);
    assert_eq!(refuse(&env.local().join("npm-cache").join("q")), VaultRefusal::InsideRulePath);
    assert_eq!(refuse(&env.tree), VaultRefusal::ContainsUserRoots, "프로필을 품는 곳");
    assert_eq!(refuse(Path::new("C:\\")), VaultRefusal::DriveRoot);
    assert_eq!(Vault::resolve("", &roots, &[]).unwrap_err(), VaultRefusal::Unset);
    assert_eq!(refuse(&env.tree.join("system").join("Windows").join("q")), VaultRefusal::InsideSystem);
    let v = vault(&env);
    assert!(!v.removable(), "시험 트리 드라이브 = 고정 내장");
    let bad = env.temp().join("q");
    let mut db = env.db;
    let good = env.tree.join("vault");
    settings::set(db.conn(), QUARANTINE_ROOT_KEY, good.to_str().unwrap(), now()).unwrap();
    assert_eq!(vault::ack_root(db.conn_mut(), &roots, &[], false, now()).unwrap(), AckOutcome::Applied);
    settings::set(db.conn(), QUARANTINE_ROOT_KEY, bad.to_str().unwrap(), now()).unwrap();
    assert!(matches!(vault::ack_root(db.conn_mut(), &roots, &[], false, now()), Err(vault::AckError::Refused(VaultRefusal::InsideTemp))));
    let e = settings::entry(db.conn(), QUARANTINE_ROOT_KEY).unwrap();
    assert!(matches!(e.state, Some(settings::ApplyState::Pending)), "거부된 값은 적용으로 치지 않음");
}

/// 지적 6·22: 복사 방식 격리에서 해시가 끝난 뒤(원본 제거 중) 원본 폴더로 옮겨 들어온 파일(이름 바꾸기 — 수정 시각 보존)과
/// 복사해 넣은 파일(수정 시각 보존)은 보관함 사본에 없으므로 지우지 않는다 — `verified` + `source_remove_partial` 로 남긴다.
#[test]
fn files_arriving_after_hash_are_kept_during_source_removal() {
    use pcdeck_core::storage::fault::{FaultHook, FaultPoint};
    use std::sync::atomic::{AtomicBool, Ordering};
    use xs::support::{days_ago, set_mtime};
    let env = Env::new("q-arrive");
    let v = vault(&env);
    let dir = env.profile().join("dist");
    fill(&dir, 2);
    fill(&dir.join("sub"), 2);
    let docs = env.profile().join("docs");
    let (moved_src, copied_src) = (docs.join("report.docx"), docs.join("notes.txt"));
    write(&moved_src, b"user report");
    write(&copied_src, b"user notes");
    set_mtime(&moved_src, days_ago(30));
    set_mtime(&copied_src, days_ago(30));
    let (moved_dst, copied_dst) = (dir.join("sub").join("report.docx"), dir.join("sub").join("notes.txt"));
    let (ms, md, cs, cd) = (moved_src.clone(), moved_dst.clone(), copied_src.clone(), copied_dst.clone());
    let fired = AtomicBool::new(false);
    // 첫 원본 파일을 지운 직후(뿌리 폴더 목록은 읽었고 `sub` 는 아직) 사용자가 파일을 넣는다.
    let hook: FaultHook = Box::new(move |p| {
        if p == FaultPoint::DuringSourceRemove(1, 1) && !fired.swap(true, Ordering::SeqCst) {
            std::fs::rename(&ms, &md).unwrap();
            std::fs::copy(&cs, &cd).unwrap();
        }
        false
    });
    let out = put(&env, &v, &dir, &opts(Some(&hook), true));
    assert!(exists(&moved_dst), "옮겨 들어온 파일은 남는다");
    assert!(exists(&copied_dst), "복사해 넣은 파일은 남는다");
    assert_eq!(std::fs::read(&moved_dst).unwrap(), b"user report");
    assert_eq!(std::fs::read(&copied_dst).unwrap(), b"user notes");
    assert_eq!(out.state, LedgerState::Verified, "{out:?}");
    assert_eq!(out.note, Some(note::SOURCE_REMOVE_PARTIAL));
    assert!(!exists(&dir.join("파일-0.bin")) && !exists(&dir.join("sub").join("파일-0.bin")), "해시한 원본은 지운다");
}

/// [남은 원본 다시 정리]: 원본 일부가 남은 `verified` 행에서, 보관함 사본과 해시가 같은 파일만 지운다.
#[test]
fn retry_source_removal_only_removes_verified_files() {
    use pcdeck_core::storage::fault::FaultPoint;
    use pcdeck_core::storage::quarantine::r#move::retry_source_removal;
    let env = Env::new("q-retry");
    let v = vault(&env);
    let dir = env.profile().join("models");
    fill(&dir, 4);
    let hook = stop_at(FaultPoint::DuringSourceRemove(1, 2));
    let o = opts(Some(&hook), true);
    let n = normalize(&dir).unwrap();
    let r = quarantine_item(env.db.conn(), &v, MoveRequest { item_id: None, source: &n, size_bytes: 1 }, &o, now());
    assert!(matches!(r, Err(QuarantineError::Interrupted)));
    assert_eq!(state(&env, 1), Some(LedgerState::Verified));
    // 남은 원본 중 하나를 사용자가 고쳤다 — 그 파일은 지우지 않는다
    let left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
    assert!(!left.is_empty());
    write(&left[0], b"user edited");
    let rep = retry_source_removal(env.db.conn(), 1, &QuarantineOptions::default()).unwrap();
    assert_eq!(rep.kept, 1);
    assert_eq!(rep.state, LedgerState::Verified);
    assert!(exists(&left[0]));
    assert!(ledger::get(env.db.conn(), 1).unwrap().is_some());
    let _ = note::SOURCE_REMOVE_PARTIAL;
}
