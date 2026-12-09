"""측정 원자료를 docs/r1/measurements/data/ 로 모은다 - 개인 고유 값(사용자 이름·경로)을 지운 사본만.

  python -I collect.py <scratch 폴더> <대상 폴더>
스크린샷(PNG)은 개발자의 바탕 화면 일부가 들어 있어 옮기지 않는다.
"""
import json
import os
import pathlib
import re
import shutil
import sys

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
S = pathlib.Path(sys.argv[1])
D = pathlib.Path(sys.argv[2])
D.mkdir(parents=True, exist_ok=True)
# 지울 값은 실행하는 PC 에서 읽는다 - 저장소에 사용자 이름·기기 이름을 적지 않는다(배포본 누출 원칙).
_NAMES = [n for n in (os.environ.get("USERNAME"), os.environ.get("COMPUTERNAME")) if n]
_PROFILE = os.environ.get("USERPROFILE", "")
NAMES = re.compile("|".join(re.escape(n) for n in _NAMES), re.I) if _NAMES else None


def scrub(text):
    if _PROFILE:
        text = re.sub(re.escape(_PROFILE).replace(r"\\", r"[\\/]+"), "%USERPROFILE%", text, flags=re.I)
    return NAMES.sub("<user>", text) if NAMES else text


def copy_text(src, name):
    t = pathlib.Path(src).read_text(encoding="utf-8", errors="replace")
    (D / name).write_text(scrub(t), encoding="utf-8", newline="\n")
    print("복사", name)


for n in (1, 2, 3):
    mem = S / "out" / "mem"
    for p in sorted(mem.glob(f"memmeter-run{n}-*-summary.json")):
        copy_text(p, f"mem-run{n}-summary.json")
    copy_text(mem / f"bg-run{n}.json", f"mem-run{n}-background.json")
    copy_text(mem / f"run-run{n}.json", f"mem-run{n}-app.json")
    copy_text(S / "out" / f"db-run{n}.json", f"mem-run{n}-db.json")
for name in ("ac02", "ac54", "ac44", "ac01", "fullscreen", "ac04", "ac49real", "ac30child", "dpi"):
    copy_text(S / "out" / "ac" / f"{name}.json", f"{name}.json")
for name in ("uia-ac02", "uia-ac54-off", "uia-ac54-on"):
    copy_text(S / "out" / "ac" / f"{name}.txt", f"{name}.txt")
# 음성 대조군: negc(forbidden, licenses, encoding, toolunits, uistatic) + negc3(uirust)
neg = json.loads((S / "negc" / "neg_controls.json").read_text(encoding="utf-8"))
neg3 = json.loads((S / "negc3" / "neg_controls.json").read_text(encoding="utf-8"))
neg["uirust"] = neg3["uirust"]
(D / "neg_controls.json").write_text(scrub(json.dumps(neg, ensure_ascii=False, indent=1)), encoding="utf-8", newline="\n")
print("복사 neg_controls.json", {k: v.get("pass") for k, v in neg.items()})
copy_text(S / "out" / "iso-after.txt", "isolation-after.txt")
copy_text(S / "out" / "clickdry.txt", "clicktest-dry-run.txt")
copy_text(S / "out" / "cargo-test-final.txt", "cargo-test.txt")
