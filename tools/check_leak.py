"""누출 검사 - 배포물에 개인 고유 값(IP·MAC·사용자 이름·기계 이름·내부 경로)이 남았는지 찾는다.

설계 근거: docs/plan/03-features.md §8.5, 선례 weft tests/check_leak.py.

  python tools/check_leak.py --values-file D:/private/leak-values.txt <폴더또는파일> [...]

* 값 목록 파일은 그 자체가 개인 고유 값이므로 **저장소 밖**에 둔다. 저장소 안이면 거부한다.
  형식: 한 줄에 값 하나, UTF-8. 빈 줄과 '#' 로 시작하는 줄은 무시한다.
* 각 값을 UTF-8 / UTF-16LE(윈도 바이너리의 와이드 문자열) / cp949 세 가지 바이트열로 찾는다.
  ASCII 영문자는 대소문자를 구분하지 않는다.
* 파일 이름(경로)도 검사한다. zip 계열(zip·msix·appx·nupkg·jar)은 안을 열어서 검사한다.
* **발견해도 값을 출력하지 않는다.** 값 목록의 줄 번호와 인코딩 종류만 보인다(개발 규칙 §16).
* NSIS 설치기·MSI·CAB 처럼 zip 이 아닌 압축 안은 볼 수 없다 - 풀어서 폴더로 검사한다.
* 이 검사의 통과는 완료 근거가 아니다. CTO 독립 재검증(V1)이 하드 게이트다.

종료 코드: 0 = 발견 없음, 1 = 발견, 2 = 사용 오류(값 목록 없음/비어 있음/저장소 안, 대상 없음, 검사한 파일 0개,
          누출을 못 찾았는데 읽지 못한 파일이 1개 이상 - 누출을 찾았으면 1 이 우선)
"""

import argparse
import os
import pathlib
import sys
import zipfile

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
CHUNK = 8 * 1024 * 1024
ZIP_SUFFIXES = {".zip", ".msix", ".appx", ".nupkg", ".jar", ".vsix", ".whl"}
MAX_ZIP_DEPTH = 3


class UsageError(Exception):
    pass


def load_values(path):
    """값 목록을 읽어 [(줄번호, 값)] 로. 저장소 안이면 UsageError."""
    path = pathlib.Path(path).resolve()
    if not path.is_file():
        raise UsageError(f"값 목록 파일이 없음: {path}")
    try:
        path.relative_to(REPO_ROOT)
    except ValueError:
        pass
    else:
        raise UsageError("값 목록 파일이 저장소 안에 있음 - 개인 고유 값이므로 저장소 밖에 두세요")
    values = []
    text = path.read_text(encoding="utf-8-sig")
    for lineno, line in enumerate(text.splitlines(), start=1):
        value = line.strip()
        if value and not value.startswith("#"):
            values.append((lineno, value))
    if not values:
        raise UsageError("값 목록이 비어 있음 - 빈 목록으로는 '통과'가 의미 없다")
    return values


def build_patterns(values):
    """[(줄번호, 라벨, 소문자 바이트열)]. 인코딩 불가한 변환은 건너뛴다."""
    patterns = []
    for lineno, value in values:
        variants = [("utf-8", value.encode("utf-8")), ("utf-16le", value.encode("utf-16-le"))]
        try:
            variants.append(("cp949", value.encode("cp949")))
        except UnicodeEncodeError:
            pass
        seen = set()
        for label, raw in variants:
            if raw not in seen:
                seen.add(raw)
                patterns.append((lineno, label, raw.lower()))
    return patterns


def scan_stream(stream, patterns, chunk_size=CHUNK):
    """스트림을 청크로 읽으며 패턴 검색. 청크 경계에 걸친 값도 잡는다. 반환: {(줄번호, 라벨)}."""
    hits = set()
    overlap = max(len(p[2]) for p in patterns) - 1
    tail = b""
    while True:
        block = stream.read(chunk_size)
        if not block:
            break
        buf = (tail + block).lower()
        for lineno, label, pat in patterns:
            if pat in buf:
                hits.add((lineno, label))
        tail = buf[-overlap:] if overlap else b""
    return hits


def scan_zip(stream, label_prefix, patterns, depth, chunk_size):
    """zip 계열 안의 멤버 이름과 내용을 검사. 반환: [(위치문자열, 줄번호, 라벨)]."""
    found = []
    try:
        archive = zipfile.ZipFile(stream)
    except zipfile.BadZipFile:
        return found
    with archive:
        for info in archive.infolist():
            where = f"{label_prefix}!{info.filename}"
            found += [(where + " [이름]", n, l) for n, l in scan_bytes(info.filename.encode("utf-8"), patterns)]
            if info.is_dir():
                continue
            with archive.open(info) as member:  # scan_encoding: ignore — ZipFile.open 은 바이너리 전용이라 encoding 인자가 없다
                if depth < MAX_ZIP_DEPTH and pathlib.PurePosixPath(info.filename).suffix.lower() in ZIP_SUFFIXES:
                    found += scan_zip(member, where, patterns, depth + 1, chunk_size)
                else:
                    found += [(where, n, l) for n, l in scan_stream(member, patterns, chunk_size)]
    return found


def scan_bytes(data, patterns):
    low = data.lower()
    return {(n, l) for n, l, pat in patterns if pat in low}


def scan_file(path, rel, patterns, chunk_size=CHUNK):
    """파일 1개: 경로 이름 + 내용 + (zip 이면) 안쪽. 반환: [(위치, 줄번호, 라벨)]."""
    found = [(f"{rel} [경로]", n, l) for n, l in scan_bytes(str(rel).encode("utf-8"), patterns)]
    with open(path, "rb") as fh:
        found += [(str(rel), n, l) for n, l in scan_stream(fh, patterns, chunk_size)]
    if path.suffix.lower() in ZIP_SUFFIXES:
        with open(path, "rb") as fh:
            found += scan_zip(fh, str(rel), patterns, 1, chunk_size)
    return found


def walk_targets(targets):
    """(실제경로, 표시용 상대경로) 를 낸다."""
    for target in targets:
        target = pathlib.Path(target)
        if target.is_file():
            yield target, pathlib.PurePath(target.name)
        elif target.is_dir():
            for dirpath, _dirs, files in os.walk(target):
                for fname in files:
                    full = pathlib.Path(dirpath) / fname
                    yield full, pathlib.PurePath(target.name) / full.relative_to(target)
        else:
            raise UsageError(f"검사 대상이 없음: {target}")


def run(values_file, targets, chunk_size=CHUNK):
    """반환: (파일 수, 값 개수, 발견 리스트). 사용 오류는 UsageError."""
    values = load_values(values_file)
    patterns = build_patterns(values)
    scanned, hits, unreadable = 0, [], 0
    for path, rel in walk_targets(targets):
        scanned += 1
        try:
            hits += scan_file(path, rel, patterns, chunk_size)
        except OSError as exc:
            unreadable += 1
            print(f"[경고] 읽지 못함: {rel} ({exc.__class__.__name__})", file=sys.stderr)
    if scanned == 0:
        raise UsageError("검사한 파일이 0개 - 빈 폴더는 '통과'가 아니다")
    # 못 읽은 파일은 검사하지 못한 것이지 '누출 0' 이 아니다(fail-closed).
    # 이미 누출을 찾았으면 그 결과(1)가 우선이고, 경고 줄은 위에서 이미 나갔다.
    if unreadable and not hits:
        raise UsageError(f"읽지 못한 파일 {unreadable}개 - 검사하지 못했으므로 통과가 아니다")
    return scanned, len(values), hits


def main(argv=None):
    ap = argparse.ArgumentParser(description="누출 검사 (값 목록은 저장소 밖 파일)")
    ap.add_argument("--values-file", required=True, help="검색할 값 목록 파일 (저장소 밖)")
    ap.add_argument("targets", nargs="+", help="검사할 폴더 또는 파일")
    args = ap.parse_args(argv)
    try:
        scanned, nvalues, hits = run(args.values_file, args.targets)
    except UsageError as exc:
        print(f"[사용 오류] {exc}", file=sys.stderr)
        return 2
    for where, lineno, label in sorted(hits):
        print(f"발견: {where} <- 값 목록 {lineno}번째 줄 ({label})")
    print(f"검사 파일 {scanned}개, 값 {nvalues}개, 발견 {len(hits)}건")
    return 1 if hits else 0


if __name__ == "__main__":
    sys.exit(main())
