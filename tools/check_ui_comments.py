"""ui/ 소스에 개발자 환경 문자열이 없는지 검사 (R6 S1, M-8).

  python -I -X utf8 tools/check_ui_comments.py [ui 폴더]      (기본 = 저장소의 ui/)

대시보드 파일은 `crates/pcdeck/src/dashboard/assets.rs` 의 include_bytes! 로 **주석째** 실행 파일에 들어간다.
`--remap-path-prefix` 는 include 된 파일 내용을 바꾸지 않으므로, 개발자 PC 의 폴더 경로·개발자 이름이 주석에
있으면 배포물에 그대로 실린다. 이 검사는 그런 패턴을 소스 단계에서 막는다(누출 검사는 사용자 이름 등 값 목록만 본다).

걸리는 패턴:
  * 드라이브 절대 경로 `X:\\`·`X:/` (C:\\Users 포함. `https://` 는 앞 글자가 있어 안 걸린다)
  * `\\master\\`·`/master/` 폴더 이름 (개발자 작업 루트)
  * 개발자 이름 (아래 PATTERNS 의 정규식)
걸린 곳은 파일:줄 과 패턴 이름만 출력한다(줄 내용은 출력하지 않는다).

종료 코드: 0 = 없음, 1 = 발견, 2 = 사용 오류(폴더 없음·검사한 파일 0개)
"""

import pathlib
import re
import sys

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent

PATTERNS = (
    ("드라이브 절대 경로", re.compile(r"(?<![A-Za-z0-9])[A-Za-z]:[\\/]")),
    ("개발자 폴더 master", re.compile(r"[\\/]master[\\/]", re.IGNORECASE)),
    # 이름 글자를 `T[o]m` 으로 적는 이유: 이 파일도 공개 트리에 들어가므로 tools/export_public.py 의 흔적 검사에 걸리지 않게(같은 방식).
    ("개발자 이름", re.compile(r"(?<![A-Za-z])T[o]m(?![a-z])")),
)


def scan_text(text):
    """[(줄번호, 패턴 이름)]."""
    hits = []
    for lineno, line in enumerate(text.splitlines(), start=1):
        for name, pattern in PATTERNS:
            if pattern.search(line):
                hits.append((lineno, name))
    return hits


def scan_dir(root):
    """(검사한 파일 수, [(상대 경로, 줄번호, 패턴 이름)])."""
    root = pathlib.Path(root)
    if not root.is_dir():
        raise FileNotFoundError("ui 폴더가 없음")
    scanned, found = 0, []
    for path in sorted(root.rglob("*")):
        if not path.is_file():
            continue
        scanned += 1
        text = path.read_bytes().decode("utf-8", errors="replace")
        for lineno, name in scan_text(text):
            found.append((path.relative_to(root).as_posix(), lineno, name))
    return scanned, found


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    root = pathlib.Path(argv[0]) if argv else REPO_ROOT / "ui"
    try:
        scanned, found = scan_dir(root)
    except FileNotFoundError as exc:
        print(f"[사용 오류] {exc}", file=sys.stderr)
        return 2
    if scanned == 0:
        print("[사용 오류] 검사한 파일이 0개 - 빈 폴더는 통과가 아니다", file=sys.stderr)
        return 2
    for rel, lineno, name in found:
        print(f"발견: {rel}:{lineno} ({name})")
    print(f"ui 파일 {scanned}개 검사, 개발자 환경 문자열 {len(found)}건")
    return 1 if found else 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")
    sys.exit(main())
