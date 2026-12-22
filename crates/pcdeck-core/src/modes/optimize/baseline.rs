//! 기준 상태로 되돌리기의 값과 순수 계산 (03 F-18.11~F-18.14, R-048) — OS·DB 를 부르지 않는다.
//!
//! 기준 = 사용자가 [지금을 기준으로 저장] 을 누른 순간에 실행 중이던 프로그램의 **실행 파일 이름**(소문자, 중복 없음)과 그때의
//! 커밋 차지·사용 중 메모리·시각. 경로·창 제목·사용자 이름은 담지 않는다. 설정 내부 키 `optimize_baseline_json` 한 칸에 JSON 으로
//! 저장한다(빈 값 = 없음). 저장·미리보기·실행은 `engine/optimize_baseline.rs`.
//!
//! 이름 비교는 엔진의 다른 곳과 같은 ASCII 대소문자 무시다([`key_of`]). `.exe` 로 끝나지 않는 것(커널의 의사 프로세스 등)은 기준에도
//! 후보에도 넣지 않는다 — 닫을 수 있는 프로그램이 아니다.

use super::MemoryNow;
use crate::json::{self, Value};
use crate::modes::engine::ApplyOutcome;
use crate::modes::os::ProcInfo;
use crate::modes::validate::is_exe_name;
use std::collections::BTreeSet;

/// 저장 모양의 버전. 다른 버전은 읽지 않는다(기준 없음으로 다룬다).
pub const BASELINE_VERSION: i64 = 1;
/// 이름 수 상한 — 한 PC 의 서로 다른 실행 파일 이름은 보통 200개 안쪽이다.
pub const BASELINE_NAMES_MAX: usize = 1000;
/// 카드 한 장에 이름으로 보이는(= 닫을 수 있는) 프로그램 수의 상한. 이보다 많으면 나머지는 "외 N개" 로만 보이고 닫지 않는다.
pub const BASELINE_LINES_MAX: usize = 10;

/// 저장된 기준.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Baseline {
    pub saved_at_ms: i64,
    pub commit_bytes: Option<i64>,
    pub in_use_bytes: Option<i64>,
    /// 소문자 실행 파일 이름(정렬·중복 없음)
    pub names: BTreeSet<String>,
}

/// 비교용 이름.
pub fn key_of(exe_name: &str) -> String {
    exe_name.to_ascii_lowercase()
}

fn size_value(v: Option<&Value>) -> Result<Option<i64>, &'static str> {
    match v {
        Some(Value::Null) => Ok(None),
        Some(x) => x.as_i64().filter(|n| *n >= 0).map(Some).ok_or("size"),
        None => Err("missing"),
    }
}

impl Baseline {
    /// 지금 실행 중인 프로그램으로 만든다.
    pub fn capture(procs: &[ProcInfo], memory: &MemoryNow, now_ms: i64) -> Baseline {
        Baseline {
            saved_at_ms: now_ms,
            commit_bytes: memory.commit_bytes,
            in_use_bytes: memory.in_use_bytes(),
            names: procs.iter().filter(|p| is_exe_name(&p.exe_name)).map(|p| key_of(&p.exe_name)).collect(),
        }
    }

    pub fn to_json(&self) -> String {
        json::to_string(&Value::object([
            ("v", Value::from(BASELINE_VERSION)),
            ("saved_at_ms", Value::from(self.saved_at_ms)),
            ("commit_bytes", Value::from(self.commit_bytes)),
            ("in_use_bytes", Value::from(self.in_use_bytes)),
            ("names", Value::Array(self.names.iter().map(|n| Value::from(n.as_str())).collect())),
        ]))
    }

    /// 엄격한 해석 — 모르는 칸·빠진 칸·다른 버전·대문자·중복·경로·상한 초과는 모두 오류다(일부만 읽지 않는다: 기준에서 이름이
    /// 빠지면 그 프로그램이 "새로 켠 것" 으로 보인다).
    pub fn parse(text: &str) -> Result<Baseline, &'static str> {
        let Ok(Value::Object(o)) = json::parse(text) else { return Err("not an object") };
        const KEYS: [&str; 5] = ["v", "saved_at_ms", "commit_bytes", "in_use_bytes", "names"];
        if o.keys().any(|k| !KEYS.contains(&k.as_str())) {
            return Err("unknown key");
        }
        if o.get("v").and_then(Value::as_i64) != Some(BASELINE_VERSION) {
            return Err("version");
        }
        let saved_at_ms = o.get("saved_at_ms").and_then(Value::as_i64).filter(|t| *t > 0).ok_or("time")?;
        let commit_bytes = size_value(o.get("commit_bytes"))?;
        let in_use_bytes = size_value(o.get("in_use_bytes"))?;
        let list = o.get("names").and_then(Value::as_array).ok_or("names")?;
        if list.is_empty() || list.len() > BASELINE_NAMES_MAX {
            return Err("name count");
        }
        let mut names = BTreeSet::new();
        for v in list {
            let n = v.as_str().filter(|n| is_exe_name(n) && *n == key_of(n)).ok_or("name")?;
            if !names.insert(n.to_owned()) {
                return Err("duplicate name");
            }
        }
        Ok(Baseline { saved_at_ms, commit_bytes, in_use_bytes, names })
    }

    /// 기준에 없는, 지금 실행 중인 프로그램 이름(이름마다 하나, 처음 본 표기 그대로).
    pub fn newcomers(&self, procs: &[ProcInfo]) -> Vec<String> {
        let mut seen = BTreeSet::new();
        procs
            .iter()
            .filter(|p| is_exe_name(&p.exe_name))
            .filter(|p| {
                let k = key_of(&p.exe_name);
                !self.names.contains(&k) && seen.insert(k)
            })
            .map(|p| p.exe_name.clone())
            .collect()
    }
}

/// 카드에 보이는 기준 한 줄의 재료(이름 목록은 싣지 않는다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BaselineSummary {
    pub saved_at_ms: i64,
    pub commit_bytes: Option<i64>,
    pub in_use_bytes: Option<i64>,
    pub name_count: u32,
}

impl From<&Baseline> for BaselineSummary {
    fn from(b: &Baseline) -> BaselineSummary {
        BaselineSummary {
            saved_at_ms: b.saved_at_ms,
            commit_bytes: b.commit_bytes,
            in_use_bytes: b.in_use_bytes,
            name_count: b.names.len() as u32,
        }
    }
}

/// 닫을 수 있는 새 프로그램 한 줄(이름 단위). 미리보기에 있는 줄은 모두 닫을 수 있는 것이다 — 나머지는 [`BaselineSkipped`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaselineLine {
    pub exe_name: String,
    /// 그 이름의 프로세스 커밋 합
    pub commit_bytes: i64,
}

/// 새로 켜졌지만 건드리지 않는 프로그램 수(이름 단위, 이유별).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BaselineSkipped {
    /// 보호 목록·행동·관계(판정 실패 포함)
    pub protected: u32,
    /// 화면에 보이는 창이 없음(백그라운드 — 정상 종료 요청을 받을 창이 없다)
    pub no_window: u32,
    /// 관리자 권한·다른 사용자
    pub permission: u32,
}

impl BaselineSkipped {
    pub fn total(&self) -> u32 {
        self.protected + self.no_window + self.permission
    }
}

/// 기준 상태 미리보기 (F-18.12 — 아무것도 실행하지 않고 DB 에도 쓰지 않는다).
#[derive(Clone, Debug, PartialEq)]
pub struct BaselinePreview {
    pub baseline: BaselineSummary,
    /// 커밋 큰 순, 최대 [`BASELINE_LINES_MAX`]. **여기 있는 이름만** 닫을 수 있다(토큰이 이 목록에 묶인다)
    pub lines: Vec<BaselineLine>,
    /// 닫을 수 있지만 카드에 자리가 없어 보이지 않는 수 — 이번 실행에서 닫지 않는다
    pub hidden: u32,
    pub skipped: BaselineSkipped,
    /// 앞선 ②·기준 실행이 아직 적용 중 — 이번 실행이 기록되면 그 실행은 끝나고 [되돌리기] 는 이번 실행 것이 된다
    pub replaces_run: bool,
    /// 보일 줄이 없으면 `None`
    pub token: Option<String>,
    pub memory: MemoryNow,
}

/// 이어서 하는 ① 을 건너뛴 이유.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrimSkip {
    /// 회의·녹화 중이거나 그 판정을 못 함(F-18.10)
    Meeting,
    /// [수업]·[녹화] 가 켜져 있음 — 그 모드 이름
    ModeActive(String),
    /// 줄일 프로그램이 없음
    Nothing,
    /// 그 밖의 오류(엔진 바쁨·OS·DB) — IF-06 오류 이름
    Failed(&'static str),
}

impl TrimSkip {
    pub fn code(&self) -> &'static str {
        match self {
            TrimSkip::Meeting => "meeting",
            TrimSkip::ModeActive(_) => "mode_active",
            TrimSkip::Nothing => "nothing",
            TrimSkip::Failed(_) => "failed",
        }
    }
}

/// 이어서 한 ① 의 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrimPart {
    Ran { outcome: ApplyOutcome, recheck_due_at_ms: Option<i64> },
    Skipped(TrimSkip),
}

/// 기준 상태 실행 결과 (F-18.13).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaselineApplied {
    pub baseline: BaselineSummary,
    /// 닫기 실행 — `active`, [되돌리기] 대상
    pub close: ApplyOutcome,
    pub trim: TrimPart,
    pub total_phys_bytes: Option<i64>,
}

impl BaselineApplied {
    /// 마지막 (커밋 차지, 가용) — ① 까지 했으면 그 뒤 값, 아니면 닫기 뒤 값.
    pub fn after(&self) -> (Option<i64>, Option<i64>) {
        match &self.trim {
            TrimPart::Ran { outcome, .. } => (outcome.commit_after, outcome.avail_after),
            TrimPart::Skipped(_) => (self.close.commit_after, self.close.avail_after),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(name: &str) -> ProcInfo {
        ProcInfo { pid: 1, ppid: 0, exe_name: name.into(), created: Some(1), commit_bytes: Some(1), access_denied: false }
    }

    fn memory() -> MemoryNow {
        MemoryNow { commit_bytes: Some(10), avail_phys_bytes: Some(3), total_phys_bytes: Some(8) }
    }

    #[test]
    fn capture_keeps_only_lowercase_unique_exe_names_and_round_trips() {
        let b = Baseline::capture(&[proc("Chrome.EXE"), proc("chrome.exe"), proc("System"), proc("한글앱.exe")], &memory(), 77);
        assert_eq!(b.names.iter().map(String::as_str).collect::<Vec<_>>(), ["chrome.exe", "한글앱.exe"]);
        assert_eq!((b.saved_at_ms, b.commit_bytes, b.in_use_bytes), (77, Some(10), Some(5)));
        assert_eq!(Baseline::parse(&b.to_json()), Ok(b));
        let unknown = Baseline::capture(&[proc("a.exe")], &MemoryNow::default(), 1);
        assert_eq!(Baseline::parse(&unknown.to_json()), Ok(unknown), "읽지 못한 메모리 값은 null 로 남는다");
    }

    #[test]
    fn broken_values_are_refused_as_a_whole() {
        let ok = r#"{"v":1,"saved_at_ms":5,"commit_bytes":1,"in_use_bytes":null,"names":["a.exe"]}"#;
        assert!(Baseline::parse(ok).is_ok());
        for bad in [
            "",
            "[]",
            "{",
            r#"{"v":2,"saved_at_ms":5,"commit_bytes":1,"in_use_bytes":1,"names":["a.exe"]}"#,
            r#"{"saved_at_ms":5,"commit_bytes":1,"in_use_bytes":1,"names":["a.exe"]}"#,
            r#"{"v":1,"saved_at_ms":0,"commit_bytes":1,"in_use_bytes":1,"names":["a.exe"]}"#,
            r#"{"v":1,"saved_at_ms":5,"commit_bytes":-1,"in_use_bytes":1,"names":["a.exe"]}"#,
            r#"{"v":1,"saved_at_ms":5,"in_use_bytes":1,"names":["a.exe"]}"#,
            r#"{"v":1,"saved_at_ms":5,"commit_bytes":1,"in_use_bytes":1,"names":[]}"#,
            r#"{"v":1,"saved_at_ms":5,"commit_bytes":1,"in_use_bytes":1,"names":["A.exe"]}"#,
            r#"{"v":1,"saved_at_ms":5,"commit_bytes":1,"in_use_bytes":1,"names":["a.exe","a.exe"]}"#,
            r#"{"v":1,"saved_at_ms":5,"commit_bytes":1,"in_use_bytes":1,"names":["c:\\x\\a.exe"]}"#,
            r#"{"v":1,"saved_at_ms":5,"commit_bytes":1,"in_use_bytes":1,"names":[1]}"#,
            r#"{"v":1,"saved_at_ms":5,"commit_bytes":1,"in_use_bytes":1,"names":["a.exe"],"path":"x"}"#,
        ] {
            assert!(Baseline::parse(bad).is_err(), "거부해야 함: {bad}");
        }
        let names: Vec<String> = (0..=BASELINE_NAMES_MAX).map(|i| format!("\"a{i}.exe\"")).collect();
        let many = format!(r#"{{"v":1,"saved_at_ms":5,"commit_bytes":1,"in_use_bytes":1,"names":[{}]}}"#, names.join(","));
        assert_eq!(Baseline::parse(&many), Err("name count"));
    }

    #[test]
    fn newcomers_ignore_case_and_non_programs() {
        let b = Baseline::capture(&[proc("a.exe")], &memory(), 1);
        assert_eq!(b.newcomers(&[proc("A.EXE"), proc("New.exe"), proc("new.EXE"), proc("Registry")]), ["New.exe"]);
    }
}
