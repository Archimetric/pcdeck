"""R3-T7b RG5 - 시험 전후 개발자 운영 데이터·Claude 설정·실제 격리 보관함이 그대로인지 (읽기 + 해시만).

  python -I -X utf8 tests/r3/t7b_rg5.py snap  --out <스냅샷.json>
  python -I -X utf8 tests/r3/t7b_rg5.py check --before <스냅샷.json> --out <결과.json>

대상(경로는 출력하지 않고 자리표시 이름만):
  - 운영 데이터 폴더 %LOCALAPPDATA%\\pcdeck · %APPDATA%\\pcdeck (있으면 그 아래 파일 목록 + 내용 SHA-256)
  - ~/.claude/settings.json · settings.local.json (SHA-256) · ~/.claude/hooks (목록 + SHA-256)
  - 실제 격리 보관함 후보 <드라이브>\\pcdeck-quarantine (모든 고정·이동식 드라이브 맨 위 - 있으면 목록 + SHA-256)
값(파일 내용)은 출력하지 않는다 - 해시는 스냅샷 파일에만 쓰고 화면에는 "같음/다름" 만.
"""
import argparse
import ctypes
import hashlib
import json
import os
import pathlib
import string
import sys

sys.stdout.reconfigure(encoding="utf-8", errors="replace")


def sha(p):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


def tree_digest(root):
    """None = 없음. 아니면 {상대경로: 해시} (폴더면 하위 전부, 파일이면 자신)."""
    root = pathlib.Path(root)
    if not root.exists():
        return None
    if root.is_file():
        return {".": sha(root)}
    out = {}
    for p in sorted(root.rglob("*")):
        rel = str(p.relative_to(root))
        try:
            out[rel] = "<dir>" if p.is_dir() else sha(p)
        except OSError as e:
            out[rel] = "<err %s>" % e.__class__.__name__
    return out


def drives():
    k = ctypes.WinDLL("kernel32")
    mask = k.GetLogicalDrives()
    out = []
    for i, letter in enumerate(string.ascii_uppercase):
        if mask & (1 << i):
            t = k.GetDriveTypeW("%s:\\" % letter)
            if t in (2, 3):  # REMOVABLE, FIXED
                out.append(letter)
    return out


def targets():
    home = pathlib.Path(os.environ["USERPROFILE"])
    t = {
        "%LOCALAPPDATA%/pcdeck": pathlib.Path(os.environ["LOCALAPPDATA"]) / "pcdeck",
        "%APPDATA%/pcdeck": pathlib.Path(os.environ["APPDATA"]) / "pcdeck",
        "~/.claude/settings.json": home / ".claude" / "settings.json",
        "~/.claude/settings.local.json": home / ".claude" / "settings.local.json",
        "~/.claude/hooks": home / ".claude" / "hooks",
    }
    for d in drives():
        t["<drive %s>/pcdeck-quarantine" % d] = pathlib.Path("%s:\\" % d) / "pcdeck-quarantine"
    return t


def snap():
    return {label: tree_digest(p) for label, p in targets().items()}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("mode", choices=["snap", "check"])
    ap.add_argument("--before")
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    now = snap()
    if a.mode == "snap":
        pathlib.Path(a.out).write_text(json.dumps(now, ensure_ascii=False, indent=1), encoding="utf-8")
        for k, v in now.items():
            print(k, "->", "없음" if v is None else "있음(항목 %d)" % len(v))
        return 0
    before = json.loads(pathlib.Path(a.before).read_text(encoding="utf-8"))
    rep = {}
    ok = True
    for k in sorted(set(before) | set(now)):
        b, n = before.get(k), now.get(k)
        same = b == n
        ok &= same
        rep[k] = {"before": "없음" if b is None else "있음(항목 %d)" % len(b), "after": "없음" if n is None else "있음(항목 %d)" % len(n), "same": same}
        print(k, "->", rep[k])
    rep["pass"] = ok
    pathlib.Path(a.out).write_text(json.dumps(rep, ensure_ascii=False, indent=1), encoding="utf-8")
    print("RG5", "같음(통과)" if ok else "다름(실패)")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
