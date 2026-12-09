"""R3-T7b AC-17 - 클라우드 루트 0개면 저장공간 탭에 클라우드 카드가 DOM 에도 접근성 트리(UIA)에도 없고, 설정에 "감지된 클라우드 없음".

  python -I -X utf8 tests/r3/t7b_ac17.py

두 번 띄운다(같은 exe, 시험 모드, 시험 트리 주입):
  ① 본 시험: --storage-test-tree 만(동기화 루트 원천 = 없음) -> cloud.roots == [] · #cloud-card 없음 · UIA 에 카드 제목 없음 · 설정 줄
  ② 양성 대조군: --storage-test-cloud-root=<트리>\\od 추가 -> 루트 1개 · #cloud-card 있음 · UIA 에 카드 제목이 **보임**
     (UIA 덤프가 웹뷰 안을 실제로 읽는다는 증거 - 이게 없으면 ①의 "없음" 은 의미가 없다)
"""
import pathlib
import subprocess
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2]))
from tests.r3.t7b_common import (Checks, call, mask, new_tree, open_dash, quit_app, save, setup_utf8, start_app)  # noqa: E402

UIA_PS1 = pathlib.Path(__file__).resolve().parents[1] / "r1" / "uia_dump.ps1"
CARD_TITLE = "클라우드 (온라인 전용)"
NONE_TEXT = "감지된 클라우드 없음"


def uia_dump(pid, out, warm=True):
    """첫 UIA 질의가 Chromium 접근성을 켜므로(첫 덤프에는 페이지 노드가 없었다) 한 번 데우고 3초 뒤 다시 읽는다."""
    if warm:
        subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", str(UIA_PS1),
                        "-ProcessIds", str(pid), "-Out", str(out) + ".warm", "-MaxNodes", "500"], capture_output=True, timeout=240)
        time.sleep(3.0)
    r = subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", str(UIA_PS1),
                        "-ProcessIds", str(pid), "-Out", str(out), "-MaxNodes", "20000", "-MaxDepth", "60"],
                       capture_output=True, timeout=240)
    text = pathlib.Path(out).read_text(encoding="utf-8") if pathlib.Path(out).exists() else ""
    return text, r.returncode


def one(C, tree, positive):
    check = C.check
    tag = "양성대조" if positive else "본시험"
    args = ["--storage-test-tree=%s" % tree]
    if positive:
        od = tree / "od"
        od.mkdir(exist_ok=True)
        (od / "문서.txt").write_text("x" * 1000, encoding="utf-8")
        args.append("--storage-test-cloud-root=%s" % od)
    app = start_app("r3-t7b-ac17-" + ("pos" if positive else "neg"), args)
    rep = {"tag": tag}
    try:
        d, ok = open_dash(app, "storage")
        check("[%s] 대시보드 #storage 열림" % tag, ok)
        k, roots = call(d, "cloud.roots")
        rl = roots.get("roots") if k == "ok" and isinstance(roots, dict) else roots
        n = len(rl) if k == "ok" and isinstance(rl, list) else None
        rep["cloud_roots"] = n
        check("[%s] cloud.roots 개수 = %d" % (tag, 1 if positive else 0), n == (1 if positive else 0), (k, roots))
        time.sleep(2.0)  # 화면이 cloud.roots 를 다시 읽을 시간
        dom = d.ev("JSON.stringify({card:!!document.getElementById('cloud-card'),host:document.getElementById('cloud-host').children.length,"
                   "title:document.body.innerText.indexOf(%r)>=0})" % CARD_TITLE)
        rep["dom"] = dom
        if positive:
            check("[%s] DOM 에 #cloud-card 있음" % tag, isinstance(dom, dict) and dom["card"] and dom["title"], dom)
        else:
            check("[%s] DOM 에 #cloud-card 없음 · #cloud-host 자식 0 · 본문에 카드 제목 없음" % tag,
                  isinstance(dom, dict) and not dom["card"] and dom["host"] == 0 and not dom["title"], dom)
        out = app.home / ("uia-%s.txt" % ("pos" if positive else "neg"))
        text, rc = uia_dump(app.pid, out)
        nodes = text.count("\n")
        has_title = CARD_TITLE in text
        # 탭 단추 '저장공간' 이 UIA 에 보이면 웹뷰 안까지 읽은 것
        sees_web = "|name=저장공간|" in text
        rep["uia"] = {"rc": rc, "nodes": nodes, "card_title": has_title, "sees_webview": sees_web}
        check("[%s] UIA 덤프가 웹뷰 안을 읽음(탭 '저장공간' 노드 보임, 노드 %d)" % (tag, nodes), rc == 0 and sees_web, rep["uia"])
        check("[%s] UIA 에 카드 제목 %s" % (tag, "있음" if positive else "없음"), has_title == positive, rep["uia"])
        if not positive:
            d.ev("PC.main.show('settings');PC.cloud.reload();1")
            ok, got = d.wait_js("document.getElementById('set-cloud-none').textContent", NONE_TEXT, timeout=15)
            rep["settings_line"] = got
            check("[%s] 설정 탭: \"%s\"" % (tag, NONE_TEXT), ok, got)
            out2 = app.home / "uia-neg-settings.txt"
            t2, rc2 = uia_dump(app.pid, out2)
            rep["uia_settings_has_none_text"] = NONE_TEXT in t2
            check("[%s] 설정 탭 UIA 에도 \"%s\" 이 보임" % (tag, NONE_TEXT), NONE_TEXT in t2)
        app.command("dashboard close", settle=1.0)
    finally:
        code = quit_app(app)
        rep["exit"] = code
        check("[%s] 정상 종료(코드 0)" % tag, code == 0, code)
    return rep


def main():
    setup_utf8()
    C = Checks()
    tree = new_tree("ac17")
    rep = {"tree": mask(tree)}
    rep["negative"] = one(C, tree, False)
    tree2 = new_tree("ac17pos")
    rep["positive_control"] = one(C, tree2, True)
    p, f = C.summary()
    rep["pass"], rep["fail"], rep["results"] = p, f, C.results
    out = save("ac17", rep)
    print("AC-17 PASS %d / FAIL %d -> %s" % (p, f, mask(out)))
    return 0 if f == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
