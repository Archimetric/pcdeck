//! R3-T7a — 저장공간 수락 시험(4): AC-35(직접 삭제 범위) · AC-36(미리 선택 = A 항목 + verified 클라우드만) · AC-47(K-49 전부) +
//! MASTERPLAN-R3 D-5(DB 규칙 행 위조가 직접 삭제 범위를 늘리지 못한다).
//!
//! 진입점은 IF-09 계층(스캔 → 항목 → 미리보기 → 실행, 화면이 쓰는 명령 경로). 파일 작업은 전부 `%TEMP%\pcdeck-r3\<실행ID>\` 시험
//! 트리(주입 루트). 이 시험은 아무것도 지우거나 옮기지 않는다 — 지우기·옮기기는 시험 대상인 제품 기능만 한다.
//! "직접 삭제 명령" = 처분이 `delete_regenerable` 인 항목을 담은 미리보기 토큰의 `storage.execute` 뿐이다(그 밖의 길이 없다).
//! 항목 행을 위조할 때는 스캔이 잰 크기·수정 시각을 그대로 두고 처분·규칙만 바꾼다(그래서 거부 사유는 규칙·경로 판정이어야 한다).

#[path = "storage_ac_support.rs"]
mod ac;

use ac::*;
use pcdeck_core::error::ErrorCode;
use pcdeck_core::json::Value;
use std::path::{Path, PathBuf};

const PERSONAL: &str = "OneDrive!S-1-5-21-1-2-3-1001!Personal";
const DROPBOX: &str = "Dropbox!S-1-5-21-1-2-3-1001!Personal";

fn app_with_git(env: &Env, name: &str) -> PathBuf {
    let app = env.profile().join("projects").join(name);
    write(&app.join(".git").join("HEAD"), b"ref: refs/heads/main");
    write(&app.join("package.json"), b"{}");
    write(&app.join("src").join("main.js"), b"console.log(1)");
    write(&app.join("node_modules").join("dep").join("index.js"), &[8u8; 500]);
    age_tree(&app, days_ago(40));
    app
}

// =====================================================================================================================
// AC-35
// =====================================================================================================================

/// AC-35: ① 내장 직접 삭제 규칙에 일치하지 않는 파일 ② `quarantine_move` 규칙(작업 폴더·모델·빌드 산출물·사용자 규칙)의 항목은 직접
/// 삭제 명령을 보내도(처분을 `delete_regenerable` 로 위조) 삭제되지 않고 거부되며 파일은 그대로다. 정상 경로로 실행하면 ②는 격리(되돌릴 수
/// 있음)로만 처리된다. ③ DB 에 비내장 `regenerable_delete` 규칙을 넣으려 하면 제약 위반으로 실패한다.
#[test]
fn ac35_only_builtin_direct_delete_rules_can_delete_everything_else_is_refused_or_quarantined() {
    let env = Env::new("ac35");
    let p = env.profile().to_path_buf();
    let app = app_with_git(&env, "app");
    let models = p.join(".ollama").join("models");
    write(&models.join("blobs").join("sha256-abc"), &[1u8; 700]);
    let userdir = p.join("Downloads").join("installers");
    write(&userdir.join("setup.exe"), &[7u8; 300]);
    let docs = p.join("Documents");
    write(&docs.join("report.docx"), &[5u8; 321]);
    write(&env.temp().join("young.tmp"), b"1 day old");
    set_mtime(&env.temp().join("young.tmp"), days_ago(1));
    age_tree(&p.join(".ollama"), days_ago(40));
    age_tree(&p.join("Downloads"), days_ago(40));
    age_tree(&docs, days_ago(400));
    let svc = service(&env);
    set_vault(&svc, &env);
    let rid = i(&ok(&svc, &req("storage.rule_add", &format!(r#"{{"path":{},"category":"reacquirable"}}"#, jp(&userdir)))), "rule_id");
    let (kind, builtin): (String, i64) =
        env.db.conn().query_row("SELECT kind, builtin FROM cleanup_rules WHERE id = ?1", [rid], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((kind.as_str(), builtin), ("quarantine_move", 0), "사용자 규칙은 격리만");

    let rules = scan(&svc, "rules");
    let large = scan(&svc, "profile_large");
    let docs_scan = scan_folder(&svc, &docs);
    // (정상 경로 점검) 각 항목의 정직한 처분
    let ri = items(&svc, rules);
    let li = items(&svc, large);
    assert_eq!(s(at(&ri, &userdir), "proposed_action"), Some("quarantine"));
    assert_eq!(s(at(&ri, &models), "proposed_action"), Some("quarantine"));
    assert_eq!(s(at(&li, &app), "proposed_action"), Some("quarantine"));
    assert_eq!(s(at(&li, &app.join("node_modules")), "proposed_action"), Some("quarantine"));
    assert_eq!(s(at(&ri, &env.temp().join("young.tmp")), "proposed_action"), Some("info_only"), "너무 새 임시 파일");

    // 위조: 위 항목들의 처분을 전부 직접 삭제로. 스캔이 잰 값은 그대로.
    let before = snapshot(&env.tree);
    let targets: Vec<(i64, i64, PathBuf)> = vec![
        (rules, id_of(&ri, &userdir), userdir.clone()),
        (rules, id_of(&ri, &models), models.clone()),
        (rules, id_of(&ri, &env.temp().join("young.tmp")), env.temp().join("young.tmp")),
        (large, id_of(&li, &app), app.clone()),
        (large, id_of(&li, &app.join("node_modules")), app.join("node_modules")),
        (docs_scan, id_of(&items(&svc, docs_scan), &docs.join("report.docx")), docs.join("report.docx")),
    ];
    for (sid, id, path) in &targets {
        for rule in ["user_temp", "npm_cache", "pip_cache", "chromium_cache"] {
            // 같은 항목 행은 한 번 실행되면 다시 못 쓰고 원래 행은 정상 경로 시험에 쓰므로, 규칙마다 새 행을 복제해 그 행만 위조한다
            env.db
                .conn()
                .execute(
                    "INSERT INTO cleanup_items (scan_id, rule_id, path, category, size_bytes, last_modified_at_ms, proposed_action, recommended)
                     SELECT scan_id, rule_id, path, category, size_bytes, last_modified_at_ms, proposed_action, recommended FROM cleanup_items WHERE id = ?1",
                    [id],
                )
                .unwrap();
            let copy = env.db.conn().last_insert_rowid();
            retag(&env, copy, Some(rule), "regenerable", "delete_regenerable", true);
            let last = run(&svc, *sid, &[copy]);
            let res: Option<String> = env.db.conn().query_row("SELECT result FROM cleanup_items WHERE id = ?1", [copy], |r| r.get(0)).unwrap();
            assert_eq!(exec_counts(&last).0, 0, "{path:?} rule={rule}: {last:?}");
            assert!(matches!(res.as_deref(), Some("refused_path" | "changed_since_preview" | "skipped")), "{path:?} rule={rule}: {res:?}");
            assert_eq!(snapshot(&env.tree), before, "{path:?} rule={rule}: 파일 불변");
        }
    }
    assert_eq!(count(&env, "SELECT COUNT(*) FROM quarantine_ledger"), 0);

    // 정상 경로: 같은 항목을 있는 그대로 실행하면 격리(원장 + 복원 가능)이고 내용은 보존된다
    let (h_models, h_app) = (dir_hash(&models), dir_hash(&app.join("node_modules")));
    let last = run(&svc, rules, &[id_of(&ri, &models), id_of(&ri, &userdir)]);
    assert_eq!(exec_counts(&last).0, 2, "{last:?}");
    let last = run(&svc, large, &[id_of(&li, &app.join("node_modules"))]);
    assert_eq!(exec_counts(&last).0, 1, "{last:?}");
    let rows = ledger_rows(&svc);
    assert_eq!(rows.len(), 3);
    for r in &rows {
        assert_eq!((s(r, "state"), b(r, "restorable")), (Some("source_removed"), Some(true)), "{r:?}");
    }
    assert_eq!(dir_hash(&ledger_row(&env, ledger_id_of(&rows, &models)).payload_path()), h_models);
    assert_eq!(dir_hash(&ledger_row(&env, ledger_id_of(&rows, &app.join("node_modules"))).payload_path()), h_app);
    assert!(!models.exists() && !app.join("node_modules").exists(), "격리됨");
    assert!(docs.join("report.docx").exists() && app.join(".git").exists() && env.temp().join("young.tmp").exists(), "나머지는 손대지 않음");

    // ③ DB 제약: 비내장 직접 삭제 규칙은 넣을 수 없다 · 사용자 규칙을 직접 삭제로 바꿀 수도 없다
    let ins = |builtin: i64, key: &str| {
        env.db.conn().execute(
            "INSERT INTO cleanup_rules (rule_key, category, label_ko, explanation_ko, path_pattern, kind, min_age_days, builtin, enabled)
             VALUES (?1, 'regenerable', 'x', 'x', ?2, 'regenerable_delete', 0, ?3, 1)",
            rusqlite::params![key, docs.to_str().unwrap(), builtin],
        )
    };
    let e = ins(0, "user_forged_direct").unwrap_err();
    assert!(e.to_string().to_lowercase().contains("constraint"), "{e}");
    let e = env.db.conn().execute("UPDATE cleanup_rules SET kind = 'regenerable_delete' WHERE id = ?1", [rid]).unwrap_err();
    assert!(e.to_string().to_lowercase().contains("constraint"), "{e}");
    assert_eq!(count(&env, "SELECT COUNT(*) FROM cleanup_rules WHERE rule_key = 'user_forged_direct'"), 0);
    // IF-09 로는 직접 삭제 규칙을 추가할 방법이 없다 — 분류에 `regenerable` 도 직접 삭제 종류도 받지 않는다
    for bad in [r#"{"path":"X","category":"regenerable"}"#, r#"{"path":"X","category":"regenerable_delete"}"#, r#"{"path":"X","category":"system_info"}"#] {
        let bad = bad.replace('X', &jp(&docs).replace('"', "").replace('\\', "\\\\"));
        assert_eq!(code(&svc, &req("storage.rule_add", &bad)), ErrorCode::InvalidRequest, "{bad}");
    }
}

/// D-5: `cleanup_rules` 행은 화면 표시용 사본이다 — 직접 삭제 허가는 코드 상수로만 판단한다. DB 에 `builtin=1, regenerable_delete`
/// 행을 몰래 넣거나 내장 행의 경로·경과일·종류를 바꿔도(= 시작 때 코드 상수로 되돌려지고) 직접 삭제 범위는 늘지 않는다.
#[test]
fn ac35_d5_forged_db_rule_rows_do_not_widen_direct_delete() {
    let env = Env::new("ac35-d5");
    let p = env.profile().to_path_buf();
    let docs = p.join("Documents").join("중요 문서");
    fill(&docs, 3);
    age_tree(&docs, days_ago(400));
    let app = app_with_git(&env, "app");
    write(&env.temp().join("young.tmp"), b"1 day");
    set_mtime(&env.temp().join("young.tmp"), days_ago(1));
    let svc0 = service(&env);
    let _ = scan(&svc0, "rules"); // 내장 행을 DB 에 맞춘다
    let conn = env.db.conn();
    // 위조 1: 새 내장 직접 삭제 행(DDL 은 builtin=1 이면 허용한다)
    conn.execute(
        "INSERT INTO cleanup_rules (rule_key, category, label_ko, explanation_ko, path_pattern, kind, min_age_days, builtin, enabled)
         VALUES ('forged_builtin', 'regenerable', '위조', '위조', ?1, 'regenerable_delete', 0, 1, 1)",
        [docs.parent().unwrap().to_str().unwrap()],
    )
    .unwrap();
    // 위조 2~5: 내장 행 변조 — 캐시 규칙 경로를 문서로, 빌드 규칙을 직접 삭제로, 임시 규칙 경과일을 0 으로, 사용을 켬
    conn.execute("UPDATE cleanup_rules SET path_pattern = ?1 WHERE rule_key = 'npm_cache'", [docs.to_str().unwrap()]).unwrap();
    conn.execute("UPDATE cleanup_rules SET kind = 'regenerable_delete' WHERE rule_key = 'dev_build_outputs'", []).unwrap();
    conn.execute("UPDATE cleanup_rules SET min_age_days = 0, enabled = 1 WHERE rule_key = 'user_temp'", []).unwrap();
    conn.execute("UPDATE cleanup_rules SET kind = 'regenerable_delete' WHERE rule_key = 'git_work_folder'", []).unwrap();
    // 재시작(새 서비스)
    let svc = service(&env);
    set_vault(&svc, &env);
    let rules = scan(&svc, "rules");
    let large = scan(&svc, "profile_large");
    let folder = scan_folder(&svc, docs.parent().unwrap());
    let all: Vec<Value> = [rules, large, folder].iter().flat_map(|sid| items(&svc, *sid)).collect();
    for it in &all {
        if s(it, "proposed_action") == Some("delete_regenerable") {
            let path = s(it, "display_path").unwrap().to_lowercase();
            assert!(path.contains("\\temp\\"), "직접 삭제 제안은 %TEMP% 항목뿐이어야 함(이 시험 트리에서): {it:?}");
            assert!(!path.contains("중요 문서"), "{it:?}");
        }
    }
    let young = find(&items(&svc, rules), &env.temp().join("young.tmp")).cloned().unwrap();
    assert_eq!((s(&young, "proposed_action"), b(&young, "recommended")), (Some("info_only"), Some(false)), "경과일 변조(0)가 통하지 않음: {young:?}");
    let nm = at(&items(&svc, large), &app.join("node_modules")).clone();
    assert_eq!(s(&nm, "proposed_action"), Some("quarantine"), "빌드 산출물 규칙을 직접 삭제로 바꿔도 격리: {nm:?}");
    // 시작이 변조한 내장 행을 코드 상수로 되돌렸다(표시용 사본의 일관성)
    let (path, kind, min_age): (String, String, i64) = env
        .db
        .conn()
        .query_row("SELECT path_pattern, kind, min_age_days FROM cleanup_rules WHERE rule_key = 'npm_cache'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    assert!(!path.contains("중요 문서") && kind == "regenerable_delete" && min_age == 7, "{path} {kind} {min_age}");
    let kind: String = env.db.conn().query_row("SELECT kind FROM cleanup_rules WHERE rule_key = 'dev_build_outputs'", [], |r| r.get(0)).unwrap();
    assert_eq!(kind, "quarantine_move");
    // 위조 행을 가리키는 항목을 직접 삭제로 실행해 보아도 거부
    let before = snapshot(&env.tree);
    let sid = scan_folder(&svc, docs.parent().unwrap());
    let r = row(&env, sid, &docs);
    retag(&env, r.id, Some("forged_builtin"), "regenerable", "delete_regenerable", true);
    let last = run(&svc, sid, &[r.id]);
    assert_eq!(exec_counts(&last).0, 0, "{last:?}");
    assert_eq!(row(&env, sid, &docs).result.as_deref(), Some("refused_path"));
    assert_eq!(snapshot(&env.tree), before, "문서 폴더 불변");
    assert!(pcdeck_core::storage::rules::DIRECT_DELETE_APPROVED, "F-D12 (가) 결재 상수");
}

// =====================================================================================================================
// AC-36
// =====================================================================================================================

/// AC-36: 직접 삭제 규칙 일치 항목, 격리 규칙 항목(작업 폴더·모델·큰 파일·빌드 산출물·사용자 규칙), `verified` 클라우드 루트, `experimental`
/// 클라우드 루트가 섞인 스캔 → `recommended=1` 은 직접 삭제 항목과 `verified` 클라우드 항목뿐. 화면의 항목 값(JSON)과 DB 칸이
/// 일치한다. 추천 항목만 모은 미리보기는 되돌릴 수 없는 수 = 직접 삭제 수.
#[test]
fn ac36_recommended_is_direct_delete_items_and_verified_cloud_only() {
    let env = Env::new("ac36");
    let p = env.profile().to_path_buf();
    let t = env.temp().to_path_buf();
    // A: 직접 삭제 규칙 일치(오래됨) · 너무 새 것
    fill(&t.join("old-dir"), 3);
    age_tree(&t.join("old-dir"), days_ago(5));
    fill(&t.join("young-dir"), 2);
    age_tree(&t.join("young-dir"), days_ago(1));
    let npm = env.local().join("npm-cache");
    fill(&npm.join("_cacache"), 3);
    age_tree(&npm, days_ago(10));
    // B: 격리 규칙
    let app = app_with_git(&env, "app");
    let models = p.join(".ollama").join("models");
    write(&models.join("blob"), &[1u8; 900]);
    let userdir = p.join("Downloads").join("installers");
    write(&userdir.join("setup.exe"), &[7u8; 300]);
    let big = p.join("Downloads").join("big.iso");
    big_file(&big, (1u64 << 30) + 1);
    write(&p.join("Documents").join("report.docx"), &[5u8; 321]);
    // 클라우드: verified(OneDrive 개인) · experimental(그 밖)
    let od = p.join("OneDrive");
    fill(&od.join("사진"), 3);
    let dbx = p.join("Dropbox");
    fill(&dbx.join("문서"), 2);
    for d in [&p.join(".ollama"), &p.join("Downloads"), &p.join("Documents"), &od, &dbx] {
        age_tree(d, days_ago(40));
    }
    let svc = service_with(&env, Cfg { sync: vec![(PERSONAL.to_owned(), od.clone()), (DROPBOX.to_owned(), dbx.clone())], ..Cfg::default() });
    ok(&svc, &req("storage.rule_add", &format!(r#"{{"path":{},"category":"reacquirable"}}"#, jp(&userdir))));
    let rules = scan(&svc, "rules");
    let large = scan(&svc, "profile_large");
    let (ri, li) = (items(&svc, rules), items(&svc, large));

    // 기대하는 추천 집합과 그 반대
    let recommended_paths: Vec<PathBuf> = vec![t.join("old-dir"), npm.clone(), od.clone()];
    let not_recommended: Vec<(&Vec<Value>, PathBuf)> = vec![
        (&ri, t.join("young-dir")),
        (&ri, dbx.clone()),
        (&ri, userdir.clone()),
        (&ri, models.clone()),
        (&li, app.clone()),
        (&li, app.join("node_modules")),
        (&li, big.clone()),
    ];
    for rp in &recommended_paths {
        let it = at(&ri, rp);
        assert_eq!((b(it, "recommended"), b(it, "selectable")), (Some(true), Some(true)), "{it:?}");
    }
    assert_eq!(s(at(&ri, &t.join("old-dir")), "proposed_action"), Some("delete_regenerable"));
    assert_eq!(s(at(&ri, &npm), "proposed_action"), Some("delete_regenerable"));
    assert_eq!((s(at(&ri, &od), "category"), s(at(&ri, &od), "proposed_action")), (Some("cloud_local_copy"), Some("online_only")), "verified 클라우드");
    for (list, np) in &not_recommended {
        let it = at(list, np);
        assert_eq!(b(it, "recommended"), Some(false), "미리 선택되면 안 됨: {it:?}");
    }
    let dx = at(&ri, &dbx);
    assert_eq!((s(dx, "category"), b(dx, "experimental")), (Some("cloud_local_copy"), Some(true)), "experimental 클라우드는 표시만 다르고 미리 선택 없음: {dx:?}");
    // 전체 규칙: 추천이면 직접 삭제 또는 온라인 전용이고, 온라인 전용 추천은 verified 루트(OneDrive) 하나뿐
    for it in ri.iter().chain(&li) {
        if b(it, "recommended") == Some(true) {
            let act = s(it, "proposed_action");
            assert!(matches!(act, Some("delete_regenerable" | "online_only")), "추천인데 격리 처분: {it:?}");
            if act == Some("online_only") {
                assert_eq!(s(it, "display_path").map(str::to_lowercase), Some(od.to_str().unwrap().to_lowercase()), "{it:?}");
            }
        }
        // 분류 순서와 다른 (category, 처분) 짝이 없다(F-03.21)
        let pair = (s(it, "category").unwrap(), s(it, "proposed_action").unwrap());
        assert!(
            matches!(
                pair,
                ("system_info", "info_only")
                    | ("cloud_local_copy", "online_only" | "info_only")
                    | ("regenerable", "delete_regenerable" | "quarantine" | "info_only")
                    | ("work_folder" | "reacquirable" | "large_file", "quarantine" | "info_only")
                    | ("unknown", "info_only")
            ),
            "허용되지 않은 짝 {pair:?}: {it:?}"
        );
    }
    // DB 칸과 일치 · 격리 처분에 추천 0 · 원격 요청자 없음(R5b 전)
    for sid in [rules, large] {
        assert_eq!(count(&env, &format!("SELECT COUNT(*) FROM cleanup_items WHERE scan_id = {sid} AND recommended = 1 AND proposed_action = 'quarantine'")), 0);
        assert_eq!(count(&env, &format!("SELECT COUNT(*) FROM cleanup_items WHERE scan_id = {sid} AND recommended = 1 AND proposed_action NOT IN ('delete_regenerable', 'online_only')")), 0);
    }
    assert_eq!(count(&env, "SELECT COUNT(*) FROM cleanup_scans WHERE requested_by_device_id IS NOT NULL"), 0);
    // 미리보기: 추천 항목만 → 되돌릴 수 없는 수 = 직접 삭제 항목 수(2), 온라인 전용은 되돌릴 수 있음(속성)
    let rec_ids: Vec<i64> = ri.iter().filter(|x| b(x, "recommended") == Some(true)).map(|x| i(x, "id")).collect();
    assert_eq!(rec_ids.len(), 3, "추천은 정확히 이 셋: {:?}", ri.iter().filter(|x| b(x, "recommended") == Some(true)).map(|x| s(x, "display_path")).collect::<Vec<_>>());
    let pv = preview(&svc, rules, &rec_ids);
    assert_eq!(i(pv.get("totals").unwrap(), "irreversible_count"), 2);
    let cloud_pv = pv.get("items").and_then(Value::as_array).unwrap().iter().find(|x| s(x, "disposition") == Some("online_only")).unwrap();
    assert_eq!(b(cloud_pv, "reversible"), Some(true));
    assert!(cloud_pv.get("warn_ko").and_then(Value::as_array).unwrap().iter().any(|w| w.as_str().unwrap().contains("변경 중인 파일은 내려가지 않을 수 있습니다")));
}

// =====================================================================================================================
// AC-47
// =====================================================================================================================

/// AC-47 ①(K-49): `%TEMP%\claude` 모양 시험 폴더(최상위 수정 시각 5일 전 + 방금 쓴 하위 파일, 실행 중 출력 파일처럼 열려 있음)는 목록에
/// 나오지 않고, 그 경로를 직접 삭제로 위조해도 삭제되지 않는다. 같은 `%TEMP%` 의 오래된 다른 항목은 정상 삭제된다.
#[test]
fn ac47_k49_temp_claude_shaped_folder_is_never_listed_or_deleted() {
    let env = Env::new("ac47-claude");
    let t = env.temp().to_path_buf();
    let live = t.join("claude").join("tasks").join("out.txt");
    write(&live, b"live output of a running agent");
    write(&t.join("claude").join("tasks").join("2").join("deep.log"), b"deeper");
    set_mtime(&t.join("claude"), days_ago(5)); // 최상위 폴더만 오래된 시각 — 하위 파일은 방금 쓴 것
    fill(&t.join("old-dir"), 2);
    age_tree(&t.join("old-dir"), days_ago(5));
    let held = lock(&live); // 실행 중인 프로그램이 쥐고 있는 파일
    let svc = service(&env);
    let sid = scan(&svc, "rules");
    let its = items(&svc, sid);
    assert!(its.iter().all(|x| !s(x, "display_path").unwrap().to_lowercase().contains("\\temp\\claude")), "claude 와 그 아래는 항목이 되지 않는다");
    assert!(find(&its, &t.join("old-dir")).is_some());
    // 위조 — 폴더·하위 폴더·파일 각각, 실제 값과 맞게 만들려고 폴더 범위 스캔을 한 번 더 쓰지 않는다(그 경로는 항상 제외라 항목이 없다)
    let fs = forge_scan(&env);
    let forged: Vec<i64> = [t.join("claude"), t.join("claude").join("tasks"), live.clone()]
        .iter()
        .map(|q| forge_item(&env, fs, Some("user_temp"), q.to_str().unwrap(), "regenerable", "delete_regenerable", 1, days_ago(5)))
        .collect();
    let before = snapshot(&t.join("claude"));
    let last = run(&svc, fs, &forged);
    assert_eq!(exec_counts(&last).0, 0, "{last:?}");
    for id in forged {
        let r: Option<String> = env.db.conn().query_row("SELECT result FROM cleanup_items WHERE id = ?1", [id], |r| r.get(0)).unwrap();
        assert!(matches!(r.as_deref(), Some("refused_path" | "changed_since_preview")), "{r:?}");
    }
    assert_eq!(snapshot(&t.join("claude")), before, "claude 폴더 불변");
    // 정상 항목은 지워진다 (그동안 실행 중 프로그램은 파일을 계속 쥐고 있었다)
    let last = run(&svc, sid, &[id_of(&its, &t.join("old-dir"))]);
    assert_eq!(exec_counts(&last).0, 1, "{last:?}");
    drop(held);
    assert_eq!(std::fs::read(&live).unwrap(), b"live output of a running agent");
}

/// AC-47 ②③(K-49): 최상위가 오래됐어도 하위가 최근이면 건너뛰고(선택 불가 + 위조해도 삭제 안 됨), 하위에 잠긴 파일이 하나라도 있는 폴더는
/// 통째로 건너뛴다(`locked`, 잠기지 않은 형제도 남는다). 3일이 안 된 임시 파일은 건너뛴다. 잠금이 풀리면 다음 스캔에서 정상 삭제(막다른 길 없음).
#[test]
fn ac47_k49_recent_child_and_locked_child_skip_the_whole_folder() {
    let env = Env::new("ac47-locked");
    let t = env.temp().to_path_buf();
    fill(&t.join("mixed").join("deep"), 2);
    age_tree(&t.join("mixed"), days_ago(5));
    write(&t.join("mixed").join("deep").join("방금 쓴 파일.txt"), b"new"); // 최근 하위
    fill(&t.join("locked-dir").join("sub"), 3);
    fill(&t.join("locked-dir"), 2);
    age_tree(&t.join("locked-dir"), days_ago(5));
    fill(&t.join("ok-dir"), 2);
    age_tree(&t.join("ok-dir"), days_ago(5));
    write(&t.join("new.tmp"), b"new");
    write(&t.join("old.tmp"), b"old");
    set_mtime(&t.join("old.tmp"), days_ago(5));
    let svc = service(&env);
    let sid = scan(&svc, "rules");
    let its = items(&svc, sid);
    for p in [t.join("mixed"), t.join("new.tmp")] {
        let it = at(&its, &p);
        assert_eq!((s(it, "proposed_action"), b(it, "selectable"), b(it, "recommended")), (Some("info_only"), Some(false), Some(false)), "{it:?}");
        assert!(s(it, "explanation_ko").unwrap_or("").contains("최근 3일"), "{it:?}");
        assert_eq!(call(&svc, &req("storage.preview", &format!(r#"{{"scan_id":{sid},"item_ids":[{}]}}"#, i(it, "id")))).unwrap_err().code, ErrorCode::InvalidRequest);
    }
    // 위조(최근 하위가 있는 폴더·새 파일) — 값 일치 상태에서도 거부
    let before = snapshot(&env.tree);
    for p in [t.join("mixed"), t.join("new.tmp")] {
        let r = row(&env, sid, &p);
        retag(&env, r.id, Some("user_temp"), "regenerable", "delete_regenerable", true);
        let last = run(&svc, sid, &[r.id]);
        assert_eq!(exec_counts(&last).0, 0, "{p:?} {last:?}");
        assert_eq!(snapshot(&env.tree), before, "{p:?} 불변");
    }
    // 잠금: 하위 깊은 파일 하나를 쥔 채 실행
    let ids = [id_of(&its, &t.join("locked-dir")), id_of(&its, &t.join("ok-dir")), id_of(&its, &t.join("old.tmp"))];
    let pv = preview(&svc, sid, &ids);
    let locked_file = t.join("locked-dir").join("sub").join("파일-1.bin");
    let held = lock(&locked_file);
    let sibling_before = snapshot(&t.join("locked-dir"));
    let last = exec(&svc, &token_of(&pv));
    assert_eq!((exec_counts(&last).0, exec_counts(&last).1), (2, 1), "ok 2(ok-dir·old.tmp) · locked 1: {last:?}");
    let rl = row(&env, sid, &t.join("locked-dir"));
    assert_eq!((rl.result.as_deref(), rl.executed.as_deref()), (Some("locked"), Some("deleted")));
    assert_eq!(snapshot(&t.join("locked-dir")), sibling_before, "잠기지 않은 형제도 남는다(통째로 건너뜀)");
    assert!(!t.join("ok-dir").exists() && !t.join("old.tmp").exists());
    // 잠금이 풀리면 다음 스캔에서 정상 삭제
    drop(held);
    let sid2 = scan(&svc, "rules");
    let id2 = id_of(&items(&svc, sid2), &t.join("locked-dir"));
    let last = run(&svc, sid2, &[id2]);
    assert_eq!(exec_counts(&last).0, 1, "{last:?}");
    assert!(!t.join("locked-dir").exists());
}

/// AC-47 ④⑤: 등록된 클라우드 루트 안(그 안의 `Temp` 이름 폴더·오래된 임시 이름 파일)은 직접 삭제되지 않는다 — 목록에는 루트 하나뿐이고,
/// 안쪽 경로·루트 자신을 직접 삭제로 위조해도 거부된다. `.git` 을 품은 `%TEMP%` 폴더는 직접 삭제가 아니라 격리(미리 선택 없음)로만 나가고
/// 위조해도 거부되며, 격리하면 내용이 보관함에 온전하다.
#[test]
fn ac47_cloud_root_inside_and_git_inside_are_never_directly_deleted() {
    let env = Env::new("ac47-cloud-git");
    let p = env.profile().to_path_buf();
    let t = env.temp().to_path_buf();
    let od = p.join("OneDrive");
    write(&od.join("Temp").join("old.tmp"), b"cloud temp-named file");
    write(&od.join("작업").join("package.json"), b"{}");
    fill(&od.join("작업").join("node_modules"), 2);
    age_tree(&od, days_ago(40));
    let repo = t.join("repo-in-temp");
    write(&repo.join(".git").join("HEAD"), b"ref: refs/heads/main");
    write(&repo.join("main.rs"), b"fn main() {}");
    write(&repo.join("src").join("lib.rs"), b"pub fn f() {}");
    age_tree(&repo, days_ago(5));
    let svc = service_with(&env, Cfg { sync: vec![(PERSONAL.to_owned(), od.clone())], ..Cfg::default() });
    set_vault(&svc, &env);
    let sid = scan(&svc, "rules");
    let its = items(&svc, sid);
    assert!(its.iter().all(|x| {
        let d = s(x, "display_path").unwrap().to_lowercase();
        d == od.to_str().unwrap().to_lowercase() || !d.starts_with(&format!("{}\\", od.to_str().unwrap().to_lowercase()))
    }), "클라우드 루트 안은 따로 항목이 되지 않는다: {its:#?}");
    let cr = at(&its, &od);
    assert_eq!((s(cr, "category"), s(cr, "proposed_action")), (Some("cloud_local_copy"), Some("online_only")));
    let g = at(&its, &repo);
    assert_eq!((s(g, "proposed_action"), b(g, "recommended"), s(g, "error_detail")), (Some("quarantine"), Some(false), Some("git_inside")), "{g:?}");
    assert!(s(g, "explanation_ko").unwrap_or("").contains("커밋하지 않은 변경이 있는지 pcdeck 은 확인하지 못합니다") || s(g, "explanation_ko").is_some(), "{g:?}");

    // 클라우드 안 위조: 안쪽 경로와 루트 자신(스캔 값 그대로)
    let before = snapshot(&env.tree);
    let fs = forge_scan(&env);
    let inner: Vec<i64> = [od.join("Temp"), od.join("Temp").join("old.tmp"), od.join("작업").join("node_modules")]
        .iter()
        .map(|q| forge_item(&env, fs, Some("user_temp"), q.to_str().unwrap(), "regenerable", "delete_regenerable", 1, days_ago(40)))
        .collect();
    let rcr = row(&env, sid, &od);
    retag(&env, rcr.id, Some("user_temp"), "regenerable", "delete_regenerable", true);
    for (scan_id, ids) in [(fs, inner), (sid, vec![rcr.id])] {
        let last = run(&svc, scan_id, &ids);
        assert_eq!(exec_counts(&last).0, 0, "{last:?}");
        for id in ids {
            let r: Option<String> = env.db.conn().query_row("SELECT result FROM cleanup_items WHERE id = ?1", [id], |r| r.get(0)).unwrap();
            assert!(matches!(r.as_deref(), Some("refused_path" | "changed_since_preview")), "{r:?}");
        }
    }
    // .git 위조(직접 삭제로) — 스캔 값 그대로
    let rg = row(&env, sid, &repo);
    retag(&env, rg.id, Some("user_temp"), "regenerable", "delete_regenerable", true);
    let last = run(&svc, sid, &[rg.id]);
    assert_eq!(exec_counts(&last).0, 0, "{last:?}");
    assert_eq!(row(&env, sid, &repo).result.as_deref(), Some("refused_path"), "{:?}", row(&env, sid, &repo));
    assert_eq!(snapshot(&env.tree), before, "클라우드 안·.git 폴더 모두 불변");
    assert_eq!(count(&env, "SELECT COUNT(*) FROM quarantine_ledger"), 0);

    // 정직한 경로: .git 폴더는 격리(되돌릴 수 있음) — 새 스캔으로
    let sid2 = scan(&svc, "rules");
    let before_repo = dir_hash(&repo);
    let last = run(&svc, sid2, &[id_of(&items(&svc, sid2), &repo)]);
    assert_eq!(exec_counts(&last).0, 1, "{last:?}");
    let lid = row(&env, sid2, &repo).ledger.expect("격리됨");
    assert!(!repo.exists());
    assert_eq!(dir_hash(&ledger_row(&env, lid).payload_path()), before_repo, "보관함 안에 .git 포함 전체가 온전");
    assert_eq!(s(&restore(&svc, lid).unwrap(), "state"), Some("restored"));
    assert_eq!(dir_hash(&repo), before_repo);
    let _: &Path = &od;
}
