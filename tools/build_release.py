"""누출 없는 release 빌드 - 배포물은 이 도구로만 만든다 (SPEC-R6 §3, 조각 S1).

  python -I -X utf8 tools/build_release.py [--setup] [--keep-values]

순서:
  0. 소스 검사: tools/check_ui_comments.py - ui/ 가 주석째 exe 에 들어가므로(include_bytes!) 개발자 경로·이름이
     있으면 실패(M-8). 기능 스위치 거부(M-7): `--features`·`--all-features`·`--no-default-features`·`-F` 인자,
     `CARGO_FEATURE_*` 환경 변수, 기존 rustc 플래그의 `feature=` cfg 가 있으면 시작하지 않는다.
  1. CARGO_HOME(없으면 <사용자 폴더>/.cargo)·저장소 루트·`rustc --print sysroot` 를 **실행 때** 구해
     `--remap-path-prefix=<경로>=<일반 이름>` 3개를 만들고 기존 플래그 뒤에 덧붙인다.
     rustc 는 여러 규칙이 맞으면 마지막 것을 쓰므로(rustc book "Remap source paths") 한 경로가 다른 경로의
     접두사이면 더 구체적인 쪽이 뒤에 오게 정렬한다(겹치지 않으면 CARGO_HOME·저장소·sysroot 순서 그대로).
     전달은 RUSTFLAGS 가 아니라 **CARGO_ENCODED_RUSTFLAGS**(0x1f 구분)다 - RUSTFLAGS 는 공백으로 쪼개져서
     사용자 이름에 공백이 든 경로가 깨진다(Cargo 문서 "split by whitespace"). 효과는 같다: 같은 플래그가
     모든 rustc 호출에 간다. 기존 RUSTFLAGS(또는 기존 CARGO_ENCODED_RUSTFLAGS)는 읽어서 앞에 둔다.
  2. `cargo build --release -j 2 -p pcdeck -p pcdeck-hook` (저장소 기본 target/ 하나).
     플래그가 바뀌면 cargo 가 전부 다시 빌드한다 - 정상이다(첫 실행은 느리다).
  3. `cargo tree -e features,no-dev` 로 두 패키지(와 pcdeck-core)에 켜진 기능을 읽어 시험 기능(`test-*`·`fake-judge`)
     이 0 인지 확인(M-7). 있으면 실패.
  4. tools/leak_values.py 로 이 PC 고유 값 목록을 임시 폴더에 만든다.
  5. tools/check_leak.py --values-file <그 파일> <산출물들>. 발견이면 실패.
  6. tools/check_pe_pdb.py - PE 디버그 디렉터리의 PDB 경로가 파일 이름뿐인지(M-8). 폴더가 있으면 실패.
  7. 통과하면 target/release/RELEASE-SHA256.txt (sha256sum 형식). 실패면 쓰지 않고, 이전 실행의 것도 지운다.
  값 파일은 성공·실패와 관계없이 마지막에 지운다(--keep-values 면 남김).

`--setup` (S5 — SPEC-R6 §3-7·§2.6): 2 와 3 사이에 설치기를 같은 remap 플래그로 따로 빌드한다 —
  `cargo build --release -j 2 -p pcdeck-setup` 에 방금 만든 `pcdeck.exe`·`pcdeck-hook.exe` 의 경로·SHA-256 을 환경 변수
  (`PCDECK_SETUP_{APP,HOOK}_{EXE,SHA256}`)로 넘긴다(설치기 build.rs 가 `include_bytes!` 하고 해시를 다시 대조).
  그 뒤 3(기능 검사 — 설치기 패키지 포함)·4·5(누출 검사 — 설치기 포함)·6(PDB — 설치기 포함)에 더해:
  - 시험 표식 바이너리 검사(M-7): `test-root`·`/test-reg`·`PCDECK_SETUP_NO_PAYLOAD` 가 산출물 셋 어디에도 없어야 한다
    (설치기 안에 든 앱도 설치기 바이트에 들어 있으므로 함께 본다). S4 의 시험 공개 키 65바이트는 S4 가 이 목록에 더한다.
  - 설치기가 방금 빌드한 앱·훅 바이트를 그대로 담았는지(담긴 파일 없는 개발 빌드가 섞이지 않게).
  - 설치기 PE 검사(SPEC §2.6): 로드 구성의 DependentLoadFlags = 0x800, 매니페스트 자원에 `requestedExecutionLevel`
    `level="asInvoker"`, 가져오기 DLL 목록 = SETUP_IMPORTS(허용 목록, 대소문자 무시)와 정확히 같음.
  RELEASE-SHA256.txt 에 설치기를 더한다.

경로 값은 출력하지 않는다("경로 3개 바꿈" 만). 일반 `cargo build --release` 는 개발용으로 그대로 둔다.

종료 코드: 0 = 통과 · 1 = 누출·시험 기능·시험 표식·소스 검사·설치기 PE 검사 발견 · 2 = 도구·사용 오류(기능 스위치 거부,
값 파일 생성·검사기 오류 포함) · 3 = 빌드 실패
"""

import argparse
import datetime
import hashlib
import os
import pathlib
import re
import struct
import subprocess
import sys
import tempfile

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
TOOLS = pathlib.Path(__file__).resolve().parent
ARTIFACTS = ("pcdeck.exe", "pcdeck-hook.exe")
PACKAGES = ("pcdeck", "pcdeck-hook")
CARGO_ARGS = ["cargo", "build", "--release", "-j", "2", "-p", "pcdeck", "-p", "pcdeck-hook"]
# ---- --setup (S5) ----
SETUP_EXE = "pcdeck-setup.exe"
SETUP_PACKAGE = "pcdeck-setup"
SETUP_CARGO_ARGS = ["cargo", "build", "--release", "-j", "2", "-p", SETUP_PACKAGE]
# 설치기 build.rs 가 읽는 환경 변수(이름 = 담을 파일). 값(경로·해시)은 출력하지 않는다.
SETUP_PAYLOAD_ENV = (("PCDECK_SETUP_APP_EXE", "PCDECK_SETUP_APP_SHA256", "pcdeck.exe"),
                     ("PCDECK_SETUP_HOOK_EXE", "PCDECK_SETUP_HOOK_SHA256", "pcdeck-hook.exe"))
# 시험 표식(M-7) — 배포 산출물 어디에도 없어야 한다. 설치기 시험 기능 test-root 의 명령줄 문자열과 담긴 파일 없는 개발 빌드 표식.
# S4 의 시험 공개 키 65바이트 원문은 S4 가 여기에 더한다(SPEC-R6 §3-4).
# R9-T1b: 코어 시험 기능 `test-winset`(Windows 설정 엔진 가짜 뒷단) 빌드 표식 — crates/pcdeck-core/src/winset/mod.rs
# `TEST_WINSET_BUILD_MARKER`(기능 문지기 안, 늘 링크되는 settings/defs.rs 의 update_check_enabled 검사 함수에서 참조).
# R9-T5: 코어 시험 기능 `test-real-hkcu`(실측 실행 파일 examples/winset_roundtrip 전용 — 실제 HKCU 를 바꾼다) 빌드 표식 —
# 같은 파일의 `TEST_REAL_HKCU_BUILD_MARKER`(같은 방식: 기능 문지기 안, settings/defs.rs 같은 자리에서 참조).
TEST_MARKERS = (b"test-root", b"/test-reg", b"PCDECK_SETUP_NO_PAYLOAD", b"PCDECK_TEST_WINSET_BUILD", b"PCDECK_TEST_REAL_HKCU_BUILD")
# 설치기 가져오기 DLL 허용 목록(SPEC-R6 §2.6 — 다르면 실패). S5 실측(2026-11-20, rustc 1.95.0 release 빌드)으로 고정.
# 새 DLL 이 생기면 카나리 DLL 시험(tests/r6/s5_setup.py)을 다시 돌린 뒤 이 목록과 S5-RESULT 를 함께 고친다.
SETUP_IMPORTS = frozenset({
    "kernel32.dll", "user32.dll", "gdi32.dll", "advapi32.dll", "shell32.dll", "ole32.dll", "oleaut32.dll", "combase.dll",
    "ntdll.dll", "bcryptprimitives.dll", "api-ms-win-core-synch-l1-2-0.dll",
    # C 런타임 정적 링크(2026-11-20 CTO 결정) 뒤로 vcruntime140.dll·api-ms-win-crt-*.dll 6개는 가져오지 않는다(CTO 실측).
})
LOAD_LIBRARY_SEARCH_SYSTEM32 = 0x800
SEPARATOR = "\x1f"  # CARGO_ENCODED_RUSTFLAGS 구분자(ASCII Unit Separator)
STATIC_CRT_FLAG = "-Ctarget-feature=+crt-static"
# 배포물이 가져오면 안 되는 DLL(Windows 기본 구성이 아님 — VC++ 재배포 패키지). 대소문자 무시로 가져오기 이름에서 찾는다.
FORBIDDEN_IMPORTS = [b"vcruntime140", b"msvcp140", b"ucrtbased", b"vcruntime140d"]


def forbidden_imports(data):
    """실행 파일 바이트에서 금지 DLL 이름(가져오기 표의 ASCII 이름)을 찾아 돌려준다."""
    low = data.lower()
    return [name.decode() for name in FORBIDDEN_IMPORTS if name + b".dll" in low]
FEATURE_SWITCH_ARGS = ("--features", "--all-features", "--no-default-features", "-F")
FEATURE_NAME_RE = re.compile(r'feature "([^"]+)"')
TEST_FEATURE_RE = re.compile(r"^(test[-_].*|fake[-_]judge)$")


class ToolError(Exception):
    pass


def cargo_home_path(env):
    """CARGO_HOME 이 있으면 그것, 없으면 <사용자 폴더>/.cargo."""
    configured = env.get("CARGO_HOME")
    return os.path.normpath(configured) if configured else str(pathlib.Path.home() / ".cargo")


def remap_flags(cargo_home, repo_root, sysroot):
    """--remap-path-prefix 3개. 값은 호출자가 로그에 찍지 않는다.

    rustc 는 여러 규칙이 맞으면 마지막으로 맞은 것을 쓴다. 그래서 어떤 경로가 다른 경로의 텍스트 접두사이면
    그 접두사(더 일반적인 쪽)를 앞에 둔다. 겹치지 않으면 입력 순서 그대로다.
    """
    entries = [(cargo_home, "cargo"), (repo_root, "pcdeck"), (sysroot, "rust")]
    ordered = []
    for path, name in entries:
        index = next((i for i, (other, _n) in enumerate(ordered) if other.lower().startswith(path.lower())), len(ordered))
        ordered.insert(index, (path, name))
    return [f"--remap-path-prefix={path}={name}" for path, name in ordered]


def existing_flags(env):
    """환경에 이미 있는 rustc 플래그 목록 - 인코딩 변수가 우선(Cargo 와 같은 규칙)."""
    encoded = env.get("CARGO_ENCODED_RUSTFLAGS")
    if encoded:
        return [f for f in encoded.split(SEPARATOR) if f]
    return env.get("RUSTFLAGS", "").split()


def build_env(base_env, flags):
    """cargo 에 넘길 환경. 기존 플래그 뒤에 flags 를 덧붙이고 CARGO_ENCODED_RUSTFLAGS 로 전달."""
    env = dict(base_env)
    merged = existing_flags(base_env) + list(flags)
    env.pop("RUSTFLAGS", None)
    env["CARGO_ENCODED_RUSTFLAGS"] = SEPARATOR.join(merged)
    return env


def feature_switch_reasons(extra_args, env):
    """기능을 켜려는 시도의 이유 목록(이름만 - 값은 담지 않는다). 비어 있으면 통과."""
    reasons = []
    for arg in extra_args:
        head = arg.split("=", 1)[0]
        if head in FEATURE_SWITCH_ARGS or (head.startswith("-F") and not head.startswith("--")):
            reasons.append(f"인자 {head}")
    for key in sorted(env):
        if key.upper().startswith("CARGO_FEATURE_"):
            reasons.append(f"환경 변수 {key}")
    if any(re.search(r"(^|[=\s])feature\s*=", flag) for flag in existing_flags(env)):
        reasons.append("기존 rustc 플래그의 feature= cfg")
    return reasons


def enabled_test_features(tree_text):
    """`cargo tree -e features` 출력에서 시험 기능 이름(중복 제거, 정렬)."""
    names = set(FEATURE_NAME_RE.findall(tree_text))
    return sorted(n for n in names if TEST_FEATURE_RE.match(n))


def tree_commands(setup=False):
    """켜진 기능을 보는 cargo tree 호출들. 작업 공간 크레이트(pcdeck-core·자기 자신)의 기능은 거꾸로 보는 쪽에만 나온다.
    설치기(--setup)는 pcdeck-core 에 기대지 않으므로 자기 자신만 거꾸로 본다."""
    base = ["cargo", "tree", "--offline", "-e", "features,no-dev"]
    commands = []
    for package in PACKAGES:
        commands.append(base + ["-p", package])
        for target in dict.fromkeys(["pcdeck-core", package]):
            commands.append(base + ["-p", package, "-i", target])
    if setup:
        commands.append(base + ["-p", SETUP_PACKAGE])
        commands.append(base + ["-p", SETUP_PACKAGE, "-i", SETUP_PACKAGE])
    return commands


def check_features(run, env, cwd, setup=False):
    """반환: (시험 기능 이름 목록, 호출 실패 수). 실패가 있으면 검사하지 못한 것이다."""
    found, failures = set(), 0
    for cmd in tree_commands(setup):
        proc = run(cmd, capture_output=True, text=True, encoding="utf-8", env=env, cwd=cwd)
        if proc.returncode != 0:
            failures += 1
            continue
        found.update(enabled_test_features(proc.stdout or ""))
    return sorted(found), failures


def sha256_file(path):
    digest = hashlib.sha256()
    with open(path, "rb") as fh:
        for block in iter(lambda: fh.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def write_sha_list(release_dir, names=ARTIFACTS):
    """sha256sum 형식(`<해시>  <이름>`)으로 산출물 목록."""
    lines = [f"{sha256_file(release_dir / name)}  {name}" for name in names]
    (release_dir / "RELEASE-SHA256.txt").write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    return len(lines)


# ---------------------------------------------------------------- --setup (S5)

def setup_env(env, release_dir):
    """설치기 빌드 환경 = remap 플래그가 든 env + 담을 앱 파일 두 개의 경로·SHA-256."""
    out = dict(env)
    for path_var, hash_var, name in SETUP_PAYLOAD_ENV:
        p = release_dir / name
        out[path_var] = str(p.resolve())
        out[hash_var] = sha256_file(p)
    return out


TEST_KEYS_RS = pathlib.Path(__file__).resolve().parent.parent / "crates" / "pcdeck-core" / "src" / "update" / "keys.rs"


def test_key_markers(keys_rs=TEST_KEYS_RS):
    """S4 시험 공개 키 65바이트 원문 + 시험 키 빌드 표식(SPEC-R6 §3-4 `[M-7]`). 키 정의를 못 찾으면 ToolError(검사 못 함 ≠ 통과)."""
    import re as _re
    src = pathlib.Path(keys_rs).read_text(encoding="utf-8")
    m = _re.search(r"TEST_PUBLIC_KEY:\s*PublicKey\s*=\s*\[(.*?)\];", src, _re.S)
    if not m:
        raise ToolError("시험 공개 키 정의를 찾지 못함 - 바이너리 검사를 할 수 없습니다")
    key = bytes(int(h, 16) for h in _re.findall(r"0x([0-9a-fA-F]{2})", m.group(1)))
    if len(key) != 65:
        raise ToolError(f"시험 공개 키 길이 {len(key)} != 65")
    return (key, b"PCDECK_TEST_KEYS_BUILD")


def marker_hits(paths, markers=TEST_MARKERS):
    """[(파일 이름, 표식)] — 표식 원문 바이트가 들어 있는 산출물."""
    hits = []
    for p in paths:
        data = pathlib.Path(p).read_bytes()
        hits.extend((pathlib.Path(p).name, m.decode("ascii")) for m in markers if m in data)
    return hits


class PeError(Exception):
    pass


def _pe_layout(data):
    """(선택 헤더 오프셋, 섹션 목록[(va, vsize, raw_ptr, raw_size)]) — PE32+ 만."""
    if data[:2] != b"MZ" or len(data) < 0x40:
        raise PeError("PE 아님")
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe:pe + 4] != b"PE\0\0":
        raise PeError("PE 서명 없음")
    nsec, = struct.unpack_from("<H", data, pe + 6)
    opt_size, = struct.unpack_from("<H", data, pe + 20)
    opt = pe + 24
    if struct.unpack_from("<H", data, opt)[0] != 0x20B:
        raise PeError("PE32+ 아님")
    secs = []
    off = opt + opt_size
    for _ in range(nsec):
        vsize, va, rsize, rptr = struct.unpack_from("<IIII", data, off + 8)
        secs.append((va, vsize, rptr, rsize))
        off += 40
    return opt, secs


def _rva(secs, rva):
    for va, vs, rp, rs in secs:
        if va <= rva < va + max(vs, rs):
            return rp + rva - va
    raise PeError(f"RVA 0x{rva:x} 가 섹션 밖")


def _cstr(data, off):
    end = data.index(b"\0", off)
    return data[off:end].decode("ascii")


def _data_dir(data, opt, index):
    return struct.unpack_from("<II", data, opt + 112 + index * 8)


def pe_imports(data):
    """가져오기 DLL 이름(소문자, 정적 + 지연)."""
    opt, secs = _pe_layout(data)
    names = []
    rva, _size = _data_dir(data, opt, 1)
    if rva:
        off = _rva(secs, rva)
        while True:
            name = struct.unpack_from("<IIIII", data, off)[3]
            if name == 0:
                break
            names.append(_cstr(data, _rva(secs, name)).lower())
            off += 20
    rva, _size = _data_dir(data, opt, 13)
    if rva:
        off = _rva(secs, rva)
        while True:
            name = struct.unpack_from("<II", data, off)[1]
            if name == 0:
                break
            names.append(_cstr(data, _rva(secs, name)).lower())
            off += 32
    return names


def pe_dependent_load_flags(data):
    """로드 구성 디렉터리(IMAGE_LOAD_CONFIG_DIRECTORY64)의 DependentLoadFlags(오프셋 78). 없으면 None."""
    opt, secs = _pe_layout(data)
    rva, _size = _data_dir(data, opt, 10)
    if not rva:
        return None
    off = _rva(secs, rva)
    size, = struct.unpack_from("<I", data, off)
    return struct.unpack_from("<H", data, off + 78)[0] if size >= 80 else None


def pe_manifests(data):
    """RT_MANIFEST(24) 자원 내용들(바이트)."""
    opt, secs = _pe_layout(data)
    rva, _size = _data_dir(data, opt, 2)
    if not rva:
        return []
    base = _rva(secs, rva)

    def entries(off):
        named, ids = struct.unpack_from("<HH", data, off + 12)
        for i in range(named + ids):
            yield struct.unpack_from("<II", data, off + 16 + i * 8)

    out = []
    for type_id, sub in entries(base):
        if type_id != 24 or not sub & 0x80000000:
            continue
        for _name, sub2 in entries(base + (sub & 0x7FFFFFFF)):
            for _lang, leaf in entries(base + (sub2 & 0x7FFFFFFF)):
                drva, dsize = struct.unpack_from("<II", data, base + (leaf & 0x7FFFFFFF))
                start = _rva(secs, drva)
                out.append(data[start:start + dsize])
    return out


def check_setup_pe(path):
    """설치기 PE 검사(SPEC-R6 §2.6). 반환 = 문제 목록(빈 목록 = 통과). PE 를 못 읽으면 PeError."""
    data = pathlib.Path(path).read_bytes()
    problems = []
    flags = pe_dependent_load_flags(data)
    if flags != LOAD_LIBRARY_SEARCH_SYSTEM32:
        problems.append("DependentLoadFlags 가 0x800 이 아님" + ("(로드 구성 없음)" if flags is None else f"(0x{flags:x})"))
    manifests = pe_manifests(data)
    if not any(re.search(rb"requestedExecutionLevel[^>]*level=[\"']asInvoker[\"']", m) for m in manifests):
        problems.append("매니페스트에 requestedExecutionLevel asInvoker 없음")
    imports = set(pe_imports(data))
    if imports != SETUP_IMPORTS:
        extra = sorted(imports - SETUP_IMPORTS)
        missing = sorted(SETUP_IMPORTS - imports)
        problems.append(f"가져오기 DLL 이 허용 목록과 다름(더 있음 {extra}, 없음 {missing})")
    return problems


def build_setup(run, env, repo_root, release_dir):
    """설치기 빌드. 반환 = 종료 코드(0 = 빌드됨)."""
    print("cargo build --release -j 2 -p pcdeck-setup (앱 파일 2개를 담는다 — 경로·해시는 환경 변수, 출력하지 않음)")
    if run(SETUP_CARGO_ARGS, env=setup_env(env, release_dir), cwd=str(repo_root)).returncode != 0:
        print("[실패] 설치기 cargo 빌드 실패", file=sys.stderr)
        return 3
    if not (release_dir / SETUP_EXE).is_file():
        print(f"[오류] 산출물이 없음: {SETUP_EXE}", file=sys.stderr)
        return 2
    return 0


def check_markers(targets):
    """시험 표식·시험 공개 키 65바이트가 산출물에 없는지. `--setup` 여부와 상관없이 산출물 전부(앱·훅·있으면 설치기)를 검사한다
    (R6 S8-FIX2, 보안 검토 발견 7 — 설치기를 안 만드는 빌드에서도 앱·훅에 시험 키가 새지 않는지 본다). 반환 = 종료 코드."""
    hits = marker_hits(targets)
    try:
        key_markers = test_key_markers()
    except (ToolError, OSError) as exc:
        print(f"[오류] {exc}", file=sys.stderr)
        return 2
    for p in targets:
        data = pathlib.Path(p).read_bytes()
        hits.extend((pathlib.Path(p).name, "시험 공개 키" if m is key_markers[0] else m.decode("ascii"))
                    for m in key_markers if m in data)
    if hits:
        print(f"[실패] 시험 표식 {len(hits)}건: " + ", ".join(f"{n}:{m}" for n, m in hits), file=sys.stderr)
        return 1
    print(f"시험 표식 0 ({len(TEST_MARKERS) + len(key_markers)}종 × 산출물 {len(targets)}개 — 시험 공개 키 65바이트 포함)")
    return 0


def check_setup(release_dir, targets=None, pe_check=None):
    """담긴 앱 바이트·설치기 PE(`--setup` 일 때만). 시험 표식은 [`check_markers`] 가 따로 본다. 반환 = 종료 코드."""
    setup_bytes = (release_dir / SETUP_EXE).read_bytes()
    missing = [n for n in ARTIFACTS if (release_dir / n).read_bytes() not in setup_bytes]
    if missing:
        print(f"[실패] 설치기에 방금 빌드한 앱 파일이 그대로 들어 있지 않음: {', '.join(missing)}", file=sys.stderr)
        return 1
    try:
        problems = (pe_check or check_setup_pe)(release_dir / SETUP_EXE)
    except (PeError, struct.error, ValueError) as exc:
        print(f"[오류] 설치기 PE 를 읽지 못함: {exc} - 검사하지 못했으므로 통과가 아닙니다", file=sys.stderr)
        return 2
    if problems:
        for p in problems:
            print(f"[실패] 설치기 PE: {p}", file=sys.stderr)
        return 1
    print("설치기 PE: DependentLoadFlags 0x800 · asInvoker 매니페스트 · 가져오기 DLL 허용 목록과 같음")
    return 0


def values_file_path(temp_dir, now=None):
    now = now or datetime.datetime.now()
    return pathlib.Path(temp_dir) / f"pcdeck-leakvals-{now:%Y%m%d-%H%M%S}.txt"


def python_cmd(script, *args):
    return [sys.executable, "-I", "-X", "utf8", str(TOOLS / script), *args]


def get_sysroot(run, env):
    proc = run(["rustc", "--print", "sysroot"], capture_output=True, text=True, encoding="utf-8", env=env, cwd=str(REPO_ROOT))
    value = (proc.stdout or "").strip()
    if proc.returncode != 0 or not value:
        raise ToolError("rustc --print sysroot 실패")
    return os.path.normpath(value)


def main(argv=None, *, run=subprocess.run, base_env=None, release_dir=None, temp_dir=None, repo_root=None, pe_check=None):
    ap = argparse.ArgumentParser(description="누출 없는 release 빌드 (--remap-path-prefix + 누출 검사)")
    ap.add_argument("--setup", action="store_true", help="pcdeck-setup 설치기도 빌드(앱 파일을 담음) + 시험 표식·설치기 PE 검사")
    ap.add_argument("--keep-values", action="store_true", help="검사 뒤 고유 값 파일을 지우지 않는다")
    args, extra = ap.parse_known_args(argv)

    base_env = dict(os.environ if base_env is None else base_env)
    reasons = feature_switch_reasons(extra, base_env)
    if reasons:
        print(f"[거부] 배포 빌드는 기능을 켤 수 없다(-p pcdeck -p pcdeck-hook 기본 기능만): {', '.join(reasons)}", file=sys.stderr)
        return 2
    if extra:
        print(f"[사용 오류] 알 수 없는 인자 {len(extra)}개", file=sys.stderr)
        return 2

    repo_root = pathlib.Path(repo_root or REPO_ROOT)
    release_dir = pathlib.Path(release_dir or repo_root / "target" / "release")
    temp_dir = pathlib.Path(temp_dir or tempfile.gettempdir())

    if base_env.get("CARGO_TARGET_DIR"):
        print("[오류] CARGO_TARGET_DIR 가 설정돼 있습니다 - 저장소 기본 target/ 하나만 쓴다(R-018)", file=sys.stderr)
        return 2

    ui_check = run(python_cmd("check_ui_comments.py", str(repo_root / "ui"))).returncode
    if ui_check != 0:
        print("[실패] ui/ 에 개발자 환경 문자열이 있거나 검사하지 못했습니다 - 빌드하지 않음", file=sys.stderr)
        return 1 if ui_check == 1 else 2

    try:
        flags = remap_flags(cargo_home_path(base_env), os.path.normpath(str(repo_root)), get_sysroot(run, base_env))
    except ToolError as exc:
        print(f"[오류] {exc}", file=sys.stderr)
        return 2
    # C 런타임 정적 링크(CTO 결정 2026-11-20 [위임], S5-RESULT §6-1): 기본 MSVC 빌드는 VCRUNTIME140.dll 을 요구하는데
    # 이 DLL 은 Windows 기본 구성이 아니라 VC++ 재배포 패키지가 없는 친구 PC 에서 설치기부터 실행되지 않는다.
    env = build_env(base_env, flags + [STATIC_CRT_FLAG])
    print(f"경로 {len(flags)}개 바꿈 (--remap-path-prefix) + C 런타임 정적 링크")

    sha_file = release_dir / "RELEASE-SHA256.txt"
    sha_file.unlink(missing_ok=True)  # 재생성물 - 이전 실행의 통과 기록이 이번 실패 뒤에 남지 않게

    print("cargo build --release -j 2 -p pcdeck -p pcdeck-hook (플래그가 바뀌면 전체 재빌드 - 정상)")
    if run(CARGO_ARGS, env=env, cwd=str(repo_root)).returncode != 0:
        print("[실패] cargo 빌드 실패", file=sys.stderr)
        return 3
    targets = [release_dir / name for name in ARTIFACTS]
    missing = [t.name for t in targets if not t.is_file()]
    if missing:
        print(f"[오류] 산출물이 없음: {', '.join(missing)}", file=sys.stderr)
        return 2
    names = ARTIFACTS
    if args.setup:
        rc = build_setup(run, env, repo_root, release_dir)
        if rc != 0:
            return rc
        names = ARTIFACTS + (SETUP_EXE,)
        targets = [release_dir / name for name in names]

    test_features, tree_failures = check_features(run, base_env, str(repo_root), setup=args.setup)
    if test_features:
        print(f"[실패] 켜진 시험 기능 {len(test_features)}개: {', '.join(test_features)} - RELEASE-SHA256.txt 를 쓰지 않았습니다", file=sys.stderr)
        return 1
    if tree_failures:
        print(f"[오류] cargo tree {tree_failures}회 실패 - 기능 검사를 하지 못했으므로 통과가 아닙니다", file=sys.stderr)
        return 2
    print("켜진 시험 기능 0")

    values_file = values_file_path(temp_dir)
    try:
        if run(python_cmd("leak_values.py", str(values_file))).returncode != 0:
            print("[오류] 고유 값 목록을 만들지 못했습니다 - 검사하지 못했으므로 통과가 아닙니다", file=sys.stderr)
            return 2
        check = run(python_cmd("check_leak.py", "--values-file", str(values_file), *map(str, targets)))
        if check.returncode == 1:
            print("[실패] 누출 발견 - RELEASE-SHA256.txt 를 쓰지 않았습니다", file=sys.stderr)
            return 1
        if check.returncode != 0:
            print("[오류] 누출 검사기 오류 - 검사하지 못했으므로 통과가 아닙니다", file=sys.stderr)
            return 2
    finally:
        if args.keep_values:
            print(f"값 파일을 남김: 임시 폴더의 {values_file.name}")
        else:
            values_file.unlink(missing_ok=True)

    pdb = run(python_cmd("check_pe_pdb.py", *map(str, targets))).returncode
    if pdb == 1:
        print("[실패] PE 디버그 디렉터리의 PDB 경로에 폴더가 있음 - 링크 인자 /PDBALTPATH:%_PDB% 로 막을 것", file=sys.stderr)
        return 1
    if pdb != 0:
        print("[오류] PDB 경로 검사기 오류 - 검사하지 못했으므로 통과가 아닙니다", file=sys.stderr)
        return 2

    rc = check_markers(targets)  # --setup 과 무관 - 산출물 전부
    if rc != 0:
        print("RELEASE-SHA256.txt 를 쓰지 않았습니다", file=sys.stderr)
        return rc
    if args.setup:
        rc = check_setup(release_dir, targets, pe_check)
        if rc != 0:
            print("RELEASE-SHA256.txt 를 쓰지 않았습니다", file=sys.stderr)
            return rc

    # VC++ 재배포 패키지 DLL 을 가져오지 않는지(정적 C 런타임 확인 — 친구 PC 에 그 패키지가 없을 수 있다)
    bad = {n: forbidden_imports((release_dir / n).read_bytes()) for n in names if (release_dir / n).suffix == ".exe"}
    bad = {n: v for n, v in bad.items() if v}
    if bad:
        print(f"[실패] VC++ 재배포 DLL 을 가져옴: {bad} - C 런타임 정적 링크가 적용되지 않았습니다", file=sys.stderr)
        return 1
    print("VC++ 재배포 DLL 가져오기 0 (C 런타임 정적)")

    count = write_sha_list(release_dir, names)
    print(f"통과 - 누출 0, RELEASE-SHA256.txt 에 {count}개 기록")
    return 0


if __name__ == "__main__":
    # 줄 단위 버퍼 - 자식 프로세스(cargo·검사기) 출력과 이 도구의 출력 순서가 뒤섞이지 않게
    sys.stdout.reconfigure(encoding="utf-8", errors="replace", line_buffering=True)
    sys.stderr.reconfigure(encoding="utf-8", errors="replace", line_buffering=True)
    sys.exit(main())
