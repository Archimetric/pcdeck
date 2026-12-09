"""check_ui_dom.py 의 음성·양성 대조군 시험 (R12-T6, SPEC-R12 H-1 ③④).

실행:  python -I -X utf8 tools/test_check_ui_dom.py        (0 = 전부 통과)
대조군 파일은 tools/fixtures/ui_dom/{bad,clean}/ 에 있고 모두 허구다. 파일을 만들거나 지우지 않는다.
"""

import pathlib
import subprocess
import sys
import unittest

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import check_ui_dom  # noqa: E402

FIX = HERE / "fixtures" / "ui_dom"

# 음성 대조군 bad.js 의 줄 → 걸려야 하는 규칙(한 줄에 하나)
BAD_JS = {
    3: "innerHTML",
    4: "outerHTML",
    5: "insertAdjacentHTML",
    6: "document.write",
    7: "document.write",
    8: "new Function",
    9: "eval(",
    10: "글자 인자 타이머",
    11: "글자 인자 타이머",
    12: "글자 인자 타이머",
    13: "setAttribute 처리기",
    14: "setAttribute style",
    15: "style.cssText",
    16: "h() style 속성",
    # R12-T8 (구현 검토 R12I-L1) — 검토서의 우회 7종(17~23) + 같은 갈래
    17: "DOMParser",
    18: "createContextualFragment",
    19: "srcdoc",
    20: "조립한 속성 이름",
    21: "HTML 해석 API",
    22: "setAttribute URL 속성",
    23: "Reflect.set",
    24: "srcdoc",
    25: "URL 속성 대입",
    26: "h() URL 속성",
    27: "HTML 해석 API",
    28: "조립한 속성 이름",
    29: "HTML 이름 조각 글자",
    30: "setAttribute URL 속성",
}

# 검토서(SECURITY-REVIEW-R12-IMPL R12I-L1)가 실행해 0건이 나왔던 우회 7줄 그대로
REVIEW_BYPASSES = [
    "new DOMParser().parseFromString(name,'text/html')",
    "document.createRange().createContextualFragment(name)",
    "frame.setAttribute('srcdoc',name)",
    "el['inner'+'HTML']=name",
    "el.setHTMLUnsafe(name)",
    "a.setAttribute('href',cmd)",
    "Reflect.set(el,'outer'.concat('HTML'),name)",
]


def run(*args):
    r = subprocess.run([sys.executable, "-I", "-X", "utf8", str(HERE / "check_ui_dom.py"), *args], capture_output=True,
                       encoding="utf-8", errors="replace", check=False)
    return r.returncode, r.stdout + r.stderr


class JsRules(unittest.TestCase):
    def test_negative_control_catches_every_line(self):
        hits = check_ui_dom.scan_js((FIX / "bad" / "bad.js").read_text(encoding="utf-8"))
        got = {}
        for line, name in hits:
            got.setdefault(line, set()).add(name)
        for line, name in BAD_JS.items():
            self.assertIn(name, got.get(line, set()), f"bad.js:{line} 에서 {name} 를 못 잡음 — {got.get(line)}")
        self.assertEqual(set(got), set(BAD_JS), f"예상 밖 줄: {sorted(set(got) - set(BAD_JS))}")

    def test_positive_control_lookalikes_pass(self):
        self.assertEqual(check_ui_dom.scan_js((FIX / "clean" / "clean.js").read_text(encoding="utf-8")), [])

    def test_each_rule_alone(self):
        for sample in ["x.innerHTML=1", "x.outerHTML = 1", "x.insertAdjacentHTML('a', b)", "document . write(a)", "new  Function('a')",
                       "eval (a)", "setTimeout ( 'a()' )", "setInterval(`a`, 1)", "e.setAttribute('onload', f)", "e.setAttribute('STYLE', s)",
                       "e.style.cssText= s", "h('b', {style: s})", "h('b', { 'style': s })"]:
            self.assertTrue(check_ui_dom.scan_js(sample), sample)
        for sample in ["x.textContent = a", "obj.eval(a)", "setTimeout(load, 0)", "e.setAttribute('aria-label', a)", "e.style.width = '1%'",
                       "const s = { stylesheet: 1 }", "el.dataset.style = 'x'"]:
            self.assertEqual(check_ui_dom.scan_js(sample), [], sample)

    def test_review_l1_bypasses_are_each_caught(self):
        # R12I-L1 반증: 고치기 전 검사기는 이 7줄에 0건이었다(2026-11-30 검토서 실행 기록 · R12-T8 수정 전 재실행도 0건)
        for sample in REVIEW_BYPASSES:
            self.assertTrue(check_ui_dom.scan_js(sample), sample)
        for sample in ["const job = { action: 'run' }", "r.action = it.item_type", "el.dataset.href = 'x'", "if (a.href === b) go()",
                       "const parts = ['a' + b, c]", "call(['x' + y])", "el.setAttribute('data-src', n)", "const t = 'HTMLish'"]:
            self.assertEqual(check_ui_dom.scan_js(sample), [], sample)


class HtmlRules(unittest.TestCase):
    def test_negative_control_html(self):
        names = {n for _, n in check_ui_dom.scan_html((FIX / "bad" / "bad.html").read_text(encoding="utf-8"))}
        self.assertEqual(names, {"인라인 스크립트", "style 속성", "on… 처리기 속성", "style 블록", "CSP 메타 없음"})

    def test_positive_control_html(self):
        self.assertEqual(check_ui_dom.scan_html((FIX / "clean" / "index.html").read_text(encoding="utf-8")), [])

    def test_meta_after_the_first_reference_is_caught(self):
        html = (FIX / "clean" / "index.html").read_text(encoding="utf-8")
        meta_line = check_ui_dom.CSP_META + "\n"
        moved = html.replace(meta_line, "").replace("</head>", meta_line + "</head>")
        self.assertIn((0, "CSP 메타 위치(head 안·첫 참조 앞이 아님)"), check_ui_dom.scan_html(moved))


class Command(unittest.TestCase):
    def test_bad_folder_fails_clean_folder_passes(self):
        code, out = run(str(FIX / "bad"))
        self.assertEqual(code, 1, out)
        self.assertIn("bad.js:3 (innerHTML)", out)
        code, out = run(str(FIX / "clean"))
        self.assertEqual(code, 0, out)

    def test_missing_folder_is_usage_error(self):
        code, _ = run(str(FIX / "no-such-folder"))
        self.assertEqual(code, 2)

    def test_repo_dashboard_passes(self):
        code, out = run()
        self.assertEqual(code, 0, out)


if __name__ == "__main__":
    unittest.main(verbosity=1)
