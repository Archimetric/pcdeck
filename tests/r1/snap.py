"""눈으로 확인용 PNG 저장 (표준 라이브러리 zlib 으로 PNG 인코딩). 막대·패널·대시보드를 화면 복사한다.

  python -I snap.py <exe> <out-dir>
시험 홈에서 capture_exclude=0 으로 바꿔 복사에 잡히게 한다(AC-44 대조군과 같은 방법). 대시보드는 사용자 유휴 60초 이상일 때만 연다.
PNG 는 시험 폴더(scratchpad)에만 둔다 - 화면 일부가 들어 있으므로 저장소에 넣지 않는다.
"""
import os
import pathlib
import struct
import sys
import time
import zlib

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import winlib  # noqa: E402
from winlib import App  # noqa: E402

winlib.setup_utf8()
winlib.set_dpi_aware()


def write_png(path, w, h, bgra):
    raw = bytearray()
    for y in range(h):
        raw.append(0)
        row = bgra[y * w * 4:(y + 1) * w * 4]
        for x in range(w):
            b, g, r = row[x * 4], row[x * 4 + 1], row[x * 4 + 2]
            raw += bytes((r, g, b))

    def chunk(tag, data):
        c = struct.pack(">I", len(data)) + tag + data
        return c + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) \
        + chunk(b"IDAT", zlib.compress(bytes(raw), 6)) + chunk(b"IEND", b"")
    pathlib.Path(path).write_bytes(png)


def shot(win, path):
    r = win["rect"]
    w, h, data = winlib.capture_rect(*r)
    write_png(path, w, h, data)
    return r


def main():
    exe, out = sys.argv[1], pathlib.Path(sys.argv[2])
    out.mkdir(parents=True, exist_ok=True)
    app = App(exe, "snap", ["--fake-data=normal", "--no-hotkeys"]).start()
    try:
        app.command("set capture_exclude=0", settle=1.0)
        time.sleep(1.0)
        bar = app.window("pcdeck-bar")
        print("bar", shot(bar, out / "bar.png"))
        app.command("panel open", settle=0.3)
        app.command("panel pin", settle=0.8)
        p = app.window("pcdeck-panel")
        print("panel", shot(p, out / "panel.png"))
        app.command("panel pin", settle=0.3)
        app.command("panel close", settle=0.5)
        if winlib.user_idle_seconds() >= 60:
            app.command("dashboard open home", settle=0.5)
            app.wait_event("dashboard-open generation", timeout=20)
            time.sleep(4)
            d = app.window("pcdeck-dashboard")
            print("dashboard", shot(d, out / "dashboard.png"))
            app.command("dashboard close", settle=1.0)
        else:
            print("대시보드 생략 (사용자 유휴 < 60초)")
    finally:
        print("exit", app.quit())


if __name__ == "__main__":
    main()
