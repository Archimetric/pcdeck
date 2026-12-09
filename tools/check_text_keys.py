"""문구 표 검사 - AC-79 의 정적 절반 (03 §5.14 IF-13 "검사", R-035).

코어 소스의 문구 표(crates/pcdeck-core/src/i18n/table/*.rs 의 t("키", "한국어", "English") 한 줄들)를 읽어:
  1. 두 언어의 키 집합 일치 - 한쪽 언어가 빠진 줄(인자 2개 이하)은 그 키가 한쪽에만 있는 것
  2. 빈 문자열 0 (공백만 있는 것 포함)
  3. 자리 표시자 {name} 집합이 두 언어에서 같고, 짝 안 맞는 중괄호 0
  4. 키 형식 [a-z0-9_.] 1~80, 같은 키 두 번 0
  4b. 문구에 큰따옴표(") 0 - 작은따옴표를 쓴다(JSON 응답에서 역슬래시가 생겨 winset_ipc 의 위치 문자열 검사에 걸린다, R13 T-B2)
  5. 카탈로그 항목 소스(crates/pcdeck-core/src/winset/items/**/*.rs)가 가리키는 문구 키
     (name_key·desc_key·revert_key·loss_key·warn_key·reason_key)가 모두 표에 있음 (AC-79 뒷절)
하나라도 어기면 종료 코드 1. 소스를 Rust 로 컴파일하지 않고 글자로만 읽는다(주석·문자열 안의 비슷한 글자는 건너뜀).

사용:  python -I -X utf8 tools/check_text_keys.py [--table-dir DIR] [--items-dir DIR]
종료 코드: 0 = 통과, 1 = 지적 있음, 2 = 폴더를 못 찾음/읽기 오류
"""

import argparse
import pathlib
import re
import sys

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
CORE_SRC = REPO_ROOT / "crates" / "pcdeck-core" / "src"
DEFAULT_TABLE_DIR = CORE_SRC / "i18n" / "table"
DEFAULT_ITEMS_DIR = CORE_SRC / "winset" / "items"

KEY_RE = re.compile(r"[a-z0-9_.]{1,80}")
PLACEHOLDER_NAME_RE = re.compile(r"[a-z0-9_]+")
# 항목 소스에서 문구 키를 가리키는 필드 (값이 Some(...) 로 감싸이거나 그냥 문자열)
CATALOG_KEY_FIELDS = ("name_key", "desc_key", "revert_key", "loss_key", "warn_key", "reason_key")

CHAR_LITERAL_RE = re.compile(r"'(?:\\u\{[0-9a-fA-F]+\}|\\.|[^\\'\n])'")

ESCAPES = {"n": "\n", "t": "\t", "r": "\r", "0": "\0", "\\": "\\", '"': '"', "'": "'"}


class Token:
    """kind: ident | string | punct. line 은 1부터."""

    def __init__(self, kind, value, line):
        self.kind = kind
        self.value = value
        self.line = line


def tokenize(text):
    """Rust 소스를 (식별자, 문자열 리터럴, 한 글자 기호) 토큰으로 자른다. 주석은 버린다."""
    tokens = []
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
            depth = 1
            i += 2
            while i < n and depth:
                if text.startswith("/*", i):
                    depth += 1
                    i += 2
                elif text.startswith("*/", i):
                    depth -= 1
                    i += 2
                else:
                    if text[i] == "\n":
                        line += 1
                    i += 1
        elif c == "r" and re.match(r'r#*"', text[i:i + 8]):
            hashes = len(re.match(r"r(#*)", text[i:]).group(1))
            start = i + 1 + hashes + 1
            end = text.find('"' + "#" * hashes, start)
            if end < 0:
                end = n
            tokens.append(Token("string", text[start:end], line))
            line += text.count("\n", i, end)
            i = end + 1 + hashes
        elif c == "'" and CHAR_LITERAL_RE.match(text, i):
            i = CHAR_LITERAL_RE.match(text, i).end()  # 글자 리터럴('"' 등)은 문자열 시작이 아님
        elif c == '"':
            start_line = line
            i += 1
            out = []
            while i < n and text[i] != '"':
                ch = text[i]
                if ch == "\\" and i + 1 < n:
                    nxt = text[i + 1]
                    if nxt == "u" and i + 2 < n and text[i + 2] == "{":
                        close = text.find("}", i)
                        out.append(chr(int(text[i + 3:close], 16)))
                        i = close + 1
                        continue
                    if nxt == "\n":  # 줄 잇기: 다음 줄의 앞 공백까지 건너뜀
                        line += 1
                        i += 2
                        while i < n and text[i] in " \t\r\n":
                            if text[i] == "\n":
                                line += 1
                            i += 1
                        continue
                    out.append(ESCAPES.get(nxt, nxt))
                    i += 2
                    continue
                if ch == "\n":
                    line += 1
                out.append(ch)
                i += 1
            i += 1
            tokens.append(Token("string", "".join(out), start_line))
        elif c.isalpha() or c == "_":
            j = i
            while j < n and (text[j].isalnum() or text[j] == "_"):
                j += 1
            tokens.append(Token("ident", text[i:j], line))
            i = j
        else:
            tokens.append(Token("punct", c, line))
            i += 1
    return tokens


class Entry:
    """표의 t(...) 호출 하나."""

    def __init__(self, source, line, strings, nonliteral):
        self.source = source
        self.line = line
        self.strings = strings
        self.nonliteral = nonliteral

    @property
    def key(self):
        return self.strings[0] if self.strings else None

    @property
    def ko(self):
        return self.strings[1] if len(self.strings) > 1 else None

    @property
    def en(self):
        return self.strings[2] if len(self.strings) > 2 else None


def parse_entries(text, source="<table>"):
    """t("키", "한국어", "English") 호출을 모두 찾는다. `fn t(` 정의는 건너뛴다."""
    tokens = tokenize(text)
    entries = []
    for idx, tok in enumerate(tokens):
        if tok.kind != "ident" or tok.value != "t":
            continue
        if idx + 1 >= len(tokens) or tokens[idx + 1].value != "(" or tokens[idx + 1].kind != "punct":
            continue
        if idx > 0 and tokens[idx - 1].kind == "ident" and tokens[idx - 1].value == "fn":
            continue
        if idx > 0 and tokens[idx - 1].kind == "punct" and tokens[idx - 1].value in ".:":
            continue  # 메서드·경로의 일부(x.t(...) 등)
        strings, nonliteral, depth, j = [], False, 1, idx + 2
        while j < len(tokens) and depth:
            cur = tokens[j]
            if cur.kind == "punct" and cur.value in "([{":
                depth += 1
                nonliteral = True
            elif cur.kind == "punct" and cur.value in ")]}":
                depth -= 1
            elif cur.kind == "string" and depth == 1:
                strings.append(cur.value)
            elif cur.kind != "punct" or cur.value != ",":
                nonliteral = True
            j += 1
        entries.append(Entry(source, tok.line, strings, nonliteral))
    return entries


def placeholders(text):
    """{name} 이름 집합. 짝이 안 맞는 중괄호·빈 이름·형식 밖 이름이 있으면 None."""
    names = set()
    i = 0
    while i < len(text):
        c = text[i]
        if c == "}":
            return None
        if c == "{":
            end = text.find("}", i + 1)
            if end < 0:
                return None
            name = text[i + 1:end]
            if not PLACEHOLDER_NAME_RE.fullmatch(name):
                return None
            names.add(name)
            i = end + 1
            continue
        i += 1
    return names


def check_entries(entries):
    """표 줄 검사. 지적 문자열 목록."""
    problems = []
    seen = {}
    for e in entries:
        where = f"{e.source}:{e.line}"
        if e.nonliteral:
            problems.append(f"{where}: t(...) 의 인자가 문자열 리터럴이 아님 (검사할 수 없음)")
            continue
        if not e.strings or len(e.strings) > 3:
            problems.append(f"{where}: t(...) 인자는 키·한국어·영어 문자열 3개여야 함 (지금 {len(e.strings)}개)")
            continue
        key = e.key
        if not KEY_RE.fullmatch(key):
            problems.append(f"{where}: 키 형식 위반 [a-z0-9_.] 1~80: {key!r}")
        if key in seen:
            problems.append(f"{where}: 같은 키가 두 번: {key} (처음 {seen[key]})")
        seen.setdefault(key, where)
        if e.ko is None:
            problems.append(f"{where}: {key}: 한국어·영어 둘 다 없음 (키가 두 언어 모두에서 빠짐)")
            continue
        if e.en is None:
            problems.append(f"{where}: {key}: 영어 없음 (키가 한국어에만 있음)")
        for lang, value in (("한국어", e.ko), ("영어", e.en)):
            if value is not None and not value.strip():
                problems.append(f"{where}: {key}: {lang} 문구가 비어 있음")
        for lang, value in (("한국어", e.ko), ("영어", e.en)):
            if value is not None and '"' in value:
                problems.append(
                    f"{where}: {key}: {lang} 문구에 큰따옴표(\")가 있음 - i18n.table 응답은 JSON 이라 \\\" 가 되어 응답 속 위치 문자열(\\) 검사"
                    f"(crates/pcdeck-core/tests/winset_ipc.rs)에 걸린다. 작은따옴표(')를 쓴다"
                )
        ko_ph = placeholders(e.ko) if e.ko.strip() else set()
        en_ph = placeholders(e.en) if e.en is not None and e.en.strip() else set()
        if ko_ph is None:
            problems.append(f"{where}: {key}: 한국어 문구의 중괄호가 자리 표시자 {{name}} 형식이 아님")
        if en_ph is None:
            problems.append(f"{where}: {key}: 영어 문구의 중괄호가 자리 표시자 {{name}} 형식이 아님")
        if ko_ph is not None and en_ph is not None and e.en is not None and ko_ph != en_ph:
            problems.append(f"{where}: {key}: 자리 표시자 집합이 다름 (한국어 {sorted(ko_ph)} / 영어 {sorted(en_ph)})")
    return problems


def catalog_key_refs(text, source="<items>"):
    """항목 소스가 가리키는 문구 키 [(필드, 키, 위치)]."""
    tokens = tokenize(text)
    refs = []
    for idx, tok in enumerate(tokens):
        if tok.kind != "ident" or tok.value not in CATALOG_KEY_FIELDS:
            continue
        if idx + 2 >= len(tokens) or tokens[idx + 1].value != ":":
            continue
        nxt = tokens[idx + 2]
        if nxt.kind == "string":
            refs.append((tok.value, nxt.value, f"{source}:{nxt.line}"))
        elif nxt.kind == "ident" and nxt.value == "Some" and idx + 4 < len(tokens) and tokens[idx + 3].value == "(":
            inner = tokens[idx + 4]
            if inner.kind == "string":
                refs.append((tok.value, inner.value, f"{source}:{inner.line}"))
    return refs


def check_catalog_keys(refs, table_keys):
    problems = []
    for field, key, where in refs:
        if not key:
            problems.append(f"{where}: {field} 가 빈 문구 키")
        elif key not in table_keys:
            problems.append(f"{where}: {field} 의 문구 키가 문구 표에 없음: {key}")
    return problems


def rust_files(directory):
    return sorted(p for p in directory.rglob("*.rs") if p.is_file())


def run(table_dir, items_dir):
    """반환: (지적 목록, 표 줄 수, 항목 키 참조 수). 폴더가 없으면 OSError."""
    if not table_dir.is_dir():
        raise OSError(f"문구 표 폴더가 없음: {table_dir}")
    entries = []
    for path in rust_files(table_dir):
        if path.name == "mod.rs":
            continue  # 표 묶음 목록·찾기 함수만 있는 파일
        entries.extend(parse_entries(path.read_text(encoding="utf-8"), path.name))
    problems = check_entries(entries)
    table_keys = {e.key for e in entries if e.strings}
    # 항목 폴더가 없으면 오류 — 조용히 0개를 검사하고 통과하면 폴더를 옮긴 변경이 이 검사를 무력화한다(2026-11-30)
    if not items_dir.is_dir():
        raise OSError(f"항목 폴더가 없음: {items_dir}")
    refs = []
    for path in rust_files(items_dir):
        refs.extend(catalog_key_refs(path.read_text(encoding="utf-8"), path.relative_to(items_dir).as_posix()))
    problems.extend(check_catalog_keys(refs, table_keys))
    return problems, len(entries), len(refs)


def main(argv=None):
    parser = argparse.ArgumentParser(description="문구 표 검사 (AC-79 정적 절반)")
    parser.add_argument("--table-dir", type=pathlib.Path, default=DEFAULT_TABLE_DIR)
    parser.add_argument("--items-dir", type=pathlib.Path, default=DEFAULT_ITEMS_DIR)
    args = parser.parse_args(argv)
    try:
        problems, n_entries, n_refs = run(args.table_dir, args.items_dir)
    except OSError as e:
        print(f"[오류] {e}", file=sys.stderr)
        return 2
    for p in problems:
        print(f"[지적] {p}")
    print(f"문구 표 {n_entries}줄, 항목이 가리키는 문구 키 {n_refs}개 검사 - 지적 {len(problems)}건")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
