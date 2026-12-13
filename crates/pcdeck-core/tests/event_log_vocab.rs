//! AC-48 — `event_log.kind` 어휘 시험 (03 §4.5 표가 유일한 원본). 문서와 소스를 **읽기만** 한다.
//!
//! AC-48 원문: 코어 소스에서 `event_log` 에 쓰는 `kind` 문자열 리터럴을 모두 추출해 §4.5 표와 대조한다 /
//! 표에 없는 `detail_json` 키로 기록을 시도한다 → 표에 없는 kind 가 0건이다(음성 대조군: 표에 없는 kind 를
//! 쓰는 코드를 넣으면 시험이 실패한다). 허용 키 밖의 키는 기록되지 않는다.
//!
//! 구조 (왜 이 시험이 충분한가):
//! 1. `EventRecord.kind` 는 닫힌 열거형 `EventKind` 이고 저장 문자열은 `kind.as_str()`(= `kinds.rs` 의 `spec("…")`
//!    리터럴) 뿐이다 → 문자열 kind 를 직접 쓰는 길은 타입이 막는다. DB 에는 kind CHECK 가 없으므로(`INSERT INTO
//!    event_log` 를 직접 쓰면 아무 문자열이나 들어간다) 그 길이 지정된 한 곳(`event_log/mod.rs::write`) 밖에 없음을
//!    **소스 전수 스캔**으로 고정한다(코어·앱·훅 크레이트 `src` 전부).
//! 2. `kinds.rs` 소스에서 추출한 kind 리터럴 집합 = 03 §4.5 표의 kind 집합(양방향), 허용 키도 양방향.
//! 3. 허용 키 밖의 키는 **거부**(기록 자체를 하지 않음 — 조용히 떼어내지 않는다)되고 DB 행이 늘지 않는다.
//! 4. 음성 대조군: 위 검사 함수들에 표에 없는 kind·키를 쓰는 소스 조각을 넣으면 실제로 위반을 잡는다
//!    (실제 소스는 건드리지 않는다).

mod common;

use pcdeck_core::event_log::{self, Actor, EventKind, EventLogError, EventRecord};
use pcdeck_core::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

// ───────────────────────── 문서·소스 읽기 도우미 ─────────────────────────

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[path = "common/design_docs.rs"]
mod design_docs;

/// 공개 소스 트리(내부 설계 문서 폴더 없음)에서는 `None` — 문서 대조만 건너뛴다(`common/design_docs.rs`).
fn doc() -> Option<String> {
    design_docs::read("docs/plan/03-features.md")
}

fn kinds_rs() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/event_log/kinds.rs")).expect("kinds.rs")
}

fn section<'a>(doc: &'a str, start: &str, end: &str) -> &'a str {
    let s = doc.find(start).unwrap_or_else(|| panic!("절 {start} 없음"));
    let e = doc[s..].find(end).map(|i| s + i).unwrap_or(doc.len());
    &doc[s..e]
}

/// 표의 데이터 행 → 칸 목록 (머리·구분 줄 제외).
fn table_rows(text: &str) -> Vec<Vec<String>> {
    text.lines()
        .filter(|l| l.starts_with('|') && !l.starts_with("|---"))
        .skip(1)
        .map(|l| l.trim_matches('|').split('|').map(|c| c.trim().to_owned()).collect())
        .collect()
}

fn backticks(cell: &str) -> Vec<String> {
    cell.split('`').skip(1).step_by(2).map(str::to_owned).collect()
}

fn event_table_rows(d: &str) -> Vec<Vec<String>> {
    table_rows(section(d, "### 4.5 `event_log.kind`", "### 4.6"))
}

/// 03 §4.5 표 텍스트에서 kind 집합.
fn doc_kind_set(d: &str) -> BTreeSet<String> {
    event_table_rows(d).iter().map(|r| backticks(&r[0]).into_iter().next().expect("kind 칸")).collect()
}

/// `detail_json` 키 칸에서 **키**만 — 괄호 안(값 목록)·`;`·` — `·`. ` 뒤(설명)는 뺀다.
fn doc_detail_keys(cell: &str) -> BTreeSet<String> {
    let cs: Vec<char> = cell.chars().collect();
    let mut keys = BTreeSet::new();
    let (mut depth, mut i) = (0i32, 0usize);
    while i < cs.len() {
        let c = cs[i];
        if depth == 0 {
            let rest2: String = cs[i..].iter().take(3).collect();
            if c == ';' || rest2 == " — " || rest2.starts_with(". ") {
                break;
            }
        }
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            '`' => {
                let j = cs[i + 1..].iter().position(|&x| x == '`').map(|p| i + 1 + p).expect("백틱 짝");
                if depth == 0 {
                    keys.insert(cs[i + 1..j].iter().collect());
                }
                i = j;
            }
            _ => {}
        }
        i += 1;
    }
    keys
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `kinds.rs` 소스에서: enum 변형 / `ALL` 배열 / `spec()` 의 변형→kind 문자열 리터럴.
struct KindsSource {
    variants: Vec<String>,
    all: Vec<String>,
    spec_literals: BTreeMap<String, String>,
    spec_arm_count: usize,
}

fn lead_ident(s: &str) -> String {
    s.chars().take_while(|&c| is_ident_char(c)).collect()
}

fn parse_kinds_source(src: &str) -> KindsSource {
    let enum_start = src.find("pub enum EventKind {").expect("enum EventKind") + "pub enum EventKind {".len();
    let enum_body = &src[enum_start..enum_start + src[enum_start..].find("\n}").expect("enum 끝")];
    let variants: Vec<String> =
        enum_body.lines().map(|l| l.trim().trim_end_matches(',').to_owned()).filter(|l| !l.is_empty() && l.chars().all(is_ident_char)).collect();

    let all_start = src.find("pub const ALL: [EventKind;").expect("ALL");
    let all_body = &src[all_start..all_start + src[all_start..].find("];").expect("ALL 끝")];
    let all: Vec<String> = all_body.split("EventKind::").skip(1).map(lead_ident).collect();

    let fn_start = src.find("pub fn spec(self)").expect("fn spec");
    let fn_body = &src[fn_start..fn_start + src[fn_start..].find("pub fn as_str").expect("fn as_str")];
    let mut spec_literals = BTreeMap::new();
    let mut spec_arm_count = 0;
    for piece in fn_body.split("EventKind::").skip(1) {
        let ident = lead_ident(piece);
        let after_arrow = match piece.find("=>") {
            Some(p) => &piece[p..],
            None => continue,
        };
        spec_arm_count += 1;
        let after_spec = &after_arrow[after_arrow.find("spec(").expect("spec(") + "spec(".len()..];
        let q1 = after_spec.find('"').expect("kind 리터럴 시작") + 1;
        let q2 = q1 + after_spec[q1..].find('"').expect("kind 리터럴 끝");
        spec_literals.insert(ident, after_spec[q1..q2].to_owned());
    }
    KindsSource { variants, all, spec_literals, spec_arm_count }
}

/// 두 집합의 차 (코드에만 / 문서에만).
fn vocab_diff(code: &BTreeSet<String>, docs: &BTreeSet<String>) -> (Vec<String>, Vec<String>) {
    (code.difference(docs).cloned().collect(), docs.difference(code).cloned().collect())
}

// ───────────────────────── 소스 스캔 검사 함수 ─────────────────────────

/// 줄 주석(`//`·`///`·`//!`)만 있는 줄을 비운다.
fn strip_line_comments(src: &str) -> String {
    src.lines().map(|l| if l.trim_start().starts_with("//") { "" } else { l }).collect::<Vec<_>>().join("\n")
}

/// SQL 을 찾기 쉽게: 소문자, `\`+줄바꿈(문자열 이어쓰기)을 공백으로, 연속 공백을 하나로.
fn normalize_sql_text(src: &str) -> String {
    strip_line_comments(src).to_lowercase().replace("\\\n", " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn tail_chars(s: &str, n: usize) -> String {
    s.chars().rev().take(n).collect::<Vec<_>>().into_iter().rev().collect()
}

/// `event_log` 테이블에 쓰는 raw SQL(`INSERT [OR …] INTO event_log`·`REPLACE INTO`·`UPDATE event_log`)과
/// 표 이름을 변수로 받는 `INTO {…}` 를 찾는다. 읽기·`DELETE FROM`(보존 정리)은 대상이 아니다.
fn raw_event_log_writes(src: &str) -> Vec<String> {
    let t = normalize_sql_text(src);
    let mut hits = Vec::new();
    for (pos, _) in t.match_indices("event_log") {
        // 표 이름을 감싸는 따옴표(소스에서는 `\"` 로 이스케이프될 수 있다)를 걷어낸다
        let before = t[..pos].trim_end_matches(['"', '`', '[', '\'', '\\']);
        let before = before.strip_suffix("main.").unwrap_or(before).trim_end_matches(['"', '`', '[', '\'', '\\']);
        let before = before.trim_end();
        let word_end = |w: &str| {
            before.strip_suffix(w).is_some_and(|head| !head.chars().next_back().is_some_and(is_ident_char))
        };
        if word_end("into") || word_end("update") {
            hits.push(format!("…{} event_log", tail_chars(before, 30)));
        }
    }
    for (pos, _) in t.match_indices(" into {") {
        hits.push(format!("…{} into {{", tail_chars(&t[..pos], 30)));
    }
    hits
}

/// `EventRecord::new(` 호출 수와 위반: 첫 인자는 반드시 `EventKind::<기존 변형>` 이어야 한다
/// (문자열 리터럴·변수·모르는 변형 = 위반).
fn event_record_new_calls(src: &str, variants: &BTreeSet<String>) -> (usize, Vec<String>) {
    let s = strip_line_comments(src);
    let (mut calls, mut bad) = (0, Vec::new());
    for (pos, m) in s.match_indices("EventRecord::new(") {
        calls += 1;
        let rest = s[pos + m.len()..].trim_start();
        match rest.strip_prefix("EventKind::") {
            Some(r) => {
                let ident = lead_ident(r);
                if !variants.contains(&ident) {
                    bad.push(format!("모르는 EventKind 변형 {ident}"));
                }
            }
            None => bad.push(format!("첫 인자가 EventKind::<변형> 이 아님: {}", rest.chars().take(40).collect::<String>())),
        }
    }
    (calls, bad)
}

/// 한 소스 파일(또는 조각)의 모든 위반. `allow_raw_write` = 지정된 쓰기 지점(`event_log/mod.rs`).
fn scan_source(src: &str, allow_raw_write: bool, variants: &BTreeSet<String>) -> (usize, Vec<String>) {
    let mut v = Vec::new();
    if !allow_raw_write {
        v.extend(raw_event_log_writes(src).into_iter().map(|h| format!("event_log raw 쓰기: {h}")));
    }
    let (calls, bad) = event_record_new_calls(src, variants);
    v.extend(bad);
    (calls, v)
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{dir:?}: {e}")).map(|e| e.unwrap().path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            collect_rs(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// `crates/*/src/**/*.rs` 전부 (경로 라벨은 `crates/` 아래 상대 경로, `/` 구분).
fn all_crate_sources() -> Vec<(String, String)> {
    let crates = repo_root().join("crates");
    let mut files = Vec::new();
    for c in std::fs::read_dir(&crates).unwrap() {
        let src = c.unwrap().path().join("src");
        if src.is_dir() {
            collect_rs(&src, &mut files);
        }
    }
    files
        .into_iter()
        .map(|p| {
            let label = p.canonicalize().unwrap().strip_prefix(crates.canonicalize().unwrap()).unwrap().to_string_lossy().replace('\\', "/");
            (label, std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p:?}: {e}")))
        })
        .collect()
}

const WRITE_POINT: &str = "pcdeck-core/src/event_log/mod.rs";

fn variant_set() -> BTreeSet<String> {
    parse_kinds_source(&kinds_rs()).variants.into_iter().collect()
}

// ───────────────────────── (a) 소스 전수 ─────────────────────────

/// 코어·앱·훅 전 크레이트의 `src` 에서 `event_log` 쓰기는 지정된 한 곳뿐이고, 기록 호출이 넘기는 kind 는 전부
/// `EventKind::<변형>` 이다.
#[test]
fn ac48_sources_write_event_log_only_through_the_typed_api() {
    let variants = variant_set();
    let sources = all_crate_sources();
    for want in ["pcdeck-core/src/lib.rs", "pcdeck/src/app.rs", WRITE_POINT] {
        assert!(sources.iter().any(|(l, _)| l == want), "스캔 대상에 {want} 가 있어야 함(스캔이 비어 있지 않다는 증거)");
    }
    assert!(sources.iter().any(|(l, _)| l.starts_with("pcdeck-hook/src/")), "훅 크레이트 src 도 스캔 대상");

    let (mut total_calls, mut violations, mut raw_in_write_point) = (0usize, Vec::<String>::new(), 0usize);
    for (label, src) in &sources {
        let at_write_point = label == WRITE_POINT;
        let (calls, v) = scan_source(src, at_write_point, &variants);
        total_calls += calls;
        violations.extend(v.into_iter().map(|m| format!("{label}: {m}")));
        if at_write_point {
            raw_in_write_point = raw_event_log_writes(src).len();
        }
    }
    assert!(violations.is_empty(), "AC-48 위반(표 밖 kind 를 쓸 수 있는 경로):\n{}", violations.join("\n"));
    // 스캐너가 비어 있지 않다: 지정된 쓰기 지점에서 raw INSERT 를 정확히 1건 보고, 기록 호출을 20건 넘게 본다.
    assert_eq!(raw_in_write_point, 1, "event_log/mod.rs 의 INSERT 는 write() 하나");
    assert!(total_calls >= 20, "EventRecord::new 호출 {total_calls}건 — 스캐너가 호출을 못 찾고 있다");

    // 지정된 쓰기 지점은 kind 를 열거형에서만 얻는다.
    let wp = &sources.iter().find(|(l, _)| l == WRITE_POINT).unwrap().1;
    assert!(wp.contains("rec.kind.as_str()"), "write() 는 rec.kind.as_str() 를 저장해야 함");
    assert!(wp.contains("pub kind: EventKind,"), "EventRecord.kind 는 닫힌 열거형이어야 함");
}

// ───────────────────────── (b) 03 §4.5 표 ↔ kinds.rs 양방향 ─────────────────────────

/// `kinds.rs` **소스**에서 추출한 kind 리터럴 집합 = 03 §4.5 표의 kind 집합(양방향 0건), 소스의 enum·ALL·spec 변형이
/// 서로 같고, 런타임 `as_str()` 도 소스 리터럴과 같다.
#[test]
fn ac48_kinds_source_vocabulary_equals_03_table_both_ways() {
    let ks = parse_kinds_source(&kinds_rs());

    let enum_set: BTreeSet<&String> = ks.variants.iter().collect();
    let all_set: BTreeSet<&String> = ks.all.iter().collect();
    let spec_set: BTreeSet<&String> = ks.spec_literals.keys().collect();
    assert_eq!(ks.variants.len(), enum_set.len(), "enum 변형 중복");
    assert_eq!(enum_set, all_set, "enum 변형과 EventKind::ALL 이 다름 — ALL 에서 빠진 kind 는 어떤 시험도 못 본다");
    assert_eq!(enum_set, spec_set, "enum 변형과 spec() 의 match 가 다름");
    assert_eq!(ks.spec_arm_count, ks.variants.len(), "spec() 의 변형마다 정확히 한 arm");
    assert_eq!(ks.all.len(), EventKind::ALL.len());

    // 런타임 값 = 소스 리터럴 (변형 이름은 derive(Debug) 로 얻는다)
    for k in EventKind::ALL {
        let variant = format!("{k:?}");
        assert_eq!(ks.spec_literals.get(&variant).map(String::as_str), Some(k.as_str()), "{variant} 의 소스 리터럴과 as_str()");
    }

    let code_kinds: BTreeSet<String> = ks.spec_literals.values().cloned().collect();
    assert_eq!(code_kinds.len(), ks.variants.len(), "kind 문자열 중복");
    let Some(d) = doc() else { return };
    let (only_code, only_doc) = vocab_diff(&code_kinds, &doc_kind_set(&d));
    assert!(only_code.is_empty(), "코드에는 있고 03 표에 없는 kind: {only_code:?}");
    assert!(only_doc.is_empty(), "03 표에는 있고 코드에 없는 kind: {only_doc:?}");
}

/// kind 별 허용 `detail_json` 키도 양방향: 표 칸의 키(괄호 속 값 목록·설명은 뺌) = 코드의 `detail_keys`.
/// (기존 `doc_contract` 는 코드 키 ⊆ 표 방향만 본다 — 표에만 있는 키를 이 시험이 더한다.)
#[test]
fn ac48_detail_keys_equal_03_table_both_ways() {
    let Some(d) = doc() else { return };
    for row in event_table_rows(&d) {
        let name = backticks(&row[0]).into_iter().next().unwrap();
        let kind = EventKind::parse(&name).unwrap_or_else(|| panic!("코드에 kind {name} 없음"));
        let code: BTreeSet<String> = kind.spec().detail_keys.iter().map(|s| (*s).to_owned()).collect();
        let (only_code, only_doc) = vocab_diff(&code, &doc_detail_keys(&row[3]));
        assert!(only_code.is_empty() && only_doc.is_empty(), "{name} detail 키 — 코드에만 {only_code:?} / 표에만 {only_doc:?}");
    }
}

// ───────────────────────── (c) 허용 키 밖은 기록되지 않는다 ─────────────────────────

fn base_record(kind: EventKind, ts: i64) -> EventRecord {
    let spec = kind.spec();
    let actor = spec.actors[0];
    let rec = EventRecord::new(kind, spec.levels[0], actor, ts);
    if actor == Actor::Remote { rec.device("dev-test") } else { rec }
}

fn event_rows(db: &pcdeck_core::db::Database) -> i64 {
    db.conn().query_row("SELECT count(*) FROM event_log", [], |r| r.get(0)).unwrap()
}

/// 모든 kind 에 대해: 허용 키만 담으면 저장되고(저장된 키 집합 = 허용 키), 표 밖 키(다른 kind 의 키·임의 키·대소문자·
/// 공백 변형)는 단독이든 허용 키와 섞이든 **거부**되며 행이 늘지 않는다(조용히 떼어내고 나머지를 쓰지 않는다).
#[test]
fn ac48_keys_outside_the_table_are_never_recorded() {
    let db = common::open_test_db("ev-vocab-keys");
    // actor=remote 행의 actor_device_id 는 devices 를 참조한다(FK) — 시험 DB 에 기기 한 줄.
    db.conn()
        .execute(
            "INSERT INTO devices (device_id, display_name, public_key, trust_state) VALUES ('dev-test', 'test-peer', zeroblob(32), 'trusted')",
            [],
        )
        .unwrap();
    let all_keys: BTreeSet<&str> = EventKind::ALL.iter().flat_map(|k| k.spec().detail_keys.iter().copied()).collect();
    let extras = ["zzz_not_in_table", "path", "cmdline", "program", "note", "detail_json", "Event", "event ", " event", "EVENT", ""];

    let mut expected_rows = 0i64;
    for (n, kind) in EventKind::ALL.into_iter().enumerate() {
        let allowed: BTreeSet<&str> = kind.spec().detail_keys.iter().copied().collect();
        let ts = 1000 + n as i64;

        // 허용 키만 → 저장, 저장된 키 집합이 정확히 허용 키
        let mut rec = base_record(kind, ts);
        for k in &allowed {
            rec = rec.detail(k, 1i64);
        }
        let id = event_log::write(db.conn(), &rec).unwrap_or_else(|e| panic!("{kind:?}: 허용 키만 담은 기록이 거부됨: {e}"));
        expected_rows += 1;
        let stored: Option<String> = db.conn().query_row("SELECT detail_json FROM event_log WHERE id=?1", [id], |r| r.get(0)).unwrap();
        let stored_keys: BTreeSet<String> = match stored {
            Some(s) => json::parse(&s).unwrap().as_object().unwrap().keys().cloned().collect(),
            None => BTreeSet::new(),
        };
        assert_eq!(stored_keys, allowed.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>(), "{kind:?}: 저장된 키 집합");

        // 표 밖 키 (다른 kind 의 키 + 임의 키)
        let foreign: Vec<&str> = all_keys.iter().copied().chain(extras).filter(|k| !allowed.contains(k)).collect();
        assert!(!foreign.is_empty());
        for k in foreign {
            // 단독
            let r = event_log::write(db.conn(), &base_record(kind, ts).detail(k, 1i64));
            assert!(matches!(&r, Err(EventLogError::DetailKeyNotAllowed(x)) if x == k), "{kind:?}: 표 밖 키 {k:?} 는 거부돼야 함, 결과 {r:?}");
            // 허용 키와 섞임 (허용 키가 있는 kind)
            if let Some(ok_key) = allowed.iter().next() {
                let r = event_log::write(db.conn(), &base_record(kind, ts).detail(ok_key, 1i64).detail(k, 1i64));
                assert!(matches!(&r, Err(EventLogError::DetailKeyNotAllowed(_))), "{kind:?}: 허용 키 + 표 밖 키 {k:?} 는 통째로 거부돼야 함, 결과 {r:?}");
            }
        }
        assert_eq!(event_rows(&db), expected_rows, "{kind:?}: 거부된 시도가 행을 남겼다");
    }
    assert_eq!(expected_rows, EventKind::ALL.len() as i64);
}

// ───────────────────────── (d) 음성 대조군 ─────────────────────────

/// 표에 없는 kind 를 쓰는 소스 조각을 넣으면 소스 스캔이 위반을 잡는다. 정상 조각은 통과한다.
#[test]
fn ac48_negative_control_source_scan_catches_out_of_table_kind_writers() {
    let variants = variant_set();

    // 양성 대조: 정상 조각은 위반 0건
    let clean = r#"
        // INSERT INTO event_log 는 주석이라 무시
        let rec = EventRecord::new(
            EventKind::DiagExport,
            Level::Info, Actor::User, 1);
        let _ = conn.execute("SELECT count(*) FROM event_log", []);
        let _ = conn.execute("DELETE FROM event_log WHERE ts_ms < ?1", [1]);
    "#;
    let (calls, v) = scan_source(clean, false, &variants);
    assert_eq!((calls, v.len()), (1, 0), "정상 조각이 위반으로 잡힘: {v:?}");

    // 음성 대조: 표에 없는 kind 를 쓰는 코드 → 위반
    let bad: &[(&str, &str)] = &[
        ("raw INSERT (표 밖 kind 리터럴)", r#"conn.execute("INSERT INTO event_log (ts_ms, level, kind, actor) VALUES (1, 'info', 'made_up_kind', 'system')", [])?;"#),
        ("raw INSERT OR IGNORE", r#"conn.execute("INSERT OR IGNORE INTO event_log(ts_ms,level,kind,actor) VALUES (1,'info','made_up_kind','user')", [])?;"#),
        ("raw INSERT — 줄 이어쓰기·대소문자·따옴표", "conn.execute(\"Insert Into \\\n        \\\"Event_Log\\\" (kind) VALUES ('made_up_kind')\", [])?;"),
        ("raw INSERT — main. 접두", r#"conn.execute("INSERT INTO main.event_log (kind) VALUES ('x')", [])?;"#),
        ("raw REPLACE INTO", r#"conn.execute("REPLACE INTO event_log (id, kind) VALUES (1, 'x')", [])?;"#),
        ("raw UPDATE 로 kind 바꿔치기", r#"conn.execute("UPDATE event_log SET kind='made_up_kind'", [])?;"#),
        ("표 이름을 변수로 받는 INSERT", r#"conn.execute(&format!("INSERT INTO {table} (kind) VALUES ('x')"), [])?;"#),
        ("EventRecord::new 에 문자열 kind", r#"let rec = EventRecord::new("made_up_kind", Level::Info, Actor::User, 0);"#),
        ("EventRecord::new 에 변수 kind", "let rec = EventRecord::new(kind_from_input, Level::Info, Actor::User, 0);"),
        ("EventRecord::new 에 모르는 변형", "let rec = EventRecord::new(EventKind::MadeUpKind, Level::Info, Actor::User, 0);"),
    ];
    for (why, frag) in bad {
        let (_, v) = scan_source(frag, false, &variants);
        assert!(!v.is_empty(), "음성 대조 실패 — 소스 스캔이 못 잡음: {why}");
    }
    // 지정된 쓰기 지점 예외는 그 파일 라벨에만 준다(예외 자체가 우회가 되지 않음을 확인)
    let (_, v) = scan_source(bad[0].1, true, &variants);
    assert!(v.is_empty(), "쓰기 지점 예외 플래그가 raw 쓰기 검사를 끈다");
}

/// 표에 없는 kind 를 `kinds.rs` 에 넣거나(코드만) 표에서 행을 빼면(문서만) 어휘 대조가 실패한다. 키도 마찬가지.
#[test]
fn ac48_negative_control_vocab_and_key_diff_catch_drift() {
    let Some(d) = doc() else { return };
    let real = kinds_rs();
    let table = doc_kind_set(&d);
    let code_of = |src: &str| -> BTreeSet<String> { parse_kinds_source(src).spec_literals.values().cloned().collect() };

    // 양성: 실제 소스·표는 차이 0
    assert_eq!(vocab_diff(&code_of(&real), &table), (vec![], vec![]));

    // 음성 1: 코드에 표에 없는 kind 를 쓰는 소스 (기존 kind 문자열을 바꿔치기)
    let renamed = real.replace("\"diag_export\"", "\"made_up_kind\"");
    assert_ne!(renamed, real);
    let (only_code, only_doc) = vocab_diff(&code_of(&renamed), &table);
    assert_eq!((only_code, only_doc), (vec!["made_up_kind".to_owned()], vec!["diag_export".to_owned()]));

    // 음성 2: 변형을 하나 더 넣었지만 ALL 에서 빠뜨린 소스 → enum/ALL 불일치가 보인다
    // (enum 의 마지막 변형 — R13-T-A2a 가 `UiThemeChanged` 를 더해 그것이 끝이다)
    let extra_variant = real.replacen("    UiThemeChanged,\n}", "    UiThemeChanged,\n    MadeUpKind,\n}", 1);
    assert_ne!(extra_variant, real);
    let ks = parse_kinds_source(&extra_variant);
    let enum_set: BTreeSet<&String> = ks.variants.iter().collect();
    let all_set: BTreeSet<&String> = ks.all.iter().collect();
    assert_ne!(enum_set, all_set, "ALL 누락을 대조가 못 잡음");

    // 음성 3: 표에서 kind 행을 빼면(문서만 줄어듦) 코드에만 있는 kind 가 드러난다
    let doc_without_row: String = d.lines().filter(|l| !l.starts_with("| `diag_export` |")).collect::<Vec<_>>().join("\n");
    assert_ne!(doc_without_row.len(), d.len(), "03 표의 diag_export 행을 못 찾음");
    let (only_code, _) = vocab_diff(&code_of(&real), &doc_kind_set(&doc_without_row));
    assert_eq!(only_code, vec!["diag_export".to_owned()]);

    // 음성 4: 허용 키 — 표 칸에서 키를 빼거나 더하면 양방향 대조가 잡는다
    let row = event_table_rows(&d).into_iter().find(|r| r[0].contains("`first_run`")).unwrap();
    let code: BTreeSet<String> = EventKind::FirstRun.spec().detail_keys.iter().map(|s| (*s).to_owned()).collect();
    assert_eq!(doc_detail_keys(&row[3]), code, "양성: first_run 키");
    let (only_code, only_doc) = vocab_diff(&code, &doc_detail_keys(&row[3].replace("`os_build`", "`other_key`")));
    assert_eq!((only_code, only_doc), (vec!["os_build".to_owned()], vec!["other_key".to_owned()]));
    // 괄호 속 값·`;` 뒤 설명은 키로 세지 않는다
    let mode = event_table_rows(&d).into_iter().find(|r| r[0].contains("`mode_event`")).unwrap();
    let keys = doc_detail_keys(&mode[3]);
    assert!(keys.contains("protected_skipped") && !keys.contains("applied") && !keys.contains("run_id"), "{keys:?}");
}
