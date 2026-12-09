//! 되돌림 기록(D-5 ②, CTO 확정 C-2) — `<데이터 폴더>\claude-hook\undo-<시각>-<순번>.json`.
//!
//! **원본 전체 사본을 만들지 않는다**(설정 `env` 에 비밀이 있을 수 있음 — 개발 규칙 §16 ④). 기록에는 대상 경로, 원본 해시 H0,
//! 바뀐 뒤 해시 H1, 그리고 **우리가 바꾼 범위**(층별 편집: 위치·지운 글·넣은 글)만 있다. 지운 글은 ① 빈 컨테이너 안의
//! 공백 ② 사용자가 고른 이전 위치 pcdeck 항목(+ 그 앞뒤 쉼표·공백)뿐이다.
//!
//! 기록은 지우지 않는다(삭제 금지). 같은 이름이 있으면 새로 만들지 않고 실패한다(덮어쓰지 않음).

use super::edit::Edit;
use crate::json::{self, Object, Value};

pub const RECORD_VERSION: i64 = 1;
pub const DIR_NAME: &str = "claude-hook";
pub const PREFIX: &str = "undo-";
/// 기록 하나의 크기 상한(읽을 때).
pub const MAX_RECORD_BYTES: u64 = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordKind {
    Install,
    Remove,
}

impl RecordKind {
    pub fn as_str(self) -> &'static str {
        match self {
            RecordKind::Install => "install",
            RecordKind::Remove => "remove",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UndoRecord {
    pub kind: RecordKind,
    /// 대상 설정 파일 절대 경로
    pub target: String,
    /// 설치 전 파일이 없었음(뼈대 `{}` 를 만든 뒤 병합)
    pub original_absent: bool,
    /// 바꾸기 전 해시(원본 — 없었으면 뼈대)
    pub h0: String,
    /// 바꾼 뒤 해시
    pub h1: String,
    pub created_at_ms: i64,
    /// 기록 시점의 중계기 경로
    pub exe: String,
    pub layers: Vec<Vec<Edit>>,
}

impl UndoRecord {
    pub fn file_name(&self, seq: u32) -> String {
        format!("{PREFIX}{}-{seq}.json", self.created_at_ms)
    }

    pub fn to_json(&self) -> String {
        let layers = self
            .layers
            .iter()
            .map(|l| {
                Value::Array(
                    l.iter()
                        .map(|e| {
                            Value::object([
                                ("at", Value::from(i64::try_from(e.at).unwrap_or(i64::MAX))),
                                ("removed", Value::from(e.removed.as_str())),
                                ("inserted", Value::from(e.inserted.as_str())),
                            ])
                        })
                        .collect(),
                )
            })
            .collect::<Vec<_>>();
        json::to_string(&Value::object([
            ("v", Value::from(RECORD_VERSION)),
            ("kind", Value::from(self.kind.as_str())),
            ("target", Value::from(self.target.as_str())),
            ("original_absent", Value::from(self.original_absent)),
            ("h0", Value::from(self.h0.as_str())),
            ("h1", Value::from(self.h1.as_str())),
            ("created_at_ms", Value::from(self.created_at_ms)),
            ("exe", Value::from(self.exe.as_str())),
            ("layers", Value::Array(layers)),
        ]))
    }

    pub fn parse(text: &str) -> Option<UndoRecord> {
        let v = json::parse(text).ok()?;
        let o: &Object = v.as_object()?;
        if o.get("v")?.as_i64()? != RECORD_VERSION {
            return None;
        }
        let kind = match o.get("kind")?.as_str()? {
            "install" => RecordKind::Install,
            "remove" => RecordKind::Remove,
            _ => return None,
        };
        let s = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_owned);
        let mut layers = Vec::new();
        for l in o.get("layers")?.as_array()? {
            let mut edits = Vec::new();
            for e in l.as_array()? {
                edits.push(Edit {
                    at: usize::try_from(e.get("at")?.as_i64()?).ok()?,
                    removed: e.get("removed")?.as_str()?.to_owned(),
                    inserted: e.get("inserted")?.as_str()?.to_owned(),
                });
            }
            layers.push(edits);
        }
        Some(UndoRecord {
            kind,
            target: s("target")?,
            original_absent: o.get("original_absent")?.as_bool()?,
            h0: s("h0")?,
            h1: s("h1")?,
            created_at_ms: o.get("created_at_ms")?.as_i64()?,
            exe: s("exe")?,
            layers,
        })
    }
}

/// 이름에서 정렬 열쇠(시각, 순번). 우리 이름 규칙이 아니면 `None`.
pub fn name_key(name: &str) -> Option<(i64, u32)> {
    let rest = name.strip_prefix(PREFIX)?.strip_suffix(".json")?;
    let (t, s) = rest.split_once('-')?;
    Some((t.parse().ok()?, s.parse().ok()?))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let r = UndoRecord {
            kind: RecordKind::Install,
            target: r"C:\t\settings.json".into(),
            original_absent: false,
            h0: "aa".into(),
            h1: "bb".into(),
            created_at_ms: 5,
            exe: r"C:\x\pcdeck-hook.exe".into(),
            layers: vec![vec![Edit { at: 3, removed: String::new(), inserted: ",\n  {\"한\":1}".into() }]],
        };
        assert_eq!(UndoRecord::parse(&r.to_json()), Some(r.clone()));
        assert_eq!(name_key(&r.file_name(7)), Some((5, 7)));
        assert_eq!(name_key("undo-x-1.json"), None);
        assert_eq!(name_key("other.json"), None);
    }
}
