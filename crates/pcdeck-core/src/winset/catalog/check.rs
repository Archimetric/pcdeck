//! 카탈로그 정적 검사 (IF-12 · AC-74 정적 절반 · AC-84). 엔진은 이 검사를 통과한 카탈로그로만 만들어진다.
//!
//! 검사 목록(위반마다 [`Issue`] 한 줄 — 첫 위반에서 멈추지 않고 전부 모은다):
//! - 키 형식 `[a-z0-9_.]`, 1~64 / 중복 키 / `compare_id` 형식(빈 값 또는 `A-01`·`AB-123` 꼴)
//! - `evidence_ref`: 제목·URL·확인일 비지 않음, URL 은 `https://` + `microsoft.com` 호스트, 확인일 `YYYY-MM-DD`
//! - 방향: 1개 이상, 이름 `[a-z0-9_]` 중복 없음. 위험이면 `warn_key` 필수 + 위험 사유 1개 이상, 위험이 아니면 사유·`warn_key` 없음.
//!   되돌릴 수 없음 ⇔ 사유 I, 되돌릴 수 없는 방향은 `revert` 없음, 되돌릴 수 있는 방향의 `revert` 는 있는 방향이고 그 방향은
//!   되돌릴 수 없는 방향이 아님. `warn_key` 는 `warn.<키>` 또는 `warn.<키>.<방향>` 이고 카탈로그 전체에서 겹치지 않음(공통 문구 재사용 0)
//! - 문구 키 형식 `[a-z0-9_.]`, 1~80
//! - 동작: [`actions`] 하위 모듈(사용자 몫 = HKCU 레지스트리·`user_api` 만, `user_api` 연산의 문서 범위 등)
//! - `read.applied_direction` 은 있는 방향 / 권장이면 `reason_key` 있음 / 숫자 값 범위(min ≤ max, step > 0)

mod actions;

use super::{Item, ValueSpec};
use crate::winset::types::Grade;
use actions::check_actions;
use std::collections::BTreeSet;

/// 위반 하나. `key` = 항목 키(형식이 틀린 키도 그대로), `what` = 위반 설명(고정 문자열).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub key: String,
    pub what: &'static str,
}

fn is_key_text(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
}

fn is_direction_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn is_compare_id(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    let Some((head, tail)) = s.split_once('-') else { return false };
    (1..=2).contains(&head.len())
        && head.bytes().all(|b| b.is_ascii_uppercase())
        && (2..=3).contains(&tail.len())
        && tail.bytes().all(|b| b.is_ascii_digit())
}

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

fn is_microsoft_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split('/').next().unwrap_or("");
    host == "microsoft.com" || host.ends_with(".microsoft.com")
}

/// 카탈로그 전체 검사. 위반이 없으면 빈 목록.
pub fn check_catalog(items: &[Item]) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut keys = BTreeSet::new();
    let mut warn_keys = BTreeSet::new();
    for item in items {
        let mut bad = |what: &'static str| issues.push(Issue { key: item.key.to_owned(), what });
        if !is_key_text(item.key, 64) {
            bad("key format violation ([a-z0-9_.], 1 to 64)");
        }
        if !keys.insert(item.key) {
            bad("duplicate key");
        }
        if !is_compare_id(item.compare_id) {
            bad("compare_id format violation");
        }
        let ev = &item.evidence_ref;
        if ev.title.trim().is_empty() || ev.url.trim().is_empty() || ev.checked.trim().is_empty() {
            bad("evidence_ref is empty");
        } else if !is_microsoft_url(ev.url) || !is_date(ev.checked) {
            bad("evidence_ref format violation (https Microsoft docs, YYYY-MM-DD)");
        }
        for k in [item.text.name_key, item.text.desc_key, item.text.revert_key].into_iter().chain(item.text.loss_key) {
            if !is_key_text(k, 80) {
                bad("text key format violation");
            }
        }
        for t in item.tags {
            if !is_key_text(t, 80) {
                bad("tag key format violation");
            }
        }
        if item.recommended.flag && !is_key_text(item.recommended.reason_key, 80) {
            bad("recommended item without reason_key");
        }
        if let ValueSpec::Number { min, max, step, .. } = item.value
            && (min > max || step <= 0)
        {
            bad("number value range violation");
        }
        check_directions(item, &mut warn_keys, &mut bad);
        check_actions(item, &mut bad);
        if item.direction(item.read.applied_direction).is_none() {
            bad("read.applied_direction is a missing direction");
        }
    }
    issues
}

fn check_directions<'a>(item: &'a Item, warn_keys: &mut BTreeSet<&'a str>, bad: &mut impl FnMut(&'static str)) {
    if item.directions.is_empty() {
        bad("no directions");
    }
    let mut names = BTreeSet::new();
    for d in item.directions {
        if !is_direction_name(d.name) || !names.insert(d.name) {
            bad("direction name format violation or duplicate");
        }
        match d.grade {
            Grade::Risk => {
                match d.warn_key {
                    None => bad("high-risk direction without warn_key"),
                    Some(w) => {
                        let own = w == format!("warn.{}", item.key) || w == format!("warn.{}.{}", item.key, d.name);
                        if !own || !is_key_text(w, 80) {
                            bad("warn_key must be warn.<key> or warn.<key>.<direction>");
                        }
                        if !warn_keys.insert(w) {
                            bad("warn_key reused (shared text not allowed)");
                        }
                    }
                }
                if d.risk_reasons.is_empty() {
                    bad("high-risk direction without a risk reason");
                }
            }
            Grade::Safe | Grade::Caution => {
                if !d.risk_reasons.is_empty() || d.warn_key.is_some() {
                    bad("risk reason or warn_key on a direction that is not high-risk");
                }
            }
        }
        if d.irreversible != d.risk_reasons.i {
            bad("irreversible flag and risk reason I disagree");
        }
        match (d.irreversible, d.revert) {
            (true, Some(_)) => bad("revert on an irreversible direction"),
            (false, None) => bad("reversible direction without revert"),
            (false, Some(r)) => match item.direction(r) {
                None => bad("revert points to a missing direction"),
                Some(rd) if rd.irreversible => bad("revert direction is irreversible"),
                Some(_) => {}
            },
            (true, None) => {}
        }
    }
}

