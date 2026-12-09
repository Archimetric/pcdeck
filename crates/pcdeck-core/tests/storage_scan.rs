//! R3-T1 — 스캔(읽기 전용): 분류 순서 8단계 + ②′(RG2), K-49, 정션·심볼릭 링크(가짜 열거 계층), 긴 경로·한글,
//! `.git` 안 빌드 폴더, 클라우드 루트 안 임시 이름 폴더, 중복 합산 제거, 상한, 취소, 상위 N, 폴더 범위 검사, 재측정 일치.
//!
//! 파일 작업은 전부 `%TEMP%\pcdeck-r3\<실행ID>\` 시험 트리 안. 이 시험은 아무것도 지우거나 옮기지 않는다(스캔은 읽기만 —
//! 시험이 트리를 만들고 수정 시각을 맞출 뿐).

#[path = "storage_scan_support.rs"]
mod support;

use pcdeck_core::storage::fsops::read::DirEntry;
use pcdeck_core::storage::fsops::{
    ATTR_ARCHIVE, ATTR_DIRECTORY, ATTR_RECALL_ON_DATA_ACCESS, ATTR_REPARSE_POINT, FsError, IO_REPARSE_TAG_MOUNT_POINT,
    IO_REPARSE_TAG_SYMLINK,
};
use pcdeck_core::storage::pathguard::{PathRefusal, normalize};
use pcdeck_core::storage::rules::{BuiltinRule, ItemKind, LARGE_FILE_MIN_BYTES};
use pcdeck_core::storage::scan::{
    self, CancelToken, Lister, OsLister, Progress, ScanLimits, ScanRequest, ScanRequestError, measure_existing,
};
use pcdeck_core::storage::types::{Category, ScanScope, ScanStatus};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use support::*;

fn rules_req() -> ScanRequest {
    ScanRequest { scope: ScanScope::Rules, root_path: None }
}

fn folder_req(p: &Path) -> ScanRequest {
    ScanRequest { scope: ScanScope::Folder, root_path: Some(p.to_path_buf()) }
}

/// 8단계 + ②′ 가 모두 나오는 시험 프로필.
struct Full {
    env: Env,
    cloud: PathBuf,
    user_rule: PathBuf,
    user_rule_id: i64,
    app: PathBuf,
    lib: PathBuf,
    models: PathBuf,
    big: PathBuf,
    docs: PathBuf,
    quarantine: PathBuf,
    chrome_cache: PathBuf,
    edge_code_cache: PathBuf,
}

fn build_full(name: &str) -> Full {
    let env = Env::new(name);
    let p = env.profile().to_path_buf();
    let t = env.temp().to_path_buf();
    let l = env.local().to_path_buf();
    let sys = env.layout.system_drive.clone();
    let old = days_ago(40);

    // ① 시스템
    write(&sys.join("pagefile.sys"), &[0u8; 4096]);
    write(&sys.join("$Recycle.Bin").join("S-1-5-21-0").join("$Rabc.txt"), &[0u8; 100]);
    write(&sys.join("Windows").join("System32").join("a.dll"), &[0u8; 2000]);
    write(&sys.join("Program Files").join("App").join("app.exe"), &[0u8; 3000]);
    write(&sys.join("Windows.old").join("x.txt"), &[0u8; 50]);
    write(&sys.join("other.txt"), &[0u8; 10]);

    // ③ A 규칙
    write(&t.join("old-file.tmp"), &[1u8; 11]);
    write(&t.join("old-dir").join("a").join("b.txt"), &[1u8; 300]);
    write(&t.join("mixed-dir").join("deep").join("new.txt"), b"new");
    write(&t.join("new.tmp"), b"new");
    write(&t.join("claude").join("tasks").join("out.txt"), b"live");
    write(&t.join("repo-in-temp").join(".git").join("HEAD"), b"ref");
    let npm = l.join("npm-cache");
    write(&npm.join("_cacache").join("old.bin"), &[2u8; 1000]);
    write(&npm.join("_cacache").join("new.bin"), &[3u8; 10]);
    let chrome_cache = l.join("Google").join("Chrome").join("User Data").join("Default").join("Cache");
    write(&chrome_cache.join("Cache_Data").join("f_000001"), &[4u8; 500]);
    write(&l.join("Google").join("Chrome").join("User Data").join("Default").join("Preferences"), &[0u8; 70]);
    let edge_code_cache = l.join("Microsoft").join("Edge").join("User Data").join("Profile 1").join("Code Cache");
    write(&edge_code_cache.join("js").join("x"), &[4u8; 250]);

    // ② 클라우드 루트(프로필 안) — 안에 임시 이름 폴더·빌드 폴더가 있어도 ② 하나
    let cloud = p.join("OneDrive");
    write(&cloud.join("Temp").join("old.tmp"), &[6u8; 600]);
    write(&cloud.join("proj").join("package.json"), b"{}");
    write(&cloud.join("proj").join("node_modules").join("m.js"), &[6u8; 400]);
    env.register_cloud_root(&cloud, "verified");

    // ②′ 사용자 규칙
    let user_rule = p.join("Downloads").join("installers");
    write(&user_rule.join("setup.exe"), &[7u8; 900]);
    let user_rule_id = env.add_user_rule("user_installers", &user_rule, "reacquirable");

    // ④·⑤ — .git 작업 폴더 안 빌드 폴더(④ 가 ⑤ 보다 앞선다 — 따로 항목, ⑤ 크기에서 빠짐)
    let app = p.join("projects").join("app");
    write(&app.join(".git").join("HEAD"), &[8u8; 20]);
    write(&app.join("package.json"), &[8u8; 30]);
    write(&app.join("src").join("main.js"), &[8u8; 40]);
    write(&app.join("node_modules").join("dep").join("index.js"), &[8u8; 5000]);
    write(&app.join("dist").join("bundle.js"), &[8u8; 700]);
    let lib = p.join("projects").join("lib");
    write(&lib.join("package.json"), &[9u8; 15]);
    write(&lib.join("node_modules").join("x.js"), &[9u8; 1200]);
    write(&p.join("projects").join("notes.txt"), &[9u8; 5]);

    // ⑥ 모델
    let models = p.join(".ollama").join("models");
    write(&models.join("blobs").join("sha256-abc"), &[1u8; 2048]);

    // ⑦ 큰 파일(미리 할당 1 GiB + 1 — 희소 파일은 로컬 차지가 작아 ⑦ 이 아니다, R3-D8 O-5)
    let big = p.join("big.iso");
    big_file(&big, LARGE_FILE_MIN_BYTES + 1);

    // ⑧ 알 수 없음
    let docs = p.join("Documents");
    write(&docs.join("report.docx"), &[5u8; 321]);

    // 항상 제외(격리 보관함 자리라고 가정)
    let quarantine = p.join("Q-box");
    write(&quarantine.join("payload.bin"), &[0u8; 999]);

    // 수정 시각: 전부 오래되게 → 일부만 새로
    age_tree(&p, old);
    age_tree(&sys, old);
    set_mtime(&t.join("mixed-dir").join("deep").join("new.txt"), now());
    set_mtime(&t.join("new.tmp"), now());
    set_mtime(&npm.join("_cacache").join("new.bin"), now());
    set_mtime(&t.join("claude").join("tasks").join("out.txt"), now());

    Full { env, cloud, user_rule, user_rule_id, app, lib, models, big, docs, quarantine, chrome_cache, edge_code_cache }
}

fn ctx_excluding(full: &Full) -> pcdeck_core::storage::rules::RuleContext {
    let mut roots = full.env.roots();
    roots.exclude(&full.quarantine);
    full.env.ctx_with(roots)
}

/// RG2: 분류 7종 + ②′ 가 실제 `cleanup_items.category` 에 찍히고(`rules` + `profile_large` 두 범위 합 — R3-D1), 순서·처분·
/// 미리 선택·중복 합산 제거가 규칙대로.
#[test]
fn rules_scan_classifies_every_stage_in_order() {
    let f = build_full("full");
    let ctx = ctx_excluding(&f);
    let out = scan::run(f.env.db.conn(), &ctx, &rules_req(), &CancelToken::new(), &Progress::new()).unwrap();
    assert_eq!(out.status, ScanStatus::Done);
    assert!(!out.truncated);
    let rows = rows(&f.env.db, out.scan_id);
    let t = f.env.temp().to_path_buf();
    let sys = f.env.layout.system_drive.clone();

    // R3-D1: `rules` 는 고정 규칙 경로 + 클라우드 루트(+ 사용자 규칙)만 — 프로필 어디에나 있는 ④⑤⑦ 과 ⑧ 은 없다.
    let cats: BTreeSet<&str> = rows.iter().map(|r| r.category.as_str()).collect();
    let want: BTreeSet<&str> = ["system_info", "cloud_local_copy", "regenerable", "reacquirable"].into_iter().collect();
    assert_eq!(cats, want, "rules 범위 분류");
    for p in [f.app.clone(), f.app.join("node_modules"), f.app.join("dist"), f.lib.join("node_modules"), f.big.clone(), f.docs.clone()] {
        assert!(!has_row(&rows, &p), "rules 범위는 프로필 전체를 걷지 않는다: {p:?}");
    }
    assert!(!has_row(&rows, &f.env.profile().join("projects")));
    assert!(rows.iter().all(|r| r.category != "unknown"));

    // ①
    for p in [sys.join("pagefile.sys"), sys.join("Windows"), sys.join("Program Files"), sys.join("Windows.old")] {
        let r = row_at(&rows, &p);
        assert_eq!((r.category.as_str(), r.action.as_str(), r.recommended), ("system_info", "info_only", false), "{p:?}");
    }
    // [R12-T5] F-35.5: v1.1 표시 전용 `recycle_bin` 행은 `recycle_bin_empty`(셸 질의로 드라이브별 항목)로 대체 — `$Recycle.Bin` 폴더는
    // 더 걷지 않는다(이 시험의 규칙 묶음에는 휴지통 드라이브가 없다 — 항목 0). 그 안의 경로는 ① 표지로 남는다.
    assert!(!has_row(&rows, &sys.join("$Recycle.Bin")) && rows_under(&rows, &sys.join("$Recycle.Bin")).is_empty());
    assert_eq!(row_at(&rows, &sys.join("pagefile.sys")).rule_id, Some(rule_id(&f.env.db, "pagefile_family")));
    assert!(!has_row(&rows, &sys.join("other.txt")), "드라이브 루트는 걷지 않는다");
    // ②
    let c = row_at(&rows, &f.cloud);
    assert_eq!((c.category.as_str(), c.action.as_str(), c.recommended, c.rule_id), ("cloud_local_copy", "online_only", true, None));
    assert_eq!(c.size, 600 + 2 + 400);
    assert!(rows_under(&rows, &f.cloud).is_empty(), "클라우드 루트 안 임시 이름·빌드 폴더는 따로 항목이 되지 않는다");
    // ②′
    let u = row_at(&rows, &f.user_rule);
    assert_eq!((u.category.as_str(), u.action.as_str(), u.recommended, u.rule_id), ("reacquirable", "quarantine", false, Some(f.user_rule_id)));
    // ③
    for (p, size) in [(t.join("old-file.tmp"), 11), (t.join("old-dir"), 300)] {
        let r = row_at(&rows, &p);
        assert_eq!((r.category.as_str(), r.action.as_str(), r.recommended, r.size), ("regenerable", "delete_regenerable", true, size));
        assert_eq!(r.rule_id, Some(rule_id(&f.env.db, "user_temp")));
    }
    for p in [t.join("mixed-dir"), t.join("new.tmp")] {
        let r = row_at(&rows, &p);
        assert_eq!((r.category.as_str(), r.action.as_str(), r.recommended), ("regenerable", "info_only", false), "K-49 ② {p:?}");
        assert!(r.explanation.contains("최근 3일"));
    }
    assert!(!has_row(&rows, &t.join("claude")) && rows_under(&rows, &t.join("claude")).is_empty(), "K-49 ① claude 제외");
    let rt = row_at(&rows, &t.join("repo-in-temp"));
    assert_eq!((rt.action.as_str(), rt.recommended, rt.error_detail.as_deref()), ("quarantine", false, Some("git_inside")));
    let npm = row_at(&rows, &f.env.local().join("npm-cache"));
    assert_eq!((npm.action.as_str(), npm.recommended, npm.size), ("delete_regenerable", true, 1000), "캐시 크기 = 경과일 넘은 파일 합계");
    for p in [&f.chrome_cache, &f.edge_code_cache] {
        let r = row_at(&rows, p);
        assert_eq!((r.category.as_str(), r.action.as_str(), r.recommended), ("regenerable", "delete_regenerable", true));
    }
    // ⑥
    let m = row_at(&rows, &f.models);
    assert_eq!((m.category.as_str(), m.action.as_str(), m.size), ("reacquirable", "quarantine", 2048));
    // 제외
    assert!(!has_row(&rows, &f.quarantine) && rows_under(&rows, &f.quarantine).is_empty());
    // 미리 선택은 A 항목 + verified 클라우드뿐(F-03.5)
    for r in rows.iter().filter(|r| r.recommended) {
        assert!(r.action == "delete_regenerable" || r.action == "online_only", "{r:?}");
    }
    // 중복 합산 없음: 행 크기 합 = 걸으며 본 바이트(제외·시스템 밖 파일 빼고)
    let total: i64 = rows.iter().filter(|r| r.path.to_lowercase() != npm.path.to_lowercase()).map(|r| r.size).sum::<i64>() + 1010;
    assert_eq!(total as u64, out.bytes_seen, "모든 바이트가 정확히 한 항목에(F-03.21)");
    // 스캔 행
    let (status, cnt, seen, dev): (String, i64, i64, Option<String>) = f
        .env
        .db
        .conn()
        .query_row("SELECT status, item_count, bytes_seen, requested_by_device_id FROM cleanup_scans WHERE id = ?1", [out.scan_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap();
    assert_eq!((status.as_str(), cnt as usize, seen as u64, dev), ("done", rows.len(), out.bytes_seen, None));
    // 문구에 경로 없음
    for r in &rows {
        assert!(!r.explanation.contains(":\\"), "설명에 경로 금지: {}", r.explanation);
    }
}

/// R3-D1: `profile_large` 가 ④·⑤·⑦ 항목(격리 제안)을 싣고, 바로 아래 폴더 행은 그 항목·큰 파일 몫을 뺀 크기 — 두 번 세지
/// 않는다(모든 바이트가 정확히 한 행에).
#[test]
fn profile_large_carries_profile_wide_rules() {
    let f = build_full("full-large");
    let ctx = ctx_excluding(&f);
    let req = ScanRequest { scope: ScanScope::ProfileLarge, root_path: None };
    let out = scan::run(f.env.db.conn(), &ctx, &req, &CancelToken::new(), &Progress::new()).unwrap();
    assert_eq!(out.status, ScanStatus::Done);
    let rows = rows(&f.env.db, out.scan_id);
    // ④·⑤ — 따로 항목, ⑤ 크기에서 빠짐
    let app = row_at(&rows, &f.app);
    assert_eq!((app.category.as_str(), app.action.as_str(), app.recommended), ("work_folder", "quarantine", false));
    assert_eq!(app.size, 20 + 30 + 40, "node_modules·dist 는 ⑤ 에서 빠진다(F-03.21)");
    assert!(app.explanation.contains("커밋하지 않은 변경이 있는지 pcdeck 은 확인하지 못합니다"));
    for (p, size) in [(f.app.join("node_modules"), 5000), (f.app.join("dist"), 700), (f.lib.join("node_modules"), 1200)] {
        let r = row_at(&rows, &p);
        assert_eq!((r.category.as_str(), r.action.as_str(), r.recommended, r.size), ("regenerable", "quarantine", false, size));
        assert_eq!(r.rule_id, Some(rule_id(&f.env.db, "dev_build_outputs")));
    }
    assert!(!has_row(&rows, &f.app.join("src")));
    // ⑦
    let b = row_at(&rows, &f.big);
    assert_eq!((b.category.as_str(), b.action.as_str(), b.recommended), ("large_file", "quarantine", false));
    assert_eq!(b.size as u64, LARGE_FILE_MIN_BYTES + 1);
    // ⑧ — 바로 아래 폴더(크기만). 시험 트리의 파일은 전부 큰 파일 상위 30 안이라 폴더 행 + 그 안 파일 행으로 나뉜다 —
    // 둘을 합하면 "그 폴더에서 ④⑤⑦ 몫을 뺀 크기"
    let unknown_total = |p: &Path| -> i64 {
        let own = row_at(&rows, p);
        assert_eq!((own.category.as_str(), own.action.as_str(), own.recommended), ("unknown", "info_only", false), "{p:?}");
        own.size + rows_under(&rows, p).iter().filter(|r| r.category == "unknown").map(|r| r.size).sum::<i64>()
    };
    assert_eq!(unknown_total(&f.docs), 321);
    assert_eq!(unknown_total(&f.env.profile().join("projects")), 15 + 5, "④·⑤ 몫을 뺀다");
    assert!(rows_under(&rows, &f.app).iter().all(|r| r.category != "unknown"), "⑤ 안 파일은 따로 행이 되지 않는다");
    // 두 범위를 합하면 8단계 + ②′ 전부(RG2)
    let rules_out = scan::run(f.env.db.conn(), &ctx, &rules_req(), &CancelToken::new(), &Progress::new()).unwrap();
    let mut cats: BTreeSet<String> = rows.iter().map(|r| r.category.clone()).collect();
    cats.extend(support::rows(&f.env.db, rules_out.scan_id).into_iter().map(|r| r.category));
    for c in Category::ALL {
        assert!(cats.contains(c.as_str()), "분류 {} 가 없음", c.as_str());
    }
    // 중복 합산 없음 — 폴더 수(30 미만)·프로필 바로 아래 파일(큰 파일 하나)이라 모든 바이트가 정확히 한 행에
    let total: i64 = rows.iter().map(|r| r.size).sum();
    assert_eq!(total as u64, out.bytes_seen, "{rows:#?}");
    assert!(!has_row(&rows, &f.quarantine) && rows_under(&rows, &f.quarantine).is_empty());
}

/// R3-D1: `rules` 대상끼리 겹치면 바깥만 걷는다 — 모델 폴더가 사용자 규칙 폴더 안이면 사용자 규칙 하나(②′ 가 ⑥ 보다 앞섬),
/// `%TEMP%` 가 프로필 밖이면(`user_temp` 무효) 임시 항목 없음.
#[test]
fn rules_scope_nested_targets_counted_once() {
    let env = Env::new("rules-nested");
    let p = env.profile().to_path_buf();
    let models = p.join(".ollama").join("models");
    write(&models.join("blob"), &[1u8; 64]);
    write(&p.join(".ollama").join("id"), &[1u8; 8]);
    let rule_id = env.add_user_rule("user_ollama", &p.join(".ollama"), "reacquirable");
    let ctx = env.ctx();
    let out = scan::run(env.db.conn(), &ctx, &rules_req(), &CancelToken::new(), &Progress::new()).unwrap();
    let rows = rows(&env.db, out.scan_id);
    let u = row_at(&rows, &p.join(".ollama"));
    assert_eq!((u.rule_id, u.size), (Some(rule_id), 64 + 8));
    assert!(!has_row(&rows, &models), "안쪽 모델 폴더(⑥)는 바깥 ②′ 항목에 들어간다");
    let total: i64 = rows.iter().map(|r| r.size).sum();
    assert_eq!(total as u64, out.bytes_seen);
}

/// 실행 전 재측정(R3-T3 가 쓸 값)이 스캔 값과 같다 — 같은 엔진.
#[test]
fn remeasure_matches_scan_values() {
    let f = build_full("remeasure");
    let ctx = ctx_excluding(&f);
    let out = scan::run(f.env.db.conn(), &ctx, &rules_req(), &CancelToken::new(), &Progress::new()).unwrap();
    let mut rows = rows(&f.env.db, out.scan_id);
    let large = ScanRequest { scope: ScanScope::ProfileLarge, root_path: None };
    let out_large = scan::run(f.env.db.conn(), &ctx, &large, &CancelToken::new(), &Progress::new()).unwrap();
    rows.extend(support::rows(&f.env.db, out_large.scan_id));
    for (p, kind) in [
        (f.app.clone(), ItemKind::Builtin(BuiltinRule::GitWorkFolder)),
        (f.app.join("node_modules"), ItemKind::Builtin(BuiltinRule::DevBuildOutputs)),
        (f.env.temp().join("old-dir"), ItemKind::Builtin(BuiltinRule::UserTemp)),
        (f.env.temp().join("mixed-dir"), ItemKind::Builtin(BuiltinRule::UserTemp)),
    ] {
        let r = row_at(&rows, &p);
        let n = normalize(&p).unwrap();
        let rid = r.rule_id;
        let cat = Category::parse(&r.category).unwrap();
        assert_eq!(ctx.kind_for_row(rid, cat, &n), kind);
        let m = measure_existing(&ctx, &n, kind, None).unwrap();
        assert_eq!((m.bytes as i64, Some(m.newest_ms)), (r.size, r.last_modified), "{p:?}");
    }
    let npm = normalize(&f.env.local().join("npm-cache")).unwrap();
    let m = measure_existing(&ctx, &npm, ItemKind::Builtin(BuiltinRule::NpmCache), None).unwrap();
    assert_eq!(m.old_bytes as i64, row_at(&rows, npm.as_path()).size);
    let cloud = normalize(&f.cloud).unwrap();
    assert_eq!(ctx.kind_for_row(None, Category::CloudLocalCopy, &cloud), ItemKind::Cloud(0));
}

/// 정션: 따라가지 않는다(대상 크기 0), 항목은 `reparse_inside` 로 선택 불가. 긴 경로(>260, 한글)도 센다.
#[test]
fn junctions_not_followed_and_long_hangul_paths_counted() {
    let env = Env::new("junction");
    let t = env.temp().to_path_buf();
    let target = env.tree.join("outside-target");
    write(&target.join("secret.bin"), &[9u8; 4096]);
    write(&t.join("with-link").join("x.txt"), &[1u8; 10]);
    junction(&t.join("with-link").join("j"), &target);
    junction(&t.join("bare-link"), &target);
    let mut deep = t.join("긴경로-항목");
    for i in 0..8 {
        deep = deep.join(format!("한글-폴더-{i}-abcdefghijklmnopqrstuvwxyz0123456789"));
    }
    let deep_file = deep.join("마지막 파일.txt");
    write(&deep_file, &[3u8; 123]);
    assert!(deep_file.as_os_str().len() > 300);
    age_tree(&t.join("with-link").join("x.txt"), days_ago(9));
    age_tree(&t.join("긴경로-항목"), days_ago(9));
    let ctx = env.ctx();
    let out = scan::run(env.db.conn(), &ctx, &rules_req(), &CancelToken::new(), &Progress::new()).unwrap();
    let rows = rows(&env.db, out.scan_id);
    let w = row_at(&rows, &t.join("with-link"));
    assert_eq!((w.size, w.action.as_str(), w.recommended, w.error_detail.as_deref()), (10, "info_only", false, Some("reparse_inside")));
    let b = row_at(&rows, &t.join("bare-link"));
    assert_eq!((b.size, b.action.as_str(), b.error_detail.as_deref()), (0, "info_only", Some("reparse_inside")));
    let long = row_at(&rows, &t.join("긴경로-항목"));
    assert_eq!((long.size, long.action.as_str(), long.recommended), (123, "delete_regenerable", true));
    assert!(out.surrogates_not_followed >= 2);
    assert!(rows.iter().all(|r| !r.path.to_lowercase().contains("outside-target")));
}

/// 등록된 클라우드 루트가 `%TEMP%` 안에 있으면: 루트 자신은 ②, 그것을 품은 임시 항목은 선택 불가(`cloud_placeholder`).
#[test]
fn cloud_root_inside_temp_item_blocks_the_item() {
    let env = Env::new("cloudtemp");
    let t = env.temp().to_path_buf();
    let direct = t.join("sync-direct");
    let wrapper = t.join("wrapper");
    let nested = wrapper.join("sync-nested");
    write(&direct.join("a.txt"), &[1u8; 10]);
    write(&nested.join("b.txt"), &[1u8; 20]);
    write(&wrapper.join("c.txt"), &[1u8; 30]);
    age_tree(&t, days_ago(9));
    env.register_cloud_root(&direct, "experimental");
    env.register_cloud_root(&nested, "verified");
    let ctx = env.ctx();
    let out = scan::run(env.db.conn(), &ctx, &rules_req(), &CancelToken::new(), &Progress::new()).unwrap();
    let rows = rows(&env.db, out.scan_id);
    let d = row_at(&rows, &direct);
    assert_eq!((d.category.as_str(), d.action.as_str(), d.recommended), ("cloud_local_copy", "online_only", false), "experimental 은 미리 선택 없음");
    let n = row_at(&rows, &nested);
    assert_eq!((n.category.as_str(), n.recommended, n.size), ("cloud_local_copy", true, 20));
    let w = row_at(&rows, &wrapper);
    assert_eq!((w.category.as_str(), w.action.as_str(), w.size, w.error_detail.as_deref()), ("regenerable", "info_only", 30, Some("cloud_placeholder")));
}

/// 상한: 작은 상한이면 행은 상한까지만, 나머지는 합계에만(`truncated`).
#[test]
fn item_cap_truncates_rows_but_keeps_totals() {
    let env = Env::new("cap");
    let t = env.temp().to_path_buf();
    for i in 0..10 {
        write(&t.join(format!("f{i}.tmp")), &[1u8; 100]);
    }
    age_tree(&t, days_ago(9));
    let ctx = env.ctx();
    let ticket = scan::begin(env.db.conn(), &ctx, &rules_req()).unwrap();
    let progress = Progress::new();
    let out = scan::execute_with(
        env.db.conn(),
        &ctx,
        &OsLister,
        &ticket,
        ScanLimits { item_cap: 4, top_n: 30 },
        &CancelToken::new(),
        &progress,
    )
    .unwrap();
    assert!(out.truncated && progress.snapshot().truncated);
    assert!(out.rows_written <= 4);
    assert!(out.items_found > 4);
    let regen = Category::ALL.iter().position(|c| *c == Category::Regenerable).unwrap();
    assert!(out.category_bytes[regen] >= 100 * 10 - 400, "넘친 항목도 분류 합계에는 들어간다");
    assert_eq!(scan::ITEM_ROW_CAP, 50_000);
}

/// 느린 열거 계층(목록마다 2ms) — 취소 응답 시간을 잴 수 있게.
struct Slow<'a>(&'a dyn Lister);

impl Lister for Slow<'_> {
    fn list(&self, dir: &Path, out: &mut Vec<DirEntry>) -> Result<(), FsError> {
        std::thread::sleep(std::time::Duration::from_millis(2));
        self.0.list(dir, out)
    }
    fn local_size(&self, path: &Path, entry: &DirEntry) -> u64 {
        self.0.local_size(path, entry)
    }
    fn exists_no_follow(&self, path: &Path) -> bool {
        self.0.exists_no_follow(path)
    }
}

/// 취소: 미리 취소 → 즉시 `cancelled`·항목 0. 걷는 중 취소 → 1초 안에 멈춤.
#[test]
fn cancel_before_and_during_scan() {
    let env = Env::new("cancel");
    let docs = env.profile().join("many");
    for d in 0..300 {
        write(&docs.join(format!("d{d}")).join("x.txt"), b"x");
    }
    let ctx = env.ctx();
    let pre = CancelToken::new();
    pre.cancel();
    let out = scan::run(env.db.conn(), &ctx, &rules_req(), &pre, &Progress::new()).unwrap();
    assert_eq!((out.status, out.rows_written), (ScanStatus::Cancelled, 0));
    let st: String = env.db.conn().query_row("SELECT status FROM cleanup_scans WHERE id = ?1", [out.scan_id], |r| r.get(0)).unwrap();
    assert_eq!(st, "cancelled");
    let n: i64 = env.db.conn().query_row("SELECT count(*) FROM cleanup_items WHERE scan_id = ?1", [out.scan_id], |r| r.get(0)).unwrap();
    assert_eq!(n, 0);

    // R3-D1: rules 범위는 프로필을 걷지 않는다 — 프로필 아래 많은 폴더를 걷는 범위(profile_large)로 걷는 중 취소를 본다
    let large = ScanRequest { scope: ScanScope::ProfileLarge, root_path: None };
    let ticket = scan::begin(env.db.conn(), &ctx, &large).unwrap();
    let cancel = CancelToken::new();
    let progress = Progress::new();
    let fired = Mutex::new(None::<std::time::Instant>);
    let out = std::thread::scope(|s| {
        s.spawn(|| {
            while progress.snapshot().entries_seen == 0 {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
            *fired.lock().unwrap() = Some(std::time::Instant::now());
            cancel.cancel();
        });
        let slow = Slow(&OsLister);
        scan::execute_with(env.db.conn(), &ctx, &slow, &ticket, ScanLimits::default(), &cancel, &progress).unwrap()
    });
    let at = fired.lock().unwrap().expect("취소 신호를 보냈다");
    let latency = at.elapsed();
    assert_eq!(out.status, ScanStatus::Cancelled);
    assert!(latency < std::time::Duration::from_secs(1), "취소 응답 {latency:?}");
}

/// `profile_large`: 바로 아래 폴더 상위 N(큰 파일 몫을 뺀 크기)·큰 파일 상위 N.
#[test]
fn profile_large_top_n_with_subtraction() {
    let env = Env::new("large");
    let p = env.profile().to_path_buf();
    write(&p.join("A").join("small.bin"), &[0u8; 1000]);
    write(&p.join("A").join("huge.bin"), &[0u8; 50_000]);
    write(&p.join("B").join("mid.bin"), &[0u8; 20_000]);
    write(&p.join("B").join("other.bin"), &[0u8; 5_000]);
    write(&p.join("C").join("tiny.bin"), &[0u8; 10]);
    age_tree(&p, days_ago(40));
    let ctx = env.ctx();
    let ticket = scan::begin(env.db.conn(), &ctx, &ScanRequest { scope: ScanScope::ProfileLarge, root_path: None }).unwrap();
    let out = scan::execute_with(env.db.conn(), &ctx, &OsLister, &ticket, ScanLimits { item_cap: 50_000, top_n: 2 }, &CancelToken::new(), &Progress::new())
        .unwrap();
    let rows = rows(&env.db, out.scan_id);
    assert_eq!(rows.len(), 4, "{rows:#?}");
    assert_eq!(row_at(&rows, &p.join("A").join("huge.bin")).size, 50_000);
    assert_eq!(row_at(&rows, &p.join("B").join("mid.bin")).size, 20_000);
    assert_eq!(row_at(&rows, &p.join("B")).size, 5_000, "큰 파일 몫을 뺀다");
    assert_eq!(row_at(&rows, &p.join("A")).size, 1_000);
    assert!(!has_row(&rows, &p.join("C")));
    assert!(rows.iter().all(|r| r.action == "info_only" && !r.recommended));
}

/// 가짜 열거 계층: 심볼릭 링크(폴더·파일)·마운트 지점·내려받지 않은 클라우드 폴더는 열거하지 않는다.
/// 실제 심볼릭 링크는 권한(개발자 모드·관리자)이 있을 때만 따로 확인 — 없으면 "실제 미시험" 을 출력한다.
struct Fake {
    dirs: HashMap<String, Vec<DirEntry>>,
    listed: Mutex<Vec<String>>,
}

impl Lister for Fake {
    fn list(&self, dir: &Path, out: &mut Vec<DirEntry>) -> Result<(), FsError> {
        let k = dir.to_str().unwrap().to_lowercase();
        self.listed.lock().unwrap().push(k.clone());
        match self.dirs.get(&k) {
            Some(v) => {
                out.extend(v.iter().cloned());
                Ok(())
            }
            None => Err(FsError::os("FindFirstFileExW", 3)),
        }
    }
    fn local_size(&self, _path: &Path, entry: &DirEntry) -> u64 {
        entry.size
    }
    fn exists_no_follow(&self, _path: &Path) -> bool {
        false
    }
}

fn ent(name: &str, attributes: u32, tag: u32, size: u64, mtime: i64) -> DirEntry {
    DirEntry { name: name.into(), attributes, reparse_tag: tag, size, last_write_ms: mtime }
}

#[test]
fn fake_listing_symlinks_mount_points_and_cloud_dirs_are_not_entered() {
    let env = Env::new("fake");
    let old = days_ago(9);
    let key = |p: &Path| p.to_str().unwrap().to_lowercase();
    let t = env.temp().to_path_buf();
    let mut dirs = HashMap::new();
    dirs.insert(key(env.profile()), vec![ent("AppData", ATTR_DIRECTORY, 0, 0, old)]);
    dirs.insert(key(&env.profile().join("AppData")), vec![ent("Local", ATTR_DIRECTORY, 0, 0, old)]);
    dirs.insert(key(env.local()), vec![ent("Temp", ATTR_DIRECTORY, 0, 0, old)]);
    dirs.insert(
        key(&t),
        vec![
            ent("sym-dir", ATTR_DIRECTORY | ATTR_REPARSE_POINT, IO_REPARSE_TAG_SYMLINK, 0, old),
            ent("holder", ATTR_DIRECTORY, 0, 0, old),
            ent("cloudy", ATTR_DIRECTORY | ATTR_REPARSE_POINT | ATTR_RECALL_ON_DATA_ACCESS, 0x9000_601A, 0, old),
        ],
    );
    dirs.insert(
        key(&t.join("holder")),
        vec![
            ent("file-link.txt", ATTR_ARCHIVE | ATTR_REPARSE_POINT, IO_REPARSE_TAG_SYMLINK, 999, old),
            ent("mnt", ATTR_DIRECTORY | ATTR_REPARSE_POINT, IO_REPARSE_TAG_MOUNT_POINT, 0, old),
            ent("real.txt", ATTR_ARCHIVE, 0, 7, old),
        ],
    );
    let fake = Fake { dirs, listed: Mutex::new(Vec::new()) };
    let ctx = env.ctx();
    let ticket = scan::begin(env.db.conn(), &ctx, &rules_req()).unwrap();
    let out = scan::execute_with(env.db.conn(), &ctx, &fake, &ticket, ScanLimits::default(), &CancelToken::new(), &Progress::new()).unwrap();
    let rows = rows(&env.db, out.scan_id);
    let listed = fake.listed.lock().unwrap().clone();
    for never in [t.join("sym-dir"), t.join("cloudy"), t.join("holder").join("mnt")] {
        assert!(!listed.contains(&key(&never)), "열거하면 안 됨: {never:?}");
    }
    let s = row_at(&rows, &t.join("sym-dir"));
    assert_eq!((s.size, s.action.as_str(), s.error_detail.as_deref()), (0, "info_only", Some("reparse_inside")));
    let h = row_at(&rows, &t.join("holder"));
    assert_eq!((h.size, h.action.as_str(), h.error_detail.as_deref()), (7, "info_only", Some("reparse_inside")), "파일 심볼릭 링크 크기는 세지 않는다");
    let c = row_at(&rows, &t.join("cloudy"));
    assert_eq!((c.size, c.action.as_str(), c.error_detail.as_deref()), (0, "info_only", Some("cloud_placeholder")));

    // 실제 심볼릭 링크(권한이 있을 때만)
    let real = tree("symlink-real");
    write(&real.join("target").join("t.txt"), b"t");
    match std::os::windows::fs::symlink_dir(real.join("target"), real.join("sl")) {
        Ok(()) => {
            let mut v = Vec::new();
            OsLister.list(&real, &mut v).unwrap();
            let seen = v.iter().any(|e| e.name == "sl" && e.is_name_surrogate() && e.reparse_tag == IO_REPARSE_TAG_SYMLINK);
            assert!(seen, "실제 심볼릭 링크가 이름 대리로 보인다");
            println!("[R3-T1] 실제 심볼릭 링크 시험: 실행함(권한 있음)");
        }
        Err(e) => println!("[R3-T1] 실제 심볼릭 링크 시험: 실제 미시험(권한 없음 — OS 오류 {:?}), 가짜 열거 계층으로만 확인", e.raw_os_error()),
    }
}

/// 폴더 범위: 거부(드라이브 루트·시스템·제외·파일·정션 사슬·없음·폴더 없음) / 받아들임(묶음·규칙 경로 자체·클라우드 안·`.git`).
#[test]
fn folder_scope_validation_and_root_kinds() {
    let f = build_full("folder");
    let ctx = ctx_excluding(&f);
    let conn = f.env.db.conn();
    let sys = f.env.layout.system_drive.clone();
    let check = |req: ScanRequest| scan::begin(conn, &ctx, &req).map(|_| ()).map_err(|e| match e {
        scan::ScanStartError::Request(r) => r,
        scan::ScanStartError::Db(e) => panic!("{e}"),
    });
    assert_eq!(check(ScanRequest { scope: ScanScope::Folder, root_path: None }), Err(ScanRequestError::RootPathRequired));
    assert_eq!(check(ScanRequest { scope: ScanScope::Rules, root_path: Some(f.docs.clone()) }), Err(ScanRequestError::RootPathNotAllowed));
    assert_eq!(check(folder_req(Path::new("C:\\"))), Err(ScanRequestError::Path(PathRefusal::DriveRoot)));
    assert_eq!(check(folder_req(&sys.join("Windows").join("System32"))), Err(ScanRequestError::InsideSystem));
    assert_eq!(check(folder_req(&f.env.temp().join("claude"))), Err(ScanRequestError::Path(PathRefusal::Excluded)));
    assert_eq!(check(folder_req(&f.docs.join("report.docx"))), Err(ScanRequestError::NotADirectory));
    assert_eq!(check(folder_req(&f.docs.join("nope"))), Err(ScanRequestError::Path(PathRefusal::NotFound)));
    assert_eq!(check(folder_req(Path::new("\\\\server\\share\\x"))), Err(ScanRequestError::Path(PathRefusal::Unc)));
    let jt = f.env.tree.join("jt-target");
    write(&jt.join("inner").join("a.txt"), b"a");
    junction(&f.env.profile().join("jlink"), &jt);
    assert_eq!(check(folder_req(&f.env.profile().join("jlink").join("inner"))), Err(ScanRequestError::Path(PathRefusal::NameSurrogate)));
    assert!(ScanRequestError::InsideSystem.message_ko().contains("Windows"));

    let scan_folder = |p: &Path| {
        let out = scan::run(conn, &ctx, &folder_req(p), &CancelToken::new(), &Progress::new()).unwrap();
        let root: Option<String> =
            conn.query_row("SELECT root_path FROM cleanup_scans WHERE id = ?1", [out.scan_id], |r| r.get(0)).unwrap();
        assert_eq!(root.map(|s| s.to_lowercase()), Some(p.to_str().unwrap().to_lowercase()));
        rows(&f.env.db, out.scan_id)
    };
    // 묶음: projects → app(⑤)·node_modules(④)·lib 묶음
    let r = scan_folder(&f.env.profile().join("projects"));
    assert_eq!(row_at(&r, &f.app).category, "work_folder");
    assert_eq!(row_at(&r, &f.lib).category, "unknown");
    assert_eq!(row_at(&r, &f.lib.join("node_modules")).category, "regenerable");
    // 규칙 경로 자체
    let r = scan_folder(&f.env.local().join("npm-cache"));
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].action, "delete_regenerable");
    // 클라우드 루트 안 폴더 → ② 하나
    let r = scan_folder(&f.cloud.join("proj"));
    assert_eq!(r.len(), 1);
    assert_eq!((r[0].category.as_str(), r[0].size), ("cloud_local_copy", 402));
    // .git 작업 폴더 자체 → ⑤ 하나 + 안쪽 ④
    let r = scan_folder(&f.app);
    assert_eq!(row_at(&r, &f.app).category, "work_folder");
    assert_eq!(row_at(&r, &f.app.join("node_modules")).category, "regenerable");
}
