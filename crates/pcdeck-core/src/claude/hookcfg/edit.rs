//! 원문 조각 편집 — 바꿀 자리를 [`Edit`](위치·지운 글·넣은 글) 목록으로 계산하고, 원문에 그대로 적용한다.
//!
//! - **병합**([`plan_install`]): 기존 이벤트 배열 끝에 우리 묶음을 덧붙이고, 없는 이벤트는 `hooks` 객체 끝에, `hooks` 가
//!   없으면 루트 끝에 붙인다. 이미 우리 핸들러가 있는 이벤트는 건너뛴다(멱등, I-H3). 기존 묶음·키·순서·서식은 안 건드린다.
//! - **제거**([`plan_remove`]): 고른 핸들러만 빼고, **그 때문에 비게 된** 묶음·이벤트·`hooks` 키만 정리한다
//!   (S-9 `remove_obj` 와 같은 뜻 — 원래 비어 있던 것은 둔다).
//! - 편집은 서로 겹치지 않고 위치 순서다. 되돌림은 [`invert`] — 넣은 글을 지운 글로 되바꾼다(바이트 동일 원복의 근거).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use super::frag::{Frag, Style};
use super::ident::{HookPlan, Who, classify_command};
use super::scan::{Node, Span};

/// 원문 `at` 자리의 `removed` 를 `inserted` 로 바꾼다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub at: usize,
    pub removed: String,
    pub inserted: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditError {
    /// 편집 위치가 겹치거나 순서가 틀림
    Overlap,
    /// 지울 글이 그 자리에 없음(파일이 기록과 다름)
    Mismatch,
}

/// 편집 목록을 적용한다(위치 순서·겹침 없음 검사, 지울 글 대조).
pub fn apply(text: &str, edits: &[Edit]) -> Result<String, EditError> {
    let mut out = String::with_capacity(text.len() + edits.iter().map(|e| e.inserted.len()).sum::<usize>());
    let mut cur = 0usize;
    for e in edits {
        if e.at < cur {
            return Err(EditError::Overlap);
        }
        let end = e.at.checked_add(e.removed.len()).ok_or(EditError::Mismatch)?;
        if text.get(e.at..end) != Some(e.removed.as_str()) {
            return Err(EditError::Mismatch);
        }
        out.push_str(text.get(cur..e.at).ok_or(EditError::Mismatch)?);
        out.push_str(&e.inserted);
        cur = end;
    }
    out.push_str(text.get(cur..).ok_or(EditError::Mismatch)?);
    Ok(out)
}

/// 적용 결과에서 원문으로 되돌리는 편집 목록(결과 좌표).
pub fn invert(edits: &[Edit]) -> Vec<Edit> {
    let mut delta: isize = 0;
    edits
        .iter()
        .map(|e| {
            let at = (e.at as isize + delta).max(0) as usize;
            delta += e.inserted.len() as isize - e.removed.len() as isize;
            Edit { at, removed: e.inserted.clone(), inserted: e.removed.clone() }
        })
        .collect()
}

/// 컨테이너(`{`/`[` 로 시작하는 위치)와 자식 위치들(객체는 키 시작~값 끝).
struct Container<'a> {
    span: Span,
    children: Vec<Span>,
    text: &'a str,
}

impl<'a> Container<'a> {
    fn of(text: &'a str, node: &Node) -> Option<Container<'a>> {
        let children = match node {
            Node::Object { members, .. } => members.iter().map(|m| m.span()).collect(),
            Node::Array { items, .. } => items.iter().map(Node::span).collect(),
            _ => return None,
        };
        Some(Container { span: node.span(), children, text })
    }

    /// `pos` 가 있는 줄의 앞 공백.
    fn line_indent(&self, pos: usize) -> &'a str {
        let before = self.text.get(..pos).unwrap_or("");
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        let line = self.text.get(line_start..).unwrap_or("");
        let n = line.len() - line.trim_start_matches([' ', '\t']).len();
        line.get(..n).unwrap_or("")
    }

    /// 맨 끝에 자식들을 덧붙이는 편집 하나. 항목 = (`Some(키)` 면 객체 멤버 / `None` 이면 배열 요소, 값).
    fn append(&self, style: &Style, items: &[(Option<&str>, &Frag)]) -> Option<Edit> {
        let pretty = |k: Option<&str>, v: &Frag, indent: &str| {
            let mut s = String::new();
            match k {
                Some(k) => style.member_pretty(k, v, indent, &mut s),
                None => style.pretty(v, indent, &mut s),
            }
            s
        };
        let inline = |k: Option<&str>, v: &Frag, colon: &str, comma: &str| {
            let mut s = String::new();
            match k {
                Some(k) => style.member_compact(k, v, colon, comma, &mut s),
                None => style.compact(v, colon, comma, &mut s),
            }
            s
        };
        if items.is_empty() {
            return None;
        }
        match self.children.last() {
            Some(&(last_start, last_end)) => {
                // 마지막 자식 앞의 구분(쉼표 뒤 공백 / 첫 자식이면 여는 괄호 뒤 공백)을 그대로 쓴다.
                let sep = if self.children.len() >= 2 {
                    let prev_end = self.children.get(self.children.len() - 2)?.1;
                    let between = self.text.get(prev_end..last_start)?;
                    between.get(between.find(',')? + 1..)?
                } else {
                    self.text.get(self.span.0 + 1..last_start)?
                };
                let mut inserted = String::new();
                for (k, v) in items {
                    let body = match sep.rfind('\n') {
                        Some(i) => pretty(*k, v, sep.get(i + 1..)?),
                        None if style.compact => inline(*k, v, &style.colon_compact, &style.comma_compact),
                        None => inline(*k, v, &style.colon, " "),
                    };
                    inserted.push(',');
                    inserted.push_str(sep);
                    inserted.push_str(&body);
                }
                Some(Edit { at: last_end, removed: String::new(), inserted })
            }
            None => {
                let inner_start = self.span.0 + 1;
                let inner = self.text.get(inner_start..self.span.1.checked_sub(1)?)?.to_owned();
                let mut inserted = String::new();
                if style.compact {
                    for (i, (k, v)) in items.iter().enumerate() {
                        if i > 0 {
                            inserted.push(',');
                            inserted.push_str(&style.comma_compact);
                        }
                        inserted.push_str(&inline(*k, v, &style.colon_compact, &style.comma_compact));
                    }
                } else {
                    let base = self.line_indent(self.span.0);
                    let child = format!("{base}{}", style.unit);
                    for (i, (k, v)) in items.iter().enumerate() {
                        if i > 0 {
                            inserted.push(',');
                        }
                        inserted.push_str(style.nl);
                        inserted.push_str(&child);
                        inserted.push_str(&pretty(*k, v, &child));
                    }
                    inserted.push_str(style.nl);
                    inserted.push_str(base);
                }
                Some(Edit { at: inner_start, removed: inner, inserted })
            }
        }
    }

    /// `remove[i]` 인 자식들을 지우는 편집(남는 자식이 하나 이상일 때만 부른다).
    fn remove(&self, remove: &[bool]) -> Option<Vec<Edit>> {
        let n = self.children.len();
        let flag = |i: usize| remove.get(i).copied().unwrap_or(false);
        if (0..n).all(flag) {
            return None;
        }
        let mut edits = Vec::new();
        let mut i = 0;
        while i < n {
            if !flag(i) {
                i += 1;
                continue;
            }
            let a = i;
            while i < n && flag(i) {
                i += 1;
            }
            let b = i - 1;
            let (from, to) = if i < n {
                // 뒤에 남는 자식이 있음 — 지울 첫 자식 시작 ~ 남는 자식 시작(지운 것들 뒤의 쉼표·공백 포함)
                (self.children.get(a)?.0, self.children.get(i)?.0)
            } else {
                // 끝까지 지움 — 앞에 남은 자식 끝(그 뒤 쉼표 포함) ~ 마지막 지울 자식 끝
                (self.children.get(a.checked_sub(1)?)?.1, self.children.get(b)?.1)
            };
            edits.push(Edit { at: from, removed: self.text.get(from..to)?.to_owned(), inserted: String::new() });
        }
        Some(edits)
    }
}

/// 병합을 거부하는 이유(파일 구조가 예상과 다름 — 손대지 않는다).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanRefusal {
    RootNotObject,
    HooksNotObject,
    /// 이벤트 값이 배열이 아님(이벤트 이름)
    EventNotArray(String),
    /// 내부 계산 실패(위치가 원문과 맞지 않음 — 일어나면 결함)
    Internal,
}

/// 병합 계획 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallPlan {
    pub edits: Vec<Edit>,
    pub added: Vec<&'static str>,
    pub already: Vec<&'static str>,
}

/// 핸들러 노드의 `command`(볼 대상일 때만 — `type` 이 없거나 `"command"`).
fn handler_command(h: &Node) -> Option<&str> {
    let type_ok = h.get("type").is_none_or(|t| t.as_str() == Some("command"));
    if !type_ok {
        return None;
    }
    h.get("command").and_then(Node::as_str)
}

fn has_ours(groups: &Node, exe: &str) -> bool {
    groups.items().unwrap_or(&[]).iter().any(|g| {
        g.get("hooks")
            .and_then(Node::items)
            .unwrap_or(&[])
            .iter()
            .any(|h| handler_command(h).is_some_and(|c| classify_command(c, exe) == Who::Ours))
    })
}

/// 병합 편집 계산.
pub fn plan_install(text: &str, root: &Node, style: &Style, exe: &str, plan: &HookPlan) -> Result<InstallPlan, PlanRefusal> {
    if root.members().is_none() {
        return Err(PlanRefusal::RootNotObject);
    }
    let mut edits = Vec::new();
    let mut added = Vec::new();
    let mut already = Vec::new();
    let mut missing: Vec<(String, Frag)> = Vec::new();
    let hooks = root.get("hooks");
    if let Some(h) = hooks
        && h.members().is_none()
    {
        return Err(PlanRefusal::HooksNotObject);
    }
    for p in &plan.events {
        let name = p.event.as_str();
        match hooks.and_then(|h| h.get(name)) {
            Some(groups) => {
                if groups.items().is_none() {
                    return Err(PlanRefusal::EventNotArray(name.to_owned()));
                }
                if has_ours(groups, exe) {
                    already.push(name);
                    continue;
                }
                let c = Container::of(text, groups).ok_or(PlanRefusal::Internal)?;
                let g = plan.group(exe, *p);
                edits.push(c.append(style, &[(None, &g)]).ok_or(PlanRefusal::Internal)?);
                added.push(name);
            }
            None => {
                missing.push((name.to_owned(), Frag::Arr(vec![plan.group(exe, *p)])));
                added.push(name);
            }
        }
    }
    if !missing.is_empty() {
        let edit = match hooks {
            // 없는 이벤트들은 hooks 객체 끝에 한 편집으로
            Some(h) => {
                let items: Vec<(Option<&str>, &Frag)> = missing.iter().map(|(k, v)| (Some(k.as_str()), v)).collect();
                Container::of(text, h).and_then(|c| c.append(style, &items))
            }
            None => {
                let obj = Frag::Obj(missing);
                Container::of(text, root).and_then(|c| c.append(style, &[(Some("hooks"), &obj)]))
            }
        };
        edits.push(edit.ok_or(PlanRefusal::Internal)?);
    }
    edits.sort_by_key(|e| e.at);
    Ok(InstallPlan { edits, added, already })
}

/// 제거 계획 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovePlan {
    pub edits: Vec<Edit>,
    /// 뺀 핸들러 수
    pub removed: usize,
}

/// `pick(command)` 가 참인 핸들러를 뺀다. 그 때문에 빈 묶음 → 묶음 제거, 빈 이벤트 → 이벤트 키 제거, 빈 `hooks` → `hooks`
/// 키 제거(루트에 `hooks` 하나뿐이면 루트 안쪽을 비워 `{}`). `None` = 위치 계산 실패(결함 — 쓰지 않는다).
pub fn plan_remove(text: &str, root: &Node, pick: &dyn Fn(&str) -> bool) -> Option<RemovePlan> {
    let mut edits = Vec::new();
    let mut removed = 0usize;
    let Some(hooks_member) = root.member("hooks") else { return Some(RemovePlan { edits, removed }) };
    let hooks = &hooks_member.value;
    let Some(events) = hooks.members() else { return Some(RemovePlan { edits, removed }) };
    let mut drop_event = vec![false; events.len()];
    let mut kept_event_edits = Vec::new();
    for (ei, ev) in events.iter().enumerate() {
        let Some(groups) = ev.value.items() else { continue };
        let mut drop_group = vec![false; groups.len()];
        let mut handler_edits = Vec::new();
        for (gi, g) in groups.iter().enumerate() {
            let Some(handlers_node) = g.get("hooks") else { continue };
            let Some(handlers) = handlers_node.items() else { continue };
            let picked: Vec<bool> = handlers.iter().map(|h| handler_command(h).is_some_and(pick)).collect();
            let n_picked = picked.iter().filter(|p| **p).count();
            if n_picked == 0 {
                continue;
            }
            removed += n_picked;
            if n_picked == handlers.len() {
                if let Some(d) = drop_group.get_mut(gi) {
                    *d = true;
                }
            } else {
                handler_edits.extend(Container::of(text, handlers_node)?.remove(&picked)?);
            }
        }
        if !drop_group.iter().any(|d| *d) {
            kept_event_edits.extend(handler_edits);
        } else if drop_group.iter().all(|d| *d) {
            if let Some(d) = drop_event.get_mut(ei) {
                *d = true;
            }
        } else {
            kept_event_edits.extend(handler_edits);
            kept_event_edits.extend(Container::of(text, &ev.value)?.remove(&drop_group)?);
        }
    }
    if !drop_event.iter().any(|d| *d) {
        edits.extend(kept_event_edits);
    } else if !drop_event.iter().all(|d| *d) {
        edits.extend(kept_event_edits);
        edits.extend(Container::of(text, hooks)?.remove(&drop_event)?);
    } else {
        let only_hooks: Vec<bool> = root.members()?.iter().map(|m| m.key == "hooks").collect();
        if only_hooks.iter().all(|d| *d) {
            // 루트에 hooks 하나뿐 — 루트 안쪽을 비워 `{}` 로(내용 동치 갈래에서만 — 바이트 동일 갈래는 기록으로 되돌린다)
            let (rs, re) = root.span();
            let inner_end = re.checked_sub(1)?;
            edits.push(Edit { at: rs + 1, removed: text.get(rs + 1..inner_end)?.to_owned(), inserted: String::new() });
        } else {
            edits.extend(Container::of(text, root)?.remove(&only_hooks)?);
        }
    }
    edits.sort_by_key(|e| e.at);
    Some(RemovePlan { edits, removed })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::claude::hookcfg::scan::scan;

    fn edits_roundtrip(t: &str, edits: &[Edit]) -> String {
        let new = apply(t, edits).unwrap();
        assert_eq!(apply(&new, &invert(edits)).unwrap(), t, "되돌림 = 원문");
        new
    }

    #[test]
    fn apply_checks_removed_text() {
        let e = Edit { at: 1, removed: "b".into(), inserted: "XY".into() };
        assert_eq!(edits_roundtrip("abc", std::slice::from_ref(&e)), "aXYc");
        let bad = Edit { at: 1, removed: "z".into(), inserted: String::new() };
        assert_eq!(apply("abc", &[bad]), Err(EditError::Mismatch));
        let a = Edit { at: 2, removed: String::new(), inserted: "1".into() };
        let b = Edit { at: 1, removed: String::new(), inserted: "2".into() };
        assert_eq!(apply("abc", &[a, b]), Err(EditError::Overlap));
    }

    #[test]
    fn remove_runs_keep_separators() {
        for (t, flags, want) in [
            ("[1, 2, 3]", vec![false, true, false], "[1, 3]"),
            ("[1, 2, 3]", vec![true, false, false], "[2, 3]"),
            ("[1, 2, 3]", vec![false, true, true], "[1]"),
            ("[\n  1,\n  2\n]", vec![false, true], "[\n  1\n]"),
            ("[\n  1,\n  2,\n  3\n]", vec![true, false, true], "[\n  2\n]"),
        ] {
            let root = scan(t).unwrap();
            let edits = Container::of(t, &root).unwrap().remove(&flags).unwrap();
            assert_eq!(edits_roundtrip(t, &edits), want, "{t:?} {flags:?}");
        }
        let root = scan("[1]").unwrap();
        assert!(Container::of("[1]", &root).unwrap().remove(&[true]).is_none(), "전부 지우기는 부모가 한다");
    }
}
