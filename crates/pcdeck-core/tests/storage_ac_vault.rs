//! R3-T7a — 저장공간 수락 시험(2): AC-14(격리·복원 왕복, 원위치 비었음/점유) · AC-15(보존 1분 → 배지만, 확인 문구 없으면 비우기
//! 거부) · AC-16(원장 행 삭제·격리 파일 없어짐·내용 변조 → 원장 불일치, 자동 변경 0) · AC-43(IF-09 주입 — 실제 분리는 T8) ·
//! 03 §8.4 "원장" 행(이름 충돌) + 복원·비우기가 재분석 지점을 따라가지 않는지에 대한 반증.
//!
//! 진입점은 IF-09 계층이다(화면이 쓰는 명령 경로). 파일 작업은 전부 `%TEMP%\pcdeck-r3\<실행ID>\` 시험 트리(보관함 `<트리>\vault`).
//! 이 시험은 아무것도 지우거나 옮기지 않는다 — 지우기·옮기기는 시험 대상인 제품 기능(실행·복원·비우기)만 한다.
//! "다른 볼륨" 이동은 시험 트리 밖 드라이브에 쓸 수 없으므로 `force_copy`(복사 → 해시 → 확인된 원본 제거) 주입으로 대신한다
//! — 실제 다른 볼륨 이동은 **실제 미시험**(T8 개발자 확인).

#[path = "storage_ac_support.rs"]
mod ac;

use ac::*;
use pcdeck_core::error::ErrorCode;
use pcdeck_core::json::Value;
use pcdeck_core::storage::job::StorageService;
use std::path::{Path, PathBuf};

/// 빌드 산출물 폴더(`<proj>\<kind>`) — 매니페스트가 있는 프로젝트 안, 오래된 시각 → `profile_large` 에서 격리 제안 항목(④).
fn build_dir(env: &Env, proj: &str, kind: &str, files: usize) -> PathBuf {
    let p = env.profile().join(proj);
    write(&p.join("package.json"), b"{}");
    let d = p.join(kind);
    fill(&d.join("하위"), files);
    write(&d.join("루트 파일.txt"), "한글 내용".repeat(30).as_bytes());
    age_tree(&p, days_ago(40));
    d
}

/// `%TEMP%` 의 오래된 파일 하나 — 스캔은 직접 삭제로 제안한다. 격리(파일 항목)를 시험하려면 `quarantine_as_file` 로 처분만 바꾼다.
fn temp_file(env: &Env, name: &str, bytes: &[u8]) -> PathBuf {
    let f = env.temp().join(name);
    write(&f, bytes);
    set_mtime(&f, days_ago(5));
    f
}

/// 파일 항목 격리: 스캔 항목의 처분을 격리로 바꿔(화면에는 없는 경로 — 파일 단위 격리는 1 GiB 이상 큰 파일뿐이라) 실행한다.
fn quarantine_as_file(svc: &StorageService, env: &Env, file: &Path) -> i64 {
    let sid = scan(svc, "rules");
    let r = row(env, sid, file);
    retag(env, r.id, Some("user_temp"), "regenerable", "quarantine", false);
    let last = run(svc, sid, &[r.id]);
    assert_eq!(exec_counts(&last).0, 1, "{last:?}");
    row(env, sid, file).ledger.expect("ledger_id")
}

fn quarantine_dir(svc: &StorageService, env: &Env, dir: &Path) -> i64 {
    quarantine_one(svc, env, dir)
}

fn lrow(svc: &StorageService, lid: i64) -> Value {
    ledger_rows(svc).into_iter().find(|r| i(r, "ledger_id") == lid).unwrap_or_else(|| panic!("원장 행 {lid}"))
}

// =====================================================================================================================
// AC-14
// =====================================================================================================================

/// AC-14: 파일 1개와 폴더 1개를 격리하고 복원한다 — 같은 볼륨(이름 바꾸기)·복사 방식(다른 볼륨 대역) 둘 다. 한 번은 원위치가
/// 비어 있고 한 번은 같은 이름이 이미 있다. 해시가 격리 전과 같고 점유한 것은 덮어쓰지 않으며 새 이름(`이름 (복원 N)`)으로 복원된다.
#[test]
fn ac14_file_and_folder_round_trip_both_methods_never_overwrite() {
    for force_copy in [false, true] {
        let env = Env::new(&format!("ac14-{force_copy}"));
        let svc = service_with(&env, Cfg { force_copy, ..Cfg::default() });
        set_vault(&svc, &env);
        let file = temp_file(&env, "보고서 v1.tmp", "한글 내용".repeat(500).as_bytes());
        let dir = build_dir(&env, "프로젝트", "node_modules", 4);
        let (fh, dh) = (file_hash(&file), dir_hash(&dir));
        let flid = quarantine_as_file(&svc, &env, &file);
        let dlid = quarantine_dir(&svc, &env, &dir);
        assert!(!file.exists() && !dir.exists());
        for (lid, want) in [(flid, &fh), (dlid, &dh)] {
            let r = lrow(&svc, lid);
            assert_eq!((s(&r, "state"), b(&r, "restorable"), b(&r, "volume_attached")), (Some("source_removed"), Some(true), Some(true)), "{r:?}");
            let row_ = ledger_row(&env, lid);
            assert_eq!(row_.content_hash.as_deref(), Some(want.as_str()), "원장 해시 = 격리 전 해시");
            assert!(row_.quarantine_path.starts_with("\\\\?\\Volume{"), "볼륨 GUID 경로(드라이브 문자와 무관)");
            let payload_hash = if row_.is_directory { dir_hash(&row_.payload_path()) } else { file_hash(&row_.payload_path()) };
            assert_eq!(&payload_hash, want, "보관함 사본의 해시가 같다");
            assert_eq!(row_.retention_until_ms, Some(row_.moved_at_ms + 30 * 86_400_000), "보존 30일");
        }
        // 원위치가 비어 있다 → 원위치로
        let r = restore(&svc, flid).unwrap();
        assert_eq!((s(&r, "state"), b(&r, "renamed")), (Some("restored"), Some(false)), "{r:?}");
        assert_eq!(s(&r, "restore_path").map(str::to_lowercase), Some(file.to_str().unwrap().to_lowercase()));
        assert_eq!(file_hash(&file), fh);
        // 원위치가 점유되어 있다 → 덮어쓰지 않고 새 이름
        fill(&dir, 1);
        let occupant = file_hash(&dir.join("파일-0.bin"));
        let r = restore(&svc, dlid).unwrap();
        let moved = dir.with_file_name("node_modules (복원 1)");
        assert_eq!((s(&r, "state"), b(&r, "renamed")), (Some("restored"), Some(true)), "{r:?}");
        assert_eq!(s(&r, "restore_path").map(str::to_lowercase), Some(moved.to_str().unwrap().to_lowercase()));
        assert_eq!(dir_hash(&moved), dh, "복원본 해시 = 격리 전");
        assert_eq!(file_hash(&dir.join("파일-0.bin")), occupant, "점유한 것은 그대로");
        let done = ledger_row(&env, dlid);
        assert_eq!(done.restore_path.as_deref(), Some(moved.to_str().unwrap()), "복원 경로 기록");
        assert!(done.restored_at_ms.is_some());
        assert!(!done.payload_path().exists(), "복원 뒤 보관함에 사본 없음");
        // 같은 행을 또 복원하면 거부
        assert!(restore(&svc, dlid).is_err() && restore(&svc, flid).is_err());
        assert_eq!(count(&env, "SELECT COUNT(*) FROM event_log WHERE kind = 'quarantine_event'"), 4, "moved 2 + restored 2");
    }
}

/// §8.4 원장 "이름 충돌": 같은 이름이 줄줄이 점유되어도 `(복원 1)` → `(복원 2)` … 로 비는 첫 이름에 복원하고, 같은 이름의 서로
/// 다른 원본 두 개가 같은 날 격리되어도 보관함 안에서 섞이지 않는다(원장 id 폴더). 원위치에 점유한 것이 파일이어도 같다.
#[test]
fn ac14_s84_ledger_name_collisions_never_overwrite_or_mix() {
    let env = Env::new("s84-names");
    let svc = service(&env);
    set_vault(&svc, &env);
    let a = build_dir(&env, "프로젝트 A", "dist", 2);
    let c = build_dir(&env, "프로젝트 C", "dist", 3);
    let (ah, ch) = (dir_hash(&a), dir_hash(&c));
    // 한 번의 실행으로 같은 이름 두 개를 같은 날 격리
    let sid = scan(&svc, "profile_large");
    let its = items(&svc, sid);
    let last = run(&svc, sid, &[id_of(&its, &a), id_of(&its, &c)]);
    assert_eq!(exec_counts(&last).0, 2, "{last:?}");
    let rows = ledger_rows(&svc);
    let (la, lc) = (ledger_id_of(&rows, &a), ledger_id_of(&rows, &c));
    assert_ne!(la, lc);
    assert_ne!(ledger_row(&env, la).payload_path(), ledger_row(&env, lc).payload_path(), "보관함 안에서 섞이지 않는다");
    assert_eq!((dir_hash(&ledger_row(&env, la).payload_path()), dir_hash(&ledger_row(&env, lc).payload_path())), (ah.clone(), ch.clone()));
    // A: 원위치가 폴더로, `(복원 1)` 이 파일로 점유 → `(복원 2)`
    fill(&a, 1);
    write(&a.with_file_name("dist (복원 1)"), b"a file squats the first free name");
    let guard = (snapshot(&a), file_hash(&a.with_file_name("dist (복원 1)")));
    let r = restore(&svc, la).unwrap();
    let want = a.with_file_name("dist (복원 2)");
    assert_eq!(s(&r, "restore_path").map(str::to_lowercase), Some(want.to_str().unwrap().to_lowercase()), "{r:?}");
    assert_eq!(dir_hash(&want), ah);
    assert_eq!((snapshot(&a), file_hash(&a.with_file_name("dist (복원 1)"))), guard, "점유자 둘 다 그대로");
    // C: 원위치가 **파일**로 점유
    write(&c, b"a plain file with the folder's name");
    let r = restore(&svc, lc).unwrap();
    assert_eq!(s(&r, "restore_path").map(str::to_lowercase), Some(c.with_file_name("dist (복원 1)").to_str().unwrap().to_lowercase()));
    assert_eq!(dir_hash(&c.with_file_name("dist (복원 1)")), ch);
    assert_eq!(std::fs::read(&c).unwrap(), b"a plain file with the folder's name", "점유한 파일은 그대로");
}

/// 반증(§8.4 정리 재검증 × 원장): 격리한 뒤 원위치에 외부를 가리키는 정션이 놓여도 복원은 그것을 점유로 보고 새 이름에 복원하며
/// 정션 너머를 건드리지 않는다.
#[test]
fn ac14_s84_restore_treats_a_junction_at_the_original_path_as_occupied() {
    let env = Env::new("s84-restore-junction");
    let svc = service(&env);
    set_vault(&svc, &env);
    let outside = env.tree.join("밖의 폴더");
    fill(&outside, 3);
    age_tree(&outside, days_ago(400));
    let dir = build_dir(&env, "proj", "node_modules", 3);
    let dh = dir_hash(&dir);
    let lid = quarantine_dir(&svc, &env, &dir);
    junction(&dir, &outside);
    let outside_before = snapshot(&outside);
    let r = restore(&svc, lid).unwrap();
    assert_eq!(b(&r, "renamed"), Some(true), "{r:?}");
    assert_eq!(dir_hash(&dir.with_file_name("node_modules (복원 1)")), dh);
    assert_eq!(snapshot(&outside), outside_before, "정션 대상 불변");
    assert!(dir.exists(), "정션은 그대로");
}

/// 큰 파일 하나(미리 할당 1 GiB + 4 KiB — R3-D8 O-5 전에는 희소 파일)의 실제 `large_file` 격리 → 복원 왕복 — 파일 항목이 진짜 스캔 경로(⑦)로 들어온다.
/// (해시를 세 번 읽으므로 이 시험만 몇 초 걸린다)
#[test]
fn ac14_large_sparse_file_round_trip_through_the_real_scan_path() {
    let env = Env::new("ac14-large");
    let svc = service(&env);
    set_vault(&svc, &env);
    let big = env.profile().join("Downloads").join("큰 설치 이미지.iso");
    big_file(&big, (1u64 << 30) + 4096);
    set_mtime(&big, days_ago(40));
    let sid = scan(&svc, "profile_large");
    let it = items(&svc, sid);
    let x = at(&it, &big);
    assert_eq!((s(x, "category"), s(x, "proposed_action"), b(x, "recommended")), (Some("large_file"), Some("quarantine"), Some(false)), "{x:?}");
    let last = run(&svc, sid, &[i(x, "id")]);
    assert_eq!(exec_counts(&last).0, 1, "{last:?}");
    let lid = row(&env, sid, &big).ledger.unwrap();
    assert!(!big.exists());
    let lr = ledger_row(&env, lid);
    assert_eq!((lr.is_directory, lr.size_bytes), (false, (1i64 << 30) + 4096));
    let r = restore(&svc, lid).unwrap();
    assert_eq!((s(&r, "state"), b(&r, "renamed")), (Some("restored"), Some(false)));
    assert_eq!(std::fs::metadata(&big).unwrap().len(), (1u64 << 30) + 4096);
}

// =====================================================================================================================
// AC-15
// =====================================================================================================================

/// AC-15: 보존 기간(시험용 1분)이 지난 격리 항목 → 하루 점검이 돌면 "영구 삭제 후보" 배지만 생기고 파일은 그대로다. [보관함
/// 비우기]는 확인 문구를 입력해야만 삭제한다(문구가 다르거나 비면 거부 + 파일 그대로 + 토큰은 남음).
#[test]
fn ac15_retention_badge_only_and_purge_needs_the_confirm_text() {
    let env = Env::new("ac15");
    let svc = service_with(&env, Cfg { retention_ms: Some(60_000), ..Cfg::default() });
    set_vault(&svc, &env);
    let dir = build_dir(&env, "proj", "node_modules", 3);
    let lid = quarantine_dir(&svc, &env, &dir);
    let payload = ledger_row(&env, lid).payload_path();
    let later = now() + 61_000;
    let vault_before = snapshot(&env.tree.join("vault"));
    let ledger_before = dump(&env, "quarantine_ledger");

    // 아직 1분 전: 배지 없음
    let r = lrow(&svc, lid);
    assert_eq!(b(&r, "purge_candidate"), Some(false));
    // 1분 뒤 목록·화면 점검·예약 점검(하루 점검 경로)
    let listed = call_at(&svc, &req("quarantine.list", r#"{"offset":0,"limit":50}"#), later).unwrap();
    let lr = &listed.get("rows").and_then(Value::as_array).unwrap()[0];
    assert_eq!((b(lr, "purge_candidate"), b(lr, "restorable"), b(lr, "purgeable"), s(lr, "state")), (Some(true), Some(true), Some(true), Some("source_removed")));
    let chk = call_at(&svc, &req0("quarantine.check"), later).unwrap();
    assert_eq!((i(&chk, "purge_candidates"), i(&chk, "mismatch_total")), (1, 0), "{chk:?}");
    svc.force_check_due(later);
    let due = svc.run_due(later);
    assert_eq!(due.check.as_ref().map(|c| (c.purge_candidates, c.mismatch_total())), Some((1, 0)), "{due:?}");
    assert!(payload.exists(), "시간 경과 자동 삭제 없음");
    assert_eq!(snapshot(&env.tree.join("vault")), vault_before, "보관함 파일 불변");
    assert_eq!(dump(&env, "quarantine_ledger"), ledger_before, "배지만 — 원장도 불변");
    assert_eq!(s(&lrow(&svc, lid), "state"), Some("source_removed"));

    // 비우기: 확인 문구
    let pv = purge_preview(&svc, &[lid]);
    assert_eq!((i(&pv, "count"), s(&pv, "confirm_text_ko")), (1, Some(CONFIRM)));
    // R13 T-B4a: 공백만 정규화한다(앞뒤·연속 공백) — "영구 삭제 " 는 이제 받는다. 한국어 화면에 영어 문구는 받지 않는다(storage_purge_confirm.rs)
    for wrong in ["삭제", "", "영구삭제", "영구 삭제x", "PURGE", "Permanent deletion"] {
        let e = purge(&svc, &pv, wrong).unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidRequest, "[{wrong}]");
        assert!(payload.exists() && svc.running_job().is_none(), "[{wrong}] 파일 그대로, 잠금 안 남음");
    }
    assert_eq!(dump(&env, "quarantine_ledger"), ledger_before, "거부된 비우기는 원장도 바꾸지 않는다(의도 기록 전에 거부)");
    let done = purge(&svc, &pv, CONFIRM).unwrap();
    assert_eq!(i(&done, "purged"), 1);
    assert!(!payload.exists() && !ledger_row(&env, lid).item_dir().unwrap().exists(), "항목 폴더(격리본 + 사이드카) 비움");
    assert_eq!(ledger_row(&env, lid).state.map(|x| x.as_str()), Some("purged"));
    assert_eq!(purge(&svc, &pv, CONFIRM).unwrap_err().code, ErrorCode::PreviewExpired, "토큰 1회용");
    assert!(restore(&svc, lid).is_err(), "비운 행은 복원할 수 없다");
}

/// AC-15 보강: 기본 보존(30일)에서 29일째는 배지가 없고 31일째·400일째는 배지만 — 예약 점검이 돌아도 아무것도 지우지 않는다.
#[test]
fn ac15_default_retention_is_thirty_days_and_nothing_is_ever_removed_by_time() {
    let env = Env::new("ac15-default");
    let svc = service(&env);
    set_vault(&svc, &env);
    let dir = build_dir(&env, "proj", "dist", 2);
    let lid = quarantine_dir(&svc, &env, &dir);
    let payload = ledger_row(&env, lid).payload_path();
    let day = 86_400_000i64;
    let at_day = |d: i64| {
        let v = call_at(&svc, &req("quarantine.list", r#"{"offset":0,"limit":5}"#), now() + d * day).unwrap();
        b(&v.get("rows").and_then(Value::as_array).unwrap()[0], "purge_candidate")
    };
    assert_eq!((at_day(29), at_day(31), at_day(400)), (Some(false), Some(true), Some(true)));
    let before = (snapshot(&env.tree.join("vault")), dump(&env, "quarantine_ledger"));
    for d in [31, 400, 4000] {
        svc.force_check_due(now() + d * day);
        let rep = svc.run_due(now() + d * day);
        assert!(rep.check.is_some_and(|c| c.purge_candidates == 1));
    }
    assert!(payload.exists());
    assert_eq!((snapshot(&env.tree.join("vault")), dump(&env, "quarantine_ledger")), before, "예약 점검은 읽기만");
}

// =====================================================================================================================
// AC-16
// =====================================================================================================================

/// AC-16: 원장 행 삭제 / 격리 파일 없어짐 / 격리 파일 내용 변조(같은 크기·수정 시각까지 되돌림)를 각각 주입하고 점검을 실행하면
/// 세 경우 모두 "원장 불일치" 가 목록에 나타나고, 파일이나 원장이 자동으로 바뀌지 않는다. 멀쩡한 네 번째 행은 불일치가 아니다.
#[test]
fn ac16_three_injections_are_reported_and_nothing_is_fixed_automatically() {
    let env = Env::new("ac16");
    let svc = service(&env);
    let vault = set_vault(&svc, &env);
    let dirs: Vec<PathBuf> = (1..=4).map(|k| build_dir(&env, &format!("p{k}"), "dist", 2 + k)).collect();
    let sid = scan(&svc, "profile_large");
    let its = items(&svc, sid);
    let ids: Vec<i64> = dirs.iter().map(|d| id_of(&its, d)).collect();
    assert_eq!(exec_counts(&run(&svc, sid, &ids)).0, 4);
    let lids: Vec<i64> = dirs.iter().map(|d| row(&env, sid, d).ledger.unwrap()).collect();
    let (gone_row, gone_file, tampered, healthy) = (lids[0], lids[1], lids[2], lids[3]);

    // (1) 원장 행 삭제 — 항목이 가리키는 연결을 먼저 끊고(외래 키) 행을 지운다(DB 만)
    env.db.conn().execute("UPDATE cleanup_items SET ledger_id = NULL WHERE ledger_id = ?1", [gone_row]).unwrap();
    env.db.conn().execute("DELETE FROM quarantine_ledger WHERE id = ?1", [gone_row]).unwrap();
    // (2) 격리 파일 없어짐 — 제품의 영구 비우기가 진짜로 지운 뒤(파일은 정말 없다) 원장이 아직 보관 중이라고 말하게 되돌린다
    let pv = purge_preview(&svc, &[gone_file]);
    assert_eq!(i(&purge(&svc, &pv, CONFIRM).unwrap(), "purged"), 1);
    assert!(!ledger_row(&env, gone_file).payload_path().exists());
    env.db.conn().execute("UPDATE quarantine_ledger SET state = 'source_removed', purged_at_ms = NULL, note = NULL WHERE id = ?1", [gone_file]).unwrap();
    // (3) 내용 변조 — 같은 크기로 한 파일의 내용을 바꾸고 수정 시각을 원래대로
    let victim = ledger_row(&env, tampered).payload_path().join("루트 파일.txt");
    let old_mtime = std::fs::metadata(&victim).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let len = std::fs::metadata(&victim).unwrap().len() as usize;
    std::fs::write(&victim, vec![b'X'; len]).unwrap();
    set_mtime(&victim, old_mtime);
    assert_eq!(std::fs::metadata(&victim).unwrap().len() as usize, len);

    let snap = |env: &Env| (snapshot(&vault), dump(env, "quarantine_ledger"), dump(env, "cleanup_items"));
    let before = snap(&env);
    let chk = ok(&svc, &req0("quarantine.check"));
    assert_eq!((i(&chk, "missing_ledger"), i(&chk, "missing_file"), i(&chk, "hash_mismatch"), i(&chk, "mismatch_total")), (1, 1, 1, 3), "{chk:?}");
    let det = chk.get("details").and_then(Value::as_array).unwrap();
    let kind_of = |lid: i64| det.iter().find(|d| i(d, "ledger_id") == lid).and_then(|d| s(d, "kind"));
    assert_eq!(kind_of(gone_row), Some("missing_ledger"), "{det:?}");
    assert_eq!(kind_of(gone_file), Some("missing_file"));
    assert_eq!(kind_of(tampered), Some("hash_mismatch"));
    assert_eq!(kind_of(healthy), None, "멀쩡한 행은 불일치가 아니다");
    assert_eq!(snap(&env), before, "화면 점검: 파일·원장 자동 변경 없음");
    // 하루 점검 경로(알림 포함)도 같다 — 알림은 새로 생기지만 파일·원장은 그대로
    svc.force_check_due(now());
    let due = svc.run_due(now());
    assert_eq!(due.check.as_ref().map(|c| c.mismatch_total()), Some(3), "{due:?}");
    assert_eq!(snap(&env), before, "예약 점검: 파일·원장 자동 변경 없음");
    assert_eq!(count(&env, "SELECT COUNT(*) FROM alerts WHERE rule_key = 'ledger_mismatch' AND severity = 'warn'"), 1);
    let detail: String = env.db.conn().query_row("SELECT detail_json FROM event_log WHERE kind = 'ledger_mismatch'", [], |r| r.get(0)).unwrap();
    assert!(detail.contains("\"hash_mismatch\":1") && detail.contains("\"missing_file\":1") && detail.contains("\"missing_ledger\":1") && !detail.contains('\\'), "{detail}");
    // 불일치를 앞에 두고도 제품은 거짓말하지 않는다: 변조·사라진 격리본은 복원하지 않는다
    assert!(restore(&svc, tampered).is_err() && restore(&svc, gone_file).is_err() && restore(&svc, gone_row).is_err());
    assert_eq!(snap(&env), (before.0.clone(), before.1.clone(), before.2.clone()), "거부된 복원도 아무것도 바꾸지 않는다");
    // 멀쩡한 행은 복원된다
    assert_eq!(s(&restore(&svc, healthy).unwrap(), "state"), Some("restored"));
}

// =====================================================================================================================
// AC-43 (IF-09 주입 — 실제 분리·재연결은 T-1 에 따라 T8 에서 개발자가 USB 로)
// =====================================================================================================================

/// AC-43(주입): 원장의 볼륨이 연결되어 있지 않으면 불일치 0·`ledger_mismatch` 0, "분리됨" 따로, [복원]·[비우기] 비활성·거부.
/// 다시 연결(같은 볼륨 id)하면 매 요청 새로 판정되어 복원된다. 저장은 볼륨 GUID 경로라 드라이브 문자와 무관하다.
#[test]
fn ac43_injected_detach_is_not_a_mismatch_and_reattach_restores() {
    let env = Env::new("ac43");
    let svc = service(&env);
    set_vault(&svc, &env);
    let dir = build_dir(&env, "proj", "dist", 2);
    let dh = dir_hash(&dir);
    let lid = quarantine_dir(&svc, &env, &dir);
    let lr = ledger_row(&env, lid);
    let real = lr.quarantine_volume_id.clone().unwrap();
    assert!(real.starts_with("\\\\?\\Volume{") && lr.quarantine_path.starts_with(&real));
    let fake = "\\\\?\\Volume{00000000-0000-0000-0000-00000000dead}\\";
    let fake_path = lr.quarantine_path.replacen(&real, fake, 1);
    env.db
        .conn()
        .execute("UPDATE quarantine_ledger SET quarantine_volume_id = ?2, quarantine_path = ?3 WHERE id = ?1", rusqlite::params![lid, fake, fake_path])
        .unwrap();
    let r = lrow(&svc, lid);
    assert_eq!((b(&r, "volume_attached"), b(&r, "restorable"), b(&r, "purgeable")), (Some(false), Some(false), Some(false)));
    assert_eq!(s(&r, "detached_ko"), Some("보관함 드라이브가 분리되어 있습니다 — 연결하면 복원할 수 있습니다"));
    let chk = ok(&svc, &req0("quarantine.check"));
    assert_eq!((i(&chk, "mismatch_total"), i(&chk, "detached_rows"), i(&chk, "detached_volumes")), (0, 1, 1), "{chk:?}");
    svc.force_check_due(now());
    svc.run_due(now());
    assert_eq!(count(&env, "SELECT COUNT(*) FROM alerts WHERE rule_key = 'ledger_mismatch'"), 0, "분리는 ledger_mismatch 가 아니다");
    assert_eq!(count(&env, "SELECT COUNT(*) FROM alerts WHERE rule_key = 'quarantine_volume_detached' AND severity = 'info'"), 1);
    assert_eq!(restore(&svc, lid).unwrap_err().code, ErrorCode::VolumeDetached);
    assert_eq!(call(&svc, &req("quarantine.purge_preview", &format!(r#"{{"ledger_ids":[{lid}]}}"#))).unwrap_err().code, ErrorCode::VolumeDetached);
    // 다시 연결
    env.db
        .conn()
        .execute("UPDATE quarantine_ledger SET quarantine_volume_id = ?2, quarantine_path = ?3 WHERE id = ?1", rusqlite::params![lid, real, lr.quarantine_path])
        .unwrap();
    assert_eq!(b(&lrow(&svc, lid), "restorable"), Some(true), "매 요청 새로 판정(고정 래치 없음)");
    assert_eq!(s(&restore(&svc, lid).unwrap(), "state"), Some("restored"));
    assert_eq!(dir_hash(&dir), dh);
    untested("AC-43 실제 USB 분리·재연결·드라이브 문자 변경 — T-1 결재: T8 에서 개발자가 직접");
}

// =====================================================================================================================
// 반증: 복원·비우기가 재분석 지점을 따라가지 않는다
// =====================================================================================================================

/// 격리 사본 안에 정션이 끼어 있어도(보관함에 누군가 정션을 만들었다) 복원은 해시 확인에서 멈추고, 비우기는 정션 너머를
/// 지우지 않는다. 정션 대상 불변.
#[test]
fn ac15_s84_junction_inside_the_vault_copy_is_never_followed_by_restore_or_purge() {
    let env = Env::new("s84-vault-junction");
    let svc = service(&env);
    set_vault(&svc, &env);
    let outside = env.tree.join("밖의 폴더");
    fill(&outside, 3);
    age_tree(&outside, days_ago(400));
    let dir = build_dir(&env, "proj", "node_modules", 3);
    let dh = dir_hash(&dir);
    let lid = quarantine_dir(&svc, &env, &dir);
    let payload = ledger_row(&env, lid).payload_path();
    junction(&payload.join("끼어든 링크"), &outside);
    let outside_before = snapshot(&outside);

    let e = restore(&svc, lid).unwrap_err();
    assert!(!dir.exists(), "변경된 사본은 원위치로 복원되지 않는다: {e:?}");
    assert_eq!(snapshot(&outside), outside_before);
    // 비우기: 정션을 따라가 지우지 않는다. 지우지 못한 것은 purge_partial 로 사람에게 보인다.
    let pv = purge_preview(&svc, &[lid]);
    let done = purge(&svc, &pv, CONFIRM);
    assert_eq!(snapshot(&outside), outside_before, "정션 너머 불변 {done:?}");
    let st = ledger_row(&env, lid);
    println!("[vault junction purge] result={done:?} state={:?} note={:?}", st.state.map(|x| x.as_str()), st.note);
    assert!(
        st.state.map(|x| x.as_str()) == Some("purged") || st.note.as_deref() == Some("purge_partial"),
        "끝났거나, 끝나지 못한 것을 표시했거나: {st:?}"
    );
    let _ = dh;
}
