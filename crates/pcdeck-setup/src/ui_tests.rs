//! 설치기 화면 그리기 시험 (R13 T-B5) — 창을 **보이지 않게** 만들어(`open`, `ShowWindow` 를 부르지 않는다) 화면 여섯 가지를 두 언어 × 세
//! 테마(어두운·밝은·고대비)로 메모리 비트맵에 그리고, 배치가 창 안에 들어오는지·바탕·타일·단추·링크 자리의 색이 팔레트와 같은지 본다.
//! 사용자 PC 에 창이 뜨지 않고, 시험 위치(`place`)만 쓴다. 환경 변수 `PCDECK_SETUP_SHOTS` 에 폴더를 주면 그린 화면을 `<이름>.bgra`
//! (앞 8바이트 = 너비·높이 u32 LE, 뒤 = BGRA 픽셀)로 그 폴더에 남긴다 — 사람이 볼 캡처로 바꾸는 일은 시험 밖(파이썬 `write_png`).
#![cfg(feature = "test-root")]

use super::*;
use crate::install::tests::{drop_reg, place};
use crate::lang::Lang;
use crate::uninstall::Finished;
use crate::version::Version;
use windows::Win32::Graphics::Gdi::{BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDIBits, HBITMAP};

struct Shot {
    w: i32,
    h: i32,
    bgra: Vec<u8>,
    layout_ok: Result<(), String>,
    pal: Palette,
    /// (타일 안쪽 한 점, 주 단추 왼쪽 안쪽 한 점, 링크 글자 줄 영역, 창 바탕 한 점) — 단추·링크가 없으면 `None`
    probes: Probes,
}

#[derive(Default)]
struct Probes {
    tile: (i32, i32),
    primary: Option<(i32, i32)>,
    secondary: Option<(i32, i32)>,
    link: Option<RECT>,
    check: Option<(i32, i32)>,
}

fn px_at(s: &Shot, x: i32, y: i32) -> Rgb {
    let i = ((y * s.w + x) * 4) as usize;
    (s.bgra[i + 2], s.bgra[i + 1], s.bgra[i])
}

/// 이 스레드에서 창(숨김)을 열고, `build` 가 만든 화면으로 바꾼 뒤 메모리에 그린다.
fn draw(lang: Lang, theme: Theme, build: impl FnOnce(&Ctx) -> View) -> Shot {
    let _g = crate::lang::test_lock();
    crate::lang::set_current(lang);
    let (_place, target) = place(&format!("ui-{}-{theme:?}", lang.code()));
    let ctx = Ctx { target, version: Version(0, 1, 0), payload: Err("none"), continue_extra: Vec::new() };
    let hwnd = open(ctx.clone(), &Start::UninstallAsk, Auto::default(), true, Some(theme)).expect("창을 만들지 못함");
    set_view(build(&ctx));
    let shot = with(|s| {
        let (w, h) = (px(s.dpi, WIDTH_DIP), s.layout.height);
        let l = &s.layout;
        let p = |d: f64| px(s.dpi, d);
        let mut problems = Vec::new();
        let inside = |name: &str, r: RECT, problems: &mut Vec<String>| {
            if r.left < 0 || r.right > w || r.top < 0 || r.bottom > h || r.right <= r.left || r.bottom <= r.top {
                problems.push(format!("{name} 가 창 밖: {r:?} (창 {w}x{h})"));
            }
        };
        inside("heading", l.heading, &mut problems);
        inside("tile", l.tile, &mut problems);
        for (i, (label, rc)) in l.rows.iter().enumerate() {
            inside(&format!("row{i}"), *rc, &mut problems);
            if rc.right > l.tile.right || rc.bottom > l.tile.bottom {
                problems.push(format!("row{i} 가 타일 밖"));
            }
            if let Some(lb) = label {
                inside(&format!("label{i}"), *lb, &mut problems);
            }
        }
        for (name, r) in [("check", l.check), ("note", l.note), ("link", l.link), ("primary", l.primary), ("secondary", l.secondary)] {
            if let Some(r) = r {
                inside(name, r, &mut problems);
                if r.top < l.tile.bottom {
                    problems.push(format!("{name} 가 타일 위에 겹침"));
                }
            }
        }
        if let (Some(a), Some(b)) = (l.primary, l.secondary) {
            if b.right > a.left {
                problems.push("두 단추가 겹침".into());
            }
        }
        // 그리기
        let bgra = unsafe {
            let hdc = GetDC(Some(s.hwnd));
            let mem = CreateCompatibleDC(Some(hdc));
            let bmp: HBITMAP = CreateCompatibleBitmap(hdc, w, h);
            let old = SelectObject(mem, HGDIOBJ(bmp.0));
            paint(s, mem, w, h);
            SelectObject(mem, old);
            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let got = GetDIBits(hdc, bmp, 0, h as u32, Some(buf.as_mut_ptr().cast()), &mut bi, DIB_RGB_COLORS);
            assert_eq!(got, h, "GetDIBits");
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(mem);
            ReleaseDC(Some(s.hwnd), hdc);
            buf
        };
        let probes = Probes {
            tile: (l.tile.left + p(6.0), l.tile.top + p(5.0)),
            primary: l.primary.map(|r| (r.left + p(3.0), (r.top + r.bottom) / 2)),
            secondary: l.secondary.map(|r| (r.left + p(3.0), (r.top + r.bottom) / 2)),
            link: l.link,
            check: l.check.map(|r| (r.left + p(7.0), r.top + (r.bottom - r.top - p(14.0)) / 2 + 2)),
        };
        Shot { w, h, bgra, layout_ok: if problems.is_empty() { Ok(()) } else { Err(problems.join("; ")) }, pal: s.pal, probes }
    })
    .expect("상태 없음");
    // 정리: 상태와 숨긴 창
    STATE.with(|c| c.borrow_mut().take());
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    drop_reg(&ctx.target);
    shot
}

fn save(name: &str, s: &Shot) {
    let Ok(dir) = std::env::var("PCDECK_SETUP_SHOTS") else { return };
    let mut out = Vec::with_capacity(8 + s.bgra.len());
    out.extend_from_slice(&(s.w as u32).to_le_bytes());
    out.extend_from_slice(&(s.h as u32).to_le_bytes());
    out.extend_from_slice(&s.bgra);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(std::path::Path::new(&dir).join(format!("{name}.bgra")), out).unwrap();
}

// ---- 화면 여섯 가지 (실제 화면 만들기 함수 그대로)

fn screen_install(ctx: &Ctx) -> View {
    install_ask(ctx)
}

fn screen_uninstall(ctx: &Ctx) -> View {
    uninstall_ask(ctx)
}

fn screen_working(_ctx: &Ctx) -> View {
    working(text::TITLE_INSTALL.get(), &text::version_line("0.1.0"), text::WORK_CLEANUP.get().into())
}

fn screen_failed(_ctx: &Ctx) -> View {
    let lines = [text::ERR_RENAME.get().to_owned(), text::ERR_LOG_HINT.get().to_owned()];
    message(text::TITLE_INSTALL.get(), &text::version_line("0.1.0"), &lines, 2)
}

fn screen_installed(ctx: &Ctx) -> View {
    installed_done(ctx, &install::Report { shortcut_failed: true, autostart_failed: true, pending_old: 2 })
}

fn screen_uninstalled(ctx: &Ctx) -> View {
    let f = Finished {
        left: vec![("pcdeck-hook.exe".into(), "hash_mismatch".into()), ("PRIVACY.txt".into(), "hash_mismatch".into())],
        dir_removed: false,
        registry_removed: true,
    };
    uninstalled_done(ctx, &f, &Some(Some(r"D:\pcdeck-quarantine-sample-folder".to_owned())))
}

const SCREENS: [(&str, fn(&Ctx) -> View); 6] = [
    ("install", screen_install),
    ("uninstall", screen_uninstall),
    ("working", screen_working),
    ("failed", screen_failed),
    ("installed", screen_installed),
    ("uninstalled", screen_uninstalled),
];

/// 두 언어 × 세 테마 × 여섯 화면 = 36 장: 배치가 창 안에 들어오고, 바탕·타일·단추·체크 자리의 색이 팔레트와 같다. 고대비는 시스템 색.
#[test]
fn every_screen_fits_and_uses_the_palette_in_both_languages_and_all_themes() {
    for lang in [Lang::Ko, Lang::En] {
        for theme in [Theme::Dark, Theme::Light, Theme::HighContrast] {
            for (name, build) in SCREENS {
                let tag = format!("{name}-{}-{}", lang.code(), match theme { Theme::Dark => "dark", Theme::Light => "light", Theme::HighContrast => "hc" });
                let s = draw(lang, theme, build);
                save(&tag, &s);
                assert_eq!(s.layout_ok, Ok(()), "{tag}");
                let pal = s.pal;
                assert_eq!(px_at(&s, 1, 1), pal.ground, "{tag} 창 바탕");
                assert_eq!(px_at(&s, s.probes.tile.0, s.probes.tile.1), pal.tile, "{tag} 타일 채움");
                if let Some((x, y)) = s.probes.primary {
                    assert_eq!(px_at(&s, x, y), pal.primary.fill, "{tag} 주 단추 채움");
                }
                if let Some((x, y)) = s.probes.secondary {
                    assert_eq!(px_at(&s, x, y), pal.secondary.fill, "{tag} 보조 단추 채움");
                }
                if let Some((x, y)) = s.probes.check {
                    // 켜진 체크 상자(기본 켬): 상자 윗부분 가운데 — 채움(체크 표시 선은 지나지 않는 곳)
                    assert_eq!(px_at(&s, x, y), pal.check_on.fill, "{tag} 체크 상자 채움");
                }
                // 링크 줄: 설치 확인 화면에만 있고, 글자가 그려졌다(바탕 색이 아닌 픽셀이 있다)
                if name == "install" {
                    let r = s.probes.link.unwrap_or_else(|| panic!("{tag} 링크 자리가 없다"));
                    let mut ink = 0;
                    for y in r.top..r.bottom {
                        for x in r.left..r.right {
                            if px_at(&s, x, y) != pal.ground {
                                ink += 1;
                            }
                        }
                    }
                    assert!(ink > 40, "{tag} 링크 글자가 그려지지 않았다(바뀐 픽셀 {ink})");
                } else {
                    assert!(s.probes.link.is_none(), "{tag} 링크는 설치 확인 화면에만");
                }
            }
        }
    }
}

/// 고대비는 Windows 시스템 색 그대로 — 바탕 = COLOR_WINDOW, 타일도 COLOR_WINDOW, 주 단추 = COLOR_HOTLIGHT.
#[test]
fn high_contrast_screen_uses_the_system_window_color() {
    let s = draw(Lang::En, Theme::HighContrast, screen_install);
    let window = crate::theme::Palette::of(Theme::HighContrast).ground;
    assert_eq!(px_at(&s, 1, 1), window);
    assert_eq!(s.pal.primary.fill, crate::theme::Palette::of(Theme::HighContrast).primary.fill);
}

/// 어두운 테마의 화면은 R6 때부터의 모습 그대로다 — 바탕·타일·주 단추 색이 옛 값(`ui.rs` 의 옛 상수).
#[test]
fn dark_screen_keeps_the_old_colors() {
    let s = draw(Lang::Ko, Theme::Dark, screen_install);
    assert_eq!(px_at(&s, 1, 1), (0x0c, 0x0e, 0x16));
    assert_eq!(px_at(&s, s.probes.tile.0, s.probes.tile.1), (0x16, 0x19, 0x22));
    let (x, y) = s.probes.primary.unwrap();
    assert_eq!(px_at(&s, x, y), (0xa9, 0xd6, 0xff));
}

/// 링크가 있는 화면은 링크 자리를 눌렀을 때(`hit_at`) 문서 보기 동작이 나온다 — 단추·체크 상자와 겹치지 않는다.
#[test]
fn link_hit_area_is_distinct() {
    let _g = crate::lang::test_lock();
    crate::lang::set_current(Lang::En);
    let (_place, target) = place("ui-link-hit");
    let ctx = Ctx { target, version: Version(0, 1, 0), payload: Err("none"), continue_extra: Vec::new() };
    let hwnd = open(ctx.clone(), &Start::InstallAsk, Auto::default(), true, Some(Theme::Dark)).unwrap();
    with(|s| {
        let l = &s.layout;
        let r = l.link.expect("링크 자리");
        let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        assert_eq!(hit_at(l, cx, cy), Some(Hit::Link));
        // 링크 오른쪽 빈 곳(글자 밖)은 링크가 아니다
        assert_eq!(hit_at(l, r.right + 4, cy), None);
        for other in [l.primary, l.secondary, l.check].into_iter().flatten() {
            assert!(other.bottom <= r.top || other.top >= r.bottom || other.right <= r.left || other.left >= r.right, "링크와 겹침");
        }
        assert!(s.view.docs_link);
    });
    STATE.with(|c| c.borrow_mut().take());
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    drop_reg(&ctx.target);
}
