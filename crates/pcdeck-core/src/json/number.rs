//! JSON 숫자. 정수와 실수를 구분해 보관한다.
//!
//! - 정수: 소수점·지수가 없는 숫자. i64 범위만 받는다(바이트 크기 9.2 EB 까지 — 충분).
//! - 실수: 유한한 f64 만. NaN·무한대는 만들 수 없게 생성자에서 막는다(직렬화가 깨지지 않게).

/// JSON 숫자 값. 직접 만들려면 `from_i64` / `from_u64` / `from_f64` 를 쓴다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Number(Repr);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Repr {
    Int(i64),
    Float(f64),
}

impl Number {
    pub fn from_i64(v: i64) -> Self {
        Number(Repr::Int(v))
    }

    /// i64 범위를 넘으면 `None`.
    pub fn from_u64(v: u64) -> Option<Self> {
        i64::try_from(v).ok().map(Self::from_i64)
    }

    /// NaN·무한대면 `None`.
    pub fn from_f64(v: f64) -> Option<Self> {
        if v.is_finite() {
            Some(Number(Repr::Float(v)))
        } else {
            None
        }
    }

    /// 정수로 읽은 값일 때만 `Some`. `1.0` 처럼 실수로 쓴 값은 `None` 이다(엄격).
    pub fn as_i64(&self) -> Option<i64> {
        match self.0 {
            Repr::Int(v) => Some(v),
            Repr::Float(_) => None,
        }
    }

    /// 0 이상 정수일 때만 `Some`.
    pub fn as_u64(&self) -> Option<u64> {
        self.as_i64().and_then(|v| u64::try_from(v).ok())
    }

    /// 실수로 본 값. 정수는 f64 로 바꾼다(2^53 을 넘으면 근사).
    pub fn as_f64(&self) -> f64 {
        match self.0 {
            Repr::Int(v) => v as f64,
            Repr::Float(v) => v,
        }
    }

    pub fn is_integer(&self) -> bool {
        matches!(self.0, Repr::Int(_))
    }

    /// 직렬화 문자열. 실수는 Rust 의 최단 왕복 표기(`{:?}`) — `1.0`, `1e300`, `1e-7` 처럼
    /// 모두 RFC 8259 숫자 문법에 맞는다.
    pub(crate) fn write_to(&self, out: &mut String) {
        use std::fmt::Write as _;
        // String 에 쓰는 fmt::Write 는 실패하지 않는다.
        let _ = match self.0 {
            Repr::Int(v) => write!(out, "{v}"),
            Repr::Float(v) => write!(out, "{v:?}"),
        };
    }
}

impl From<i64> for Number {
    fn from(v: i64) -> Self {
        Number::from_i64(v)
    }
}

impl From<i32> for Number {
    fn from(v: i32) -> Self {
        Number::from_i64(i64::from(v))
    }
}

impl From<u32> for Number {
    fn from(v: u32) -> Self {
        Number::from_i64(i64::from(v))
    }
}
