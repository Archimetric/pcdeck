//! 분할 걷기 엔진 (MASTERPLAN-R3 D-3·D-4, F-03.21) — 스캔·직접 삭제 증서·실행 전 재측정이 **같은 코드**로 잰다.
//!
//! 걷기: 반복 스택(재귀 없음), 폴더 하나를 통째로 열거해 버퍼에 담은 뒤 그 폴더의 판정(⑤ `.git` 표지·④ 매니페스트)을
//! 하고 항목을 하나씩 처리한다. 이름 대리 재분석 지점(정션·심볼릭 링크·마운트 지점)은 크기 0 + `link_inside` 표식,
//! 들어가지 않는다. 클라우드 태그 폴더는 진짜 폴더라 들어가지만, **회수 속성(`RECALL_ON_DATA_ACCESS`·`RECALL_ON_OPEN`·
//! `OFFLINE`)이 붙은 폴더는 열거하는 것만으로 내려받으므로 들어가지 않는다**(로컬 실체 없음 — 크기 0).
//!
//! 분할 규칙(rules 모듈 문서): 지금 주인 항목보다 순위가 앞선 규칙에 맞는 경로만 새 항목이 되고, 나머지는 주인에 속한다.
//! 그래서 항목들은 겹치지 않는다(하위 항목 크기는 상위에 더해지지 않는다 — F-03.21). 순위 ①②②′ 항목이 다른 항목 안에서
//! 떨어져 나가면 그 바깥 항목에 `cloud_inside`/`protected_inside` 를 찍는다(그 항목을 지우거나 옮기면 안쪽도 함께
//! 움직이기 때문 — §0 "클라우드 안"·D-4 ②′).
//!
//! 메모리: 항목 수 상한(기본 50,000)을 넘으면 새 항목은 경로를 버리고 분류 합계에만 더한다. 쌓는 것은 아직 열거하지 않은
//! 폴더 경로뿐이다.

use super::cancel::{CancelToken, Progress};
use super::lister::Lister;
use crate::storage::fsops::read::DirEntry;
use crate::storage::pathguard::NormPath;
use crate::storage::rules::{
    BuiltinRule, ItemKind, PAGEFILE_NAMES, RANK_CLOUD, RANK_GIT, RANK_REGENERABLE, RANK_USER_RULE, RuleContext, is_old_enough,
    join_key, lower_name, manifest_bit,
};
use crate::storage::types::Category;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

/// 항목 하나를 잰 값.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemMeasure {
    /// 로컬 차지 바이트 합(하위 항목 제외).
    pub bytes: u64,
    /// 규칙 경과일을 넘은 파일의 바이트·개수(캐시 규칙 — D-4). 그 밖의 규칙에서는 참고값.
    pub old_bytes: u64,
    pub old_files: u64,
    /// 항목 안 모든 항목(폴더 포함)의 가장 최근 수정 시각(K-49 ②).
    pub newest_ms: i64,
    /// 항목 자신의 수정 시각(B 규칙의 경과일 — D-4).
    pub own_mtime_ms: i64,
    pub files: u64,
    pub dirs: u64,
    /// 안에 이름 대리 재분석 지점이 있다(또는 자신이).
    pub link_inside: bool,
    /// 안에 클라우드 자리표시자·등록된 클라우드 루트가 있다.
    pub cloud_inside: bool,
    /// (A 규칙 항목) `.git` 작업 트리 안이거나 안에 `.git` 이 있다.
    pub git_inside: bool,
    /// 안에 항상 제외 폴더·사용자 규칙 폴더·시스템 경로가 있다.
    pub protected_inside: bool,
    /// 열거하지 못한 폴더 수(권한 등) — 크기가 실제보다 작을 수 있다.
    pub unreadable_dirs: u64,
}

/// 엔진이 찾은 항목.
#[derive(Clone, Debug)]
pub struct ItemAcc {
    pub path: PathBuf,
    pub kind: ItemKind,
    pub is_dir: bool,
    pub m: ItemMeasure,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owner {
    /// 항목 없음(걷기 루트 자신 — 루트 바로 아래에서 항목이 생긴다)
    None,
    Item(u32),
    /// 상한을 넘어 경로를 버린 항목 — 분류 합계에만 더한다
    Overflow(ItemKind),
}

struct Frame {
    path: PathBuf,
    key: String,
    depth: u32,
    owner: Owner,
    inside_git: bool,
    under_profile: bool,
    mtime: i64,
    /// 루트 바로 아래 항목을 "알 수 없음" 묶음으로 만드는가(프로필·사용자가 고른 폴더)
    bucketize: bool,
    depth1: Option<u32>,
    /// `profile_large`: 프로필 둘째 단계 폴더(바로 아래 폴더의 바로 아래 — R3-D8 안 A)
    depth2: Option<u32>,
    /// `profile_large`: 앱 데이터 폴더(`AppData\Local`·`Roaming`·`LocalLow`) 아래 펼침 노드 중 가장 안쪽(E3 ⓓ-2)
    deep: Option<u32>,
}

/// 프로필 상위 N(`profile_large`) 수집.
pub(crate) struct LargeCollect {
    pub n: usize,
    pub depth1: Vec<Depth1>,
    /// 둘째 단계 폴더 누계(R3-D8 안 A — 큰 "알 수 없음" 폴더를 한 단계 더 내려 보여 줄 때 쓴다. 같은 걷기의 누계라 추가 열거 0)
    pub depth2: Vec<Depth2>,
    /// 앱 데이터 폴더 펼침 노드(E3 ⓓ-2 — `AppData\Local`·`Roaming`·`LocalLow` 아래 [`super::APP_DATA_DEPTH`] 단계까지의 폴더
    /// 누계. 같은 걷기의 누계라 추가 열거 0)
    pub deep: Vec<DeepNode>,
    pub files: BinaryHeap<Reverse<FileCand>>,
    /// 항목 위치(항목 번호 → 폴더 위치) — 행에서 떼어 낸 항목 몫을 그 폴더 행에서 뺄 때 쓴다.
    pub item_loc: Vec<Loc>,
}

impl LargeCollect {
    pub(crate) fn new(n: usize) -> LargeCollect {
        LargeCollect { n, depth1: Vec::new(), depth2: Vec::new(), deep: Vec::new(), files: BinaryHeap::new(), item_loc: Vec::new() }
    }

    /// 항목 `i` 의 위치(기록이 없으면 전부 `None` — 프로필 바로 아래 파일 등).
    pub(crate) fn loc(&self, i: usize) -> Loc {
        self.item_loc.get(i).copied().unwrap_or_default()
    }

    fn set_loc(&mut self, i: u32, loc: Loc) {
        let i = i as usize;
        if self.item_loc.len() <= i {
            self.item_loc.resize(i + 1, Loc::default());
        }
        self.item_loc[i] = loc;
    }

    /// 펼침 노드 `d` 와 그 위 펼침 노드들(안쪽 → 바깥쪽). 앱 데이터 폴더(둘째 단계 폴더)에서 멈춘다.
    pub(crate) fn deep_chain(&self, d: Option<u32>) -> Vec<u32> {
        let mut out = Vec::new();
        let mut cur = d;
        while let Some(i) = cur {
            let Some(n) = self.deep.get(i as usize) else { break };
            out.push(i);
            cur = match n.parent {
                DeepParent::Deep(p) => Some(p),
                DeepParent::Depth2(_) => None,
            };
        }
        out
    }
}

/// 폴더 위치 — 첫째·둘째 단계 폴더와 가장 안쪽 앱 데이터 펼침 노드.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Loc {
    pub d1: Option<u32>,
    pub d2: Option<u32>,
    pub deep: Option<u32>,
}

pub(crate) struct Depth1 {
    pub path: PathBuf,
    pub total: u64,
    pub newest_ms: i64,
    pub self_item: Option<u32>,
}

pub(crate) struct Depth2 {
    /// 속한 첫째 단계 폴더([`LargeCollect::depth1`] 번호)
    pub parent: u32,
    pub path: PathBuf,
    pub total: u64,
    pub newest_ms: i64,
    pub self_item: Option<u32>,
    /// 프로필\`AppData` 바로 아래 앱 데이터 폴더(`Local`·`Roaming`·`LocalLow`)인가 — 그 아래를 펼침 노드로 센다(E3 ⓓ-2)
    pub app_data: bool,
}

/// 펼침 노드의 부모.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeepParent {
    /// 앱 데이터 폴더 자신([`LargeCollect::depth2`] 번호)
    Depth2(u32),
    /// 한 단계 위 펼침 노드([`LargeCollect::deep`] 번호)
    Deep(u32),
}

/// 앱 데이터 폴더 아래 폴더 하나(단계 1 = `AppData\Local\<앱>`, 단계 2 = 그 바로 아래).
pub(crate) struct DeepNode {
    pub parent: DeepParent,
    pub level: u8,
    pub path: PathBuf,
    pub total: u64,
    pub newest_ms: i64,
    pub self_item: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FileCand {
    pub size: u64,
    pub path: PathBuf,
    pub mtime: i64,
    pub owner_item: Option<u32>,
    pub owner_kind: Option<ItemKindOrd>,
    pub own_item: bool,
    pub loc: Loc,
}

/// `BinaryHeap` 정렬용 — [`ItemKind`] 를 순서 있는 값으로.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ItemKindOrd(u8, usize);

impl ItemKindOrd {
    fn of(k: ItemKind) -> ItemKindOrd {
        match k {
            ItemKind::Builtin(r) => ItemKindOrd(0, r as usize),
            ItemKind::Cloud(i) => ItemKindOrd(1, i),
            ItemKind::User(i) => ItemKindOrd(2, i),
            ItemKind::Unknown => ItemKindOrd(3, 0),
        }
    }

    pub(crate) fn kind(self) -> ItemKind {
        match self.0 {
            0 => crate::storage::rules::BUILTIN_RULES.get(self.1).map_or(ItemKind::Unknown, |r| ItemKind::Builtin(*r)),
            1 => ItemKind::Cloud(self.1),
            2 => ItemKind::User(self.1),
            _ => ItemKind::Unknown,
        }
    }
}

const CANCEL_EVERY: u32 = 1_000;

pub(crate) struct Engine<'a> {
    ctx: &'a RuleContext,
    lister: &'a dyn Lister,
    cancel: Option<&'a CancelToken>,
    progress: Option<&'a Progress>,
    cap: usize,
    pub items: Vec<ItemAcc>,
    /// 상한을 넘은 항목의 분류별 바이트([`Category::ALL`] 순서).
    pub overflow_bytes: [u64; 7],
    pub overflow_items: u64,
    pub truncated: bool,
    pub bytes_seen: u64,
    pub entries_seen: u64,
    pub dir_errors: u64,
    pub surrogates_not_followed: u64,
    /// 어느 항목에도 속하지 않은 바이트(프로필 밖에 따로 있는 `%LOCALAPPDATA%` 처럼 묶음을 만들지 않는 루트).
    pub unattributed_bytes: u64,
    pub cancelled: bool,
    pub large: Option<LargeCollect>,
    since_check: u32,
}

fn cat_index(c: Category) -> usize {
    Category::ALL.iter().position(|x| *x == c).unwrap_or(Category::ALL.len() - 1)
}

impl<'a> Engine<'a> {
    pub(crate) fn new(
        ctx: &'a RuleContext,
        lister: &'a dyn Lister,
        cancel: Option<&'a CancelToken>,
        progress: Option<&'a Progress>,
        cap: usize,
    ) -> Engine<'a> {
        Engine {
            ctx,
            lister,
            cancel,
            progress,
            cap,
            items: Vec::new(),
            overflow_bytes: [0; 7],
            overflow_items: 0,
            truncated: false,
            bytes_seen: 0,
            entries_seen: 0,
            dir_errors: 0,
            surrogates_not_followed: 0,
            unattributed_bytes: 0,
            cancelled: false,
            large: None,
            since_check: 0,
        }
    }

    pub(crate) fn rank_of(&self, o: Owner) -> u8 {
        match o {
            Owner::None => u8::MAX,
            Owner::Item(i) => self.items.get(i as usize).map_or(u8::MAX, |it| it.kind.rank()),
            Owner::Overflow(k) => k.rank(),
        }
    }

    pub(crate) fn lister(&self) -> &'a dyn Lister {
        self.lister
    }

    fn with_item(&mut self, o: Owner, f: impl FnOnce(&mut ItemMeasure)) {
        if let Owner::Item(i) = o
            && let Some(it) = self.items.get_mut(i as usize)
        {
            f(&mut it.m);
        }
    }

    fn new_item(&mut self, path: PathBuf, kind: ItemKind, is_dir: bool, own_mtime: i64, inside_git: bool) -> Owner {
        if self.items.len() >= self.cap {
            self.truncated = true;
            self.overflow_items += 1;
            if let Some(p) = self.progress {
                p.truncated.store(true, Ordering::Relaxed);
            }
            return Owner::Overflow(kind);
        }
        let m = ItemMeasure {
            own_mtime_ms: own_mtime,
            newest_ms: own_mtime,
            git_inside: inside_git && kind.rank() == RANK_REGENERABLE,
            ..ItemMeasure::default()
        };
        self.items.push(ItemAcc { path, kind, is_dir, m });
        if let Some(p) = self.progress {
            p.items_found.store(self.items.len() as u64, Ordering::Relaxed);
        }
        Owner::Item((self.items.len() - 1) as u32)
    }

    fn touch(&mut self, o: Owner, mtime: i64) {
        self.with_item(o, |m| m.newest_ms = m.newest_ms.max(mtime));
    }

    fn add_file(&mut self, o: Owner, size: u64, mtime: i64) {
        self.bytes_seen += size;
        match o {
            Owner::Item(i) => {
                let now = self.ctx.now_ms;
                if let Some(it) = self.items.get_mut(i as usize) {
                    it.m.bytes += size;
                    it.m.files += 1;
                    it.m.newest_ms = it.m.newest_ms.max(mtime);
                    let days = match it.kind {
                        ItemKind::Builtin(r) => r.min_age_days(),
                        ItemKind::User(u) => self.ctx.user_rules.get(u).map_or(0, |x| x.min_age_days),
                        _ => 0,
                    };
                    if is_old_enough(mtime, now, days) {
                        it.m.old_bytes += size;
                        it.m.old_files += 1;
                    }
                }
            }
            Owner::Overflow(k) => self.overflow_bytes[cat_index(self.ctx.category_of(k))] += size,
            Owner::None => self.unattributed_bytes += size,
        }
    }

    /// 취소 확인(호출마다 세다가 1,000 번째에, 또는 `force` 면 바로). 취소면 `true`.
    fn check_cancel(&mut self, force: bool) -> bool {
        self.since_check += 1;
        if force || self.since_check >= CANCEL_EVERY {
            self.since_check = 0;
            if let Some(p) = self.progress {
                p.entries_seen.store(self.entries_seen, Ordering::Relaxed);
                p.bytes_seen.store(self.bytes_seen, Ordering::Relaxed);
            }
            if self.cancel.is_some_and(CancelToken::is_cancelled) {
                self.cancelled = true;
            }
        }
        self.cancelled
    }

    // ---- 루트 ----

    /// 루트 자신은 항목이 아니고, 바로 아래 항목이 규칙 항목 또는 "알 수 없음" 묶음이 된다(프로필·사용자가 고른 폴더).
    pub(crate) fn walk_bucketized(&mut self, root: &NormPath) {
        let inside_git = ancestor_has_git(self.lister, root);
        let frame = self.root_frame(root, Owner::None, true, 0, 0, inside_git);
        self.drain(vec![frame]);
    }

    /// 루트도 항목도 아니고 묶음도 만들지 않는다 — 안쪽 규칙 항목만 잡는다(프로필 밖 `%LOCALAPPDATA%`).
    pub(crate) fn walk_loose(&mut self, root: &NormPath) {
        let inside_git = ancestor_has_git(self.lister, root);
        let frame = self.root_frame(root, Owner::None, false, 0, 0, inside_git);
        self.drain(vec![frame]);
    }

    /// 루트 자신이 항목 하나(`kind`). 파일이면 그 파일만. 반환 = 만든 항목.
    pub(crate) fn walk_as_item(&mut self, root: &NormPath, entry: &DirEntry, kind: ItemKind) -> Owner {
        let inside_git = ancestor_has_git(self.lister, root);
        let path = root.to_path_buf();
        let owner = self.new_item(path.clone(), kind, entry.is_dir(), entry.last_write_ms, inside_git);
        if entry.is_name_surrogate() {
            self.with_item(owner, |m| m.link_inside = true);
            self.surrogates_not_followed += 1;
            return owner;
        }
        if !entry.is_dir() {
            if entry.is_cloud_placeholder() && kind.rank() != RANK_CLOUD {
                self.with_item(owner, |m| m.cloud_inside = true);
            }
            let size = self.lister.local_size(&path, entry);
            self.add_file(owner, size, entry.last_write_ms);
            return owner;
        }
        if entry.has_recall_attrs() {
            if kind.rank() != RANK_CLOUD {
                self.with_item(owner, |m| m.cloud_inside = true);
            }
            return owner;
        }
        if entry.is_cloud_tagged() && kind.rank() != RANK_CLOUD {
            self.with_item(owner, |m| m.cloud_inside = true);
        }
        let frame = self.root_frame(root, owner, false, 1, entry.last_write_ms, inside_git);
        self.drain(vec![frame]);
        owner
    }

    /// "일부만 표시" 를 켠다(행 상한 — 진행 값에도).
    pub(crate) fn mark_truncated(&mut self) {
        self.truncated = true;
        if let Some(p) = self.progress {
            p.truncated.store(true, Ordering::Relaxed);
        }
    }

    /// 걷지 않고 저장값으로 항목 하나를 싣는다(시스템 폴더 합계 — `scan::system`, R3-D8). 반환 = 만든 항목.
    pub(crate) fn push_stored(&mut self, path: PathBuf, kind: ItemKind, bytes: u64, newest_ms: i64) -> Owner {
        let owner = self.new_item(path, kind, true, newest_ms, false);
        self.bytes_seen += bytes;
        match owner {
            Owner::Item(i) => {
                if let Some(it) = self.items.get_mut(i as usize) {
                    it.m.bytes = bytes;
                    it.m.newest_ms = newest_ms;
                }
            }
            Owner::Overflow(k) => self.overflow_bytes[cat_index(self.ctx.category_of(k))] += bytes,
            Owner::None => {}
        }
        owner
    }

    fn root_frame(&self, root: &NormPath, owner: Owner, bucketize: bool, depth: u32, mtime: i64, inside_git: bool) -> Frame {
        Frame {
            path: root.to_path_buf(),
            key: root.key().to_owned(),
            depth,
            owner,
            inside_git,
            under_profile: self.ctx.targets().under_profile_key(root.key()),
            mtime,
            bucketize,
            depth1: None,
            depth2: None,
            deep: None,
        }
    }

    fn drain(&mut self, mut stack: Vec<Frame>) {
        let mut buf: Vec<DirEntry> = Vec::new();
        while let Some(f) = stack.pop() {
            if self.check_cancel(true) {
                return;
            }
            self.process_dir(f, &mut buf, &mut stack);
            if self.cancelled {
                return;
            }
        }
        if let Some(p) = self.progress {
            p.entries_seen.store(self.entries_seen, Ordering::Relaxed);
            p.bytes_seen.store(self.bytes_seen, Ordering::Relaxed);
        }
    }

    fn process_dir(&mut self, f: Frame, buf: &mut Vec<DirEntry>, stack: &mut Vec<Frame>) {
        buf.clear();
        if self.lister.list(&f.path, buf).is_err() {
            self.dir_errors += 1;
            self.with_item(f.owner, |m| m.unreadable_dirs += 1);
            return;
        }
        let mut owner = f.owner;
        let mut inside_git = f.inside_git;
        if buf.iter().any(|e| e.name.eq_ignore_ascii_case(".git")) {
            let rank = self.rank_of(owner);
            if f.under_profile && f.depth > 0 && rank > RANK_GIT {
                let same_path = matches!(owner, Owner::Item(i) if self.items.get(i as usize).is_some_and(|it| it.path == f.path));
                if same_path {
                    // 이 폴더 자신이 이미 항목(⑥·⑦·알 수 없음 묶음) — 순위가 앞선 ⑤ 로 바꾼다.
                    if let Owner::Item(i) = owner
                        && let Some(it) = self.items.get_mut(i as usize)
                    {
                        it.kind = ItemKind::Builtin(BuiltinRule::GitWorkFolder);
                        it.m.git_inside = false;
                    }
                } else {
                    owner = self.new_item(f.path.clone(), ItemKind::Builtin(BuiltinRule::GitWorkFolder), true, f.mtime, false);
                    if let (Owner::Item(i), Some(large)) = (owner, self.large.as_mut()) {
                        large.set_loc(i, Loc { d1: f.depth1, d2: f.depth2, deep: f.deep });
                    }
                }
                if let (Some(d1), Owner::Item(i)) = (f.depth1, owner)
                    && f.depth == 1
                    && let Some(large) = self.large.as_mut()
                    && let Some(d) = large.depth1.get_mut(d1 as usize)
                {
                    d.self_item = Some(i);
                }
                if let (Some(d2), Owner::Item(i)) = (f.depth2, owner)
                    && f.depth == 2
                    && let Some(large) = self.large.as_mut()
                    && let Some(d) = large.depth2.get_mut(d2 as usize)
                {
                    d.self_item = Some(i);
                }
                // 이 폴더 자신이 앱 데이터 펼침 노드인가(단계 L 노드는 깊이 2 + L 의 틀)
                if let (Some(dn), Owner::Item(i)) = (f.deep, owner)
                    && let Some(large) = self.large.as_mut()
                    && let Some(d) = large.deep.get_mut(dn as usize)
                    && f.depth == 2 + u32::from(d.level)
                {
                    d.self_item = Some(i);
                }
            } else if rank != RANK_GIT {
                self.with_item(owner, |m| m.git_inside = true);
            }
            inside_git = true;
        }
        let manifests = buf.iter().filter(|e| !e.is_dir()).fold(0u8, |acc, e| acc | manifest_bit(&lower_name(e)));
        let entries = std::mem::take(buf);
        for e in &entries {
            self.entries_seen += 1;
            if self.check_cancel(false) {
                break;
            }
            self.process_entry(&f, owner, inside_git, manifests, e, stack);
        }
        *buf = entries;
    }

    fn process_entry(&mut self, f: &Frame, owner: Owner, inside_git: bool, manifests: u8, e: &DirEntry, stack: &mut Vec<Frame>) {
        let name_lower = lower_name(e);
        let key = join_key(&f.key, &name_lower);
        if self.ctx.targets().is_excluded_key(&key) {
            self.with_item(owner, |m| m.protected_inside = true);
            return;
        }
        let path = f.path.join(&e.name);
        let local = if e.is_dir() || e.is_name_surrogate() { 0 } else { self.lister.local_size(&path, e) };
        let matched = self.ctx.targets().match_entry(&f.key, &key, &name_lower, e.is_dir(), local, manifests, f.under_profile);
        let owner_rank = self.rank_of(owner);
        let (eo, created) = match matched {
            Some(k) if k.rank() < owner_rank => {
                if k.rank() == RANK_CLOUD {
                    self.with_item(owner, |m| m.cloud_inside = true);
                } else if k.rank() <= RANK_USER_RULE {
                    self.with_item(owner, |m| m.protected_inside = true);
                }
                (self.new_item(path.clone(), k, e.is_dir(), e.last_write_ms, inside_git), true)
            }
            _ if owner == Owner::None && f.bucketize => {
                (self.new_item(path.clone(), ItemKind::Unknown, e.is_dir(), e.last_write_ms, inside_git), true)
            }
            _ => (owner, false),
        };
        self.touch(eo, e.last_write_ms);
        let depth1 = if f.depth == 0 && f.bucketize { self.register_depth1(&path, e, eo, created) } else { f.depth1 };
        let depth2 = match f.depth1 {
            Some(parent) if f.depth == 1 => self.register_depth2(parent, &path, e, eo, created),
            _ => f.depth2,
        };
        let deep = self.deep_for(f, &path, e, eo, created);
        if created
            && let (Owner::Item(i), Some(large)) = (eo, self.large.as_mut())
        {
            large.set_loc(i, Loc { d1: depth1, d2: depth2, deep });
        }
        if e.is_name_surrogate() {
            self.with_item(eo, |m| m.link_inside = true);
            self.surrogates_not_followed += 1;
            return;
        }
        let eo_rank = self.rank_of(eo);
        if e.is_dir() {
            self.with_item(eo, |m| m.dirs += 1);
            if e.has_recall_attrs() {
                // 비어 있는(내려받지 않은) 클라우드 폴더 — 열거하면 내려받는다. 들어가지 않는다.
                if eo_rank != RANK_CLOUD {
                    self.with_item(eo, |m| m.cloud_inside = true);
                }
                return;
            }
            if e.is_cloud_tagged() && eo_rank != RANK_CLOUD {
                self.with_item(eo, |m| m.cloud_inside = true);
            }
            stack.push(Frame {
                path,
                key,
                depth: f.depth + 1,
                owner: eo,
                inside_git,
                under_profile: f.under_profile,
                mtime: e.last_write_ms,
                bucketize: false,
                depth1,
                depth2,
                deep,
            });
        } else {
            if e.is_cloud_placeholder() && eo_rank != RANK_CLOUD {
                self.with_item(eo, |m| m.cloud_inside = true);
            }
            self.add_file(eo, local, e.last_write_ms);
            // 상한을 넘어 경로를 버린 항목의 파일은 분류 합계(`overflow_bytes`)에만 든다 — 폴더 누계·큰 파일 후보에 넣으면 같은
            // 바이트가 행으로 한 번 더 세진다(R3-D8: 중복 합산 0, 상한 규칙 그대로).
            if let Some(large) = self.large.as_mut()
                && !matches!(eo, Owner::Overflow(_))
            {
                if let Some(d) = depth1.and_then(|i| large.depth1.get_mut(i as usize)) {
                    d.total += local;
                    d.newest_ms = d.newest_ms.max(e.last_write_ms);
                }
                if let Some(d) = depth2.and_then(|i| large.depth2.get_mut(i as usize)) {
                    d.total += local;
                    d.newest_ms = d.newest_ms.max(e.last_write_ms);
                }
                for i in large.deep_chain(deep) {
                    if let Some(d) = large.deep.get_mut(i as usize) {
                        d.total += local;
                        d.newest_ms = d.newest_ms.max(e.last_write_ms);
                    }
                }
                let (owner_item, owner_kind) = match eo {
                    Owner::Item(i) => (Some(i), self.items.get(i as usize).map(|it| ItemKindOrd::of(it.kind))),
                    Owner::Overflow(k) => (None, Some(ItemKindOrd::of(k))),
                    Owner::None => (None, None),
                };
                let loc = Loc { d1: depth1, d2: depth2, deep };
                let cand = FileCand { size: local, path, mtime: e.last_write_ms, owner_item, owner_kind, own_item: created, loc };
                push_top(&mut large.files, large.n, cand);
            }
        }
    }

    /// `profile_large`: 루트 바로 아래 폴더를 하나씩 센다.
    fn register_depth1(&mut self, path: &Path, e: &DirEntry, eo: Owner, created: bool) -> Option<u32> {
        let large = self.large.as_mut()?;
        if !e.is_dir() {
            return None;
        }
        let self_item = match (eo, created) {
            (Owner::Item(i), true) if self.items.get(i as usize).is_some_and(|it| it.kind != ItemKind::Unknown) => Some(i),
            _ => None,
        };
        large.depth1.push(Depth1 { path: path.to_path_buf(), total: 0, newest_ms: e.last_write_ms, self_item });
        Some((large.depth1.len() - 1) as u32)
    }

    /// `profile_large`: 바로 아래 폴더(`parent`)의 바로 아래 폴더를 하나씩 센다(R3-D8 안 A).
    fn register_depth2(&mut self, parent: u32, path: &Path, e: &DirEntry, eo: Owner, created: bool) -> Option<u32> {
        let large = self.large.as_mut()?;
        if !e.is_dir() {
            return None;
        }
        let self_item = match (eo, created) {
            (Owner::Item(i), true) if self.items.get(i as usize).is_some_and(|it| it.kind != ItemKind::Unknown) => Some(i),
            _ => None,
        };
        let app_data = large.depth1.get(parent as usize).is_some_and(|d| super::is_app_data_parent(&d.path))
            && e.name.to_str().is_some_and(super::is_app_data_dir_name);
        large.depth2.push(Depth2 { parent, path: path.to_path_buf(), total: 0, newest_ms: e.last_write_ms, self_item, app_data });
        Some((large.depth2.len() - 1) as u32)
    }

    /// `profile_large`: 이 항목이 속한 앱 데이터 펼침 노드(E3 ⓓ-2). 앱 데이터 폴더(깊이 2 의 틀) 바로 아래 폴더는 단계 1 노드,
    /// 단계 L 노드 자신(깊이 2 + L 의 틀) 바로 아래 폴더는 L < [`super::APP_DATA_DEPTH`] 이면 단계 L+1 노드가 된다. 그 밖(파일·
    /// 더 깊은 폴더)은 틀의 노드를 물려받는다.
    fn deep_for(&mut self, f: &Frame, path: &Path, e: &DirEntry, eo: Owner, created: bool) -> Option<u32> {
        let large = self.large.as_ref()?;
        if !e.is_dir() {
            return f.deep;
        }
        let parent = if f.depth == 2 {
            f.depth2.filter(|d2| large.depth2.get(*d2 as usize).is_some_and(|d| d.app_data)).map(|d2| (DeepParent::Depth2(d2), 1u8))
        } else {
            f.deep
                .and_then(|p| large.deep.get(p as usize).map(|n| (p, n.level)))
                .filter(|(_, level)| *level < super::APP_DATA_DEPTH && f.depth == 2 + u32::from(*level))
                .map(|(p, level)| (DeepParent::Deep(p), level + 1))
        };
        let Some((parent, level)) = parent else { return f.deep };
        let self_item = match (eo, created) {
            (Owner::Item(i), true) if self.items.get(i as usize).is_some_and(|it| it.kind != ItemKind::Unknown) => Some(i),
            _ => None,
        };
        let large = self.large.as_mut()?;
        large.deep.push(DeepNode { parent, level, path: path.to_path_buf(), total: 0, newest_ms: e.last_write_ms, self_item });
        Some((large.deep.len() - 1) as u32)
    }
}

fn push_top(heap: &mut BinaryHeap<Reverse<FileCand>>, n: usize, cand: FileCand) {
    if n == 0 {
        return;
    }
    if heap.len() < n {
        heap.push(Reverse(cand));
    } else if heap.peek().is_some_and(|Reverse(min)| cand.size > min.size) {
        heap.pop();
        heap.push(Reverse(cand));
    }
}

/// 경로의 조상(부모부터 드라이브 루트까지) 어디에 `.git` 이 있는가 — `.git` 작업 트리 안 판정(§0).
pub fn ancestor_has_git(lister: &dyn Lister, p: &NormPath) -> bool {
    let mut cur = p.parent();
    while let Some(a) = cur {
        let probe = a.as_path().join(".git");
        if lister.exists_no_follow(&probe) {
            return true;
        }
        cur = a.parent();
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindError {
    NotFound,
    Os(i64),
}

/// 부모 폴더를 열거해 이름이 같은 항목을 찾는다(대소문자 정확 일치 먼저, 없으면 대소문자 무시). 항목을 열지 않으므로
/// `RECALL_ON_OPEN` 자리표시자도 안전하다. 반환 = (항목, 부모 안 매니페스트 비트).
pub fn find_entry(lister: &dyn Lister, parent: &NormPath, name: &str) -> Result<(DirEntry, u8), FindError> {
    let mut entries = Vec::new();
    lister.list(parent.as_path(), &mut entries).map_err(|e| {
        if e.is_not_found() { FindError::NotFound } else { FindError::Os(e.code().unwrap_or(0)) }
    })?;
    let manifests = entries.iter().filter(|e| !e.is_dir()).fold(0u8, |acc, e| acc | manifest_bit(&lower_name(e)));
    let lower = name.to_lowercase();
    let exact = entries.iter().position(|e| e.name.to_str() == Some(name));
    let idx = exact.or_else(|| entries.iter().position(|e| lower_name(e) == lower)).ok_or(FindError::NotFound)?;
    Ok((entries.swap_remove(idx), manifests))
}

/// 취소됨.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled;

/// 항목 하나를 스캔과 같은 규칙으로 다시 잰다(증서·재검증). `entry` = 부모 열거로 얻은 항목 자신. `.git` 작업 트리 안
/// 여부는 조상을 다시 본다.
pub fn measure_item(
    ctx: &RuleContext,
    lister: &dyn Lister,
    root: &NormPath,
    entry: &DirEntry,
    kind: ItemKind,
    cancel: Option<&CancelToken>,
) -> Result<ItemMeasure, Cancelled> {
    let mut eng = Engine::new(ctx, lister, cancel, None, super::ITEM_ROW_CAP);
    let owner = eng.walk_as_item(root, entry, kind);
    if eng.cancelled {
        return Err(Cancelled);
    }
    match owner {
        Owner::Item(i) => Ok(eng.items.get(i as usize).map(|it| it.m).unwrap_or_default()),
        _ => Ok(ItemMeasure::default()),
    }
}

/// 시스템 드라이브 루트에서 §3.4.1 C 의 파일·폴더(`pagefile.sys` 계열·`Windows.old`)를 찾아 항목으로. 드라이브 루트 자체는 걷지
/// 않는다. [R12-T5] `$Recycle.Bin` 은 더 걷지 않는다 — 휴지통은 고정 드라이브마다 셸 질의 값으로 `recycle_bin_empty` 항목이 된다
/// ([`push_recycle_drive`] — F-35.5, v1.1 표시 전용 `recycle_bin` 대체). 그 폴더 경로는 ① 표지로 남아 지우거나 옮기지 않는다.
pub(crate) fn walk_system_drive(eng: &mut Engine<'_>, drive: &NormPath) {
    let mut entries = Vec::new();
    if eng.lister.list(drive.as_path(), &mut entries).is_err() {
        eng.dir_errors += 1;
        return;
    }
    for e in entries {
        if eng.cancelled {
            return;
        }
        let name = lower_name(&e);
        let rule = if PAGEFILE_NAMES.contains(&name.as_str()) && !e.is_dir() {
            Some(BuiltinRule::PagefileFamily)
        } else if name == "windows.old" && e.is_dir() {
            Some(BuiltinRule::WindowsSystemDirs)
        } else {
            None
        };
        if let Some(rule) = rule
            && let Some(name_str) = e.name.to_str()
            && let Ok(p) = drive.join(name_str)
        {
            eng.walk_as_item(&p, &e, ItemKind::Builtin(rule));
        }
    }
}

/// [R12-T5] 폴더 **바로 아래 파일** 중 `rule`(썸네일 캐시·내 계정 충돌 덤프)의 이름 패턴에 맞는 것을 하나씩 항목으로(L-5 — 하위
/// 폴더는 열지 않는다). 폴더가 없으면 항목 0(D-6 "폴더가 있을 때만" · D-7 "위치가 비어 있으면 숨김"). 폴더 자신이 이름 대리 재분석
/// 지점·회수 속성(클라우드)이면 열거하지 않고 건너뛴다(L-5). 파일이 재분석 지점이면 항목은 되지만 `link_inside` 표식으로 선택 불가.
/// 판정은 규칙 일치표(`RuleTargets::match_entry`) 그대로 — 실행 직전 증서(`rules::prove_regenerable`)가 같은 조건을 다시 본다.
pub(crate) fn walk_direct_files(eng: &mut Engine<'_>, dir: &NormPath, rule: BuiltinRule) {
    let Some(parent) = dir.parent() else { return };
    let dir_entry = match find_entry(eng.lister, &parent, dir.file_name()) {
        Ok((e, _)) => e,
        Err(FindError::NotFound) => return,
        Err(FindError::Os(_)) => {
            eng.dir_errors += 1;
            return;
        }
    };
    if !dir_entry.is_dir() || dir_entry.is_name_surrogate() || dir_entry.has_recall_attrs() {
        if dir_entry.is_name_surrogate() {
            eng.surrogates_not_followed += 1;
        }
        return;
    }
    let mut entries = Vec::new();
    if eng.lister.list(dir.as_path(), &mut entries).is_err() {
        eng.dir_errors += 1;
        return;
    }
    let under_profile = eng.ctx.targets().under_profile_key(dir.key());
    for e in entries {
        if eng.cancelled || e.is_dir() {
            continue;
        }
        eng.entries_seen += 1;
        let name_lower = lower_name(&e);
        let key = join_key(dir.key(), &name_lower);
        if eng.ctx.targets().is_excluded_key(&key) {
            continue;
        }
        let Some(name_str) = e.name.to_str() else { continue };
        let Ok(p) = dir.join(name_str) else { continue };
        let size = if e.is_name_surrogate() { 0 } else { eng.lister.local_size(p.as_path(), &e) };
        let matched = eng.ctx.targets().match_entry(dir.key(), &key, &name_lower, false, size, 0, under_profile);
        if matched == Some(ItemKind::Builtin(rule)) {
            eng.walk_as_item(&p, &e, ItemKind::Builtin(rule));
        }
    }
}

/// [R12-T5] 휴지통 드라이브 하나(셸 질의 값)를 `recycle_bin_empty` 항목으로 싣는다 — 파일 시스템을 걷지 않는다. 경로 = 드라이브 루트
/// `X:\`(비우기 인자와 같은 글자), 크기 = `SHQUERYRBINFO.i64Size`, 항목 수는 `files` 칸에(행 문구가 쓴다).
pub(crate) fn push_recycle_drive(eng: &mut Engine<'_>, root: &str, bytes: u64, items: u64) {
    let owner = eng.push_stored(PathBuf::from(root), ItemKind::Builtin(BuiltinRule::RecycleBinEmpty), bytes, eng.ctx.now_ms);
    eng.with_item(owner, |m| m.files = items);
}

/// [`walk_path_as_item_checked`] 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PathWalk {
    /// 찾아서 걸었다(만든 항목 — 상한을 넘었으면 `Overflow`)
    Walked(Owner),
    /// 그 경로가 없다(항목 없음)
    Missing,
    /// 부모를 열거하지 못했다(`dir_errors` 에 셈)
    Failed,
}

/// 루트 경로를 항목으로 걷기 전에 그 항목 자신을 부모 열거로 찾는다.
pub(crate) fn walk_path_as_item(eng: &mut Engine<'_>, p: &NormPath, kind: ItemKind) {
    let _ = walk_path_as_item_checked(eng, p, kind);
}

/// [`walk_path_as_item`] + 무엇이 일어났는지(시스템 폴더 저장값 — `scan::system` 이 없음·실패를 가린다).
pub(crate) fn walk_path_as_item_checked(eng: &mut Engine<'_>, p: &NormPath, kind: ItemKind) -> PathWalk {
    let Some(parent) = p.parent() else { return PathWalk::Missing };
    match find_entry(eng.lister, &parent, p.file_name()) {
        Ok((entry, _)) => PathWalk::Walked(eng.walk_as_item(p, &entry, kind)),
        Err(FindError::NotFound) => PathWalk::Missing,
        Err(FindError::Os(_)) => {
            eng.dir_errors += 1;
            PathWalk::Failed
        }
    }
}
