"""[더 이상 필요 없음 - R2-T0] 예전 spikes/harness 의 CLI 를 `python -I` 로 부르던 R1 우회 진입점.

정식 하네스 tests/harness 의 CLI 는 `python -I` 로 직접 실행된다 (스크립트가 저장소 루트를 스스로 sys.path 에 넣는다):
  python -I tests/harness/memmeter.py ...
  python -I tests/harness/clicktest.py ...
  python -I tests/harness/isolation_check.py snapshot --out before.json
이 파일은 기록용으로 남긴다(삭제 금지 - 개발 규칙 §12). 예전 사용법이 새 정식 하네스를 가리키도록만 바꿔 두었다.

  python -I harness_cli.py isolation_check snapshot --out before.json
  python -I harness_cli.py memmeter --pid 123 ...
"""
import os
import sys

REPO = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
sys.path.insert(0, REPO)


def main():
    import importlib
    name, argv = sys.argv[1], sys.argv[2:]
    mod = importlib.import_module(f"tests.harness.{name}")
    code = mod.main(argv)
    sys.exit(code if isinstance(code, int) else 0)


if __name__ == "__main__":
    main()
