//! 대시보드 "요약 내보내기"(R6 S2 — `summary.preview`·`summary.export`, 03 §5.10 "요약 내보내기" 행·`[R6 S2]`)가 닿는 곳. 코어 처리는 `pcdeck_core::summary`.
//!
//! ## 길
//! | 단계 | 어디서 | 하는 일 |
//! |---|---|---|
//! | [`route`] | 화면 스레드(웹 메시지 처리 안) | 데이터 폴더를 앱 상태에서 짧게 읽어 작업표를 만든다. `summary.export` 는 **여기서 토큰을 꺼낸다**(1회용·5분 만료 — 만료는 [저장]을 누른 순간 기준, 저장 위치를 고르는 시간은 세지 않는다) |
//! | `summary.preview` | 대시보드 작업 스레드(`jobs.rs`) | 자기 DB 연결로 요약을 만들고(읽기 전용) 그 바이트열을 [`STORE`] 에 맡겨 `{json, token}` 응답 |
//! | `summary.export` ① | `jobs::submit` → `history_job::park` | 저장 대화상자가 필요한 작업은 스레드를 만들지 않고 맡겨 둔 뒤 창 메시지로 신호 — 나의 기록 CSV 와 **같은 길**(`history_job.rs` 머리말: 대화상자는 웹 메시지 처리 밖에서, 주인 = 대시보드 창) |
//! | ② | 화면 스레드(창 메시지) | `history_job::on_save_dialog` 가 [`SummaryJob::save_spec`] 의 이름·형식으로 표준 저장 대화상자를 연다 |
//! | ③ | 대시보드 작업 스레드 | 보관한 바이트열을 **그대로** 고른 위치에 쓰고(`summary::save::write_file` — 데이터 폴더 안 거부, 같은 폴더 임시 파일 → 이름 바꾸기) `summary_exported` 한 행을 남긴다 |
//!
//! 응답과 기록에는 경로가 없다(파일 이름·크기만). 별칭은 기록(`events.log`)에도 남기지 않는다. 이 파일에는 네트워크 호출이 없다.

use super::history_job::{LocalOffset, SaveSpec};
use crate::app;
use pcdeck_core::db::Database;
use pcdeck_core::error::{CoreError, ErrorCode};
use pcdeck_core::home::DataHome;
use pcdeck_core::ipc::Response;
use pcdeck_core::ipc::history as ipc_history;
use pcdeck_core::ipc::summary::{self as ipc_summary, SummaryCommand, SummaryRequest, text};
use pcdeck_core::json::Value;
use pcdeck_core::summary::alias::Alias;
use pcdeck_core::summary::save;
use pcdeck_core::summary::store::{Held, PreviewStore};
use std::path::PathBuf;

/// 미리보기 보관 자리(앱에 하나 — 코어 `PreviewStore`: 자리 하나·1회용·5분 만료).
static STORE: PreviewStore = PreviewStore::new();

/// 작업표에 든 요약 작업.
pub struct SummaryJob {
    kind: Kind,
    home: DataHome,
}

enum Kind {
    Preview { alias: Alias },
    /// `target` 이 없으면 아직 저장 위치를 고르기 전(대화상자 필요)
    Export { held: Held, target: Option<PathBuf> },
}

impl SummaryJob {
    pub fn name(&self) -> &'static str {
        match self.kind {
            Kind::Preview { .. } => "summary.preview",
            Kind::Export { .. } => "summary.export",
        }
    }

    /// 저장 대화상자가 먼저 필요한가.
    pub fn needs_save_dialog(&self) -> bool {
        matches!(self.kind, Kind::Export { target: None, .. })
    }

    pub fn with_target_path(mut self, path: PathBuf) -> SummaryJob {
        if let Kind::Export { target, .. } = &mut self.kind {
            *target = Some(path);
        }
        self
    }

    /// 대화상자의 이름·형식·기본 파일 이름(저장 대화상자가 필요 없으면 `None`).
    pub fn save_spec(&self, offset: &LocalOffset) -> Option<SaveSpec> {
        let Kind::Export { held, target: None } = &self.kind else { return None };
        let now = pcdeck_core::now_ms();
        Some(SaveSpec {
            mode: self.home.mode(),
            title: text::DIALOG_TITLE,
            filter_name: text::FILTER_NAME,
            pattern: "*.json",
            extension: "json",
            default_name: save::default_file_name(&held.alias, now, offset.minutes(now)),
        })
    }

    /// 사용자가 대화상자에서 취소했을 때의 응답 값.
    pub fn canceled_value() -> Value {
        ipc_summary::export_value(None)
    }

    /// 작업 스레드에서: 자기 DB 연결로 읽고(내보내기면 쓰고) 응답 값을 만든다.
    pub fn run(self) -> Result<Value, CoreError> {
        let now = pcdeck_core::now_ms();
        if matches!(self.kind, Kind::Export { target: None, .. }) {
            return Ok(Self::canceled_value());
        }
        let db = match Database::open(&self.home, pcdeck_core::APP_VERSION, now) {
            Ok(db) => db,
            Err(e) => {
                app::log(&format!("dashboard-summary db-open-failed {}", short(&e.to_string())));
                return Err(ipc_summary::read_error());
            }
        };
        match self.kind {
            Kind::Preview { alias } => match pcdeck_core::summary::build(db.conn(), &alias, now) {
                Ok(report) => {
                    let json = report.text().to_owned();
                    let size = json.len();
                    match STORE.put(alias.as_str(), report.into_bytes(), now) {
                        Some(token) => {
                            app::log(&format!("dashboard-summary preview ok size={size}"));
                            Ok(ipc_summary::preview_value(&json, &token))
                        }
                        None => {
                            app::log("dashboard-summary preview-failed token-random");
                            Err(ipc_summary::read_error())
                        }
                    }
                }
                Err(e) => {
                    app::log(&format!("dashboard-summary preview-failed {}", short(&e.to_string())));
                    Err(ipc_summary::read_error())
                }
            },
            Kind::Export { held, target: Some(target) } => match save::write_file(&self.home, &target, &held.bytes) {
                Ok(saved) => {
                    // 파일은 이미 저장됐다 — 기록 한 행이 실패해도 저장 결과는 그대로 알린다(실패는 앱 기록에만)
                    let logged = save::log_exported(db.conn(), saved.size_bytes, pcdeck_core::now_ms());
                    app::log(&format!("dashboard-summary export ok size={} event_row={}", saved.size_bytes, logged.is_ok()));
                    Ok(ipc_summary::export_value(Some((&saved.file_name, saved.size_bytes))))
                }
                Err(e) => {
                    app::log(&format!("dashboard-summary export-failed code={}", e.code()));
                    Err(ipc_history::export_error(&e))
                }
            },
            Kind::Export { target: None, .. } => Ok(Self::canceled_value()),
        }
    }
}

/// 오류 글자는 기록에 한 줄·짧게(제어 문자 없이).
fn short(s: &str) -> String {
    s.chars().take(60).filter(|c| !c.is_control()).collect()
}

fn unavailable(id: i64) -> String {
    Response::error(Some(id), CoreError::with_message(ErrorCode::LocalRefused, text::UNAVAILABLE)).to_json()
}

/// 다리(`bridge::route`)에서: 해석이 끝난 요청 → 작업표 또는 곧바로 보낼 응답.
pub fn route(request: SummaryRequest) -> Result<(i64, SummaryJob), String> {
    let id = request.id;
    let Some(home) = app::with(|a| a.db.home().clone()) else { return Err(unavailable(id)) };
    let kind = match request.command {
        SummaryCommand::Preview { alias } => Kind::Preview { alias },
        SummaryCommand::Export { token } => match STORE.take(&token, pcdeck_core::now_ms()) {
            Ok(held) => Kind::Export { held, target: None },
            Err(_) => return Err(Response::error(Some(id), ipc_summary::token_gone()).to_json()),
        },
    };
    Ok((id, SummaryJob { kind, home }))
}

/// 대시보드가 닫힐 때: 보관한 미리보기를 비운다(다시 열면 새로 만든다).
pub(super) fn forget() {
    STORE.clear();
}
