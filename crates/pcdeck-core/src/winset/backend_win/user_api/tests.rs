//! 실제 뒷단 `user_api` 의 OS 를 부르지 않는 단위 시험(파일 길이로 나눔). 실제 설정 왕복은 원격 시험 PC 실측 실행 파일 몫(RG5).

use super::*;

/// 구조체 배치가 문서와 같은 크기다(cbSize·uiParam 에 그대로 들어간다).
#[test]
fn accessibility_struct_sizes_match_the_documented_layout() {
    assert_eq!(core::mem::size_of::<STICKYKEYS>(), 8);
    assert_eq!(core::mem::size_of::<TOGGLEKEYS>(), 8);
    assert_eq!(core::mem::size_of::<FILTERKEYS>(), 24);
}

/// 문서 밖 값은 OS 를 부르기 전에 거부된다(실제 설정에 닿지 않음 — RG5).
#[test]
fn out_of_range_values_are_refused_before_any_os_call() {
    assert_eq!(user_set(UserOp::KeyboardDelay, 4), Err(BackendError::BadLocation));
    assert_eq!(user_set(UserOp::KeyboardSpeed, 32), Err(BackendError::BadLocation));
    assert_eq!(user_set(UserOp::StickyKeysHotkey, 1), Err(BackendError::BadLocation));
    assert_eq!(user_set(UserOp::ShowExtensions, 2), Err(BackendError::BadLocation));
    assert_eq!(user_set(UserOp::UiEffects, 2), Err(BackendError::BadLocation));
}

#[test]
fn spi_constants_match_the_documented_numbers() {
    let pairs = [
        (SPI_GETKEYBOARDDELAY, 0x0016),
        (SPI_SETKEYBOARDDELAY, 0x0017),
        (SPI_GETKEYBOARDSPEED, 0x000A),
        (SPI_SETKEYBOARDSPEED, 0x000B),
        (SPI_GETMENUSHOWDELAY, 0x006A),
        (SPI_SETMENUSHOWDELAY, 0x006B),
        (SPI_GETUIEFFECTS, 0x103E),
        (SPI_SETUIEFFECTS, 0x103F),
        (SPI_GETCLIENTAREAANIMATION, 0x1042),
        (SPI_SETCLIENTAREAANIMATION, 0x1043),
        (SPI_GETWINARRANGING, 0x0082),
        (SPI_SETWINARRANGING, 0x0083),
        (SPI_GETSTICKYKEYS, 0x003A),
        (SPI_SETSTICKYKEYS, 0x003B),
        (SPI_GETFILTERKEYS, 0x0032),
        (SPI_SETFILTERKEYS, 0x0033),
        (SPI_GETTOGGLEKEYS, 0x0034),
        (SPI_SETTOGGLEKEYS, 0x0035),
    ];
    for (c, n) in pairs {
        assert_eq!(c.0, n);
    }
    assert_eq!((SPIF_UPDATEINIFILE | SPIF_SENDCHANGE).0, 3);
    assert_eq!(SSF_SHOWEXTENSIONS.0, crate::winset::catalog::user_api::SSF_SHOWEXTENSIONS);
    assert_eq!(SSF_SHOWALLOBJECTS.0, crate::winset::catalog::user_api::SSF_SHOWALLOBJECTS);
    assert_eq!(SMTO_ABORTIFHUNG.0, 2);
    assert_eq!(WM_SETTINGCHANGE, 0x001A);
}
