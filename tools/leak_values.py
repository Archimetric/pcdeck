"""이 PC 의 고유 값 목록 파일 생성 - tools/check_leak.py --values-file 의 입력.

  python -I -X utf8 tools/leak_values.py <저장소 밖 출력 파일>

수집(SPEC-R6 §3 ②, M-8 확장):
  * 환경 변수 USERNAME·USERPROFILE·COMPUTERNAME·USERDOMAIN·LOCALAPPDATA·APPDATA·OneDrive(있으면)
  * 빌드 경로: 저장소 루트·target 폴더·CARGO_HOME(없으면 <사용자 폴더>/.cargo)·`rustc --print sysroot`·임시 폴더
    - remap 한 바로 그 경로들이 값 목록에 들어가 remap 이 빠진 곳을 음성 대조로 잡는다
    - 경로 값은 `\\`→`/` 변형도 함께 넣는다(일부 도구가 슬래시 경로를 박는다)
  * 호스트 이름(표준 라이브러리 socket 모듈의 gethostname - 네트워크 호출 없음)
  * ipconfig /all (출력은 cp949 로 디코드) 의 IPv4(127./0./255. 시작 제외)·IPv6(fe80:: 링크 로컬·::1 제외)와 MAC
    (MAC 은 `AA-BB-..`, `aa:bb:..`, 구분자 없는 `aabb..` 3가지 형식)
  * git 전역 설정의 사용자 이름·메일
  * GitHub 계정 이름(`gh api user --jq .login` - gh 가 없거나 실패하면 건너뜀)
  * Tailscale(`tailscale status --json` 이 되면 기기 HostName·DNSName·MagicDNS 접미사 - 없으면 건너뜀)
  * 고정 드라이브의 볼륨 이름 (GetVolumeInformationW, ctypes)
  * **저장소 밖 선택 파일** `%LOCALAPPDATA%\\pcdeck-dev\\leak-extra.txt` (있으면 그 줄들을 그대로 추가 -
    저장소가 알 수 없는 개발자 환경 값은 이 파일에 둔다. 없으면 건너뜀)

**값은 절대 출력하지 않는다 - 종류별 개수만.** 값 목록 파일은 그 자체가 고유 값이므로 저장소 밖에만
쓴다(저장소 안이면 거부 - 종료 코드 2). 표준 라이브러리 + ctypes 만 쓴다.

종료 코드: 0 = 저장, 1 = 수집된 값이 0개(빈 목록은 검사 의미가 없다), 2 = 사용 오류(인자·저장소 안·상위 폴더 없음)
"""

import argparse
import json
import os
import pathlib
import re
import socket
import subprocess
import sys
import tempfile

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent

ENV_KEYS = ("USERNAME", "USERPROFILE", "COMPUTERNAME", "USERDOMAIN", "LOCALAPPDATA", "APPDATA", "OneDrive")
PATH_ENV_KEYS = {"USERPROFILE", "LOCALAPPDATA", "APPDATA", "OneDrive"}
GIT_KEYS = ("name", "email")
EXTRA_FILE_PARTS = ("pcdeck-dev", "leak-extra.txt")

GROUP_NAMES = ("환경 변수", "빌드 경로", "호스트 이름", "IPv4", "IPv6", "MAC", "git", "GitHub", "Tailscale",
               "볼륨 이름", "추가 파일")

IPV4_LINE = re.compile(r"IPv4.*?:\s*(\d{1,3}(?:\.\d{1,3}){3})")
IPV6_LINE = re.compile(r"IPv6.*?:\s+([0-9A-Fa-f]*:[0-9A-Fa-f:]*)")
MAC_RE = re.compile(r"(?<![0-9A-Fa-f-])([0-9A-Fa-f]{2}(?:-[0-9A-Fa-f]{2}){5})(?![0-9A-Fa-f-])")
IPV4_SKIP_PREFIXES = ("127.", "0.", "255.")


class UsageError(Exception):
    pass


def parse_ipv4(ipconfig_text):
    """ipconfig /all 텍스트에서 IPv4 목록(순서 유지, 중복 제거)."""
    found = []
    for line in ipconfig_text.splitlines():
        match = IPV4_LINE.search(line)
        if match:
            ip = match.group(1)
            if not ip.startswith(IPV4_SKIP_PREFIXES) and ip not in found:
                found.append(ip)
    return found


def parse_ipv6(ipconfig_text):
    """ipconfig /all 텍스트에서 IPv6 목록. 링크 로컬(fe80::)·루프백(::1)·미지정(::)은 뺀다. `%영역`·꼬리 문구는 자른다."""
    found = []
    for line in ipconfig_text.splitlines():
        match = IPV6_LINE.search(line)
        if not match:
            continue
        ip = match.group(1)
        lowered = ip.lower()
        if ip.count(":") < 2 or lowered in ("::", "::1") or lowered.startswith("fe80:"):
            continue
        if ip not in found:
            found.append(ip)
    return found


def parse_mac(ipconfig_text):
    """ipconfig /all 텍스트에서 MAC 을 3형식으로. 전부 0·전부 F 는 가상 어댑터 자리표시자라 뺀다."""
    found = []
    for match in MAC_RE.finditer(ipconfig_text):
        octets = match.group(1).upper().split("-")
        digits = set("".join(octets))
        if digits <= {"0"} or digits <= {"F"}:
            continue
        for variant in ("-".join(octets), ":".join(octets), "".join(octets)):
            if variant not in found:
                found.append(variant)
    return found


def parse_tailscale(json_text):
    """`tailscale status --json` 에서 기기 HostName·DNSName(끝 점 제거)·MagicDNS 접미사. 파싱 실패면 []."""
    try:
        data = json.loads(json_text)
    except (ValueError, TypeError):
        return []
    if not isinstance(data, dict):
        return []
    me = data.get("Self") if isinstance(data.get("Self"), dict) else {}
    tailnet = data.get("CurrentTailnet") if isinstance(data.get("CurrentTailnet"), dict) else {}
    candidates = [
        me.get("HostName"),
        (me.get("DNSName") or "").rstrip("."),
        data.get("MagicDNSSuffix"),
        tailnet.get("MagicDNSSuffix"),
    ]
    return [c.strip() for c in candidates if isinstance(c, str) and c.strip()]


def with_slash_variant(value):
    return [value, value.replace("\\", "/")] if "\\" in value else [value]


def read_extra_lines(path):
    """저장소 밖 선택 파일의 줄들(빈 줄·# 주석 제외). 없거나 못 읽으면 []."""
    try:
        text = pathlib.Path(path).read_text(encoding="utf-8-sig")
    except OSError:
        return []
    return [line.strip() for line in text.splitlines() if line.strip() and not line.lstrip().startswith("#")]


def collect_values(env, hostname, ipconfig_text, git_values, volume_names, *,
                   path_values=(), gh_login="", tailscale_json="", extra_lines=()):
    """순수 함수. {종류: [값]} - 전체에서 중복은 제거한다(대소문자 무시)."""
    groups = {name: [] for name in GROUP_NAMES}
    for key in ENV_KEYS:
        value = (env.get(key) or "").strip()
        if not value:
            continue
        groups["환경 변수"].extend(with_slash_variant(value) if key in PATH_ENV_KEYS else [value])
    for value in path_values:
        if value and value.strip():
            groups["빌드 경로"].extend(with_slash_variant(value.strip()))
    if hostname and hostname.strip():
        groups["호스트 이름"].append(hostname.strip())
    groups["IPv4"] = parse_ipv4(ipconfig_text or "")
    groups["IPv6"] = parse_ipv6(ipconfig_text or "")
    groups["MAC"] = parse_mac(ipconfig_text or "")
    groups["git"] = [v.strip() for v in git_values if v and v.strip()]
    groups["GitHub"] = [gh_login.strip()] if gh_login and gh_login.strip() else []
    groups["Tailscale"] = parse_tailscale(tailscale_json) if tailscale_json else []
    groups["볼륨 이름"] = [v.strip() for v in volume_names if v and v.strip()]
    groups["추가 파일"] = [v.strip() for v in extra_lines if v and v.strip()]
    seen = set()
    for name, values in groups.items():
        unique = []
        for value in values:
            if "\n" in value or "\r" in value:
                continue  # 한 줄에 값 하나 형식을 깨는 값은 버린다
            key = value.lower()
            if key not in seen:
                seen.add(key)
                unique.append(value)
        groups[name] = unique
    return groups


def run_text(cmd, encoding):
    """외부 명령 출력을 텍스트로. 실패하면 빈 문자열(그 종류만 0개가 된다)."""
    try:
        proc = subprocess.run(cmd, capture_output=True, timeout=30)
    except (OSError, subprocess.SubprocessError):
        return ""
    return proc.stdout.decode(encoding, errors="replace") if proc.returncode == 0 else ""


def cargo_home_path(env):
    """CARGO_HOME 이 있으면 그것, 없으면 <사용자 폴더>/.cargo. (build_release.cargo_home_path 와 같은 규칙 - 시험이 일치를 확인)"""
    configured = env.get("CARGO_HOME")
    return os.path.normpath(configured) if configured else str(pathlib.Path.home() / ".cargo")


def fixed_drive_volume_names():
    """고정 드라이브의 볼륨 이름. Windows 가 아니면 빈 목록."""
    if os.name != "nt":
        return []
    import ctypes
    from ctypes import wintypes

    k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    get_drives = getattr(k32, "GetLogicalDrives")
    get_type = getattr(k32, "GetDriveTypeW")
    get_info = getattr(k32, "GetVolumeInformationW")
    get_drives.restype = wintypes.DWORD
    get_type.argtypes = [wintypes.LPCWSTR]
    get_type.restype = wintypes.UINT
    get_info.argtypes = [
        wintypes.LPCWSTR, wintypes.LPWSTR, wintypes.DWORD, wintypes.LPDWORD,
        wintypes.LPDWORD, wintypes.LPDWORD, wintypes.LPWSTR, wintypes.DWORD,
    ]
    get_info.restype = wintypes.BOOL
    drive_fixed = 3
    mask = get_drives()
    names = []
    for index in range(26):
        if not mask & (1 << index):
            continue
        root = f"{chr(ord('A') + index)}:\\"
        if get_type(root) != drive_fixed:
            continue
        label = ctypes.create_unicode_buffer(261)
        if get_info(root, label, 261, None, None, None, None, 0):
            names.append(label.value)
    return names


def build_path_values(env):
    """빌드가 remap 하는 바로 그 경로들 + target 폴더 + 임시 폴더."""
    sysroot = run_text(["rustc", "--print", "sysroot"], "utf-8").strip()
    values = [str(REPO_ROOT), str(REPO_ROOT / "target"), cargo_home_path(env), tempfile.gettempdir()]
    if sysroot:
        values.append(os.path.normpath(sysroot))
    return values


def gather_system_values():
    """이 PC 에서 실제로 수집(시험은 collect_values 를 직접 부른다)."""
    git_values = [run_text(["git", "config", "--global", f"user.{key}"], "utf-8") for key in GIT_KEYS]
    local = os.environ.get("LOCALAPPDATA")
    extra = read_extra_lines(pathlib.Path(local, *EXTRA_FILE_PARTS)) if local else []
    return collect_values(
        env=os.environ,
        hostname=socket.gethostname(),
        ipconfig_text=run_text(["ipconfig", "/all"], "cp949"),
        git_values=git_values,
        volume_names=fixed_drive_volume_names(),
        path_values=build_path_values(os.environ),
        gh_login=run_text(["gh", "api", "user", "--jq", ".login"], "utf-8"),
        tailscale_json=run_text(["tailscale", "status", "--json"], "utf-8"),
        extra_lines=extra,
    )


def check_output_path(raw):
    """출력 경로 검증 - 저장소 안이면 UsageError. 반환: 해석된 Path."""
    path = pathlib.Path(raw).resolve()
    try:
        path.relative_to(REPO_ROOT)
    except ValueError:
        pass
    else:
        raise UsageError("출력 파일이 저장소 안에 있음 - 고유 값 목록이므로 저장소 밖에 둬야 합니다")
    if path.is_dir():
        raise UsageError("출력 경로가 폴더입니다")
    if not path.parent.is_dir():
        raise UsageError("출력 파일의 상위 폴더가 없습니다")
    return path


def main(argv=None, gather=gather_system_values):
    ap = argparse.ArgumentParser(description="이 PC 의 고유 값 목록 파일 생성 (값은 출력하지 않는다)")
    ap.add_argument("output", help="저장소 밖 출력 파일")
    args = ap.parse_args(argv)
    try:
        path = check_output_path(args.output)
    except UsageError as exc:
        print(f"[사용 오류] {exc}", file=sys.stderr)
        return 2
    groups = gather()
    total = sum(len(v) for v in groups.values())
    if total == 0:
        print("[오류] 수집된 값이 0개 - 목록을 만들지 않았습니다", file=sys.stderr)
        return 1
    lines = ["# pcdeck 누출 검사용 이 PC 고유 값 - 저장소 밖에만 둔다, 검사 뒤 지운다"]
    for values in groups.values():
        lines.extend(values)
    path.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    detail = ", ".join(f"{name} {len(values)}" for name, values in groups.items() if values)
    print(f"값 {total}개 저장 ({detail})")
    return 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")
    sys.exit(main())
