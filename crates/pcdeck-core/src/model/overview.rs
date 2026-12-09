//! 막대·패널·대시보드 홈이 보는 요약과 "값이 바뀔 때만 다시 그리기" 신호 (F-01.2).
//!
//! 수집기는 틱마다 [`Overview`] 만 화면에 보낸다. [`BarView`] 는 **화면 쪽 한 곳**(bin `app.rs`
//! `refresh_views`)에서만 만들고, 막대마다 둔 [`RedrawGate::offer`] 가 `true` 일 때만 다시 그린다
//! (R1-T3 CTO 결정 ② — 표시 입력인 디스크 칩 강제·발표 모드·설정은 화면이 쥐고 있으므로 계산도
//! 화면에서 한다). `BarView` 는 **화면에 보이는 값만** 담는다 — 커밋 바이트가 조금 바뀌어도 표시
//! 퍼센트가 같으면 다시 그리지 않는다.
//!
//! # 용량 단위 (R1-T3 CTO 결정 ①)
//!
//! 화면에 쓰는 "GB" 는 [`BYTES_PER_GB`] = **2^30 바이트**다(Windows 탐색기가 "GB" 로 보여 주는 숫자와
//! 같게 — 사용자가 탐색기와 비교했을 때 숫자가 어긋나지 않게). 03 의 "20GB"(F-01.13) 같은 기준도
//! 2^30 으로 읽는다. DB 는 언제나 바이트이므로 단위 선택은 화면 표기와 판정 기준에만 영향을 준다.

use super::sample::commit_ratio;

/// 화면 표기 "GB" 1 의 바이트 수 = 2^30 (GiB 를 "GB" 로 표기 — 모듈 머리말).
pub const BYTES_PER_GB: i64 = 1 << 30;

/// 막대 색·글자 단계 (03 §2.1: 70% 미만 정상 / 70~85% 주의 / 85% 이상 위험 — 후보 임계).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GaugeLevel {
    Normal,
    Caution,
    Danger,
    /// 값을 읽지 못함 (상한 0 등)
    Unknown,
}

/// 주의 시작 비율 (후보 — 03 §2.1).
pub const CAUTION_RATIO: f64 = 0.70;
/// 위험 시작 비율 (후보 — 03 §2.1, F-01.5 의 85% 와 같다).
pub const DANGER_RATIO: f64 = 0.85;

impl GaugeLevel {
    pub fn from_ratio(ratio: Option<f64>) -> GaugeLevel {
        match ratio {
            Some(r) if r.is_finite() && r >= DANGER_RATIO => GaugeLevel::Danger,
            Some(r) if r.is_finite() && r >= CAUTION_RATIO => GaugeLevel::Caution,
            Some(r) if r.is_finite() && r >= 0.0 => GaugeLevel::Normal,
            _ => GaugeLevel::Unknown,
        }
    }

    /// 화면 글자 (색만으로 구분하지 않는다 — 03 §2.1).
    pub fn label_ko(self) -> &'static str {
        self.label_text().ko
    }

    /// 화면 글자의 표 줄(`native.level.*` — 막대·패널과 같은 줄).
    pub fn label_text(self) -> crate::i18n::Text {
        use crate::i18n::table::native_common as n;
        match self {
            GaugeLevel::Normal => n::LEVEL_NORMAL,
            GaugeLevel::Caution => n::LEVEL_CAUTION,
            GaugeLevel::Danger => n::LEVEL_DANGER,
            GaugeLevel::Unknown => n::LEVEL_UNKNOWN,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            GaugeLevel::Normal => "normal",
            GaugeLevel::Caution => "caution",
            GaugeLevel::Danger => "danger",
            GaugeLevel::Unknown => "unknown",
        }
    }
}

/// `overview.get` / `overview.subscribe` 가 돌려주는 요약 (IF-09 개요 묶음의 R1 부분).
/// 모드·Claude 요약은 R2·R4 가 필드를 더한다.
#[derive(Clone, Debug, PartialEq)]
pub struct Overview {
    pub ts_ms: i64,
    pub commit_used_bytes: i64,
    pub commit_limit_bytes: i64,
    /// 최근 5분 가용 물리 메모리 최소값 (F-01.4 — 패널에만 표시). 표본이 없으면 `None`.
    pub avail_phys_min_5min_bytes: Option<i64>,
    pub disk_free_bytes: Option<i64>,
    pub disk_total_bytes: Option<i64>,
    /// 열린 알림 수 (R1-T4 가 채운다).
    pub open_alert_count: i64,
}

impl Overview {
    pub fn commit_ratio(&self) -> Option<f64> {
        commit_ratio(self.commit_used_bytes, self.commit_limit_bytes)
    }

    pub fn level(&self) -> GaugeLevel {
        GaugeLevel::from_ratio(self.commit_ratio())
    }
}

/// 접힌 막대에 보이는 값 전부. 같으면 다시 그리지 않는다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarView {
    /// "메모리 62%" 의 숫자 (반올림). 못 읽으면 `None`.
    pub commit_percent: Option<u8>,
    pub level: GaugeLevel,
    /// 디스크 칩 (F-01.16): 보일 때만 `Some(여유 GB, 소수 버림)`. GB = [`BYTES_PER_GB`] (2^30).
    pub disk_chip_free_gb: Option<u32>,
    /// 발표 모드 켜짐 표시 (F-01.15)
    pub presentation_mode: bool,
}

impl BarView {
    /// `show_disk` = 설정 `bar_show_disk` 또는 `disk_low` 알림 중(F-01.16).
    pub fn from_overview(o: &Overview, show_disk: bool, presentation_mode: bool) -> BarView {
        let ratio = o.commit_ratio();
        let commit_percent = ratio
            .filter(|r| r.is_finite() && *r >= 0.0)
            .map(|r| (r * 100.0).round().min(255.0) as u8);
        let disk_chip_free_gb = if show_disk {
            o.disk_free_bytes.map(|b| (b.max(0) / BYTES_PER_GB).min(i64::from(u32::MAX)) as u32)
        } else {
            None
        };
        BarView { commit_percent, level: GaugeLevel::from_ratio(ratio), disk_chip_free_gb, presentation_mode }
    }
}

/// 마지막으로 그린 값을 기억해 바뀐 경우에만 `true` 를 낸다 (F-01.2).
#[derive(Default)]
pub struct RedrawGate {
    last: Option<BarView>,
}

impl RedrawGate {
    pub fn new() -> Self {
        RedrawGate { last: None }
    }

    /// 새 값을 넣는다. 처음이거나 이전과 다르면 `true`(다시 그려라).
    pub fn offer(&mut self, view: BarView) -> bool {
        if self.last.as_ref() == Some(&view) {
            return false;
        }
        self.last = Some(view);
        true
    }

    /// 창을 다시 만든 경우(DPI·모니터 변경) 다음 값은 무조건 그리게 한다.
    pub fn invalidate(&mut self) {
        self.last = None;
    }
}
