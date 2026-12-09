//! R3-T7a — 저장공간 수락 시험(5): **반증 탐침** — 제품 약점을 일부러 찌르는 시험. 통과하는 것은 방어가 확인된 것이고,
//! `#[ignore = "결함 보고됨: …"]` 로 표시된 것은 제품 결함을 재현한다(제품 코드는 이 작업에서 고치지 않는다 — 보고서에 재현 방법).
//! 재현하려면 `cargo test -p pcdeck-core --test storage_ac_probe -- --ignored`.
//!
//! 진입점은 IF-09 계층(`handler::handle` + `StorageService`). 파일 작업은 전부 `%TEMP%\pcdeck-r3\<실행ID>\` 시험 트리 안.

#[path = "storage_ac_support.rs"]
mod ac;

use ac::*;
use pcdeck_core::storage::quarantine::check::{self, CheckOptions};
use std::path::PathBuf;

fn build_dir(env: &Env, proj: &str, kind: &str, files: usize) -> PathBuf {
    let p = env.profile().join(proj);
    write(&p.join("package.json"), b"{}");
    let d = p.join(kind);
    fill(&d.join("하위"), files);
    age_tree(&p, days_ago(40));
    d
}

/// 방어 확인: 보관함이 프로젝트 폴더 안에 있어도(금지 위치가 아니다) 그 프로젝트를 통째로 격리하려는 시도는 보관함을 자기
/// 안으로 옮기는 일이라 거부된다 — 아무것도 옮겨지지 않는다.
#[test]
fn ac13_probe_vault_inside_the_item_being_quarantined_is_refused() {
    let env = Env::new("probe-vault-inside");
    let proj = env.profile().join("proj");
    write(&proj.join(".git").join("HEAD"), b"ref");
    write(&proj.join("main.rs"), b"fn main() {}");
    age_tree(&proj, days_ago(40));
    let svc = service(&env);
    let vault_value = proj.join("pcdeck-vault");
    let entry = svc.set_quarantine_root(vault_value.to_str().unwrap(), true, now());
    let Ok(_) = entry else {
        untested("보관함이 프로젝트 폴더 안인 설정은 거부됨 — 거부도 방어다");
        return;
    };
    let sid = scan(&svc, "profile_large");
    let its = items(&svc, sid);
    let Some(x) = find(&its, &proj) else { panic!("프로젝트 항목 없음: {its:#?}") };
    let before = snapshot(&env.tree);
    let last = run(&svc, sid, &[i(x, "id")]);
    let r = row(&env, sid, &proj);
    assert_ne!(r.result.as_deref(), Some("ok"), "{last:?} {r:?}");
    assert!(proj.join("main.rs").exists());
    assert_eq!(snapshot(&env.tree), before, "아무것도 옮겨지지 않았다");
    assert_eq!(count(&env, "SELECT COUNT(*) FROM quarantine_ledger WHERE state IN ('source_removed', 'verified')"), 0);
}

/// 방어 확인: 보관함이 허용 루트(프로필) 안에 있을 때 보관함 안의 격리본을 가리키는 항목을 직접 삭제로 위조해도 거부된다
/// (항상 제외 영역) — 격리본은 영구 비우기(확인 문구) 말고는 지워지지 않는다.
#[test]
fn ac35_probe_forged_delete_of_a_vault_payload_inside_allowed_roots_is_refused() {
    let env = Env::new("probe-vault-forge");
    let svc = service(&env);
    let vault = env.profile().join("Downloads").join("pcdeck-vault");
    assert!(svc.set_quarantine_root(vault.to_str().unwrap(), true, now()).is_ok(), "프로필 안 보관함은 허용된다");
    let dir = build_dir(&env, "proj", "dist", 3);
    let lid = quarantine_one(&svc, &env, &dir);
    let payload = ledger_row(&env, lid).payload_path();
    let sid = forge_scan(&env);
    let forged: Vec<i64> = [payload.clone(), payload.parent().unwrap().to_path_buf(), payload.parent().unwrap().parent().unwrap().to_path_buf(), vault.clone()]
        .iter()
        .map(|p| forge_item(&env, sid, Some("user_temp"), p.to_str().unwrap(), "regenerable", "delete_regenerable", 1, 1))
        .collect();
    let before = snapshot(&env.tree);
    let last = run(&svc, sid, &forged);
    assert_eq!(exec_counts(&last).0, 0, "{last:?}");
    for id in forged {
        let res: Option<String> = env.db.conn().query_row("SELECT result FROM cleanup_items WHERE id = ?1", [id], |r| r.get(0)).unwrap();
        assert!(matches!(res.as_deref(), Some("refused_path" | "changed_since_preview")), "{res:?}");
    }
    assert_eq!(snapshot(&env.tree), before, "격리본 불변");
    assert_eq!(ledger_row(&env, lid).state.map(|x| x.as_str()), Some("source_removed"));
}

/// 결함 재현 1 — 복원이 재분석 지점 너머에 폴더를 만든다.
///
/// 시나리오: `proj\sub\node_modules`(④)와 그것을 품은 `.git` 작업 폴더 `proj`(⑤)를 둘 다 격리한 뒤, 비어 버린 `proj` 자리에 외부
/// 폴더를 가리키는 정션을 놓는다. `proj\sub\node_modules` 를 복원하면 복원 대상의 부모 `proj\sub` 가 없어서
/// `quarantine/restore.rs::choose_target` 이 **재분석 지점 검사(`check_no_surrogate_chain`) 전에** `create_dir_all` 을 부른다 —
/// 정션 너머(허용 루트 밖)에 빈 폴더 `sub` 가 생긴다. 복원 자체는 뒤이어 거부되지만 "대상 불변"(AC-13·§8.4 정션 행)이 깨진다.
/// 영향: 빈 폴더 한 개(데이터 손실·덮어쓰기 없음), 정션을 만들 수 있는 같은 사용자 상황. 고칠 곳: 검사 → 생성 순서.
#[test]
fn ac13_defect_restore_creates_directories_through_a_junction_before_checking_it() {
    let env = Env::new("defect-restore-mkdir");
    let svc = service(&env);
    set_vault(&svc, &env);
    let proj = env.profile().join("proj");
    write(&proj.join(".git").join("HEAD"), b"ref");
    write(&proj.join("sub").join("package.json"), b"{}");
    fill(&proj.join("sub").join("node_modules"), 3);
    age_tree(&proj, days_ago(40));
    let nm = proj.join("sub").join("node_modules");
    let outside = env.tree.join("밖의 폴더");
    fill(&outside, 2);
    age_tree(&outside, days_ago(400));
    let sid = scan(&svc, "profile_large");
    let its = items(&svc, sid);
    let (nm_id, proj_id) = (id_of(&its, &nm), id_of(&its, &proj));
    let last = run(&svc, sid, &[nm_id, proj_id]);
    assert_eq!(exec_counts(&last).0, 2, "{last:?}");
    let rows = ledger_rows(&svc);
    let nm_lid = ledger_id_of(&rows, &nm);
    assert!(!proj.exists());
    junction(&proj, &outside);
    let outside_before = snapshot(&outside);
    let r = restore(&svc, nm_lid);
    assert!(!nm.exists() && r.is_err(), "정션 너머로는 복원되지 않는다(거부): {r:?}");
    assert_eq!(snapshot(&outside), outside_before, "정션 너머 대상 불변 — 실제로는 빈 폴더 `sub` 가 생긴다");
}

/// 결함 재현 2(엔진 수준, 작은 몫으로) — 하루 해시 몫(`hash_budget_bytes`)보다 큰 격리본은 돌아가며 하는 전체 해시 대상에서
/// 영영 빠진다: `check.rs` 의 `in_rotation = row.id > cursor && budget >= size` 가 항목 크기가 몫보다 크면 항상 거짓이고, 크기가
/// 같으면(`size_differs` 거짓) 해시를 건너뛴다. 같은 크기로 내용을 바꾼 변조가 점검에 걸리지 않는다.
#[test]
fn ac16_defect_quarantined_item_larger_than_the_daily_budget_is_never_hash_checked() {
    let env = Env::new("defect-check-budget");
    let svc = service(&env);
    set_vault(&svc, &env);
    let dir = build_dir(&env, "proj", "dist", 5);
    let lid = quarantine_one(&svc, &env, &dir);
    let victim = ledger_row(&env, lid).payload_path().join("하위").join("파일-3.bin");
    let len = std::fs::metadata(&victim).unwrap().len() as usize;
    std::fs::write(&victim, vec![b'X'; len]).unwrap();
    let size = ledger_row(&env, lid).size_bytes as u64;
    assert!(size > 100);
    let opts = CheckOptions { hash_budget_bytes: 100, cursor: 0, raise_alerts: false, size_only: false };
    let mut found = 0;
    let mut cursor = 0;
    for _ in 0..5 {
        let rep = check::check(env.db.conn(), None, CheckOptions { cursor, ..opts }, now()).unwrap();
        found += rep.hash_mismatch;
        cursor = rep.next_cursor;
    }
    assert!(found >= 1, "몫보다 큰 항목도 돌아가는 점검 5번 안에는 한 번쯤 해시로 확인되어 변조가 보고되어야 한다 — 실제 보고 {found}회");
}

/// 결함 재현 2(실제 몫 1 GiB) — `large_file` 분류는 정의상 1 GiB 이상이므로 격리된 큰 파일은 항상 하루 몫(1 GiB)을 넘거나 꽉
/// 채운다. 1 GiB + 4 KiB 파일(미리 할당)을 격리한 뒤 보관함 사본의 바이트 하나를 바꿔(크기 불변) 점검하면 `hash_mismatch` 가 1 이어야 하지만 0.
#[test]
fn ac16_defect_tampered_large_file_over_one_gib_passes_the_daily_check() {
    use std::io::{Seek, SeekFrom, Write};
    let env = Env::new("defect-check-large");
    let svc = service(&env);
    set_vault(&svc, &env);
    let big = env.profile().join("Downloads").join("큰 파일.iso");
    big_file(&big, (1u64 << 30) + 4096);
    set_mtime(&big, days_ago(40));
    let sid = scan(&svc, "profile_large");
    let id = id_of(&items(&svc, sid), &big);
    assert_eq!(exec_counts(&run(&svc, sid, &[id])).0, 1);
    let lid = row(&env, sid, &big).ledger.unwrap();
    let payload = ledger_row(&env, lid).payload_path();
    {
        let mut f = std::fs::OpenOptions::new().write(true).open(&payload).unwrap();
        f.seek(SeekFrom::Start(5000)).unwrap();
        f.write_all(b"X").unwrap();
    }
    let chk = ok(&svc, &req0("quarantine.check"));
    assert_eq!(i(&chk, "hash_mismatch"), 1, "{chk:?}");
}

/// 결함 재현 4(설계 확인 필요, 낮음) — 격리의 "규칙 재일치" 가 행의 `rule_id`·`category` 만 믿는다. 스캔이 잰 값은 그대로 두고 행의
/// 처분만 `quarantine` 으로, 규칙을 `user_temp` 로 위조하면(DB 쓰기 가능한 같은 사용자 상황) **어떤 규칙에도 안 맞는** 허용 루트 안 폴더
/// (`%TEMP%` 가 아닌 형제 `Temp2\keep`)가 보관함으로 옮겨진다. 직접 삭제는 코드 상수 증서(D-5·D-7)로 막혀 있지만 격리에는 그 짝이 없다.
/// 영향: 되돌릴 수 있다(원장 + 복원), 데이터 손실 없음. 다만 AC-35 정신("규칙에 안 맞는 항목은 처리 거부")과 D-6 ③ "규칙 재일치" 와 어긋남.
/// 고칠 곳: `exec/quarantine.rs` 의 `still_due`/`kind_for_row` — 행이 말하는 규칙이 아니라 경로로 다시 분류한 결과와 일치하는지 확인.
#[test]
fn ac35_defect_forged_quarantine_row_moves_a_folder_no_rule_matches() {
    let env = Env::new("defect-forged-quarantine");
    let near_temp = env.local().join("Temp2");
    fill(&near_temp.join("keep"), 2);
    age_tree(&near_temp, days_ago(400));
    let svc = service(&env);
    set_vault(&svc, &env);
    let target = near_temp.join("keep");
    let sid = scan_folder(&svc, &near_temp);
    let r = row(&env, sid, &target);
    retag(&env, r.id, Some("user_temp"), "regenerable", "quarantine", true);
    let before = snapshot(&env.tree);
    let last = run(&svc, sid, &[r.id]);
    let after = row(&env, sid, &target);
    assert_eq!(after.result.as_deref(), Some("skipped"), "규칙에 안 맞는 폴더는 격리하지 않고 건너뛴다(R3-D6): {last:?} {after:?}");
    assert_eq!(snapshot(&env.tree), before);
}
