//! 상대가 준 글자 정규화 (PAIRING-SPEC v0.2.3 §21, 검토서 S-04, MASTERPLAN-R5 D-17) — 순수 함수(OS 호출은 NFC 1개뿐).
//!
//! 상대에게서 온 모든 문자열(XX 3·`hello` 의 `name`·`app_version`, `state_request` 응답의 `display_name`·`active_mode_name`·
//! `os_build`·`app_version`, `preset_list_request` 의 `name`, 알림에 끼워 넣는 기기 이름)은 **신뢰하지 않는 표시용 데이터**다.
//! 받는 즉시 [`normalize`] 를 거친 [`PeerText`] 만 화면·DB(`devices.display_name`·`pairing_attempts.peer_label`)에 들어간다 —
//! [`PeerText`] 는 이 모듈 밖에서 만들 수 없다(정규화를 건너뛸 길이 타입으로 막힘).
//!
//! 단계(§21 표 "코어 — 받는 즉시 정규화"):
//! 1. UTF-8 검증 — 잘못된 바이트 = [`TextError::InvalidUtf8`](호출자가 그 메시지를 `INVALID_REQUEST`, 페어링이면 중단).
//! 2. 제거 — C0(U+0000–001F)·DEL(U+007F)·C1(U+0080–009F) 제어 문자, 방향 제어(U+200E·U+200F·U+202A–202E·U+2066–2069
//!    **+ U+061C ARABIC LETTER MARK**), 제로폭(U+200B–200D·U+2060·U+FEFF), 태그 문자(U+E0000–E007F).
//! 3. NFC — Windows `NormalizeString(NormalizationC, …)`(아래 대조). 실패하면 이 단계만 건너뛴다(§21 ② "안 되면 NFC 단계를
//!    빼고 ③~⑥ 만" — 시각적 동형 문자 잔여는 지문 대조가 막는다). 실패 여부는 [`PeerText::nfc_applied`].
//! 4. 앞뒤 공백 정리(`char::is_whitespace` — 유니코드 White_Space).
//! 5. 64바이트 상한 — UTF-8 **글자 경계**에서 자른다(글자 중간 절단 금지), 자른 뒤 끝 공백을 다시 정리.
//! 6. 빈 문자열이면 [`EMPTY_NAME`]("이름 없음").
//!
//! **사양과 다르게 한 곳 두 가지**(보고 대상):
//! - 순서: 사양 표는 NFC(②) 다음 제거(③)다. 그 순서는 `e + U+200B + U+0301` 에서 NFC 가 제로폭에 막혀 합치지 못한 뒤 제로폭이
//!   지워져 결과가 NFC 가 아니게 된다(같은 입력을 두 번 정규화하면 값이 달라짐 — `peers_text.rs` 의 고정점 시험). 그래서
//!   **제거 → NFC** 로 둔다. NFC 는 위 제거 대상 글자를 새로 만들지 않으므로(정준 분해·합성 결과에 제어·형식 문자 없음) 제거는
//!   한 번으로 충분하다.
//! - U+061C(ALM)는 유니코드 양방향 알고리즘(UAX #9)의 명시적 방향 표시 문자인데 §21 목록에 빠져 있어 방향 제어로 함께 지운다.
//!
//! `NormalizeString` 공식 문서 대조(learn.microsoft.com `nf-winnls-normalizestring`, 2026-11-18, evidence 1건):
//! "Normalizes characters of a text string according to Unicode 4.0 TR#15" · `cwSrcLength` 를 명시하면 출력에 NUL 을 붙이지
//! 않는다("does not null-terminate the string if the input string length is explicitly specified") · `cwDstLength = 0` 이면
//! "estimated buffer length" · 반환 ≤ 0 = 실패, `ERROR_INSUFFICIENT_BUFFER` 면 반환값의 음수가 새 추정 크기(문서 예제는 최대
//! 10번 반복), `ERROR_NO_UNICODE_TRANSLATION` = "Invalid Unicode was found", Windows Vista 이상(kernel32). 그래서 빈 입력은
//! 부르기 전에 처리하고(반환 0 이 실패와 구별되지 않음), 추정 → 호출을 최대 10번 반복한다.

use std::fmt;
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, GetLastError};
use windows::Win32::Globalization::{NormalizationC, NormalizeString};

/// 정규화한 글자의 UTF-8 바이트 상한(§21 ⑤).
pub const MAX_BYTES: usize = 64;
/// 정규화 결과가 비었을 때(§21 ⑥, 한국어 — 시험 호환. 넣는 글자는 정규화하는 때의 지금 언어).
pub const EMPTY_NAME: &str = crate::i18n::table::resp_peers::EMPTY_NAME.ko;
/// 인증 전(코드 확인 전) 이름에 붙이는 꼬리표(§21 "인증 전 이름", §6.4 XX 3 — 한국어, 표시는 지금 언어).
pub const UNVERIFIED_TAG: &str = crate::i18n::table::resp_peers::UNVERIFIED_TAG.ko;
/// `NormalizeString` 추정·재시도 횟수 상한(문서 예제의 `maxIterations`).
const NFC_MAX_TRIES: usize = 10;

/// 정규화를 거친 상대 글자. 이 모듈의 [`normalize`]·[`normalize_str`] 로만 만들어진다.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct PeerText {
    text: String,
    nfc_applied: bool,
}

impl PeerText {
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// NFC 단계가 실제로 적용됐는가(거짓 = `NormalizeString` 실패로 건너뜀 — 나머지 단계는 적용됨).
    pub fn nfc_applied(&self) -> bool {
        self.nfc_applied
    }

    pub fn into_string(self) -> String {
        self.text
    }
}

impl fmt::Display for PeerText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl fmt::Debug for PeerText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PeerText({:?})", self.text)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextError {
    /// UTF-8 이 아니다(§21 ①).
    InvalidUtf8,
}

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TextError::InvalidUtf8 => f.write_str("text from the peer is not UTF-8"),
        }
    }
}

impl std::error::Error for TextError {}

/// 받은 바이트 → 정규화한 글자(§21 ①~⑥).
pub fn normalize(raw: &[u8]) -> Result<PeerText, TextError> {
    let s = std::str::from_utf8(raw).map_err(|_| TextError::InvalidUtf8)?;
    Ok(normalize_str(s))
}

/// 이미 UTF-8 로 확인된 글자(JSON 파서가 낸 `String` 등) → 정규화한 글자(§21 ②~⑥).
pub fn normalize_str(s: &str) -> PeerText {
    let stripped: String = s.chars().filter(|c| !is_stripped(*c)).collect();
    let (nfc, nfc_applied) = match nfc(&stripped) {
        Some(n) => (n, true),
        None => (stripped, false),
    };
    let trimmed = nfc.trim();
    let cut = cut_at_char_boundary(trimmed, MAX_BYTES).trim_end();
    let text = if cut.is_empty() { crate::i18n::table::resp_peers::EMPTY_NAME.now().to_owned() } else { cut.to_owned() };
    PeerText { text, nfc_applied }
}

/// [`normalize_display`] 의 결과 — 표시용 글자 하나와 "지운 글자가 있었는가" 표시.
#[derive(Clone, PartialEq, Eq)]
pub struct DisplayText {
    text: String,
    altered: bool,
}

impl DisplayText {
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// 제어·방향·제로폭·태그 글자를 지웠는가(R12 H-1 — 화면이 "표시할 수 없는 글자가 있었습니다" 꼬리표를 붙인다).
    pub fn altered(&self) -> bool {
        self.altered
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

/// 버릴 때 글자 칸을 0 으로 덮는다(기기 이름·일련번호가 해제된 메모리에 남지 않게).
impl Drop for DisplayText {
    fn drop(&mut self) {
        super::crypto::wipe_string(&mut self.text);
    }
}

impl fmt::Debug for DisplayText {
    /// 값은 찍지 않는다(장치 글자 — 기기 이름·일련번호가 로그·패닉 메시지로 새지 않게).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DisplayText(len={}, altered={})", self.text.len(), self.altered)
    }
}

/// 장치·펌웨어·다른 프로그램이 정한 글자(CPU·GPU 이름, Windows 판 이름, 일련번호 …) → 화면에 실을 수 있는 글자(R12 H-1).
/// [`normalize_str`] 와 같은 제거 → NFC → 앞뒤 공백 정리를 하되 이름 자리표시("이름 없음")는 넣지 않고(빈 값은 빈 값 — 호출자가
/// "없음" 으로 다룬다), 상한은 호출자가 정하며 넘으면 UTF-8 글자 경계에서 자르고 `…` 를 붙인다(`…` 포함 `max_bytes` 이하).
/// `altered` 는 **지운 글자가 있을 때만** 참이다(자른 것·NFC 로 합친 것은 아님).
pub fn normalize_display(s: &str, max_bytes: usize) -> DisplayText {
    let stripped: String = s.chars().filter(|c| !is_stripped(*c)).collect();
    let altered = stripped.len() != s.len();
    let composed = nfc(&stripped).unwrap_or(stripped);
    let trimmed = composed.trim();
    let text = if trimmed.len() <= max_bytes {
        trimmed.to_owned()
    } else {
        const ELLIPSIS: &str = "…";
        let head = cut_at_char_boundary(trimmed, max_bytes.saturating_sub(ELLIPSIS.len())).trim_end();
        format!("{head}{ELLIPSIS}")
    };
    DisplayText { text, altered }
}

/// 인증 전 이름 표시(§21 — 호스트 대기 알림·틀린 코드 경고에서만). 승인 창·기기 카드는 `hello` 값([`PeerText`] 그대로).
pub fn unverified_label(name: &PeerText) -> String {
    format!("{} {}", crate::i18n::table::resp_peers::UNVERIFIED_TAG.now(), name.as_str())
}

/// 지우는 글자인가(§21 ③ + U+061C).
pub fn is_stripped(c: char) -> bool {
    matches!(
        u32::from(c),
        0x0000..=0x001F            // C0
            | 0x007F               // DEL
            | 0x0080..=0x009F      // C1
            | 0x061C               // ARABIC LETTER MARK (UAX #9 방향 표시)
            | 0x200E | 0x200F      // LRM·RLM
            | 0x202A..=0x202E      // LRE·RLE·PDF·LRO·RLO
            | 0x2066..=0x2069      // LRI·RLI·FSI·PDI
            | 0x200B..=0x200D      // ZWSP·ZWNJ·ZWJ
            | 0x2060               // WORD JOINER
            | 0xFEFF               // ZWNBSP(BOM)
            | 0xE0000..=0xE007F // 태그 문자
    )
}

/// `max` 바이트 이하가 되도록 UTF-8 글자 경계에서 자른다.
pub fn cut_at_char_boundary(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// NFC. 빈 입력은 그대로. 실패하면 `None`(호출자가 이 단계를 건너뛴다).
fn nfc(s: &str) -> Option<String> {
    if s.is_empty() {
        return Some(String::new());
    }
    let src: Vec<u16> = s.encode_utf16().collect();
    if i32::try_from(src.len()).is_err() {
        return None;
    }
    // SAFETY: src 는 유효한 UTF-16 버퍼(길이 명시 — NUL 없음), 출력 없음(크기 추정 요청).
    let mut estimate = unsafe { NormalizeString(NormalizationC, &src, None) };
    for _ in 0..NFC_MAX_TRIES {
        if estimate <= 0 {
            return None;
        }
        let mut dst = vec![0u16; usize::try_from(estimate).ok()?];
        // SAFETY: src 는 위와 같고, dst 는 estimate 글자의 쓰기 버퍼(길이를 함수에 그대로 준다).
        let n = unsafe { NormalizeString(NormalizationC, &src, Some(&mut dst)) };
        if n > 0 {
            dst.truncate(usize::try_from(n).ok()?);
            return String::from_utf16(&dst).ok();
        }
        // SAFETY: 바로 앞 호출의 스레드 오류 값을 읽기만 한다.
        if unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
            return None;
        }
        estimate = n.checked_neg()?;
    }
    None
}
