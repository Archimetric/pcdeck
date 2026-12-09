"""R2c-T4 원자료 이름 지우기 - docs/r2c/measurements/data/ 의 결과 파일에서 이 PC 고유 경로·이름을 자리 표시로 바꾼다.

  python -I -X utf8 tests/r2c/scrub_data.py [--make-values <저장소 밖 경로>]

바꾸는 것(파일마다, UTF-8 텍스트): %TEMP% 경로 -> `%TEMP%`, 사용자 폴더 -> `%USERPROFILE%`, 저장소 경로 -> `<REPO>`,
사용자 이름 -> `<USER>`, 기기 이름 -> `<PC>` (역슬래시 1개·2개(JSON)·슬래시 표기 모두). **값을 출력하지 않는다**(개발 규칙 §16) -
바꾼 파일 이름과 바꾼 횟수만 보인다.
`--make-values` = 누출 검사(tools/check_leak.py)용 값 목록 파일을 **저장소 밖** 경로에 만든다(사용자 이름·기기 이름·사용자 폴더·
이 PC 의 MAC·IPv4). 그 파일 내용도 출력하지 않는다.
"""
import os
import pathlib
import re
import subprocess
import sys

REPO = pathlib.Path(__file__).resolve().parents[2]
DATA = REPO / "docs" / "r2c" / "measurements" / "data"
sys.stdout.reconfigure(encoding="utf-8", errors="replace")


def variants(path):
    s = str(path)
    out = {s, s.replace("\\", "\\\\"), s.replace("\\", "/")}
    return sorted(out, key=len, reverse=True)


def pairs():
    temp = pathlib.Path(os.environ.get("TEMP", "")).resolve()
    prof = pathlib.Path(os.environ.get("USERPROFILE", "")).resolve()
    out = []
    for p, label in ((temp, "%TEMP%"), (prof, "%USERPROFILE%"), (REPO, "<REPO>")):
        if str(p) not in ("", "."):
            out += [(v, label) for v in variants(p)]
    for key, label in (("USERNAME", "<USER>"), ("COMPUTERNAME", "<PC>")):
        v = os.environ.get(key, "")
        if len(v) >= 3:
            out.append((v, label))
    return out


def scrub():
    reps = pairs()
    total = 0
    for f in sorted(DATA.iterdir()):
        if not f.is_file():
            continue
        try:
            s = f.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            print(f"건너뜀(UTF-8 아님): {f.name}")
            continue
        n = 0
        for old, new in reps:
            pat = re.compile(re.escape(old), re.IGNORECASE)
            s, k = pat.subn(new.replace("\\", "\\\\"), s)
            n += k
        if n:
            f.write_text(s, encoding="utf-8", newline="")
            total += n
        print(f"{f.name}: {n}곳 바꿈")
    print(f"합계 {total}곳")


def make_values(dest):
    dest = pathlib.Path(dest).resolve()
    if str(dest).lower().startswith(str(REPO).lower()):
        raise SystemExit("값 목록은 저장소 밖에 둔다")
    vals = []
    for key in ("USERNAME", "COMPUTERNAME"):
        v = os.environ.get(key, "")
        if len(v) >= 3:
            vals.append(v)
    vals.append(str(pathlib.Path(os.environ.get("USERPROFILE", "")).resolve()))
    r = subprocess.run(["getmac", "/fo", "csv", "/nh"], capture_output=True)
    for m in re.findall(rb"([0-9A-F]{2}(?:-[0-9A-F]{2}){5})", r.stdout):
        vals.append(m.decode())
    r = subprocess.run(["ipconfig"], capture_output=True)
    for ip in re.findall(rb"(\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3})", r.stdout):
        v = ip.decode()
        if not v.startswith(("255.", "0.", "127.")) and v != "0.0.0.0":
            vals.append(v)
    vals = list(dict.fromkeys(vals))
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_text("\n".join(vals) + "\n", encoding="utf-8")
    print(f"값 목록 {len(vals)}줄을 저장소 밖에 씀 (내용은 출력하지 않음)")


if __name__ == "__main__":
    if len(sys.argv) >= 3 and sys.argv[1] == "--make-values":
        make_values(sys.argv[2])
    else:
        scrub()
