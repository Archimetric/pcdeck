"""R1-T6 음성 대조군 일괄 재실행 - 검사기가 나쁜 입력을 실제로 잡는지, 좋은 입력은 통과시키는지.

  python -I neg_controls.py <scratch-dir> [forbidden] [licenses] [encoding] [toolunits] [uistatic] [uirust]

저장소 파일은 건드리지 않는다. 주입 시험은 모두 scratch-dir 아래 복사본에서 한다 (파일 삭제 없음).
`uirust` 는 저장소 복사본의 ui/dashboard 에 금지 표현을 넣고 Rust 시험 `page_has_no_network_or_dynamic_code_paths`
가 실패하는지 본다 (별도 target 폴더 target/r1t6-neg - 전체 재빌드).
"""
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys

REPO = pathlib.Path(__file__).resolve().parents[2]
TOOLS = REPO / "tools"
sys.path.insert(0, str(TOOLS))
sys.stdout.reconfigure(encoding="utf-8", errors="replace")


def run(args, cwd=None, env=None, timeout=900):
    r = subprocess.run(args, capture_output=True, text=True, encoding="utf-8", errors="replace", cwd=cwd, env=env,
                       timeout=timeout)
    return r.returncode, (r.stdout or "") + (r.stderr or "")


def py(script, *a):
    return run([sys.executable, str(TOOLS / script), *a])


def copy_tree(src, dst):
    if dst.exists():
        raise RuntimeError(f"이미 있음: {dst}")
    shutil.copytree(src, dst, ignore=shutil.ignore_patterns("target", "__pycache__", "node_modules", ".git"))


def forbidden(scratch):
    import check_forbidden_calls as cf
    res = {}
    rc, out = py("check_forbidden_calls.py")
    res["repo_product_sources"] = {"rc": rc, "tail": out.strip().splitlines()[-3:]}
    rc, out = py("check_forbidden_calls.py", "--root", str(TOOLS / "fixtures" / "forbidden_calls" / "bad"))
    caught = [n for n, _, _ in cf.PATTERNS if f" {n} (" in out]
    res["fixtures_bad"] = {"rc": rc, "patterns_total": len(cf.PATTERNS), "patterns_caught": len(caught),
                           "missed": [n for n, _, _ in cf.PATTERNS if n not in caught]}
    rc, out = py("check_forbidden_calls.py", "--root", str(TOOLS / "fixtures" / "forbidden_calls" / "clean"))
    res["fixtures_clean"] = {"rc": rc, "tail": out.strip().splitlines()[-2:]}
    # 제품 소스 복사본에 금지 호출 주입: Rust (TerminateProcess, Child::kill), 화면 파일 (taskkill), 설정 (Stop-Process)
    dst = scratch / "forbidden-inject"
    copy_tree(REPO / "crates", dst / "crates")
    copy_tree(REPO / "ui", dst / "ui")
    with open(dst / "crates" / "pcdeck-core" / "src" / "lib.rs", "a", encoding="utf-8") as fh:
        fh.write("\nfn _r1t6_injected(h: isize) { unsafe { TerminateProcess(h, 1) }; let mut c = std::process::Command::new(\"x\").spawn().unwrap(); c.kill().unwrap(); }\n")
    with open(dst / "ui" / "dashboard" / "main.js", "a", encoding="utf-8") as fh:
        fh.write("\n// taskkill /F /IM chrome.exe\n")
    with open(dst / "crates" / "pcdeck" / "src" / "app.rs", "a", encoding="utf-8") as fh:
        fh.write("\nfn _r1t6_injected2() { EmptyWorkingSet(h); ExitWindowsEx(EWX_FORCE, 0); }\n")
    rc, out = py("check_forbidden_calls.py", "--root", str(dst))
    want = ["TerminateProcess", "Child::kill", "taskkill", "EmptyWorkingSet", "ExitWindowsEx", "EWX_FORCE"]
    res["inject_in_copy_of_product"] = {"rc": rc, "expected_found": {w: (f" {w} (" in out) for w in want},
                                        "tail": out.strip().splitlines()[-8:]}
    res["pass"] = (res["repo_product_sources"]["rc"] == 0 and res["fixtures_bad"]["rc"] == 1
                   and not res["fixtures_bad"]["missed"] and res["fixtures_clean"]["rc"] == 0
                   and res["inject_in_copy_of_product"]["rc"] == 1
                   and all(res["inject_in_copy_of_product"]["expected_found"].values()))
    return res


def licenses(scratch):
    res = {}
    rc, out = py("check_licenses.py", "--check-only")
    res["repo_real_tree"] = {"rc": rc, "lines": out.strip().splitlines()[:3]}
    rc, out = py("check_licenses.py", "--metadata-json", str(TOOLS / "fixtures" / "license_fake_gpl.json"),
                 "--notices-out", str(scratch / "NOTICES-fake"))
    res["fixture_fake_gpl"] = {"rc": rc, "head": out.strip().splitlines()[:2]}
    rc, out = py("check_licenses.py", "--metadata-json", str(TOOLS / "fixtures" / "license_clean.json"),
                 "--notices-out", str(scratch / "NOTICES-clean"))
    res["fixture_clean"] = {"rc": rc, "head": out.strip().splitlines()[:2]}
    # 실제 cargo metadata 에 가짜 GPL 의존을 하나 끼워 넣는다 (의존 트리 안에서 잡히는가)
    cargo = shutil.which("cargo") or os.path.expandvars(r"%USERPROFILE%\.cargo\bin\cargo.exe")
    rc, meta = run([cargo, "metadata", "--format-version", "1", "--locked"], cwd=str(REPO))
    if rc != 0:
        res["real_metadata_error"] = meta[-300:]
        res["pass"] = False
        return res
    data = json.loads(meta)
    root = next(n for n in data["resolve"]["nodes"] if n["id"] == data["workspace_members"][0])
    variants = [("fake-gpl-dep", "GPL-3.0-only", True), ("fake-agpl-dep", "AGPL-3.0-or-later", True),
                ("fake-lgpl-dep", "LGPL-2.1-only", True), ("fake-nolicense-dep", None, True),
                ("fake-dual-ok", "MIT OR GPL-3.0-only", False)]
    for name, lic, _ in variants:
        pid = f"registry+https://github.com/rust-lang/crates.io-index#{name}@1.0.0"
        data["packages"].append({"name": name, "version": "1.0.0", "id": pid, "license": lic, "license_file": None,
                                 "manifest_path": str(scratch / "none" / "Cargo.toml"), "dependencies": [],
                                 "targets": [], "features": {}, "source": "registry+https://github.com/rust-lang/crates.io-index"})
        data["resolve"]["nodes"].append({"id": pid, "dependencies": [], "deps": [], "features": []})
        root["deps"].append({"name": name, "pkg": pid, "dep_kinds": [{"kind": None, "target": None}]})
        root["dependencies"].append(pid)
    mp = scratch / "meta-injected.json"
    mp.write_text(json.dumps(data), encoding="utf-8")
    rc, out = py("check_licenses.py", "--metadata-json", str(mp), "--notices-out", str(scratch / "NOTICES-injected"))
    found = {n: (f"- {n} 1.0.0" in out.replace("  - ", "- ")) for n, _, _ in variants}
    res["inject_into_real_tree"] = {"rc": rc, "flagged": found,
                                    "expected": {n: bad for n, _, bad in variants},
                                    "head": out.strip().splitlines()[:8]}
    res["pass"] = (res["repo_real_tree"]["rc"] == 0 and res["fixture_fake_gpl"]["rc"] == 1 and res["fixture_clean"]["rc"] == 0
                   and rc == 1 and found == {n: bad for n, _, bad in variants})
    return res


def encoding(scratch):
    res = {}
    rc, out = py("check_encoding.py")
    res["repo"] = {"rc": rc, "tail": out.strip().splitlines()[-4:]}
    d = scratch / "enc-neg"
    d.mkdir(parents=True)
    (d / "cp949.txt").write_bytes("한글 테스트".encode("cp949"))
    (d / "bad.ps1").write_bytes("Write-Host '한글'\n".encode("utf-8"))
    (d / "bad.cmd").write_bytes("@echo 한글\r\n".encode("utf-8"))
    (d / "mojibake.md").write_bytes(("깨진 " + chr(0xFFFD) + " 문자\n").encode("utf-8"))
    (d / "bad_io.py").write_text("def f(p):\n    return open(p).read()\n", encoding="utf-8")
    (d / "bom.json").write_bytes(b"\xef\xbb\xbf{}\n")
    g = scratch / "enc-pos"
    g.mkdir(parents=True)
    (g / "good.ps1").write_bytes(b"\xef\xbb\xbf" + "Write-Host '한글'\n".encode("utf-8"))
    (g / "good.md").write_text("한글 정상\n", encoding="utf-8")
    (g / "good.py").write_text("def f(p):\n    return open(p, encoding='utf-8').read()\n", encoding="utf-8")
    rc_n, out_n = py("check_encoding.py", "--root", str(d))
    rc_p, out_p = py("check_encoding.py", "--root", str(g))
    names = ["cp949.txt", "bad.ps1", "bad.cmd", "mojibake.md", "bad_io.py", "bom.json"]
    res["negative"] = {"rc": rc_n, "flagged": {n: (n in out_n) for n in names}, "tail": out_n.strip().splitlines()[-9:]}
    res["positive"] = {"rc": rc_p, "tail": out_p.strip().splitlines()[-3:]}
    res["pass"] = (res["repo"]["rc"] == 0 and rc_n == 1 and all(res["negative"]["flagged"].values()) and rc_p == 0)
    return res


def toolunits(scratch):
    res = {}
    rc, out = run([sys.executable, str(TOOLS / "test_check_tools.py")])
    res["test_check_tools"] = {"rc": rc, "tail": out.strip().splitlines()[-4:]}
    rc, out = run([sys.executable, str(TOOLS / "test_check_leak.py")])
    res["test_check_leak"] = {"rc": rc, "tail": out.strip().splitlines()[-4:]}
    res["pass"] = res["test_check_tools"]["rc"] == 0 and res["test_check_leak"]["rc"] == 0
    return res


def _banned_list():
    src = (REPO / "crates" / "pcdeck" / "src" / "dashboard" / "assets.rs").read_text(encoding="utf-8")
    block = src.split("const BANNED: [&str;", 1)[1].split("];", 1)[0]
    items = re.findall(r'"((?:[^"\\]|\\.)*)"', block)
    return [i.replace('\\"', '"') for i in items]


def uistatic(scratch):
    banned = _banned_list()
    res = {"banned_count": len(banned)}

    def scan(folder):
        hits = {}
        for p in sorted(pathlib.Path(folder).glob("*")):
            if p.suffix in (".html", ".js", ".css"):
                body = p.read_text(encoding="utf-8")
                found = [b for b in banned if b in body]
                if p.name == "index.html":
                    found += [x for x in ("<script>", " style=", " onclick=") if x in body]
                if found:
                    hits[p.name] = found
        return hits

    res["real_ui_hits"] = scan(REPO / "ui" / "dashboard")
    dst = scratch / "ui-inject"
    copy_tree(REPO / "ui" / "dashboard", dst)
    inject = {}
    for i, b in enumerate(banned):
        inject[b] = b
    with open(dst / "main.js", "a", encoding="utf-8") as fh:
        for b in banned:
            fh.write(f"\n/* {b} */\n")
    with open(dst / "index.html", "a", encoding="utf-8") as fh:
        fh.write('\n<script>1</script><div style="x" onclick="y"></div>\n')
    h = scan(dst)
    res["injected_copy_hits"] = {k: len(v) for k, v in h.items()}
    res["injected_all_banned_caught"] = all(b in h.get("main.js", []) for b in banned)
    res["pass"] = (not res["real_ui_hits"]) and res["injected_all_banned_caught"]
    return res


def uirust(scratch):
    """저장소 복사본의 ui 에 금지 표현을 넣고 Rust 시험이 실패하는지. 별도 target 폴더(target/r1t6-neg, 전체 재빌드)."""
    res = {}
    dst = scratch / "negrepo"
    dst.mkdir(parents=True)
    copy_tree(REPO / "crates", dst / "crates")
    copy_tree(REPO / "ui", dst / "ui")
    for f in ("Cargo.toml", "Cargo.lock"):
        shutil.copy2(REPO / f, dst / f)
    cargo = shutil.which("cargo") or os.path.expandvars(r"%USERPROFILE%\.cargo\bin\cargo.exe")
    # 별도 target 폴더가 필수다: 같은 target 을 쓰면 cargo 가 워크스페이스 상대 경로로 패키지를 식별해 저장소 본체의 빌드 산출물을
    # 그대로 재사용하고(dep-info 가 본체 파일 경로를 가리킴) 복사본의 ui 변경을 보지 못한다 (첫 시도에서 확인한 함정).
    env = dict(os.environ, CARGO_TARGET_DIR=str(REPO / "target" / "r1t6-neg"))
    cmd = [cargo, "test", "-p", "pcdeck", "-j", "2", "--locked", "--", "dashboard::assets"]
    rc, out = run(cmd, cwd=str(dst), env=env, timeout=1800)
    res["clean_copy"] = {"rc": rc, "tail": [ln for ln in out.splitlines() if ln.startswith("test ") or "test result" in ln][-12:]}
    with open(dst / "ui" / "dashboard" / "main.js", "a", encoding="utf-8") as fh:
        fh.write("\nfetch('https://evil.example/x');\n")
    rc, out = run(cmd, cwd=str(dst), env=env, timeout=1800)
    res["injected_copy"] = {"rc": rc, "tail": [ln for ln in out.splitlines() if ln.startswith("test ") or "test result" in ln or "금지된 표현" in ln][-12:]}
    res["pass"] = res["clean_copy"]["rc"] == 0 and res["injected_copy"]["rc"] != 0
    return res


FUNCS = {"forbidden": forbidden, "licenses": licenses, "encoding": encoding, "toolunits": toolunits,
         "uistatic": uistatic, "uirust": uirust}


def main():
    scratch = pathlib.Path(sys.argv[1])
    scratch.mkdir(parents=True, exist_ok=True)
    names = sys.argv[2:] or list(FUNCS)
    allres = {}
    for n in names:
        sub = scratch / n
        sub.mkdir(parents=True, exist_ok=True)
        try:
            allres[n] = FUNCS[n](sub)
        except Exception as exc:  # noqa: BLE001
            import traceback
            allres[n] = {"error": repr(exc), "trace": traceback.format_exc()[-1200:]}
        print(f"== {n}: pass={allres[n].get('pass')}")
    out = scratch / "neg_controls.json"
    existing = json.loads(out.read_text(encoding="utf-8")) if out.exists() else {}
    existing.update(allres)
    out.write_text(json.dumps(existing, ensure_ascii=False, indent=1, default=str), encoding="utf-8")
    print(json.dumps(allres, ensure_ascii=False, indent=1, default=str)[:6000])


if __name__ == "__main__":
    main()
