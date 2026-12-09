//! R12-T5 — 디스크 정리 보강(R-033, 03 F-35 · SPEC-R12 D-6·D-7·D-8 · §10 M-6·M-8·L-5): 내장 규칙 `thumbcache`·`crashdumps_user`·
//! `recycle_bin_empty`, 휴지통 실행기, 위험 확인 토큰, 원격 허용 판정(고정 목록 + 속성).
//!
//! **시험 안전**: 썸네일·덤프는 시험 트리(`%TEMP%\pcdeck-r3\<실행ID>\` 의 주입 `%LOCALAPPDATA%`) 안 합성 폴더만 쓴다 — 사용자의 실제 썸네일
//! 캐시·충돌 덤프 무접촉. 휴지통은 **가짜 뒷단**(호출 인자 기록)만 쓴다 — 사용자의 실제 휴지통을 비우지 않는다. 실제 `SHQueryRecycleBinW`
//! 는 `#[ignore]` 시험 하나가 **질의(읽기)만** 한다(드라이브별 크기·항목 수 출력). 지우기는 시험 대상인 제품 기능(`exec`)만 한다.

#[path = "storage_exec_support.rs"]
mod xs;

use pcdeck_core::cloud::registry::{EnumError, SyncRootRead, SyncRootSource};
use pcdeck_core::error::ErrorCode;
use pcdeck_core::storage::exec::recycle::{self, DRIVE_FIXED, OsRecycle, RecycleBackend, RecycleDrive, RecycleInfo};
use pcdeck_core::storage::exec::{ExecDeps, ExecError, execute_token, execute_token_confirmed};
use pcdeck_core::storage::job::{StorageConfig, StorageService};
use pcdeck_core::storage::preview::{self, PreviewBook};
use pcdeck_core::storage::remote::{REMOTE_CLEANUP_RULE_KEYS, remote_rule_items};
use pcdeck_core::storage::risk::StorageRisk;
use pcdeck_core::storage::rules::{ProofRefusal, RuleContext, prove_regenerable};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use xs::support::{Env, days_ago, junction, now, row_at, rows, rule_id, set_mtime, write};
use xs::*;

// ------------------------------------------------------------------ 가짜 휴지통 뒷단

/// 드라이브 루트 → (종류, 질의 값). `empty` 는 인자를 기록하고 그 드라이브를 `after_empty` 값으로 바꾼다.
#[derive(Default)]
struct FakeRecycle {
    drives: Mutex<BTreeMap<String, (u32, RecycleInfo)>>,
    after_empty: Mutex<BTreeMap<String, RecycleInfo>>,
    empty_calls: Mutex<Vec<String>>,
    query_calls: Mutex<Vec<String>>,
}

impl FakeRecycle {
    fn with(drives: &[(&str, u32, u64, u64)]) -> FakeRecycle {
        let f = FakeRecycle::default();
        for (root, ty, bytes, items) in drives {
            f.drives.lock().unwrap().insert((*root).to_owned(), (*ty, RecycleInfo { bytes: *bytes, items: *items }));
        }
        f
    }
    fn set(&self, root: &str, bytes: u64, items: u64) {
        self.drives.lock().unwrap().get_mut(root).unwrap().1 = RecycleInfo { bytes, items };
    }
    fn empties(&self) -> Vec<String> {
        self.empty_calls.lock().unwrap().clone()
    }
}

impl RecycleBackend for FakeRecycle {
    fn logical_drives(&self) -> Vec<String> {
        self.drives.lock().unwrap().keys().cloned().collect()
    }
    fn drive_type(&self, root: &str) -> u32 {
        self.drives.lock().unwrap().get(root).map_or(0, |d| d.0)
    }
    fn query(&self, root: &str) -> Result<RecycleInfo, i32> {
        assert!(!root.is_empty(), "빈 루트로 질의하면 안 된다");
        self.query_calls.lock().unwrap().push(root.to_owned());
        self.drives.lock().unwrap().get(root).map(|d| d.1).ok_or(-1)
    }
    fn empty(&self, root: &str) -> Result<(), i32> {
        self.empty_calls.lock().unwrap().push(root.to_owned());
        let after = self.after_empty.lock().unwrap().get(root).copied().unwrap_or_default();
        if let Some(d) = self.drives.lock().unwrap().get_mut(root) {
            d.1 = after;
        }
        Ok(())
    }
}

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_REMOTE: u32 = 4;

fn deps_with(r: &dyn RecycleBackend) -> ExecDeps<'_> {
    ExecDeps { recycle: r, ..deps(None, false) }
}

// ------------------------------------------------------------------ 합성 폴더

struct Fx {
    env: Env,
    explorer: PathBuf,
    dumps: PathBuf,
}

/// 주입 `%LOCALAPPDATA%` 아래 `Microsoft\Windows\Explorer`(썸네일 2·관련 없는 캐시 1·하위 폴더 안 썸네일 1)와
/// `CrashDumps`(덤프 2·관련 없는 파일 1), 오래된 npm 캐시(원격 허용 대조용).
fn fixture(name: &str) -> Fx {
    let env = Env::new(name);
    let l = env.local().to_path_buf();
    let explorer = l.join("Microsoft").join("Windows").join("Explorer");
    write(&explorer.join("thumbcache_256.db"), &[1u8; 2048]);
    write(&explorer.join("thumbcache_idx.db"), &[2u8; 512]);
    write(&explorer.join("iconcache_16.db"), &[3u8; 300]);
    write(&explorer.join("sub").join("thumbcache_99.db"), &[4u8; 100]);
    let dumps = l.join("CrashDumps");
    write(&dumps.join("app.exe.111.dmp"), &[5u8; 4000]);
    write(&dumps.join("tool.exe.222.dmp"), &[6u8; 1000]);
    write(&dumps.join("readme.txt"), b"not a dump");
    let npm = l.join("npm-cache");
    write(&npm.join("_cacache").join("old.bin"), &[7u8; 900]);
    set_mtime(&npm.join("_cacache").join("old.bin"), days_ago(30));
    Fx { env, explorer, dumps }
}

fn ctx_recycle(env: &Env, r: &dyn RecycleBackend) -> RuleContext {
    env.ctx().with_recycle_drives(recycle::survey(r))
}

fn id_at(env: &Env, scan: i64, p: &Path) -> i64 {
    item_id(env, scan, p)
}

fn executed(env: &Env, id: i64) -> (Option<String>, i64) {
    env.db
        .conn()
        .query_row("SELECT executed_action, risk_confirmed FROM cleanup_items WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
}

// ------------------------------------------------------------------ 스캔: 규칙 3개의 행

/// 규칙 3개가 03 §3.4.1 값대로 행이 된다: 썸네일 = 바로 삭제·주의라 미리 선택 안 함, 덤프 = 되돌릴 수 없음·미리 선택 안 함, 휴지통 =
/// 고정 드라이브마다 한 행(이동식·네트워크 제외), 하위 폴더 안 썸네일·관련 없는 파일은 행 없음. DB 행의 `grade`·`scope`·`kind` 도 확인.
#[test]
fn scan_rows_for_three_rules() {
    let f = fixture("r12t5-scan");
    let fake = FakeRecycle::with(&[("C:\\", DRIVE_FIXED, 10_000, 3), ("D:\\", DRIVE_FIXED, 0, 0), ("E:\\", DRIVE_REMOVABLE, 500, 1), ("Z:\\", DRIVE_REMOTE, 700, 2)]);
    let ctx = ctx_recycle(&f.env, &fake);
    let scan = scan_rules(&f.env, &ctx);
    let rs = rows(&f.env.db, scan);
    for (p, size) in [(f.explorer.join("thumbcache_256.db"), 2048), (f.explorer.join("thumbcache_idx.db"), 512)] {
        let r = row_at(&rs, &p);
        assert_eq!((r.category.as_str(), r.action.as_str(), r.recommended, r.size), ("regenerable", "delete_regenerable", false, size), "{p:?}");
        assert_eq!(r.rule_id, Some(rule_id(&f.env.db, "thumbcache")));
    }
    for (p, size) in [(f.dumps.join("app.exe.111.dmp"), 4000), (f.dumps.join("tool.exe.222.dmp"), 1000)] {
        let r = row_at(&rs, &p);
        assert_eq!((r.category.as_str(), r.action.as_str(), r.recommended, r.size), ("system_info", "delete_irreversible", false, size));
    }
    for p in [f.explorer.join("iconcache_16.db"), f.explorer.join("sub").join("thumbcache_99.db"), f.dumps.join("readme.txt")] {
        assert!(!xs::support::has_row(&rs, &p), "L-5 바로 아래·이름 패턴만: {p:?}");
    }
    let rec: Vec<_> = rs.iter().filter(|r| Some(rule_id(&f.env.db, "recycle_bin_empty")) == r.rule_id).collect();
    assert_eq!(rec.len(), 1, "고정 드라이브 + 비어 있지 않은 휴지통만(D: 빈 휴지통·E: 이동식·Z: 네트워크 제외): {rec:#?}");
    assert_eq!((rec[0].path.as_str(), rec[0].size, rec[0].action.as_str(), rec[0].recommended), ("C:\\", 10_000, "delete_irreversible", false));
    assert!(rec[0].explanation.contains("휴지통 항목 3개"));
    // DB 규칙 행(v7 칸)
    let g = |k: &str| -> (String, String, String) {
        f.env.db.conn().query_row("SELECT kind, grade, scope FROM cleanup_rules WHERE rule_key = ?1", [k], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap()
    };
    assert_eq!(g("thumbcache"), ("regenerable_delete".into(), "caution".into(), "user".into()));
    assert_eq!(g("crashdumps_user"), ("irreversible_delete".into(), "risk".into(), "user".into()));
    assert_eq!(g("recycle_bin_empty"), ("irreversible_delete".into(), "risk".into(), "user".into()));
    assert_eq!(g("npm_cache").1, "safe");
    // 원격 판정 쪽에서 실행 불가(새 규칙 0건) — 아래 remote_* 시험이 자세히
    assert!(fake.empties().is_empty(), "스캔은 비우지 않는다");
}

/// D-6·D-7: 폴더가 없으면 규칙은 항목 0(숨김). 덤프 폴더가 정션이면(L-5 재분석 지점) 열거하지 않고, 그 경로로는 증서도 거부.
#[test]
fn missing_folders_hide_and_junction_folder_is_skipped() {
    let env = Env::new("r12t5-missing");
    let scan = scan_rules(&env, &env.ctx());
    let rs = rows(&env.db, scan);
    for k in ["thumbcache", "crashdumps_user", "recycle_bin_empty"] {
        let id = rule_id(&env.db, k);
        assert!(rs.iter().all(|r| r.rule_id != Some(id)), "{k} 항목 0");
    }
    // 정션 덤프 폴더
    let target = env.tree.join("elsewhere");
    write(&target.join("x.exe.1.dmp"), &[9u8; 333]);
    junction(&env.local().join("CrashDumps"), &target);
    let scan = scan_rules(&env, &env.ctx());
    let id = rule_id(&env.db, "crashdumps_user");
    assert!(rows(&env.db, scan).iter().all(|r| r.rule_id != Some(id)), "정션 폴더는 열거하지 않는다");
    let r = prove_regenerable(&env.ctx(), &env.local().join("CrashDumps").join("x.exe.1.dmp"));
    assert!(matches!(r, Err(ProofRefusal::ReparseInside)), "재분석 지점 거부(F-03.7): {r:?}");
    assert!(exists(&target.join("x.exe.1.dmp")));
}

// ------------------------------------------------------------------ 위험 I: 토큰 없이 거부 · 있으면 실행 · AC-99

/// 위험 토큰 없이 위험 I 규칙(덤프·휴지통) → `RiskNotConfirmed`, 의도 기록 0·파일 그대로·비우기 호출 0·미리보기 토큰 살아 있음.
#[test]
fn irreversible_without_risk_proof_is_refused_with_zero_change() {
    let f = fixture("r12t5-norisk");
    let fake = FakeRecycle::with(&[("C:\\", DRIVE_FIXED, 10_000, 3)]);
    let ctx = ctx_recycle(&f.env, &fake);
    let scan = scan_rules(&f.env, &ctx);
    let dump = f.dumps.join("app.exe.111.dmp");
    let ids = [id_at(&f.env, scan, &dump), id_at(&f.env, scan, Path::new("C:\\"))];
    let mut book = preview::new_book();
    let pv = preview::preview_with(f.env.db.conn(), None, &mut book, scan, &ids, &fake, now()).unwrap();
    assert_eq!(pv.totals.irreversible_count, 2);
    assert!(pv.items.iter().all(|i| !i.reversible && i.warn_ko()[0].starts_with("되돌릴 수 없습니다")));
    let r = execute_token(f.env.db.conn(), &ctx, None, &mut book, &pv.token, &deps_with(&fake), now());
    assert!(matches!(r, Err(ExecError::RiskNotConfirmed)), "{r:?}");
    for id in ids {
        assert_eq!(executed(&f.env, id), (None, 0), "의도 기록 0");
    }
    assert!(exists(&dump) && fake.empties().is_empty());
    assert!(book.peek(&pv.token, now()).is_some(), "거부는 미리보기 토큰을 쓰지 않는다");
    // 다른 항목 집합에 묶인 위험 토큰도 거부(불일치 → 증서 없음)
    let risk = StorageRisk::new();
    let t = risk.issue(&[ids[0]].into_iter().collect(), now()).unwrap();
    assert!(risk.take(&t, &ids.iter().copied().collect(), now()).is_err());
}

/// 위험 확인 증서로 덤프 2개 + 썸네일 2개 실행: 지워지고 `risk_confirmed=1`(덤프만), 미리보기 합계 = 실제 줄어든 크기(AC-99, 합성 구조).
/// 관련 없는 파일(`iconcache_16.db`·`readme.txt`·하위 폴더 썸네일)은 그대로.
#[test]
fn ac99_preview_total_equals_freed_with_risk_proof() {
    let f = fixture("r12t5-ac99");
    let ctx = f.env.ctx();
    let scan = scan_rules(&f.env, &ctx);
    let paths = [
        f.dumps.join("app.exe.111.dmp"),
        f.dumps.join("tool.exe.222.dmp"),
        f.explorer.join("thumbcache_256.db"),
        f.explorer.join("thumbcache_idx.db"),
    ];
    let ids: Vec<i64> = paths.iter().map(|p| id_at(&f.env, scan, p)).collect();
    let mut book = preview::new_book();
    let pv = preview_items(&f.env, None, &mut book, scan, &ids);
    assert_eq!(pv.totals.bytes, 4000 + 1000 + 2048 + 512);
    let risk = StorageRisk::new();
    let irr: BTreeSet<i64> = ids[..2].iter().copied().collect();
    let t = risk.issue(&irr, now()).unwrap();
    let proof = risk.take(&t, &irr, now()).unwrap();
    let out = execute_token_confirmed(f.env.db.conn(), &ctx, None, &mut book, &pv.token, Some(&proof), &deps(None, false), now()).unwrap();
    assert_eq!((out.ok_count, out.locked_count, out.failed_count, out.refused_count), (4, 0, 0, 0), "{out:#?}");
    assert_eq!(out.bytes_total, pv.totals.bytes, "AC-99 미리보기 합계 = 실제 줄어든 크기");
    for p in &paths {
        assert!(!exists(p), "{p:?}");
    }
    assert_eq!(executed(&f.env, ids[0]), (Some("deleted".into()), 1));
    assert_eq!(executed(&f.env, ids[2]), (Some("deleted".into()), 0), "썸네일은 위험 I 가 아니다");
    for p in [f.explorer.join("iconcache_16.db"), f.explorer.join("sub").join("thumbcache_99.db"), f.dumps.join("readme.txt")] {
        assert!(exists(&p), "규칙 밖 파일은 그대로: {p:?}");
    }
}

/// D-7: 탐색기가 쓰는 중(공유 없이 열림)인 썸네일은 건너뛰고 건너뛴 수(`locked`)가 결과에. 나머지는 지운다.
#[test]
fn locked_thumbcache_is_skipped_and_counted() {
    let f = fixture("r12t5-locked");
    let ctx = f.env.ctx();
    let scan = scan_rules(&f.env, &ctx);
    let a = f.explorer.join("thumbcache_256.db");
    let b = f.explorer.join("thumbcache_idx.db");
    let ids = [id_at(&f.env, scan, &a), id_at(&f.env, scan, &b)];
    let mut book = preview::new_book();
    let pv = preview_items(&f.env, None, &mut book, scan, &ids);
    let held = lock(&a);
    let out = run(&f.env, &ctx, None, &mut book, &pv.token, &deps(None, false));
    drop(held);
    assert_eq!((out.ok_count, out.locked_count), (1, 1), "{out:#?}");
    assert_eq!(item_result(&f.env, ids[0]).0.as_deref(), Some("locked"));
    assert!(exists(&a) && !exists(&b));
    assert_eq!(out.bytes_total, 512);
}

/// DB 를 고쳐 덤프 행의 처분을 `delete_regenerable` 로 바꿔도(위험 확인 우회 시도) 실행은 거부(증서 규칙 종류 ≠ 처분) — 파일 그대로.
#[test]
fn tampered_disposition_cannot_bypass_risk() {
    let f = fixture("r12t5-tamper");
    let ctx = f.env.ctx();
    let scan = scan_rules(&f.env, &ctx);
    let dump = f.dumps.join("app.exe.111.dmp");
    let id = id_at(&f.env, scan, &dump);
    f.env.db.conn().execute("UPDATE cleanup_items SET proposed_action = 'delete_regenerable' WHERE id = ?1", [id]).unwrap();
    let mut book = preview::new_book();
    let pv = preview_items(&f.env, None, &mut book, scan, &[id]);
    let out = run(&f.env, &ctx, None, &mut book, &pv.token, &deps(None, false));
    assert_eq!(out.refused_count, 1, "{out:#?}");
    assert!(exists(&dump));
}

// ------------------------------------------------------------------ 휴지통 실행기(M-8)

/// 휴지통 미리보기·실행에 쓸 스캔 + 미리보기(드라이브 C·D 고정).
fn recycle_setup(name: &str, fake: &FakeRecycle) -> (Env, RuleContext, PreviewBook, String, Vec<i64>) {
    let env = Env::new(name);
    let ctx = ctx_recycle(&env, fake);
    let scan = scan_rules(&env, &ctx);
    let ids = vec![id_at(&env, scan, Path::new("C:\\")), id_at(&env, scan, Path::new("D:\\"))];
    let mut book = preview::new_book();
    let pv = preview::preview_with(env.db.conn(), None, &mut book, scan, &ids, fake, now()).unwrap();
    let token = pv.token.clone();
    (env, ctx, book, token, ids)
}

fn proof_for(ids: &[i64]) -> pcdeck_core::storage::risk::RiskProof {
    let risk = StorageRisk::new();
    let set: BTreeSet<i64> = ids.iter().copied().collect();
    let t = risk.issue(&set, now()).unwrap();
    risk.take(&t, &set, now()).unwrap()
}

/// 미리보기 뒤 항목 수(크기는 그대로)가 늘면 `PreviewExpired` — 의도 기록 0, 비우기 호출 0.
#[test]
fn recycle_grew_after_preview_is_preview_expired_and_no_empty_call() {
    let fake = FakeRecycle::with(&[("C:\\", DRIVE_FIXED, 10_000, 3), ("D:\\", DRIVE_FIXED, 2_000, 1)]);
    let (env, ctx, mut book, token, ids) = recycle_setup("r12t5-grew", &fake);
    fake.set("D:\\", 2_000, 2);
    let p = proof_for(&ids);
    let r = execute_token_confirmed(env.db.conn(), &ctx, None, &mut book, &token, Some(&p), &deps_with(&fake), now());
    assert!(matches!(r, Err(ExecError::PreviewExpired)), "{r:?}");
    assert!(fake.empties().is_empty(), "비우기 호출 0");
    for id in &ids {
        assert_eq!(executed(&env, *id), (None, 0));
    }
}

/// 정상 실행: 미리본 드라이브마다 **드라이브 루트 인자로만** 비운다(빈 문자열·NULL 0), 줄어든 크기 = 미리보기 합계(AC-99),
/// 남은 크기는 결과에(비우기 뒤 재질의), `risk_confirmed=1`.
#[test]
fn recycle_empties_each_previewed_drive_root_and_reports_remaining() {
    let fake = FakeRecycle::with(&[("C:\\", DRIVE_FIXED, 10_000, 3), ("D:\\", DRIVE_FIXED, 2_000, 1), ("E:\\", DRIVE_REMOVABLE, 900, 4)]);
    fake.after_empty.lock().unwrap().insert("C:\\".into(), RecycleInfo { bytes: 100, items: 1 });
    let (env, ctx, mut book, token, ids) = recycle_setup("r12t5-empty", &fake);
    let pv_bytes = 10_000 + 2_000;
    // 그 사이 줄어든 것은 실행해도 된다(늘어난 것만 막는다)
    fake.set("D:\\", 1_500, 1);
    let p = proof_for(&ids);
    let out = execute_token_confirmed(env.db.conn(), &ctx, None, &mut book, &token, Some(&p), &deps_with(&fake), now()).unwrap();
    assert_eq!(fake.empties(), vec!["C:\\".to_owned(), "D:\\".to_owned()], "드라이브 루트 인자만 — 이동식 E: 는 대상 아님");
    assert!(fake.empties().iter().all(|r| r.len() == 3 && !r.is_empty()));
    assert_eq!(out.ok_count, 2);
    assert_eq!(out.recycle_remaining_bytes, 100, "비운 뒤 다시 질의한 남은 크기");
    assert_eq!(out.bytes_total, (10_000 - 100) + 1_500);
    assert!(out.bytes_total <= pv_bytes);
    for id in &ids {
        assert_eq!(executed(&env, *id), (Some("deleted".into()), 1));
    }
    assert!(fake.query_calls.lock().unwrap().iter().all(|r| r.len() == 3));
}

/// 이동식·네트워크 드라이브는 대상 아님: 스캔 항목 0. 손으로 그런 드라이브 행을 넣어도 미리보기에서 `not_selectable`.
#[test]
fn removable_and_network_drives_are_not_targets() {
    let fake = FakeRecycle::with(&[("E:\\", DRIVE_REMOVABLE, 900, 4), ("Z:\\", DRIVE_REMOTE, 700, 2)]);
    assert!(recycle::survey(&fake).is_empty());
    let env = Env::new("r12t5-removable");
    let ctx = ctx_recycle(&env, &fake);
    let scan = scan_rules(&env, &ctx);
    let rid = rule_id(&env.db, "recycle_bin_empty");
    assert!(rows(&env.db, scan).iter().all(|r| r.rule_id != Some(rid)));
    // 위조 행(E:\)
    env.db
        .conn()
        .execute(
            "INSERT INTO cleanup_items (scan_id, rule_id, path, category, size_bytes, proposed_action, recommended) \
             VALUES (?1, ?2, 'E:\\', 'system_info', 900, 'delete_irreversible', 0)",
            rusqlite::params![scan, rid],
        )
        .unwrap();
    let id = env.db.conn().last_insert_rowid();
    let mut book = preview::new_book();
    let r = preview::preview_with(env.db.conn(), None, &mut book, scan, &[id], &fake, now());
    assert!(matches!(r, Err(preview::PreviewError::Invalid("not_selectable"))), "{r:?}");
    assert!(fake.empties().is_empty());
}

/// 시험 트리 주입 실행의 저장공간 엔진은 실제 휴지통 뒷단을 쓰지 않는다(대상 없음) — 운영 루트일 때만 실제 뒷단.
#[test]
fn injected_service_uses_no_recycle_backend() {
    let env = Env::new("r12t5-cfg");
    let cfg = StorageConfig::new(env.home.clone(), env.roots(), Arc::new(NoRoots));
    assert!(recycle::survey(&*cfg.recycle).is_empty());
    assert!(cfg.recycle.empty("C:\\").is_err(), "대상 없음 뒷단은 비우지 않는다");
}

// ------------------------------------------------------------------ 원격 허용 판정(M-6)

/// 원격 정리 대상 = v1.1 고정 목록 AND 속성. 새 규칙 3개 0건, DB 에서 `thumbcache` 를 `safe`·추천으로 바꿔도 0건(고정 목록),
/// npm 캐시를 `caution` 으로 바꾸면 빠진다(속성 조건).
#[test]
fn remote_selection_is_fixed_list_and_attributes() {
    let f = fixture("r12t5-remote");
    let fake = FakeRecycle::with(&[("C:\\", DRIVE_FIXED, 10_000, 3)]);
    let ctx = ctx_recycle(&f.env, &fake);
    let scan = scan_rules(&f.env, &ctx);
    let npm = id_at(&f.env, scan, &f.env.local().join("npm-cache"));
    let got: Vec<i64> = remote_rule_items(f.env.db.conn(), scan).unwrap().iter().map(|i| i.item_id).collect();
    assert_eq!(got, vec![npm], "새 규칙 3개 0건, v1.1 npm 캐시만");
    assert!(!REMOTE_CLEANUP_RULE_KEYS.iter().any(|k| ["thumbcache", "crashdumps_user", "recycle_bin_empty", "user_temp"].contains(k)));
    let c = f.env.db.conn();
    c.execute("UPDATE cleanup_rules SET grade = 'safe' WHERE rule_key = 'thumbcache'", []).unwrap();
    let th = rule_id(&f.env.db, "thumbcache");
    c.execute("UPDATE cleanup_items SET recommended = 1 WHERE scan_id = ?1 AND rule_id = ?2", rusqlite::params![scan, th]).unwrap();
    let got: Vec<i64> = remote_rule_items(c, scan).unwrap().iter().map(|i| i.item_id).collect();
    assert_eq!(got, vec![npm], "속성을 바꿔도 고정 목록 밖은 원격 0건");
    c.execute("UPDATE cleanup_rules SET grade = 'caution' WHERE rule_key = 'npm_cache'", []).unwrap();
    assert!(remote_rule_items(c, scan).unwrap().is_empty(), "속성 조건도 본다");
}

// ------------------------------------------------------------------ IPC·서비스 경로

struct NoRoots;

impl SyncRootSource for NoRoots {
    fn read(&self) -> Result<SyncRootRead, EnumError> {
        Ok(SyncRootRead::default())
    }
}

fn wait_idle(svc: &StorageService) {
    let t = Instant::now();
    while svc.running_job().is_some() {
        assert!(t.elapsed() < Duration::from_secs(60), "작업이 끝나지 않음");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// 서비스: 덤프 미리보기 → `storage.execute`(위험 토큰 없음) = `RISK_NOT_CONFIRMED`·변경 0 → `storage.confirm_risk` → 위험 토큰으로
/// 실행 = 지워짐. 위험 항목 없는 미리보기의 `confirm_risk` = `INVALID_REQUEST`.
#[test]
fn service_confirm_risk_then_execute() {
    let f = fixture("r12t5-svc");
    let mut cfg = StorageConfig::new(f.env.home.clone(), f.env.roots(), Arc::new(NoRoots));
    cfg.recycle = Arc::new(FakeRecycle::default());
    let svc = StorageService::new(cfg);
    let scan = svc.scan(pcdeck_core::storage::scan::ScanRequest { scope: pcdeck_core::storage::types::ScanScope::Rules, root_path: None }, now()).unwrap();
    wait_idle(&svc);
    let dump = f.dumps.join("app.exe.111.dmp");
    let id = id_at(&f.env, scan, &dump);
    let (pv, _) = svc.preview(scan, &[id], now()).unwrap();
    let e = svc.execute(&pv.token, now()).unwrap_err();
    assert_eq!(e.code, ErrorCode::RiskNotConfirmed);
    assert!(exists(&dump));
    assert_eq!(executed(&f.env, id), (None, 0));
    let bad = svc.execute_with_risk(&pv.token, Some("0123456789abcdef0123456789abcdef"), now()).unwrap_err();
    assert_eq!(bad.code, ErrorCode::RiskNotConfirmed, "틀린 위험 토큰");
    let rt = svc.confirm_risk(&pv.token, now()).unwrap();
    svc.execute_with_risk(&pv.token, Some(&rt), now()).unwrap();
    wait_idle(&svc);
    assert!(!exists(&dump));
    assert_eq!(executed(&f.env, id), (Some("deleted".into()), 1));
    let th = id_at(&f.env, scan, &f.explorer.join("thumbcache_idx.db"));
    let (pv2, _) = svc.preview(scan, &[th], now()).unwrap();
    assert_eq!(svc.confirm_risk(&pv2.token, now()).unwrap_err().code, ErrorCode::InvalidRequest);
}

/// R12-T7 — 항목·미리보기 응답이 규칙 이름(`rule_key`)과 휴지통 항목 수(`item_count`)를 직접 싣는다(화면이 한국어 문구·파일 이름으로
/// 짐작하지 않게). 항목 수는 휴지통 규칙의 행에만 숫자, 그 밖은 null. 실제 처리기(`ipc::storage::handler`)로 한 바퀴.
#[test]
fn items_and_preview_responses_carry_rule_key_and_recycle_item_count() {
    use pcdeck_core::ipc::storage::{StorageRequest, handler};
    use pcdeck_core::json::Value;
    let f = fixture("r12t7-fields");
    let mut cfg = StorageConfig::new(f.env.home.clone(), f.env.roots(), Arc::new(NoRoots));
    cfg.recycle = Arc::new(FakeRecycle::with(&[("C:\\", DRIVE_FIXED, 10_000, 3), ("D:\\", DRIVE_FIXED, 2_000, 12)]));
    let svc = StorageService::new(cfg);
    let scan = svc.scan(pcdeck_core::storage::scan::ScanRequest { scope: pcdeck_core::storage::types::ScanScope::Rules, root_path: None }, now()).unwrap();
    wait_idle(&svc);
    let call = |text: String| -> Value {
        let req = StorageRequest::decode(&text).unwrap().unwrap();
        handler::handle(&svc, req.command, now()).unwrap_or_else(|e| panic!("{text} -> {e}"))
    };
    let q = |cmd: &str, args: String| format!(r#"{{"v":1,"id":1,"cmd":"{cmd}","args":{args}}}"#);
    let items = call(q("storage.items", format!(r#"{{"scan_id":{scan},"limit":500}}"#)));
    let list = items.get("items").and_then(Value::as_array).cloned().unwrap();
    let by_path = |p: &str| -> Value {
        list.iter().find(|x| x.get("display_path").and_then(Value::as_str).is_some_and(|s| s.eq_ignore_ascii_case(p))).cloned().unwrap_or_else(|| panic!("없음 {p}: {list:#?}"))
    };
    let key = |v: &Value| v.get("rule_key").and_then(Value::as_str).map(str::to_owned);
    let count = |v: &Value| v.get("item_count").and_then(Value::as_i64);
    let thumb = by_path(f.explorer.join("thumbcache_256.db").to_str().unwrap());
    let dump = by_path(f.dumps.join("app.exe.111.dmp").to_str().unwrap());
    let c = by_path("C:\\");
    let d = by_path("D:\\");
    assert_eq!((key(&thumb), count(&thumb)), (Some("thumbcache".to_owned()), None));
    assert_eq!((key(&dump), count(&dump)), (Some("crashdumps_user".to_owned()), None));
    assert_eq!((key(&c), count(&c)), (Some("recycle_bin_empty".to_owned()), Some(3)));
    assert_eq!((key(&d), count(&d)), (Some("recycle_bin_empty".to_owned()), Some(12)));
    assert!(c.get("item_count").is_some() && thumb.get("item_count").is_some_and(Value::is_null), "칸은 늘 있고 휴지통이 아니면 null");
    // 규칙이 없는 행(알 수 없는 폴더 등)이 있어도 rule_key 칸은 늘 있다(null)
    assert!(list.iter().all(|x| x.get("rule_key").is_some()), "모든 행에 rule_key 칸");

    let ids: Vec<String> = [&thumb, &c, &d].iter().map(|v| v.get("id").and_then(Value::as_i64).unwrap().to_string()).collect();
    let pv = call(q("storage.preview", format!(r#"{{"scan_id":{scan},"item_ids":[{}]}}"#, ids.join(","))));
    let pl = pv.get("items").and_then(Value::as_array).cloned().unwrap();
    let pick = |v: &Value| pl.iter().find(|x| x.get("item_id").and_then(Value::as_i64) == v.get("id").and_then(Value::as_i64)).cloned().unwrap();
    let (pt, pc, pd) = (pick(&thumb), pick(&c), pick(&d));
    assert_eq!((key(&pt), count(&pt)), (Some("thumbcache".to_owned()), None));
    assert_eq!((key(&pc), count(&pc)), (Some("recycle_bin_empty".to_owned()), Some(3)), "미리보기 때 다시 질의한 항목 수");
    assert_eq!((key(&pd), count(&pd)), (Some("recycle_bin_empty".to_owned()), Some(12)));
}

/// 막대·패널 다리에서 `risk_token` 이 붙은 `storage.execute` 는 엔진 전에 `LOCAL_REFUSED`(R12-T4 문지기 — 확인만).
#[test]
fn bar_panel_bridge_refuses_risk_token_execute() {
    use pcdeck_core::ipc::tools::gate::{Bridge, check_text};
    let t = r#"{"v":1,"id":3,"cmd":"storage.execute","args":{"token":"sp1","risk_token":"x"}}"#;
    assert_eq!(check_text(Bridge::BarPanel, t).unwrap_err().error.code, ErrorCode::LocalRefused);
    assert!(check_text(Bridge::Dashboard, t).is_ok());
}

// ------------------------------------------------------------------ 실제 질의(읽기만)

/// 실제 `SHQueryRecycleBinW` **질의만** 1회(고정 드라이브마다 크기·항목 수 출력). 비우기 호출 없음. `--ignored` 로만 돈다.
#[test]
#[ignore = "실제 휴지통 질의(읽기만) — CTO 보고용 1회 실측, --ignored 로만"]
fn real_recycle_query_read_only() {
    let drives: Vec<RecycleDrive> = recycle::survey(&OsRecycle);
    let fixed: Vec<String> = OsRecycle.logical_drives().into_iter().filter(|d| OsRecycle.drive_type(d) == DRIVE_FIXED).collect();
    println!("[R12-T5 실측] 고정 드라이브 {fixed:?}");
    for d in &fixed {
        match OsRecycle.query(d) {
            Ok(i) => println!("[R12-T5 실측] {d} 휴지통 크기 {} 바이트 · 항목 {}개", i.bytes, i.items),
            Err(hr) => println!("[R12-T5 실측] {d} 질의 실패 HRESULT 0x{:08X}", hr as u32),
        }
    }
    println!("[R12-T5 실측] 비어 있지 않은 고정 드라이브 = {}", drives.len());
}
