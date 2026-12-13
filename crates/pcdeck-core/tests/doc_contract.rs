//! 03-features.md(기획 SSOT)와 코드의 계약 대조 — 문서를 **읽기만** 한다.
//!
//! - DDL: 코드의 CREATE 문이 03 §4.3 원문과 글자 단위로 같은가
//! - event_log.kind: 03 §4.5 표의 kind·level·actor·detail 키와 같은가 (AC-48 의 소스 쪽)
//! - 에러 코드: 03 §5.1 표와 같은가
//! - 설정: 03 §4.6 표의 키·기본값·소비 모듈과 같은가 (IF-08 #5 정적 검사)

use pcdeck_core::db::schema::{DEVICES_V1_TO_V6_LINES, R1_TABLES, R2_TABLES, R2B_TABLES, R3_TABLES, R4_TABLES, R5_TABLES, R9_REDEFINED_TABLES, R9_TABLES};
use pcdeck_core::error::ErrorCode;
use pcdeck_core::event_log::{Actor, EventKind, Level};
use pcdeck_core::settings::defs::{
    CONSUMER_BAR, CONSUMER_CALENDAR, CONSUMER_CLAUDE, CONSUMER_COLLECTOR, CONSUMER_MODE_ENGINE, CONSUMER_NETWORK_GATE, CONSUMER_PEERS,
    CONSUMER_I18N, CONSUMER_STORAGE, CONSUMER_THEME, CONSUMER_UPDATE, CONSUMER_WINSET, CONSUMERS, DEFS,
};
use std::collections::BTreeSet;

#[path = "common/design_docs.rs"]
mod design_docs;

/// 공개 소스 트리(내부 설계 문서 폴더 없음)에서는 `None` — 시험이 건너뛴다(`common/design_docs.rs`).
fn doc() -> Option<String> {
    design_docs::read("docs/plan/03-features.md")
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

/// 테이블마다 **가장 새 정의**(뒤 버전 상수가 앞 버전 상수를 덮는다 — R5 의 `devices`)를 03 원문과 대조한다.
#[test]
fn ddl_matches_03_verbatim() {
    let Some(d) = doc() else { return };
    let sql = section(&d, "### 4.3 DDL", "### 4.4");
    let all: Vec<&(&str, &[&str])> =
        R1_TABLES.iter().chain(R2_TABLES.iter()).chain(R2B_TABLES.iter()).chain(R3_TABLES.iter()).chain(R4_TABLES.iter()).chain(R5_TABLES.iter()).chain(R9_REDEFINED_TABLES.iter()).chain(R9_TABLES.iter()).collect();
    let latest: Vec<&(&str, &[&str])> =
        all.iter().enumerate().filter(|(i, (t, _))| !all[i + 1..].iter().any(|(u, _)| u == t)).map(|(_, e)| *e).collect();
    assert_eq!(latest.len(), all.len() - 3, "다시 정의한 테이블은 devices(R5)·cleanup_rules·cleanup_items(R9) 셋");
    for (table, statements) in latest {
        let head = format!("CREATE TABLE {table} (");
        let start = sql.find(&head).unwrap_or_else(|| panic!("03 에 {table} 없음"));
        let end = start + sql[start..].find("\n);").unwrap() + 3;
        assert_eq!(statements[0], &sql[start..end], "{table} 의 CREATE TABLE 이 03 원문과 다름");
        for idx in &statements[1..] {
            assert!(sql.contains(idx), "{table} 인덱스가 03 에 없음: {idx}");
        }
        let doc_indexes = sql
            .lines()
            .filter(|l| l.contains("INDEX") && l.contains(&format!(" ON {table}(")))
            .count();
        assert_eq!(doc_indexes, statements.len() - 1, "{table} 인덱스 수가 03 과 다름");
    }
}

/// R5-T4: v1 `devices`(R1_TABLES — 배포된 옛 원문, 고치지 않음)와 03 의 현재 `devices` 의 차이가 03 정정 P-9·P-16·P-21·P-27
/// 다섯 줄뿐이다. v1 원문에 이 치환을 하면 03 원문(= R5_TABLES)과 글자 단위로 같아야 하고, 치환마다 정확히 한 번 맞아야 한다.
#[test]
fn devices_v1_to_v6_diff_is_exactly_p9_p16_p21_p27() {
    let v1 = R1_TABLES.iter().find(|(t, _)| *t == "devices").unwrap().1;
    let v6 = R5_TABLES.iter().find(|(t, _)| *t == "devices").unwrap().1;
    let mut text = v1[0].to_owned();
    for (old, new) in DEVICES_V1_TO_V6_LINES {
        assert_eq!(text.matches(&format!("{old}\n")).count(), 1, "v1 에 정확히 한 번: {old}");
        text = text.replacen(&format!("{old}\n"), &format!("{new}\n"), 1);
    }
    assert_eq!(text, v6[0], "v1 → v6 차이가 정정 목록 밖에도 있다");
    assert_eq!(&v1[1..], &v6[1..], "devices 색인은 그대로");
    let Some(d) = doc() else { return };
    assert!(section(&d, "### 4.3 DDL", "### 4.4").contains(v6[0]));
}

/// R5-T4: `peers::types` 의 열거형 값이 03 §4.3 CHECK 값과 순서까지 같다(코드가 CHECK 밖 값을 쓸 길이 없음).
#[test]
fn peer_enums_match_03_check_values() {
    use pcdeck_core::peers::types::{PairingResult, PairingRole, PermLevel, Transport, TrustState};
    let Some(d) = doc() else { return };
    let sql = section(&d, "### 4.3 DDL", "### 4.4");
    let check_of = |table: &str, col: &str| -> Vec<String> {
        let start = sql.find(&format!("CREATE TABLE {table} (")).unwrap();
        let body = &sql[start..start + sql[start..].find("\n);").unwrap()];
        let line = body.lines().find(|l| l.trim_start().starts_with(&format!("{col} "))).unwrap();
        let inside = &line[line.find(" IN (").unwrap() + 5..];
        let inside = &inside[..inside.find(')').unwrap()];
        inside.split(',').map(|v| v.trim().trim_matches('\'').to_owned()).collect()
    };
    let names = |v: Vec<&str>| v.into_iter().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(check_of("devices", "trust_state"), names(TrustState::ALL.iter().map(|s| s.as_str()).collect()));
    let perms = names(PermLevel::ALL.iter().map(|s| s.as_str()).collect());
    assert_eq!(check_of("devices", "perm_peer_to_me"), perms);
    assert_eq!(check_of("devices", "perm_me_to_peer"), perms);
    assert_eq!(check_of("devices", "transport"), names(Transport::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("pairing_attempts", "role"), names(PairingRole::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("pairing_attempts", "result"), names(PairingResult::ALL.iter().map(|s| s.as_str()).collect()));
    // 03 §4.5 peer_event 의 event 값 = 코드가 쓰는 값
    let rows = table_rows(section(&d, "### 4.5 `event_log.kind`", "### 4.6"));
    let row = rows.iter().find(|r| r[0].contains("`peer_event`")).unwrap();
    for v in pcdeck_core::peers::types::PeerEventName::ALL {
        assert!(row[3].contains(&format!("`{}`", v.as_str())), "peer_event event={} 가 03 표에 없음", v.as_str());
    }
    let rej = rows.iter().find(|r| r[0].contains("`peer_rejected`")).unwrap();
    for v in pcdeck_core::peers::types::RejectReason::ALL {
        assert!(rej[3].contains(&format!("`{}`", v.as_str())), "peer_rejected reason={} 가 03 표에 없음", v.as_str());
    }
}

fn level_name(l: Level) -> &'static str {
    l.as_str()
}

fn actor_name(a: Actor) -> &'static str {
    a.as_str()
}

#[test]
fn event_kinds_match_03_table() {
    let Some(d) = doc() else { return };
    let rows = table_rows(section(&d, "### 4.5 `event_log.kind`", "### 4.6"));
    let mut doc_kinds = BTreeSet::new();
    for row in &rows {
        let kind_name = backticks(&row[0]).into_iter().next().unwrap();
        doc_kinds.insert(kind_name.clone());
        let kind = EventKind::parse(&kind_name).unwrap_or_else(|| panic!("코드에 kind {kind_name} 없음"));
        let spec = kind.spec();
        let levels: BTreeSet<&str> = row[1].split('·').map(str::trim).collect();
        let actors: BTreeSet<&str> = row[2].split('·').map(str::trim).collect();
        assert_eq!(levels, spec.levels.iter().map(|l| level_name(*l)).collect(), "{kind_name} level");
        assert_eq!(actors, spec.actors.iter().map(|a| actor_name(*a)).collect(), "{kind_name} actor");
        let doc_tokens: BTreeSet<String> = backticks(&row[3]).into_iter().collect();
        for key in spec.detail_keys {
            assert!(doc_tokens.contains(*key), "{kind_name} detail 키 {key} 가 03 표에 없음");
        }
    }
    let code_kinds: BTreeSet<String> = EventKind::ALL.iter().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(doc_kinds, code_kinds, "kind 어휘 집합이 03 §4.5 와 다름");
    assert_eq!(code_kinds.len(), 35, "R9-T1 이 v1.2 kind 6종, R13-T-A2a 가 `ui_theme_changed` 를 더했다(03 §4.5 `[v1.2]` 행)");
}

#[test]
fn error_codes_match_03_table() {
    let Some(d) = doc() else { return };
    let rows = table_rows(section(&d, "### 5.1 공통 에러 코드", "### 5.2"));
    // 첫 칸의 백틱 값 중 대문자·밑줄로만 된 것이 코드다(`[v1.1-②]` 같은 개정 표시는 뺀다)
    let doc_codes: BTreeSet<String> = rows
        .iter()
        .flat_map(|r| backticks(&r[0]))
        .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_uppercase() || b == b'_'))
        .collect();
    let code_codes: BTreeSet<String> = ErrorCode::ALL.iter().map(|c| c.as_str().to_owned()).collect();
    assert_eq!(doc_codes, code_codes);
    for c in ErrorCode::ALL {
        assert_eq!(ErrorCode::parse(c.as_str()), Some(c));
    }
}

#[test]
fn settings_match_03_table() {
    // R5-T5: `peer_port` — 03 §4.6 에 행이 생겨 아래 일반 경로(기본값 첫 백틱 값·소비 모듈 "내 기기 수신기")로 대조한다. 행이
    // 빠지면 일반 경로가 "03 §4.6 에 peer_port 없음" 으로 실패한다. 추가로: 설정 기본값 = 수신기 코드 기본 번호, 범위 = D-1.2.
    // (문서 없이도 되는 검사라 문서가 없는 트리에서도 먼저 돈다.)
    {
        use pcdeck_core::peers::types::{PEER_PORT_KEY, PEER_PORT_MAX, PEER_PORT_MIN};
        let def = DEFS.iter().find(|d| d.key == PEER_PORT_KEY).expect("peer_port 정의");
        assert_eq!(def.default, pcdeck_core::peers::net::DEFAULT_PEER_PORT.to_string(), "설정 기본값 = 수신기 기본 번호");
        assert_eq!((PEER_PORT_MIN, PEER_PORT_MAX), (1024, 49151));
    }
    // R5-T6b: `peer_lan_listen` — 03 §4.6 행(기본 `0`, "내 기기 수신기")은 아래 일반 경로로 대조한다. 추가로: 기본값 = 사양 §4.6
    // 제품 결정 "LAN 받기 = 기본 끔" = 코어 상수(수신기가 행이 없을 때 쓰는 값), 사용자가 바꿀 수 있는 키, 0·1 만.
    {
        use pcdeck_core::peers::types::{PEER_LAN_LISTEN_DEFAULT, PEER_LAN_LISTEN_KEY};
        let def = DEFS.iter().find(|d| d.key == PEER_LAN_LISTEN_KEY).expect("peer_lan_listen 정의");
        assert_eq!((def.default, PEER_LAN_LISTEN_DEFAULT), ("0", "0"), "기본 끔");
        assert_eq!(def.consumer, CONSUMER_PEERS);
        assert!(def.user_settable);
        assert!((def.validate)("0").is_ok() && (def.validate)("1").is_ok() && (def.validate)("on").is_err());
    }
    let Some(d) = doc() else { return };
    let rows = table_rows(section(&d, "### 4.6 설정 키 목록", "## 5."));
    let consumer_ko = |c: &str| match c {
        x if x == CONSUMER_BAR => "막대 창",
        x if x == CONSUMER_COLLECTOR => "자원 수집기",
        x if x == CONSUMER_NETWORK_GATE => "외부 통신 게이트",
        x if x == CONSUMER_MODE_ENGINE => "작업 모드 엔진",
        x if x == CONSUMER_STORAGE => "저장공간 엔진",
        x if x == CONSUMER_CLAUDE => "Claude 상태 칩",
        x if x == CONSUMER_PEERS => "내 기기 수신기",
        x if x == CONSUMER_CALENDAR => "구글 캘린더 읽기", // R7 S4
        x if x == CONSUMER_UPDATE => "업데이트 확인",     // R6 S4
        x if x == CONSUMER_I18N => "문구 표",             // R9-T2
        x if x == CONSUMER_THEME => "테마 표(막대·덱·대시보드)", // R13-T-A2a
        x if x == CONSUMER_WINSET => "Windows 설정 엔진(되돌려짐 점검)", // R13 T-C
        _ => panic!("모르는 소비 모듈"),
    };
    // R4-T1: Claude 칩 키 6개 — 2026-11-15 CTO 가 03 §4.6 에 행을 넣었다(아래 일반 경로로 대조). 행이 빠지면 D-9 대조로 떨어진다.
    // 그때까지 이름·기본값의 근거는 MASTERPLAN-R4 D-9 의 "`키`(기본값" 표기 — 그 글자와 대조한다.
    let plan_r4 = design_docs::read("docs/r4/MASTERPLAN-R4.md").expect("docs/plan 이 있으면 MASTERPLAN-R4.md 도 읽혀야 함");
    let d9 = section(&plan_r4, "**D-9 DB·설정 키·마이그레이션.**", "**D-10");
    for def in DEFS {
        if def.key.starts_with("claude_") && !rows.iter().any(|r| backticks(&r[0]).first().map(String::as_str) == Some(def.key)) {
            assert!(d9.contains(&format!("`{}`({}", def.key, def.default)), "{} 의 이름·기본값이 MASTERPLAN-R4 D-9 와 다름", def.key);
            assert_eq!(def.consumer, CONSUMER_CLAUDE, "{} 소비 모듈", def.key);
            assert!(CONSUMERS.contains(&def.consumer));
            continue;
        }
        let row = rows
            .iter()
            .find(|r| backticks(&r[0]).first().map(String::as_str) == Some(def.key))
            .unwrap_or_else(|| panic!("03 §4.6 에 {} 없음", def.key));
        // 기본값: 첫 백틱 값, 없으면 앞의 숫자
        let doc_default = backticks(&row[1])
            .into_iter()
            .next()
            .unwrap_or_else(|| row[1].split_whitespace().next().unwrap_or("").to_owned());
        if def.key == "presentation_apps" {
            // 03 §4.6 은 2026-11-06 CTO 정정으로 "`[]`(빈 JSON 배열 …)" 이라고 적는다.
            assert_eq!(doc_default, "[]", "presentation_apps 기본값 = 빈 JSON 배열");
            assert_eq!(def.default, "[]");
        } else if def.key == "quarantine_root" {
            // 03 §4.6 은 기본값 칸에 "결재 F-D5" 라고만 적는다(값이 아니라 결재 참조). F-D5 = 사용자가 확인한 다른 고정
            // 드라이브 → 고르기 전에는 값이 없다 = 빈 문자열(MASTERPLAN-R3 D-10 `needs_quarantine_root`). 03 정정 목록 대상.
            assert!(row[1].contains("F-D5"), "quarantine_root 기본값 칸 = 결재 F-D5");
            assert_eq!(def.default, "", "quarantine_root 기본 = 미설정");
        } else {
            assert_eq!(def.default, doc_default, "{} 기본값", def.key);
        }
        assert_eq!(row[2], consumer_ko(def.consumer), "{} 소비 모듈", def.key);
        assert!(CONSUMERS.contains(&def.consumer));
    }
}

/// R2: 모드 엔진 열거형의 값이 03 §4.3 DDL 의 CHECK 값과 같다(코드가 CHECK 밖 값을 쓸 길이 없음).
#[test]
fn mode_enums_match_03_check_values() {
    use pcdeck_core::modes::types::{ActionStatus, ActionType, ItemType, PresetKind, RestorePolicy, RunState, TriggerSource};
    let Some(d) = doc() else { return };
    let sql = section(&d, "### 4.3 DDL", "### 4.4");
    let check_of = |table: &str, col: &str| -> BTreeSet<String> {
        let start = sql.find(&format!("CREATE TABLE {table} (")).unwrap();
        let body = &sql[start..start + sql[start..].find("\n);").unwrap()];
        let line = body.lines().find(|l| l.trim_start().starts_with(&format!("{col} "))).unwrap();
        let inside = &line[line.find(" IN (").unwrap() + 5..];
        let inside = &inside[..inside.find(')').unwrap()];
        inside.split(',').map(|v| v.trim().trim_matches('\'').to_owned()).collect()
    };
    let names = |v: Vec<&str>| v.into_iter().map(str::to_owned).collect::<BTreeSet<_>>();
    assert_eq!(check_of("mode_runs", "state"), names(RunState::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("mode_runs", "trigger_source"), names(TriggerSource::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("mode_run_actions", "action_type"), names(ActionType::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("mode_run_actions", "status"), names(ActionStatus::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("mode_presets", "kind"), names(PresetKind::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("mode_preset_items", "item_type"), names(ItemType::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("mode_preset_items", "restore_policy"), names(RestorePolicy::ALL.iter().map(|s| s.as_str()).collect()));
}

/// R3-T0: 저장공간 열거형의 값이 03 §4.3 DDL 의 CHECK 값과 같다(MASTERPLAN-R3 D-1 `types.rs`).
#[test]
fn storage_enums_match_03_check_values() {
    use pcdeck_core::storage::types::{
        Category, CloudActionResult, CloudActionType, CloudTrust, ExecutedAction, HashKind, ItemResult, LedgerState,
        ProposedAction, RuleKind, ScanScope, ScanStatus,
    };
    let Some(d) = doc() else { return };
    let sql = section(&d, "### 4.3 DDL", "### 4.4");
    let check_of = |table: &str, col: &str| -> Vec<String> {
        let start = sql.find(&format!("CREATE TABLE {table} (")).unwrap();
        let body = &sql[start..start + sql[start..].find("\n);").unwrap()];
        let line = body.lines().find(|l| l.trim_start().starts_with(&format!("{col} "))).unwrap();
        let inside = &line[line.find(" IN (").unwrap() + 5..];
        let inside = &inside[..inside.find(')').unwrap()];
        inside.split(',').map(|v| v.trim().trim_matches('\'').to_owned()).collect()
    };
    // 순서까지 같다(ALL 은 03 CHECK 순서 그대로)
    let names = |v: Vec<&str>| v.into_iter().map(str::to_owned).collect::<Vec<_>>();
    let cats = names(Category::ALL.iter().map(|s| s.as_str()).collect());
    assert_eq!(check_of("cleanup_rules", "category"), cats);
    assert_eq!(check_of("cleanup_items", "category"), cats);
    assert_eq!(check_of("cleanup_rules", "kind"), names(RuleKind::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("cleanup_scans", "scope"), names(ScanScope::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("cleanup_scans", "status"), names(ScanStatus::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("cleanup_items", "proposed_action"), names(ProposedAction::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("cleanup_items", "executed_action"), names(ExecutedAction::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("cleanup_items", "result"), names(ItemResult::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("quarantine_ledger", "hash_kind"), names(HashKind::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("quarantine_ledger", "state"), names(LedgerState::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("cloud_roots", "trust_level"), names(CloudTrust::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("cloud_actions", "action_type"), names(CloudActionType::ALL.iter().map(|s| s.as_str()).collect()));
    assert_eq!(check_of("cloud_actions", "result"), names(CloudActionResult::ALL.iter().map(|s| s.as_str()).collect()));
    // 03 §4.4 상태 머신 글의 원장 상태 이름도 같은 어휘
    let sm = section(&d, "**quarantine_ledger.state**", "**devices.trust_state**");
    for s in LedgerState::ALL {
        assert!(sm.contains(&format!("`{}`", s.as_str())), "§4.4 에 {} 없음", s.as_str());
    }
}

/// R2: 엔진이 쓰는 `mode_event` 의 `event` 값이 03 §4.5 표에 있는 값이다.
#[test]
fn mode_event_values_are_in_03_table() {
    let Some(d) = doc() else { return };
    let rows = table_rows(section(&d, "### 4.5 `event_log.kind`", "### 4.6"));
    let row = rows.iter().find(|r| r[0].contains("`mode_event`")).unwrap();
    for v in ["applied", "reverted", "recovered", "revert_failed", "completed"] {
        assert!(row[3].contains(&format!("`{v}`")), "mode_event event={v} 가 03 표에 없음");
    }
    let cloud = rows.iter().find(|r| r[0].contains("`cloud_event`")).unwrap();
    for v in ["stop_client", "restart_client"] {
        assert!(cloud[3].contains(&format!("`{v}`")), "cloud_event event={v} 가 03 표에 없음");
    }
}
