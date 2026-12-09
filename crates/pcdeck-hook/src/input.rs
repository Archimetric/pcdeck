//! 표준 입력 읽기 — 16 MiB 상한, 넘는 부분은 읽어 버림, 버퍼는 다 쓴 뒤 0 으로 덮음.
//!
//! 버퍼를 키울 때 `Vec` 의 재할당(옛 버퍼가 지워지지 않은 채 해제됨)을 쓰지 않는다: 새 버퍼를 만들어 복사한 뒤 옛 버퍼를
//! 지우고 놓는다. 그래서 훅 입력(프롬프트·도구 입력 등)이 지워지지 않은 해제 메모리에 남지 않는다.
//! 표준 라이브러리의 stdin 내부 버퍼(8 KiB)는 읽기 요청이 그보다 크면 거치지 않는다 — 여기서는 늘 64 KiB 단위로 읽는다.

use pcdeck_core::claude::receiver::sec::wipe;
use std::io::{ErrorKind, Read};

/// 표준 입력 상한(MASTERPLAN-R4 D-1).
pub const STDIN_MAX: usize = 16 * 1024 * 1024;
/// 읽기 단위·처음 크기.
pub const CHUNK: usize = 64 * 1024;

/// 읽은 입력. drop 에서 버퍼 전체를 지운다.
pub struct Input {
    data: Vec<u8>,
    filled: usize,
    /// 상한을 넘었다(넘는 부분은 읽어 버렸다 — 이 입력은 쓰지 않는다)
    pub overflow: bool,
}

impl Input {
    /// 읽은 바이트.
    pub fn bytes(&self) -> &[u8] {
        self.data.get(..self.filled).unwrap_or(&[])
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        wipe(&mut self.data);
    }
}

/// 끝(EOF)이나 오류까지 읽는다. 오류는 끝으로 본다(읽은 데까지만 쓴다 — 어차피 잘린 JSON 이면 버려진다).
pub fn read_all<R: Read>(mut r: R, max: usize) -> Input {
    let first = CHUNK.min(max.max(1));
    let mut input = Input { data: vec![0u8; first], filled: 0, overflow: false };
    loop {
        if input.filled == input.data.len() {
            if input.data.len() >= max {
                // 상한에 닿음 — 한 바이트라도 더 있으면 넘침, 나머지는 읽어 버린다.
                input.overflow = drain(&mut r);
                return input;
            }
            let new_len = input.data.len().saturating_mul(2).min(max);
            let mut bigger = vec![0u8; new_len];
            if let (Some(dst), Some(src)) = (bigger.get_mut(..input.filled), input.data.get(..input.filled)) {
                dst.copy_from_slice(src);
            }
            wipe(&mut input.data);
            input.data = bigger;
        }
        let Some(spare) = input.data.get_mut(input.filled..) else { return input };
        match r.read(spare) {
            Ok(0) => return input,
            Ok(n) => input.filled = input.filled.saturating_add(n).min(input.data.len()),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return input,
        }
    }
}

/// 남은 입력을 끝까지 읽어 버린다. 반환 = 한 바이트라도 있었는가.
fn drain<R: Read>(r: &mut R) -> bool {
    let mut scratch = vec![0u8; CHUNK];
    let mut any = false;
    loop {
        match r.read(&mut scratch) {
            Ok(0) => break,
            Ok(_) => any = true,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    wipe(&mut scratch);
    any
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn reads_small_input_whole() {
        let i = read_all(Cursor::new(b"{\"a\":1}".to_vec()), STDIN_MAX);
        assert_eq!(i.bytes(), b"{\"a\":1}");
        assert!(!i.overflow);
    }

    #[test]
    fn grows_past_first_chunk() {
        let data = vec![b'x'; CHUNK * 3 + 17];
        let i = read_all(Cursor::new(data.clone()), STDIN_MAX);
        assert_eq!(i.bytes(), &data[..]);
        assert!(!i.overflow);
    }

    #[test]
    fn exactly_at_limit_is_not_overflow() {
        let max = CHUNK * 2;
        let i = read_all(Cursor::new(vec![b'y'; max]), max);
        assert_eq!(i.bytes().len(), max);
        assert!(!i.overflow);
    }

    #[test]
    fn over_limit_is_drained_and_flagged() {
        let max = CHUNK * 2;
        let mut c = Cursor::new(vec![b'z'; max + 5 * CHUNK + 3]);
        let i = read_all(&mut c, max);
        assert!(i.overflow);
        assert_eq!(c.position() as usize, max + 5 * CHUNK + 3, "남은 입력을 끝까지 읽어 버린다");
    }
}
