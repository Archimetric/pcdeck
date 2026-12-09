//! 병합·원복의 **순수 계산**(파일 입출력 없음) — 바이트를 받아 새 바이트·되돌림 층·검증 결과를 낸다.
//! 쓰기·재검증·즉시 복구는 [`super::service`] 가 한다.
//!
//! ## 원복 두 갈래 (D-5, S-9 결론)
//! 1. **바이트 동일** — 지금 파일의 해시가 병합 직후 해시(H1)와 같으면, 되돌림 기록의 층을 거꾸로 적용한다. 결과 해시가
//!    원본 해시(H0)와 같아야 쓴다. 숫자 표기·공백·BOM·CRLF 까지 원본과 같다(재직렬화가 없으므로 S-9 v12 의 한계도 없음).
//! 2. **내용 동치** — 그사이 사용자·다른 도구가 파일을 고쳤으면(해시 ≠ H1, 또는 기록 없음) 지금 원문에서 우리 핸들러만 빼고
//!    그 때문에 비게 된 묶음·이벤트·`hooks` 만 정리한다. 확인 = "우리 것 외 내용 동치"([`ident::canonical`]) — 사용자
//!    수정은 보존되고, 바이트 동일은 약속하지 않는다(우리 조각 주변 공백만 다를 수 있음).

use super::doc::{self, Doc, DocRefusal};
use super::edit::{self, Edit, EditError, PlanRefusal};
use super::ident::{self, HookPlan, Who};

/// 원본이 없을 때(설정 파일 없음) 먼저 만드는 뼈대. 원복해도 이 뼈대가 남는다(삭제 기능 없음 — 제품 원칙).
pub const SKELETON: &str = "{}\n";

/// 계산이 멈춘 이유.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineError {
    Doc(DocRefusal),
    Plan(PlanRefusal),
    Edit(EditError),
    /// 새 글이 검사(구문·우리 조각·내용 동치)를 통과하지 못함 — 쓰지 않는다. 사유 코드.
    Verify(&'static str),
}

impl From<DocRefusal> for EngineError {
    fn from(e: DocRefusal) -> Self {
        EngineError::Doc(e)
    }
}

/// 병합 계산 결과.
#[derive(Clone, Debug, PartialEq)]
pub struct InstallCalc {
    /// 원본(없었으면 뼈대) 바이트
    pub base: Vec<u8>,
    pub base_absent: bool,
    pub new: Vec<u8>,
    /// 적용 순서대로의 편집 층(층마다 그 직전 글의 좌표)
    pub layers: Vec<Vec<Edit>>,
    pub added: Vec<&'static str>,
    pub already: Vec<&'static str>,
    pub legacy_removed: usize,
}

impl InstallCalc {
    pub fn changes(&self) -> bool {
        self.new != self.base
    }
}

fn pick_for(exe: &str, with_legacy: bool) -> impl Fn(&str) -> bool + '_ {
    move |c: &str| match ident::classify_command(c, exe) {
        Who::Ours => true,
        Who::Legacy => with_legacy,
        Who::Other => false,
    }
}

fn value_pick(exe: &str, with_legacy: bool) -> impl Fn(&crate::json::Value) -> bool + '_ {
    move |h| match ident::classify_handler(h, exe) {
        Who::Ours => true,
        Who::Legacy => with_legacy,
        Who::Other => false,
    }
}

/// 병합. `current` = 지금 파일 바이트(`None` = 파일 없음).
pub fn install(current: Option<&[u8]>, exe: &str, plan: &HookPlan, remove_legacy: bool) -> Result<InstallCalc, EngineError> {
    let base_absent = current.is_none();
    let base: Vec<u8> = current.map_or_else(|| SKELETON.as_bytes().to_vec(), <[u8]>::to_vec);
    let doc0 = Doc::load(&base)?;
    let mut layers = Vec::new();
    let mut legacy_removed = 0;
    let mut doc1 = doc0.clone();
    if remove_legacy {
        let pick = |c: &str| ident::classify_command(c, exe) == Who::Legacy;
        let rp = edit::plan_remove(&doc0.text, &doc0.root, &pick).ok_or(EngineError::Plan(PlanRefusal::Internal))?;
        if !rp.edits.is_empty() {
            let t1 = edit::apply(&doc0.text, &rp.edits).map_err(EngineError::Edit)?;
            doc1 = Doc::load(&doc0.bytes_of(&t1)).map_err(|_| EngineError::Verify("legacy_removal_broke_json"))?;
            legacy_removed = rp.removed;
            layers.push(rp.edits);
        }
    }
    let ip = edit::plan_install(&doc1.text, &doc1.root, &doc1.style, exe, plan).map_err(EngineError::Plan)?;
    let text2 = if ip.edits.is_empty() {
        doc1.text.clone()
    } else {
        let t = edit::apply(&doc1.text, &ip.edits).map_err(EngineError::Edit)?;
        layers.push(ip.edits);
        t
    };
    let new = doc0.bytes_of(&text2);
    verify_install(&base, &new, exe, plan, remove_legacy)?;
    Ok(InstallCalc { base, base_absent, new, layers, added: ip.added, already: ip.already, legacy_removed })
}

/// 병합 결과 검사: 구문 OK · 계획 이벤트마다 우리 핸들러 정확히 1개(이미 있던 중복은 그대로 둠 — 그 경우 ≥1) ·
/// 우리 것(과 지운 이전 위치 항목) 외 내용 동치 · 우리 조각에 `onFailure` 없음.
pub fn verify_install(base: &[u8], new: &[u8], exe: &str, plan: &HookPlan, removed_legacy: bool) -> Result<(), EngineError> {
    let d0 = Doc::load(base)?;
    let d1 = Doc::load(new).map_err(|_| EngineError::Verify("new_not_json"))?;
    for p in &plan.events {
        let before = ident::count_ours(&d0.value, exe, p.event.as_str());
        let after = ident::count_ours(&d1.value, exe, p.event.as_str());
        if after == 0 || (before == 0 && after != 1) || (before > 0 && after != before) {
            return Err(EngineError::Verify("ours_count"));
        }
    }
    let pick = value_pick(exe, removed_legacy);
    if ident::canonical(&d0.value, &pick) != ident::canonical(&d1.value, &pick) {
        return Err(EngineError::Verify("content_changed"));
    }
    if !removed_legacy && doc::count_where(&d0.value, exe, &|w| w == Who::Legacy) != doc::count_where(&d1.value, exe, &|w| w == Who::Legacy) {
        return Err(EngineError::Verify("legacy_changed"));
    }
    if handlers_with_on_failure(&d1.value, exe) > 0 {
        return Err(EngineError::Verify("on_failure_present"));
    }
    Ok(())
}

/// 우리 핸들러 중 `onFailure` 키가 있는 것의 수(언제나 0 이어야 — A-8).
pub fn handlers_with_on_failure(v: &crate::json::Value, exe: &str) -> usize {
    let Some(hooks) = v.get("hooks").and_then(crate::json::Value::as_object) else { return 0 };
    hooks
        .values()
        .filter_map(crate::json::Value::as_array)
        .flatten()
        .filter_map(|g| g.get("hooks").and_then(crate::json::Value::as_array))
        .flatten()
        .filter(|h| ident::classify_handler(h, exe) == Who::Ours && h.get("onFailure").is_some())
        .count()
}

/// 원복 계산 결과.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoveCalc {
    pub new: Vec<u8>,
    pub layers: Vec<Vec<Edit>>,
    pub branch: RemoveBranch,
    pub removed_handlers: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoveBranch {
    /// 병합 직후 그대로 — 기록으로 되돌려 원본과 바이트 동일
    ByteIdentical,
    /// 그사이 바뀜 — 우리 것만 빼고 내용 동치
    ContentEquivalent,
    /// 우리 것이 없음 — 쓰지 않음
    NothingToRemove,
}

impl RemoveBranch {
    pub fn as_str(self) -> &'static str {
        match self {
            RemoveBranch::ByteIdentical => "byte_identical",
            RemoveBranch::ContentEquivalent => "content_equivalent",
            RemoveBranch::NothingToRemove => "nothing_to_remove",
        }
    }
}

/// 되돌림 기록에서 꺼낸 바이트 동일 원복 재료.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ByteUndo<'a> {
    pub h0: &'a str,
    pub layers: &'a [Vec<Edit>],
}

/// 원복. `undo` = 지금 파일 해시가 기록의 H1 과 같을 때만 `Some`(부르는 쪽이 대조). `sha` = 해시 함수.
pub fn remove(
    current: &[u8],
    exe: &str,
    undo: Option<ByteUndo<'_>>,
    remove_legacy: bool,
    sha: &dyn Fn(&[u8]) -> Option<String>,
) -> Result<RemoveCalc, EngineError> {
    let doc = Doc::load(current)?;
    if let Some(u) = undo
        && let Some(calc) = byte_path(&doc, exe, u, remove_legacy, sha)
    {
        return Ok(calc);
    }
    let pick = pick_for(exe, remove_legacy);
    let rp = edit::plan_remove(&doc.text, &doc.root, &pick).ok_or(EngineError::Plan(PlanRefusal::Internal))?;
    if rp.removed == 0 {
        return Ok(RemoveCalc { new: current.to_vec(), layers: Vec::new(), branch: RemoveBranch::NothingToRemove, removed_handlers: 0 });
    }
    let text = edit::apply(&doc.text, &rp.edits).map_err(EngineError::Edit)?;
    let new = doc.bytes_of(&text);
    verify_remove(current, &new, exe, remove_legacy)?;
    Ok(RemoveCalc { new, layers: vec![rp.edits], branch: RemoveBranch::ContentEquivalent, removed_handlers: rp.removed })
}

fn byte_path(doc: &Doc, exe: &str, u: ByteUndo<'_>, remove_legacy: bool, sha: &dyn Fn(&[u8]) -> Option<String>) -> Option<RemoveCalc> {
    let mut text = doc.text.clone();
    for layer in u.layers.iter().rev() {
        text = edit::apply(&text, &edit::invert(layer)).ok()?;
    }
    let new = doc.bytes_of(&text);
    if sha(&new)?.as_str() != u.h0 {
        return None;
    }
    // 원본이 이전 위치 항목을 갖고 있었고 사용자가 그것도 지우라고 했다면 바이트 동일 갈래는 맞지 않는다.
    let back = Doc::load(&new).ok()?;
    if remove_legacy && doc::count_where(&back.value, exe, &|w| w == Who::Legacy) > 0 {
        return None;
    }
    let removed = doc::count_where(&doc.value, exe, &|w| w == Who::Ours);
    Some(RemoveCalc { new, layers: u.layers.iter().rev().map(|l| edit::invert(l)).collect(), branch: RemoveBranch::ByteIdentical, removed_handlers: removed })
}

/// 내용 동치 원복 검사: 구문 OK · 우리 핸들러 0 · 우리 것 외 내용 동치.
pub fn verify_remove(current: &[u8], new: &[u8], exe: &str, removed_legacy: bool) -> Result<(), EngineError> {
    let d0 = Doc::load(current)?;
    let d1 = Doc::load(new).map_err(|_| EngineError::Verify("new_not_json"))?;
    let who = |w: Who| w == Who::Ours || (removed_legacy && w == Who::Legacy);
    if doc::count_where(&d1.value, exe, &who) != 0 {
        return Err(EngineError::Verify("ours_left"));
    }
    let pick = value_pick(exe, removed_legacy);
    if ident::canonical(&d0.value, &pick) != ident::canonical(&d1.value, &pick) {
        return Err(EngineError::Verify("content_changed"));
    }
    Ok(())
}

/// 미리보기 차이 한 덩어리 — 우리 조각(넣는 글·빼는 글)만. 사용자 파일의 다른 줄은 싣지 않는다(설정 `env` 에 비밀이
/// 있을 수 있음 — 개발 규칙 §16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    /// `"add"` / `"del"`
    pub op: &'static str,
    /// 1부터. add = 바뀐 뒤 글의 줄, del = 바뀌기 전 글의 줄
    pub line: usize,
    pub text: String,
}

/// 층별 편집 → 차이 덩어리. `base_text` = 첫 층의 원문(BOM 뗀 것).
pub fn hunks(base_text: &str, layers: &[Vec<Edit>]) -> Vec<Hunk> {
    let mut out = Vec::new();
    let mut text = base_text.to_owned();
    for layer in layers {
        let Ok(after) = edit::apply(&text, layer) else { break };
        let mut delta: isize = 0;
        for e in layer {
            let line_at = |t: &str, pos: usize| 1 + t.get(..pos).map_or(0, |s| s.matches('\n').count());
            if !e.removed.is_empty() {
                out.push(Hunk { op: "del", line: line_at(&text, e.at), text: e.removed.clone() });
            }
            let new_at = (e.at as isize + delta).max(0) as usize;
            if !e.inserted.is_empty() {
                out.push(Hunk { op: "add", line: line_at(&after, new_at), text: e.inserted.clone() });
            }
            delta += e.inserted.len() as isize - e.removed.len() as isize;
        }
        text = after;
    }
    out
}
