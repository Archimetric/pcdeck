"""의존 트리 라이선스 검사 + THIRD_PARTY_NOTICES 생성 (MASTERPLAN-R1 §0, 새 도구 설치 없이).

하는 일
  1. `cargo metadata --format-version 1 --locked` 로 전체 의존 트리(빌드 도구 포함, 모든 플랫폼)를 읽는다.
  2. 각 패키지의 SPDX 라이선스 식을 해석해 금지 계열이 **반드시** 따라오면 실패한다.
       금지 계열: GPL·AGPL·LGPL·SSPL·EUPL·CC-BY-SA (버전·-only·-or-later 변형 포함)
       판정: OR 는 한 갈래라도 허용이면 통과, AND 는 전부 허용이어야 통과, WITH 예외는 본체로 판정.
       라이선스 미표기(license 필드 없음, license_file 만 있음, LicenseRef-* 만 있음)도 실패다.
  3. 배포 대상(windows 대상 일반 의존)의 이름·버전·라이선스·저작권 줄을 THIRD_PARTY_NOTICES 에 쓴다.
     저작권 줄은 각 크레이트 폴더의 LICENSE·COPYING·NOTICE 파일에서 뽑고, 라이선스 원문은
     같은 내용끼리 묶어 한 번씩 붙인다.

실행 (저장소 루트에서):
  python tools/check_licenses.py                    검사 + THIRD_PARTY_NOTICES 갱신
  python tools/check_licenses.py --check-only       검사만 (파일을 쓰지 않음)
  python tools/check_licenses.py --metadata-json F  cargo 대신 F 의 메타데이터로 (음성 대조군용)
종료 코드: 0 = 통과, 1 = 금지·미표기 라이선스 있음, 2 = 실행 오류(cargo 없음·JSON 오류 등)

Python 표준 라이브러리만 쓴다. 출력·파일은 UTF-8.
"""

import argparse
import hashlib
import json
import os
import pathlib
import re
import subprocess
import sys

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGET = "x86_64-pc-windows-msvc"
FORBIDDEN = re.compile(r"^(A?GPL|LGPL|SSPL|EUPL|CC-BY(-NC)?-SA)\b", re.IGNORECASE)
LICENSE_FILE = re.compile(r"^(licen[cs]e|copying|notice|unlicense)", re.IGNORECASE)

# 크레이트가 함께 넣어 배포본에 들어가는 비 Rust 구성요소 (사람이 확인해 적는 목록)
BUNDLED_NOTES = {
    "libsqlite3-sys": (
        "The SQLite source is built together (bundled). SQLite itself is in the public domain."
        " / SQLite 소스를 함께 빌드한다(bundled). SQLite 자체는 공개 도메인(public domain)이다."
    ),
    "webview2-com-sys": (
        "WebView2LoaderStatic.lib from the Microsoft WebView2 SDK is linked statically. That part follows the Microsoft WebView2 SDK license"
        " (the license text has not been compared with the original yet)."
        " / Microsoft WebView2 SDK 의 WebView2LoaderStatic.lib 를 정적 링크한다. 이 부분은 "
        "Microsoft WebView2 SDK 라이선스를 따른다 (라이선스 원문은 아직 원본과 대조하지 않았다)."
    ),
}


class ToolError(Exception):
    pass


# ---------- SPDX 식 해석 ----------

def tokenize(expr):
    expr = expr.replace("/", " OR ")  # 옛 표기 "MIT/Apache-2.0"
    return re.findall(r"\(|\)|[^\s()]+", expr)


def parse_expr(tokens):
    """재귀 하강. 반환: 트리 ('or'|'and', [..]) / ('with', id, exc) / ('id', name)."""
    pos = 0

    def peek():
        return tokens[pos] if pos < len(tokens) else None

    def take():
        nonlocal pos
        tok = peek()
        if tok is None:
            raise ValueError("식이 중간에 끝남")
        pos += 1
        return tok

    def atom():
        tok = take()
        if tok == "(":
            node = or_expr()
            if take() != ")":
                raise ValueError("닫는 괄호 없음")
            return node
        if tok in (")", "AND", "OR", "WITH"):
            raise ValueError(f"자리에 맞지 않는 토큰 {tok}")
        node = ("id", tok)
        if peek() == "WITH":
            take()
            node = ("with", tok, take())
        return node

    def and_expr():
        items = [atom()]
        while peek() == "AND":
            take()
            items.append(atom())
        return items[0] if len(items) == 1 else ("and", items)

    def or_expr():
        items = [and_expr()]
        while peek() == "OR":
            take()
            items.append(and_expr())
        return items[0] if len(items) == 1 else ("or", items)

    tree = or_expr()
    if pos != len(tokens):
        raise ValueError("식 뒤에 남는 토큰")
    return tree


def id_problem(name):
    if FORBIDDEN.match(name):
        return f"금지 계열 {name}"
    if name.startswith("LicenseRef-"):
        return f"표준 아님 {name}"
    return None


def evaluate(tree):
    """반환: 문제 문자열 목록 (비면 허용)."""
    kind = tree[0]
    if kind == "id":
        p = id_problem(tree[1])
        return [p] if p else []
    if kind == "with":
        p = id_problem(tree[1])
        return [p] if p else []
    results = [evaluate(t) for t in tree[1]]
    if kind == "and":
        return [p for r in results for p in r]
    # or: 한 갈래라도 문제가 없으면 허용
    if any(not r for r in results):
        return []
    return [p for r in results for p in r]


def license_problems(pkg):
    lic = pkg.get("license")
    if not lic or not lic.strip():
        if pkg.get("license_file"):
            return ["미표기 (license 없이 license_file 만 있음)"]
        return ["미표기 (license 필드 없음)"]
    try:
        return evaluate(parse_expr(tokenize(lic)))
    except ValueError as e:
        return [f"해석 불가 '{lic}': {e}"]


# ---------- 메타데이터 ----------

def load_metadata(path, platform):
    if path:
        try:
            return json.loads(pathlib.Path(path).read_text(encoding="utf-8"))
        except (OSError, ValueError) as e:
            raise ToolError(f"메타데이터 파일을 읽지 못함: {e}")
    cmd = ["cargo", "metadata", "--format-version", "1", "--locked"]
    if platform:
        cmd += ["--filter-platform", platform]
    try:
        out = subprocess.run(cmd, cwd=REPO_ROOT, capture_output=True, encoding="utf-8",
                             errors="replace", check=False)
    except FileNotFoundError:
        raise ToolError("cargo 를 찾지 못함 - PATH 에 %USERPROFILE%\\.cargo\\bin 을 넣으세요")
    if out.returncode != 0:
        raise ToolError(f"cargo metadata 실패:\n{out.stderr.strip()}")
    try:
        return json.loads(out.stdout)
    except ValueError as e:
        raise ToolError(f"cargo metadata 출력이 JSON 아님: {e}")


def shipped_packages(meta):
    """워크스페이스에서 일반(normal) 간선으로 닿는 패키지 id 집합. 빌드·개발 전용은 뺀다."""
    members = set(meta.get("workspace_members", []))
    nodes = {n["id"]: n for n in (meta.get("resolve") or {}).get("nodes", [])}
    seen, stack = set(), list(members)
    while stack:
        pid = stack.pop()
        if pid in seen:
            continue
        seen.add(pid)
        for dep in nodes.get(pid, {}).get("deps", []):
            kinds = dep.get("dep_kinds") or [{"kind": None}]
            if any(k.get("kind") is None for k in kinds):
                stack.append(dep["pkg"])
    return seen - members


def license_files(pkg):
    manifest = pkg.get("manifest_path")
    if not manifest:
        return []
    folder = pathlib.Path(manifest).parent
    if not folder.is_dir():
        return []
    return sorted(p for p in folder.iterdir() if p.is_file() and LICENSE_FILE.match(p.name))


def copyright_lines(texts):
    found = []
    for text in texts:
        for line in text.splitlines():
            s = line.strip()
            low = s.lower()
            # 줄 머리가 Copyright 또는 © 인 것만 (Apache-2.0 본문 4(c) "(c) You must retain…" 조항 제외)
            if not (low.startswith("copyright") or s.startswith("©")):
                continue
            if "[yyyy]" in low or "copyright owner" in low or "copyright notice" in low:
                continue
            if not re.search(r"\d{4}|©|\(c\)", low):
                continue
            if s not in found:
                found.append(s)
    return found


def build_notices(meta, shipped_ids, build_only_ids):
    pkgs = {p["id"]: p for p in meta.get("packages", [])}
    texts_by_hash = {}
    # 머리말(제목·구분 제목·항목 이름표)은 두 언어로 "English / 한국어" — 앱 문서 화면이 이 글을 언어 구분 없이 한 벌로 보여 주기 때문이다(R13 T-F 14).
    # 라이선스 원문과 저작권 줄은 원문 그대로 둔다(번역하지 않는다).
    lines = [
        "THIRD_PARTY_NOTICES - pcdeck",
        "",
        "This file is generated by tools/check_licenses.py from cargo metadata. Do not edit it by hand.",
        "이 파일은 tools/check_licenses.py 가 cargo metadata 에서 자동으로 만든다. 손으로 고치지 않는다.",
        "It lists the name, version, license, and copyright notice of the third-party components that go into the pcdeck executable or are used to build it.",
        "pcdeck 실행 파일에 들어가거나 빌드에 쓰이는 외부 구성요소의 이름·버전·라이선스·저작권 표시다.",
        "",
        "=" * 72,
        "Included in the release (regular dependencies, including compile-time macro crates)",
        "배포본에 포함 (일반 의존 - 컴파일 시점 매크로 크레이트 포함)",
        "=" * 72,
    ]

    def entry(pkg):
        files = license_files(pkg)
        texts = []
        for f in files:
            try:
                texts.append(f.read_text(encoding="utf-8", errors="replace"))
            except OSError:
                continue
        for t in texts:
            key = hashlib.sha256(t.strip().encode("utf-8")).hexdigest()
            texts_by_hash.setdefault(key, [t.strip(), set()])[1].add(f"{pkg['name']} {pkg['version']}")
        out = ["", f"{pkg['name']} {pkg['version']}", f"  License / 라이선스: {pkg.get('license') or '(not stated / 미표기)'}"]
        if pkg.get("repository"):
            out.append(f"  Repository / 저장소: {pkg['repository']}")
        cr = copyright_lines(texts)
        if cr:
            out += [f"  {c}" for c in cr]
        elif pkg.get("authors"):
            out.append("  Copyright line / 저작권 줄: not in the LICENSE file / LICENSE 파일에 없음 - Cargo.toml authors: " + ", ".join(pkg["authors"]))
        else:
            out.append("  Copyright line / 저작권 줄: none / 없음")
        if not files:
            out.append("  Note / 주의: the crate has no LICENSE file, so the license text could not be attached (check the repository text before release)"
                       " / 크레이트에 LICENSE 파일이 없어 원문을 붙이지 못함 (배포 전 저장소 원문 확인)")
        note = BUNDLED_NOTES.get(pkg["name"])
        if note:
            out.append(f"  Bundled component / 함께 들어가는 구성요소: {note}")
        return out

    def sort_key(pid):
        p = pkgs[pid]
        return (p["name"], p["version"])

    for pid in sorted((i for i in shipped_ids if i in pkgs), key=sort_key):
        lines += entry(pkgs[pid])
    lines += ["", "=" * 72, "Build tools only (not included in the release)", "빌드 도구 전용 (배포본에 들어가지 않음)", "=" * 72]
    for pid in sorted((i for i in build_only_ids if i in pkgs), key=sort_key):
        lines += entry(pkgs[pid])
    lines += ["", "=" * 72, "License texts (identical texts appear once, with the crates they apply to)",
              "라이선스 원문 (같은 내용은 한 번만, 해당 크레이트 목록과 함께)", "=" * 72]
    for key in sorted(texts_by_hash, key=lambda k: sorted(texts_by_hash[k][1])[0]):
        text, owners = texts_by_hash[key]
        lines += ["", "-" * 72, "Applies to / 적용: " + ", ".join(sorted(owners)), "-" * 72, text]
    return "\n".join(lines) + "\n"


def main(argv=None):
    ap = argparse.ArgumentParser(description="의존 트리 라이선스 검사 + THIRD_PARTY_NOTICES 생성")
    ap.add_argument("--metadata-json", help="cargo metadata 대신 쓸 JSON 파일 (음성 대조군)")
    ap.add_argument("--notices-out", default=str(REPO_ROOT / "THIRD_PARTY_NOTICES"))
    ap.add_argument("--check-only", action="store_true", help="검사만 하고 파일을 쓰지 않음")
    args = ap.parse_args(argv)

    try:
        full = load_metadata(args.metadata_json, None)
        target = full if args.metadata_json else load_metadata(None, TARGET)
    except ToolError as e:
        print(f"[오류] {e}", file=sys.stderr)
        return 2

    members = set(full.get("workspace_members", []))
    problems = []
    checked = 0
    for pkg in sorted(full.get("packages", []), key=lambda p: (p["name"], p["version"])):
        if pkg["id"] in members:
            continue
        checked += 1
        for p in license_problems(pkg):
            problems.append(f"{pkg['name']} {pkg['version']} [{pkg.get('license')}] - {p}")

    shipped = shipped_packages(target)
    all_ids = {p["id"] for p in target.get("packages", [])} - members
    build_only = all_ids - shipped
    print(f"검사한 패키지 {checked}개 (모든 플랫폼·빌드 도구 포함), 배포 대상 {len(shipped)}개, 빌드 전용 {len(build_only)}개")

    if problems:
        print(f"[실패] 금지·미표기 라이선스 {len(problems)}건:")
        for p in problems:
            print(f"  - {p}")
    else:
        print("[통과] 금지 계열(GPL·AGPL·LGPL·SSPL·EUPL·CC-BY-SA)·미표기 0건")

    if not args.check_only:
        out = pathlib.Path(args.notices_out)
        out.write_text(build_notices(target, shipped, build_only), encoding="utf-8", newline="\n")
        print(f"THIRD_PARTY_NOTICES 갱신: {os.path.relpath(out, REPO_ROOT) if out.is_relative_to(REPO_ROOT) else out}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
