"""대시보드 화면 파일의 위험 DOM 통로 검사 (R12-T6, SPEC-R12 §10 H-1 ③ — 열거 글자는 textContent·속성 값으로만).

  python -I -X utf8 tools/check_ui_dom.py [ui/dashboard 폴더]      (기본 = 저장소의 ui/dashboard/)

도구 탭은 다른 프로그램(일부는 다른 계정)이 정한 글자 — 시작 항목 이름·명령줄, 예약 작업 이름·설명, 앱 표시 이름 — 를 그리고, 같은 화면이
위험 확인 토큰을 받는다. 글자가 마크업이나 코드로 해석될 통로가 화면 파일에 하나라도 있으면 실패한다. 주석 안의 글자도 센다
(대시보드 파일은 주석째 실행 파일에 들어가고, 규칙을 글자로 단순하게 유지한다 — assets.rs 의 금지 표현 시험과 같은 방식).

.js 에서 걸리는 것:
  * innerHTML · outerHTML · insertAdjacentHTML · document.write(ln) · new Function · eval(
  * setTimeout / setInterval 의 첫 인자가 글자(따옴표·역따옴표로 시작) — 글자를 코드로 실행한다
  * setAttribute 로 on… 처리기 · style 속성을 넣는 것, style.cssText 대입 — CSP 가 막는 인라인 스타일·처리기
  * dom.js 의 h() 에 style: 속성(setAttribute('style') 과 같다)
  * (R12-T8, 구현 검토 R12I-L1) DOMParser · createContextualFragment · srcdoc · setHTML(Unsafe)/parseHTML(Unsafe) ·
    Reflect.set/defineProperty · 글자를 조립한 속성 이름(el['inner'+'HTML'] · el['x'.concat(…)] · el[`…${…}`]) ·
    'HTML'·'inner'·'outer' 조각 글자 · setAttribute(NS) 로 href·src·srcdoc·action·formaction · .href/.src/.formAction 대입 ·
    h() 의 href·src·srcdoc·formaction 속성 — 글자가 마크업·주소로 해석될 통로
.html 에서 걸리는 것:
  * src 없는 <script>(인라인 스크립트) · style= 속성 · on…= 처리기 속성 · <style> 블록
  * CSP 메타가 없음(H-1 ④ 문안: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:)

걸린 곳은 파일:줄 과 규칙 이름만 출력한다.
종료 코드: 0 = 없음, 1 = 발견, 2 = 사용 오류(폴더 없음·검사한 파일 0개)
"""

import pathlib
import re
import sys

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent

CSP_META = (
    '<meta http-equiv="Content-Security-Policy" '
    "content=\"default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:\">"
)

JS_RULES = (
    ("innerHTML", re.compile(r"\binnerHTML\b")),
    ("outerHTML", re.compile(r"\bouterHTML\b")),
    ("insertAdjacentHTML", re.compile(r"\binsertAdjacentHTML\b")),
    ("document.write", re.compile(r"\bdocument\s*\.\s*write(?:ln)?\b")),
    ("new Function", re.compile(r"\bnew\s+Function\b")),
    ("eval(", re.compile(r"(?<![\w.])eval\s*\(")),
    ("글자 인자 타이머", re.compile(r"\bset(?:Timeout|Interval)\s*\(\s*['\"`]")),
    ("setAttribute 처리기", re.compile(r"\bsetAttribute\s*\(\s*['\"`]on", re.IGNORECASE)),
    ("setAttribute style", re.compile(r"\bsetAttribute\s*\(\s*['\"`]style['\"`]", re.IGNORECASE)),
    ("style.cssText", re.compile(r"\.style\s*\.\s*cssText\s*=")),
    ("h() style 속성", re.compile(r"[{,]\s*['\"]?style['\"]?\s*:")),
    # R12-T8 (구현 보안 검토 R12I-L1) — 고정 이름 대조를 비켜 가는 통로 7종 + 같은 갈래
    ("DOMParser", re.compile(r"\bDOMParser\b")),
    ("createContextualFragment", re.compile(r"\bcreateContextualFragment\b")),
    ("srcdoc", re.compile(r"\bsrcdoc\b", re.IGNORECASE)),
    ("HTML 해석 API", re.compile(r"\b(?:setHTML|setHTMLUnsafe|parseHTML|parseHTMLUnsafe)\b")),
    ("Reflect.set", re.compile(r"\bReflect\s*\.\s*(?:set|defineProperty)\b")),
    # obj['inner' + 'HTML'] · obj['x'.concat(…)] · obj[`…${…}`] — 글자를 조립한 속성 이름(앞 글자가 이름·`)`·`]` 일 때만 = 배열 글자 제외)
    ("조립한 속성 이름", re.compile(r"[\w$)\]]\s*\[\s*(?:['\"`][^'\"`\]]*['\"`]\s*(?:\+|\.\s*concat\s*\()|`[^`\]]*\$\{)")),
    ("HTML 이름 조각 글자", re.compile(r"['\"`](?:HTML|inner|outer)['\"`]")),
    ("setAttribute URL 속성", re.compile(r"\bsetAttribute(?:NS)?\s*\((?:[^,()]*,\s*)?['\"`](?:xlink:)?(?:href|src|srcdoc|action|formaction)['\"`]",
                                        re.IGNORECASE)),
    # `.action =` 은 넣지 않는다 — 화면의 자료 객체가 `action` 필드를 쓴다(modes-rows.js). 양식 대상은 CSP form-action 'none' 이 막는다
    ("URL 속성 대입", re.compile(r"(?<!dataset)\.(?:href|src|formAction)\s*=(?!=)")),
    ("h() URL 속성", re.compile(r"[{,]\s*['\"]?(?:href|src|srcdoc|formaction)['\"]?\s*:", re.IGNORECASE)),
)

HTML_RULES = (
    ("인라인 스크립트", re.compile(r"<script(?![^>]*\bsrc\s*=)[^>]*>", re.IGNORECASE)),
    ("style 속성", re.compile(r"<[a-z][^>]*\sstyle\s*=", re.IGNORECASE)),
    ("on… 처리기 속성", re.compile(r"<[a-z][^>]*\son[a-z]+\s*=", re.IGNORECASE)),
    ("style 블록", re.compile(r"<style\b", re.IGNORECASE)),
)


def scan_js(text):
    """[(줄번호, 규칙 이름)]."""
    hits = []
    for lineno, line in enumerate(text.splitlines(), start=1):
        for name, pattern in JS_RULES:
            if pattern.search(line):
                hits.append((lineno, name))
    return hits


def scan_html(text):
    """[(줄번호, 규칙 이름)] — 줄 0 = 파일 전체 규칙(CSP 메타 없음)."""
    hits = []
    for lineno, line in enumerate(text.splitlines(), start=1):
        for name, pattern in HTML_RULES:
            if pattern.search(line):
                hits.append((lineno, name))
    if CSP_META not in text:
        hits.append((0, "CSP 메타 없음"))
    else:
        head_end = text.find("</head>")
        at = text.find(CSP_META)
        first_ref = min([i for i in (text.find("<script"), text.find("<link")) if i >= 0] or [len(text)])
        if head_end < 0 or at > head_end or at > first_ref:
            hits.append((0, "CSP 메타 위치(head 안·첫 참조 앞이 아님)"))
    return hits


def scan_dir(root):
    """(검사한 파일 수, [(상대 경로, 줄번호, 규칙 이름)])."""
    root = pathlib.Path(root)
    if not root.is_dir():
        raise FileNotFoundError("ui/dashboard 폴더가 없음")
    scanned, found = 0, []
    for path in sorted(root.rglob("*")):
        if not path.is_file():
            continue
        suffix = path.suffix.lower()
        if suffix not in (".js", ".html", ".htm"):
            continue
        scanned += 1
        text = path.read_bytes().decode("utf-8", errors="replace")
        hits = scan_js(text) if suffix == ".js" else scan_html(text)
        for lineno, name in hits:
            found.append((path.relative_to(root).as_posix(), lineno, name))
    return scanned, found


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    root = pathlib.Path(argv[0]) if argv else REPO_ROOT / "ui" / "dashboard"
    try:
        scanned, found = scan_dir(root)
    except FileNotFoundError as exc:
        print(f"[사용 오류] {exc}", file=sys.stderr)
        return 2
    if scanned == 0:
        print("[사용 오류] 검사한 파일이 0개 - 빈 폴더는 통과가 아니다", file=sys.stderr)
        return 2
    for rel, lineno, name in found:
        print(f"발견: {rel}:{lineno} ({name})")
    print(f"화면 파일 {scanned}개 검사, 위험 DOM 통로 {len(found)}건")
    return 1 if found else 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")
    sys.exit(main())
