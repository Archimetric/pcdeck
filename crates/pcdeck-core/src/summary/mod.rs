//! 요약 내보내기 (F-17 — 03 `[R6 S2]` 줄·SPEC-R6 §6, 필드 이름의 원본 = 04 §8.2).
//!
//! 친구 PC 의 개수·합계 요약을 UTF-8 JSON 한 개로 만들어 사용자가 **미리 보고** 저장하게 한다. 앱은 이 파일을 어디에도 보내지 않는다 —
//! 이 모듈에는 네트워크 코드가 없다(전달은 사용자가 메신저·이메일로 직접 한다).
//!
//! | 파일 | 내용 |
//! |---|---|
//! | [`fields`] | **허용 목록 상수 표 하나**(44개 필드 · 같은 질의의 이름 묶음 + 계산 함수) — 파일에는 이 표의 필드만 들어간다 |
//! | [`query`] | 필드별 값 계산 — 04 의 질의(Q-nn)를 읽기 전용으로(최근 7일 창 등), 근거가 없으면 `null` |
//! | [`vocab`] | 닫힌 어휘(맵 키·글자 값)·모양 검사·[`vocab::audit`](만들어진 JSON 을 표와 별개로 한 번 더 훑는다) |
//! | [`alias`] | 별칭 규칙(글자·숫자·`-`·`_`·공백, NFC, 1~24자, 기본 `pc1`) — 데이터에서 온 글자가 파일에 그대로 들어가는 유일한 길 |
//! | [`store`] | 미리보기 보관 — 만든 바이트열을 1회용·5분 만료 토큰과 함께 쥔다(저장은 그 바이트열 그대로) |
//! | [`save`] | 저장 위치 판정(데이터 폴더 안 거부) + 같은 폴더 임시 파일 → 이름 바꾸기 + 기본 파일 이름 |
//!
//! 규칙:
//! - **읽기 전용**: 값 계산은 읽기 트랜잭션 하나 안에서 `SELECT` 만 한다. DB 에 쓰는 것은 저장이 끝난 뒤의 `summary_exported` 한 행뿐이다
//!   ([`save::log_exported`]).
//! - **담지 않는 것**(03 F-17.2): 경로·프로그램 이름·메모·곡 제목·세션 이름·폴더·기기 이름·주소·MAC·키·토큰·6자리 코드·계측 원시 값.
//!   글자 칸은 값으로 읽지 않고, 맵 키·글자 값은 닫힌 어휘뿐이다([`vocab`]).
//! - 이 명령은 대시보드에서만 들어온다(`ipc/summary.rs` — 기기 간 메시지 처리기에는 대응 경로가 없다).

pub mod alias;
pub mod fields;
pub mod query;
pub mod save;
pub mod store;
pub mod vocab;

use crate::json::{self, Object, Value};
use alias::Alias;
use fields::Group;
use query::Ctx;
use rusqlite::Connection;
use std::fmt;

/// 파일 형식 번호(`report_version`, `summary_exported.report_version`).
pub const REPORT_VERSION: i64 = 1;
/// 요약 창 길이(일) — `summary_exported.window_days`.
pub const WINDOW_DAYS: i64 = 7;
const DAY_MS: i64 = 86_400_000;

/// 만들어진 요약 — 미리보기에 보이고 저장되는 바이트열 그대로.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    text: String,
}

impl Report {
    /// UTF-8 JSON 글자(들여쓰기 2칸, 끝에 줄바꿈 하나, BOM 없음).
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn bytes(&self) -> &[u8] {
        self.text.as_bytes()
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.text.into_bytes()
    }
}

#[derive(Debug)]
pub enum SummaryError {
    /// 읽기 질의 실패
    Db(rusqlite::Error),
    /// 값의 개수가 이름의 개수와 다르다(표·계산 함수 불일치 — 만들지 않는다)
    Arity { first_name: &'static str },
    /// 만들어진 JSON 이 닫힌 어휘 검사에 걸림
    Vocab(vocab::AuditError),
}

impl fmt::Display for SummaryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SummaryError::Db(e) => write!(f, "could not read the summary ({e})"),
            SummaryError::Arity { first_name } => write!(f, "summary table mismatch ({first_name})"),
            SummaryError::Vocab(e) => write!(f, "summary failed the closed vocabulary check ({e})"),
        }
    }
}

impl std::error::Error for SummaryError {}

impl From<rusqlite::Error> for SummaryError {
    fn from(e: rusqlite::Error) -> Self {
        SummaryError::Db(e)
    }
}

/// 요약을 만든다(최근 7일). 허용 목록은 [`fields::FIELDS`] 하나뿐이다.
pub fn build(conn: &Connection, alias: &Alias, now_ms: i64) -> Result<Report, SummaryError> {
    build_with(conn, alias, now_ms, fields::FIELDS, true)
}

/// 허용 목록을 받아 만든다. `audit` 가 참이면 만든 값을 [`vocab::audit`] 로 한 번 더 훑는다(`build` 는 늘 참).
/// 시험이 **다른 표**(카나리 필드를 하나 넣은 표)로 음성 대조를 하려고 이 이름으로 둔다 — 제품 경로는 `build` 뿐이라 화면·다리에서
/// 표를 바꿀 길이 없다.
pub(crate) fn build_with(
    conn: &Connection,
    alias: &Alias,
    now_ms: i64,
    groups: &[Group],
    audit: bool,
) -> Result<Report, SummaryError> {
    let ctx = Ctx { conn, now_ms, from_ms: now_ms - WINDOW_DAYS * DAY_MS, alias: alias.as_str() };
    // 읽기 트랜잭션 하나 — 값들이 같은 시점의 DB 에서 나온다. 끝나면 되돌린다(쓴 것이 없다).
    let tx = conn.unchecked_transaction()?;
    let mut top = Object::new();
    for g in groups {
        let values = (g.compute)(&ctx)?;
        if values.len() != g.names.len() {
            return Err(SummaryError::Arity { first_name: g.names.first().copied().unwrap_or("") });
        }
        for (name, value) in g.names.iter().zip(values) {
            top.insert((*name).to_owned(), value);
        }
    }
    drop(tx);
    if audit {
        vocab::audit(&top).map_err(SummaryError::Vocab)?;
    }
    let mut text = json::to_string_pretty(&Value::Object(top));
    text.push('\n');
    Ok(Report { text })
}

#[cfg(test)]
mod tests;
