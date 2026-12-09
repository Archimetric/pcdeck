//! IF-09 Windows 설정·언어 명령 (03 §5.10 "Windows 설정 `[v1.2]`"·"언어 `[v1.2]`" 행, R9-T3) — 요청 해석. 처리는 [`service`], 응답 모양은
//! [`payload`]. 엔진 로직은 [`crate::winset::Engine`] 이 가진다 — 여기서는 인자를 검사해 엔진 공개 API 를 부를 뿐이다.
//!
//! | 명령 | 인자 | 응답 `ok` |
//! |---|---|---|
//! | `winset.catalog` | 없음 | `{catalog_version, items[]}` — 현재 언어 문구·등급·범위·조건 판정(`available`)·반영 시점·근거. **값·위치 없음** |
//! | `winset.status` | `category?` | `{statuses[{key, state, current_direction, machine_unread, condition_miss}]}` — 다시 읽은 상태(F-24.3) |
//! | `winset.preview` | `items[{key, direction, number?}]` | `{rows[], risk_items[], has_irreversible, needs_elevation, restore_point_offer, preview_token, expires_at_ms}` |
//! | `winset.confirm_risk` | `keys[]` + (`preview_token` 또는 `revert{change_ids/batch_id/all}`) | `{risk_token, confirmed_keys[], excluded_keys[]}` — 경고 창 [실행] 만 부른다 |
//! | `winset.apply` | `preview_token`, `risk_token?`, `restore_point?`(`skip` 만) | `{batch_id, counts{ok,not_applied,unsupported_here,failed,skipped,declined}, rows[], result_line}` |
//! | `winset.history` | `filter?{limit, revertible_only}` | `{changes[]}` — 새것부터 |
//! | `winset.revert` | `change_ids[]` 또는 `batch_id` 또는 `all:true`, `risk_token?` | `apply` 와 같은 모양 |
//! | `winset.mark_revert_done` | `change_id` | `{marked}` — `revert_failed` 의 [완료로 표시] |
//! | `winset.drift_list` | 없음 | `{drifts[{id, key, name, direction, scope, grade, risk_reasons, detected_at_ms, after, can_reapply}], count}` — 되돌려진 채 알릴 행(R13 T-C) |
//! | `winset.drift_dismiss` | `change_ids[]` | `{dismissed}` — [무시](`drift_dismissed=1`, 상태는 그대로). 알릴 행이 아닌 id 가 있으면 `INVALID_REQUEST` |
//! | `winset.preview` 의 `reapply` 형 | `reapply[change_id]`(`items` 대신) | `winset.preview` 와 같은 모양 — 되돌려진 행의 방향·값으로 미리보기를 받고, 그 토큰의 `winset.apply` 는 `origin='reapply'` 묶음(같은 경고 창·위험 토큰) |
//! | `i18n.table` | `lang?`(`ko`/`en`, 기본 지금 언어) | `{lang, version, count, table{키: 문구}}` — 같은 판의 표인지 확인용(판 번호 비교) |
//!
//! 03 이 이름만 적고 구현하지 않는 명령 — `winset.restore_point_create`(F-24.10 복원 지점, R10) — 은 `UNSUPPORTED_TYPE`. 03 표에 없는데
//! 화면이 꼭 필요해 더한 것(문서 행 추가 대기): `winset.mark_revert_done`(03 F-24.11 의 [완료로 표시]), `winset.confirm_risk` 의 `revert`
//! 형(되돌리는 방향이 위험인 경우 F-24.11), `winset.preview` 의 `reapply` 형(F-37.2 [다시 적용] — R13 T-C).
//!
//! **이 명령들은 화면에서만 들어온다**(F-00.18) — 기기 간 메시지 처리기·패널·작업 모드·예약 경로에는 대응 경로가 없고, 요청자를 나타내는
//! 인자도 없다(엔진은 늘 `actor='user'`). 모르는 인자·카탈로그 밖 키·허용 밖 값은 `INVALID_REQUEST`(불변식 5). 봉투는
//! [`super::request::decode_envelope`] 와 같다. 응답은 `Response::ok(id, Payload::Storage(값))` — 값을 그대로 싣는 통로.

mod parse;
pub mod payload;
pub mod service;

use super::request::{Args, RequestError, envelope};
use crate::i18n::Lang;
use crate::json::Object;
use crate::winset::Selection;
use crate::winset::catalog::Category;

pub const PREVIEW_ITEMS_MAX: usize = 500;
pub const HISTORY_LIMIT_DEFAULT: u32 = 50;
pub const HISTORY_LIMIT_MAX: u32 = 200;
pub const REVERT_IDS_MAX: usize = 10_000;

/// 되돌릴 대상 지정 — 셋 중 하나.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RevertTarget {
    Changes(Vec<i64>),
    Batch(i64),
    All,
}

/// 위험 확인 토큰을 만들 대상 — 적용 미리보기 또는 되돌리기 요청.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RiskTarget {
    Preview(String),
    Revert(RevertTarget),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WinsetCommand {
    Catalog,
    Status { category: Option<Category> },
    Preview { items: Vec<Selection> },
    /// `winset.preview` 의 `reapply` 형 — 되돌려진 행 id 들(R13 T-C)
    PreviewReapply { change_ids: Vec<i64> },
    ConfirmRisk { target: RiskTarget, keys: Vec<String> },
    Apply { preview_token: String, risk_token: Option<String> },
    History { limit: u32, revertible_only: bool },
    Revert { target: RevertTarget, risk_token: Option<String> },
    MarkRevertDone { change_id: i64 },
    DriftList,
    DriftDismiss { change_ids: Vec<i64> },
    I18nTable { lang: Option<Lang> },
}

impl WinsetCommand {
    pub const NAMES: [&'static str; 11] = [
        "winset.catalog",
        "winset.status",
        "winset.preview",
        "winset.confirm_risk",
        "winset.apply",
        "winset.history",
        "winset.revert",
        "winset.mark_revert_done",
        "winset.drift_list",
        "winset.drift_dismiss",
        "i18n.table",
    ];

    pub fn name(&self) -> &'static str {
        match self {
            WinsetCommand::Catalog => "winset.catalog",
            WinsetCommand::Status { .. } => "winset.status",
            WinsetCommand::Preview { .. } | WinsetCommand::PreviewReapply { .. } => "winset.preview",
            WinsetCommand::ConfirmRisk { .. } => "winset.confirm_risk",
            WinsetCommand::Apply { .. } => "winset.apply",
            WinsetCommand::History { .. } => "winset.history",
            WinsetCommand::Revert { .. } => "winset.revert",
            WinsetCommand::MarkRevertDone { .. } => "winset.mark_revert_done",
            WinsetCommand::DriftList => "winset.drift_list",
            WinsetCommand::DriftDismiss { .. } => "winset.drift_dismiss",
            WinsetCommand::I18nTable { .. } => "i18n.table",
        }
    }

    /// 메모리만 읽어 바로 답하는 명령(DB·엔진 없음 — 화면 스레드에서 처리해도 된다).
    pub fn is_instant(&self) -> bool {
        matches!(self, WinsetCommand::I18nTable { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WinsetRequest {
    pub id: i64,
    pub command: WinsetCommand,
}

/// 이 묶음의 명령 이름인가(`winset.`·`i18n.` 로 시작).
pub fn is_winset_family(cmd: &str) -> bool {
    cmd.starts_with("winset.") || cmd.starts_with("i18n.")
}

impl WinsetRequest {
    /// 다른 묶음이면 `Ok(None)`, 이 묶음인데 모르는 명령·인자 오류면 `UNSUPPORTED_TYPE`·`INVALID_REQUEST`.
    pub fn decode(text: &str) -> Result<Option<WinsetRequest>, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        Self::from_args(id, &cmd, args)
    }

    /// 다리가 봉투를 한 번만 풀고 명령 이름으로 묶음을 고른 뒤 넘기는 길(`calendar` 와 같다).
    pub fn from_parts(id: i64, cmd: &str, args: Object) -> Result<Option<WinsetRequest>, RequestError> {
        Self::from_args(id, cmd, Args(args))
    }

    fn from_args(id: i64, cmd: &str, args: Args) -> Result<Option<WinsetRequest>, RequestError> {
        if !is_winset_family(cmd) {
            return Ok(None);
        }
        let command = parse::parse(cmd, &args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(Some(WinsetRequest { id, command }))
    }
}
