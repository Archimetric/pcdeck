"""시험 격리 공통: PCDECK_HOME 게이트와 UTF-8 출력 설정.

03 §8.2 #1: 시험 모드는 PCDECK_HOME(데이터 폴더)을 임시 폴더로 바꿔야만 시작한다.
환경 변수가 없으면 시작을 거부한다(실패 시 안전한 쪽). 거부할 때는 나가는 길(변수 설정
방법)을 함께 출력한다 - 차단 래치 playbook: 차단 상태에는 나가는 화살표가 있어야 한다.
"""

import os
import pathlib
import sys

EXIT_NO_HOME = 2  # 모든 하네스 CLI 가 이 코드로 시작 거부를 알린다

GUIDANCE = """\
[시작 거부] PCDECK_HOME 환경 변수가 설정되지 않았습니다.
이 하네스는 개발자의 실제 pcdeck 데이터·~/.claude 를 건드리지 않도록, 시험 전용 폴더가
지정돼야만 시작합니다 (docs/plan/03-features.md §8.2 #1).

해제 방법 - 시험용 임시 폴더를 PCDECK_HOME 으로 지정한 뒤 다시 실행하세요:
  PowerShell:  $env:PCDECK_HOME = "$env:TEMP\\pcdeck-test-home"
  cmd:         set PCDECK_HOME=%TEMP%\\pcdeck-test-home
  Git Bash:    export PCDECK_HOME="$TEMP/pcdeck-test-home"
(폴더가 없으면 하네스가 만듭니다. 운영 데이터 폴더나 ~/.claude 는 지정할 수 없습니다.)"""


def setup_utf8():
    """cp949 콘솔에서 한글 출력이 UnicodeEncodeError 로 죽지 않게 한다 (cp949 playbook)."""
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")


def user_home(environ=None):
    env = os.environ if environ is None else environ
    return pathlib.Path(env.get("USERPROFILE") or pathlib.Path.home())


def protected_trees(environ=None):
    """이 폴더와 그 하위는 PCDECK_HOME 으로 쓸 수 없다: ~/.claude, 운영 데이터 폴더."""
    env = os.environ if environ is None else environ
    trees = [user_home(env) / ".claude"]
    for var in ("LOCALAPPDATA", "APPDATA"):
        if env.get(var):
            trees.append(pathlib.Path(env[var]) / "pcdeck")
    return trees


def _norm(path):
    return os.path.normcase(os.path.normpath(str(pathlib.Path(path).resolve())))


def resolve_pcdeck_home(environ=None):
    """(경로, None) 또는 (None, 거부 사유 문자열). 폴더는 만들지 않는다."""
    env = os.environ if environ is None else environ
    raw = (env.get("PCDECK_HOME") or "").strip()
    if not raw:
        return None, GUIDANCE
    path = pathlib.Path(raw).expanduser().resolve()
    here = _norm(path)
    refuse = f"[시작 거부] PCDECK_HOME 이 보호 대상 경로입니다: {path}\n" \
             "시험용 임시 폴더로 바꾸세요. 예) $env:PCDECK_HOME = \"$env:TEMP\\pcdeck-test-home\""
    if here == _norm(user_home(env)):  # 사용자 홈 자체는 너무 넓다
        return None, refuse
    for tree in protected_trees(env):
        base = _norm(tree)
        if here == base or here.startswith(base + os.sep):
            return None, refuse
    return path, None


def require_pcdeck_home():
    """PCDECK_HOME 을 검증해 폴더를 만들고 돌려준다. 실패하면 사유를 출력하고 종료(코드 2)."""
    path, reason = resolve_pcdeck_home()
    if reason:
        print(reason, file=sys.stderr)
        sys.exit(EXIT_NO_HOME)
    path.mkdir(parents=True, exist_ok=True)
    return path
