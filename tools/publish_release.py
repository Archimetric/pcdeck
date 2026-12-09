"""릴리스 묶음 만들기 (R6 S7, SPEC-R6 §4.1·§4.2·§8) - **업로드하지 않는다**.

  python -I -X utf8 tools/publish_release.py --version x.y.z --notes <변경 내용 UTF-8 파일> --key <현재 키 파일>
                                           --pub-current <현재 .pub 또는 16진> --pub-next <다음 .pub 또는 16진>
                                           [--min-os-build N] [--rotation]

순서:
  1. 입력 확인: 버전 모양, `Cargo.toml` [workspace.package] version = --version, 배포처 상수(crates/pcdeck-core/src/update/source.rs
     의 OWNER·REPO - 이 파일이 배포처의 유일한 SSOT)가 비어 있지 않음, 변경 내용·키 파일이 있음.
  2. `tools/build_release.py --setup` (누출 0·시험 기능 0·설치기 PE 검사 - 통과 필수). 빌드 뒤 `target/release/pcdeck-setup.exe` 의
     SHA-256 이 그 도구가 쓴 RELEASE-SHA256.txt 의 줄과 같은지 확인.
  3. 서명 도구를 **기본 기능으로** 빌드(`cargo build -j 1 -p pcdeck-release`) - 시험 기능(test-pass) 흔적이 실행 파일 바이트에 없고
     `build-info` 가 `test-pass: off` 인지 확인(시험 빌드는 암호를 환경 변수에서 받으므로 실제 키에 쓰지 않는다).
  4. 저장소 밖 묶음 폴더 %TEMP%/pcdeck-release-<버전>-<시각>/ (새로 만듦) 에 pcdeck-setup.exe 복사.
  5. `pcdeck-release sign` (URL = https://github.com/<OWNER>/<REPO>/releases/download/v<버전>/pcdeck-setup.exe) - 암호는 서명 도구가
     콘솔에서 직접 받는다(이 스크립트는 암호를 보지 않는다). 서명 도구가 자기 검증까지 한다. 이어서 `pcdeck-release verify` 로 한 번 더.
  6. SHA256SUMS.txt (sha256sum 형식, 자산 2개) · RELEASE-NOTES.md.
  7. 게시 명령을 **화면에 출력만** 한다(실행하지 않음 - 소유자 확인 뒤 CTO 가 실행). 자산 이름 고정: pcdeck-setup.exe, update.json.
     GitHub 권고대로 초안(draft)으로 만들고 자산을 붙인 뒤 게시한다 - 변경 불가 릴리스는 게시 순간부터 자산이 잠긴다.

종료 코드: 0 = 묶음 완성 · 1 = 검사 실패(빌드 검사·시험 빌드 흔적·서명/검증 거부) · 2 = 사용 오류 · 3 = 빌드 실패
이 스크립트는 네트워크를 쓰지 않는다. `gh` 를 실행하지 않는다. Python 표준 라이브러리만.
"""

import argparse
import datetime
import hashlib
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
TOOLS = pathlib.Path(__file__).resolve().parent
SOURCE_RS = pathlib.Path("crates/pcdeck-core/src/update/source.rs")
SETUP_ASSET = "pcdeck-setup.exe"
LIST_ASSET = "update.json"
TEST_MARKER = b"PCDECK_RELEASE_TEST_PASS_BUILD"
# 앱이 받아들이는 가장 낮은 OS 빌드의 기본값 - 명세에 값이 없어 S7 이 제안(Windows 10 22H2 = 19045). S7-RESULT §6 제안 3.
DEFAULT_MIN_OS_BUILD = "19045"
VERSION_RE = re.compile(r"^(0|[1-9][0-9]{0,3})(\.(0|[1-9][0-9]{0,3})){2}$")


class Stop(Exception):
    def __init__(self, code, message):
        super().__init__(message)
        self.code = code


def sha256_file(path):
    digest = hashlib.sha256()
    with open(path, "rb") as fh:
        for block in iter(lambda: fh.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def workspace_version(repo_root):
    """Cargo.toml 의 [workspace.package] version."""
    text = (repo_root / "Cargo.toml").read_text(encoding="utf-8")
    m = re.search(r"^\[workspace\.package\]\s*$(.*?)^\[", text + "\n[", re.S | re.M)
    v = re.search(r'^version\s*=\s*"([^"]+)"', m.group(1), re.M) if m else None
    if not v:
        raise Stop(2, "Cargo.toml 에서 [workspace.package] version 을 찾지 못했습니다")
    return v.group(1)


def release_source(repo_root):
    """update/source.rs 의 OWNER·REPO 상수(배포처 SSOT)."""
    text = (repo_root / SOURCE_RS).read_text(encoding="utf-8")
    owner = re.search(r'^pub const OWNER: &str = "([^"]*)";', text, re.M)
    repo = re.search(r'^pub const REPO: &str = "([^"]*)";', text, re.M)
    if not owner or not repo:
        raise Stop(2, f"{SOURCE_RS.as_posix()} 에서 OWNER·REPO 상수를 찾지 못했습니다")
    if not owner.group(1) or not repo.group(1):
        raise Stop(2, "배포처 상수(OWNER·REPO)가 비어 있습니다 - 이 빌드는 업데이트를 받지 않으므로 묶음을 만들지 않습니다")
    return owner.group(1), repo.group(1)


def download_url(owner, repo, version):
    return f"https://github.com/{owner}/{repo}/releases/download/v{version}/{SETUP_ASSET}"


def gh_commands(owner, repo, version, bundle):
    """게시 명령(출력만). 초안 → 자산 2개 → 확인 → 게시."""
    r = f"{owner}/{repo}"
    q = lambda p: f'"{p}"'  # noqa: E731 - 공백 있는 경로
    return [
        f"gh release create v{version} --repo {r} --draft --title \"pcdeck {version}\" "
        f"--notes-file {q(bundle / 'RELEASE-NOTES.md')} {q(bundle / SETUP_ASSET)} {q(bundle / LIST_ASSET)}",
        f"gh release view v{version} --repo {r}",
        f"gh release edit v{version} --repo {r} --draft=false --latest",
    ]


def check_sha_list(release_dir, name, digest):
    """build_release.py 가 쓴 RELEASE-SHA256.txt 에 `<digest>  <name>` 줄이 있는가."""
    sha_file = release_dir / "RELEASE-SHA256.txt"
    if not sha_file.is_file():
        return False
    return f"{digest}  {name}" in sha_file.read_text(encoding="utf-8").splitlines()


def pub_arg(value):
    """--pub-* 인자: 16진 130자 그대로, 아니면 파일 경로(있어야 함)."""
    if re.fullmatch(r"[0-9a-fA-F]{130}", value):
        return value
    p = pathlib.Path(value)
    if not p.is_file():
        raise Stop(2, f"공개 키 파일이 없습니다: {value}")
    return str(p.resolve())


def main(argv=None, *, run=subprocess.run, repo_root=None, temp_dir=None, now=None, env=None):
    ap = argparse.ArgumentParser(description="pcdeck 릴리스 묶음 만들기(업로드하지 않음)")
    ap.add_argument("--version", required=True)
    ap.add_argument("--notes", required=True, help="변경 내용 UTF-8 파일(500자 이하)")
    ap.add_argument("--key", required=True, help="현재 서명 키 파일")
    ap.add_argument("--pub-current", required=True)
    ap.add_argument("--pub-next", required=True)
    ap.add_argument("--min-os-build", default=DEFAULT_MIN_OS_BUILD)
    ap.add_argument("--rotation", action="store_true", help="키 교체 릴리스 - 옛 현재 키로 서명(서명 키가 새 앱 상수에 없음, RELEASE-HOWTO 다)")
    args = ap.parse_args(argv)

    repo_root = pathlib.Path(repo_root or REPO_ROOT)
    temp_dir = pathlib.Path(temp_dir or tempfile.gettempdir())
    now = now or datetime.datetime.now()
    env = dict(os.environ if env is None else env)
    try:
        return publish(args, run, repo_root, temp_dir, now, env)
    except Stop as stop:
        print(f"[{'사용 오류' if stop.code == 2 else '중단'}] {stop}", file=sys.stderr)
        return stop.code


def publish(args, run, repo_root, temp_dir, now, env):
    # 1. 입력
    if not VERSION_RE.fullmatch(args.version):
        raise Stop(2, f"버전 모양이 틀렸습니다(x.y.z): {args.version}")
    if not re.fullmatch(r"0|[1-9][0-9]{0,15}", args.min_os_build):
        raise Stop(2, f"--min-os-build 는 정수: {args.min_os_build}")
    ws = workspace_version(repo_root)
    if ws != args.version:
        raise Stop(2, f"Cargo.toml 워크스페이스 버전({ws})과 --version({args.version})이 다릅니다 - 버전을 먼저 올리고 커밋하세요")
    owner, repo = release_source(repo_root)
    notes = pathlib.Path(args.notes).resolve()
    key = pathlib.Path(args.key).resolve()
    for p, what in ((notes, "변경 내용 파일"), (key, "키 파일")):
        if not p.is_file():
            raise Stop(2, f"{what}이 없습니다: {p}")
    pubs = [pub_arg(args.pub_current), pub_arg(args.pub_next)]
    if env.get("CARGO_TARGET_DIR"):
        raise Stop(2, "CARGO_TARGET_DIR 가 설정돼 있습니다 - 저장소 기본 target/ 하나만 쓴다(R-018)")
    clean_env = {k: v for k, v in env.items() if not k.startswith("PCDECK_RELEASE_TEST_")}

    # 2. 누출 없는 release 빌드(설치기 포함)
    print("1/6 tools/build_release.py --setup")
    rc = run([sys.executable, "-I", "-X", "utf8", str(repo_root / "tools" / "build_release.py"), "--setup"], cwd=str(repo_root), env=clean_env).returncode
    if rc != 0:
        raise Stop(3 if rc == 3 else 1, f"build_release.py 실패(종료 코드 {rc}) - 묶음을 만들지 않습니다")
    release_dir = repo_root / "target" / "release"
    setup = release_dir / SETUP_ASSET
    if not setup.is_file():
        raise Stop(1, f"설치기가 없습니다: {setup}")
    setup_sha = sha256_file(setup)
    if not check_sha_list(release_dir, SETUP_ASSET, setup_sha):
        raise Stop(1, "설치기 SHA-256 이 RELEASE-SHA256.txt 와 다르거나 기록이 없습니다")
    if workspace_version(repo_root) != args.version:
        raise Stop(1, "빌드 중 워크스페이스 버전이 바뀌었습니다")

    # 3. 서명 도구(기본 기능) - 시험 빌드 흔적 0
    print("2/6 cargo build -j 1 -p pcdeck-release (기본 기능)")
    if run(["cargo", "build", "-j", "1", "-p", "pcdeck-release"], cwd=str(repo_root), env=clean_env).returncode != 0:
        raise Stop(3, "서명 도구 빌드 실패")
    tool = repo_root / "target" / "debug" / "pcdeck-release.exe"
    if not tool.is_file():
        raise Stop(1, f"서명 도구가 없습니다: {tool}")
    if TEST_MARKER in tool.read_bytes():
        raise Stop(1, "서명 도구가 시험 기능(test-pass) 빌드입니다 - 실제 키에 쓰지 않습니다")
    info = run([str(tool), "build-info"], capture_output=True, text=True, encoding="utf-8", env=clean_env)
    if info.returncode != 0 or "test-pass: off" not in (info.stdout or ""):
        raise Stop(1, "서명 도구 build-info 가 test-pass: off 가 아닙니다")

    # 4. 묶음 폴더(저장소 밖, 새로 만듦)
    bundle = temp_dir / f"pcdeck-release-{args.version}-{now.strftime('%Y%m%d-%H%M%S')}"
    if bundle.resolve().is_relative_to(repo_root.resolve()):
        raise Stop(2, "묶음 폴더가 저장소 안입니다")
    bundle.mkdir(parents=False, exist_ok=False)
    shutil.copyfile(setup, bundle / SETUP_ASSET)
    if sha256_file(bundle / SETUP_ASSET) != setup_sha:
        raise Stop(1, "복사한 설치기 해시가 다릅니다")

    # 5. 서명(암호는 서명 도구가 콘솔에서 직접 받는다) + 다시 검증
    url = download_url(owner, repo, args.version)
    print(f"3/6 서명 - URL {url}")
    sign = [str(tool), "sign", "--key", str(key), "--pub", pubs[0], "--pub", pubs[1], "--version", args.version, "--url", url,
            "--setup", str(bundle / SETUP_ASSET), "--notes", str(notes), "--min-os-build", args.min_os_build,
            "--out", str(bundle / LIST_ASSET)] + (["--rotation"] if args.rotation else [])
    rc = run(sign, env=clean_env).returncode
    if rc != 0 or not (bundle / LIST_ASSET).is_file():
        raise Stop(1, f"서명 실패(종료 코드 {rc}) - 묶음 폴더 {bundle} 는 쓰지 마세요")
    print("4/6 다시 검증(pcdeck-release verify)")
    rc = run([str(tool), "verify", "--pub", pubs[0], "--pub", pubs[1], "--source", f"{owner}/{repo}", str(bundle / LIST_ASSET)], env=clean_env).returncode
    if rc != 0:
        raise Stop(1, "검증 실패 - 이 묶음을 올리지 마세요")

    # 6. 해시 목록·릴리스 노트
    print("5/6 SHA256SUMS.txt · RELEASE-NOTES.md")
    sums = {name: sha256_file(bundle / name) for name in (SETUP_ASSET, LIST_ASSET)}
    (bundle / "SHA256SUMS.txt").write_text("".join(f"{h}  {n}\n" for n, h in sums.items()), encoding="utf-8", newline="\n")
    notes_text = notes.read_text(encoding="utf-8-sig").replace("\r\n", "\n").strip()
    body = (f"# pcdeck {args.version}\n\n{notes_text}\n\n## 파일 확인 (SHA-256)\n\n```\n"
            + "".join(f"{h}  {n}\n" for n, h in sums.items()) + "```\n")
    (bundle / "RELEASE-NOTES.md").write_text(body, encoding="utf-8", newline="\n")

    # 7. 게시 명령 - 출력만
    print(f"6/6 묶음 완성: {bundle}")
    for name in (SETUP_ASSET, LIST_ASSET, "SHA256SUMS.txt", "RELEASE-NOTES.md"):
        print(f"    {name}")
    print("\n게시 명령(이 스크립트는 실행하지 않음 - 소유자 확인 뒤 CTO 가 실행):")
    for line in gh_commands(owner, repo, args.version, bundle):
        print(f"  {line}")
    return 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")
    sys.exit(main())
