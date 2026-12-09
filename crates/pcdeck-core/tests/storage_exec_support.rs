//! R3-T3 시험 공통 도우미 — `storage_exec.rs`·`storage_quarantine.rs`·`storage_crash.rs` 가 `#[path]` 로 끌어 쓴다(이 파일
//! 자체도 시험 묶음으로 빌드되지만 시험은 0개). R3-T1 도우미(`storage_scan_support.rs`)를 `super::support` 로 쓴다.
//!
//! 모든 파일 작업은 `%TEMP%\pcdeck-r3\<실행ID>\` 시험 트리 안에서만 한다(MASTERPLAN-R3 §0 시험 안전). 격리 보관함도 그
//! 트리 안(`<트리>\vault`)이다 — 사용자의 실제 보관함·다른 드라이브(G: 등)는 쓰지 않는다. 이 도우미는 시험 트리 밖을 지우거나
//! 옮기지 않는다. 지우기·옮기기는 시험 대상인 제품 기능만 한다. 시험 트리는 그 시험이 끝날 때 `Env` 가드가 정리한다(R-018).

#![allow(dead_code)]

#[path = "storage_scan_support.rs"]
pub mod support;

use support::{Env, now, rows};
use pcdeck_core::cloud::fs::{WinClientProbe, WinCloudFs};
use pcdeck_core::storage::exec::{ExecDeps, ExecOutcome, execute_token};
use pcdeck_core::storage::fault::{FaultHook, FaultPoint};
use pcdeck_core::storage::fsops::hash;
use pcdeck_core::storage::preview::{self, Preview, PreviewBook};
use pcdeck_core::storage::quarantine::QuarantineOptions;
use pcdeck_core::storage::quarantine::ledger::{self, LedgerRow};
use pcdeck_core::storage::quarantine::vault::Vault;
use pcdeck_core::storage::rules::RuleContext;
use pcdeck_core::storage::scan::{self, CancelToken, Progress, ScanRequest};
use pcdeck_core::storage::types::ScanScope;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

pub static FS: WinCloudFs = WinCloudFs;
pub static PROBE: WinClientProbe = WinClientProbe;

/// `<트리>\vault` 보관함(시험 트리 안).
pub fn vault(env: &Env) -> Vault {
    let root = env.tree.join("vault");
    std::fs::create_dir_all(&root).unwrap();
    Vault::resolve(root.to_str().unwrap(), &env.roots(), &[]).unwrap()
}

pub fn opts(hook: Option<&FaultHook>, force_copy: bool) -> QuarantineOptions<'_> {
    QuarantineOptions { fault: hook, force_copy, ..QuarantineOptions::default() }
}

pub fn deps<'a>(hook: Option<&'a FaultHook>, force_copy: bool) -> ExecDeps<'a> {
    ExecDeps {
        cloud_fs: &FS,
        cloud_probe: &PROBE,
        quarantine: opts(hook, force_copy),
        cancel: None,
        // R12-T5: 시험은 실제 휴지통에 닿지 않는다(대상 없음 뒷단)
        recycle: &pcdeck_core::storage::exec::recycle::NoRecycle,
    }
}

/// 이 경계에서 한 번 멈추는 훅.
pub fn stop_at(p: FaultPoint) -> FaultHook {
    Box::new(move |x| x == p)
}

/// 규칙 스캔 → scan_id.
pub fn scan_rules(env: &Env, ctx: &RuleContext) -> i64 {
    let out = scan::run(env.db.conn(), ctx, &ScanRequest { scope: ScanScope::Rules, root_path: None }, &CancelToken::new(), &Progress::new())
        .unwrap();
    out.scan_id
}

/// 프로필 전체 스캔(R3-D1 — `dev_build_outputs`·`git_work_folder`·`large_files_profile` 은 이 범위에서만 항목이 된다) → scan_id.
pub fn scan_large(env: &Env, ctx: &RuleContext) -> i64 {
    let req = ScanRequest { scope: ScanScope::ProfileLarge, root_path: None };
    scan::run(env.db.conn(), ctx, &req, &CancelToken::new(), &Progress::new()).unwrap().scan_id
}

/// 그 스캔에서 경로가 `p` 인 항목 id.
pub fn item_id(env: &Env, scan_id: i64, p: &Path) -> i64 {
    let want = p.to_str().unwrap().to_lowercase();
    let mut st = env.db.conn().prepare("SELECT id, path FROM cleanup_items WHERE scan_id = ?1").unwrap();
    let all: Vec<(i64, String)> = st.query_map([scan_id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
    all.iter().find(|(_, path)| path.to_lowercase() == want).map(|(id, _)| *id).unwrap_or_else(|| {
        panic!("항목 없음 {want}\n{:#?}", rows(&env.db, scan_id))
    })
}

/// (result, error_detail, ledger_id, executed_action)
pub fn item_result(env: &Env, id: i64) -> (Option<String>, Option<String>, Option<i64>, Option<String>) {
    env.db
        .conn()
        .query_row("SELECT result, error_detail, ledger_id, executed_action FROM cleanup_items WHERE id = ?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap()
}

pub fn preview_items(env: &Env, vault: Option<&Vault>, book: &mut PreviewBook, scan_id: i64, ids: &[i64]) -> Preview {
    preview::preview(env.db.conn(), vault, book, scan_id, ids, now()).unwrap()
}

pub fn run(env: &Env, ctx: &RuleContext, vault: Option<&Vault>, book: &mut PreviewBook, token: &str, d: &ExecDeps<'_>) -> ExecOutcome {
    execute_token(env.db.conn(), ctx, vault, book, token, d, now()).unwrap()
}

pub fn exists(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok()
}

/// 파일 SHA-256(16진) — 시험의 기대값 계산.
pub fn file_hash(p: &Path) -> String {
    hash::hex(&hash::hash_file(p, &mut |_| true).unwrap().sha256)
}

pub fn dir_hash(p: &Path) -> String {
    hash::hex(&hash::dir_manifest(p, &mut |_| true).unwrap().sha256)
}

pub fn ledger_row(env: &Env, id: i64) -> LedgerRow {
    ledger::get(env.db.conn(), id).unwrap().unwrap()
}

/// 다른 프로그램처럼 공유 없이 연 핸들(잠금) — 시험 트리 안 파일만.
pub fn lock(p: &Path) -> std::fs::File {
    std::fs::OpenOptions::new().read(true).share_mode(0).open(p).unwrap()
}

/// 폴더 하나에 파일 몇 개(한글 이름 포함).
pub fn fill(dir: &Path, n: usize) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for i in 0..n {
        let p = dir.join(format!("파일-{i}.bin"));
        support::write(&p, format!("내용 {i} {}", "x".repeat(i * 100)).as_bytes());
        v.push(p);
    }
    v
}

pub fn count(env: &Env, sql: &str) -> i64 {
    env.db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}
