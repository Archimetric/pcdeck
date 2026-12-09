"""테마 검사 - SPEC-R13 D-6·D-9 · 03 AC-117·AC-119 · N-38 (R13-T-A2a).

검사 넷:
  1. 테마 표 밖 색 리터럴 0 - 범위 crates/pcdeck/src (테마 표 crates/pcdeck/src/theme/table.rs 와 시험은 뺀다).
     프로젝트가 실제로 쓰는 색 만들기 방식(2026-12-07 조사)을 찾는다:
       - 16진 세 바이트 튜플      (0x0c, 0x0e, 0x16)            - 덱·막대·설치기 색 상수가 모두 이 모양이었다
       - 색 함수에 넘긴 십진 튜플  argb((255, 255, 255), …) · rgb(…)·blend(…)·c(…) 의 첫 인자가 (n, n, n)
       - rgb()/RGB() 에 숫자 바로   rgb(12, 14, 22)               - win::rgb 의 인자
       - COLORREF(숫자)              COLORREF(0x00161922)          - GDI 색 값 직접
       - 0x00BBGGRR 꼴 8자리 16진    0x00161922                     - COLORREF 원값
     빼는 것: 주석·문자열 안, 시험(tests/ 폴더, tests.rs·*_tests.rs, #[cfg(test)]·#[test] 항목과 #[cfg(test)] mod 이름; 이 가리키는 파일),
     같은 줄 "// theme-exempt: <이유>"(이유가 비면 표시로 치지 않는다).
     설치기 crates/pcdeck-setup/src 도 같은 규칙(기준선 0 - SETUP_BASELINE 이 비어 있어 한 곳이라도 있으면 실패, R13 T-B5 가 0 으로 내렸다).
     설치기는 앱의 테마 표를 #[path] 로 읽으므로(crates/pcdeck-setup/src/theme.rs) 색 값이 설치기 소스에 없어야 한다.
  2. 명암비 - 테마 표의 PAIRS (글자·도형, 바탕, 등급) 짝 전부를 어두운·밝은 두 테마로 계산(WCAG 2.x 상대 휘도).
     등급 Body = 4.5:1, Large·Ui = 3:1 (D-9). 고대비는 사용자 시스템 색이라 계산하지 않는다(D-7).
  3. 대시보드 CSS 대조 - ui/dashboard/style.css 의 :root[data-theme="light"](밝은)·:root[data-theme="dark"](어두운) 변수와 표의 이름·값,
     :root[data-theme="high_contrast"] 의 값이 표의 고대비 칸(Sys::…)과 같은 CSS 시스템 색(Window=Canvas · WindowText=CanvasText · HotLight=LinkText …)인지(D-7).
     **기본은 보고만**(불일치 목록을 출력하고 종료 코드에 넣지 않는다 - CSS 를 표 이름에 맞추는 일은 다음 Task). --strict 이면 실패로 센다.
  4. 표 파일 독립 - table.rs 가 다른 모듈에 기대지 않는다(주석 밖 `use `·`crate::`·`super::`·`mod ` 0) - 설치기가 #[path] 로 읽는다(D-6).

사용:  python -I -X utf8 tools/check_theme.py [--strict] [--list] [--root DIR]
종료 코드: 0 = 통과, 1 = 지적 있음, 2 = 읽기 오류(표 파일·범위 폴더 없음)
"""

import argparse
import pathlib
import re
import sys

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent

APP_SRC = "crates/pcdeck/src"
SETUP_SRC = "crates/pcdeck-setup/src"
TABLE = "crates/pcdeck/src/theme/table.rs"
CSS = "ui/dashboard/style.css"
# 설치기 색 리터럴 기준선: R13-T-A2a 때 crates/pcdeck-setup/src/ui.rs 의 덱 색 사본 14개였다. T-B5(2026-12-08)가 표를 #[path] 로 읽게 바꿔 0 - 비어 있다.
# 파일별 개수 {경로: 개수} - 늘면 실패하고, 목록에 없는 파일은 0 이어야 한다.
SETUP_BASELINE: dict = {}

GRADE_MIN = {"Body": 4.5, "Large": 3.0, "Ui": 3.0}

EXEMPT_RE = re.compile(r"//\s*theme-exempt:\s*\S")
COLOR_PATTERNS = (
    ("hex-tuple", re.compile(r"\(\s*0x[0-9a-fA-F]{1,2}\s*,\s*0x[0-9a-fA-F]{1,2}\s*,\s*0x[0-9a-fA-F]{1,2}\s*\)")),
    ("dec-tuple-in-color-call", re.compile(r"\b(?:argb|rgb|blend|c)\s*\(\s*\(\s*\d{1,3}\s*,\s*\d{1,3}\s*,\s*\d{1,3}\s*\)")),
    ("rgb-call", re.compile(r"\b(?:rgb|RGB)\s*\(\s*(?:0x[0-9a-fA-F]+|\d+)\s*,")),
    ("colorref-literal", re.compile(r"\bCOLORREF\s*\(\s*(?:0x[0-9a-fA-F_]+|\d+)\s*\)")),
    ("0x00bbggrr", re.compile(r"\b0x00_?[0-9a-fA-F]{2}_?[0-9a-fA-F]{2}_?[0-9a-fA-F]{2}\b")),
)


# ---------------------------------------------------------------- Rust 소스 정리(주석·문자열·시험 빼기)

def blank_comments_and_strings(text):
    """주석과 문자열·글자 리터럴을 공백으로 바꾼다(줄 바꿈은 남겨 줄 번호를 지킨다)."""
    out, i, n = list(text), 0, len(text)

    def blank(a, b):
        for k in range(a, min(b, n)):
            if out[k] != "\n":
                out[k] = " "

    while i < n:
        c = text[i]
        if text.startswith("//", i):
            j = text.find("\n", i)
            j = n if j < 0 else j
            blank(i, j)
            i = j
        elif text.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif text.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            blank(i, j)
            i = j
        elif c == "r" and re.match(r'r(#*)"', text[i:i + 10]) and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            m = re.match(r'r(#*)"', text[i:i + 10])
            close = '"' + m.group(1)
            j = text.find(close, i + m.end())
            j = n if j < 0 else j + len(close)
            blank(i, j)
            i = j
        elif c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            blank(i, j + 1)
            i = j + 1
        elif c == "'" and re.match(r"'(?:\\u\{[0-9a-fA-F]+\}|\\.|[^\\'\n])'", text[i:i + 12]):
            m = re.match(r"'(?:\\u\{[0-9a-fA-F]+\}|\\.|[^\\'\n])'", text[i:i + 12])
            blank(i, i + m.end())
            i += m.end()
        else:
            i += 1
    return "".join(out)


def _match_close(text, i, open_, close):
    """text[i] 가 open_ 일 때 짝 close 다음 위치."""
    depth, n = 0, len(text)
    while i < n:
        if text[i] == open_:
            depth += 1
        elif text[i] == close:
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return n


TEST_ATTR_RE = re.compile(r"#\[\s*(?:test|cfg\s*\(\s*test\s*\))\s*\]")
ATTR_RE = re.compile(r"\s*#\[")
MOD_DECL_RE = re.compile(r"\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;")


def strip_tests(clean):
    """정리된 소스에서 시험 항목을 공백으로 지운다. 돌려주는 값 = (지운 소스, #[cfg(test)] mod 이름; 의 이름 집합)."""
    if re.search(r"#!\[\s*cfg\s*\(\s*test\s*\)\s*\]", clean[:4000]):
        return re.sub(r"[^\n]", " ", clean), set()
    out, mods, pos = list(clean), set(), 0
    while True:
        m = TEST_ATTR_RE.search(clean, pos)
        if not m:
            break
        k = m.end()
        # 뒤이은 다른 속성
        while True:
            a = ATTR_RE.match(clean, k)
            if not a:
                break
            k = _match_close(clean, a.end() - 1, "[", "]")
        decl = MOD_DECL_RE.match(clean, k)
        if decl:
            mods.add(decl.group(1))
            end = decl.end()
        else:
            # 항목 하나: ';' 까지 또는 첫 '{' 블록 끝까지(괄호 안의 ; 는 건너뜀)
            j, depth, end = k, 0, len(clean)
            while j < len(clean):
                ch = clean[j]
                if ch in "([":
                    depth += 1
                elif ch in ")]":
                    depth -= 1
                elif ch == ";" and depth == 0:
                    end = j + 1
                    break
                elif ch == "{" and depth == 0:
                    end = _match_close(clean, j, "{", "}")
                    break
                j += 1
        for x in range(m.start(), end):
            if out[x] != "\n":
                out[x] = " "
        pos = end
    return "".join(out), mods


def child_module_paths(file_path, mod_name):
    stem = file_path.stem
    base = file_path.parent if stem in ("mod", "lib", "main") else file_path.parent / stem
    return [base / f"{mod_name}.rs", base / mod_name / "mod.rs"]


def is_test_path(rel):
    parts = rel.split("/")
    return "tests" in parts[:-1] or parts[-1] == "tests.rs" or parts[-1].endswith("_tests.rs")


def color_literals(text):
    """시험·주석·문자열·theme-exempt 를 뺀 색 리터럴 [(줄, 종류, 글자)]와 시험 모듈 이름 집합."""
    lines = text.split("\n")
    clean, mods = strip_tests(blank_comments_and_strings(text))
    found = []
    for kind, rx in COLOR_PATTERNS:
        for m in rx.finditer(clean):
            line = clean.count("\n", 0, m.start()) + 1
            if EXEMPT_RE.search(lines[line - 1]):
                continue
            found.append((line, kind, m.group(0)))
    found.sort()
    # 같은 자리를 두 모양이 잡으면(예: rgb(0x.. 와 튜플) 한 번만
    uniq, seen = [], set()
    for f in found:
        key = (f[0], f[2])
        if key not in seen:
            seen.add(key)
            uniq.append(f)
    return uniq, mods


def scan_tree(root, rel_dir, skip_rel=()):
    """폴더 안 .rs 파일별 색 리터럴 {상대 경로: [(줄, 종류, 글자)]}. 폴더가 없으면 OSError."""
    base = root / rel_dir
    if not base.is_dir():
        raise OSError(f"범위 폴더 없음: {rel_dir}")
    results, test_files = {}, set()
    files = sorted(base.rglob("*.rs"))
    for path in files:
        rel = path.relative_to(root).as_posix()
        text = path.read_text(encoding="utf-8")
        found, mods = color_literals(text)
        for mname in mods:
            for c in child_module_paths(path, mname):
                test_files.add(c.resolve())
        if rel in skip_rel or is_test_path(rel):
            continue
        if found:
            results[rel] = found
    return {rel: f for rel, f in results.items() if (root / rel).resolve() not in test_files}


# ---------------------------------------------------------------- 테마 표 읽기

ENTRY_RE = re.compile(r'^\s*e\(Color::(\w+),\s*"([a-z-]+)",\s*0x([0-9a-fA-F]{6}),\s*0x([0-9a-fA-F]{6}),\s*Sys::(\w+)\),', re.M)
PAIR_RE = re.compile(r"^\s*p\(Color::(\w+),\s*Color::(\w+),\s*Grade::(\w+)\),", re.M)


def hex_rgb(h):
    v = int(h, 16)
    return ((v >> 16) & 0xFF, (v >> 8) & 0xFF, v & 0xFF)


def read_table(text):
    """표 파일 글자 -> ({변형: (이름, 어두운, 밝은, 고대비)}, [(앞, 바탕, 등급)])."""
    entries = {}
    for m in ENTRY_RE.finditer(text):
        entries[m.group(1)] = (m.group(2), hex_rgb(m.group(3)), hex_rgb(m.group(4)), m.group(5))
    pairs = [(m.group(1), m.group(2), m.group(3)) for m in PAIR_RE.finditer(text)]
    return entries, pairs


def channel(v):
    c = v / 255.0
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def luminance(rgb):
    r, g, b = rgb
    return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)


def contrast(a, b):
    la, lb = luminance(a), luminance(b)
    return (max(la, lb) + 0.05) / (min(la, lb) + 0.05)


def check_pairs(entries, pairs):
    """[(테마, 앞, 바탕, 등급, 비, 기준, 통과)] 와 문제 목록."""
    rows, problems = [], []
    if not entries:
        problems.append("테마 표에서 항목을 하나도 읽지 못했다(줄 모양 e(Color::…, \"이름\", 0x…, 0x…, Sys::…), 를 지킬 것)")
    if not pairs:
        problems.append("명암비 짝이 없다(p(Color::…, Color::…, Grade::…), 줄)")
    for fore, back, grade in pairs:
        if fore not in entries or back not in entries:
            problems.append(f"짝 {fore}/{back} - 표에 없는 색 이름")
            continue
        if grade not in GRADE_MIN:
            problems.append(f"짝 {fore}/{back} - 모르는 등급 {grade}")
            continue
        for ti, theme in ((1, "dark"), (2, "light")):
            r = contrast(entries[fore][ti], entries[back][ti])
            ok = r >= GRADE_MIN[grade]
            rows.append((theme, fore, back, grade, r, GRADE_MIN[grade], ok))
            if not ok:
                problems.append(f"{theme} {fore} on {back} = {r:.2f} < {GRADE_MIN[grade]} ({grade})")
    return rows, problems


def table_independence(text):
    """표 파일이 다른 모듈에 기대는 줄 [(줄, 글자)]."""
    clean = blank_comments_and_strings(text)
    bad = []
    for i, line in enumerate(clean.split("\n"), 1):
        s = line.strip()
        if re.match(r"(?:pub(?:\([^)]*\))?\s+)?(?:use|mod)\s", s) or "crate::" in s or "super::" in s:
            bad.append((i, s))
    return bad


# ---------------------------------------------------------------- CSS

CSS_VAR_RE = re.compile(r"--([a-z0-9-]+)\s*:\s*(#[0-9a-fA-F]{3,8})\s*;")


def _block_after(text, start):
    """text[start:] 의 첫 '{' 블록 안 글자."""
    i = text.find("{", start)
    if i < 0:
        return ""
    return text[i + 1:_match_close(text, i, "{", "}") - 1]


def norm_hex(h):
    h = h.lower()
    if len(h) == 4:
        h = "#" + "".join(c * 2 for c in h[1:])
    return h


HC_VAR_RE = re.compile(r"--([a-z0-9-]+)\s*:\s*([A-Za-z]+)\s*;")
# 표의 고대비 칸(Sys::이름) -> CSS 시스템 색 이름(D-7). HotLight(하이퍼링크·강조)는 CSS 에서 LinkText.
SYS_TO_CSS = {"Window": "Canvas", "WindowText": "CanvasText", "Highlight": "Highlight", "HighlightText": "HighlightText", "GrayText": "GrayText", "HotLight": "LinkText"}


def read_css(text):
    """(밝은 {이름: 값}, 어두운 {이름: 값}) - 16진 색 값인 변수만.
    테마 속성 방식(R13 T-B2): 어두운 = `:root, :root[data-theme="dark"] {…}`, 밝은 = `:root[data-theme="light"] {…}`.
    옛 방식(R13 T-A2a): 밝은 = `:root {…}`, 어두운 = `@media (prefers-color-scheme: dark) { :root {…} }` — 새 블록이 없을 때만 읽는다."""
    text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
    light, dark = {}, {}
    lt = re.search(r':root\[data-theme="light"\]\s*\{', text)
    dk = re.search(r':root\[data-theme="dark"\]\s*\{', text)
    if lt or dk:
        if lt:
            for v in CSS_VAR_RE.finditer(_block_after(text, lt.start())):
                light[v.group(1)] = norm_hex(v.group(2))
        if dk:
            for v in CSS_VAR_RE.finditer(_block_after(text, dk.start())):
                dark[v.group(1)] = norm_hex(v.group(2))
        return light, dark
    m = re.search(r"(?m)^:root\s*\{", text)
    if m:
        for v in CSS_VAR_RE.finditer(_block_after(text, m.start())):
            light[v.group(1)] = norm_hex(v.group(2))
    d = re.search(r"@media\s*\(\s*prefers-color-scheme\s*:\s*dark\s*\)\s*\{", text)
    if d:
        inner = _block_after(text, d.start())
        r = re.search(r":root\s*\{", inner)
        if r:
            for v in CSS_VAR_RE.finditer(_block_after(inner, r.start())):
                dark[v.group(1)] = norm_hex(v.group(2))
    return light, dark


def read_css_hc(text):
    """고대비 블록 `:root[data-theme="high_contrast"] {…}` 의 {이름: 시스템 색 이름}. 블록이 없으면 None."""
    text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
    m = re.search(r':root\[data-theme="high_contrast"\]\s*\{', text)
    if not m:
        return None
    return {v.group(1): v.group(2) for v in HC_VAR_RE.finditer(_block_after(text, m.start()))}


def css_report(entries, light, dark, hc=None):
    """대조 결과 줄 목록(보고용)과 불일치 수. hc = 고대비 블록의 {이름: 시스템 색 이름}(None 이면 고대비는 보지 않는다 - 옛 CSS)."""
    lines, n = [], 0
    table = {name: (dk, lt, sysname) for name, dk, lt, sysname in entries.values()}
    as_hex = lambda rgb: "#%02x%02x%02x" % rgb  # noqa: E731
    for name in sorted(table):
        dk, lt, sysname = table[name]
        if name not in light and name not in dark:
            lines.append(f"  표에만: {name}")
            n += 1
            continue
        for theme, css, val in (("dark", dark, dk), ("light", light, lt)):
            if name not in css:
                lines.append(f"  {theme} CSS 에 없음: --{name}")
                n += 1
            elif css[name] != as_hex(val):
                lines.append(f"  {theme} 값 다름: {name} 표 {as_hex(val)} / CSS {css[name]}")
                n += 1
        if hc is not None:
            want = SYS_TO_CSS.get(sysname, sysname)
            if name not in hc:
                lines.append(f"  고대비 CSS 에 없음: --{name} (표 {sysname} = {want})")
                n += 1
            elif hc[name] != want:
                lines.append(f"  고대비 값 다름: {name} 표 {sysname} = {want} / CSS {hc[name]}")
                n += 1
    for name in sorted(set(light) | set(dark)):
        if name not in table:
            lines.append(f"  CSS 에만: --{name}")
            n += 1
    return lines, n


# ---------------------------------------------------------------- main

def main(argv=None):
    ap = argparse.ArgumentParser(description="테마 검사(SPEC-R13 D-6·D-9)")
    ap.add_argument("--strict", action="store_true", help="CSS 대조 불일치도 실패로 센다")
    ap.add_argument("--list", action="store_true", help="명암비 짝 전부와 CSS 대조 줄을 출력")
    ap.add_argument("--root", default=str(REPO_ROOT))
    args = ap.parse_args(argv)
    root = pathlib.Path(args.root)
    fail = 0

    table_path = root / TABLE
    try:
        table_text = table_path.read_text(encoding="utf-8")
    except OSError as e:
        print(f"[check_theme] 표 파일을 읽지 못함: {TABLE} ({e})")
        return 2

    # 1. 표 밖 색 리터럴
    try:
        app = scan_tree(root, APP_SRC, skip_rel=(TABLE,))
    except OSError as e:
        print(f"[check_theme] {e}")
        return 2
    app_n = sum(len(v) for v in app.values())
    print(f"[1] 테마 표 밖 색 리터럴(앱 {APP_SRC}, 시험 제외): {app_n}")
    for rel, found in app.items():
        for line, kind, s in found:
            print(f"    {rel}:{line}  {kind}  {s}")
    if app_n:
        fail = 1
    setup = {}
    if (root / SETUP_SRC).is_dir():
        setup = scan_tree(root, SETUP_SRC)
    grew = []
    for rel in sorted(set(setup) | set(SETUP_BASELINE)):
        now, base = len(setup.get(rel, [])), SETUP_BASELINE.get(rel, 0)
        if now > base:
            grew.append((rel, base, now))
    setup_n = sum(len(v) for v in setup.values())
    print(f"    설치기 {SETUP_SRC} 기준선 모드: 지금 {setup_n} / 기준선 {sum(SETUP_BASELINE.values())}")
    for rel, base, now in grew:
        print(f"    늘어남: {rel} {base} -> {now}")
        for line, kind, s in setup.get(rel, []):
            print(f"      {rel}:{line}  {kind}  {s}")
        fail = 1
    if setup_n < sum(SETUP_BASELINE.values()):
        print("    (설치기 색이 기준선보다 줄었다 - SETUP_BASELINE 을 낮추세요)")

    # 2. 명암비
    entries, pairs = read_table(table_text)
    rows, problems = check_pairs(entries, pairs)
    body = [r for r in rows if r[3] == "Body"]
    ui = [r for r in rows if r[3] != "Body"]
    print(f"[2] 명암비 짝 {len(pairs)}개 × 어두운·밝은 = {len(rows)}건, 미달 {sum(1 for r in rows if not r[6])}")
    if body:
        w = min(body, key=lambda r: r[4])
        print(f"    본문 최저: {w[0]} {w[1]}/{w[2]} {w[4]:.2f} (기준 {w[5]})")
    if ui:
        w = min(ui, key=lambda r: r[4])
        print(f"    큰 글자·화면 요소 최저: {w[0]} {w[1]}/{w[2]} {w[4]:.2f} (기준 {w[5]})")
    if args.list:
        for theme, fore, back, grade, r, mn, ok in rows:
            print(f"    {'ok ' if ok else 'BAD'} {theme:5} {fore:>14} / {back:<12} {grade:5} {r:5.2f} >= {mn}")
    for p in problems:
        print(f"    지적: {p}")
    if problems:
        fail = 1

    # 3. CSS 대조(보고)
    try:
        css_text = (root / CSS).read_text(encoding="utf-8")
        light, dark = read_css(css_text)
        hc = read_css_hc(css_text)
        if hc is None and 'data-theme=' in css_text:
            hc = {}  # 테마 속성 방식인데 고대비 블록이 없다 = 표의 고대비 칸 전부 빠진 것
    except OSError:
        light, dark = {}, {}
        print(f"[3] CSS 대조: {CSS} 없음 - 건너뜀")
    else:
        lines, n = css_report(entries, light, dark, hc)
        mode = "실패로 셈(--strict)" if args.strict else "보고만"
        print(f"[3] CSS 대조({mode}): 표 {len(entries)}개 · CSS 색 변수 밝은 {len(light)}·어두운 {len(dark)} · 불일치 {n}")
        for ln in lines if (args.list or args.strict or n <= 80) else lines[:80]:
            print(ln)
        if args.strict and n:
            fail = 1

    # 4. 표 파일 독립
    bad = table_independence(table_text)
    print(f"[4] 표 파일 독립(#[path] 로 설치기가 읽음): 기대는 줄 {len(bad)}")
    for line, s in bad:
        print(f"    {TABLE}:{line}  {s}")
    if bad:
        fail = 1

    print("[check_theme] " + ("통과" if not fail else "지적 있음"))
    return fail


if __name__ == "__main__":
    sys.exit(main())
