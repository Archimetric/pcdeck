//! 03 §4.3 DDL 의 CHECK 값과 1:1 인 열거 (R3 테이블 6개). 코드가 CHECK 밖 값을 DB 에 쓸 길이 없게 한다.
//! `tests/doc_contract.rs` 가 각 열거의 `ALL` 을 03 원문 CHECK 목록과 글자 대조한다.
//!
//! [`ErrorDetail`] 만은 DDL CHECK 가 아니라 MASTERPLAN-R3 D-6 의 `cleanup_items.error_detail` 짧은 코드 어휘다
//! (자유 TEXT 칸 — 경로·파일 이름을 넣지 않기 위해 어휘를 고정한다).

/// 열거 하나를 만든다: 변형 ↔ DB 문자열, `ALL`, `as_str`, `parse`.
macro_rules! db_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $name {
            $($(#[$vmeta])* $variant),+
        }

        impl $name {
            /// 03 DDL CHECK 목록과 같은 순서.
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// DB 에 저장되는 글자.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text),+
                }
            }

            /// DB 글자 → 열거. 모르는 값은 `None`(손으로 고친 DB 등 — 호출자가 안전한 쪽으로 처리).
            pub fn parse(s: &str) -> Option<$name> {
                match s {
                    $($text => Some($name::$variant),)+
                    _ => None,
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

db_enum! {
    /// `cleanup_rules.category` · `cleanup_items.category` — 분류 7종(F-03.2, §3.4.1 D).
    Category {
        Regenerable => "regenerable",
        CloudLocalCopy => "cloud_local_copy",
        WorkFolder => "work_folder",
        Reacquirable => "reacquirable",
        LargeFile => "large_file",
        SystemInfo => "system_info",
        Unknown => "unknown",
    }
}

db_enum! {
    /// `cleanup_rules.kind`. 직접 삭제(`regenerable_delete`)는 DDL 이 내장 규칙(`builtin=1`)에만 허용하고, 실제 허가는
    /// DB 행이 아니라 코드 상수 일치로만 판단한다(MASTERPLAN-R3 D-5 — R3-T1 `rules.rs`).
    RuleKind {
        RegenerableDelete => "regenerable_delete",
        QuarantineMove => "quarantine_move",
        InfoOnly => "info_only",
        /// [v1.2] 다시 생기지 않는 대상의 삭제(대조 K-01·K-07·K-08, F-35.3 — 위험 I, 내장 전용). **R9 에서는 이 값을 만드는 코드가
        /// 없다**(R12 F-35) — DB 에서 읽을 때만 받아들인다.
        IrreversibleDelete => "irreversible_delete",
    }
}

db_enum! {
    /// `cleanup_scans.scope` — 스캔 범위 3종(D-3).
    ScanScope {
        Rules => "rules",
        Folder => "folder",
        ProfileLarge => "profile_large",
    }
}

db_enum! {
    /// `cleanup_scans.status`.
    ScanStatus {
        Running => "running",
        Done => "done",
        Cancelled => "cancelled",
        Failed => "failed",
    }
}

db_enum! {
    /// `cleanup_items.proposed_action` — 미리보기의 제안 처분.
    ProposedAction {
        DeleteRegenerable => "delete_regenerable",
        Quarantine => "quarantine",
        OnlineOnly => "online_only",
        InfoOnly => "info_only",
        /// [v1.2] `irreversible_delete` 규칙의 항목(03 §4.3, F-35.3). **R9 에서는 이 값을 만드는 코드가 없다**(R12 F-35) — 읽을 때만
        /// 받아들이고, 미리보기·실행은 `not_selectable` 로 거부한다(위험 I 경고 경로가 생기기 전까지 실행 길 없음).
        DeleteIrreversible => "delete_irreversible",
    }
}

db_enum! {
    /// `cleanup_items.executed_action` — 실행의 **의도**(결과보다 먼저 커밋, D-6 ①).
    ExecutedAction {
        Deleted => "deleted",
        Quarantined => "quarantined",
        OnlineOnly => "online_only",
    }
}

db_enum! {
    /// `cleanup_items.result`.
    ItemResult {
        Ok => "ok",
        Failed => "failed",
        Skipped => "skipped",
        ChangedSincePreview => "changed_since_preview",
        RefusedPath => "refused_path",
        Locked => "locked",
    }
}

db_enum! {
    /// `quarantine_ledger.hash_kind` — 파일 = SHA-256, 폴더 = 목록 해시(`fsops::hash::dir_manifest`).
    HashKind {
        FileSha256 => "file_sha256",
        DirManifestSha256 => "dir_manifest_sha256",
    }
}

db_enum! {
    /// `quarantine_ledger.state` (03 §4.4). 전이·중단 복구 판정은 R3-T3(`quarantine/ledger`).
    LedgerState {
        Moving => "moving",
        Verified => "verified",
        SourceRemoved => "source_removed",
        Restored => "restored",
        Purged => "purged",
        Failed => "failed",
    }
}

db_enum! {
    /// `cloud_roots.trust_level` — OneDrive 개인 계정 루트만 `verified`(D-11), 판별 실패는 `experimental`.
    CloudTrust {
        Verified => "verified",
        Experimental => "experimental",
        Unsupported => "unsupported",
    }
}

db_enum! {
    /// `cloud_actions.action_type`. R3 은 `set_online_only` 만 쓴다(`stop_client`·`restart_client` 는 모드의 `pause_cloud`).
    CloudActionType {
        SetOnlineOnly => "set_online_only",
        StopClient => "stop_client",
        RestartClient => "restart_client",
    }
}

db_enum! {
    /// `cloud_actions.result`.
    CloudActionResult {
        Requested => "requested",
        Verified => "verified",
        NoEffect => "no_effect",
        Partial => "partial",
        Failed => "failed",
    }
}

db_enum! {
    /// `cleanup_items.error_detail` 의 짧은 코드(MASTERPLAN-R3 D-6 ⑥). DDL CHECK 가 아니다 — 경로·이름을 넣지 않으려고
    /// 어휘를 고정한다. 어휘를 늘리면 03 정정 목록(D-15)에 올린다.
    ErrorDetail {
        /// 항목 안에 이름 대리 재분석 지점(정션·심볼릭 링크·마운트 지점)이 있다
        ReparseInside => "reparse_inside",
        /// 클라우드 자리표시자를 품었다(루트 밖 미등록 제공자 보호)
        CloudPlaceholder => "cloud_placeholder",
        /// `.git` 작업 트리 안이거나 항목 안에 `.git` 이 있다
        GitInside => "git_inside",
        /// 캐시 규칙에서 잠긴 파일만 남기고 처리했다
        PartialLocked => "partial_locked",
        /// 권한 부족(관리자만 지울 수 있는 항목 — F-00.7)
        AccessDenied => "access_denied",
        /// 실행 중 프로세스가 끝났다(재시작 복구가 마감)
        Interrupted => "interrupted",
        /// 격리 보관함 드라이브가 분리되어 있다(F-03.20)
        VolumeDetached => "volume_detached",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_every_variant() {
        fn check<T: Copy + PartialEq + std::fmt::Debug>(all: &[T], as_str: fn(T) -> &'static str, parse: fn(&str) -> Option<T>) {
            let mut seen = std::collections::BTreeSet::new();
            for &v in all {
                assert_eq!(parse(as_str(v)), Some(v));
                assert!(seen.insert(as_str(v)), "중복 글자 {}", as_str(v));
            }
            assert_eq!(parse(""), None);
            assert_eq!(parse("REGENERABLE"), None, "대소문자 구분(CHECK 와 같음)");
        }
        check(Category::ALL, Category::as_str, Category::parse);
        check(RuleKind::ALL, RuleKind::as_str, RuleKind::parse);
        check(ScanScope::ALL, ScanScope::as_str, ScanScope::parse);
        check(ScanStatus::ALL, ScanStatus::as_str, ScanStatus::parse);
        check(ProposedAction::ALL, ProposedAction::as_str, ProposedAction::parse);
        check(ExecutedAction::ALL, ExecutedAction::as_str, ExecutedAction::parse);
        check(ItemResult::ALL, ItemResult::as_str, ItemResult::parse);
        check(HashKind::ALL, HashKind::as_str, HashKind::parse);
        check(LedgerState::ALL, LedgerState::as_str, LedgerState::parse);
        check(CloudTrust::ALL, CloudTrust::as_str, CloudTrust::parse);
        check(CloudActionType::ALL, CloudActionType::as_str, CloudActionType::parse);
        check(CloudActionResult::ALL, CloudActionResult::as_str, CloudActionResult::parse);
        check(ErrorDetail::ALL, ErrorDetail::as_str, ErrorDetail::parse);
        assert_eq!(Category::ALL.len(), 7);
        assert_eq!(ErrorDetail::ALL.len(), 7);
        assert_eq!(LedgerState::Moving.to_string(), "moving");
    }
}
