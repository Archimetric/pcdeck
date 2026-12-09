//! `user_api` 하위 동작의 비트 규칙 단위 시험(파일 길이로 나눔 — OS 를 부르지 않는다).

use super::*;

#[test]
fn merge_bits_keeps_other_bits() {
    assert_eq!(merge_bits(0xFFFF_FFFF, HOTKEYACTIVE, 0), 0xFFFF_FFFB);
    assert_eq!(merge_bits(0x0000_0001, HOTKEYACTIVE, HOTKEYACTIVE), 0x0000_0005);
    assert_eq!(merge_bits(0x0000_00F0, HOTKEYACTIVE, 0xFFFF_FFFF), 0x0000_00F4, "mask 밖 비트는 value 에서 오지 않는다");
}

#[test]
fn raw_round_trip_per_op() {
    for op in UserOp::ALL {
        let raw = 0xA5A5_A5A0u32;
        let v = op.from_raw(raw);
        assert!(op.valid(v) || op.numeric(), "{op:?} {v}");
        if op.mask().is_some() {
            // 같은 값을 다시 넣으면 자리는 그대로
            assert_eq!(op.into_raw(raw, v), raw, "{op:?}");
        }
    }
    assert_eq!(UserOp::ShowExtensions.into_raw(0b101, 1), 0b111);
    assert_eq!(UserOp::ShowAllObjects.into_raw(0b111, 0), 0b110);
    assert_eq!(UserOp::ShowExtensions.from_raw(0b010), 1);
    assert_eq!(UserOp::UiEffects.from_raw(7), 1);
}

#[test]
fn json_names_follow_the_spec() {
    assert_eq!(UserOp::KeyboardDelay.json_name(), "spi");
    assert_eq!(UserOp::FilterKeysHotkey.json_name(), "spi_flags");
    assert_eq!(UserOp::ShowAllObjects.json_name(), "shell");
    assert!(UserOp::ALL.iter().all(|o| o.as_str().starts_with("spi.") || o.as_str().starts_with("shell_state.")));
}
