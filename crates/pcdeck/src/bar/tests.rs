//! 막대 창 Win32 시험 — **숨긴 창**으로만 한다(개발자 화면에 아무것도 뜨지 않는다).
//! S-8b 재현의 자동 부분: 125 → 150 → 125 왕복 뒤 창 사각형·영역 상자가 처음과 같은지, 각 배율에서
//! 실제 맑은 고딕 글자 너비가 막대 안쪽 여백 안에 들어가는지.

use super::*;
use std::sync::Once;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

static CLASS: Once = Once::new();

fn hinst() -> HINSTANCE {
    unsafe { GetModuleHandleW(None) }.map(Into::into).unwrap_or_default()
}

fn hidden_bar() -> HWND {
    CLASS.call_once(|| {
        let _ = register_class(hinst());
    });
    create(hinst()).expect("hidden bar window")
}

const MON: RECT = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };

#[test]
fn dpi_roundtrip_restores_rect_and_region_box() {
    let hwnd = hidden_bar();
    let mut seen = Vec::new();
    for dpi in [120u32, 144, 120, 96] {
        let g = layout::geometry(dpi, MON, false);
        apply_geometry(hwnd, &g);
        let rect = win::window_rect(hwnd);
        let (kind, rbox) = win::region_box(hwnd);
        assert_eq!(rect, g.rect, "dpi {dpi} window rect");
        assert!(kind == 2 || kind == 3, "dpi {dpi}: region type {kind}");
        assert_eq!(rbox, g.expected_region_box(), "dpi {dpi} region box");
        seen.push((rect, rbox));
    }
    assert_eq!(seen[0], seen[2], "125 → 150 → 125 뒤 처음과 같아야 한다");
    assert_ne!(seen[0], seen[1]);
    // 음성 대조군 모양: 영역 없음, 창이 보이는 알약보다 크다
    let wide = layout::geometry(120, MON, true);
    apply_geometry(hwnd, &wide);
    assert_eq!(win::region_box(hwnd).0, 0, "영역 없음");
    assert_eq!(win::window_rect(hwnd).bottom - win::window_rect(hwnd).top, 55);
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

#[test]
fn getdpiscaledsize_reports_our_size() {
    let hwnd = hidden_bar();
    let mut size = SIZE::default();
    let r = unsafe { SendMessageW(hwnd, WM_GETDPISCALEDSIZE, Some(WPARAM(144)), Some(LPARAM(&mut size as *mut SIZE as isize))) };
    assert_eq!(r.0, 1);
    assert_eq!((size.cx, size.cy), (540, 42));
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

#[test]
fn hidden_window_styles_are_bar_styles() {
    let hwnd = hidden_bar();
    let (style, ex) = win::style_bits(hwnd);
    assert_ne!(style & WS_POPUP.0, 0);
    assert_ne!(ex & WS_EX_TOPMOST.0, 0);
    assert_ne!(ex & WS_EX_NOACTIVATE.0, 0);
    assert_ne!(ex & WS_EX_TOOLWINDOW.0, 0);
    // 캡처 제외는 숨긴 창에도 걸리고 다시 읽힌다 (실효는 R1-T6 AC-44 캡처 대조군)
    let aff = win::apply_capture_exclude(hwnd, true);
    assert!(aff.effective(), "{}", aff.describe());
    let off = win::apply_capture_exclude(hwnd, false);
    assert!(off.effective(), "{}", off.describe());
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

/// 실제 글꼴로 잰 가장 긴 내용(100%·"알 수 없음"·디스크 칩 4자리·발표 표시)이 100/125/150/200% 모두에서
/// 막대 안쪽 여백 안에 들어간다 — S-8b 의 "150% 에서 오른쪽 점 잘림" 재발 방지.
#[test]
fn worst_case_text_fits_at_each_dpi() {
    let dc = win::ScreenDc::new();
    let worst = BarView { commit_percent: Some(100), level: GaugeLevel::Unknown, disk_chip_free_gb: Some(9999), presentation_mode: true };
    for dpi in [96u32, 120, 144, 192] {
        let fonts = BarFonts::new(dpi);
        let segs = layout::segments(&worst, "C:", GaugeLevel::Danger, false);
        let widths: Vec<i32> = segs.iter().map(|s| win::text_width(dc.0, fonts.for_role(s.font), &s.text)).collect();
        assert!(widths.iter().all(|w| *w > 0), "dpi {dpi}: 글자 너비를 재지 못함 {widths:?}");
        let g = layout::geometry(dpi, MON, false);
        let p = layout::place(&segs, &widths, dpi, g.width());
        assert!(p.fits && p.dropped == 0, "dpi {dpi}: content {} > bar {}", p.content_w, g.width());
        let last = p.items.last().map(|(_, x, w)| x + w).unwrap_or(0);
        assert!(last <= g.width() - win::px(dpi, layout::PAD_DIP), "dpi {dpi}: 오른쪽 끝 {last}");
    }
}

/// R2-T3a: 가장 긴 모드 표시("녹화 모드 999분" + "직접 확인")까지 더해도 모드 글자는 빠지지 않는다 — 넘치면 디스크
/// 칩만 빠진다(모드가 디스크보다 중요). 디스크 칩이 없으면 아무것도 빠지지 않는다.
#[test]
fn worst_case_with_mode_keeps_mode_at_each_dpi() {
    let dc = win::ScreenDc::new();
    let mode = crate::modes_ui::model::BarMode { text: "녹화 모드 999분".into(), attention: Some(String::new()) };
    for disk in [Some(9999u32), None] {
        let worst = BarView { commit_percent: Some(100), level: GaugeLevel::Unknown, disk_chip_free_gb: disk, presentation_mode: true };
        for dpi in [96u32, 120, 144, 192] {
            let fonts = BarFonts::new(dpi);
            let segs = layout::segments_with_mode(&worst, "C:", GaugeLevel::Danger, false, Some(&mode), None);
            let widths: Vec<i32> = segs.iter().map(|s| win::text_width(dc.0, fonts.for_role(s.font), &s.text)).collect();
            let g = layout::geometry(dpi, MON, false);
            let p = layout::place(&segs, &widths, dpi, g.width());
            assert!(p.fits, "dpi {dpi} disk {disk:?}: content {} > bar {}", p.content_w, g.width());
            let kept: Vec<usize> = p.items.iter().map(|(i, _, _)| *i).collect();
            assert!(segs.iter().enumerate().filter(|(_, s)| s.drop_rank == 0).all(|(i, _)| kept.contains(&i)), "dpi {dpi}: 모드가 빠짐");
            if disk.is_none() {
                assert_eq!(p.dropped, 0, "dpi {dpi}");
            }
        }
    }
}

/// R2b: 타이머 "남은 180분"(가장 긴 ⑤)을 실제 글꼴로 잰다. ① 모드가 없으면 디스크 칩 4자리·발표 표시와 함께 아무것도 빠지지 않는다
/// ② 가장 긴 보통 모드("녹화 모드 999분" + 직접 확인)와 함께여도 타이머는 남는다(넘치면 디스크 칩만 빠진다). 이때 막대 값은
/// 실제로 함께 나올 수 있는 조합 = 100% "위험"(값이 있어야 100% — "알 수 없음" 은 값이 없을 때라 "메모리 —" 와 함께 나온다).
/// "알 수 없음 + 100%" 같은 만들어 낸 조합은 자기 검사 기록(`worst_timer_kept`)으로만 남긴다 — 그때는 타이머가 빠진다(패널에는 남음).
#[test]
fn worst_case_with_timer_keeps_timer_at_each_dpi() {
    let dc = win::ScreenDc::new();
    let timer = crate::widgets_ui::model::worst_bar_timer();
    let mode = crate::modes_ui::model::BarMode { text: "녹화 모드 999분".into(), attention: Some(String::new()) };
    let worst = BarView { commit_percent: Some(100), level: GaugeLevel::Danger, disk_chip_free_gb: Some(9999), presentation_mode: true };
    for dpi in [96u32, 120, 144, 192] {
        let fonts = BarFonts::new(dpi);
        let g = layout::geometry(dpi, MON, false);
        for (m, label) in [(None, "모드 없음"), (Some(&mode), "녹화 모드 999분 + 직접 확인")] {
            let segs = layout::segments_with_mode(&worst, "C:", GaugeLevel::Danger, false, m, Some(&timer));
            let (segs, p) = layout::arrange(segs, |s| win::text_width(dc.0, fonts.for_role(s.font), &s.text), dpi, g.width());
            let timer_idx = segs.iter().position(|s| s.drop_rank == layout::DROP_TIMER).unwrap();
            println!(
                "dpi {dpi} {label}: content {} avail {} dropped {} timer_text {:?}",
                p.content_w,
                g.width() - 2 * win::px(dpi, layout::PAD_DIP),
                p.dropped,
                segs[timer_idx].text
            );
            assert!(p.fits, "dpi {dpi} {label}");
            let kept: Vec<usize> = p.items.iter().map(|(i, _, _)| *i).collect();
            assert!(kept.contains(&timer_idx), "dpi {dpi} {label}: 타이머가 빠짐");
            if m.is_none() {
                assert_eq!(p.dropped, 0, "dpi {dpi}: 모드가 없으면 디스크 칩도 함께 든다");
                assert_eq!(segs[timer_idx].text, timer.text, "dpi {dpi}: 자리가 있으면 원래 글자");
            }
        }
    }
}

/// R4-T4a D-7 최악 폭: 발표 고리 + 100% + 가장 긴 모드("일괄 최적화 ② 59분" 과 자기 검사의 "② 999분") + 직접 확인 + ③ "Claude 12"
/// + 타이머 "남은 180분" + 디스크 칩 4자리를 실제 맑은 고딕으로 100/125/150/200% 에서 잰다. 판정:
/// ① 넘침 0 ② 메모리·모드 조각(순위 0)은 전부 남는다 ③ 줄이는 순서 = 디스크 → 타이머 짧게 → 타이머 → Claude 짧게 → Claude
///    (어느 배율에서든: 디스크가 남았으면 타이머·Claude 는 원래 글자, 타이머가 남았으면 Claude 는 원래 글자,
///    Claude 가 짧아졌으면 타이머는 빠짐) ④ 모드가 없으면 Claude 는 원래 글자로 남는다.
#[test]
fn worst_case_with_claude_keeps_core_and_follows_ladder_at_each_dpi() {
    let dc = win::ScreenDc::new();
    let timer = crate::widgets_ui::model::worst_bar_timer();
    let chip = crate::claude_ui::model::worst_chip();
    let modes = [
        crate::modes_ui::model::BarMode { text: "일괄 최적화 ② 59분".into(), attention: Some(String::new()) },
        crate::modes_ui::model::BarMode { text: "일괄 최적화 ② 999분".into(), attention: Some(String::new()) },
    ];
    let worst = BarView { commit_percent: Some(100), level: GaugeLevel::Danger, disk_chip_free_gb: Some(9999), presentation_mode: true };
    for dpi in [96u32, 120, 144, 192] {
        let fonts = BarFonts::new(dpi);
        let g = layout::geometry(dpi, MON, false);
        for m in [None, Some(&modes[0]), Some(&modes[1])] {
            let segs = layout::segments_full(&worst, "C:", GaugeLevel::Danger, false, m, Some(&timer), Some((&chip, false)));
            let (segs, p) = layout::arrange(segs, |s| win::text_width(dc.0, fonts.for_role(s.font), &s.text), dpi, g.width());
            let kept = |pred: &dyn Fn(&layout::Seg) -> bool| p.items.iter().find(|(i, _, _)| pred(&segs[*i])).map(|(i, _, _)| segs[*i].text.clone());
            let disk = kept(&|s| s.drop_rank == layout::DROP_DISK);
            let t = kept(&|s| s.drop_rank == layout::DROP_TIMER);
            let c = kept(&|s| s.claude && s.font == layout::FontRole::Main);
            let label = m.map_or("모드 없음".to_owned(), |m| m.text.clone());
            println!(
                "dpi {dpi} {label}: content {} avail {} dropped {} disk={disk:?} timer={t:?} claude={c:?}",
                p.content_w,
                g.width() - 2 * win::px(dpi, layout::PAD_DIP),
                p.dropped
            );
            assert!(p.fits, "dpi {dpi} {label}: 넘침");
            let idx: Vec<usize> = p.items.iter().map(|(i, _, _)| *i).collect();
            assert!(segs.iter().enumerate().filter(|(_, s)| s.drop_rank == 0).all(|(i, _)| idx.contains(&i)), "dpi {dpi} {label}: 메모리·모드가 빠짐");
            if disk.is_some() {
                assert_eq!((t.as_deref(), c.as_deref()), (Some(timer.text.as_str()), Some(chip.text.as_str())), "dpi {dpi} {label}");
            }
            if t.is_some() {
                assert_eq!(c.as_deref(), Some(chip.text.as_str()), "dpi {dpi} {label}: 타이머가 남았으면 Claude 는 원래 글자");
            }
            if c.as_deref() == Some(chip.short.as_str()) {
                assert!(t.is_none(), "dpi {dpi} {label}: Claude 를 줄였으면 타이머는 빠져 있어야 한다");
            }
            if m.is_none() {
                assert_eq!(c.as_deref(), Some(chip.text.as_str()), "dpi {dpi}: 모드가 없으면 Claude 는 원래 글자");
            }
        }
    }
}

/// 칩 범위는 실제 글꼴 배치에서 글자 왼쪽 ~ 점 오른쪽이고 막대 안쪽 여백 안이다(클릭 판정의 근거).
#[test]
fn claude_span_is_inside_bar_at_each_dpi() {
    let dc = win::ScreenDc::new();
    let chip = crate::claude_ui::model::chip(crate::claude_ui::model::Counts { working: 2, ..Default::default() });
    let view = BarView { commit_percent: Some(62), level: GaugeLevel::Normal, disk_chip_free_gb: None, presentation_mode: false };
    for dpi in [96u32, 120, 144, 192] {
        let fonts = BarFonts::new(dpi);
        let g = layout::geometry(dpi, MON, false);
        let segs = layout::segments_full(&view, "C:", GaugeLevel::Normal, false, None, None, Some((&chip, false)));
        let (segs, p) = layout::arrange(segs, |s| win::text_width(dc.0, fonts.for_role(s.font), &s.text), dpi, g.width());
        let (l, r) = layout::claude_span(&segs, &p).expect("칩 범위");
        let pad = win::px(dpi, layout::PAD_DIP);
        assert!(l > pad && r <= g.width() - pad && r - l > win::px(dpi, 30.0), "dpi {dpi}: span {l}..{r}");
    }
}
