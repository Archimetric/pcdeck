"""문구 표 읽기 도우미 (R13 T-B2) — 파이썬 하네스가 화면 글자를 대조할 때 쓴다.

대시보드 화면 글자는 코어 문구 표(crates/pcdeck-core/src/i18n/table/*.rs)에 있고 화면 JS·index.html 은 키만 가진다. 그래서 "화면 파일에 이 한국어가 있다" 를
글자로 찾던 정적 검사는 "표의 한국어 열에 있다 + 화면 파일이 그 키를 쓴다" 로 바꾼다.

  from tests.r13.table_ko import KO, EN, uses_key
  KO["dash.edit.sched_title"]  ->  '예약'
  uses_key("dash.edit.sched_title", js_text, index_html_text)  ->  화면 파일이 그 키를 부르는가
"""

import pathlib
import re

REPO = pathlib.Path(__file__).resolve().parents[2]
TABLE_DIR = REPO / "crates" / "pcdeck-core" / "src" / "i18n" / "table"
_RE = re.compile(r'\bt\(\s*"([a-z0-9_.]+)"\s*,\s*"((?:[^"\\]|\\.)*)"\s*,\s*"((?:[^"\\]|\\.)*)"\s*,?\s*\)')


def _unescape(s):
    return re.sub(r'\\(["\\nrt])', lambda m: {"n": "\n", "r": "\r", "t": "\t"}.get(m.group(1), m.group(1)), s)


def _load():
    ko, en = {}, {}
    for f in sorted(TABLE_DIR.glob("*.rs")):
        if f.name == "mod.rs":
            continue
        for m in _RE.finditer(f.read_text(encoding="utf-8")):
            ko[m.group(1)] = _unescape(m.group(2))
            en[m.group(1)] = _unescape(m.group(3))
    return ko, en


KO, EN = _load()


def uses_key(key, *sources):
    """화면 파일(들)이 문구 키를 부르는가 — `t('이름')` 꼴(파일의 접두어 함수) 또는 전체 키 글자 또는 data-t 속성."""
    short = key.split(".", 2)[-1] if key.count(".") >= 2 else key
    for src in sources:
        if key in src or re.search(r"\bt[c]?\('" + re.escape(short) + r"'", src):
            return True
    return False
