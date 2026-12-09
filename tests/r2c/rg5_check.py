"""R2c-T4 RG5 (시험 격리) 확인 - 읽기 전용. 이 회차 시험이 개발자의 운영 데이터 폴더·Claude 설정을 건드리지 않았는가.

  python -I -X utf8 tests/r2c/rg5_check.py --since <유닉스 초(시험 시작 시각)> [--out <결과.json>]

보는 것 (경로·이름은 출력하지 않고 자리 표시로):
  - 운영 데이터 폴더 `%LOCALAPPDATA%\\pcdeck`, `%APPDATA%\\pcdeck`: 없거나, 있으면 그 안 파일 중 --since 뒤에 바뀐 것 0
  - Claude 설정 `~/.claude/settings.json`·`settings.local.json`·`hooks/`: --since 뒤에 바뀐 것 0
    (`~/.claude/projects/` 의 대화 기록은 Claude Code 자신이 쓰므로 보지 않는다)
  - 이 회차 시험 홈이 모두 %TEMP% 아래인지: 시험 스크립트 결과 JSON 의 `home_under_temp`
"""
import argparse
import json
import os
import pathlib
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
sys.stdout.reconfigure(encoding="utf-8", errors="replace")


def changed_after(root, since):
    if not root.exists():
        return None
    out = []
    for p in [root] + (list(root.rglob("*")) if root.is_dir() else []):
        try:
            if p.stat().st_mtime > since:
                out.append(p)
        except OSError:
            pass
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--since", type=float, required=True)
    ap.add_argument("--out", default=str(REPO / "docs" / "r2c" / "measurements" / "data" / "rg5_check.json"))
    a = ap.parse_args()
    home = pathlib.Path(os.environ["USERPROFILE"])
    targets = {
        "%LOCALAPPDATA%/pcdeck": pathlib.Path(os.environ["LOCALAPPDATA"]) / "pcdeck",
        "%APPDATA%/pcdeck": pathlib.Path(os.environ["APPDATA"]) / "pcdeck",
        "~/.claude/settings.json": home / ".claude" / "settings.json",
        "~/.claude/settings.local.json": home / ".claude" / "settings.local.json",
        "~/.claude/hooks": home / ".claude" / "hooks",
    }
    report = {"since": time.strftime("%Y-%m-%d %H:%M:%S", time.localtime(a.since))}
    ok = True
    for label, p in targets.items():
        ch = changed_after(p, a.since)
        if ch is None:
            report[label] = "없음"
        else:
            report[label] = f"있음, 시험 시작 뒤 바뀐 항목 {len(ch)}개"
            ok &= not ch
        print(label, "->", report[label])
    homes = {}
    for f in (REPO / "docs" / "r2c" / "measurements" / "data").glob("*.json"):
        try:
            d = json.loads(f.read_text(encoding="utf-8"))
        except (ValueError, UnicodeDecodeError):
            continue
        if isinstance(d, dict) and "home_under_temp" in d:
            homes[f.name] = d["home_under_temp"]
            ok &= bool(d["home_under_temp"])
    report["home_under_temp"] = homes
    print("시험 홈 %TEMP% 아래:", homes)
    report["pass"] = ok
    pathlib.Path(a.out).write_text(json.dumps(report, ensure_ascii=False, indent=1), encoding="utf-8")
    print("RG5", "통과" if ok else "실패")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
