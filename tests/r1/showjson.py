"""JSON 파일의 일부를 UTF-8 로 보기 좋게 출력한다 (cp949 콘솔에서 깨지지 않게).

  python -I showjson.py <json> [키.경로 ...]      예) showjson.py ac54.json on.bar off_before.dom
"""
import json
import sys

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
d = json.load(open(sys.argv[1], encoding="utf-8"))
keys = sys.argv[2:]
if not keys:
    print(json.dumps(d, ensure_ascii=False, indent=1)[:6000])
for k in keys:
    v = d
    try:
        for part in k.split("."):
            v = v[int(part)] if isinstance(v, list) else v[part]
    except (KeyError, IndexError, ValueError):
        v = "<없음>"
    print(f"{k} = {json.dumps(v, ensure_ascii=False, default=str)[:2500]}")
