"""저장소 인코딩 검사 - 외부 AST 스캐너를 복사하지 않고 경로로 호출한다.

하는 일 (순서대로):
  1. AST 스캐너(scan_encoding.py)로 encoding 미지정 텍스트 I/O 색출 (.py 대상)
  2. Windows cp949 인코딩 함정 정리의 룰 5·6: .cmd/.bat 은 ASCII 만, .ps1 은 ASCII 만 또는 UTF-8 BOM 필수
  3. 텍스트 파일이 엄격한 UTF-8 로 읽히는지, 깨진 문자(U+FFFD)가 없는지

스캐너 위치: 환경 변수 SCAN_ENCODING_PATH 가 있으면 그 경로, 없으면 현재 폴더의 scan_encoding.py.
  PowerShell:  $env:SCAN_ENCODING_PATH = "D:/other/scan_encoding.py"
  cmd:         set SCAN_ENCODING_PATH=D:/other/scan_encoding.py

종료 코드: 0 = 통과, 1 = 지적 있음, 2 = 스캐너를 못 찾음/실행 오류
"""

import argparse
import os
import pathlib
import subprocess
import sys

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")

DEFAULT_SCANNER = "scan_encoding.py"
REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent

# 검사에서 제외할 디렉터리 이름 (재생성물·외부 코드·격리 보관)
SKIP_DIRS = {".git", "node_modules", "target", "dist", "out", "__pycache__",
             "_quarantine", ".venv", "venv", "raw"}

# UTF-8 로 읽혀야 하는 텍스트 확장자
TEXT_SUFFIXES = {".md", ".txt", ".json", ".toml", ".yaml", ".yml", ".html", ".css",
                 ".js", ".ts", ".py", ".rs", ".lock", ".ps1", ".cmd", ".bat",
                 ".gitignore", ".gitattributes", ".csv"}
TEXT_NAMES = {".gitignore", ".gitattributes"}

UTF8_BOM = b"\xef\xbb\xbf"


def scanner_path():
    return pathlib.Path(os.environ.get("SCAN_ENCODING_PATH") or DEFAULT_SCANNER)


def run_scanner(root, scanner):
    """AST 스캐너 실행. 반환: 종료 코드 (스캐너 계약: 0 클린 / 1 지적 / 2 오류)."""
    cmd = [sys.executable, str(scanner), "--root", str(root)]
    for name in sorted(SKIP_DIRS):
        cmd += ["--skip", name]
    result = subprocess.run(cmd, capture_output=True, encoding="utf-8", errors="replace")
    if result.stdout.strip():
        print(result.stdout.rstrip())
    if result.stderr.strip():
        print(result.stderr.rstrip(), file=sys.stderr)
    return result.returncode


def iter_text_files(root):
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = [d for d in dirnames if d not in SKIP_DIRS]
        for fname in filenames:
            path = pathlib.Path(dirpath) / fname
            if path.suffix.lower() in TEXT_SUFFIXES or fname in TEXT_NAMES:
                yield path


def check_file(path):
    """파일 1개를 검사해 지적 문자열 리스트를 돌려준다."""
    data = path.read_bytes()
    suffix = path.suffix.lower()
    problems = []
    has_bom = data.startswith(UTF8_BOM)
    ascii_only = all(b < 0x80 for b in data)

    if suffix in (".cmd", ".bat") and not ascii_only:
        problems.append("cmd/bat 본문에 비ASCII 바이트 (cmd.exe 는 OEM 으로 파싱한다 - 룰 5)")
    if suffix == ".ps1" and not ascii_only and not has_bom:
        problems.append("비ASCII 가 있는데 UTF-8 BOM 이 없음 (PowerShell 5.1 이 cp949 로 읽는다 - 룰 6)")
    if has_bom and suffix in (".json", ".toml", ".yaml", ".yml", ".py", ".rs", ".md"):
        problems.append("UTF-8 BOM (파서가 첫 글자로 오인할 수 있음)")

    try:
        text = data.decode("utf-8-sig" if has_bom else "utf-8")
    except UnicodeDecodeError as exc:
        problems.append(f"UTF-8 로 읽히지 않음 (바이트 {exc.start}) - cp949 로 저장됐을 가능성")
        return problems
    if "\ufffd" in text:
        problems.append("깨진 문자 U+FFFD 포함 (이미 mojibake 로 저장됨)")
    return problems


def check_files(root):
    count, findings = 0, []
    for path in iter_text_files(root):
        count += 1
        for problem in check_file(path):
            findings.append((path.relative_to(root), problem))
    return count, findings


def main(argv=None):
    ap = argparse.ArgumentParser(description="pcdeck 인코딩 검사 (외부 스캐너 경로 호출)")
    ap.add_argument("--root", default=str(REPO_ROOT), help="검사 루트 (기본: 저장소 루트)")
    args = ap.parse_args(argv)
    root = pathlib.Path(args.root).resolve()

    scanner = scanner_path()
    if not scanner.is_file():
        print(f"[오류] 인코딩 스캐너를 찾을 수 없음: {scanner}", file=sys.stderr)
        print("  해제 방법: 스캐너 위치를 환경 변수로 지정하세요.", file=sys.stderr)
        print('  PowerShell:  $env:SCAN_ENCODING_PATH = "C:/path/to/scan_encoding.py"', file=sys.stderr)
        return 2

    print(f"[1/2] AST 스캐너: {scanner}")
    rc = run_scanner(root, scanner)
    if rc == 2:
        print("[오류] 스캐너가 오류로 끝남(종료 코드 2: 인자 오류/대상 .py 0건/파싱 불가)", file=sys.stderr)
        return 2

    print(f"[2/2] 텍스트 파일 UTF-8·cmd/ps1 규칙: {root}")
    count, findings = check_files(root)
    for rel, problem in findings:
        print(f"  {rel}: {problem}")
    print(f"  검사한 텍스트 파일 {count}개, 지적 {len(findings)}건")

    if rc == 0 and not findings:
        print("통과")
        return 0
    print("지적 있음")
    return 1


if __name__ == "__main__":
    sys.exit(main())
