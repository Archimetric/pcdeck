"""공개 저장소용 트리 내보내기 - 비공개 개발 저장소의 커밋된 HEAD 에서 공개해도 되는 파일만 뽑아 새 폴더에 푼다 (R-043 A).

  python -I -X utf8 tools/export_public.py --out <저장소 밖 폴더>

* 원본 = 커밋된 HEAD. `git archive --format=tar HEAD` 출력을 tarfile 로 읽어 걸러서 푼다 - 작업 사본의 줄바꿈 변환·미커밋
  변경·추적하지 않는 파일이 섞이지 않는다.
* `--out` 은 저장소 밖이어야 하고(안이면 거부), 없거나 비어 있거나 `.git` 하나만 든 폴더만 받는다. 다른 폴더는 거부한다 -
  이 도구는 파일을 지우지도 덮어쓰지도 않는다(그 폴더가 곧 공개 저장소의 작업 사본이 될 수 있다).
* 제외 규칙 = 아래 `PATH_RULES` 한 곳. 내부 문서·개발 기록·인계 파일·스파이크·격리 보관함·임시 폴더는 공개하지 않는다.
* 내보낸 뒤 검사 둘 - 하나라도 걸리면 종료 코드 1:
  1. 고유 값 누출: `tools/leak_values.py` 가 이 PC 고유 값 목록을 임시 폴더에 만들고 `tools/check_leak.py --values-file` 로 검사
     (build_release.py 와 같은 방식, 값 파일은 성공·실패와 관계없이 끝에 지운다). **값은 출력하지 않는다** - 파일과 값 목록
     줄 번호만. 값이 파일 이름 안에 있는 경우도 이름 대신 "경로·이름" 이라고만 적는다.
  2. 내부 흔적: 아래 `TRACE_PATTERNS` 정규식 목록. 걸리면 `파일:줄 패턴이름` 만 출력한다(줄 내용은 출력하지 않는다).
     텍스트가 아닌 파일(NUL 포함·UTF-8 이 아님)은 줄 검사를 건너뛰고 개수만 알린다. 파일 경로도 검사한다(줄 자리에 `경로`).
* 끝에 요약 한 줄: 내보낸 파일 수, 누출 n건, 흔적 n건.

흔적 정규식은 글자 하나를 `[ ]` 로 감싸 적는다(`x[y]z` = `xyz` 와 같은 뜻). 이 파일 자체가 공개 트리에 들어가도
자기 검사에 걸리지 않게 하려는 것이다 - 새 패턴을 더할 때도 같은 방식으로 쓴다.
다른 도구(leak_values·check_leak)는 import 하지 않고 하위 프로세스로 부른다(-I 모드는 이 폴더를 import 경로에 넣지 않는다).

종료 코드: 0 = 통과, 1 = 누출 또는 흔적 발견, 2 = 오류(git 실패·--out 조건 위반·값 목록 생성 실패·검사기 오류)
"""

import argparse
import datetime
import os
import pathlib
import re
import subprocess
import sys
import tarfile
import tempfile

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
TOOLS = pathlib.Path(__file__).resolve().parent

# 제외 규칙 한 곳. 경로는 저장소 루트 기준 슬래시 구분, 대소문자 무시.
#   exclude: "/" 로 끝나면 그 폴더 아래 전부, 아니면 루트의 그 파일 하나
#   keep   : exclude 보다 우선하는 예외(그 접두사 아래는 공개)
PATH_RULES = {
    "exclude": ("HANDOFF.md", "CLAUDE.md", "docs/", "spikes/", "_quarantine/", "temp/"),
    # 면책·개인정보·이용 조건 6개만(같은 폴더의 QUESTIONS.md·F006-MATCH.md 는 내부 결정 기록이라 뺀다)
    "keep": ("docs/r13/legal/DISCLAIMER.", "docs/r13/legal/PRIVACY.", "docs/r13/legal/TERMS."),
}

# 내부 흔적 정규식 (이름, 정규식, 플래그, 예외 파일 이름 접두사). 이름은 출력에 쓰인다.
# re.ASCII: `\b` 가 한글 조사 앞에서도 경계로 잡히게 한다("OOO이"·"OOO의" 도 걸린다).
# 예외: 외부 부품 저작자 표기 파일은 메일 주소가 들어 있는 것이 정상이다.
TRACE_PATTERNS = (
    ("개발기기명-1", r"j[u]ndt", re.IGNORECASE | re.ASCII, ()),
    ("개발기기명-2", r"j[u]n2", re.IGNORECASE | re.ASCII, ()),
    ("내부경로-드라이브", r"C:[\\/]+m[a]ster", re.IGNORECASE | re.ASCII, ()),
    ("내부경로-폴더", r"\bh[q]/", re.ASCII, ()),
    ("내부용어-규약", r"정[관]", re.ASCII, ()),
    ("운영자-이름", r"\bT[o]m\b", re.ASCII, ()),
    ("세션-표식", r"Claude-Sess[i]on", re.ASCII, ()),
    ("개인-메일", r"@gm[a]il\.com", re.IGNORECASE | re.ASCII, ("THIRD_PARTY_NOTICES",)),
)
COMPILED_TRACES = tuple((name, re.compile(rx, flags), exempt) for name, rx, flags, exempt in TRACE_PATTERNS)


class ExportError(Exception):
    """종료 코드 2 에 해당하는 오류."""


# ---------------------------------------------------------------- 경로 규칙

def is_excluded(name, rules=PATH_RULES):
    low = name.lower()
    if any(low.startswith(k.lower()) for k in rules["keep"]):
        return False
    for rule in rules["exclude"]:
        rule = rule.lower()
        if rule.endswith("/"):
            if low.startswith(rule):
                return True
        elif low == rule:
            return True
    return False


def safe_member_path(out, name):
    """tar 멤버 이름 -> out 안의 파일 경로. 위험한 이름(.. · 절대 경로 · 드라이브 · 백슬래시)은 ExportError."""
    parts = name.split("/")
    if name.startswith("/") or "\\" in name or ":" in name or any(p in ("", ".", "..") for p in parts):
        raise ExportError("저장소 안의 파일 이름이 안전하지 않아 내보내기를 중단합니다")
    return out.joinpath(*parts)


# ---------------------------------------------------------------- --out 검사

def _norm(path):
    return pathlib.PurePath(os.path.normcase(str(path)))


def is_inside(child, parent):
    try:
        _norm(child).relative_to(_norm(parent))
    except ValueError:
        return False
    return True


def check_out_dir(raw, repo_root):
    """--out 조건: 저장소 밖 + (없음 | 빈 폴더 | `.git` 하나만 든 폴더). 어기면 ExportError. 반환 = 해석된 Path."""
    out = pathlib.Path(raw).resolve()
    if is_inside(out, pathlib.Path(repo_root).resolve()):
        raise ExportError("--out 이 저장소 안에 있습니다 - 저장소 밖 폴더를 지정하세요")
    if out.exists():
        if not out.is_dir():
            raise ExportError("--out 이 폴더가 아닙니다")
        names = [p.name for p in out.iterdir()]
        if names and names != [".git"]:
            raise ExportError("--out 폴더가 비어 있지 않습니다 - 비어 있거나 .git 하나만 든 폴더만 받습니다 (파일을 지우거나 덮지 않습니다)")
    return out


# ---------------------------------------------------------------- 내보내기

def export_head(repo_root, out):
    """git archive HEAD 를 걸러서 out 에 푼다. 반환 = 내보낸 파일의 상대 경로(슬래시) 목록."""
    # core.autocrlf·core.eol 을 이 호출에서만 고정 - 사용자 전역 설정(줄바꿈 변환)이 내보낸 바이트에 섞이지 않게 한다.
    # 저장소의 .gitattributes(text eol=…)는 그대로 적용된다.
    cmd = ["git", "-c", "core.autocrlf=false", "-c", "core.eol=lf", "-C", str(repo_root), "archive", "--format=tar", "HEAD"]
    try:
        proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    except OSError as exc:
        raise ExportError(f"git 을 실행하지 못했습니다 ({exc.__class__.__name__})")
    written = []
    completed = False
    failure = None  # tar 를 읽다 난 오류 - git 자신의 실패가 원인이면 그 쪽 메시지를 먼저 보인다
    try:
        try:
            with tarfile.open(fileobj=proc.stdout, mode="r|") as archive:
                for member in archive:
                    if member.isdir():
                        continue
                    if not member.isfile():
                        raise ExportError(f"일반 파일이 아닌 항목(종류 {member.type!r})이 있어 중단합니다 - 링크는 공개 트리에 두지 않습니다")
                    if is_excluded(member.name):
                        continue
                    target = safe_member_path(out, member.name)
                    target.parent.mkdir(parents=True, exist_ok=True)
                    data = archive.extractfile(member).read()
                    with open(target, "xb") as fh:  # x = 이미 있으면 실패 - 덮어쓰지 않는다
                        fh.write(data)
                    written.append(member.name)
            proc.stdout.read()  # tar 끝의 빈 블록 채우기까지 비워야 git 이 쓰기에서 멈추지 않는다
            completed = True
        except (tarfile.TarError, OSError) as exc:
            failure = exc
    finally:
        if not completed:
            proc.stdout.close()  # 중간에 멈춘 경우: git 에게 더 쓰지 말라고 알린다(쓰기 쪽이 깨진 파이프로 끝난다)
        stderr = proc.stderr.read()
        rc = proc.wait()
        for pipe in (proc.stdout, proc.stderr):
            pipe.close()
    if rc != 0:
        detail = stderr.decode("utf-8", errors="replace").strip().splitlines()
        raise ExportError(f"git archive 실패 (종료 코드 {rc}){': ' + detail[-1] if detail else ''}")
    if failure is not None:
        raise ExportError(f"내보내기 실패 ({failure.__class__.__name__}) - --out 폴더에 일부만 채워졌을 수 있습니다")
    if not written:
        raise ExportError("내보낸 파일이 0개입니다 - 제외 규칙이 전부를 걸렀거나 HEAD 가 비어 있습니다")
    return written


# ---------------------------------------------------------------- 검사 2: 내부 흔적

def exempt_for(rel, exempt_prefixes):
    base = rel.rsplit("/", 1)[-1]
    return any(base.startswith(prefix) for prefix in exempt_prefixes)


def scan_traces(out, names):
    """반환: ([(상대경로, 줄 번호 또는 '경로', 패턴 이름)], 건너뛴 텍스트 아닌 파일 수). 줄 내용은 담지 않는다."""
    hits, skipped = [], 0
    for rel in names:
        for pname, rx, exempt in COMPILED_TRACES:
            if not exempt_for(rel, exempt) and rx.search(rel):
                hits.append((rel, "경로", pname))
        data = (pathlib.Path(out) / pathlib.PurePosixPath(rel)).read_bytes()
        if b"\0" in data:
            skipped += 1
            continue
        try:
            text = data.decode("utf-8")
        except UnicodeDecodeError:
            skipped += 1
            continue
        for pname, rx, exempt in COMPILED_TRACES:
            if exempt_for(rel, exempt):
                continue
            for lineno, line in enumerate(text.split("\n"), start=1):
                if rx.search(line):
                    hits.append((rel, lineno, pname))
    return hits, skipped


# ---------------------------------------------------------------- 검사 1: 고유 값 누출

def python_cmd(script, *args):
    return [sys.executable, "-I", "-X", "utf8", str(TOOLS / script), *args]


def values_file_path(temp_dir):
    now = datetime.datetime.now()
    return pathlib.Path(temp_dir) / f"pcdeck-exportvals-{os.getpid()}-{now:%Y%m%d-%H%M%S}.txt"


def make_values_default(values_file):
    """tools/leak_values.py 로 이 PC 고유 값 목록을 만든다(그 도구는 값 대신 종류별 개수만 출력). 성공 여부."""
    proc = subprocess.run(python_cmd("leak_values.py", str(values_file)), capture_output=True, encoding="utf-8", errors="replace")
    if proc.stdout.strip():
        print(proc.stdout.strip())
    return proc.returncode == 0


LEAK_LINE = re.compile(r"^발견: (?P<where>.*) <- (?P<tail>값 목록 \d+번째 줄 \(.*\))$")


def run_leak_check(out, make_values=None, temp_dir=None):
    """반환: ([(위치 표시, 값 목록 줄 설명)], 경로·이름에 값이 든 파일의 상대 경로(슬래시) 집합).
    검사하지 못하면 ExportError. 값 파일은 끝에 지운다."""
    make_values = make_values or make_values_default
    values_file = values_file_path(temp_dir or tempfile.gettempdir())
    try:
        if not make_values(values_file) or not values_file.is_file():
            raise ExportError("고유 값 목록을 만들지 못했습니다 - 검사하지 못했으므로 통과가 아닙니다")
        # .git 은 내보낸 트리가 아니라 사용자가 미리 만든 빈 저장소의 흔적이다 - 검사 대상에서 뺀다.
        targets = sorted(str(p) for p in pathlib.Path(out).iterdir() if p.name != ".git")
        proc = subprocess.run(python_cmd("check_leak.py", "--values-file", str(values_file), *targets),
                              capture_output=True, encoding="utf-8", errors="replace")
    finally:
        values_file.unlink(missing_ok=True)
    if proc.returncode not in (0, 1):
        raise ExportError("누출 검사기 오류 - 검사하지 못했으므로 통과가 아닙니다")
    hits = [match for match in map(LEAK_LINE.match, proc.stdout.splitlines()) if match]
    # 경로·이름에 값이 들어 있으면 그 경로를 찍는 것이 곧 값을 찍는 것이다. 검사기는 같은 파일의 내용 지적 줄과
    # 그 안쪽(zip 구성원) 줄에도 같은 경로를 꼬리표 없이 찍으므로, 그런 파일은 모든 줄에서 위치를 가린다.
    name_marks = (" [경로]", " [이름]")
    tainted = {where[: -len(mark)] for where in (match.group("where") for match in hits)
               for mark in name_marks if where.endswith(mark)}
    found = []
    for match in hits:
        where = match.group("where")
        if where.endswith(name_marks):
            where = "(파일 경로·이름 자체)"
        elif any(where == base or where.startswith(base + "!") for base in tainted):
            where = "(경로·이름에 값이 든 파일의 내용)"
        found.append((where, match.group("tail")))
    if proc.returncode == 1 and not found:
        found.append(("(위치를 읽지 못함)", "값 목록 ?번째 줄"))
    # 흔적 줄은 git 이름(슬래시)으로 찍으므로 같은 모양으로 넘긴다. 검사기는 OS 구분자로 찍는다.
    return found, {base.replace("\\", "/") for base in tainted}


# ---------------------------------------------------------------- 진입점

def main(argv=None, *, make_values=None, temp_dir=None):
    ap = argparse.ArgumentParser(description="공개용 트리 내보내기 (커밋된 HEAD -> 걸러서 저장소 밖 폴더로 + 누출·흔적 검사)")
    ap.add_argument("--out", required=True, help="저장소 밖 폴더(없음·비어 있음·.git 하나만 든 폴더)")
    ap.add_argument("--repo", default=str(REPO_ROOT), help="내보낼 git 저장소(기본: 이 도구가 든 저장소)")
    args = ap.parse_args(argv)

    repo_root = pathlib.Path(args.repo).resolve()
    try:
        out = check_out_dir(args.out, repo_root)
        names = export_head(repo_root, out)
        leaks, tainted = run_leak_check(out, make_values, temp_dir)
        traces, skipped = scan_traces(out, names)
    except ExportError as exc:
        print(f"[오류] {exc}", file=sys.stderr)
        return 2

    for where, tail in leaks:
        print(f"누출: {where} <- {tail}")
    for rel, line, pname in traces:
        # 경로·이름에 값이 든 파일은 흔적 줄에서도 경로를 찍지 않는다(찍으면 값이 그대로 나간다).
        shown = "(경로·이름에 값이 든 파일)" if rel in tainted else rel
        print(f"흔적: {shown}:{line} {pname}")
    if skipped:
        print(f"참고: 텍스트가 아니어서 줄 검사를 건너뛴 파일 {skipped}개 (누출 검사는 바이트로 봄)")
    print(f"내보낸 파일 {len(names)}개, 누출 {len(leaks)}건, 흔적 {len(traces)}건")
    return 1 if leaks or traces else 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace", line_buffering=True)
    sys.stderr.reconfigure(encoding="utf-8", errors="replace", line_buffering=True)
    sys.exit(main())
