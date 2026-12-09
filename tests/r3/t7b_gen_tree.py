"""R3-T7b 합성 시험 트리 - D-3 성능·메모리 예산용 대량 파일(만들기만, 지우지 않는다).

  python -I -X utf8 tests/r3/t7b_gen_tree.py --files 1000000 [--tree <%TEMP% 아래 폴더>] [--probe 20000]

모양(가짜 프로필 = StorageRoots 주입 규약 <트리>\\profile\\...):
  - 90%: profile\\AppData\\Local\\Temp\\  최상위 폴더 1,500개(일부 한글 이름) × 하위 3단계 - `rules` 의 user_temp 가 걷는다(항목 = 최상위 하나씩)
  - 10%: profile\\문서작업\\ 아래 폴더들 - `profile_large` 만 걷는다(분류 unknown)
  - 파일 내용은 100바이트(MFT 안에 들어가는 크기 - 디스크 사용을 줄인다), 절반은 수정 시각 40일 전.
--probe N: 처음 N개를 만든 속도로 전체 소요를 추정해 출력하고 계속 만든다(--stop-after-probe 면 멈춤).
"""
import argparse
import json
import os
import pathlib
import sys
import time

TEMP = pathlib.Path(os.environ["TEMP"]).resolve()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--files", type=int, default=1000000)
    ap.add_argument("--tree")
    ap.add_argument("--probe", type=int, default=20000)
    ap.add_argument("--stop-after-probe", action="store_true")
    a = ap.parse_args()
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    tree = pathlib.Path(a.tree) if a.tree else TEMP / "pcdeck-r3" / ("t7b-synth-%s" % time.strftime("%Y%m%d-%H%M%S"))
    assert str(tree.resolve()).lower().startswith(str(TEMP).lower()), "시험 트리는 %TEMP% 아래만"
    # R-018 ④: 대량 합성(기본 100만 파일) 앞의 디스크 여유 하한 — 20 GiB + 예상 크기(파일마다 MFT·폴더 색인 약 1.5 KiB). 이 트리는
    # 다음 시험(t7b_mem_perf 등 --tree 로 받는 쪽)에 넘기는 입력이라 자동 정리하지 않는다 - 다 쓴 뒤 CTO 가 격리·정리한다(보고에 남김).
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2]))
    from tests.r2 import hygiene  # noqa: E402
    hygiene.require_free_disk(extra_gib=a.files * 1.5 / 1024 / 1024, what="합성 시험 트리 %d 파일" % a.files)
    temp = tree / "profile" / "AppData" / "Local" / "Temp"
    docs = tree / "profile" / "문서작업"
    n_temp = a.files * 9 // 10
    n_docs = a.files - n_temp
    top = 1500
    per_top = max(1, n_temp // top)
    old = time.time() - 40 * 86400
    body = b"p" * 100
    t0 = time.monotonic()
    made = 0

    def put(folder, count, prefix, old_half=True):
        nonlocal made
        # 폴더당 파일 100개
        for j in range(count):
            sub = folder / ("s%02d" % ((j // 100) % 50)) / ("t%03d" % (j // 5000))
            if j % 100 == 0:
                sub.mkdir(parents=True, exist_ok=True)
            p = sub / ("%s%06d.dat" % (prefix, j))
            with open(p, "wb") as f:
                f.write(body)
            if old_half and j % 2 == 0:
                os.utime(p, (old, old))
            made += 1
            if made == a.probe:
                el = time.monotonic() - t0
                est = el / made * a.files
                print(json.dumps({"probe_files": made, "probe_s": round(el, 1), "est_total_s": round(est)}), flush=True)
                if a.stop_after_probe:
                    raise SystemExit(0)

    for i in range(top):
        name = ("임시폴더%04d" % i) if i % 10 == 0 else ("tmp%04d" % i)
        put(temp / name, per_top, "f")
    folders = 100
    for i in range(folders):
        put(docs / ("작업%03d" % i), max(1, n_docs // folders), "d", old_half=False)
    el = time.monotonic() - t0
    out = {"tree": str(tree).replace(str(TEMP), "%TEMP%"), "files": made, "seconds": round(el, 1)}
    (tree / "t7b-synth.json").write_text(json.dumps(out, ensure_ascii=False), encoding="utf-8")
    print(json.dumps(out, ensure_ascii=False), flush=True)


if __name__ == "__main__":
    main()
