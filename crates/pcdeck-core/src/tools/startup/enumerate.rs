//! 열거 — 자리마다 항목을 읽어 상태(M-4)·보호(M-5)·게시자(M-9 ②)·[파일 위치 열기] 대상(L-4)을 정한다. 쓰기 없음.
//!
//! 네트워크 0(불변식 10 / M-9): 파일을 여는 뒷단 함수는 [`locality`] 가 `Fixed` 인 경로에만 부른다. 시작 폴더 자체가 네트워크·이동식이면
//! 그 폴더를 열거하지 않고 자리 상태에 이유만 남긴다. 바로 가기는 `Resolve` 없이 원래 경로만 읽는다.

use super::backend::StartupBackend;
use super::model::{Approved, Locality, Location, RawValue, State, hex, judge_approved, locality};
use super::backend::Shortcut;
use crate::protect::static_judge::{
    StaticVerdict, command_line_candidates, extension, judge_static_resolving, lacks_extension, shortcut_candidates, split_command_line,
};

/// 바로 가기를 따라가는 최대 깊이(R12-T8 · 구현 검토 R12I-M3): 시작 폴더의 바로 가기 = 1, 그 대상 `.lnk` = 2. 그 너머 = 보호.
pub const MAX_SHORTCUT_DEPTH: usize = 2;

/// 짧은 이름 펼치기 — 고정 드라이브 경로만 뒷단에 묻는다(네트워크·이동식·드라이브 문자 없음 = `None` → 보호, M-9).
fn long_path_of<B: StartupBackend + ?Sized>(b: &B, path: &str) -> Option<String> {
    match locality(path, |r| b.drive_kind(r)) {
        Locality::Fixed(p) => b.long_path(&p),
        _ => None,
    }
}

/// 정적 판정(짧은 이름은 뒷단으로 펼친다).
fn judge<B: StartupBackend + ?Sized>(b: &B, candidates: &[String], me: Option<&str>) -> StaticVerdict {
    judge_static_resolving(candidates, me, &|p| long_path_of(b, p))
}

fn is_lnk(path: &str) -> bool {
    extension(path).as_deref() == Some("lnk")
}

/// 후보 중 `.lnk` 를 따라가 그 대상·인자 후보를 더한다(`depth` = 지금 바로 가기의 깊이). 따라갈 수 없으면(고정 드라이브 아님·읽기 실패·
/// 인자 잘림·펼치기 실패·깊이 초과) `None` → 부르는 쪽은 빈 후보(보호).
fn follow_links<B: StartupBackend + ?Sized>(b: &B, candidates: Vec<String>, depth: usize) -> Option<Vec<String>> {
    let mut out = candidates.clone();
    for c in candidates.iter().filter(|c| is_lnk(c)) {
        if depth >= MAX_SHORTCUT_DEPTH {
            return None;
        }
        let Locality::Fixed(p) = locality(c, |r| b.drive_kind(r)) else { return None };
        let sc = b.read_shortcut(&p).ok()?;
        let more = shortcut_target_candidates(b, &sc)?;
        out.extend(follow_links(b, more, depth + 1)?);
    }
    Some(out)
}

/// 바로 가기 하나의 대상·인자 후보(펼침). 인자가 잘렸거나 펼치지 못하면 `None`.
fn shortcut_target_candidates<B: StartupBackend + ?Sized>(b: &B, sc: &Shortcut) -> Option<Vec<String>> {
    if sc.arguments_truncated {
        return None;
    }
    let t = b.expand(&sc.raw_target)?;
    let a = b.expand(&sc.arguments)?;
    shortcut_candidates(&t, &a)
}
use std::collections::BTreeMap;

/// 항목 하나(코어 안 모양 — 화면 모양은 `payload`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub location: Location,
    /// 레지스트리 값 이름 또는 시작 폴더 파일 이름(= `StartupApproved` 값 이름)
    pub value_name: String,
    /// 표시용 명령줄 원문(펼치지 않음). 읽지 못하면 `None`
    pub command: Option<String>,
    pub approved: Approved,
    pub state: State,
    /// 형식 조건(M-4)을 만족하는가
    pub format_ok: bool,
    pub verdict: StaticVerdict,
    /// [파일 위치 열기]·게시자에 쓰는 고정 드라이브 경로(있는 파일만)
    pub program: Option<String>,
    /// 게시자 원문(정규화 전)
    pub publisher: Option<String>,
    /// 대상이 네트워크·이동식 경로라 열지 않았다
    pub remote_target: bool,
}

impl Entry {
    /// 스위치를 줄 수 있는가: 쓸 수 있는 자리 + 형식 조건 + 보호 아님 + 값 이름 있음.
    pub fn switchable(&self) -> bool {
        self.location.user_slot().is_some() && self.format_ok && !self.verdict.is_protected() && !self.value_name.is_empty()
    }

    /// 목록이 바뀌었는지 가르는 지문(자리·이름·명령줄·`StartupApproved` 원래 바이트·보호 판정).
    pub fn fingerprint(&self) -> String {
        let approved = match &self.approved {
            Approved::NotApplicable => "na".to_owned(),
            Approved::Absent => "absent".to_owned(),
            Approved::Unreadable => "unreadable".to_owned(),
            Approved::Value(v) => format!("{}:{}", v.reg_type, hex(&v.data)),
        };
        let verdict = self.verdict.reason().map_or("cleared", |r| r.code());
        format!(
            "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
            self.location.code(),
            self.value_name,
            self.command.as_deref().unwrap_or("\u{0}"),
            approved,
            verdict
        )
    }
}

/// 자리 하나의 열거 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceStatus {
    pub location: Location,
    pub available: bool,
    /// 읽지 못한 이유 코드(`read_failed`·`folder_unknown`·`network_or_removable`)
    pub reason: Option<&'static str>,
    pub count: usize,
}

/// 전체 열거 결과.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub entries: Vec<Entry>,
    pub sources: Vec<SourceStatus>,
}

/// 모든 자리를 열거한다(자리마다 독립 — 하나가 실패해도 나머지는 보인다).
pub fn enumerate_all<B: StartupBackend + ?Sized>(b: &B) -> Listing {
    let mut out = Listing::default();
    for loc in Location::ALL {
        match enumerate_location(b, loc) {
            Ok(entries) => {
                out.sources.push(SourceStatus { location: loc, available: true, reason: None, count: entries.len() });
                out.entries.extend(entries);
            }
            Err(reason) => out.sources.push(SourceStatus { location: loc, available: false, reason: Some(reason), count: 0 }),
        }
    }
    out
}

/// 자리 하나를 열거한다. 실패하면 이유 코드.
pub fn enumerate_location<B: StartupBackend + ?Sized>(b: &B, loc: Location) -> Result<Vec<Entry>, &'static str> {
    let approved = read_approved_map(b, loc);
    let self_exe = b.self_exe();
    if loc.is_folder() {
        enumerate_folder(b, loc, &approved, self_exe.as_deref())
    } else {
        let values = b.run_values(loc).map_err(|_| "read_failed")?;
        Ok(values.into_iter().map(|(name, raw)| run_entry(b, loc, name, &raw, &approved, self_exe.as_deref())).collect())
    }
}

/// 이 자리의 `StartupApproved` 값(이름 소문자 → 값). 자리가 없으면 `None`, 읽지 못하면 `Some(Err)`.
type ApprovedMap = Option<Result<BTreeMap<String, RawValue>, ()>>;

fn read_approved_map<B: StartupBackend + ?Sized>(b: &B, loc: Location) -> ApprovedMap {
    let slot = loc.approved_slot()?;
    Some(b.approved_values(slot).map(|v| v.into_iter().map(|(n, r)| (n.to_lowercase(), r)).collect()).map_err(|_| ()))
}

fn approved_of(map: &ApprovedMap, name: &str) -> Approved {
    match map {
        None => Approved::NotApplicable,
        Some(Err(())) => Approved::Unreadable,
        Some(Ok(m)) => m.get(&name.to_lowercase()).cloned().map_or(Approved::Absent, Approved::Value),
    }
}

fn finish(loc: Location, value_name: String, command: Option<String>, approved: Approved, verdict: StaticVerdict) -> Entry {
    let (state, format_ok) = judge_approved(&approved);
    Entry { location: loc, value_name, command, approved, state, format_ok, verdict, program: None, publisher: None, remote_target: false }
}

fn run_entry<B: StartupBackend + ?Sized>(b: &B, loc: Location, name: String, raw: &RawValue, map: &ApprovedMap, me: Option<&str>) -> Entry {
    let command = raw.as_text();
    let expanded = command.as_deref().and_then(|c| b.expand(c));
    // R12-T8: 명령줄이 바로 가기(.lnk)를 가리키면 그 대상도 후보(최대 2단계, 따라갈 수 없으면 빈 후보 = 보호)
    let candidates = expanded.as_deref().and_then(command_line_candidates).and_then(|c| follow_links(b, c, 0)).unwrap_or_default();
    let verdict = judge(b, &candidates, me);
    let approved = approved_of(map, &name);
    let mut e = finish(loc, name, command, approved, verdict);
    if let Some(x) = expanded.as_deref() {
        let (program, remote) = resolve_program(b, x);
        e.remote_target = remote;
        e.publisher = program.as_deref().and_then(|p| b.company_name(p));
        e.program = program;
    }
    e
}

fn enumerate_folder<B: StartupBackend + ?Sized>(b: &B, loc: Location, map: &ApprovedMap, me: Option<&str>) -> Result<Vec<Entry>, &'static str> {
    let folder = b.folder_path(loc).ok_or("folder_unknown")?;
    let fixed = match locality(&folder, |r| b.drive_kind(r)) {
        Locality::Fixed(p) => p,
        Locality::Network | Locality::Removable => return Err("network_or_removable"),
        Locality::Unknown => return Err("folder_unknown"),
    };
    let mut names = b.folder_files(&fixed).map_err(|_| "read_failed")?;
    names.retain(|n| !n.eq_ignore_ascii_case("desktop.ini"));
    names.sort_by_key(|n| n.to_lowercase());
    let dir = fixed.trim_end_matches('\\');
    let mut out = Vec::with_capacity(names.len());
    for name in names {
        let full = format!("{dir}\\{name}");
        let approved = approved_of(map, &name);
        if name.to_ascii_lowercase().ends_with(".lnk") {
            out.push(shortcut_entry(b, loc, name, &full, approved, me));
        } else {
            // 바로 가기가 아닌 파일 — 그 파일 자체가 대상(이 폴더는 고정 드라이브로 확인됨). `.cmd`·`.bat` 등은 줄기·셸 규칙(R12-T8)
            let verdict = judge(b, std::slice::from_ref(&full), me);
            let mut e = finish(loc, name, Some(full.clone()), approved, verdict);
            if b.is_file(&full) {
                e.publisher = b.company_name(&full);
                e.program = Some(full);
            }
            out.push(e);
        }
    }
    Ok(out)
}

fn shortcut_entry<B: StartupBackend + ?Sized>(b: &B, loc: Location, name: String, full: &str, approved: Approved, me: Option<&str>) -> Entry {
    let Ok(sc) = b.read_shortcut(full) else {
        // 바로 가기를 읽을 수 없음 → 후보 0 → 보호(M-5)
        return finish(loc, name, None, approved, judge(b, &[], me));
    };
    let display = if sc.arguments.trim().is_empty() {
        sc.raw_target.clone()
    } else if sc.raw_target.contains(' ') {
        format!("\"{}\" {}", sc.raw_target, sc.arguments)
    } else {
        format!("{} {}", sc.raw_target, sc.arguments)
    };
    let target = b.expand(&sc.raw_target);
    // 이 바로 가기 = 1단계. 대상이 다시 .lnk 면 2단계까지 따라가고, 그 너머·읽기 실패 = 빈 후보(보호) — R12-T8 · R12I-M3
    let candidates = shortcut_target_candidates(b, &sc).and_then(|c| follow_links(b, c, 1)).unwrap_or_default();
    let verdict = judge(b, &candidates, me);
    let mut e = finish(loc, name, Some(display), approved, verdict);
    if let Some(t) = target.as_deref() {
        match locality(t, |r| b.drive_kind(r)) {
            Locality::Fixed(p) if b.is_file(&p) => {
                e.publisher = b.company_name(&p);
                e.program = Some(p);
            }
            l => e.remote_target = l.is_network_or_removable(),
        }
    }
    e
}

fn has_dir(p: &str) -> bool {
    p.contains(['\\', '/', ':'])
}

/// 명령줄의 실행 파일(고정 드라이브의 있는 파일)을 CreateProcess 해석 순서로 찾는다. 반환: (경로, 네트워크·이동식 대상을 만났는가).
fn resolve_program<B: StartupBackend + ?Sized>(b: &B, expanded: &str) -> (Option<String>, bool) {
    let line = expanded.trim();
    let Some(tokens) = split_command_line(line) else { return (None, false) };
    let mut tries: Vec<String> = Vec::new();
    if line.starts_with('"') {
        tries.push(tokens[0].clone());
    } else {
        for (i, ch) in line.char_indices() {
            if ch == ' ' || ch == '\t' {
                tries.push(line[..i].to_owned());
            }
        }
        tries.push(line.to_owned());
    }
    let mut remote = false;
    let dirs = b.search_dirs();
    for t in tries {
        let mut cands = vec![t.clone()];
        if lacks_extension(crate::protect::static_judge::file_name(&t)) {
            cands.push(format!("{t}.exe"));
        }
        for c in cands {
            if has_dir(&c) {
                match locality(&c, |r| b.drive_kind(r)) {
                    Locality::Fixed(p) if b.is_file(&p) => return (Some(p), remote),
                    l => remote |= l.is_network_or_removable(),
                }
            } else {
                for d in &dirs {
                    let joined = format!("{}\\{c}", d.trim_end_matches('\\'));
                    if let Locality::Fixed(p) = locality(&joined, |r| b.drive_kind(r))
                        && b.is_file(&p)
                    {
                        return (Some(p), remote);
                    }
                }
            }
        }
    }
    (None, remote)
}
