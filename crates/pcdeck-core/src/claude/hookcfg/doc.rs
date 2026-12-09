//! 설정 파일 바이트 → 검사를 통과한 문서([`Doc`]). 통과 못 하면 **손대지 않는다**(I-H4) — 이유만 돌려준다.
//!
//! 검사 순서: 크기 상한 → UTF-16/32 BOM(거부) → UTF-8(거부) → 엄격 JSON([`crate::json::parse_with`] — 끝 쉼표·주석·
//! 중복 키·i64 밖 정수·무한대 실수 거부, DOC-ORACLE A-2 "엄격 JSON") → 루트가 객체 → 위치 스캐너.
//! UTF-8 BOM 은 받아들이고 **그대로 보존**한다(우리 편집은 BOM 뒤 텍스트에만).

use super::frag::Style;
use super::ident::{self, HookPlan, Who};
use super::scan::{self, Node};
use crate::json::{self, ParseErrorKind, ParseOptions, Value};

/// 설정 파일 크기 상한(4 MiB). Claude Code 의 `--settings` 상한이 2 MiB 라는 문서(A-13)보다 넉넉하게.
pub const MAX_SETTINGS_BYTES: usize = 4 << 20;
const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub bom: bool,
    /// BOM 을 뗀 원문
    pub text: String,
    pub root: Node,
    pub value: Value,
    pub style: Style,
}

/// 문서를 거부하는 이유.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocRefusal {
    TooLarge,
    /// UTF-16/UTF-32 BOM
    Utf16,
    NotUtf8,
    DuplicateKey,
    /// 그 밖의 JSON 구문 오류(끝 쉼표·주석·잘림 등)
    Syntax(ParseErrorKind),
    RootNotObject,
    /// 검증은 통과했는데 위치 스캐너가 실패(일어나면 결함)
    ScanFailed,
}

impl DocRefusal {
    /// 화면·기록용 코드(경로·값 없음).
    pub fn code(&self) -> &'static str {
        match self {
            DocRefusal::TooLarge => "too_large",
            DocRefusal::Utf16 => "utf16",
            DocRefusal::NotUtf8 => "not_utf8",
            DocRefusal::DuplicateKey => "duplicate_key",
            DocRefusal::Syntax(_) => "syntax",
            DocRefusal::RootNotObject => "root_not_object",
            DocRefusal::ScanFailed => "scan_failed",
        }
    }

    /// 사람용 문구(문구 표 `resp_hooks.rs`).
    pub fn msg(&self) -> crate::i18n::Msg {
        use crate::i18n::Msg;
        match self {
            DocRefusal::TooLarge => Msg::new("hooks.doc.too_large"),
            DocRefusal::Utf16 => Msg::new("hooks.doc.utf16"),
            DocRefusal::NotUtf8 => Msg::new("hooks.doc.not_utf8"),
            DocRefusal::DuplicateKey => Msg::new("hooks.doc.duplicate_key"),
            DocRefusal::Syntax(k) => Msg::new("hooks.doc.syntax").with_key("why", k.key()),
            DocRefusal::RootNotObject => Msg::new("hooks.doc.root_not_object"),
            DocRefusal::ScanFailed => Msg::new("hooks.doc.scan_failed"),
        }
    }

    /// 한국어 문구.
    pub fn message_ko(&self) -> String {
        self.msg().render(crate::i18n::Lang::Ko)
    }
}

impl Doc {
    pub fn load(bytes: &[u8]) -> Result<Doc, DocRefusal> {
        if bytes.len() > MAX_SETTINGS_BYTES {
            return Err(DocRefusal::TooLarge);
        }
        if bytes.starts_with(b"\xFF\xFE") || bytes.starts_with(b"\xFE\xFF") || bytes.starts_with(b"\x00\x00\xFE\xFF") {
            return Err(DocRefusal::Utf16);
        }
        let bom = bytes.starts_with(UTF8_BOM);
        let body = bytes.get(if bom { UTF8_BOM.len() } else { 0 }..).unwrap_or(&[]);
        let text = std::str::from_utf8(body).map_err(|_| DocRefusal::NotUtf8)?;
        // UTF-16 BOM 없이 저장된 UTF-16(NUL 바이트가 섞임) — from_utf8 은 통과할 수 있으므로 따로 막는다.
        if text.contains('\0') {
            return Err(DocRefusal::Utf16);
        }
        let opts = ParseOptions { max_depth: scan::MAX_DEPTH, max_bytes: MAX_SETTINGS_BYTES, allow_bom: false };
        let value = json::parse_with(text, &opts).map_err(|e| match e.kind {
            ParseErrorKind::DuplicateKey => DocRefusal::DuplicateKey,
            ParseErrorKind::InvalidUtf8 => DocRefusal::NotUtf8,
            ParseErrorKind::TooLarge => DocRefusal::TooLarge,
            k => DocRefusal::Syntax(k),
        })?;
        if value.as_object().is_none() {
            return Err(DocRefusal::RootNotObject);
        }
        let root = scan::scan(text).map_err(|_| DocRefusal::ScanFailed)?;
        if root.members().is_none() {
            return Err(DocRefusal::RootNotObject);
        }
        let style = Style::detect(text, &root);
        Ok(Doc { bom, text: text.to_owned(), root, value, style })
    }

    /// 새 텍스트를 이 문서의 BOM 규칙대로 바이트로.
    pub fn bytes_of(&self, text: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(text.len() + 3);
        if self.bom {
            out.extend_from_slice(UTF8_BOM);
        }
        out.extend_from_slice(text.as_bytes());
        out
    }
}

/// 문서의 연결 상태(값 나무 기준).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inspect {
    /// 계획 이벤트 중 우리 핸들러가 있는 것
    pub installed: Vec<&'static str>,
    /// 계획 이벤트 중 없는 것
    pub missing: Vec<&'static str>,
    /// 같은 이벤트에 우리 핸들러가 2개 이상인 이벤트 수(손으로 복사한 경우 — 제거는 전부 뺀다)
    pub duplicated: usize,
    /// 계획 밖 이벤트(예: 축소안 뒤 남은 `PreToolUse`)에 있는 우리 핸들러 수
    pub outside_plan: usize,
    /// 이전 위치의 pcdeck 항목 수
    pub legacy: usize,
    /// 루트 `disableAllHooks` 값(불리언일 때만)
    pub disable_all_hooks: Option<bool>,
    /// 루트 `allowManagedHooksOnly` 값(사용자 파일에서는 효과가 없을 수 있음 — 관리 정책 파일에서 의미, A-12)
    pub allow_managed_hooks_only: Option<bool>,
}

impl Inspect {
    pub fn of(v: &Value, exe: &str, plan: &HookPlan) -> Inspect {
        let mut out = Inspect {
            disable_all_hooks: v.get("disableAllHooks").and_then(Value::as_bool),
            allow_managed_hooks_only: v.get("allowManagedHooksOnly").and_then(Value::as_bool),
            legacy: ident::count_legacy(v, exe),
            ..Inspect::default()
        };
        for p in &plan.events {
            let name = p.event.as_str();
            match ident::count_ours(v, exe, name) {
                0 => out.missing.push(name),
                n => {
                    out.installed.push(name);
                    if n > 1 {
                        out.duplicated += 1;
                    }
                }
            }
        }
        if let Some(hooks) = v.get("hooks").and_then(Value::as_object) {
            for ev in hooks.keys() {
                if !plan.events.iter().any(|p| p.event.as_str() == ev) {
                    out.outside_plan += ident::count_ours(v, exe, ev);
                }
            }
        }
        out
    }

    /// 우리 핸들러가 어디에든 하나라도 있는가.
    pub fn any_ours(&self) -> bool {
        !self.installed.is_empty() || self.outside_plan > 0
    }
}

/// 값 나무에서 `who` 에 드는 핸들러 수(모든 이벤트).
pub fn count_where(v: &Value, exe: &str, who: &dyn Fn(Who) -> bool) -> usize {
    let Some(hooks) = v.get("hooks").and_then(Value::as_object) else { return 0 };
    hooks
        .values()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|g| g.get("hooks").and_then(Value::as_array))
        .flatten()
        .filter(|h| who(ident::classify_handler(h, exe)))
        .count()
}
