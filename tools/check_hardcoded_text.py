"""하드코딩 화면 문자열 검사 - AC-103 "화면 문자열 중 문구 표 밖 0" (SPEC-R13 D-11, 03 F-36.3).

무엇을 세나 (한글 = 한글 음절·자모가 한 글자라도 든 것):
  - Rust (.rs): 한글이 든 문자열 리터럴 ("…", r"…", r#"…"#) - 리터럴 하나 = 1
  - JS (.js): 한글이 든 문자열 리터럴 ('…', "…", `…` 템플릿 - 템플릿은 고정 부분에 한글이 있으면 1, ${…} 안은 따로 셈)
  - HTML (.html): 한글이 든 글자 노드, 그리고 속성 title·aria-label·placeholder·alt·value 의 값 - 하나 = 1
    (<script>…</script> 안은 JS 로 센다, <style> 안은 세지 않는다)

범위 (화면에 글자를 내보내는 곳):
  - crates/pcdeck/src        네이티브 앱(막대·덱·카드·알림 말풍선·트레이·대시보드 다리)
  - crates/pcdeck-setup/src  설치기
  - ui/dashboard             대시보드(.js·.html)
  - crates/pcdeck-core/src   코어 - "응답 만드는 모듈"의 기준: 화면으로 가는 글자(IF-09 응답의 *_ko·message, 오류 문구, 알림
    문구, 결과 줄)가 ipc 뿐 아니라 엔진·서비스·알림·저장 모듈 곳곳에서 만들어져 모듈 단위로 가를 수 없다. 그래서 src 전체를 범위로
    두고, 화면에 안 나가는 글자(로그·expect·SQL)는 영어로 바꾸거나 같은 줄에 text-exempt 를 단다(T-B4). 빼는 것은 아래 목록뿐.

빼는 것:
  - 문구 표 파일: crates/pcdeck-core/src/i18n/table/** 와 설치기 두 언어 표 crates/pcdeck-setup/src/text.rs (T-B5, D-5).
    (옛 화면 보충 표 ui/dashboard/winset-strings.js 는 R13 T-A1b 에서
    비워 표 목록에서 뺐고 T-B3 에서 격리했다 - 같은 이름으로 다시 만들어 한글 문구를 넣으면 표 밖 문자열로 센다)
  - 주석: Rust // · /* */ · /// · //! , JS // · /* */ , HTML <!-- -->
  - 시험: tests/ 폴더, 이름이 tests.rs 또는 *_tests.rs 인 파일, #[cfg(test)] 가 붙은 항목(mod 블록·함수) 과
    #[cfg(test)] mod 이름; 이 가리키는 파일, #[test] 함수
  - 같은 줄에 text-exempt 표시: Rust/JS "// text-exempt: <이유>" 또는 "/* text-exempt: <이유> */", HTML "<!-- text-exempt: <이유> -->"
    (이유가 비어 있으면 표시로 치지 않는다. 여러 줄 리터럴은 시작 줄이나 끝 줄)
  - 고유 이름 허용 목록 tools/text_allow.txt - 한 줄에 글자 하나, 리터럴 값 전체가 그 글자와 같을 때만(부분 일치 아님)

기준선 모드 (이전 중 - 게이트에서는 0):
  - tools/hardcoded_text_baseline.json 에 파일별 개수. 어느 파일이든 기준선보다 늘면 실패(기준선에 없는 파일 = 0).
  - 줄면 통과 + "기준선을 낮추세요" 안내. --update-baseline 으로만 낮춘다 - 하나라도 늘었으면 거부(올리기 금지).
  - 처음 한 번은 --init-baseline (기준선 파일이 이미 있으면 거부).
  - --gate : 기준선과 무관하게 전체 0 이어야 통과(R13-G).

사용:  python -I -X utf8 tools/check_hardcoded_text.py [--list] [--update-baseline | --init-baseline | --gate]
       [--root DIR] [--baseline FILE] [--allow FILE]
종료 코드: 0 = 통과, 1 = 지적 있음(늘어남·거부), 2 = 읽기 오류·기준선 없음
"""

import argparse
import json
import pathlib
import re
import sys

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent

# (폴더, 확장자) - 저장소 기준 상대 경로
SCOPES = (
    ("crates/pcdeck/src", (".rs",)),
    ("crates/pcdeck-setup/src", (".rs",)),
    ("ui/dashboard", (".js", ".html")),
    ("crates/pcdeck-core/src", (".rs",)),
)
# 문구 표 - 폴더(끝이 /) 또는 파일
TABLE_FILES = (
    "crates/pcdeck-core/src/i18n/table/",
    # 설치기는 앱·코어에 기대지 않아 자기 두 언어 표를 둔다(SPEC-R13 D-5, R13 T-B5). 같은 규칙으로 센다 - 표 밖 설치기 글자는 지적.
    "crates/pcdeck-setup/src/text.rs",
)
DEFAULT_BASELINE = "tools/hardcoded_text_baseline.json"
DEFAULT_ALLOW = "tools/text_allow.txt"
HTML_ATTRS = ("title", "aria-label", "placeholder", "alt", "value")

HANGUL_RE = re.compile("[ᄀ-ᇿ㄰-㆏가-힣]")
EXEMPT_RE = re.compile(r"(?://|/\*|<!--)\s*text-exempt:\s*\S")
RAW_OR_BYTE_RE = re.compile(r'(b?)(r)(#*)"|(b)()()"')
CHAR_LITERAL_RE = re.compile(r"'(?:\\u\{[0-9a-fA-F]+\}|\\.|[^\\'\n])'")


def has_hangul(s):
    return HANGUL_RE.search(s) is not None


class Lit:
    """찾은 문자열 하나. line/end_line 은 1부터."""

    __slots__ = ("value", "line", "end_line")

    def __init__(self, value, line, end_line):
        self.value = value
        self.line = line
        self.end_line = end_line


# ---------------------------------------------------------------- Rust

def rust_tokens(text):
    """Rust 소스 -> (종류, 값, 시작 줄, 끝 줄) 목록. 종류: ident | string | punct. 주석은 버린다."""
    toks = []
    i, n, line = 0, len(text), 1
    while i < n:
        c = text[i]
        if c == "\n":
            line += 1
            i += 1
        elif c.isspace():
            i += 1
        elif text.startswith("//", i):
            while i < n and text[i] != "\n":
                i += 1
        elif text.startswith("/*", i):
            depth, i = 1, i + 2
            while i < n and depth:
                if text.startswith("/*", i):
                    depth, i = depth + 1, i + 2
                elif text.startswith("*/", i):
                    depth, i = depth - 1, i + 2
                else:
                    line += text[i] == "\n"
                    i += 1
        elif c in "rb" and RAW_OR_BYTE_RE.match(text, i):
            # r"…" · r#"…"# · br"…" · b"…" (식별자 가지는 위 갈래보다 먼저 - 식별자 중간에서는 여기 오지 않는다)
            m = RAW_OR_BYTE_RE.match(text, i)
            raw, hashes = bool(m.group(2)), m.group(3)
            m_end = m.end() - i
            start = i + m_end
            if raw:
                end = text.find('"' + hashes, start)
                end = n if end < 0 else end
                value, after = text[start:end], end + 1 + len(hashes)
            else:
                value, after = _rust_cooked(text, start)
            start_line = line
            line += text.count("\n", i, after)
            toks.append(("string", value, start_line, line))
            i = after
        elif c == "'" and CHAR_LITERAL_RE.match(text, i):
            i = CHAR_LITERAL_RE.match(text, i).end()  # 글자 리터럴('"' 등)
        elif c == "'":
            # 수명('a)·라벨 - 따옴표 뒤 식별자를 건너뛴다
            i += 1
            while i < n and (text[i].isalnum() or text[i] == "_"):
                i += 1
        elif c == '"':
            value, after = _rust_cooked(text, i + 1)
            start_line = line
            line += text.count("\n", i, after)
            toks.append(("string", value, start_line, line))
            i = after
        elif c.isalpha() or c == "_":
            j = i
            while j < n and (text[j].isalnum() or text[j] == "_"):
                j += 1
            toks.append(("ident", text[i:j], line, line))
            i = j
        else:
            toks.append(("punct", c, line, line))
            i += 1
    return toks


def _rust_cooked(text, i):
    """여는 따옴표 다음 위치 i 부터 닫는 따옴표까지 -> (값, 닫는 따옴표 다음 위치). 이스케이프는 대강 풀어도 된다(한글 판정만)."""
    out, n = [], len(text)
    while i < n and text[i] != '"':
        if text[i] == "\\" and i + 1 < n:
            if text[i + 1] == "u" and i + 2 < n and text[i + 2] == "{":
                close = text.find("}", i)
                try:
                    out.append(chr(int(text[i + 3:close], 16)))
                except ValueError:
                    pass
                i = close + 1
                continue
            out.append(text[i + 1])
            i += 2
            continue
        out.append(text[i])
        i += 1
    return "".join(out), i + 1


def _skip_item(toks, k):
    """toks[k] 부터 항목 하나(뒤따르는 속성 포함)를 건너뛴 다음 위치. 항목 = ';' 까지 또는 첫 '{' 블록의 짝 '}' 까지."""
    n = len(toks)
    # 뒤이은 속성 #[...]
    while k < n and _is_punct(toks[k], "#") and k + 1 < n and _is_punct(toks[k + 1], "["):
        k = _skip_brackets(toks, k + 1, "[", "]")
    depth = 0
    while k < n:
        kind, v = toks[k][0], toks[k][1]
        if kind == "punct" and v in "([":
            depth += 1
        elif kind == "punct" and v in ")]":
            depth -= 1
        elif kind == "punct" and v == ";" and depth == 0:
            return k + 1
        elif kind == "punct" and v == "{" and depth == 0:
            return _skip_brackets(toks, k, "{", "}")
        k += 1
    return k


def _skip_brackets(toks, k, open_, close):
    """toks[k] 가 open_ 일 때 짝이 맞는 close 다음 위치."""
    depth, n = 0, len(toks)
    while k < n:
        if toks[k][0] == "punct":
            if toks[k][1] == open_:
                depth += 1
            elif toks[k][1] == close:
                depth -= 1
                if depth == 0:
                    return k + 1
        k += 1
    return k


def _is_punct(tok, v):
    return tok[0] == "punct" and tok[1] == v


def _attr_at(toks, k):
    """toks[k] 가 '#' 이고 속성이면 (속성 안 토큰 값 목록, 다음 위치), 아니면 None."""
    if not _is_punct(toks[k], "#") or k + 1 >= len(toks):
        return None
    j = k + 1
    if not _is_punct(toks[j], "["):
        return None  # 안쪽 속성 #![…] 은 여기서 다루지 않는다 - 파일 전체 cfg(test) 는 rust_literals 가 따로 본다
    end = _skip_brackets(toks, j, "[", "]")
    return [t[1] for t in toks[j + 1:end - 1]], end


def _is_test_attr(vals):
    return vals == ["test"] or vals[:4] == ["cfg", "(", "test", ")"]


def rust_literals(text):
    """시험 항목을 뺀 Rust 문자열 리터럴 목록과, #[cfg(test)] mod 이름; 으로 선언된 시험 모듈 이름 집합."""
    toks = rust_tokens(text)
    # 파일 전체가 시험(#![cfg(test)])
    for k in range(min(len(toks), 400)):
        if _is_punct(toks[k], "#") and k + 2 < len(toks) and _is_punct(toks[k + 1], "!") and _is_punct(toks[k + 2], "["):
            end = _skip_brackets(toks, k + 2, "[", "]")
            if [t[1] for t in toks[k + 3:end - 1]][:4] == ["cfg", "(", "test", ")"]:
                return [], set()
    lits, test_mods, k, n = [], set(), 0, len(toks)
    while k < n:
        attr = _attr_at(toks, k)
        if attr is not None:
            vals, after = attr
            if _is_test_attr(vals):
                # 시험 항목: 바깥 모듈 파일 선언(mod 이름;)이면 그 이름을 기억
                j = after
                while j < n and _attr_at(toks, j) is not None:
                    j = _attr_at(toks, j)[1]
                if j + 2 < n and toks[j][:2] == ("ident", "mod") and toks[j + 1][0] == "ident" and _is_punct(toks[j + 2], ";"):
                    test_mods.add(toks[j + 1][1])
                k = _skip_item(toks, after)
                continue
            k = after  # 다른 속성 안의 문자열(#[doc = "…"]·#[cfg(feature = "…")])은 화면 글자가 아니다
            continue
        kind, v, line, end_line = toks[k]
        if kind == "string":
            lits.append(Lit(v, line, end_line))
        k += 1
    return lits, test_mods


# ---------------------------------------------------------------- JS

_REGEX_AFTER_WORDS = {"return", "typeof", "instanceof", "in", "of", "new", "delete", "void", "throw", "case", "do", "else", "yield", "await"}


def js_literals(text, start_line=1):
    """JS 소스 -> 문자열 리터럴 목록(주석 버림, 정규식 리터럴 건너뜀). 템플릿의 ${…} 안은 다시 읽는다."""
    lits = []
    _js_scan(text, 0, len(text), start_line, lits)
    return lits


def _js_scan(text, i, n, line, lits, stop_at_brace=False):
    """i 부터 n 까지 읽는다. stop_at_brace 면 짝 없는 '}' 에서 멈춘다. (다음 위치, 줄) 을 돌려준다."""
    prev = ""  # 직전 의미 있는 토큰(정규식 판정용): 'id' | 'num' | 기호 글자 | 낱말
    depth = 0
    while i < n:
        c = text[i]
        if c == "\n":
            line += 1
            i += 1
        elif c.isspace():
            i += 1
        elif text.startswith("//", i):
            while i < n and text[i] != "\n":
                i += 1
        elif text.startswith("/*", i):
            end = text.find("*/", i + 2)
            end = n if end < 0 else end + 2
            line += text.count("\n", i, end)
            i = end
        elif c in "'\"":
            j, out = i + 1, []
            while j < n and text[j] != c and text[j] != "\n":
                if text[j] == "\\" and j + 1 < n:
                    if text[j + 1] == "\n":
                        line += 1
                    out.append(text[j + 1])
                    j += 2
                    continue
                out.append(text[j])
                j += 1
            lits.append(Lit("".join(out), line, line))
            i, prev = (j + 1 if j < n and text[j] == c else j), "id"
        elif c == "`":
            start_line, j, parts = line, i + 1, []
            while j < n and text[j] != "`":
                if text[j] == "\\" and j + 1 < n:
                    parts.append(text[j + 1])
                    line += text[j + 1] == "\n"
                    j += 2
                elif text.startswith("${", j):
                    j, line = _js_scan(text, j + 2, n, line, lits, stop_at_brace=True)
                    parts.append(" ")
                else:
                    parts.append(text[j])
                    line += text[j] == "\n"
                    j += 1
            lits.append(Lit("".join(parts), start_line, line))
            i, prev = j + 1, "id"
        elif c == "/" and (prev == "" or (prev not in ("id", "num", ")", "]", "}")) or prev in _REGEX_AFTER_WORDS):
            # 정규식 리터럴 - [...] 안의 / 는 끝이 아니다
            j, in_class = i + 1, False
            while j < n and text[j] != "\n":
                ch = text[j]
                if ch == "\\":
                    j += 2
                    continue
                if ch == "[":
                    in_class = True
                elif ch == "]":
                    in_class = False
                elif ch == "/" and not in_class:
                    break
                j += 1
            j += 1
            while j < n and text[j].isalpha():
                j += 1
            i, prev = j, "id"
        elif c.isalpha() or c in "_$":
            j = i
            while j < n and (text[j].isalnum() or text[j] in "_$"):
                j += 1
            word = text[i:j]
            prev = word if word in _REGEX_AFTER_WORDS else "id"
            i = j
        elif c.isdigit():
            j = i
            while j < n and (text[j].isalnum() or text[j] in "._"):
                j += 1
            i, prev = j, "num"
        else:
            if c == "{":
                depth += 1
            elif c == "}":
                if stop_at_brace and depth == 0:
                    return i + 1, line
                depth -= 1
            prev = c
            i += 1
    return i, line


# ---------------------------------------------------------------- HTML

_TAG_RE = re.compile(r"<(/?)([a-zA-Z][a-zA-Z0-9-]*)([^>]*)>", re.S)
_ATTR_RE = re.compile(r"""([a-zA-Z_:][-a-zA-Z0-9_:.]*)\s*=\s*("([^"]*)"|'([^']*)'|([^\s"'>]+))""", re.S)


def html_literals(text):
    """HTML -> (글자 노드·지정 속성 값) 목록 + <script> 안 JS 리터럴. 주석은 줄 수를 지키며 공백으로 바꾼 뒤 읽는다."""
    def blank(m):
        return re.sub(r"[^\n]", " ", m.group(0))

    text = re.sub(r"<!--.*?-->", blank, text, flags=re.S)
    lits = []

    def line_at(pos):
        return text.count("\n", 0, pos) + 1

    pos = 0
    while True:
        m = _TAG_RE.search(text, pos)
        chunk_end = m.start() if m else len(text)
        chunk = text[pos:chunk_end]
        if chunk.strip():
            lits.append(Lit(chunk.strip(), line_at(pos + len(chunk) - len(chunk.lstrip())), line_at(chunk_end)))
        if not m:
            break
        closing, name, attrs = m.group(1), m.group(2).lower(), m.group(3)
        if not closing:
            for a in _ATTR_RE.finditer(attrs):
                if a.group(1).lower() in HTML_ATTRS:
                    value = next(v for v in (a.group(3), a.group(4), a.group(5)) if v is not None)
                    lits.append(Lit(value, line_at(m.start(3) + a.start()), line_at(m.start(3) + a.end())))
        pos = m.end()
        if not closing and name in ("script", "style"):
            close = re.compile(r"</" + name + r"\s*>", re.I).search(text, pos)
            body_end = close.start() if close else len(text)
            if name == "script":
                lits.extend(js_literals(text[pos:body_end], line_at(pos)))
            pos = close.end() if close else len(text)
    return lits


# ---------------------------------------------------------------- 파일·범위

def is_table_file(rel):
    return any(rel.startswith(t) if t.endswith("/") else rel == t for t in TABLE_FILES)


def is_test_path(rel):
    parts = rel.split("/")
    name = parts[-1]
    return "tests" in parts[:-1] or name in ("tests.rs",) or name.endswith("_tests.rs")


def load_allow(path):
    if path is None or not path.is_file():
        return set()
    out = set()
    for raw in path.read_text(encoding="utf-8").splitlines():
        s = raw.rstrip("\r")
        if s.strip() and not s.lstrip().startswith("#"):
            out.add(s.strip())
    return out


def child_module_paths(file_path, mod_name):
    """`mod 이름;` 이 가리키는 파일 후보(Rust 2018 규칙)."""
    stem = file_path.stem
    base = file_path.parent if stem in ("mod", "lib", "main") else file_path.parent / stem
    return [base / f"{mod_name}.rs", base / mod_name / "mod.rs"]


def scan_file(path, rel, allow):
    """한 파일의 지적 [(줄, 값)] 과, 시험 모듈로 선언된 하위 파일 경로 목록."""
    text = path.read_text(encoding="utf-8")
    lines = text.split("\n")
    suffix = path.suffix.lower()
    test_children = []
    if suffix == ".rs":
        lits, test_mods = rust_literals(text)
        for m in test_mods:
            test_children.extend(child_module_paths(path, m))
    elif suffix == ".js":
        lits = js_literals(text)
    else:
        lits = html_literals(text)
    found = []
    for lit in lits:
        if not has_hangul(lit.value):
            continue
        if lit.value.strip() in allow:
            continue
        span = {lit.line, lit.end_line}
        if any(1 <= ln <= len(lines) and EXEMPT_RE.search(lines[ln - 1]) for ln in span):
            continue
        found.append((lit.line, lit.value))
    return found, test_children


def collect(root, allow):
    """범위 안 파일별 지적 {상대 경로: [(줄, 값)]} (지적 0 인 파일 포함하지 않음). 범위 폴더가 없으면 OSError."""
    results, skip = {}, set()
    files = []
    for folder, exts in SCOPES:
        base = root / folder
        if not base.is_dir():
            raise OSError(f"범위 폴더가 없음: {folder}")
        for p in sorted(base.rglob("*")):
            if p.is_file() and p.suffix.lower() in exts:
                files.append(p)
    # 시험 모듈 파일을 먼저 모은다(선언한 파일이 뒤에 와도 빠지게)
    scanned = {}
    for p in files:
        rel = p.relative_to(root).as_posix()
        if is_table_file(rel) or is_test_path(rel):
            continue
        found, children = scan_file(p, rel, allow)
        scanned[rel] = found
        for c in children:
            skip.add(c.resolve())
    for p in files:
        rel = p.relative_to(root).as_posix()
        if rel in scanned and p.resolve() not in skip and scanned[rel]:
            results[rel] = scanned[rel]
    return results


def counts_of(results):
    return {rel: len(v) for rel, v in sorted(results.items())}


def area_of(rel):
    for folder, _ in SCOPES:
        if rel.startswith(folder + "/"):
            if folder == "ui/dashboard":
                return "ui/dashboard/index.html" if rel.endswith(".html") else "ui/dashboard (*.js)"
            return folder
    return "?"


def area_totals(counts):
    out = {}
    for rel, c in counts.items():
        out[area_of(rel)] = out.get(area_of(rel), 0) + c
    return out


def read_baseline(path):
    data = json.loads(path.read_text(encoding="utf-8"))
    files = data.get("files")
    if not isinstance(files, dict) or not all(isinstance(v, int) and v >= 0 for v in files.values()):
        raise ValueError("기준선 형식: {\"files\": {\"경로\": 개수}}")
    return files


def write_baseline(path, counts):
    data = {
        "_about": "tools/check_hardcoded_text.py 기준선 - 파일별 표 밖 한글 문자열 수. 늘면 실패, --update-baseline 으로만 낮춘다(SPEC-R13 D-11). 게이트 R13-G 에서 전부 0.",
        "total": sum(counts.values()),
        "files": {k: v for k, v in sorted(counts.items()) if v > 0},
    }
    path.write_text(json.dumps(data, ensure_ascii=False, indent=1) + "\n", encoding="utf-8", newline="\n")


def compare(counts, baseline):
    """(늘어난 [(경로, 지금, 기준)], 줄어든 [(경로, 지금, 기준)])."""
    up, down = [], []
    for rel in sorted(set(counts) | set(baseline)):
        now, base = counts.get(rel, 0), baseline.get(rel, 0)
        if now > base:
            up.append((rel, now, base))
        elif now < base:
            down.append((rel, now, base))
    return up, down


def main(argv=None):
    ap = argparse.ArgumentParser(description="하드코딩 화면 문자열 검사 (AC-103, SPEC-R13 D-11)")
    ap.add_argument("--root", type=pathlib.Path, default=REPO_ROOT)
    ap.add_argument("--baseline", type=pathlib.Path, default=None)
    ap.add_argument("--allow", type=pathlib.Path, default=None)
    ap.add_argument("--list", action="store_true", help="지적을 전부 줄 단위로 보인다")
    mode = ap.add_mutually_exclusive_group()
    mode.add_argument("--update-baseline", action="store_true", help="기준선을 지금 값으로 낮춘다(늘어난 파일이 있으면 거부)")
    mode.add_argument("--init-baseline", action="store_true", help="기준선 파일을 처음 만든다(이미 있으면 거부)")
    mode.add_argument("--gate", action="store_true", help="기준선과 무관하게 전체 0 이어야 통과(R13-G)")
    args = ap.parse_args(argv)
    root = args.root.resolve()
    baseline_path = args.baseline or (root / DEFAULT_BASELINE)
    allow = load_allow(args.allow or (root / DEFAULT_ALLOW))
    try:
        results = collect(root, allow)
    except (OSError, UnicodeDecodeError) as e:
        print(f"[오류] {e}", file=sys.stderr)
        return 2
    counts = counts_of(results)
    total = sum(counts.values())
    if args.list:
        for rel, items in sorted(results.items()):
            for line, value in items:
                print(f"{rel}:{line}: {value[:80]!r}")
    for area, c in sorted(area_totals(counts).items()):
        print(f"  {area}: {c}")
    print(f"표 밖 한글 문자열 {total}개 · 파일 {len(counts)}개 (허용 목록 {len(allow)}개)")

    if args.init_baseline:
        if baseline_path.exists():
            print(f"[거부] 기준선이 이미 있다: {baseline_path.name} - 낮추기는 --update-baseline", file=sys.stderr)
            return 1
        write_baseline(baseline_path, counts)
        print(f"기준선을 만들었다: 합계 {total}")
        return 0
    if args.gate:
        if total:
            print(f"[실패] 게이트: 표 밖 한글 문자열 {total}개 (0 이어야 함)")
            return 1
        print("게이트 통과: 0")
        return 0
    if not baseline_path.is_file():
        print(f"[오류] 기준선 파일이 없다: {baseline_path} (처음이면 --init-baseline)", file=sys.stderr)
        return 2
    try:
        baseline = read_baseline(baseline_path)
    except (ValueError, json.JSONDecodeError) as e:
        print(f"[오류] 기준선을 읽지 못함: {e}", file=sys.stderr)
        return 2
    up, down = compare(counts, baseline)
    for rel, now, base in up:
        print(f"[지적] {rel}: {now}개 > 기준선 {base}개 - 새 하드코딩 문자열은 문구 표 키로(또는 같은 줄 // text-exempt: <이유>)")
        for line, value in results.get(rel, [])[:20]:
            print(f"    {rel}:{line}: {value[:80]!r}")
    if args.update_baseline:
        if up:
            print(f"[거부] 기준선보다 늘어난 파일 {len(up)}개 - 기준선은 올릴 수 없다(낮추기만)", file=sys.stderr)
            return 1
        write_baseline(baseline_path, counts)
        print(f"기준선을 낮췄다: {sum(baseline.values())} -> {total}")
        return 0
    for rel, now, base in down:
        print(f"[안내] {rel}: {now}개 < 기준선 {base}개 - 기준선을 낮추세요(--update-baseline)")
    if up:
        print(f"[실패] 기준선보다 늘어난 파일 {len(up)}개")
        return 1
    print(f"통과 - 기준선 합계 {sum(baseline.values())}, 지금 {total}" + (f" (낮출 수 있는 파일 {len(down)}개)" if down else ""))
    return 0


if __name__ == "__main__":
    sys.exit(main())
