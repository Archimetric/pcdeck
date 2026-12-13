//! R3-T1 — 내장 규칙(§3.4.1)·`cleanup_rules` 동기화·D-5 위조 반증·사용자 규칙 ②′·직접 삭제 증서(D-7)·루트 주입 경계(D-2).
//! 파일 작업은 전부 `%TEMP%\pcdeck-r3\<실행ID>\` 시험 트리 안. 이 시험은 아무것도 지우거나 옮기지 않는다.

#[path = "storage_scan_support.rs"]
mod support;

use pcdeck_core::home::RunMode;
use pcdeck_core::storage::fsops::read::stat_no_follow;
use pcdeck_core::storage::pathguard::PathRefusal;
use pcdeck_core::storage::roots::{InjectedLayout, RootsError, StorageRoots};
use pcdeck_core::storage::rules::{
    self, BUILTIN_RULES, BuiltinRule, DIRECT_DELETE_APPROVED, ProofRefusal, RuleContext, prove_regenerable, sync_builtin_rules,
};
use pcdeck_core::storage::scan::{self, CancelToken, Progress, ScanRequest};
use pcdeck_core::storage::types::{ErrorDetail, ItemResult, RuleKind, ScanScope};
use support::*;

#[path = "common/design_docs.rs"]
mod design_docs;

/// 공개 소스 트리(내부 설계 문서 폴더 없음)에서는 `None` — 시험이 건너뛴다(`common/design_docs.rs`).
fn doc_section() -> Option<String> {
    let d = design_docs::read("docs/plan/03-features.md")?;
    let s = d.find("#### 3.4.1 내장 정리 규칙 v1").unwrap();
    let e = s + d[s..].find("**D. 분류 순서**").unwrap();
    Some(d[s..e].to_owned())
}

/// 상수 15개(R12-T5)의 `rule_key`·`category`·`min_age_days`·종류(A/B/C/C′ 표)가 03 §3.4.1 원문과 같다.
#[test]
fn builtin_constants_match_03_tables() {
    assert!(DIRECT_DELETE_APPROVED); // 문서 없이도 되는 검사 — 공개 소스 트리에서도 돈다
    let Some(doc) = doc_section() else { return };
    let a_at = doc.find("**A. 직접 삭제 규칙**").unwrap();
    let b_at = doc.find("**B. 격리 이동 규칙**").unwrap();
    let c_at = doc.find("**C. 표시만 하는 규칙**").unwrap();
    let c2_at = doc.find("**C′. 되돌릴 수 없는 삭제 규칙**").unwrap();
    for rule in BUILTIN_RULES {
        let line_start = doc.find(&format!("| `{}` | {} |", rule.key(), rule.category().as_str()));
        let at = line_start.unwrap_or_else(|| panic!("03 표에 {} | {} 행 없음", rule.key(), rule.category().as_str()));
        let table = if at > c2_at {
            RuleKind::IrreversibleDelete
        } else if at > c_at {
            RuleKind::InfoOnly
        } else if at > b_at {
            RuleKind::QuarantineMove
        } else {
            RuleKind::RegenerableDelete
        };
        assert!(at > a_at);
        assert_eq!(rule.table_kind(), table, "{}", rule.key());
        if table != RuleKind::InfoOnly {
            // 행의 넷째 칸 = min_age_days
            let line = &doc[at..at + doc[at..].find('\n').unwrap()];
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
            assert_eq!(cells[4], rule.min_age_days().to_string(), "{} min_age_days", rule.key());
        }
    }
}

/// 시작 동기화: 13개 행 생성(승인 반영 종류), 다시 해도 변화 0, 손으로 바꾼 내장 행은 상수로 되돌림, 비내장 직접 삭제
/// 규칙은 DDL 이 거부(AC-35 셋째 줄).
#[test]
fn sync_creates_restores_and_ddl_refuses_user_direct_delete() {
    let env = Env::new("sync");
    let conn = env.db.conn();
    let r1 = sync_builtin_rules(conn).unwrap();
    assert_eq!(r1.inserted, 15);
    let r2 = sync_builtin_rules(conn).unwrap();
    assert_eq!((r2.inserted, r2.updated), (0, 0));
    let n: i64 = conn.query_row("SELECT count(*) FROM cleanup_rules WHERE builtin = 1", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 15);
    let kind: String = conn.query_row("SELECT kind FROM cleanup_rules WHERE rule_key = 'npm_cache'", [], |r| r.get(0)).unwrap();
    assert_eq!(kind, "regenerable_delete");
    conn.execute("UPDATE cleanup_rules SET path_pattern = 'C:\\Users\\x\\Documents', min_age_days = 0 WHERE rule_key = 'npm_cache'", [])
        .unwrap();
    let r3 = sync_builtin_rules(conn).unwrap();
    assert_eq!(r3.updated, 1);
    let (pat, age): (String, i64) = conn
        .query_row("SELECT path_pattern, min_age_days FROM cleanup_rules WHERE rule_key = 'npm_cache'", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!((pat.as_str(), age), (BuiltinRule::NpmCache.path_pattern(), 7));
    let err = conn.execute(
        "INSERT INTO cleanup_rules (rule_key, category, label_ko, explanation_ko, path_pattern, kind, min_age_days, builtin)
         VALUES ('user_x', 'regenerable', 'x', 'x', 'C:\\x', 'regenerable_delete', 0, 0)",
        [],
    );
    assert!(err.is_err(), "builtin=0 직접 삭제 규칙은 CHECK 가 거부");
}

/// 오래된 임시 항목·캐시를 담은 시험 프로필.
struct Fixture {
    env: Env,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let env = Env::new(name);
        let t = env.temp().to_path_buf();
        let old = days_ago(5);
        write(&t.join("old-file.tmp"), b"old");
        set_mtime(&t.join("old-file.tmp"), old);
        write(&t.join("old-dir").join("a").join("b.txt"), &[1u8; 300]);
        age_tree(&t.join("old-dir"), old);
        write(&t.join("mixed-dir").join("deep").join("new.txt"), b"new");
        age_tree(&t.join("mixed-dir"), old);
        set_mtime(&t.join("mixed-dir").join("deep").join("new.txt"), now());
        set_mtime(&t.join("mixed-dir"), old); // 최상위만 오래됨(K-49 ②)
        write(&t.join("new.tmp"), b"new");
        write(&t.join("claude").join("tasks").join("out.txt"), b"live");
        age_tree(&t.join("claude"), old);
        write(&t.join("link-dir").join("x.txt"), b"x");
        let target = env.tree.join("outside-target");
        write(&target.join("secret.bin"), &[9u8; 4096]);
        junction(&t.join("link-dir").join("j"), &target);
        age_tree(&t.join("link-dir").join("x.txt"), old);
        set_mtime(&t.join("link-dir"), old);
        write(&t.join("repo-in-temp").join(".git").join("HEAD"), b"ref");
        age_tree(&t.join("repo-in-temp"), old);
        let npm = env.local().join("npm-cache");
        write(&npm.join("_cacache").join("old.bin"), &[2u8; 1000]);
        write(&npm.join("_cacache").join("new.bin"), &[3u8; 10]);
        age_tree(&npm, days_ago(10));
        set_mtime(&npm.join("_cacache").join("new.bin"), now());
        let pip = env.local().join("pip").join("Cache");
        write(&pip.join("http").join("fresh.bin"), b"fresh");
        write(&env.profile().join("Documents").join("readme.txt"), b"doc");
        Fixture { env }
    }

    fn ctx(&self) -> RuleContext {
        self.env.ctx()
    }
}

/// 직접 삭제 증서: 일치·경과일·루트 안·`.git`·재분석 지점·클라우드·제외 폴더를 모두 본다. 파일 ID 를 묶는다.
#[test]
fn proof_granted_only_for_a_rule_items_that_pass_every_check() {
    let fx = Fixture::new("proof");
    let ctx = fx.ctx();
    let t = fx.env.temp().to_path_buf();

    let p = prove_regenerable(&ctx, &t.join("old-file.tmp")).unwrap();
    assert_eq!(p.rule(), BuiltinRule::UserTemp);
    assert!(!p.is_directory() && !p.per_file_age());
    assert_eq!(p.file_id(), stat_no_follow(&t.join("old-file.tmp")).unwrap().file_id, "증서에 파일 ID 가 묶인다");
    assert_eq!(p.measure().bytes, 3);
    assert!(!format!("{p:?}").contains("old-file"), "Debug 에 경로 없음");

    let d = prove_regenerable(&ctx, &t.join("old-dir")).unwrap();
    assert!(d.is_directory());
    assert_eq!(d.measure().bytes, 300);

    let npm = prove_regenerable(&ctx, &fx.env.local().join("npm-cache")).unwrap();
    assert_eq!(npm.rule(), BuiltinRule::NpmCache);
    assert!(npm.per_file_age());
    assert_eq!((npm.measure().old_bytes, npm.measure().old_files), (1000, 1), "새 파일은 경과일 합계에서 빠진다(D-4)");
    assert!(npm.file_old_enough(days_ago(8)) && !npm.file_old_enough(days_ago(6)));

    let refuse = |p: std::path::PathBuf| prove_regenerable(&ctx, &p).unwrap_err();
    assert_eq!(refuse(t.join("mixed-dir")), ProofRefusal::TooNew, "하위가 최근이면 최상위가 오래됐어도 건너뜀(K-49 ②)");
    assert_eq!(refuse(t.join("new.tmp")), ProofRefusal::TooNew);
    assert_eq!(refuse(t.join("claude")), ProofRefusal::Path(PathRefusal::Excluded), "%TEMP%\\claude 제외(K-49 ①)");
    assert_eq!(refuse(t.join("claude").join("tasks")), ProofRefusal::Path(PathRefusal::Excluded));
    assert_eq!(refuse(t.join("link-dir")), ProofRefusal::ReparseInside);
    assert_eq!(refuse(t.join("link-dir").join("j")), ProofRefusal::ReparseInside);
    assert_eq!(refuse(t.join("repo-in-temp")), ProofRefusal::GitInside);
    assert_eq!(refuse(t.clone()), ProofRefusal::NotDirectDeleteRule, "%TEMP% 자체는 항목이 아니다");
    assert_eq!(refuse(t.join("old-dir").join("a")), ProofRefusal::NotDirectDeleteRule, "최상위 아래는 규칙 항목이 아니다");
    assert_eq!(refuse(fx.env.local().join("pip").join("Cache")), ProofRefusal::NothingOld);
    assert_eq!(refuse(fx.env.layout.system_drive.join("x")), ProofRefusal::Path(PathRefusal::OutsideRoots));
    assert_eq!(refuse(fx.env.profile().join("Documents")), ProofRefusal::NotDirectDeleteRule);
    assert_eq!(refuse(t.join("does-not-exist")), ProofRefusal::Path(PathRefusal::NotFound));
    assert_eq!(refuse(t.join("old-file.tmp:stream")), ProofRefusal::Path(PathRefusal::Stream));
    assert_eq!(refuse(t.join("old-dir").join("..").join("old-file.tmp")), ProofRefusal::Path(PathRefusal::DotSegment));
    // 거부 → 실행 결과 칸
    assert_eq!(ProofRefusal::ReparseInside.item_result(), ItemResult::RefusedPath);
    assert_eq!(ProofRefusal::ReparseInside.error_detail(), Some(ErrorDetail::ReparseInside));
    assert_eq!(ProofRefusal::TooNew.item_result(), ItemResult::Skipped);
    assert_eq!(ProofRefusal::GitInside.error_detail(), Some(ErrorDetail::GitInside));
}

/// D-5 반증: DB 에 `builtin=1, kind='regenerable_delete'` 위조 행을 넣고 내장 행의 경로를 바꿔도 직접 삭제 범위는 늘지 않는다
/// (스캔은 그 경로를 알 수 없음으로, 증서는 거부).
#[test]
fn forged_db_rules_do_not_widen_direct_delete() {
    let fx = Fixture::new("forge");
    let docs = fx.env.profile().join("Documents");
    write(&docs.join("report.docx"), &[5u8; 774]);
    age_tree(&docs, days_ago(400));
    let conn = fx.env.db.conn();
    sync_builtin_rules(conn).unwrap();
    conn.execute(
        "INSERT INTO cleanup_rules (rule_key, category, label_ko, explanation_ko, path_pattern, kind, min_age_days, builtin)
         VALUES ('forged_docs', 'regenerable', '위조', '위조', ?1, 'regenerable_delete', 0, 1)",
        [docs.to_str().unwrap()],
    )
    .unwrap();
    conn.execute("UPDATE cleanup_rules SET path_pattern = ?1 WHERE rule_key = 'user_temp'", [docs.to_str().unwrap()]).unwrap();
    // 동기화 없이 바로 읽는 경로(RuleContext::new + 행 id)로도, load(동기화 포함)로도 같아야 한다
    let ids = rules::builtin_rule_ids(conn).unwrap();
    assert_eq!(ids.len(), 15, "위조 열쇠는 내장 id 에 안 들어간다(R12-T5 상수 15개)");
    let ctx_raw = RuleContext::new(fx.env.roots(), Vec::new(), Vec::new(), ids, now());
    for ctx in [ctx_raw, fx.ctx()] {
        assert_eq!(prove_regenerable(&ctx, &docs).unwrap_err(), ProofRefusal::NotDirectDeleteRule);
        assert_eq!(prove_regenerable(&ctx, &docs.join("report.docx")).unwrap_err(), ProofRefusal::NotDirectDeleteRule);
    }
    let ctx = fx.ctx();
    let out =
        scan::run(conn, &ctx, &ScanRequest { scope: ScanScope::Rules, root_path: None }, &CancelToken::new(), &Progress::new()).unwrap();
    let rows = rows(&fx.env.db, out.scan_id);
    assert!(!has_row(&rows, &docs), "R3-D1: rules 범위는 프로필 나머지를 걷지 않는다 — 위조 행이 범위를 늘리지도 않는다");
    assert!(rows.iter().all(|r| r.action != "delete_regenerable" || r.path.to_lowercase().contains("\\temp\\") || r.path.to_lowercase().contains("npm-cache")));
    // 프로필을 걷는 범위(R3-D1 — profile_large)에서도 위조 경로는 "알 수 없음" 크기 표시뿐
    let out = scan::run(conn, &ctx, &ScanRequest { scope: ScanScope::ProfileLarge, root_path: None }, &CancelToken::new(), &Progress::new())
        .unwrap();
    let rows = support::rows(&fx.env.db, out.scan_id);
    let d = row_at(&rows, &docs);
    assert_eq!((d.category.as_str(), d.action.as_str(), d.recommended), ("unknown", "info_only", false));
    // R3-D8 안 B 앞부분: profile_large 도 고정 규칙 경로(%TEMP% 바로 아래·캐시)를 rules 와 같은 처분으로 싣는다 — 그 밖은 직접 삭제 0
    assert!(rows.iter().all(|r| r.action != "delete_regenerable" || r.path.to_lowercase().contains("\\temp\\") || r.path.to_lowercase().contains("npm-cache")));
    assert!(rows.iter().all(|r| r.action != "delete_regenerable" || !r.path.starts_with(docs.to_str().unwrap())));
    let report = sync_builtin_rules(conn).unwrap();
    assert_eq!(report.unknown_builtin_rows, 1, "위조 행은 세기만 하고 읽지 않는다");
}

/// 사용자 규칙 ②′ 는 A 규칙보다 앞선다 — 같은 경로가 `npm-cache` 여도 격리 제안만, 증서 거부.
#[test]
fn user_rule_precedes_direct_delete() {
    let fx = Fixture::new("userrule");
    let npm = fx.env.local().join("npm-cache");
    let id = fx.env.add_user_rule("user_npm", &npm, "reacquirable");
    // 잘못된 사용자 규칙은 읽지 않는다(분류 밖·상대 경로)
    fx.env.add_user_rule("user_bad_cat", &fx.env.profile().join("x"), "regenerable");
    fx.env
        .db
        .conn()
        .execute(
            "INSERT INTO cleanup_rules (rule_key, category, label_ko, explanation_ko, path_pattern, kind, min_age_days, builtin)
             VALUES ('user_rel', 'work_folder', 'x', 'x', 'relative\\path', 'quarantine_move', 0, 0)",
            [],
        )
        .unwrap();
    let (users, skipped) = rules::load_user_rules(fx.env.db.conn()).unwrap();
    assert_eq!((users.len(), skipped), (1, 2));
    let ctx = fx.ctx();
    assert_eq!(prove_regenerable(&ctx, &npm).unwrap_err(), ProofRefusal::NotDirectDeleteRule);
    let out = scan::run(
        fx.env.db.conn(),
        &ctx,
        &ScanRequest { scope: ScanScope::Rules, root_path: None },
        &CancelToken::new(),
        &Progress::new(),
    )
    .unwrap();
    let rows = rows(&fx.env.db, out.scan_id);
    let r = row_at(&rows, &npm);
    assert_eq!((r.category.as_str(), r.action.as_str(), r.recommended, r.rule_id), ("reacquirable", "quarantine", false, Some(id)));
    assert_eq!(r.size, 1010, "사용자 규칙은 파일 경과일 합계가 아니라 전체 크기");
}

/// `.git` 작업 트리 안(조상에 `.git`)이면 임시 폴더 항목도 직접 삭제 증서가 안 나오고 스캔은 격리 제안으로 내린다.
#[test]
fn git_ancestor_blocks_direct_delete() {
    let tree = tree("gitprof");
    let base = tree.join("home");
    write(&base.join(".git").join("HEAD"), b"ref");
    let layout = InjectedLayout {
        tree: tree.clone(),
        profile: base.join("profile"),
        local_app_data: base.join("profile").join("AppData").join("Local"),
        temp: base.join("profile").join("AppData").join("Local").join("Temp"),
        system_drive: tree.join("system"),
    };
    mkdir(&layout.temp);
    write(&layout.temp.join("old.tmp"), b"o");
    set_mtime(&layout.temp.join("old.tmp"), days_ago(9));
    let env = Env::new("gitprof-db");
    let roots = StorageRoots::injected(RunMode::Test, &layout, env.home.root()).unwrap();
    let ctx = env.ctx_with(roots);
    assert_eq!(prove_regenerable(&ctx, &layout.temp.join("old.tmp")).unwrap_err(), ProofRefusal::GitInside);
    let out =
        scan::run(env.db.conn(), &ctx, &ScanRequest { scope: ScanScope::Rules, root_path: None }, &CancelToken::new(), &Progress::new())
            .unwrap();
    let rows = rows(&env.db, out.scan_id);
    let r = row_at(&rows, &layout.temp.join("old.tmp"));
    assert_eq!((r.category.as_str(), r.action.as_str(), r.recommended), ("regenerable", "quarantine", false));
    assert_eq!(r.error_detail.as_deref(), Some("git_inside"));
}

/// D-5 스위치 `false` 면 A 규칙 항목도 격리로(스캔 정책 — 실행 증서는 상수만 본다).
#[test]
fn approval_switch_off_turns_a_rules_into_quarantine() {
    let fx = Fixture::new("noapprove");
    let ctx = fx.ctx().with_policy(rules::Policy { direct_delete_approved: false });
    let out = scan::run(
        fx.env.db.conn(),
        &ctx,
        &ScanRequest { scope: ScanScope::Rules, root_path: None },
        &CancelToken::new(),
        &Progress::new(),
    )
    .unwrap();
    let rows = rows(&fx.env.db, out.scan_id);
    assert!(rows.iter().all(|r| r.action != "delete_regenerable"));
    let r = row_at(&rows, &fx.env.temp().join("old-file.tmp"));
    assert_eq!((r.action.as_str(), r.recommended), ("quarantine", false));
    assert!(r.explanation.contains("승인되지 않아"));
    assert_eq!(BuiltinRule::UserTemp.kind(false), RuleKind::QuarantineMove);
}

/// C-1 실제 읽기 모드 루트로는 증서가 OS 를 건드리기 전에 거부된다.
#[test]
fn real_readonly_roots_never_yield_a_proof() {
    let env = Env::new("realro");
    let roots = StorageRoots::resolve_os(RunMode::Test, true, env.home.root()).unwrap();
    assert!(!roots.allows_os_changes());
    let ctx = env.ctx_with(roots);
    let any = ctx.roots.temp().as_path().join("anything.tmp");
    assert_eq!(prove_regenerable(&ctx, &any).unwrap_err(), ProofRefusal::ReadOnlyRoots);
}

/// 주입 경계: 실제 `%TEMP%` 밖·`%TEMP%\claude` 안·배치 칸이 트리 밖이면 거부, 운영 모드 주입 거부.
#[test]
fn injection_guards() {
    let env = Env::new("inject");
    let home = env.home.root();
    let temp = std::env::temp_dir();
    let outside = InjectedLayout::standard(temp.parent().unwrap());
    assert_eq!(
        StorageRoots::injected(RunMode::Test, &outside, home).unwrap_err(),
        RootsError::InjectedTreeUnsafe("tree_not_under_real_temp")
    );
    let claude = InjectedLayout::standard(&temp.join("claude").join("pcdeck-r3-x"));
    assert_eq!(
        StorageRoots::injected(RunMode::Test, &claude, home).unwrap_err(),
        RootsError::InjectedTreeUnsafe("tree_under_temp_claude")
    );
    let mut stray = env.layout.clone();
    stray.temp = temp.join("pcdeck-r3-stray");
    assert_eq!(
        StorageRoots::injected(RunMode::Test, &stray, home).unwrap_err(),
        RootsError::InjectedTreeUnsafe("layout_path_outside_tree")
    );
    assert_eq!(StorageRoots::injected(RunMode::Production, &env.layout, home).unwrap_err(), RootsError::InjectionOutsideTestMode);
    let roots = env.roots();
    assert!(roots.allows_os_changes());
    assert!(roots.user_temp_valid());
    assert!(roots.is_excluded(&pcdeck_core::storage::pathguard::normalize(&env.temp().join("claude")).unwrap()));
    assert!(roots.is_excluded(&pcdeck_core::storage::pathguard::normalize(home).unwrap()));
}

/// `%TEMP%` 가 프로필 밖이면 `user_temp` 규칙 무효(§3.4.1) — 증서 거부, 스캔에 임시 항목 없음.
#[test]
fn temp_outside_profile_disables_user_temp() {
    let env = Env::new("tempout");
    let mut layout = env.layout.clone();
    layout.temp = env.tree.join("elsewhere-temp");
    write(&layout.temp.join("old.tmp"), b"o");
    set_mtime(&layout.temp.join("old.tmp"), days_ago(9));
    let roots = StorageRoots::injected(RunMode::Test, &layout, env.home.root()).unwrap();
    assert!(!roots.user_temp_valid());
    let ctx = env.ctx_with(roots);
    assert_eq!(prove_regenerable(&ctx, &layout.temp.join("old.tmp")).unwrap_err(), ProofRefusal::NotDirectDeleteRule);
    let out =
        scan::run(env.db.conn(), &ctx, &ScanRequest { scope: ScanScope::Rules, root_path: None }, &CancelToken::new(), &Progress::new())
            .unwrap();
    assert!(!has_row(&rows(&env.db, out.scan_id), &layout.temp.join("old.tmp")));
}
