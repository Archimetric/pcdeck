//! 항목 → `cleanup_items` 행 (F-03.3·F-03.5·F-03.21, §3.4.1, MASTERPLAN-R3 §0 "미리 선택"·"`.git`"·"클라우드 안").
//!
//! 선택 가능 = `proposed_action <> 'info_only'`. 선택할 수 없게 내리는 경우(전부 `info_only`, 미리 선택 없음):
//! 경과일 미달 · 경과일 넘은 파일 없음(캐시) · 안에 이름 대리 재분석 지점(`error_detail='reparse_inside'`) · 안에 클라우드
//! 자리표시자·등록 루트(`cloud_placeholder`) · 안에 제외 폴더·사용자 규칙 폴더·시스템 경로. `.git` 은 직접 삭제만 막고
//! 격리 제안으로 내린다(`git_inside`). `error_detail` 은 실행 결과 칸이지만 실행 전에는 비어 있으므로 **스캔이 미리 본 거부
//! 사유**를 같은 어휘로 싣는다(D-10 `link_inside` = `error_detail='reparse_inside'`) — 실행이 덮어쓴다.
//!
//! 문구에는 경로·파일 이름을 넣지 않는다(§0 텔레메트리 — 문구는 화면에만, 그래도 규칙상 같은 기준).

use super::engine::ItemAcc;
use crate::i18n::table::resp_storage as rs;
use crate::storage::explain::Explain;
use crate::storage::rules::{BuiltinRule, ItemKind, RuleContext, is_old_enough};
use crate::storage::types::{Category, CloudTrust, ErrorDetail, ProposedAction};

/// `cleanup_items` 한 행(스캔 시점 칸만).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemRow {
    pub rule_id: Option<i64>,
    pub path: String,
    pub category: Category,
    pub size_bytes: i64,
    pub last_modified_at_ms: Option<i64>,
    pub proposed_action: ProposedAction,
    pub recommended: bool,
    /// 설명 조각(문구 키 — 저장할 때 [`Explain::encode`], 응답을 만들 때 그 언어로 푼다)
    pub explanation: Explain,
    pub error_detail: Option<ErrorDetail>,
}

impl ItemRow {
    pub fn selectable(&self) -> bool {
        self.proposed_action != ProposedAction::InfoOnly
    }
}

// 항목 설명 문구 — 원본은 문구 표 `resp_storage.rs`(`storage.explain.*`). 여기 `&str` 상수는 그 한국어(시험·03 대조 호환)이고, 스캔은 표 줄을
// 키로 저장한다([`Explain`]).
pub const TEXT_UNKNOWN: &str = rs::EX_UNKNOWN.ko;
pub const TEXT_USER_RULE: &str = rs::EX_USER_RULE.ko;
pub const TEXT_CLOUD_VERIFIED: &str = rs::EX_CLOUD_VERIFIED.ko;
pub const TEXT_CLOUD_EXPERIMENTAL: &str = rs::EX_CLOUD_EXPERIMENTAL.ko;
pub const TEXT_CLOUD_UNSUPPORTED: &str = rs::EX_CLOUD_UNSUPPORTED.ko;
pub const TEXT_LINK: &str = rs::EX_LINK.ko;
pub const TEXT_CLOUD_INSIDE: &str = rs::EX_CLOUD_INSIDE.ko;
pub const TEXT_PROTECTED: &str = rs::EX_PROTECTED.ko;
pub const TEXT_GIT: &str = rs::EX_GIT.ko;
pub const TEXT_NOT_APPROVED: &str = rs::EX_NOT_APPROVED.ko;
pub const TEXT_NOTHING_OLD: &str = rs::EX_NOTHING_OLD.ko;
pub const TEXT_LARGE_FOLDER: &str = rs::EX_LARGE_FOLDER.ko;
pub const TEXT_LARGE_FOLDER_REST: &str = rs::EX_LARGE_FOLDER_REST.ko;
/// 앱 데이터 폴더 펼침 행(E3 ⓓ-2 — 분류는 그대로, 정리 대상 아님).
pub const TEXT_APP_DATA_FOLDER: &str = rs::EX_APP_DATA_FOLDER.ko;
pub const TEXT_APP_DATA_REST: &str = rs::EX_APP_DATA_REST.ko;
pub const TEXT_LARGE_FILE_INSIDE: &str = rs::EX_LARGE_FILE_INSIDE.ko;

/// "최근 N일 안에 바뀐 내용이 있어 …"(한국어 — 시험 호환).
pub fn text_too_new(days: i64) -> String {
    rs::EX_TOO_NEW.ko_with(&[("days", &days.to_string())])
}

/// [R12-T5] 휴지통 항목 수(스캔 때 질의한 값, 한국어 — 시험 호환).
pub fn text_recycle_items(n: u64) -> String {
    rs::EX_RECYCLE_ITEMS.ko_with(&[("n", &n.to_string())])
}

fn base_text(ctx: &RuleContext, kind: ItemKind) -> Explain {
    Explain::of(match kind {
        ItemKind::Builtin(r) => r.explanation_text(),
        ItemKind::Cloud(i) => match ctx.cloud_roots.get(i).map(|c| c.trust) {
            Some(CloudTrust::Verified) => rs::EX_CLOUD_VERIFIED,
            Some(CloudTrust::Unsupported) => rs::EX_CLOUD_UNSUPPORTED,
            _ => rs::EX_CLOUD_EXPERIMENTAL,
        },
        ItemKind::User(_) => rs::EX_USER_RULE,
        ItemKind::Unknown => rs::EX_UNKNOWN,
    })
}

fn i64_of(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// 항목 하나를 행으로.
pub fn finalize(ctx: &RuleContext, item: &ItemAcc) -> ItemRow {
    let kind = item.kind;
    let m = &item.m;
    let mut explanation = base_text(ctx, kind);
    let mut error_detail: Option<ErrorDetail> = None;
    let mut size = m.bytes;

    let mut action = match kind {
        ItemKind::Builtin(r) => match r.kind(ctx.policy.direct_delete_approved) {
            crate::storage::types::RuleKind::RegenerableDelete => ProposedAction::DeleteRegenerable,
            crate::storage::types::RuleKind::QuarantineMove => ProposedAction::Quarantine,
            crate::storage::types::RuleKind::InfoOnly => ProposedAction::InfoOnly,
            // [R12-T5] 내 계정 충돌 덤프·휴지통(위험 I) — 미리 선택 안 함(아래 추천 판정), 실행은 위험 확인 토큰으로만
            crate::storage::types::RuleKind::IrreversibleDelete => ProposedAction::DeleteIrreversible,
        },
        ItemKind::Cloud(i) => match ctx.cloud_roots.get(i).map(|c| c.trust) {
            Some(CloudTrust::Unsupported) | None => ProposedAction::InfoOnly,
            _ => ProposedAction::OnlineOnly,
        },
        ItemKind::User(_) => ProposedAction::Quarantine,
        ItemKind::Unknown => ProposedAction::InfoOnly,
    };
    if let ItemKind::Builtin(r) = kind
        && r.is_direct_delete_rule()
        && !ctx.policy.direct_delete_approved
    {
        explanation.push(rs::EX_NOT_APPROVED);
    }

    // [R12-T5] 되돌릴 수 없는 파일 삭제(`crashdumps_user`)도 같은 막음(재분석 지점·클라우드·보호 폴더)을 거친다. 휴지통 항목(셸 질의
    // 값 — 파일 시스템을 걷지 않음)에는 표식이 없어 그대로다.
    let actionable_kind =
        matches!(action, ProposedAction::DeleteRegenerable | ProposedAction::Quarantine | ProposedAction::DeleteIrreversible);
    if actionable_kind {
        // `.git` — 직접 삭제만 막는다(격리 제안으로 내림, 미리 선택 없음).
        if m.git_inside && action == ProposedAction::DeleteRegenerable {
            action = ProposedAction::Quarantine;
            error_detail = Some(ErrorDetail::GitInside);
            explanation.push(rs::EX_GIT);
        }
        // 경과일
        let (age_ok, days) = match kind {
            ItemKind::Builtin(r) if r.per_file_age() => {
                size = m.old_bytes;
                (m.old_files > 0, r.min_age_days())
            }
            ItemKind::Builtin(BuiltinRule::UserTemp) => {
                (is_old_enough(m.newest_ms, ctx.now_ms, BuiltinRule::UserTemp.min_age_days()), BuiltinRule::UserTemp.min_age_days())
            }
            ItemKind::Builtin(r) => (is_old_enough(m.own_mtime_ms, ctx.now_ms, r.min_age_days()), r.min_age_days()),
            ItemKind::User(i) => {
                let d = ctx.user_rules.get(i).map_or(0, |u| u.min_age_days);
                (is_old_enough(m.own_mtime_ms, ctx.now_ms, d), d)
            }
            _ => (true, 0),
        };
        if !age_ok {
            action = ProposedAction::InfoOnly;
            let per_file = matches!(kind, ItemKind::Builtin(r) if r.per_file_age());
            if per_file {
                explanation.push(rs::EX_NOTHING_OLD);
            } else {
                explanation.push_with(rs::EX_TOO_NEW, &[("days", days)]);
            }
        }
        // 막는 것(우선순위: 재분석 지점 > 클라우드 > 보호 폴더)
        let blockers = [
            (m.link_inside, Some(ErrorDetail::ReparseInside), rs::EX_LINK),
            (m.cloud_inside, Some(ErrorDetail::CloudPlaceholder), rs::EX_CLOUD_INSIDE),
            (m.protected_inside, None, rs::EX_PROTECTED),
        ];
        let mut blocked = false;
        for (on, code, text) in blockers {
            if on {
                if !blocked && code.is_some() {
                    error_detail = code;
                }
                blocked = true;
                explanation.push(text);
            }
        }
        if blocked {
            action = ProposedAction::InfoOnly;
        }
    }

    // 미리 선택(F-03.5 + F-35.2 "grade='safe' 만"): 직접 삭제 규칙 중 안전 등급만 — `thumbcache`(주의)·되돌릴 수 없는 삭제(위험)는 아니다.
    let recommended = match (kind, action) {
        (ItemKind::Builtin(r), ProposedAction::DeleteRegenerable) => {
            r.deletes_files() && r.grade() == crate::storage::rules::GRADE_SAFE && size > 0
        }
        (ItemKind::Cloud(i), ProposedAction::OnlineOnly) => {
            ctx.cloud_roots.get(i).is_some_and(|c| c.trust == CloudTrust::Verified) && size > 0
        }
        _ => false,
    };

    // [R12-T5] 휴지통 항목: 드라이브별 항목 수(셸 질의 값 — 엔진이 `files` 칸에 실었다)
    if kind == ItemKind::Builtin(BuiltinRule::RecycleBinEmpty) {
        explanation.push_with(rs::EX_RECYCLE_ITEMS, &[("n", i64_of(m.files))]);
    }
    ItemRow {
        rule_id: ctx.rule_id_of(kind),
        path: item.path.to_string_lossy().into_owned(),
        category: ctx.category_of(kind),
        size_bytes: i64_of(size),
        last_modified_at_ms: Some(m.newest_ms),
        proposed_action: action,
        recommended,
        explanation,
        error_detail,
    }
}
