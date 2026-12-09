"""금지 호출 검색 (F-00.1 메모리 강제 청소·작업 집합 비우기, F-00.16 강제 종료·강제 플래그 종료).

제품 소스(crates/, ui/)에서 아래 이름을 찾고, 허용 위치 목록과 대조한다. 허용 위치는 지금 0곳이다.
  - 강제 종료: TerminateProcess, NtTerminateProcess/ZwTerminateProcess, TerminateJobObject,
    taskkill, Stop-Process, Rust 의 Child::kill() (내부적으로 TerminateProcess 를 부른다)
  - 메모리 강제 청소: NtSetSystemInformation/ZwSetSystemInformation, SetSystemFileCacheSize,
    EmptyWorkingSet(K32 포함), SetProcessWorkingSetSize(Ex)
  - 강제 플래그 종료·재시작: ExitWindowsEx, EWX_FORCE, EWX_FORCEIFHUNG,
    InitiateSystemShutdown(Ex), InitiateShutdown, SHUTDOWN_FORCE_OTHERS/SELF

허용 위치가 생기는 때 (03 F-00.1·F-00.16 이 정한 두 곳뿐):
  - 자기 자식 프로세스 정리 1곳 (자식 핸들을 받는 한 함수) — Child::kill / TerminateProcess
  - 일괄 최적화 ① 실행 경로 1곳 (R2c, F-18) — EmptyWorkingSet / SetProcessWorkingSetSizeEx
  그때 ALLOWED 에 (파일 경로, 패턴 이름, 사유) 를 더한다. 쓰이지 않는 허용 항목은 경고한다.
  R-042(2026-12-01): 다른 프로세스 명령줄 조회 `NtQueryInformationProcess`/`Zw…` 도 같은 방식으로 가둔다 — 허용 위치 1곳
  (crates/pcdeck-core/src/collector/sessions/os.rs, 이름 조각만 뽑고 원문은 그 함수 안에서 지움).

한계 (숨기지 않음): 이름을 문자열 조립·GetProcAddress 로 만드는 우회는 잡지 못한다. 주석 안의
이름도 걸린다(일부러 — 제품 소스에는 이 이름을 쓰지 않는다).

추가 검사 — 시험 판정자 기능 `fake-judge` 가 운영 경로에 없음 (R2c-T1, MASTERPLAN-R2C D-1):
  `pcdeck-core` 의 cargo 기능 `fake-judge` 는 주입 판정자가 동작 증서(`Clearance`)를 만들게 하는 시험 전용 기능이다.
  - 소스: crates/*/src 아래 .rs (tests/ 폴더 밖)에서 FAKE_JUDGE_SOURCE 이름(`fake_judge*`·표시 문자열)이 나오면
    바로 윗줄이 `#[cfg(feature = "fake-judge")]` 이거나 그 줄이 그 속성으로 시작해야 한다(그 아래 항목만 기능 전용).
    기능 전용 파일 FAKE_JUDGE_FILES 는 통째로 허용 — 그 파일을 끌어들이는 `mod` 줄이 위 규칙으로 문지기를 갖는다.
    주석 줄(`//` 로 시작)은 보지 않는다.
  - 결과물: target/release/pcdeck.exe (있을 때) 와 --exe 로 준 파일의 바이트에 FAKE_JUDGE_BINARY 문자열이 없어야
    한다. 기능이 켜진 빌드는 `Clearance::from_cleared`(운영 경로라 늘 링크됨)가 표시 문자열을 결과물에 남긴다.
    결과물이 없으면 [경고](실패 아님 — release 빌드 뒤에 돌린다).
  - 음성 대조군: --fake-judge-controls 가 주입 입력(문지기 없는 시험 생성자 호출, 문지기를 지운 실제 clearance.rs
    복사본, 표시 문자열이 든 가짜 결과물)을 %TEMP%/pcdeck-tooltest/fake-judge 에 써서(같은 이름 덮어씀 — 지우지
    않음) 모두 검출되는지, 문지기 있는 입력·깨끗한 결과물은 통과하는지 확인한다.
  한계: 문지기 판정은 윗줄 한 줄만 본다(`#[cfg]` 블록 안 깊은 줄·cfg_attr·매크로 생성 이름은 보지 않는다).

추가 검사 — 시험 전용 기능 `test-vectors`·`test-loopback` (R5-T4): 위 fake-judge 와 같은 방식(소스 문지기 + release 결과물 표시
  문자열 PCDECK_TEST_VECTORS_BUILD·PCDECK_TEST_LOOPBACK_BUILD + --test-feature-controls 대조군). 다른 점: src 안 단위 시험
  모듈(`#[cfg(test)]` 줄 아래)은 보지 않는다. 표시 문자열 자리 = settings/defs.rs 의 peer_port 검사 함수(늘 링크됨).

추가 검사 — 내 기기(peers) 경로 규칙 (R5-T8b, MASTERPLAN-R5 §0 G-6 · AC-37 — tests/r5/t8_static.py 에서 옮김):
  - 내 기기 소스(PEERS_SCOPE: 코어 peers/**·ipc/peers.rs, 앱 dashboard/peers_job.rs·notify/peers*.rs·app/startup/peer*.rs)에
    화면 캡처·입력 주입·프로세스 생성 이름 0(PEERS_PATTERNS — 경로를 가린다: 막대는 GDI BitBlt 를 정당하게 쓴다).
  - 제품 Rust 소스(src, tests 밖) 전체에 하드웨어 식별 조회 이름(HARDWARE_ID — SMBIOS·볼륨 일련번호·WMI 하드웨어 클래스·
    MachineGuid·CPUID 등)은 HARDWARE_ALLOWED 파일에만, 내 기기 소스는 그 파일을 부르지 않는다(PEERS_REACH).
  - 대조군: tools/fixtures/forbidden_calls/peers_bad·peers_clean + tools/test_check_tools.py PeersRules.

추가 검사 — 밖으로 나가는 네트워크 호출 (R7 S4, 03 F-00.6 ③ · SPEC-R7 §4.5):
  - 이름 묶음 NETWORK_PATTERNS(WinHTTP `WinHttp*` · WinINet `Internet{Open,Connect,ReadFile,…}*`·`Http{SendRequest,OpenRequest,
    QueryInfo,AddRequestHeaders}*` · URLMon `URLDownloadTo{File,CacheFile}*`·`URLOpen*Stream*`)은 검사 범위의 **모든 파일**(주석·시험·
    .toml 포함 — 위 PATTERNS 와 같은 방침)에서 허용 위치 NETWORK_ALLOWED 한 곳(crates/pcdeck-core/src/calendar/fetch.rs)에만.
  - Rust std·WinSock 소켓 만들기(STD_CONNECT — `TcpStream::connect*`·`UdpSocket::bind`·`TcpListener::bind`·`WSASocket*`·
    `WSAConnect`·`from_raw_socket`)는 **제품 Rust 소스**(src, tests 밖)에서 내 기기 전송 폴더(STD_CONNECT_ALLOWED_DIR =
    crates/pcdeck-core/src/peers/net/)에만. 시험 하네스(tests/)의 루프백 소켓은 보지 않는다.
  - 대조군: --network-controls(같은 호출을 다른 파일에 → 검출, 허용 파일 그대로 → 통과, 비슷한 이름 → 통과) + tools/test_check_tools.py.
  보안 검토 S4-12·S4-08 반영(2026-11-19):
  - 이름 묶음 "그 밖 네트워크 길"(허용 위치 0곳): 네트워크 DLL 이름 문자열(`winhttp.dll`·`wininet.dll`·`urlmon.dll`·`ws2_32.dll`·
    `dnsapi.dll` — 동적 적재 우회), COM(`IWinHttpRequest`·`XMLHTTP`·`ServerXMLHTTP`·BITS `IBackgroundCopy*`), WinRT
    (`Web::Http`·`Web_Http`·`Networking::Sockets`), 이름 풀이(`DnsQuery*`·`getaddrinfo`·`GetAddrInfo*`).
  - `windows` 기능 허용 목록 FEATURE_ALLOWED: 크레이트 Cargo.toml 의 `features = [...]` 안에서 네트워크 계열 기능(이름에 `Networking`·
    `Dns`·`Urlmon`·`BackgroundIntelligent` 가 들었거나 `Web` 으로 시작)은 `Win32_Networking_WinSock`(내 기기)·`Win32_Networking_WinHttp`
    (캘린더) 둘만.
  - 호출자 규칙(S4-08): 운영 가져오기 `SystemFetcher` 이름은 제품 Rust 소스 중 crates/pcdeck-core/src/calendar/ 안에만(앱 코드가 설정을
    거치지 않고 요청하는 길 금지 — 컴파일러도 `pub(super)` 로 막는다).
  - 엄격한 결과물 검사: `--exe` 로 **직접 준** 파일이 없거나 crates/ 아래 소스(.rs·.toml)·Cargo.lock 의 가장 새 수정 시각보다 오래되면
    **실패**(배포 게이트 — 낡은 exe 로 "흔적 0" 을 증명하지 못하게). `--exe` 를 안 주면 기본 결과물(target/release/pcdeck.exe)은
    지금처럼 없으면 경고만.
  한계: 이름 조립·GetProcAddress 에 조립한 이름·셸 위임(curl 등 프로세스 실행)은 잡지 않는다(프로세스 생성은 내 기기 규칙만 본다).
  release exe 의 가져오기 표(import table) 대조는 앱이 캘린더를 링크한 뒤 S5 몫이다.
  R6 S4 추가(SPEC-R6 §4.1, 03 F-00.6 ①): 네트워크 허용 위치 두 번째 = crates/pcdeck-core/src/update/fetch.rs(업데이트 목록·설치 파일
  읽기 — 허용 호스트 2개 상수). WinHTTP 기능은 같은 `Win32_Networking_WinHttp` 를 쓴다(기능 허용 목록 그대로). 호출자 규칙에 업데이트 운영
  전송자 `SystemTransport` 를 더했다(crates/pcdeck-core/src/update/ 안에만 — CALLER_RULES). 시험 전용 기능 `test-keys`(시험 공개 키·시험
  키링·주입 생성자 `start_test_seam`·보내지 않는 확인 `probe_options`)도 위와 같은 방식(소스 문지기 + release 결과물 표시 문자열
  PCDECK_TEST_KEYS_BUILD + 대조군). 시험 공개 키 65바이트 원문의 결과물 검사는 S1 build_release 몫.

추가 검사 — 도구 소스 규칙 (R12-T1b, SPEC-R12 불변식 1·10 · §10 L-4·M-9):
  - 도구 소스(TOOLS_SCOPE: 제품 Rust 소스 중 crates/pcdeck-core/src/tools/ 아래)에 실행·권한 상승·서명 확인·바로 가기 대상 찾기·계정 조회
    이름 0(TOOLS_PATTERNS — `ShellExecute*`(대소문자 무시)·`runas`(대소문자 무시)·`CreateProcess*`·`WinVerifyTrust`·`IShellLink…::Resolve`/
    `.Resolve(`·`LookupAccountName*`, R12-T3 `RemoveForAllUsers`·`RemovePackageWithOptions*` — 스토어 앱 제거는 옵션 없는 지금 사용자 몫만,
    불변식 5, R12-T2 `RunEx`(D-5 — 비활성 작업에 S_OK 인데 실행 안 됨)·`DeleteFolder`(작업 폴더 삭제 없음)). 파일 위치 열기는 `SHOpenFolderAndSelectItems` 만(L-4 — 대상 파일을 셸에 넘기면 실행된다), 게시자는
    버전 정보만(M-9 ② — 인증서 폐기 확인이 인터넷으로 나감), 바로 가기는 `GetPath(SLGP_RAWPATH)` 만(M-9 ④), 계정은 로컬 비교만(M-2).
  - 위 PEERS 규칙과 다른 점: 주석은 보지 않는다 — 도구 소스는 "쓰지 않는다" 를 주석으로 적어 두는 관례라서. 경로를 가린다(앱의
    자식 프로세스 시작 `dashboard/launch.rs` 의 `CreateProcessW` 는 정당하다).
  - R12-T8(구현 검토 R12I-L3): 범위에 코어 tools/ 밖 R12 OS 호출 자리를 더했다(코어 ipc/tools(.rs)·storage/exec/recycle.rs·
    protect/static_judge.rs, 앱 dashboard/startup_job.rs·apps_job.rs·tasks_job.rs·capture_view.rs). 주석은 **문자열 글자 밖의**
    `//`·`/* */` 만이다(`rust_code_lines` — `"ms-windows-store://…"` 뒤 코드를 버리지 않는다).
  - 대조군: tools/fixtures/forbidden_calls/tools_bad·tools_clean + tools/test_check_tools.py ToolsRules.

실행:  python tools/check_forbidden_calls.py              (저장소 제품 소스 + release 결과물)
       python tools/check_forbidden_calls.py --root DIR   (그 폴더 전체 — 음성 대조군용)
       python tools/check_forbidden_calls.py --exe FILE   (결과물 추가 검사, 여러 번 가능 — 없거나 소스보다 낡으면 실패)
       python tools/check_forbidden_calls.py --fake-judge-controls   (fake-judge 검사의 대조군)
       python tools/check_forbidden_calls.py --test-feature-controls (test-vectors·test-loopback·test-calendar·test-keys·test-pass 검사의 대조군)
       python tools/check_forbidden_calls.py --network-controls      (네트워크 묶음의 대조군)
종료 코드: 0 = 통과, 1 = 허용 위치 밖에서 발견 / 시험 전용 기능 흔적 발견 / 대조군 실패, 2 = 실행 오류
Python 표준 라이브러리만 쓴다.
"""

import argparse
import os
import pathlib
import re
import sys
import tempfile

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
DEFAULT_ROOTS = ["crates", "ui"]
SKIP_DIRS = {"target", ".git", "node_modules", "__pycache__", "_quarantine", "out", "dist"}
SUFFIXES = {".rs", ".toml", ".js", ".ts", ".html", ".css", ".py", ".ps1", ".cmd", ".bat", ".json", ".c", ".h"}

# (패턴 이름, 정규식, 근거)
PATTERNS = [
    ("TerminateProcess", re.compile(r"\b(Nt|Zw)?TerminateProcess\b"), "F-00.16"),
    ("TerminateJobObject", re.compile(r"\bTerminateJobObject\b"), "F-00.16"),
    ("taskkill", re.compile(r"\btaskkill\b", re.IGNORECASE), "F-00.16"),
    ("Stop-Process", re.compile(r"\bStop-Process\b", re.IGNORECASE), "F-00.16"),
    ("Child::kill", re.compile(r"\.kill\s*\(\s*\)"), "F-00.16 (std Child::kill = TerminateProcess)"),
    ("NtSetSystemInformation", re.compile(r"\b(Nt|Zw)SetSystemInformation\b"), "F-00.1"),
    ("SetSystemFileCacheSize", re.compile(r"\bSetSystemFileCacheSize\b"), "F-00.1"),
    ("EmptyWorkingSet", re.compile(r"\b(K32)?EmptyWorkingSet\b"), "F-00.1"),
    ("SetProcessWorkingSetSize", re.compile(r"\bSetProcessWorkingSetSize(Ex)?\b"), "F-00.1"),
    ("ExitWindowsEx", re.compile(r"\bExitWindowsEx\b"), "F-00.16"),
    ("EWX_FORCE", re.compile(r"\bEWX_FORCE(IFHUNG)?\b"), "F-00.16"),
    ("InitiateSystemShutdown", re.compile(r"\bInitiateSystemShutdown(Ex)?[AW]?\b"), "F-00.16"),
    ("InitiateShutdown", re.compile(r"\bInitiateShutdown[AW]?\b"), "F-00.16"),
    ("SHUTDOWN_FORCE", re.compile(r"\bSHUTDOWN_FORCE_(OTHERS|SELF)\b"), "F-00.16"),
    # R-042: 다른 프로세스의 명령줄(비밀이 들 수 있다)을 읽는 길은 이름 조각 추출 한 곳만 — 강제 종료·청소와 성격은 다르지만 같은 방식(허용 위치)으로 가둔다
    ("NtQueryInformationProcess", re.compile(r"\b(Nt|Zw)QueryInformationProcess\b"), "R-042 (다른 프로세스 명령줄 = 개인정보)"),
]

# 허용 위치: (저장소 기준 경로 — 슬래시, 패턴 이름, 사유).
ALLOWED = [
    ("crates/pcdeck-core/src/modes/win/trim.rs", "SetProcessWorkingSetSize", "F-00.1 ②·F-18.3 일괄 최적화 ① 실행 경로 1곳 (R2c-T2)"),
    ("crates/pcdeck-core/src/collector/sessions/os.rs", "NtQueryInformationProcess",
     "R-042 Claude 세션 묶음 — 명령줄에서 MCP 서버 이름 조각만 뽑고 원문은 함수 안에서 지움(LIMITED 핸들, 읽기 전용, 1곳)"),
]

# ---- 내 기기(peers) 경로 규칙 (R5-T8b — MASTERPLAN-R5 §0 G-6 · AC-37, T8-RESULT §8 발견 5: tests/r5/t8_static.py 에서 옮김) ----
# 전역 PATTERNS 와 달리 **경로를 가린다**: 화면 캡처·입력 주입·프로세스 생성은 내 기기 소스에서만 금지다(막대는 GDI 로 그리므로 BitBlt 를
# 쓰고, 앱 다른 곳에 정당한 Command::new 가 있을 수 있다). 하드웨어 식별 조회는 제품 Rust 소스 전체에서 금지하되 허용 파일만 둔다.
# 주석 줄도 본다(이름 자체를 쓰지 않는다 — 위 PATTERNS 와 같은 방침).
PEERS_SCOPE = re.compile(
    r"^crates/[^/]+/src/(?:peers/.+\.rs|ipc/peers\.rs|dashboard/peers_job\.rs|notify/peers[^/]*\.rs|app/startup/peers?_[^/]*\.rs)$"
)
PEERS_PATTERNS = [
    ("화면 캡처", re.compile(r"\bBitBlt\b|\bStretchBlt\b|\bPrintWindow\b|\bDuplicateOutput\b|IDXGIOutputDuplication|\bGraphicsCaptureItem\b|"
                         r"\bCreateDCW?\b\s*\(\s*.?DISPLAY|\bGetDIBits\b"), "G-6 (MASTERPLAN-R5 §0 — 남의 화면·원격 조종 없음)"),
    ("입력 주입", re.compile(r"\bSendInput\b|\bkeybd_event\b|\bmouse_event\b|\bSendKeys\b|\bWM_KEYDOWN\b|\bWM_CHAR\b|\bBlockInput\b"),
     "G-6"),
    ("프로세스 생성", re.compile(r"\bCreateProcess(?:W|A|AsUserW?|WithLogonW|WithTokenW)?\b|\bShellExecute(?:ExW?|W|A)?\b|\bWinExec\b|"
                           r"\bprocess::Command\b|\bCommand::new\b"), "G-6"),
]
HARDWARE_ID = re.compile(r"\bGetSystemFirmwareTable\b|\bEnumSystemFirmwareTables\b|\bGetVolumeInformation(?:W|A|ByHandleW)?\b|"
                         r"Win32_BaseBoard|Win32_ComputerSystemProduct|Win32_BIOS|Win32_DiskDrive|Win32_PhysicalMedia|Win32_Processor|"
                         r"\bMachineGuid\b|__cpuid|\bcpuid\b|\bGetCurrentHwProfile\w*|IOCTL_STORAGE_QUERY_PROPERTY|"
                         r"\bSetupDiGetDeviceRegistryProperty\w*|\bGetComputerNameEx\w*|\bSMBIOS\b")
# 하드웨어 조회 이름이 있어도 되는 제품 파일(사유) — 내 기기 식별과 무관한 곳만. 내 기기 소스가 이 파일을 부르면 실패(PEERS_REACH).
HARDWARE_ALLOWED = {
    "crates/pcdeck-core/src/storage/fsops/volume.rs": "R3 저장공간 — 격리 보관함 드라이브의 버스 종류(USB 등) 판별(STORAGE_DEVICE_DESCRIPTOR)",
    "crates/pcdeck-core/src/tools/pcinfo.rs": "R12-T4 이 PC 정보(F-34) — 기기 이름·펌웨어 표(일련번호)·드라이브 파일 시스템 이름 조회(읽기만, 화면에만 보임 — 기록·내보내기 0, AC-108)",
    "crates/pcdeck-core/src/tools/pcinfo/smbios.rs": "R12-T4 이 PC 정보(F-34) — 원본 펌웨어 표에서 System Information 의 일련번호를 꺼내는 순수 파서(OS 호출 없음)",
}
# R12-T4: 이 PC 정보(tools::pcinfo)도 내 기기 소스에서 부르면 실패 — 2026-11-30 CTO(허용 파일 추가 때 이 정규식이 따라오지 않던 빈틈)
PEERS_REACH = re.compile(r"fsops::volume|volume::|storage::fsops|tools::pcinfo|pcinfo::")

# ---- 도구 소스 규칙 (R12-T1b — SPEC-R12 불변식 1·10, §10 L-4·M-9·M-2) ----
# 경로를 가린다: 코어 tools/ 아래 제품 Rust 소스 + (R12-T8, 구현 검토 R12I-L3) R12 가 OS 를 부르는 다른 자리 — 코어 ipc/tools(.rs)·
# 휴지통 실행기·정적 보호 판정, 앱의 도구 대시보드 작업(startup·apps·tasks)·캡처 제외. 주석은 보지 않는다(도구 소스는 "이 호출을 쓰지
# 않는다" 를 주석으로 적는다) — 단 R12-T8 부터 **문자열 글자 밖의** `//`·`/* */` 만 주석으로 본다(`"ms-windows-store://…"` 뒤 코드를 버리지 않게).
TOOLS_SCOPE_PREFIX = "crates/pcdeck-core/src/tools/"
TOOLS_SCOPE_EXTRA_PREFIXES = ("crates/pcdeck-core/src/ipc/tools/",)
TOOLS_SCOPE_FILES = {
    "crates/pcdeck-core/src/ipc/tools.rs",
    "crates/pcdeck-core/src/storage/exec/recycle.rs",
    "crates/pcdeck-core/src/protect/static_judge.rs",
    "crates/pcdeck/src/dashboard/startup_job.rs",
    "crates/pcdeck/src/dashboard/apps_job.rs",
    "crates/pcdeck/src/dashboard/tasks_job.rs",
    "crates/pcdeck/src/dashboard/capture_view.rs",
}
TOOLS_PATTERNS = [
    ("ShellExecute", re.compile(r"shellexecute", re.IGNORECASE), "L-4 (파일을 셸에 넘기면 실행된다) · 불변식 1"),
    ("runas", re.compile(r"\brunas\b", re.IGNORECASE), "불변식 1 (권한 상승 요청 0)"),
    ("CreateProcess", re.compile(r"\bCreateProcess\w*"), "불변식 1 · L-4 (도구는 프로세스를 만들지 않는다)"),
    ("WinVerifyTrust", re.compile(r"\bWinVerifyTrust\b"), "M-9 ② (서명 확인의 폐기 확인 = 인터넷 통신)"),
    ("Resolve", re.compile(r"\bIShellLink\w*\s*::\s*Resolve\b|\.Resolve\s*\("), "M-9 ④ (바로 가기 대상 찾기 = 네트워크·검색)"),
    ("LookupAccountName", re.compile(r"\bLookupAccountName\w*"), "M-2 · M-9 ③ (도메인 계정 조회 = 네트워크)"),
    # R12-T3: 스토어 앱 제거는 지금 사용자 몫만 — 모든 사용자 제거 옵션과 옵션을 받는 제거 겹지정(windows-rs 이름)을 쓰지 않는다
    ("RemoveForAllUsers", re.compile(r"\bRemoveForAllUsers\b"), "불변식 5 (모든 사용자 제거 = 관리자 몫)"),
    ("RemovePackageWithOptions", re.compile(r"\bRemovePackageWithOptions\w*"), "불변식 5 (옵션 없는 RemovePackageAsync(fullName) 만)"),
    # R12-T2: 예약 작업 — [실행] 은 Run 만(RunEx 는 비활성 작업에 S_OK 인데 실행 안 됨, D-5), 작업 폴더는 지우지 않는다(삭제는 보관 뒤 DeleteTask 하나)
    ("RunEx", re.compile(r"\bRunEx\b"), "D-5 (비활성 작업에 S_OK 인데 실행 안 됨 — Run 만)"),
    ("DeleteFolder", re.compile(r"\bDeleteFolder\b"), "F-32·불변식 4 (작업 폴더 삭제 없음 — 보관한 작업 하나만 DeleteTask)"),
]


def is_tools_source(rel):
    """도구 소스인가(저장소 기준 슬래시 경로 — tests 밖 src 의 .rs 이고 코어 tools/ 아래 또는 R12 의 다른 OS 호출 자리)."""
    if not rel.endswith(".rs"):
        return False
    return rel.startswith(TOOLS_SCOPE_PREFIX) or rel.startswith(TOOLS_SCOPE_EXTRA_PREFIXES) or rel in TOOLS_SCOPE_FILES


def rust_code_lines(text):
    """Rust 소스의 줄마다 주석을 뺀 글자(줄 수 그대로). 문자열 글자("…"·r#"…"#·b"…")와 글자 하나('"'·'\\'') 안의 `//`·`/*` 는
    주석이 아니다. 블록 주석은 겹칠 수 있다(Rust 규칙). 문자열이 여러 줄에 걸쳐도 상태를 이어 간다. 한계: 매크로 안 토큰은 그대로 본다."""
    out, cur = [], []
    i, n = 0, len(text)
    depth = 0  # 블록 주석 깊이
    while i < n:
        c = text[i]
        if c == "\n":
            out.append("".join(cur))
            cur = []
            i += 1
            continue
        if depth:
            if text.startswith("/*", i):
                depth += 1
                i += 2
            elif text.startswith("*/", i):
                depth -= 1
                i += 2
            else:
                i += 1
            continue
        if text.startswith("//", i):
            while i < n and text[i] != "\n":
                i += 1
            continue
        if text.startswith("/*", i):
            depth = 1
            i += 2
            continue
        # 날 문자열 r"…"·r#"…"#·br#"…"# (앞 글자가 이름 글자가 아닐 때만)
        m = re.match(r'b?r(#*)"', text[i:i + 300]) if c in "br" and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")) else None
        if m:
            end = '"' + m.group(1)
            j = text.find(end, i + m.end())
            j = n if j < 0 else j + len(end)
            seg = text[i:j]
            parts = seg.split("\n")
            cur.append(parts[0])
            for p in parts[1:]:
                out.append("".join(cur))
                cur = [p]
            i = j
            continue
        if c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            j = min(j + 1, n)
            parts = text[i:j].split("\n")
            cur.append(parts[0])
            for p in parts[1:]:
                out.append("".join(cur))
                cur = [p]
            i = j
            continue
        if c == "'":
            # 글자 하나('x'·'\n'·'\''·'\u{..}') — 아니면 수명 표시('a)
            m = re.match(r"'(?:\\u\{[0-9a-fA-F]{1,6}\}|\\.|[^\\'\n])'", text[i:i + 12])
            if m:
                cur.append(m.group(0))
                i += m.end()
                continue
        cur.append(c)
        i += 1
    out.append("".join(cur))
    return out


def scan_tools_rules(roots, base):
    """반환: (도구 소스 금지 호출 [(경로, 줄, 규칙, 근거, 줄)], 본 도구 소스 파일 수)."""
    hits, n_tools = [], 0
    for root in roots:
        if not root.exists():
            continue
        for path in iter_files(root):
            if path.suffix.lower() != ".rs":
                continue
            rel_path = path.relative_to(base) if path.is_relative_to(base) else path
            rel = rel_path.as_posix()
            if not is_product_rust_source(rel_path.parts) or not is_tools_source(rel):
                continue
            n_tools += 1
            text = path.read_text(encoding="utf-8", errors="replace")
            raw_lines = text.splitlines()
            for no, code in enumerate(rust_code_lines(text.replace("\r\n", "\n")), 1):
                line = raw_lines[no - 1] if no <= len(raw_lines) else code
                for name, rx, why in TOOLS_PATTERNS:
                    if rx.search(code):
                        hits.append((rel, no, name, why, line.strip()[:120]))
    return hits, n_tools


def tools_report(result):
    """도구 소스 규칙 결과를 출력하고 실패 여부를 돌려준다."""
    hits, n_tools = result
    print(f"도구 소스 규칙(불변식 1·10, L-4): 도구 소스 {n_tools}개 / 패턴 {len(TOOLS_PATTERNS)}종 / 허용 위치 0곳")
    if hits:
        print(f"[실패] 도구 소스의 금지 호출 {len(hits)}건:")
        for rel, no, name, why, line in hits:
            print(f"  {rel}:{no}  {name} ({why})  | {line}")
        return True
    print("[통과] 도구 소스의 실행·권한 상승·서명 확인·바로 가기 대상 찾기·계정 조회 0건")
    return False


# ---- 밖으로 나가는 네트워크 호출 (R7 S4 — 03 F-00.6 ③, SPEC-R7 §4.5) ----
# 이름 묶음은 검사 범위의 모든 파일(주석 포함)에서 본다. `\b` 앞 경계 덕에 `Win32_Networking_WinHttp`(기능 이름)·`WinHTTP`(글)는 걸리지
# 않는다 — 함수·상수 이름(`WinHttpOpen` 등)만.
NETWORK_PATTERNS = [
    ("WinHTTP", re.compile(r"\bWinHttp[A-Z]\w*"), "F-00.6 ③ (R7 S4)"),
    ("WinINet", re.compile(
        r"\bInternet(?:Open|OpenUrl|Connect|ReadFile|WriteFile|QueryDataAvailable|SetOption|CrackUrl|CloseHandle|GetConnectedState)\w*"
        r"|\bHttp(?:SendRequest|OpenRequest|QueryInfo|AddRequestHeaders)\w*"), "F-00.6 ③ (R7 S4)"),
    ("URLMon", re.compile(r"\bURLDownloadTo(?:File|CacheFile)\w*|\bURLOpen(?:Blocking|Pull|Push)?Stream\w*"), "F-00.6 ③ (R7 S4)"),
    ("그 밖 네트워크 길", re.compile(
        r"(?i:\b(?:winhttp|wininet|urlmon|ws2_32|dnsapi)\.dll\b)"
        r"|\bIWinHttpRequest\b|\bServerXMLHTTP\w*|\bXMLHTTP\b|\bIBackgroundCopy\w*|\bBackgroundCopyManager\b"
        r"|\bWeb::Http\b|\bWeb_Http\b|\bNetworking::Sockets\b|\bNetworking_Sockets\b"
        r"|\bDnsQuery\w*|\bgetaddrinfo\b|\bGetAddrInfo\w*"), "F-00.6 ③ (R7 S4 · S4-12)"),
]
# 허용 위치: (저장소 기준 경로, 패턴 이름, 사유) — 두 곳(앱이 스스로 하는 통신 F-00.6 ①·③ 의 각 한 파일).
NETWORK_ALLOWED = [
    ("crates/pcdeck-core/src/calendar/fetch.rs", "WinHTTP",
     "F-00.6 ③ 사용자가 넣은 구글 캘린더 비공개 주소 읽기 — 캘린더의 밖으로 나가는 HTTPS 유일한 파일 (R7 S4, SPEC-R7 §4.5)"),
    ("crates/pcdeck-core/src/update/fetch.rs", "WinHTTP",
     "F-00.6 ① 업데이트 확인 — 배포 전용 GitHub 저장소의 목록·설치 파일 읽기(허용 호스트 2개 상수) 유일한 파일 (R6 S4, SPEC-R6 §4.1)"),
]
# 소켓 만들기 — 제품 Rust 소스(src, tests 밖)에서 내 기기 전송 폴더에만.
STD_CONNECT = re.compile(r"\bTcpStream::connect\w*|\bUdpSocket::bind\b|\bTcpListener::bind\b|\bWSASocket[AW]?\b|\bWSAConnect\b"
                         r"|\bfrom_raw_socket\b")
STD_CONNECT_ALLOWED_DIR = "crates/pcdeck-core/src/peers/net/"
# 호출자 규칙(S4-08) — 운영 가져오기 이름은 그 모듈 폴더 안에만: (이름 정규식, 허용 폴더, 출력 이름).
CALLER_RULES = [
    (re.compile(r"\bSystemFetcher\b"), "crates/pcdeck-core/src/calendar/", "SystemFetcher"),
    # R6 S4: 업데이트 운영 전송자 — 업데이트 폴더(서비스) 밖에서 만들지 않는다(설정·배포처 상수를 거치지 않는 요청 금지)
    (re.compile(r"\bSystemTransport\b"), "crates/pcdeck-core/src/update/", "SystemTransport"),
]
# `windows` 기능 허용 목록(S4-12) — 네트워크 계열 기능은 이 둘만.
FEATURE_ALLOWED = {"Win32_Networking_WinSock", "Win32_Networking_WinHttp"}
NET_FEATURE = re.compile(r"Networking|Dns|Urlmon|BackgroundIntelligent|^Web")


def cargo_features(text):
    """Cargo.toml 의 `features = [ ... ]` 묶음 안 따옴표 이름들(주석 줄 제외). 반환 [(줄 번호, 이름)]."""
    out, inside = [], False
    for no, line in enumerate(text.splitlines(), 1):
        st = line.strip()
        if not inside and re.search(r"\bfeatures\s*=\s*\[", st) and not st.startswith("#"):
            inside = True
            st = st[st.index("[") + 1:]
        if inside:
            code = st.split("#", 1)[0]
            out.extend((no, m) for m in re.findall(r'"([A-Za-z0-9_\-]+)"', code))
            if "]" in code:
                inside = False
    return out


def scan_network(roots, base):
    """반환: (이름 묶음 [(경로, 줄, 패턴, 근거, 줄)], 소켓 만들기 [(경로, 줄, 줄)] — 허용 폴더 밖, 본 제품 Rust 파일 수,
    호출자 규칙 위반 [(경로, 줄, 줄)], 허용 밖 네트워크 기능 [(경로, 줄, 기능)])."""
    name_hits, sock_hits, n_product, caller_hits, feature_hits = [], [], 0, [], []
    for root in roots:
        if not root.exists():
            continue
        for path in iter_files(root):
            rel_path = path.relative_to(base) if path.is_relative_to(base) else path
            rel = rel_path.as_posix()
            text = path.read_text(encoding="utf-8", errors="replace")
            product_rs = path.suffix.lower() == ".rs" and is_product_rust_source(rel_path.parts)
            n_product += product_rs
            if path.name == "Cargo.toml":
                for no, feat in cargo_features(text):
                    if NET_FEATURE.search(feat) and feat not in FEATURE_ALLOWED:
                        feature_hits.append((rel, no, feat))
            for no, line in enumerate(text.splitlines(), 1):
                for name, rx, why in NETWORK_PATTERNS:
                    if rx.search(line):
                        name_hits.append((rel, no, name, why, line.strip()[:120]))
                if product_rs and not rel.startswith(STD_CONNECT_ALLOWED_DIR) and STD_CONNECT.search(line):
                    sock_hits.append((rel, no, line.strip()[:120]))
                if product_rs:
                    for rx, allowed_dir, _label in CALLER_RULES:
                        if not rel.startswith(allowed_dir) and rx.search(line):
                            caller_hits.append((rel, no, line.strip()[:120]))
    return name_hits, sock_hits, n_product, caller_hits, feature_hits


def network_report(result):
    """네트워크 묶음 결과를 출력하고 실패 여부를 돌려준다."""
    name_hits, sock_hits, n_product, caller_hits, feature_hits = result
    allowed = {(p, n) for p, n, _ in NETWORK_ALLOWED}
    bad = [h for h in name_hits if (h[0], h[2]) not in allowed]
    used = {(h[0], h[2]) for h in name_hits}
    print(f"네트워크 묶음(F-00.6 ③): 이름 패턴 {len(NETWORK_PATTERNS)}종 / 허용 위치 {len(NETWORK_ALLOWED)}곳 / "
          f"소켓 만들기 허용 폴더 {STD_CONNECT_ALLOWED_DIR} / 제품 Rust 소스 {n_product}개")
    for p, n, why in NETWORK_ALLOWED:
        if n_product and (p, n) not in used:
            print(f"[경고] 쓰이지 않는 네트워크 허용 항목: {p} {n} ({why})")
    failed = False
    if bad:
        failed = True
        print(f"[실패] 허용 위치 밖 네트워크 호출 {len(bad)}건:")
        for rel, no, name, why, line in bad:
            print(f"  {rel}:{no}  {name} ({why})  | {line}")
    else:
        print("[통과] 네트워크 호출(WinHTTP·WinINet·URLMon)은 허용 위치에만 (밖 0건)")
    if sock_hits:
        failed = True
        print(f"[실패] 내 기기 전송 폴더 밖 소켓 만들기 {len(sock_hits)}건:")
        for rel, no, line in sock_hits:
            print(f"  {rel}:{no}  소켓 만들기 (F-00.6)  | {line}")
    else:
        print("[통과] 제품 소스의 소켓 만들기는 내 기기 전송 폴더에만 (밖 0건)")
    if caller_hits:
        failed = True
        print(f"[실패] 모듈 폴더 밖 운영 가져오기·전송자 호출 {len(caller_hits)}건(S4-08):")
        for rel, no, line in caller_hits:
            print(f"  {rel}:{no}  운영 가져오기  | {line}")
    else:
        print("[통과] 운영 가져오기(SystemFetcher)는 캘린더 폴더 안에만 (밖 0건)")
        print("[통과] 업데이트 운영 전송자(SystemTransport)는 업데이트 폴더 안에만 (밖 0건)")
    if feature_hits:
        failed = True
        print(f"[실패] 허용 목록 밖 네트워크 계열 windows 기능 {len(feature_hits)}건(S4-12):")
        for rel, no, feat in feature_hits:
            print(f"  {rel}:{no}  {feat}")
    else:
        print(f"[통과] 네트워크 계열 windows 기능은 허용 목록({', '.join(sorted(FEATURE_ALLOWED))})에만")
    return failed


def network_controls():
    """네트워크 묶음의 음성·양성 대조군. 입력은 이 호출이 만든 임시 폴더에만 쓴다(끝나면 표준 라이브러리가 정리). 반환 0 = 기대대로."""
    results = []
    real_fetch = REPO_ROOT / NETWORK_ALLOWED[0][0]
    real_text = real_fetch.read_text(encoding="utf-8")
    with tempfile.TemporaryDirectory(prefix="pcdeck-tooltest-net-") as tmp:
        root = pathlib.Path(tmp)

        def write(case, rel, text):
            p = root / case / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text, encoding="utf-8", newline="\n")

        # 음성: 이름마다 다른 파일에서 (주석 안이어도)
        bodies = {
            "WinHTTP": "fn f() { let h = unsafe { WinHttpOpen(w!(\"x\"), 0, None, None, 0) }; }\n",
            "WinINet": "// HttpSendRequestW 로 보낸다\nfn f() { InternetOpenW(a, 0, b, c, 0); }\n",
            "URLMon": "fn f() { URLDownloadToFileW(None, u, p, 0, None); }\n",
        }
        for name, body in bodies.items():
            write(f"bad-{name}", "crates/pcdeck/src/sync/upload.rs", body)
        # 음성: 실제 fetch.rs 를 같은 폴더의 다른 파일로 옮김 / 앱 크레이트로 옮김
        write("moved-sibling", "crates/pcdeck-core/src/calendar/fetch2.rs", real_text)
        write("moved-app", "crates/pcdeck/src/net.rs", real_text)
        # 음성: 소켓 만들기 — 제품 소스(내 기기 전송 폴더 밖)
        write("sock-app", "crates/pcdeck/src/beacon.rs", "fn f() { let s = std::net::TcpStream::connect((ip, 443)); }\n")
        write("sock-core", "crates/pcdeck-core/src/calendar/raw.rs", "fn f() { let u = UdpSocket::bind(addr); }\n")
        # 양성: 허용 파일 그대로 · 비슷한 이름 · 내 기기 전송 폴더의 소켓 · 시험 폴더의 소켓
        write("allowed", NETWORK_ALLOWED[0][0], real_text)
        write("lookalike", "crates/pcdeck/src/a.rs",
              "// WinHTTP 는 글로 쓴다. Win32_Networking_WinHttp 는 기능 이름이다.\nfn MyWinHttpOpenLike() {}\nlet internet = 1;\n")
        write("lookalike", "crates/pcdeck-core/Cargo.toml", '  "Win32_Networking_WinHttp",\n')
        write("sock-peers", "crates/pcdeck-core/src/peers/net/tcp.rs", "fn f() { TcpStream::connect_timeout(&a, t); }\n")
        write("sock-tests", "crates/pcdeck-core/tests/net_harness.rs", "fn f() { let u = UdpSocket::bind(addr); }\n")
        cases = [(f"bad-{n}", True, n) for n in bodies] + [
            ("moved-sibling", True, "WinHTTP"), ("moved-app", True, "WinHTTP"),
            ("sock-app", True, "socket"), ("sock-core", True, "socket"),
            ("allowed", False, None), ("lookalike", False, None), ("sock-peers", False, None), ("sock-tests", False, None),
        ]
        allowed = {(p, n) for p, n, _ in NETWORK_ALLOWED}
        # S4-12·S4-08 대조군: DLL 이름 문자열 동적 적재 · 허용 밖 네트워크 기능 · 캘린더 폴더 밖 운영 가져오기
        write("bad-dllname", "crates/pcdeck/src/load.rs", 'fn f() { LoadLibraryExW(w!("WinHTTP.dll"), None, 0); }\n')
        write("bad-feature", "crates/pcdeck/Cargo.toml", 'windows = { workspace = true, features = [\n  "Win32_Foundation",\n  "Web_Http",\n] }\n')
        write("bad-caller", "crates/pcdeck/src/cal.rs", "fn f() { let mut f = SystemFetcher; }\n")
        write("ok-feature", "crates/pcdeck/Cargo.toml",
              '# 허용 목록 안 기능만 ("Win32_Networking_WinSock" 처럼 주석 안 이름은 보지 않는다)\nwindows = { workspace = true, features = [\n  "Win32_Networking_WinHttp", # 캘린더\n  "Win32_NetworkManagement_IpHelper",\n] }\n')
        cases += [("bad-dllname", True, "그 밖 네트워크 길"), ("bad-feature", True, "feature"), ("bad-caller", True, "caller"),
                  ("ok-feature", False, None)]
        # R6 S4 대조군: 업데이트 전송자 파일을 제자리 → 통과, 다른 폴더로 옮김 → 검출, 업데이트 폴더 밖 운영 전송자 → 검출
        update_rel = NETWORK_ALLOWED[1][0]
        update_text = (REPO_ROOT / update_rel).read_text(encoding="utf-8")
        write("allowed-update", update_rel, update_text)
        write("moved-update", "crates/pcdeck-core/src/settings/net.rs", update_text)
        write("bad-caller-update", "crates/pcdeck/src/app/upd.rs", "fn f() { let t = SystemTransport::new(); }\n")
        write("ok-caller-update", "crates/pcdeck-core/src/update/service.rs", "fn f() { let t = super::fetch::SystemTransport::new(); }\n")
        cases += [("allowed-update", False, None), ("moved-update", True, "WinHTTP"), ("bad-caller-update", True, "caller"),
                  ("ok-caller-update", False, None)]
        for case, expect_hit, want in cases:
            names, socks, _, callers, feats = scan_network([root / case], root / case)
            bad = [h for h in names if (h[0], h[2]) not in allowed]
            hit = bool(bad or socks or callers or feats)
            if want == "feature":
                hit = bool(feats)
            elif want == "caller":
                hit = bool(callers)
            if expect_hit and want and want not in ("socket", "feature", "caller"):
                hit = any(h[2] == want for h in bad)
            if expect_hit and want == "socket":
                hit = bool(socks)
            results.append((f"네트워크 {case}", expect_hit, hit, (bad + socks)[:2]))
    # 실제 저장소 그대로는 통과(양성)
    names, socks, _, callers, feats = scan_network([REPO_ROOT / r for r in DEFAULT_ROOTS], REPO_ROOT)
    bad = [h for h in names if (h[0], h[2]) not in {(p, n) for p, n, _ in NETWORK_ALLOWED}]
    results.append(("네트워크 실제 저장소", False, bool(bad or socks or callers or feats), (bad + socks + callers + feats)[:2]))
    for allowed_rel, _n, _why in NETWORK_ALLOWED:
        results.append((f"네트워크 허용 파일이 실제로 쓰임 {allowed_rel}", True, any(h[0] == allowed_rel for h in names), []))
    bad_n = 0
    print("네트워크 대조군 (임시 폴더 — 끝나면 정리):")
    for label, want, got, detail in results:
        ok = want == got
        bad_n += 0 if ok else 1
        print(f"  [{'통과' if ok else '실패'}] {label}: 기대={'검출' if want else '통과'} 실제={'검출' if got else '통과'} {detail}")
    print(f"[{'통과' if bad_n == 0 else '실패'}] 네트워크 대조군 {len(results) - bad_n}/{len(results)}")
    return 0 if bad_n == 0 else 1


def is_peers_source(rel):
    """내 기기 소스인가(저장소 기준 슬래시 경로)."""
    return bool(PEERS_SCOPE.match(rel))


def scan_peers_rules(roots, base):
    """반환: (내 기기 금지 호출 [(경로, 줄, 규칙, 근거, 줄)], 하드웨어 조회 [(경로, 줄, 줄)] — 허용 파일 제외,
    내 기기 → 허용 파일 호출 [(경로, 줄, 줄)], 본 내 기기 파일 수, 본 제품 Rust 파일 수, 쓰인 허용 파일 집합)."""
    peers_hits, hw_hits, reach_hits, used_allowed = [], [], [], set()
    n_peers = n_product = 0
    for root in roots:
        if not root.exists():
            continue
        for path in iter_files(root):
            if path.suffix.lower() != ".rs":
                continue
            rel_path = path.relative_to(base) if path.is_relative_to(base) else path
            rel = rel_path.as_posix()
            if not is_product_rust_source(rel_path.parts):
                continue
            n_product += 1
            peers = is_peers_source(rel)
            n_peers += peers
            lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
            for no, line in enumerate(lines, 1):
                if HARDWARE_ID.search(line):
                    if rel in HARDWARE_ALLOWED and not peers:
                        used_allowed.add(rel)
                    else:
                        hw_hits.append((rel, no, line.strip()[:120]))
                if not peers:
                    continue
                for name, rx, why in PEERS_PATTERNS:
                    if rx.search(line):
                        peers_hits.append((rel, no, name, why, line.strip()[:120]))
                if PEERS_REACH.search(line):
                    reach_hits.append((rel, no, line.strip()[:120]))
    return peers_hits, hw_hits, reach_hits, n_peers, n_product, used_allowed


def peers_report(result):
    """내 기기 규칙 결과를 출력하고 실패 여부를 돌려준다."""
    peers_hits, hw_hits, reach_hits, n_peers, n_product, used_allowed = result
    print(f"내 기기 규칙(G-6·AC-37): 내 기기 소스 {n_peers}개 / 제품 Rust 소스 {n_product}개 / 하드웨어 허용 파일 {len(HARDWARE_ALLOWED)}곳")
    for p, why in HARDWARE_ALLOWED.items():
        if n_product and p not in used_allowed:
            print(f"[경고] 쓰이지 않는 하드웨어 허용 항목: {p} ({why})")
    bad = False
    if peers_hits:
        bad = True
        print(f"[실패] 내 기기 소스의 금지 호출 {len(peers_hits)}건:")
        for rel, no, name, why, line in peers_hits:
            print(f"  {rel}:{no}  {name} ({why})  | {line}")
    else:
        print("[통과] 내 기기 소스의 화면 캡처·입력 주입·프로세스 생성 0건")
    if hw_hits:
        bad = True
        print(f"[실패] 하드웨어 식별 조회 {len(hw_hits)}건(허용 파일 밖 또는 내 기기 소스):")
        for rel, no, line in hw_hits:
            print(f"  {rel}:{no}  하드웨어 식별 조회 (AC-37)  | {line}")
    else:
        print("[통과] 하드웨어 식별 조회는 허용 파일에만 (내 기기 소스 0건)")
    if reach_hits:
        bad = True
        print(f"[실패] 내 기기 소스가 하드웨어 허용 파일을 부름 {len(reach_hits)}건:")
        for rel, no, line in reach_hits:
            print(f"  {rel}:{no}  허용 파일 호출 (AC-37)  | {line}")
    else:
        print("[통과] 내 기기 소스는 하드웨어 허용 파일을 부르지 않음")
    return bad


# ---- fake-judge (R2c-T1) ----
# 소스에서 기능 전용으로만 나와야 하는 이름. 값은 crates/pcdeck-core/src/modes/clearance/fake_judge.rs 와 맞춘다.
FAKE_JUDGE_SOURCE = re.compile(r"\bfake_judge\w*|PCDECK_FAKE_JUDGE_BUILD")
FAKE_JUDGE_GATE = re.compile(r'^#\[cfg\(\s*feature\s*=\s*"fake-judge"\s*\)\]')
# 통째로 기능 전용인 파일(저장소 기준 — 슬래시). `mod` 줄의 문지기는 소스 검사가 따로 본다.
FAKE_JUDGE_FILES = {"crates/pcdeck-core/src/modes/clearance/fake_judge.rs"}
# release 결과물 바이트에서 찾을 문자열
FAKE_JUDGE_BINARY = [b"PCDECK_FAKE_JUDGE_BUILD", b"fake_judge"]
# R6 S5: 설치기도 결과물 검사 대상(설치기 안에 담긴 앱 바이트도 함께 훑는다). 소스 검사는 crates/ 아래라 설치기 크레이트가
# 이미 들어 있다(네트워크 이름·소켓·금지 호출 — 설치기는 허용 위치 0곳).
DEFAULT_EXES = ["target/release/pcdeck.exe", "target/release/pcdeck-setup.exe"]
FAKE_JUDGE_WORK = pathlib.Path(tempfile.gettempdir()) / "pcdeck-tooltest" / "fake-judge"


def is_product_rust_source(rel_parts):
    """crates 아래 src 의 .rs 이고 tests 폴더 밖인가 (rel_parts = 루트 기준 경로 조각)."""
    return "src" in rel_parts and "tests" not in rel_parts


def scan_fake_judge_source(roots, base):
    """반환: [(상대 경로, 줄 번호, 줄 내용)] — 문지기 없는 fake-judge 이름."""
    hits = []
    for root in roots:
        if not root.exists():
            continue
        for path in iter_files(root):
            if path.suffix.lower() != ".rs":
                continue
            rel_path = path.relative_to(base) if path.is_relative_to(base) else path
            rel = rel_path.as_posix()
            if not is_product_rust_source(rel_path.parts) or rel in FAKE_JUDGE_FILES:
                continue
            lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
            for i, line in enumerate(lines):
                s = line.strip()
                if s.startswith("//") or not FAKE_JUDGE_SOURCE.search(s):
                    continue
                prev = lines[i - 1].strip() if i > 0 else ""
                if FAKE_JUDGE_GATE.match(s) or FAKE_JUDGE_GATE.match(prev):
                    continue
                hits.append((rel, i + 1, s[:120]))
    return hits


def scan_fake_judge_binaries(exes):
    """반환: (검사한 파일 목록, 없는 파일 목록, [(파일, 찾은 문자열)])."""
    checked, missing, hits = [], [], []
    for exe in exes:
        if not exe.is_file():
            missing.append(exe)
            continue
        data = exe.read_bytes()
        checked.append(exe)
        for needle in FAKE_JUDGE_BINARY:
            if needle in data:
                hits.append((exe, needle.decode("ascii")))
    return checked, missing, hits


def fake_judge_controls():
    """fake-judge 검사의 음성·양성 대조군. 반환 0 = 대조군 모두 기대대로."""
    work = FAKE_JUDGE_WORK
    results = []

    def write(rel, text):
        p = work / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text, encoding="utf-8", newline="\n")

    # 1. 문지기 없는 시험 생성자 호출 (음성 — 걸려야 함)
    write("ungated/crates/x/src/lib.rs",
          "fn f() -> u32 {\n    let c = fake_judge_clearance(1, 2, ProtectAction::Close);\n    c.pid()\n}\n")
    # 2. 실제 clearance.rs 에서 `pub mod fake_judge;` 의 문지기만 지운 복사본 (음성 — 걸려야 함)
    real = REPO_ROOT / "crates" / "pcdeck-core" / "src" / "modes" / "clearance.rs"
    text = real.read_text(encoding="utf-8")
    stripped = text.replace('#[cfg(feature = "fake-judge")]\npub mod fake_judge;', "pub mod fake_judge;", 1)
    write("strippedgate/crates/pcdeck-core/src/modes/clearance.rs", stripped)
    # 3. 문지기 있는 쓰임 (양성 — 통과해야 함)
    write("gated/crates/x/src/lib.rs",
          '#[cfg(feature = "fake-judge")]\nuse a::fake_judge::fake_judge_from_outcome as f;\n'
          "// 주석 안의 fake_judge 는 보지 않는다\n")
    for name, expect_hit in [("ungated", True), ("strippedgate", True), ("gated", False)]:
        hits = scan_fake_judge_source([work / name], work / name)
        results.append((f"소스 {name}", expect_hit, bool(hits), hits[:2]))
    if stripped == text:
        results.append(("clearance.rs 문지기 찾기", True, False, ["문지기 줄 모양이 바뀜 — 대조군 갱신 필요"]))

    # 4. 표시 문자열이 든 가짜 결과물 (음성) / 깨끗한 가짜 결과물 (양성)
    work.mkdir(parents=True, exist_ok=True)
    (work / "with-marker.exe").write_bytes(b"MZ" + b"\0" * 64 + b"PCDECK_FAKE_JUDGE_BUILD" + b"\0" * 16)
    (work / "clean.exe").write_bytes(b"MZ" + b"\0" * 64 + b"PCDECK_REAL_BUILD" + b"\0" * 16)
    for name, expect_hit in [("with-marker.exe", True), ("clean.exe", False)]:
        _, _, hits = scan_fake_judge_binaries([work / name])
        results.append((f"결과물 {name}", expect_hit, bool(hits), [h[1] for h in hits]))

    bad = 0
    print(f"fake-judge 대조군 ({work.as_posix()}):")
    for label, want, got, detail in results:
        ok = want == got
        bad += 0 if ok else 1
        print(f"  [{'통과' if ok else '실패'}] {label}: 기대={'검출' if want else '통과'} 실제={'검출' if got else '통과'} {detail}")
    print(f"[{'통과' if bad == 0 else '실패'}] fake-judge 대조군 {len(results) - bad}/{len(results)}")
    return 0 if bad == 0 else 1


# ---- 시험 전용 기능 test-vectors · test-loopback (R5-T4, PAIRING-SPEC §4.6 ②·§19) ----
# fake-judge 와 같은 방식: 소스에서는 기능 문지기(윗줄 #[cfg(feature = "…")]) 안에서만 이름이 나오고, release 결과물에는 표시
# 문자열이 없어야 한다. 표시 문자열은 늘 링크되는 settings/defs.rs 의 peer_port 검사 함수가 기능 빌드에서만 남긴다.
# fake-judge 와 다른 점 하나: src 안 단위 시험 모듈(`#[cfg(test)]` 바로 다음 줄이 `mod …` 인 곳부터 파일 끝 — 끝에 두는 관례)은
# 보지 않는다(cng.rs 의 단위 시험이 시험 벡터 함수를 부른다 — 시험 빌드에만 있는 코드). 한계: 그 모듈 뒤에 제품 코드를 더 두는
# 파일은 그 부분을 보지 못한다(지금 peers/ 에는 없음).
TEST_FEATURES = [
    {
        "feature": "test-vectors",
        "source": re.compile(
            r"\btest_vector_\w+|\bmeasure_raw_peer_import\b|\bmeasure_generate_bits\b|\btest_tag\b"
            r"|PCDECK_TEST_VECTORS_BUILD|\bTEST_VECTORS_BUILD_MARKER\b"
        ),
        "gate": re.compile(r'^#\[cfg\(\s*feature\s*=\s*"test-vectors"\s*\)\]'),
        "binary": [b"PCDECK_TEST_VECTORS_BUILD"],
        # 대조군: 실제 파일에서 이 문지기 한 줄을 지운 복사본은 걸려야 한다
        "strip_file": "crates/pcdeck-core/src/peers/crypto/cng.rs",
        "strip_line": '    #[cfg(feature = "test-vectors")]\n    pub fn test_vector_from_scalar',
        "strip_into": "    pub fn test_vector_from_scalar",
        "ungated": "fn f() {\n    let k = X25519KeyPair::test_vector_from_scalar(&[0u8; 32]);\n}\n",
        "gated": '#[cfg(feature = "test-vectors")]\npub fn test_vector_new() {}\n// 주석 안의 test_vector_x 는 보지 않는다\n'
                 "#[cfg(test)]\nmod tests {\n    fn t() { let _ = test_vector_from_scalar(); }\n}\n",
    },
    {
        "feature": "test-loopback",
        # R5-T7c 확장: 앱의 test-loopback 경로(앱 `test-loopback` 기능 → 시험 모드에서만 루프백 서비스 시작)도 잡는다 —
        #   소스: 코어 주입 시작 `start_with(`·하네스 모듈 경로(`net::harness`)·루프백 주변·인스턴스 주소 함수·앱 모듈 `peers_loopback`·
        #         앱 표시 문자열. 앱의 `crate::harness::` (시험 제어 로그 — 다른 모듈)는 `net::harness` 꼴이 아니라 걸리지 않는다.
        #   결과물: 앱 표시 문자열 PCDECK_APP_TEST_LOOPBACK_BUILD(시작 기록 줄에 실려 기능 빌드 결과물에 남는다).
        "source": re.compile(
            r"\bTEST_LOOPBACK\b|PCDECK_TEST_LOOPBACK_BUILD|\bTEST_LOOPBACK_BUILD_MARKER\b"
            r"|\bstart_with\(|\bnet::harness\b|\bLoopbackEnv\b|\binstance_ip\b|\bpeers_loopback\b"
            r"|PCDECK_APP_TEST_LOOPBACK_BUILD|\bAPP_TEST_LOOPBACK_BUILD_MARKER\b"
        ),
        "gate": re.compile(r'^#\[cfg\(\s*feature\s*=\s*"test-loopback"\s*\)\]'),
        "binary": [b"PCDECK_TEST_LOOPBACK_BUILD", b"PCDECK_APP_TEST_LOOPBACK_BUILD"],
        # 통째로 기능 전용인 파일(저장소 기준 — 슬래시). 그 파일을 끌어들이는 `mod` 줄은 위 이름 규칙(`peers_loopback`)이나
        # 코어 net/mod.rs 의 문지기로 따로 지켜진다.
        "files": {
            "crates/pcdeck-core/src/peers/net/harness.rs",
            "crates/pcdeck/src/app/startup/peers_loopback.rs",
        },
        "strip_file": "crates/pcdeck-core/src/peers/addr.rs",
        "strip_line": '    #[cfg(feature = "test-loopback")]\n    pub const TEST_LOOPBACK',
        "strip_into": "    pub const TEST_LOOPBACK",
        "ungated": "fn f() -> P {\n    P::TEST_LOOPBACK\n}\n",
        "gated": '#[cfg(feature = "test-loopback")]\npub const TEST_LOOPBACK: u8 = 1;\n',
        # 앱 경로 대조군(R5-T7c): 실제 startup.rs 에서 문지기 한 줄을 지운 복사본, 문지기 없는 앱 쪽 이름 사용들은 걸려야 한다
        "app_strip_file": "crates/pcdeck/src/app/startup.rs",
        "app_strip_line": '    #[cfg(feature = "test-loopback")]\n    let started: PeersStart',
        "app_strip_into": "    let started: PeersStart",
        "app_ungated": [
            "fn f(h: &H) {\n    let s = peers_loopback::start(h, i);\n}\n",
            "fn f(h: &H) {\n    let s = PeerService::start_with(h, deps);\n}\n",
            "fn f() {\n    let e = LoopbackEnv::new(ip, vec![]);\n}\n",
            "use pcdeck_core::peers::net::harness;\n",
            "fn f() {\n    log(\"PCDECK_APP_TEST_LOOPBACK_BUILD\");\n}\n",
        ],
        "app_gated": '#[cfg(feature = "test-loopback")]\nmod peers_loopback;\nuse crate::harness::Control;\n'
                     "fn g() {\n    let s = PeerService::start_with_info(h, n, i);\n}\n",
    },
    {
        # R7 S4: 캘린더 작업 스레드에 가짜 가져오기·시계·시간대를 넣는 생성자(SPEC-R7 §4.7 6). 표시 문자열 자리 = settings/defs.rs 의
        # calendar_google_enabled 검사 함수(늘 링크됨).
        "feature": "test-calendar",
        "source": re.compile(r"\bstart_injected\b|\bprobe_setup\b|\bfetch_text\b|PCDECK_TEST_CALENDAR_BUILD|\bTEST_CALENDAR_BUILD_MARKER\b"),
        "gate": re.compile(r'^#\[cfg\(\s*feature\s*=\s*"test-calendar"\s*\)\]'),
        "binary": [b"PCDECK_TEST_CALENDAR_BUILD"],
        "strip_file": "crates/pcdeck-core/src/calendar/service.rs",
        "strip_line": '    #[cfg(feature = "test-calendar")]\n    pub fn start_injected(',
        "strip_into": "    pub fn start_injected(",
        "ungated": "fn f(h: &H) {\n    let c = CalendarHandle::start_injected(h, true, f, c, z, o, n);\n}\n",
        "gated": '#[cfg(feature = "test-calendar")]\npub fn start_injected() {}\n// 주석 안의 start_injected 는 보지 않는다\n',
    },
    {
        # R6 S4: 업데이트 채널의 시험 공개 키·시험 키링·주입 생성자·보내지 않는 옵션 확인(SPEC-R6 §3-2·§3-4 `[M-7]`). 표시 문자열 자리 =
        # settings/defs.rs 의 update_check_enabled 검사 함수(늘 링크됨). 시험 공개 키 65바이트 원문의 결과물 검사는 S1 build_release 몫.
        "feature": "test-keys",
        "source": re.compile(r"\bTEST_PUBLIC_KEY\b|\bfor_test\b|\bstart_test_seam\b|\bprobe_options\b|PCDECK_TEST_KEYS_BUILD|\bTEST_KEYS_BUILD_MARKER\b"),
        "gate": re.compile(r'^#\[cfg\(\s*feature\s*=\s*"test-keys"\s*\)\]'),
        "binary": [b"PCDECK_TEST_KEYS_BUILD"],
        "strip_file": "crates/pcdeck-core/src/update/service.rs",
        "strip_line": '    #[cfg(feature = "test-keys")]\n    pub fn start_test_seam(',
        "strip_into": "    pub fn start_test_seam(",
        "ungated": "fn f(h: &H) {\n    let u = UpdateHandle::start_test_seam(h, true, s, n);\n    let k = Keyring::for_test(&[TEST_PUBLIC_KEY]);\n}\n",
        "gated": '#[cfg(feature = "test-keys")]\npub fn start_test_seam() {}\n// 주석 안의 TEST_PUBLIC_KEY 는 보지 않는다\n',
    },
    {
        # R6 S8: 개발 전용 크레이트 `pcdeck-release`(서명 도구 — 배포물·설치기에 없음)의 시험 기능 `test-pass`(S7-RESULT §6-4 제안).
        # 켜면 서명 암호를 콘솔 대신 환경 변수에서 받는다 — 기능 게이트 밖에 이 경로가 나오면 서명 키 암호가 환경 변수로 흐르는
        # 빌드가 기본 빌드에 섞인다는 뜻이다. 소스: 환경 변수 이름 상수 3개·표시 문자열 상수·환경 변수 읽기 함수·환경 변수 이름 원문.
        # 결과물: 환경 변수 이름 원문(`PCDECK_RELEASE_TEST_PASS` — 표시 문자열 `…_BUILD` 와 확인 변수 `…_CONFIRM` 의 앞부분이라 셋 다
        # 잡는다). 기본 검사 대상 결과물(앱·설치기)은 이 크레이트를 링크하지 않으므로 늘 0건이어야 한다 — 서명 도구 결과물은
        # `publish_release.py` 가 따로 `build-info` 로 확인한다(기본 빌드 = `test-pass: off`).
        "feature": "test-pass",
        "source": re.compile(
            r"\bTEST_PASS_ENV\b|\bTEST_PASS_CONFIRM_ENV\b|\bTEST_CONFIRM_ENV\b|\bTEST_PASS_BUILD_MARKER\b"
            r"|\btest_env\b|PCDECK_RELEASE_TEST_PASS"
        ),
        "gate": re.compile(r'^#\[cfg\(\s*feature\s*=\s*"test-pass"\s*\)\]'),
        "binary": [b"PCDECK_RELEASE_TEST_PASS"],
        "strip_file": "crates/pcdeck-release/src/console.rs",
        "strip_line": '#[cfg(feature = "test-pass")]\npub const TEST_PASS_ENV',
        "strip_into": "pub const TEST_PASS_ENV",
        "ungated": "fn f() {\n    let p = test_env(TEST_PASS_ENV);\n}\n",
        "gated": '#[cfg(feature = "test-pass")]\npub const TEST_PASS_ENV: &str = "PCDECK_RELEASE_TEST_PASS";\n'
                 "// 주석 안의 TEST_PASS_ENV 는 보지 않는다\n"
                 "#[cfg(test)]\nmod tests {\n    fn t() { let _ = test_env(TEST_PASS_ENV); }\n}\n",
    },
]
TEST_FEATURES_WORK = pathlib.Path(tempfile.gettempdir()) / "pcdeck-tooltest" / "test-features"


def scan_feature_source(roots, base, spec):
    """반환: [(상대 경로, 줄 번호, 줄 내용)] — 문지기 없는 기능 전용 이름(단위 시험 모듈 아래는 보지 않음)."""
    hits = []
    for root in roots:
        if not root.exists():
            continue
        for path in iter_files(root):
            if path.suffix.lower() != ".rs":
                continue
            rel_path = path.relative_to(base) if path.is_relative_to(base) else path
            if not is_product_rust_source(rel_path.parts):
                continue
            if rel_path.as_posix() in spec.get("files", ()):
                continue  # 통째로 기능 전용(그 파일의 `mod` 줄이 문지기를 갖는다)
            lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
            for i, line in enumerate(lines):
                s = line.strip()
                nxt = lines[i + 1].strip() if i + 1 < len(lines) else ""
                if s == "#[cfg(test)]" and (nxt.startswith("mod ") or nxt.startswith("pub mod ")):
                    break  # 파일 끝의 단위 시험 모듈(관례) — 그 아래는 시험 빌드에만 있다
                if s.startswith("//") or not spec["source"].search(s):
                    continue
                prev = lines[i - 1].strip() if i > 0 else ""
                if spec["gate"].match(s) or spec["gate"].match(prev):
                    continue
                hits.append((rel_path.as_posix(), i + 1, s[:120]))
    return hits


def scan_feature_binaries(exes, spec):
    """반환: (검사한 파일 목록, 없는 파일 목록, [(파일, 찾은 문자열)])."""
    checked, missing, hits = [], [], []
    for exe in exes:
        if not exe.is_file():
            missing.append(exe)
            continue
        data = exe.read_bytes()
        checked.append(exe)
        for needle in spec["binary"]:
            if needle in data:
                hits.append((exe, needle.decode("ascii")))
    return checked, missing, hits


def feature_report(spec, src_hits, checked, missing, bin_hits, base):
    """기능 하나의 검사 결과를 출력하고 실패 여부를 돌려준다(fake_judge_report 와 같은 꼴)."""
    name = spec["feature"]

    def show(p):
        return p.relative_to(base).as_posix() if p.is_relative_to(base) else p.as_posix()

    for m in missing:
        print(f"[경고] {name} 결과물 검사: 파일 없음 {show(m)} (release 빌드 뒤에 다시 돌린다)")
    if src_hits:
        print(f"[실패] 문지기(#[cfg(feature = \"{name}\")]) 없는 {name} 이름 {len(src_hits)}건:")
        for rel, no, line in src_hits:
            print(f"  {rel}:{no}  {name} (R5-T4)  | {line}")
    else:
        print(f"[통과] 비시험 소스의 {name} 이름은 모두 기능 문지기 안 (0건)")
    if bin_hits:
        print(f"[실패] 결과물에 {name} 흔적 {len(bin_hits)}건:")
        for exe, needle in bin_hits:
            print(f"  {show(exe)}  {needle}")
    elif checked:
        print(f"[통과] 결과물 {name} 흔적 0건: {', '.join(show(c) for c in checked)}")
    return bool(src_hits or bin_hits)


def app_feature_controls(spec, results):
    """앱 경로 대조군(R5-T7c): 실제 startup.rs 문지기 지운 복사본 · 문지기 없는 앱 쪽 이름 사용 → 검출, 문지기 있는 입력 → 통과,
    통째 허용 파일은 그 경로에서만 통과(같은 내용을 다른 경로에 두면 검출), 앱 표시만 든 결과물 → 검출.
    입력은 이 호출이 만든 임시 폴더(`TemporaryDirectory` — 끝나면 표준 라이브러리가 정리)에만 쓴다 — %TEMP% 에 새 잔여 0."""
    name = spec["feature"]
    with tempfile.TemporaryDirectory(prefix="pcdeck-tooltest-app-") as tmp:
        root = pathlib.Path(tmp)

        def write(rel, text):
            p = root / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text, encoding="utf-8", newline="\n")

        app_real = REPO_ROOT / spec["app_strip_file"]
        app_text = app_real.read_text(encoding="utf-8")
        app_stripped = app_text.replace(spec["app_strip_line"], spec["app_strip_into"], 1)
        write("app-strippedgate/" + spec["app_strip_file"], app_stripped)
        for k, body in enumerate(spec["app_ungated"]):
            write(f"app-ungated-{k}/crates/pcdeck/src/lib.rs", body)
        write("app-gated/crates/pcdeck/src/lib.rs", spec["app_gated"])
        app_cases = [("app-strippedgate", True)] + [(f"app-ungated-{k}", True) for k in range(len(spec["app_ungated"]))]
        app_cases.append(("app-gated", False))
        for f in sorted(spec.get("files", ())):
            body = (REPO_ROOT / f).read_text(encoding="utf-8")
            tag = pathlib.PurePosixPath(f).stem
            write(f"app-file-{tag}/{f}", body)
            write(f"app-file-moved-{tag}/crates/x/src/moved.rs", body)
            app_cases += [(f"app-file-{tag}", False), (f"app-file-moved-{tag}", True)]
        for case, expect_hit in app_cases:
            hits = scan_feature_source([root / case], root / case, spec)
            results.append((f"{name} 소스 {case}", expect_hit, bool(hits), hits[:2]))
        app_hits = scan_feature_source([app_real.parent], REPO_ROOT, spec)
        results.append((f"{name} 소스 실제 {app_real.parent.relative_to(REPO_ROOT).as_posix()}/", False, bool(app_hits), app_hits[:2]))
        if app_stripped == app_text:
            results.append((f"{name} 앱 문지기 찾기", True, False, ["앱 문지기 줄 모양이 바뀜 — 대조군 갱신 필요"]))
        for k, marker in enumerate(spec["binary"][1:], start=1):
            # 표시 문자열 하나만 든 결과물도 걸린다(앱 표시만 남은 경우)
            exe = root / f"with-marker-{k}.exe"
            exe.write_bytes(b"MZ" + b"\0" * 64 + marker + b"\0" * 16)
            _, _, hits = scan_feature_binaries([exe], spec)
            results.append((f"{name} 결과물 {exe.name}", True, bool(hits), [h[1] for h in hits]))


def test_feature_controls():
    """test-vectors·test-loopback 검사의 음성·양성 대조군. 반환 0 = 대조군 모두 기대대로."""
    work = TEST_FEATURES_WORK
    results = []
    for spec in TEST_FEATURES:
        name = spec["feature"]
        fwork = work / name

        def write(rel, text):
            p = fwork / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text, encoding="utf-8", newline="\n")

        write("ungated/crates/x/src/lib.rs", spec["ungated"])
        real = REPO_ROOT / spec["strip_file"]
        text = real.read_text(encoding="utf-8")
        stripped = text.replace(spec["strip_line"], spec["strip_into"], 1)
        write("strippedgate/" + spec["strip_file"], stripped)
        write("gated/crates/x/src/lib.rs", spec["gated"])
        for case, expect_hit in [("ungated", True), ("strippedgate", True), ("gated", False)]:
            hits = scan_feature_source([fwork / case], fwork / case, spec)
            results.append((f"{name} 소스 {case}", expect_hit, bool(hits), hits[:2]))
        # 실제 저장소 폴더 그대로는 통과해야 한다(양성 — 그 파일이 든 폴더 전체)
        hits = scan_feature_source([real.parent], REPO_ROOT, spec)
        results.append((f"{name} 소스 실제 {real.parent.relative_to(REPO_ROOT).as_posix()}/", False, bool(hits), hits[:2]))
        if stripped == text:
            results.append((f"{name} 문지기 찾기", True, False, ["문지기 줄 모양이 바뀜 — 대조군 갱신 필요"]))
        if "app_strip_file" in spec:
            app_feature_controls(spec, results)
        fwork.mkdir(parents=True, exist_ok=True)
        (fwork / "with-marker.exe").write_bytes(b"MZ" + b"\0" * 64 + spec["binary"][0] + b"\0" * 16)
        (fwork / "clean.exe").write_bytes(b"MZ" + b"\0" * 64 + b"PCDECK_REAL_BUILD" + b"\0" * 16)
        for exe, expect_hit in [("with-marker.exe", True), ("clean.exe", False)]:
            _, _, hits = scan_feature_binaries([fwork / exe], spec)
            results.append((f"{name} 결과물 {exe}", expect_hit, bool(hits), [h[1] for h in hits]))

    bad = 0
    print(f"시험 전용 기능 대조군 ({work.as_posix()}):")
    for label, want, got, detail in results:
        ok = want == got
        bad += 0 if ok else 1
        print(f"  [{'통과' if ok else '실패'}] {label}: 기대={'검출' if want else '통과'} 실제={'검출' if got else '통과'} {detail}")
    print(f"[{'통과' if bad == 0 else '실패'}] 시험 전용 기능 대조군 {len(results) - bad}/{len(results)}")
    return 0 if bad == 0 else 1


def iter_files(root):
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(d for d in dirnames if d not in SKIP_DIRS)
        for name in sorted(filenames):
            path = pathlib.Path(dirpath) / name
            if path.suffix.lower() in SUFFIXES:
                yield path


def scan(roots, base):
    """반환: [(상대 경로, 줄 번호, 패턴 이름, 근거, 줄 내용)]"""
    hits = []
    for root in roots:
        if not root.exists():
            continue
        for path in iter_files(root):
            try:
                text = path.read_text(encoding="utf-8", errors="replace")
            except OSError as e:
                raise RuntimeError(f"읽기 실패 {path}: {e}")
            rel = path.relative_to(base).as_posix() if path.is_relative_to(base) else path.as_posix()
            for no, line in enumerate(text.splitlines(), 1):
                for name, rx, why in PATTERNS:
                    if rx.search(line):
                        hits.append((rel, no, name, why, line.strip()[:120]))
    return hits


def main(argv=None):
    ap = argparse.ArgumentParser(description="금지 호출 검색 (F-00.1, F-00.16)")
    ap.add_argument("--root", help="이 폴더 전체를 검색 (기본: 저장소의 crates/, ui/)")
    ap.add_argument("--exe", action="append", default=[], help="fake-judge 흔적을 찾을 결과물 (여러 번 가능)")
    ap.add_argument("--fake-judge-controls", action="store_true", help="fake-judge 검사의 음성·양성 대조군만 실행")
    ap.add_argument("--test-feature-controls", action="store_true",
                    help="test-vectors·test-loopback·test-calendar·test-keys·test-pass 검사의 음성·양성 대조군만 실행")
    ap.add_argument("--network-controls", action="store_true", help="네트워크 묶음(R7 S4)의 음성·양성 대조군만 실행")
    args = ap.parse_args(argv)

    if args.network_controls:
        try:
            return network_controls()
        except OSError as e:
            print(f"[오류] 대조군 실행 실패: {e}", file=sys.stderr)
            return 2

    if args.fake_judge_controls:
        try:
            return fake_judge_controls()
        except OSError as e:
            print(f"[오류] 대조군 실행 실패: {e}", file=sys.stderr)
            return 2
    if args.test_feature_controls:
        try:
            return test_feature_controls()
        except OSError as e:
            print(f"[오류] 대조군 실행 실패: {e}", file=sys.stderr)
            return 2

    if args.root:
        base = pathlib.Path(args.root).resolve()
        if not base.is_dir():
            print(f"[오류] 폴더가 없음: {base}", file=sys.stderr)
            return 2
        roots = [base]
    else:
        base = REPO_ROOT
        roots = [REPO_ROOT / r for r in DEFAULT_ROOTS]

    try:
        hits = scan(roots, base)
        fj_src = scan_fake_judge_source(roots, base)
        peers_result = scan_peers_rules(roots, base)
        net_result = scan_network(roots, base)
        tools_result = scan_tools_rules(roots, base)
    except (RuntimeError, OSError) as e:
        print(f"[오류] {e}", file=sys.stderr)
        return 2
    peers_bad = peers_report(peers_result)
    tools_bad = tools_report(tools_result)
    net_bad = network_report(net_result)
    exes = [pathlib.Path(e).resolve() for e in args.exe]
    strict_bad = strict_exe_problems(exes, roots)
    if not args.root:
        exes = [REPO_ROOT / e for e in DEFAULT_EXES] + exes
    fj_checked, fj_missing, fj_bin = scan_fake_judge_binaries(exes)
    fj_bad = fake_judge_report(fj_src, fj_checked, fj_missing, fj_bin, base)
    for spec in TEST_FEATURES:
        try:
            tf_src = scan_feature_source(roots, base, spec)
        except OSError as e:
            print(f"[오류] {e}", file=sys.stderr)
            return 2
        tf_checked, tf_missing, tf_bin = scan_feature_binaries(exes, spec)
        fj_bad = feature_report(spec, tf_src, tf_checked, tf_missing, tf_bin, base) or fj_bad

    allowed_keys = {(p, n) for p, n, _ in ALLOWED}
    bad = [h for h in hits if (h[0], h[2]) not in allowed_keys]
    used = {(h[0], h[2]) for h in hits}
    scanned = ", ".join(r.relative_to(base).as_posix() if r != base else "." for r in roots)
    print(f"검색 범위: {scanned} / 패턴 {len(PATTERNS)}종 / 허용 위치 {len(ALLOWED)}곳")
    for p, n, why in ALLOWED:
        if (p, n) not in used:
            print(f"[경고] 쓰이지 않는 허용 항목: {p} {n} ({why})")
    if bad:
        print(f"[실패] 허용 위치 밖 금지 호출 {len(bad)}건:")
        for rel, no, name, why, line in bad:
            print(f"  {rel}:{no}  {name} ({why})  | {line}")
        return 1
    print("[통과] 허용 위치 밖 금지 호출 0건")
    return 1 if fj_bad or peers_bad or net_bad or strict_bad or tools_bad else 0


def newest_source_mtime(roots):
    """검사 범위 안 **제품** 소스(src 아래 .rs — tests 밖)·Cargo.toml 과 저장소 Cargo.lock 의 가장 새 수정 시각(없으면 0).
    시험 파일만 바뀌면 release 가 exe 를 다시 링크하지 않으므로(수정 시각 그대로) 시험 파일은 보지 않는다. 한계: 다른 크레이트
    (예: 훅 중계기)만 바뀐 경우에도 앱 exe 가 "낡음" 으로 나올 수 있다 — 그때는 다시 빌드하면 된다."""
    newest = 0.0
    for root in roots:
        if not root.exists():
            continue
        for path in iter_files(root):
            rel_parts = path.relative_to(root).parts
            is_manifest = path.name == "Cargo.toml" and "tests" not in rel_parts
            if is_manifest or (path.suffix.lower() == ".rs" and is_product_rust_source(rel_parts)):
                newest = max(newest, path.stat().st_mtime)
    lock = REPO_ROOT / "Cargo.lock"
    if lock.is_file():
        newest = max(newest, lock.stat().st_mtime)
    return newest


def strict_exe_problems(exes, roots):
    """`--exe` 로 직접 준 결과물이 없거나 소스보다 낡았으면 실패로 출력하고 True(배포 게이트 — S4-12)."""
    if not exes:
        return False
    newest = newest_source_mtime(roots)
    bad = False
    for exe in exes:
        if not exe.is_file():
            print(f"[실패] --exe 결과물이 없습니다: {exe.as_posix()} (빌드한 뒤 다시 검사)")
            bad = True
        elif exe.stat().st_mtime < newest:
            print(f"[실패] --exe 결과물이 소스보다 오래됐습니다: {exe.as_posix()} (다시 빌드한 뒤 검사 — 낡은 결과물로는 흔적 0 을 증명하지 못한다)")
            bad = True
    if not bad:
        print(f"[통과] --exe 결과물 {len(exes)}개는 있고 소스보다 새것")
    return bad


def fake_judge_report(src_hits, checked, missing, bin_hits, base):
    """fake-judge 검사 결과를 출력하고 실패 여부를 돌려준다."""
    def show(p):
        return p.relative_to(base).as_posix() if p.is_relative_to(base) else p.as_posix()

    for m in missing:
        print(f"[경고] fake-judge 결과물 검사: 파일 없음 {show(m)} (release 빌드 뒤에 다시 돌린다)")
    if src_hits:
        print(f"[실패] 문지기(#[cfg(feature = \"fake-judge\")]) 없는 fake-judge 이름 {len(src_hits)}건:")
        for rel, no, line in src_hits:
            print(f"  {rel}:{no}  fake-judge (R2c-T1)  | {line}")
    else:
        print("[통과] 비시험 소스의 fake-judge 이름은 모두 기능 문지기 안 (0건)")
    if bin_hits:
        print(f"[실패] 결과물에 fake-judge 흔적 {len(bin_hits)}건:")
        for exe, needle in bin_hits:
            print(f"  {show(exe)}  {needle}")
    elif checked:
        print(f"[통과] 결과물 fake-judge 흔적 0건: {', '.join(show(c) for c in checked)}")
    return bool(src_hits or bin_hits)


if __name__ == "__main__":
    sys.exit(main())
