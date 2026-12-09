"""R3-T7b 스캔 취소 응답(D-3 예산 1초) - 페이지 안에서 잰다(시험 제어 명령 왕복 ~1.6초가 끼지 않게).

  python -I -X utf8 tests/r3/t7b_cancel.py --tree <합성 트리> [--repeat 5] [--after 2.0]

페이지(대시보드) 안 JS: storage.scan{profile_large} -> <after>초 뒤 storage.cancel -> storage.status 를 20ms 간격으로 불러
job 이 null 이 될 때까지의 ms(performance.now)를 window 변수에 남긴다. 파이썬은 그 값만 읽는다.
"""
import argparse
import pathlib
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2]))
from tests.r3.t7b_common import Checks, mask, open_dash, quit_app, save, setup_utf8, start_app  # noqa: E402

JS = r"""
(function(){window.__cx=null;var t0,tc;
PC.bridge.call('storage.scan',{scope:'profile_large'},20000).then(function(r){
 setTimeout(function(){tc=performance.now();PC.bridge.call('storage.cancel',null,20000).then(function(c){var tr=performance.now()-tc;
  (function poll(){PC.bridge.call('storage.status',null,20000).then(function(s){
   if(s.job===null||s.job===undefined){window.__cx=JSON.stringify({ok:true,cancel_reply_ms:tr,until_idle_ms:performance.now()-tc,was_running:c.was_running,outcome:(s.last||{}).outcome});}
   else if(performance.now()-tc>30000){window.__cx=JSON.stringify({ok:false,timeout:true});}
   else setTimeout(poll,20);});})();});},%d);
},function(e){window.__cx=JSON.stringify({ok:false,err:e});});return 1;})()
"""


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--tree", required=True)
    ap.add_argument("--repeat", type=int, default=5)
    ap.add_argument("--after", type=float, default=2.0)
    a = ap.parse_args()
    setup_utf8()
    C = Checks()
    rep = {"tree": mask(a.tree), "trials": []}
    app = start_app("r3-t7b-cancel", ["--storage-test-tree=%s" % a.tree])
    try:
        d, ok = open_dash(app)
        for i in range(a.repeat):
            d.ev(JS.replace("\n", "") % int(a.after * 1000))
            t0 = time.monotonic()
            v = None
            while time.monotonic() - t0 < 60:
                v = d.ev("window.__cx")
                if isinstance(v, dict):
                    break
                time.sleep(0.5)
            rep["trials"].append(v)
            print(i, v, flush=True)
            time.sleep(1.0)
        idle = [t["until_idle_ms"] for t in rep["trials"] if isinstance(t, dict) and t.get("ok") and t.get("was_running")]
        rep["max_until_idle_ms"] = round(max(idle), 1) if idle else None
        C.check("취소 -> 작업 비기까지 최대 %s ms <= 1000 ms (%d회 중 실행 중 취소 %d회)" % (rep["max_until_idle_ms"], a.repeat, len(idle)),
                bool(idle) and max(idle) <= 1000, rep["trials"])
        app.command("dashboard close", settle=1.0)
    finally:
        rep["exit"] = quit_app(app)
    p, f = C.summary()
    rep["pass"], rep["fail"], rep["results"] = p, f, C.results
    out = save("cancel", rep)
    print("취소 응답 PASS %d / FAIL %d -> %s" % (p, f, mask(out)))
    return 0 if f == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
