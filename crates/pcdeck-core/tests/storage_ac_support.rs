//! R3-T7a 수락 시험 공통 도우미 — `storage_ac_*.rs` 가 `#[path]` 로 끌어 쓴다(이 파일 자체도 시험 묶음으로 빌드되지만 시험은
//! 0개).
//!
//! 진입점은 IF-09 계층이다: 화면이 보내는 문자열 → `StorageRequest::decode` → `handler::handle` → `StorageService`(작업 잠금·
//! 토큰·보관함·작업 스레드까지 화면과 같은 경로). 모든 파일 작업은 `%TEMP%\pcdeck-r3\<실행ID>\` 시험 트리 안(주입 루트, 보관함도
//! 트리 안 `vault`). 이 도우미와 시험은 시험 트리 밖을 지우거나 옮기지 않는다 — 지우기·옮기기는 시험 대상인 제품 기능(토큰 →
//! 실행·복원·비우기)만 한다. 시험 트리(희소 대용량 파일 포함)는 그 시험이 끝날 때 `Env` 가드가 정리한다(R-018 — 실행ID 폴더 통째,
//! `PCDECK_KEEP_TEST_DIRS=1` 이면 남김). 사용자의 실제 경로·실제 보관함·OneDrive 는 건드리지 않는다.

#![allow(dead_code, unused_imports)]

#[path = "storage_exec_support.rs"]
pub mod xs;

pub use xs::support::{Env, age_tree, big_file, days_ago, junction, mkdir, now, rule_id, set_mtime, sparse_file, write};
pub use xs::{count, dir_hash, exists, file_hash, fill, ledger_row, lock, stop_at};

use pcdeck_core::cloud::fs::{ClientProbe, CloudFs};
use pcdeck_core::cloud::registry::{EnumError, RawSyncRoot, SyncRootRead, SyncRootSource};
use pcdeck_core::error::{CoreError, ErrorCode};
use pcdeck_core::ipc::storage::{StorageRequest, handler};
use pcdeck_core::json::Value;
use pcdeck_core::storage::fault::FaultHook;
use pcdeck_core::storage::job::{StorageConfig, StorageService};
use pcdeck_core::storage::quarantine::vault::TEXT_REMOVABLE;
use std::collections::BTreeMap;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------- 서비스 구성

/// 동기화 루트 원천 — 시험이 정한 목록(비어 있으면 클라우드 0개).
pub struct FixedRoots(pub Vec<(String, PathBuf)>);

impl SyncRootSource for FixedRoots {
    fn read(&self) -> Result<SyncRootRead, EnumError> {
        Ok(SyncRootRead {
            roots: self.0.iter().map(|(id, p)| RawSyncRoot { sync_root_id: id.clone(), root_path: p.clone() }).collect(),
            unreadable: Vec::new(),
        })
    }
}

/// 서비스 구성 변형(기본 = 운영 값 + 빈 동기화 루트).
#[derive(Default)]
pub struct Cfg {
    pub retention_ms: Option<i64>,
    pub force_copy: bool,
    pub fault: Option<FaultHook>,
    pub sync: Vec<(String, PathBuf)>,
    pub cloud_fs: Option<Arc<dyn CloudFs + Send + Sync>>,
    pub probe: Option<Arc<dyn ClientProbe + Send + Sync>>,
}

pub fn service_with(env: &Env, cfg: Cfg) -> StorageService {
    let mut c = StorageConfig::new(env.home.clone(), env.roots(), Arc::new(FixedRoots(cfg.sync)));
    if let Some(r) = cfg.retention_ms {
        c.retention_ms = r;
    }
    c.force_copy = cfg.force_copy;
    c.fault = cfg.fault.map(Arc::new);
    if let Some(f) = cfg.cloud_fs {
        c.cloud_fs = f;
    }
    if let Some(p) = cfg.probe {
        c.client_probe = p;
    }
    StorageService::new(c)
}

pub fn service(env: &Env) -> StorageService {
    service_with(env, Cfg::default())
}

// ---------------------------------------------------------------- 화면 문자열 → 처리

pub fn js(s: &str) -> String {
    pcdeck_core::json::to_string(&Value::from(s))
}

pub fn jp(p: &Path) -> String {
    js(p.to_str().unwrap())
}

/// `{"v":1,"id":1,"cmd":…,"args":…}`.
pub fn req(cmd: &str, args: &str) -> String {
    format!(r#"{{"v":1,"id":1,"cmd":"{cmd}","args":{args}}}"#)
}

pub fn req0(cmd: &str) -> String {
    format!(r#"{{"v":1,"id":1,"cmd":"{cmd}"}}"#)
}

/// 화면이 보내는 문자열 그대로 → 해석 → 처리(`at` = 요청 시각).
pub fn call_at(svc: &StorageService, text: &str, at: i64) -> Result<Value, CoreError> {
    let r = match StorageRequest::decode(text) {
        Ok(Some(r)) => r,
        Ok(None) => panic!("저장공간 명령이 아님: {text}"),
        Err(e) => return Err(e.error),
    };
    handler::handle(svc, r.command, at)
}

pub fn call(svc: &StorageService, text: &str) -> Result<Value, CoreError> {
    call_at(svc, text, now())
}

pub fn ok(svc: &StorageService, text: &str) -> Value {
    call(svc, text).unwrap_or_else(|e| panic!("{text} -> {e}"))
}

pub fn code(svc: &StorageService, text: &str) -> ErrorCode {
    match call(svc, text) {
        Ok(v) => panic!("오류여야 함: {text} -> {v:?}"),
        Err(e) => e.code,
    }
}

pub fn wait_idle(svc: &StorageService) {
    let t = Instant::now();
    while svc.running_job().is_some() {
        assert!(t.elapsed() < Duration::from_secs(120), "작업이 끝나지 않음 — 멈춘 시험 프로세스를 강제 종료하지 않는다(보고)");
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn i(v: &Value, k: &str) -> i64 {
    v.get(k).and_then(Value::as_i64).unwrap_or_else(|| panic!("{k} 없음: {v:?}"))
}

pub fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

pub fn b(v: &Value, k: &str) -> Option<bool> {
    v.get(k).and_then(Value::as_bool)
}

// ---------------------------------------------------------------- 스캔·항목·미리보기·실행

/// `storage.scan` → 끝날 때까지 기다림 → 스캔 id(끝난 상태 확인).
pub fn scan(svc: &StorageService, scope: &str) -> i64 {
    let v = ok(svc, &req("storage.scan", &format!(r#"{{"scope":"{scope}"}}"#)));
    finish_scan(svc, i(&v, "scan_id"))
}

pub fn scan_folder(svc: &StorageService, folder: &Path) -> i64 {
    let v = ok(svc, &req("storage.scan", &format!(r#"{{"scope":"folder","root_path":{}}}"#, jp(folder))));
    finish_scan(svc, i(&v, "scan_id"))
}

fn finish_scan(svc: &StorageService, id: i64) -> i64 {
    wait_idle(svc);
    let st = ok(svc, &req0("storage.status"));
    assert!(st.get("job").is_some_and(Value::is_null), "{st:?}");
    let last = st.get("last").unwrap();
    assert_eq!((i(last, "scan_id"), s(last, "outcome")), (id, Some("done")), "{st:?}");
    id
}

pub fn items(svc: &StorageService, scan_id: i64) -> Vec<Value> {
    let v = ok(svc, &req("storage.items", &format!(r#"{{"scan_id":{scan_id},"limit":500}}"#)));
    v.get("items").and_then(Value::as_array).cloned().unwrap()
}

pub fn find<'a>(items: &'a [Value], p: &Path) -> Option<&'a Value> {
    let want = p.to_str().unwrap().to_lowercase();
    items.iter().find(|x| s(x, "display_path").is_some_and(|d| d.to_lowercase() == want))
}

pub fn at<'a>(items: &'a [Value], p: &Path) -> &'a Value {
    find(items, p).unwrap_or_else(|| panic!("항목 없음 {p:?}: {items:#?}"))
}

pub fn id_of(items: &[Value], p: &Path) -> i64 {
    i(at(items, p), "id")
}

pub fn ids_text(ids: &[i64]) -> String {
    ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
}

pub fn preview(svc: &StorageService, scan_id: i64, ids: &[i64]) -> Value {
    ok(svc, &req("storage.preview", &format!(r#"{{"scan_id":{scan_id},"item_ids":[{}]}}"#, ids_text(ids))))
}

pub fn token_of(pv: &Value) -> String {
    s(pv, "token").unwrap().to_owned()
}

/// `storage.execute` → 끝날 때까지 기다림 → `storage.status.last`.
pub fn exec(svc: &StorageService, token: &str) -> Value {
    ok(svc, &req("storage.execute", &format!(r#"{{"token":{}}}"#, js(token))));
    wait_idle(svc);
    ok(svc, &req0("storage.status")).get("last").cloned().expect("last")
}

/// 미리보기 → 실행. 요약(`last`)을 돌려준다.
pub fn run(svc: &StorageService, scan_id: i64, ids: &[i64]) -> Value {
    let pv = preview(svc, scan_id, ids);
    exec(svc, &token_of(&pv))
}

pub fn exec_counts(last: &Value) -> (i64, i64, i64, i64, i64, i64) {
    let e = last.get("exec").unwrap_or_else(|| panic!("exec 없음: {last:?}"));
    (i(e, "ok_count"), i(e, "locked_count"), i(e, "changed_count"), i(e, "failed_count"), i(e, "skipped_count"), i(e, "refused_count"))
}

/// DB 의 항목 한 행(경로로 찾는다 — 대소문자 무시).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: i64,
    pub category: String,
    pub proposed: String,
    pub recommended: bool,
    pub executed: Option<String>,
    pub result: Option<String>,
    pub detail: Option<String>,
    pub ledger: Option<i64>,
}

pub fn row(env: &Env, scan_id: i64, p: &Path) -> Row {
    let want = p.to_str().unwrap().to_lowercase();
    let mut st = env
        .db
        .conn()
        .prepare("SELECT id, path, category, proposed_action, recommended, executed_action, result, error_detail, ledger_id FROM cleanup_items WHERE scan_id = ?1")
        .unwrap();
    let all: Vec<(String, Row)> = st
        .query_map([scan_id], |r| {
            Ok((
                r.get::<_, String>(1)?,
                Row {
                    id: r.get(0)?,
                    category: r.get(2)?,
                    proposed: r.get(3)?,
                    recommended: r.get::<_, i64>(4)? == 1,
                    executed: r.get(5)?,
                    result: r.get(6)?,
                    detail: r.get(7)?,
                    ledger: r.get(8)?,
                },
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    all.into_iter().find(|(path, _)| path.to_lowercase() == want).map(|(_, r)| r).unwrap_or_else(|| panic!("DB 항목 없음 {p:?}"))
}

pub fn try_row(env: &Env, scan_id: i64, p: &Path) -> Option<Row> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| row(env, scan_id, p))).ok()
}

/// 스캔 1회의 항목 행 하나를 직접 고쳐 "주입"한다(스캔이 잰 크기·수정 시각은 그대로 — 거부는 오직 규칙 때문이어야 한다).
pub fn retag(env: &Env, item_id: i64, rule_key: Option<&str>, category: &str, proposed: &str, recommended: bool) {
    let rid: Option<i64> = rule_key.map(|k| rule_id(&env.db, k));
    env.db
        .conn()
        .execute(
            "UPDATE cleanup_items SET rule_id = ?2, category = ?3, proposed_action = ?4, recommended = ?5 WHERE id = ?1",
            rusqlite::params![item_id, rid, category, proposed, i64::from(recommended)],
        )
        .unwrap();
}

/// 스캔 없이 항목 행을 만든다(완료된 스캔 하나 + 임의 경로). 크기·시각은 호출자가 정한다.
pub fn forge_scan(env: &Env) -> i64 {
    let _ = env.ctx(); // 내장 규칙 행을 DB 에 맞춘다(규칙 id 조회용)
    env.db.conn().execute("INSERT INTO cleanup_scans (started_at_ms, scope, status) VALUES (1, 'rules', 'done')", []).unwrap();
    env.db.conn().last_insert_rowid()
}

pub fn forge_item(env: &Env, scan_id: i64, rule_key: Option<&str>, p: &str, category: &str, proposed: &str, size: i64, mtime: i64) -> i64 {
    let rid: Option<i64> = rule_key.map(|k| rule_id(&env.db, k));
    env.db
        .conn()
        .execute(
            "INSERT INTO cleanup_items (scan_id, rule_id, path, category, size_bytes, last_modified_at_ms, proposed_action, recommended)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)",
            rusqlite::params![scan_id, rid, p, category, size, mtime, proposed],
        )
        .unwrap();
    env.db.conn().last_insert_rowid()
}

// ---------------------------------------------------------------- 보관함·원장

/// 보관함 = `<트리>\vault`(트리 안 — 같은 볼륨). `config.set quarantine_root` 해석 → 엔진 ack 까지 화면과 같은 경로.
pub fn set_vault(svc: &StorageService, env: &Env) -> PathBuf {
    let root = env.tree.join("vault");
    let text = |confirm: bool| {
        format!(
            r#"{{"v":1,"id":1,"cmd":"config.set","args":{{"key":"quarantine_root","value":{}{}}}}}"#,
            jp(&root),
            if confirm { r#","confirm_removable":true"# } else { "" }
        )
    };
    let parse = |confirm: bool| {
        let parsed = pcdeck_core::ipc::Request::decode(&text(confirm)).unwrap();
        let pcdeck_core::ipc::Command::ConfigSetQuarantineRoot { value, confirm_removable } = parsed.command else { panic!("{parsed:?}") };
        (value, confirm_removable)
    };
    let (value, confirm) = parse(false);
    let entry = match svc.set_quarantine_root(&value, confirm, now()) {
        Ok(e) => e,
        Err(e) => {
            assert_eq!((e.code, e.message_ko.as_str()), (ErrorCode::InvalidRequest, TEXT_REMOVABLE), "이동식 판정만 허용되는 거부");
            let (value, confirm) = parse(true);
            svc.set_quarantine_root(&value, confirm, now()).unwrap()
        }
    };
    assert!(matches!(entry.state, Some(pcdeck_core::settings::ApplyState::Applied { .. })), "저장공간 엔진이 ack: {entry:?}");
    root
}

pub fn ledger_rows(svc: &StorageService) -> Vec<Value> {
    ok(svc, &req("quarantine.list", r#"{"offset":0,"limit":200}"#)).get("rows").and_then(Value::as_array).cloned().unwrap()
}

/// 원래 경로가 `p` 인 가장 최근 원장 행의 id.
pub fn ledger_id_of(rows: &[Value], p: &Path) -> i64 {
    let want = p.to_str().unwrap().to_lowercase();
    rows.iter()
        .filter(|r| s(r, "original_path").is_some_and(|x| x.to_lowercase() == want))
        .map(|r| i(r, "ledger_id"))
        .max()
        .unwrap_or_else(|| panic!("원장 행 없음 {p:?}: {rows:#?}"))
}

pub fn restore(svc: &StorageService, lid: i64) -> Result<Value, CoreError> {
    call(svc, &req("quarantine.restore", &format!(r#"{{"ledger_id":{lid}}}"#)))
}

pub fn purge_preview(svc: &StorageService, lids: &[i64]) -> Value {
    ok(svc, &req("quarantine.purge_preview", &format!(r#"{{"ledger_ids":[{}]}}"#, ids_text(lids))))
}

pub fn purge(svc: &StorageService, pv: &Value, confirm: &str) -> Result<Value, CoreError> {
    call(svc, &req("quarantine.purge", &format!(r#"{{"token":{},"confirm_text":{}}}"#, js(&token_of(pv)), js(confirm))))
}

pub const CONFIRM: &str = pcdeck_core::storage::fsops::remove::PURGE_CONFIRM_TEXT;

/// 격리까지 한 번에: 규칙 범위가 아니라 `profile_large` 스캔의 항목 하나를 고르고 격리 실행 → 원장 id.
pub fn quarantine_one(svc: &StorageService, env: &Env, p: &Path) -> i64 {
    let sid = scan(svc, "profile_large");
    let its = items(svc, sid);
    let id = id_of(&its, p);
    let last = run(svc, sid, &[id]);
    assert_eq!(exec_counts(&last).0, 1, "격리 실행: {last:?}");
    let r = row(env, sid, p);
    assert_eq!((r.result.as_deref(), r.executed.as_deref()), (Some("ok"), Some("quarantined")), "{r:?}");
    r.ledger.expect("ledger_id")
}

// ---------------------------------------------------------------- 불변 확인용 스냅샷

fn digest(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for x in bytes {
        h ^= u64::from(*x);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

const REPARSE: u32 = 0x400;

/// 트리 스냅샷: 상대 경로(소문자) → `d` / `f:<크기>:<FNV>` / `link`(재분석 지점은 따라가지 않는다). 읽기만 한다.
pub fn snapshot(root: &Path) -> BTreeMap<String, String> {
    fn walk(base: &Path, p: &Path, out: &mut BTreeMap<String, String>) {
        let Ok(rd) = std::fs::read_dir(p) else { return };
        for e in rd {
            let e = e.unwrap();
            let path = e.path();
            let rel = path.strip_prefix(base).unwrap().to_string_lossy().to_lowercase();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            if meta.file_attributes() & REPARSE != 0 {
                out.insert(rel, "link".into());
            } else if meta.is_dir() {
                out.insert(rel, "d".into());
                walk(base, &path, out);
            } else {
                let bytes = std::fs::read(&path).unwrap_or_default();
                out.insert(rel, format!("f:{}:{:x}", meta.len(), digest(&bytes)));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

/// 상대 경로 → 내용 해시 (파일만, 재분석 지점 제외) — "원본 내용이 어딘가에 온전히 있다" 확인용.
pub fn file_set(root: &Path) -> BTreeMap<String, String> {
    snapshot(root).into_iter().filter(|(_, v)| v.starts_with("f:")).collect()
}

/// DB 표 하나의 모든 행(문자열화). 순서는 id.
pub fn dump(env: &Env, table: &str) -> Vec<String> {
    let mut st = env.db.conn().prepare(&format!("SELECT * FROM {table} ORDER BY id")).unwrap();
    let n = st.column_count();
    st.query_map([], |r| {
        let mut cols = Vec::new();
        for k in 0..n {
            cols.push(format!("{:?}", r.get_ref(k)?));
        }
        Ok(cols.join("|"))
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

/// 저장공간이 쓰는 DB 표 묶음 + 사건 기록 수(변화 0 확인용).
pub fn db_state(env: &Env) -> BTreeMap<String, Vec<String>> {
    let mut m = BTreeMap::new();
    for t in ["cleanup_scans", "cleanup_items", "quarantine_ledger", "cloud_actions"] {
        m.insert(t.to_owned(), dump(env, t));
    }
    m.insert("event_log".into(), vec![count(env, "SELECT COUNT(*) FROM event_log").to_string()]);
    m.insert("alerts".into(), vec![count(env, "SELECT COUNT(*) FROM alerts").to_string()]);
    m
}

/// 심볼릭 링크를 만들 수 있는가(권한 1314 면 `false` — "실제 미시험" 표시용).
pub fn try_symlink_dir(link: &Path, target: &Path) -> bool {
    std::os::windows::fs::symlink_dir(target, link).is_ok()
}

/// 실제 미시험 표시 — 시험은 통과로 두되 출력에 남긴다(`--nocapture` 또는 실패 시 보임).
pub fn untested(what: &str) {
    println!("[실제 미시험] {what}");
}
