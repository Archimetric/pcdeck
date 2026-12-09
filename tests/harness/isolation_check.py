"""시험 전후 격리 검사 (RG5, 03 §8.2 #7 / V7) - 메타데이터만 본다.

비교 대상
  * ~/.claude : 설정 성격의 항목(STRICT_CLAUDE)은 하위까지 목록·크기·수정 시각을 비교하고,
    바뀌면 위반이다. 나머지 최상위 항목(대화 기록·캐시 등)은 다른 Claude Code 세션이
    동시에 쓰므로 '참고용'으로 최상위 항목의 크기·수정 시각만 비교한다 (위반 아님).
  * 운영 데이터 폴더 (%LOCALAPPDATA%\\pcdeck, %APPDATA%\\pcdeck) : 있으면 전부 엄격 비교,
    시험 중에 새로 생기는 것도 위반이다.
  * --extra-strict PATH : 추가로 엄격히 볼 폴더.

**파일 내용은 절대 열지 않는다.** os.lstat / os.scandir / os.readlink 만 쓴다.
심볼릭 링크(~/.claude/agents 등을 다른 폴더로 연결해 둔 경우)는 따라가지 않고 링크 자체만 본다.

CLI
  python isolation_check.py snapshot --out before.json
  python isolation_check.py compare --before before.json     # 0 = 격리 유지, 1 = 위반
스냅샷 파일에는 파일 이름 목록이 들어가므로 docs/r0/measurements/raw/ 아래에 두고 커밋하지 않는다.
"""

import argparse
import datetime
import hashlib
import json
import os
import pathlib
import stat
import sys

if __package__ in (None, ""):  # `python -I tests/harness/<이름>.py` 직접 실행 - README "실행 방법" 참고
    # -I 는 cwd·스크립트 폴더를 sys.path 에 넣지 않는다. cwd 가 아니라 '이 파일 위치에서 계산한' 저장소 루트만 명시 추가.
    sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))

from tests.harness.pcdeck_env import protected_trees, setup_utf8, user_home

STRICT_CLAUDE = ("settings.json", "settings.local.json", "CLAUDE.md", "keybindings.json",
                 "hooks", "agents", "commands", "skills")
# 앱이 스스로 갱신하는 하위 경로(클라우드 스킬 동기화 캐시 등) - 엄격 대상에서 빼고 폴더 자체만 참고용으로 본다.
# 2026-11-06 실측: 하네스와 무관하게 skills/synced/<uuid>/manifest.json 이 시험 도중 바뀌었다.
STRICT_EXCLUDE = ("skills/synced",)
MAX_LISTED = 20


def lstat_entry(path):
    """[종류, 크기, mtime_ns, 링크 대상] - 내용은 열지 않는다. 없으면 None."""
    try:
        st = os.lstat(path)
    except OSError:
        return None
    if stat.S_ISLNK(st.st_mode):
        try:
            target = os.readlink(path)
        except OSError:
            target = "?"
        return ["link", 0, st.st_mtime_ns, target]
    return ["dir" if stat.S_ISDIR(st.st_mode) else "file", st.st_size, st.st_mtime_ns, ""]


def walk_strict(path, rel, out):
    """path 아래를 재귀로 훑어 out[rel] = 메타데이터 로 채운다 (링크는 따라가지 않는다)."""
    entry = lstat_entry(path)
    if entry is None:
        return
    if rel in STRICT_EXCLUDE:
        return  # 엄격 대상에서 제외 (snapshot 이 폴더 자체의 크기·시각만 참고용으로 기록)
    out[rel] = entry
    if entry[0] != "dir":
        return
    try:
        with os.scandir(path) as it:
            children = sorted(e.name for e in it)
    except OSError:
        return
    for name in children:
        walk_strict(os.path.join(path, name), f"{rel}/{name}", out)


def top_level(path):
    """최상위 항목의 크기·수정 시각만 (참고용)."""
    out = {}
    try:
        with os.scandir(path) as it:
            names = sorted(e.name for e in it)
    except OSError:
        return out
    for name in names:
        entry = lstat_entry(os.path.join(path, name))
        if entry:
            out[name] = entry[:3]
    return out


def default_targets(extra_strict=(), claude_home=None, environ=None):
    """[{name, path, mode}]. mode: 'claude' (설정만 엄격) 또는 'strict' (전부 엄격)."""
    claude = pathlib.Path(claude_home) if claude_home else user_home(environ) / ".claude"
    targets = [{"name": "claude-home", "path": str(claude), "mode": "claude"}]
    ops = [t for t in protected_trees(environ) if t.name.lower() == "pcdeck"]
    for i, ops_dir in enumerate(ops, start=1):
        targets.append({"name": f"ops-{i}", "path": str(ops_dir), "mode": "strict"})
    for i, extra in enumerate(extra_strict, start=1):
        targets.append({"name": f"extra-{i}", "path": str(extra), "mode": "strict"})
    return targets


def snapshot(targets):
    """경로 문자열은 저장하지 않는다 (대상 이름 + 상대 경로만)."""
    snap = {"version": 1, "taken": datetime.datetime.now().isoformat(timespec="seconds"), "targets": {}}
    for tgt in targets:
        path = tgt["path"]
        strict, volatile = {}, {}
        exists = os.path.lexists(path)
        if exists and tgt["mode"] == "claude":
            for name in STRICT_CLAUDE:
                walk_strict(os.path.join(path, name), name, strict)
            volatile = {k: v for k, v in top_level(path).items() if k not in STRICT_CLAUDE}
            for rel in STRICT_EXCLUDE:
                entry = lstat_entry(os.path.join(path, *rel.split("/")))
                if entry:
                    volatile[rel] = entry[:3]
        elif exists:
            walk_strict(path, ".", strict)
        digest = hashlib.sha256(json.dumps(strict, sort_keys=True).encode("utf-8")).hexdigest()
        snap["targets"][tgt["name"]] = {"exists": exists, "strict": strict,
                                        "volatile": volatile, "digest": digest}
    return snap


def diff_maps(before, after):
    keys = set(before) | set(after)
    return {"added": sorted(k for k in keys if k not in before),
            "removed": sorted(k for k in keys if k not in after),
            "modified": sorted(k for k in keys if k in before and k in after and before[k] != after[k])}


def compare(before, after):
    """반환: {ok, targets:{name:{...}}}. ok = 모든 엄격 대상이 존재 여부·목록·메타데이터 동일."""
    report = {"ok": True, "targets": {}}
    for name, b in before["targets"].items():
        a = after["targets"].get(name, {"exists": False, "strict": {}, "volatile": {}, "digest": ""})
        strict = diff_maps(b["strict"], a["strict"])
        vol = diff_maps(b["volatile"], a["volatile"])
        violated = b["exists"] != a["exists"] or any(strict.values())
        report["ok"] = report["ok"] and not violated
        report["targets"][name] = {
            "exists_before": b["exists"], "exists_after": a["exists"],
            "digest_before": b["digest"], "digest_after": a["digest"],
            "strict_changes": strict, "volatile_changes": sum(len(v) for v in vol.values()),
            "violated": violated}
    return report


def format_report(report):
    lines = []
    for name, t in report["targets"].items():
        state = "위반" if t["violated"] else "동일"
        lines.append(f"  [{state}] {name}: 존재 {t['exists_before']}->{t['exists_after']}, "
                     f"엄격 해시 {t['digest_before'][:12]}->{t['digest_after'][:12]}, "
                     f"참고(비엄격) 변화 {t['volatile_changes']}건")
        for kind, names in t["strict_changes"].items():
            for n in names[:MAX_LISTED]:
                lines.append(f"      {kind}: {n}")
            if len(names) > MAX_LISTED:
                lines.append(f"      {kind}: ... 외 {len(names) - MAX_LISTED}건")
    return "\n".join(lines)


class IsolationGuard:
    """실행 전 begin(), 실행 후 end() - end() 가 위반이면 False."""

    def __init__(self, report_dir=None, targets=None):
        self.targets = targets or default_targets()
        self.report_dir = pathlib.Path(report_dir) if report_dir else None
        self.before = None

    def begin(self):
        self.before = snapshot(self.targets)

    def end(self):
        report = compare(self.before, snapshot(self.targets))
        print("격리 검사 (RG5):", "통과" if report["ok"] else "위반!")
        print(format_report(report))
        if self.report_dir:
            self.report_dir.mkdir(parents=True, exist_ok=True)
            out = self.report_dir / "isolation-report.json"
            out.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
        return report["ok"]


def main(argv=None):
    setup_utf8()
    ap = argparse.ArgumentParser(description="시험 전후 격리 검사 (메타데이터만)")
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("snapshot", "compare"):
        p = sub.add_parser(name)
        p.add_argument("--extra-strict", action="append", default=[])
        p.add_argument("--claude-home", default=None, help="기본: ~/.claude")
    sub.choices["snapshot"].add_argument("--out", required=True)
    sub.choices["compare"].add_argument("--before", required=True)
    args = ap.parse_args(argv)
    targets = default_targets(args.extra_strict, args.claude_home)
    if args.cmd == "snapshot":
        pathlib.Path(args.out).write_text(json.dumps(snapshot(targets)), encoding="utf-8")
        print(f"스냅샷 저장: {args.out}")
        return 0
    before = json.loads(pathlib.Path(args.before).read_text(encoding="utf-8"))
    report = compare(before, snapshot(targets))
    print("격리 유지" if report["ok"] else "격리 위반")
    print(format_report(report))
    return 0 if report["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
