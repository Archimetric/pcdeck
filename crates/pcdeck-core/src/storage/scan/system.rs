//! 시스템 폴더 합계의 마지막 측정값 (R3-D8 · R3-D2, CTO 결정 2026-11-15).
//!
//! 왜: U-34 재측정(T7B §7.5)에서 `rules` 스캔 162.8초 중 시스템 폴더(`%WINDIR%`·Program Files·Program Files (x86)) 걷기가
//! 데운 캐시로도 58.8초(41%)였다. 그 합계는 정리 대상이 아니고(① 표시만) 하루 사이에 크게 바뀌지 않으므로 `rules` 스캔마다
//! 걷지 않는다:
//!
//! - `rules` 스캔: 저장값이 **지금 시스템 대상과 같은 목록**(경로 열쇠 해시 일치)이면 걷지 않고 그 값을 항목으로 싣는다(행 문구에
//!   "n시간 전에 잰 값"). 값이 없거나 대상이 바뀌었으면 지금처럼 걷고, 스캔이 끝까지 가면(취소 아님) 잰 값을 저장한다.
//! - 24시간 느린 큐(`storage::job` 의 예약 틱 — 원장 점검과 같은 방식): 저장값의 측정 시각 + 24시간이 되면 작업 잠금(`scan`)을
//!   잡고 배경 우선순위 스레드에서 그 폴더들만 다시 재 저장한다. 저장값이 없으면 예약하지 않는다(첫 `rules` 스캔이 잰다).
//!
//! 자리 = 기존 `settings` 테이블의 내부 키 하나([`STORAGE_SYSTEM_SIZES_KEY`] — `quarantine_check_state` 와 같은 꼴, 스키마
//! 변경 0). 값에는 경로 글자를 넣지 않는다(경로 열쇠의 FNV-1a 64비트 해시만). 깨진 값·모르는 판 = 값 없음(다시 걷는 쪽 —
//! 틀린 값을 싣지 않는다). 쓰기 실패는 무시(다음 `rules` 스캔이 다시 걷는다 — 시간이 더 들 뿐).

use super::cancel::{CancelToken, Progress};
use super::engine::{Engine, Owner, PathWalk, walk_path_as_item_checked};
use super::lister::Lister;
use crate::settings::defs::{CONSUMER_STORAGE, STORAGE_SYSTEM_SIZES_KEY, def};
use crate::storage::pathguard::NormPath;
use crate::storage::rules::{BuiltinRule, ItemKind, RuleContext};
use rusqlite::{Connection, OptionalExtension, params};

/// 저장값을 다시 재는 주기(느린 큐) — 원장 점검과 같은 24시간.
pub const REFRESH_INTERVAL_MS: i64 = 24 * 3_600_000;

/// 시스템 대상 하나의 측정값.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemSize {
    /// 경로 소문자 열쇠의 FNV-1a 64비트 해시(경로 글자는 저장하지 않는다)
    pub path_hash: u64,
    pub bytes: u64,
    /// 그 폴더 안 가장 최근 수정 시각(행의 `last_modified_at_ms`)
    pub newest_ms: i64,
    /// 잴 때 그 폴더가 있었는가(없었으면 항목을 만들지 않는다 — 걸었을 때와 같게)
    pub present: bool,
}

/// 시스템 폴더 합계 한 벌.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemSizes {
    pub measured_at_ms: i64,
    pub entries: Vec<SystemSize>,
}

/// 스캔이 시스템 폴더 합계를 어떻게 얻었나(경로 없음 — 진단·시험).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemSizesUse {
    /// `rules` 범위가 아니다(또는 시스템 대상 0개)
    NotApplicable,
    /// 걸었다. `saved` = 저장값을 새로 썼는가(취소·쓰기 실패면 거짓)
    Measured { saved: bool },
    /// 걷지 않고 저장값을 실었다
    Stored { measured_at_ms: i64 },
}

/// 경로 소문자 열쇠의 FNV-1a 64비트 해시.
pub fn path_hash(key: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in key.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

impl SystemSizes {
    /// 지금 시스템 대상 목록과 정확히 같은 대상의 값인가(개수·해시 모두).
    pub fn covers(&self, targets: &[NormPath]) -> bool {
        self.entries.len() == targets.len() && targets.iter().all(|t| self.get(t).is_some())
    }

    pub fn get(&self, target: &NormPath) -> Option<&SystemSize> {
        let h = path_hash(target.key());
        self.entries.iter().find(|e| e.path_hash == h)
    }

    /// 측정 뒤 지난 시간(시간 단위, 버림 — 시계가 거꾸로 갔으면 0).
    pub fn age_hours(&self, now_ms: i64) -> i64 {
        now_ms.saturating_sub(self.measured_at_ms).max(0) / 3_600_000
    }

    /// 다음 느린 큐 시각: 측정 + 24시간, 단 `not_before` 보다 이르지 않게.
    pub fn refresh_due_at(&self, not_before: i64) -> i64 {
        self.measured_at_ms.saturating_add(REFRESH_INTERVAL_MS).max(not_before)
    }
}

/// 저장 모양: `v1;<측정 ms>;<해시 16진 16자>,<바이트>,<최근 수정 ms>,<있음 1|0>;…`(모든 수 0 이상).
pub fn format(s: &SystemSizes) -> String {
    let mut out = format!("v1;{}", s.measured_at_ms.max(0));
    for e in &s.entries {
        out.push_str(&format!(";{:016x},{},{},{}", e.path_hash, e.bytes, e.newest_ms.max(0), u8::from(e.present)));
    }
    out
}

/// [`format`] 의 역. 모양이 하나라도 어긋나면 `None`(값 없음으로 — 다시 걷는다).
pub fn parse(v: &str) -> Option<SystemSizes> {
    let mut parts = v.split(';');
    if parts.next()? != "v1" {
        return None;
    }
    let measured_at_ms = parts.next()?.parse::<i64>().ok().filter(|t| *t >= 0)?;
    let mut entries = Vec::new();
    for p in parts {
        let mut f = p.split(',');
        let (h, b, n, pr) = (f.next()?, f.next()?, f.next()?, f.next()?);
        if f.next().is_some() || h.len() != 16 {
            return None;
        }
        let present = match pr {
            "1" => true,
            "0" => false,
            _ => return None,
        };
        let path_hash = u64::from_str_radix(h, 16).ok()?;
        let bytes = b.parse::<u64>().ok()?;
        let newest_ms = n.parse::<i64>().ok().filter(|t| *t >= 0)?;
        if entries.iter().any(|e: &SystemSize| e.path_hash == path_hash) {
            return None;
        }
        entries.push(SystemSize { path_hash, bytes, newest_ms, present });
    }
    Some(SystemSizes { measured_at_ms, entries })
}

/// 저장값 읽기(없음·읽기 실패·깨진 값 = `None`).
pub fn load(conn: &Connection) -> Option<SystemSizes> {
    let v: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE setting_key = ?1", params![STORAGE_SYSTEM_SIZES_KEY], |r| r.get(0))
        .optional()
        .ok()
        .flatten();
    v.as_deref().and_then(parse)
}

/// 저장값 쓰기. 반환 = 썼는가(모양 검사 실패·DB 오류면 거짓 — 다음 `rules` 스캔이 다시 걷는다).
pub fn save(conn: &Connection, s: &SystemSizes, now: i64) -> bool {
    let value = format(s);
    if def(STORAGE_SYSTEM_SIZES_KEY).is_none_or(|d| (d.validate)(&value).is_err()) {
        return false;
    }
    conn.execute(
        "INSERT INTO settings (setting_key, value, updated_at_ms, consumer, applied_at_ms, applied_by) \
         VALUES (?1, ?2, ?3, ?4, ?3, ?4) \
         ON CONFLICT(setting_key) DO UPDATE SET value = excluded.value, updated_at_ms = excluded.updated_at_ms, \
         consumer = excluded.consumer, applied_at_ms = excluded.applied_at_ms, applied_by = excluded.applied_by",
        params![STORAGE_SYSTEM_SIZES_KEY, value, now, CONSUMER_STORAGE],
    )
    .is_ok()
}

/// 지금 `rules` 스캔이 시스템 폴더로 걷는 대상(`rules_targets` 의 ① 폴더 — 항상 제외·겹침 정리 뒤).
pub fn targets(ctx: &RuleContext, lister: &dyn Lister) -> Vec<NormPath> {
    super::rules_targets(ctx, lister).into_iter().filter(|t| is_system_target(t)).map(|t| t.path).collect()
}

pub(super) fn is_system_target(t: &super::RulesTarget) -> bool {
    matches!(t.how, super::RulesWalk::Item(ItemKind::Builtin(BuiltinRule::WindowsSystemDirs)))
}

/// 엔진이 이 대상을 걸은 결과를 저장값 한 칸으로(`rules` 스캔이 걷는 경우 — 끝나면 [`save`]). 부모를 열거하지 못했으면
/// `None`(그 판은 저장하지 않는다 — 다음 `rules` 스캔이 다시 걷는다). 상한을 넘어 경로를 버린 항목도 `None`(값을 모른다).
pub(super) fn entry_of(eng: &Engine<'_>, walk: PathWalk, target: &NormPath) -> Option<SystemSize> {
    let path_hash = path_hash(target.key());
    match walk {
        PathWalk::Walked(Owner::Item(i)) => {
            let m = eng.items.get(i as usize)?.m;
            Some(SystemSize { path_hash, bytes: m.bytes, newest_ms: m.newest_ms.max(0), present: true })
        }
        PathWalk::Missing => Some(SystemSize { path_hash, bytes: 0, newest_ms: 0, present: false }),
        PathWalk::Walked(_) | PathWalk::Failed => None,
    }
}

/// 느린 큐 결과(경로 없음).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshOutcome {
    /// 재고 저장했다
    Saved { targets: usize, elapsed_ms: u64 },
    /// 재긴 했지만 저장하지 못했다(DB·대상 열거 실패)
    NotSaved,
    /// 취소됐다(저장값 그대로)
    Cancelled,
    /// 시스템 대상이 없다
    NoTargets,
}

/// 느린 큐 본체 — **이 함수를 부른 스레드**를 배경 모드로 두고(스캔과 같은 [`super::thread::ThreadSetup`]) 시스템 대상만 걸어
/// 저장한다. 작업 잠금은 호출자(`storage::job`)가 쥔다. 파일 내용을 열지 않는다(스캔과 같은 열거·속성만).
pub fn refresh(conn: &Connection, ctx: &RuleContext, cancel: &CancelToken, progress: &Progress) -> RefreshOutcome {
    let setup = super::thread::ThreadSetup::enter();
    let r = refresh_with(conn, ctx, &super::lister::OsLister, cancel, progress);
    drop(setup);
    r
}

/// [`refresh`] 의 열거 계층 주입 판(시험). 스레드 준비는 하지 않는다.
pub fn refresh_with(
    conn: &Connection,
    ctx: &RuleContext,
    lister: &dyn Lister,
    cancel: &CancelToken,
    progress: &Progress,
) -> RefreshOutcome {
    let started = std::time::Instant::now();
    let list = targets(ctx, lister);
    if list.is_empty() {
        return RefreshOutcome::NoTargets;
    }
    let mut eng = Engine::new(ctx, lister, Some(cancel), Some(progress), super::ITEM_ROW_CAP);
    let mut entries = Vec::with_capacity(list.len());
    for t in &list {
        let walk = walk_path_as_item_checked(&mut eng, t, ItemKind::Builtin(BuiltinRule::WindowsSystemDirs));
        if eng.cancelled {
            return RefreshOutcome::Cancelled;
        }
        match entry_of(&eng, walk, t) {
            Some(e) => entries.push(e),
            None => return RefreshOutcome::NotSaved,
        }
    }
    let measured_at_ms = ctx.now_ms.saturating_add(i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX));
    let sizes = SystemSizes { measured_at_ms, entries };
    if save(conn, &sizes, measured_at_ms) {
        RefreshOutcome::Saved { targets: list.len(), elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX) }
    } else {
        RefreshOutcome::NotSaved
    }
}

/// 저장값을 실은 행의 문구 덧붙임(경로 없음, 한국어 — 시험 호환).
pub fn stored_note_ko(age_hours: i64) -> String {
    let mut e = crate::storage::explain::Explain::default();
    push_stored_note(&mut e, age_hours);
    crate::storage::explain::render(&e.encode(), crate::i18n::Lang::Ko)
}

/// 저장값을 실은 행에 "크기는 N시간 전에 잰 값" 조각을 덧붙인다(키 + 숫자 — 응답의 `stored_age_hours` 가 이 숫자를 읽는다).
pub fn push_stored_note(e: &mut crate::storage::explain::Explain, age_hours: i64) {
    use crate::i18n::table::resp_storage as rs;
    if age_hours <= 0 {
        e.push(rs::EX_STORED_WITHIN);
    } else {
        e.push_with(rs::EX_STORED_AGO, &[("age_hours", age_hours)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_parse_round_trip_and_rejects_bad_shapes() {
        let s = SystemSizes {
            measured_at_ms: 1_700_000_000_000,
            entries: vec![
                SystemSize { path_hash: path_hash(r"c:\windows"), bytes: 30 << 30, newest_ms: 5, present: true },
                SystemSize { path_hash: 1, bytes: 0, newest_ms: 0, present: false },
            ],
        };
        let v = format(&s);
        assert!(v.starts_with("v1;1700000000000;"));
        assert!(!v.contains('\\') && !v.contains(':'), "경로 글자 없음: {v}");
        assert_eq!(parse(&v), Some(s.clone()));
        assert!((def(STORAGE_SYSTEM_SIZES_KEY).unwrap().validate)(&v).is_ok());
        for bad in ["", "v2;1", "v1", "v1;-1", "v1;1;zz,1,1,1", "v1;1;0000000000000001,1,1", "v1;1;0000000000000001,1,1,1,1",
            "v1;1;0000000000000001,1,1,2", "v1;1;0000000000000001,1,1,1;0000000000000001,2,2,1", "v1;1;1,1,1,1"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert_eq!(parse("v1;7"), Some(SystemSizes { measured_at_ms: 7, entries: vec![] }));
    }

    #[test]
    fn ages_and_due() {
        let s = SystemSizes { measured_at_ms: 10 * 3_600_000, entries: vec![] };
        assert_eq!(s.age_hours(10 * 3_600_000 + 3_599_999), 0);
        assert_eq!(s.age_hours(13 * 3_600_000), 3);
        assert_eq!(s.age_hours(0), 0, "시계가 거꾸로");
        assert_eq!(s.refresh_due_at(0), 34 * 3_600_000);
        assert_eq!(s.refresh_due_at(i64::MAX), i64::MAX);
        assert!(stored_note_ko(0).contains("1시간 안에"));
        assert!(stored_note_ko(5).contains("5시간 전에 잰 값"));
    }
}
