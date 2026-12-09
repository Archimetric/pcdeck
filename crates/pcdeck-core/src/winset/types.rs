//! `change_batches`·`setting_changes` 의 닫힌 값 집합 (03 §4.3 v1.2 DDL 의 CHECK 값 — 순서까지 같다).
//!
//! `tests/winset_doc.rs` 가 03 원문의 CHECK 와 `ALL` 을 대조한다. 코드는 이 열거형으로만 DB 에 값을 쓴다 —
//! CHECK 밖 문자열을 쓸 길이 없다.

macro_rules! db_enum {
    ($(#[$m:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text),+
                }
            }

            pub fn parse(s: &str) -> Option<$name> {
                Self::ALL.iter().copied().find(|v| v.as_str() == s)
            }
        }
    };
}

db_enum! {
    /// `change_batches.origin` — `reapply` 는 되돌려짐 알림의 [다시 적용](F-37.2, R9 에는 그 경로가 없다).
    Origin { Apply = "apply", Revert = "revert", RevertAll = "revert_all", Reapply = "reapply" }
}

db_enum! {
    /// `change_batches.elevation_result`. R9 는 관리자 동작을 실행하지 않으므로 늘 `not_needed`.
    ElevationResult {
        NotNeeded = "not_needed",
        Granted = "granted",
        Declined = "declined",
        HelperFailed = "helper_failed",
        HelperRejected = "helper_rejected",
        HelperUnavailable = "helper_unavailable",
        CatalogMismatch = "catalog_mismatch",
    }
}

db_enum! {
    /// `change_batches.restore_point_result` (F-24.10 — R10 몫, R9 는 늘 `not_offered`).
    RestorePointResult {
        NotOffered = "not_offered",
        Created = "created",
        Declined = "declined",
        Failed = "failed",
        Unavailable = "unavailable",
    }
}

db_enum! {
    /// `setting_changes.scope` — 혼합 항목은 몫마다 1행.
    Scope { User = "user", Machine = "machine" }
}

db_enum! {
    /// `setting_changes.grade` — 동작 방향의 등급(F-24.5).
    Grade { Safe = "safe", Caution = "caution", Risk = "risk" }
}

db_enum! {
    /// `setting_changes.result`. 성공으로 세는 것은 `Ok` 뿐(F-24.9).
    ChangeResult {
        Pending = "pending",
        Ok = "ok",
        NotApplied = "not_applied",
        UnsupportedHere = "unsupported_here",
        Failed = "failed",
        Declined = "declined",
        Skipped = "skipped",
        Protected = "protected",
    }
}

db_enum! {
    /// `setting_changes.state` (03 §4.4 v1.2 상태 머신).
    ChangeState {
        Pending = "pending",
        Applied = "applied",
        NotApplied = "not_applied",
        Reverted = "reverted",
        RevertedByWindows = "reverted_by_windows",
        RevertFailed = "revert_failed",
        Irreversible = "irreversible",
    }
}

/// `setting_changes.risk_reasons` — S(보안)·I(되돌릴 수 없음)·B(부팅·안정성) 조합. DB 문자열은 S→I→B 순서.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RiskReasons {
    pub s: bool,
    pub i: bool,
    pub b: bool,
}

impl RiskReasons {
    pub const NONE: RiskReasons = RiskReasons { s: false, i: false, b: false };

    pub const fn new(s: bool, i: bool, b: bool) -> RiskReasons {
        RiskReasons { s, i, b }
    }

    pub fn is_empty(self) -> bool {
        !(self.s || self.i || self.b)
    }

    /// DB 값(`NULL` = 비어 있음). CHECK 집합 `'S','I','B','SI','SB','IB','SIB'` 안의 값만 나온다.
    pub fn as_db(self) -> Option<&'static str> {
        match (self.s, self.i, self.b) {
            (false, false, false) => None,
            (true, false, false) => Some("S"),
            (false, true, false) => Some("I"),
            (false, false, true) => Some("B"),
            (true, true, false) => Some("SI"),
            (true, false, true) => Some("SB"),
            (false, true, true) => Some("IB"),
            (true, true, true) => Some("SIB"),
        }
    }
}
