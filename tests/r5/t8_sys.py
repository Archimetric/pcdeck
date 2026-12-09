"""R5-T8 시험 PC 상태 기록 도우미 — 방화벽 규칙 수·이름 해시·방화벽 운영 로그 위치(O-#27 ②), RG5(운영 데이터 폴더·`keys\\`·
`~/.claude` 설정), 시스템 시계 불변, `%TEMP%\\pcdeck-*` 잔여 목록. **읽기만 한다**(규칙·설정·시계를 바꾸는 호출 0).

  python -I -X utf8 tests/r5/t8_sys.py snapshot --out <저장소 밖 .json>
  python -I -X utf8 tests/r5/t8_sys.py compare <앞 .json> <뒤 .json>

- 방화벽: `Get-NetFirewallRule`(일반 사용자로 읽힘) 규칙 수 + 이름 정렬 SHA-256 앞 16자. 운영 로그(`Microsoft-Windows-Windows Firewall
  With Advanced Security/Firewall`)의 마지막 기록 번호 — 읽기 권한이 없으면 `null`(그 사실을 그대로 적는다). 규칙 이름·값 원문은
  저장하지 않는다(MASTERPLAN-R5 §6 실행 규칙 ④).
- RG5: 운영 데이터 폴더(`%LOCALAPPDATA%\\pcdeck`)는 있으면 파일 목록·크기·SHA-256, 없으면 "없음". `keys\\` 같음. `~/.claude` 는 이 세션이
  계속 쓰므로(대화 기록) 전체 해시가 아니라 설정 파일(`settings*.json`)과 훅 폴더만 본다 — R4 T5 와 같은 범위.
- 시계: (벽시계 − 단조 시계) 차이. 시스템 시계를 누가 바꾸면 이 값이 뛴다(정상 동기화 보정은 수 ms~수백 ms).
- 출력에 경로·주소·사용자 이름 원문을 넣지 않는다(해시·개수만) — 결과 파일은 저장소 밖에 둔다.
"""
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import time

FW_LOG = "Microsoft-Windows-Windows Firewall With Advanced Security/Firewall"


def _ps(script, timeout=120):
    r = subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
                        "[Console]::OutputEncoding=[Text.Encoding]::UTF8;" + script],
                       capture_output=True, timeout=timeout)
    return r.returncode, r.stdout.decode("utf-8", errors="replace"), r.stderr.decode("utf-8", errors="replace")


def _h(text):
    return hashlib.sha256(text.encode("utf-8")).hexdigest()[:16]


def firewall():
    rc, out, err = _ps("$r=@(Get-NetFirewallRule); $r.Count; ($r | ForEach-Object { $_.Name } | Sort-Object) -join \"`n\"")
    lines = out.splitlines()
    count = int(lines[0]) if lines and lines[0].strip().isdigit() else None
    names = "\n".join(lines[1:])
    rc2, out2, err2 = _ps("try { (Get-WinEvent -LogName '%s' -MaxEvents 1 -ErrorAction Stop).RecordId } catch { 'ERR ' + $_.Exception.GetType().Name }" % FW_LOG)
    rec = out2.strip()
    return {"rules": count, "namehash": _h(names) if count is not None else None,
            "fw_log_last_record": int(rec) if rec.isdigit() else None, "fw_log_note": None if rec.isdigit() else rec[:80]}


def fw_events_since(record_id):
    """방화벽 운영 로그에서 record_id 뒤 기록의 (이벤트 ID, 개수) — 2011(수신 알림 못 띄움)·2004/2006(규칙 추가·삭제) 등."""
    if record_id is None:
        return None
    rc, out, err = _ps("try { Get-WinEvent -LogName '%s' -ErrorAction Stop | Where-Object { $_.RecordId -gt %d } | "
                       "Group-Object Id | ForEach-Object { \"$($_.Name)=$($_.Count)\" } } catch { 'ERR' }" % (FW_LOG, record_id))
    if out.strip().startswith("ERR"):
        return None
    return dict((k, int(v)) for k, v in (ln.split("=", 1) for ln in out.split() if "=" in ln))


def _tree(root):
    root = pathlib.Path(root)
    if not root.exists():
        return {"exists": False}
    files = {}
    for p in sorted(root.rglob("*")):
        if p.is_file():
            try:
                files[_h(str(p.relative_to(root)))] = hashlib.sha256(p.read_bytes()).hexdigest()[:16]
            except OSError as e:
                files[_h(str(p.relative_to(root)))] = "unreadable:%s" % type(e).__name__
    return {"exists": True, "files": len(files), "hash": _h(json.dumps(files, sort_keys=True))}


def rg5():
    local = pathlib.Path(os.environ.get("LOCALAPPDATA", "")) / "pcdeck"
    claude = pathlib.Path.home() / ".claude"
    cfg = {}
    for name in ("settings.json", "settings.local.json"):
        p = claude / name
        cfg[name] = hashlib.sha256(p.read_bytes()).hexdigest()[:16] if p.exists() else None
    return {"prod_home": _tree(local), "prod_keys": _tree(local / "keys"), "claude_settings": cfg,
            "claude_hooks": _tree(claude / "hooks")}


def clock():
    return {"wall_minus_mono_s": round(time.time() - time.monotonic(), 3)}


def temp_residue():
    t = pathlib.Path(os.environ["TEMP"])
    out = {}
    for p in sorted(t.glob("pcdeck*")):
        out[p.name] = sorted(c.name for c in p.iterdir()) if p.is_dir() else "file"
    return out


def snapshot():
    return {"at": time.strftime("%Y-%m-%d %H:%M:%S"), "firewall": firewall(), "rg5": rg5(), "clock": clock(), "temp": temp_residue()}


def compare(a, b):
    """앞·뒤 스냅숏 비교 → (판정 목록, 새 %TEMP% 잔여)."""
    res = []
    fa, fb = a["firewall"], b["firewall"]
    res.append(("방화벽 규칙 수 전후 같음", fa["rules"] == fb["rules"] and fa["rules"] is not None, (fa["rules"], fb["rules"])))
    res.append(("방화벽 규칙 이름 해시 전후 같음", fa["namehash"] == fb["namehash"], (fa["namehash"], fb["namehash"])))
    ev = fw_events_since(fa.get("fw_log_last_record"))
    res.append(("방화벽 운영 로그 사이 기록(2011 = 수신 알림 못 띄움 → 대화형이면 창)", None if ev is None else not ev.get("2011"),
                ev if ev is not None else "로그 읽기 불가: %s" % fa.get("fw_log_note")))
    for k in ("prod_home", "prod_keys", "claude_hooks"):
        res.append(("RG5 %s 전후 같음" % k, a["rg5"][k] == b["rg5"][k], (a["rg5"][k], b["rg5"][k])))
    res.append(("RG5 ~/.claude settings*.json 전후 같음", a["rg5"]["claude_settings"] == b["rg5"]["claude_settings"], None))
    d = abs(a["clock"]["wall_minus_mono_s"] - b["clock"]["wall_minus_mono_s"])
    res.append(("시스템 시계 불변(벽시계−단조 차이 변화 < 2초)", d < 2.0, round(d, 3)))
    new = {}
    for k, v in b["temp"].items():
        before = a["temp"].get(k)
        if before is None:
            new[k] = v
        elif isinstance(v, list):
            added = sorted(set(v) - set(before if isinstance(before, list) else []))
            if added:
                new[k] = added
    res.append(("%TEMP% 새 pcdeck 잔여 0", not new, new))
    return res, new


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if len(sys.argv) >= 2 and sys.argv[1] == "snapshot":
        out = sys.argv[sys.argv.index("--out") + 1] if "--out" in sys.argv else None
        s = snapshot()
        if out:
            pathlib.Path(out).write_text(json.dumps(s, ensure_ascii=False, indent=1), encoding="utf-8")
        print(json.dumps({"firewall": s["firewall"], "rg5": s["rg5"], "clock": s["clock"],
                          "temp": {k: (len(v) if isinstance(v, list) else v) for k, v in s["temp"].items()}}, ensure_ascii=False))
        return 0
    if len(sys.argv) == 4 and sys.argv[1] == "compare":
        a = json.loads(pathlib.Path(sys.argv[2]).read_text(encoding="utf-8"))
        b = json.loads(pathlib.Path(sys.argv[3]).read_text(encoding="utf-8"))
        res, _ = compare(a, b)
        bad = 0
        for name, ok, detail in res:
            tag = "PASS" if ok is True else ("FAIL" if ok is False else "UNKNOWN")
            bad += ok is False
            print("%s %s :: %s" % (tag, name, json.dumps(detail, ensure_ascii=False)[:600]))
        return 1 if bad else 0
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main())
