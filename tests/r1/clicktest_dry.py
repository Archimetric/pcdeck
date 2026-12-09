"""R0 clicktest.py 를 실제 막대에 `--dry-run` 으로만 겨눠 본다 (입력·창 없음). 개발자 수동 확인용 실제 클릭 시험이 바로 돌 수 있는지
(창 제목 하나로 특정되는가, clicks.log 가 있는가, 좌표 계획이 막대 바깥 1~3px 인가) 확인한다.

  python -I clicktest_dry.py <exe>
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import winlib  # noqa: E402
from winlib import App  # noqa: E402

winlib.setup_utf8()
winlib.set_dpi_aware()


def main():
    exe = sys.argv[1]
    app = App(exe, "clickdry", ["--test-harness", "--fake-data=normal", "--no-hotkeys"]).start()
    try:
        os.environ["PCDECK_HOME"] = str(app.home)
        from tests.harness import clicktest
        for title in ("pcdeck 막대", "pcdeck"):
            print(f"--- --target-title {title!r} --dry-run")
            try:
                rc = clicktest.main(["--target-title", title, "--label", "r1-dry", "--dry-run", "--probe-inside"])
            except SystemExit as exc:
                rc = exc.code
            print("종료 코드", rc)
        print("clicks.log 존재:", (app.home / "clicks.log").exists(), "줄 수", len((app.home / "clicks.log").read_text(encoding="utf-8").splitlines()))
    finally:
        print("app exit", app.quit())


if __name__ == "__main__":
    main()
