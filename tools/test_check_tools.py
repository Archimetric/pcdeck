"""check_licenses.py · check_forbidden_calls.py · check_cleanup_paths.py · check_hardcoded_text.py 의 음성·양성 대조군 시험.

실행:  python tools/test_check_tools.py        (0 = 전부 통과)
가짜 메타데이터·가짜 소스는 tools/fixtures/ 에 있고 모두 허구다. 출력 파일은 %TEMP% 아래에 쓴다
(같은 이름을 덮어쓴다 — 파일을 지우지 않는다).
"""

import json
import pathlib
import subprocess
import sys
import tempfile
import unittest

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import check_cleanup_paths  # noqa: E402
import check_hardcoded_text  # noqa: E402
import check_theme  # noqa: E402
import check_forbidden_calls  # noqa: E402
import check_licenses  # noqa: E402

FIX = HERE / "fixtures"
WORK = pathlib.Path(tempfile.gettempdir()) / "pcdeck-tooltest"

# R-018: 이 실행이 처음 만드는 출력 폴더면 프로세스 끝에 정리한다(tests/r2/hygiene.py — 자기가 만든 것만). 이미 있던 폴더는 이 실행이
# 만든 것이 아니므로 건드리지 않는다(같은 이름을 덮어쓸 뿐). `PCDECK_KEEP_TEST_DIRS=1` 이면 남긴다.
sys.path.insert(1, str(HERE.parent))
from tests.r2 import hygiene  # noqa: E402

if not WORK.exists():
    hygiene.own(WORK)


def run(script, *args):
    r = subprocess.run([sys.executable, str(HERE / script), *args], capture_output=True,
                       encoding="utf-8", errors="replace", check=False)
    return r.returncode, r.stdout + r.stderr


class LicenseExpr(unittest.TestCase):
    def problems(self, lic, license_file=None):
        return check_licenses.license_problems({"license": lic, "license_file": license_file})

    def test_allowed(self):
        for lic in ["MIT", "Apache-2.0", "MIT OR Apache-2.0", "MIT/Apache-2.0", "(MIT OR Apache-2.0) AND Unicode-3.0",
                    "Apache-2.0 WITH LLVM-exception", "MIT OR GPL-3.0", "Zlib OR (BSD-3-Clause AND MIT)", "Unlicense OR MIT"]:
            self.assertEqual(self.problems(lic), [], lic)

    def test_forbidden(self):
        for lic in ["GPL-2.0", "GPL-3.0-or-later", "LGPL-2.1-only", "AGPL-3.0", "SSPL-1.0", "EUPL-1.2",
                    "CC-BY-SA-4.0", "CC-BY-NC-SA-4.0", "MIT AND GPL-2.0", "(MIT OR Apache-2.0) AND LGPL-3.0",
                    "gpl-3.0", "GPL-2.0 WITH Classpath-exception-2.0", "GPL-2.0 OR LGPL-2.1"]:
            self.assertNotEqual(self.problems(lic), [], lic)

    def test_unlabeled_and_broken(self):
        self.assertNotEqual(self.problems(None), [])
        self.assertNotEqual(self.problems("  "), [])
        self.assertNotEqual(self.problems(None, "LICENSE.txt"), [])
        self.assertNotEqual(self.problems("LicenseRef-custom"), [])
        for broken in ["MIT OR (Apache-2.0", "MIT OR", "AND MIT", "MIT Apache-2.0", ")"]:
            self.assertNotEqual(self.problems(broken), [], broken)


class LicenseTool(unittest.TestCase):
    def test_negative_control_fake_gpl_fails(self):
        WORK.mkdir(parents=True, exist_ok=True)
        code, out = run("check_licenses.py", "--metadata-json", str(FIX / "license_fake_gpl.json"),
                        "--notices-out", str(WORK / "NOTICES-fake"))
        self.assertEqual(code, 1, out)
        for name in ["fake-gpl", "fake-lgpl-and", "fake-agpl", "fake-sspl", "fake-eupl", "fake-ccbysa",
                     "fake-gpl-paren", "fake-nolicense", "fake-licensefile", "fake-ref", "fake-broken"]:
            self.assertIn(f"- {name} 1.0.0", out.replace("  - ", "- "), name)
        for name in ["ok-dual-gpl", "ok-slash", "ok-with", "app 0.1.0"]:
            self.assertNotIn(f"- {name}", out.replace("  - ", "- "), name)
        self.assertIn("[실패] 금지·미표기 라이선스 11건", out)

    def test_positive_control_clean_passes_and_writes_notices(self):
        WORK.mkdir(parents=True, exist_ok=True)
        notices = WORK / "NOTICES-clean"
        code, out = run("check_licenses.py", "--metadata-json", str(FIX / "license_clean.json"),
                        "--notices-out", str(notices))
        self.assertEqual(code, 0, out)
        text = notices.read_text(encoding="utf-8")
        shipped, _, build = text.partition("빌드 도구 전용")
        self.assertIn("ok-mit 1.0.0", shipped)
        self.assertIn("Fake Author", shipped)
        self.assertIn("ok-build 1.0.0", build)
        self.assertNotIn("ok-build 1.0.0", shipped)
        self.assertNotIn("\napp 0.1.0", text, "워크스페이스 자신은 목록에 없다")
        # R13 T-F 14: 머리말·항목 이름표는 두 언어("English / 한국어"), 라이선스 원문은 그대로. 내부 용어(회차 R6 …)가 사용자 글에 없다
        self.assertIn("  License / 라이선스: ", shipped)
        self.assertIn("Included in the release", shipped)
        self.assertIn("배포본에 포함", shipped)
        self.assertIn("Build tools only", text)
        self.assertIn("License texts", text)
        self.assertIn("라이선스 원문", text)
        self.assertNotIn("\n  라이선스:", text, "한국어만 있는 옛 이름표가 남지 않는다")
        self.assertNotRegex(text, r"\bR[0-9]+\b", "내부 회차 이름이 사용자 글에 없다")

    def test_bad_metadata_path_is_tool_error(self):
        code, _ = run("check_licenses.py", "--metadata-json", str(FIX / "no-such-file.json"), "--check-only")
        self.assertEqual(code, 2)


class ForbiddenCalls(unittest.TestCase):
    def test_negative_control_catches_every_pattern(self):
        code, out = run("check_forbidden_calls.py", "--root", str(FIX / "forbidden_calls" / "bad"))
        self.assertEqual(code, 1, out)
        for name, _, _ in check_forbidden_calls.PATTERNS:
            self.assertIn(f" {name} (", out, f"{name} 를 잡지 못함")

    def test_positive_control_lookalikes_pass(self):
        code, out = run("check_forbidden_calls.py", "--root", str(FIX / "forbidden_calls" / "clean"))
        self.assertEqual(code, 0, out)

    def test_repo_product_sources_pass(self):
        code, out = run("check_forbidden_calls.py")
        self.assertEqual(code, 0, out)
        # R2c-T2: F-00.1 ② 작업 집합 줄이기는 F-18 ① 실행 파일 1곳만 허용 (03 AC-28)
        # R-042: + Nt/ZwQueryInformationProcess 는 collector/sessions/os.rs 1곳만 (명령줄 이름 조각 추출)
        self.assertIn("허용 위치 2곳", out)

    def test_fake_judge_controls(self):
        # R2c-T1 대조군을 묶음에 연결 (MASTERPLAN-R2C §7 T1 남김)
        code, out = run("check_forbidden_calls.py", "--fake-judge-controls")
        self.assertEqual(code, 0, out)
        self.assertIn("대조군 5/5", out)

    def test_test_feature_controls(self):
        # R5-T4: test-vectors·test-loopback 검사의 대조군(기능마다 소스 음성 2·양성 2, 결과물 음성 1·양성 1)
        # R5-T7c: test-loopback 에 앱 경로 대조군 13개(앱 startup.rs 문지기 지움 1 · 앱 쪽 이름 문지기 없음 5 · 문지기 있음 1 ·
        #         통째 허용 파일 2개 × (제자리 통과 · 다른 경로 검출) 4 · 실제 app/ 폴더 1 · 앱 표시만 든 결과물 1) → 12 + 13 = 25
        # R7 S4: test-calendar 6개(소스 음성 2·양성 2, 결과물 음성 1·양성 1) → 31
        # R6 S4: test-keys 6개(같은 구성 — 문지기 지운 실제 update/service.rs 포함) → 37
        # R6 S8: test-pass 6개(같은 구성 — 문지기 지운 실제 pcdeck-release/src/console.rs 포함) → 43
        code, out = run("check_forbidden_calls.py", "--test-feature-controls")
        self.assertEqual(code, 0, out)
        self.assertIn("시험 전용 기능 대조군 43/43", out)
        for name in ("test-calendar", "test-keys", "test-pass"):
            for case in ("소스 ungated", "소스 strippedgate", "결과물 with-marker.exe"):
                self.assertIn(f"[통과] {name} {case}", out, f"{name} {case}")
        for case in ("app-strippedgate", "app-ungated-0", "app-gated", "app-file-peers_loopback", "app-file-moved-peers_loopback",
                     "with-marker-1.exe"):
            self.assertRegex(out, r"\[통과\] test-loopback (소스|결과물) " + case, case)

    def test_feature_exe_is_caught_by_app_marker(self):
        # R5-T7c: 앱 표시(PCDECK_APP_TEST_LOOPBACK_BUILD)만 든 결과물도 --exe 로 주면 실패해야 한다(코어 표시 없이도)
        # 이 시험이 만든 폴더만 끝에 정리(R-018 — tests/r2/hygiene.py, 성공·실패와 관계없이)
        work = WORK / "app-marker"
        hygiene.own_if_new(work)
        try:
            work.mkdir(parents=True, exist_ok=True)
            exe = work / "app-only.exe"
            exe.write_bytes(b"MZ" + b"\0" * 64 + b"PCDECK_APP_TEST_LOOPBACK_BUILD" + b"\0" * 16)
            code, out = run("check_forbidden_calls.py", "--exe", str(exe))
            self.assertEqual(code, 1, out)
            self.assertIn("[실패] 결과물에 test-loopback 흔적", out)
            self.assertIn("app-only.exe  PCDECK_APP_TEST_LOOPBACK_BUILD", out)
        finally:
            hygiene.release(work)

    def test_repo_reports_test_features(self):
        # 저장소 검사가 두 기능을 실제로 본다(문지기 위반 0건 — 결과물이 있으면 흔적 0건)
        code, out = run("check_forbidden_calls.py")
        self.assertEqual(code, 0, out)
        for name in ("test-vectors", "test-loopback", "test-calendar", "test-keys", "test-pass"):
            self.assertIn(f"비시험 소스의 {name} 이름은 모두 기능 문지기 안 (0건)", out)

    def test_test_keys_exe_marker_is_caught(self):
        # R6 S4: test-keys 표시 문자열이 든 결과물은 실패(시험 키·주입 생성자가 release 에 섞였다는 뜻 — SPEC-R6 §3-4 `[M-7]`)
        work = WORK / "test-keys-marker"
        hygiene.own_if_new(work)
        try:
            work.mkdir(parents=True, exist_ok=True)
            exe = work / "keys.exe"
            exe.write_bytes(b"MZ" + b"\0" * 64 + b"PCDECK_TEST_KEYS_BUILD" + b"\0" * 16)
            code, out = run("check_forbidden_calls.py", "--exe", str(exe))
            self.assertEqual(code, 1, out)
            self.assertIn("[실패] 결과물에 test-keys 흔적", out)
        finally:
            hygiene.release(work)

    def test_test_pass_exe_marker_is_caught(self):
        # R6 S8: test-pass 표시 문자열(또는 환경 변수 이름)이 든 결과물은 실패(암호를 환경 변수로 받는 서명 도구 빌드가 섞였다는 뜻)
        work = WORK / "test-pass-marker"
        hygiene.own_if_new(work)
        try:
            work.mkdir(parents=True, exist_ok=True)
            exe = work / "sign.exe"
            exe.write_bytes(b"MZ" + b"\0" * 64 + b"PCDECK_RELEASE_TEST_PASS_BUILD" + b"\0" * 16)
            code, out = run("check_forbidden_calls.py", "--exe", str(exe))
            self.assertEqual(code, 1, out)
            self.assertIn("[실패] 결과물에 test-pass 흔적", out)
        finally:
            hygiene.release(work)

    def test_calendar_exe_marker_is_caught(self):
        # R7 S4: test-calendar 표시 문자열이 든 결과물은 실패(시험 이음매가 release 에 섞였다는 뜻)
        work = WORK / "calendar-marker"
        hygiene.own_if_new(work)
        try:
            work.mkdir(parents=True, exist_ok=True)
            exe = work / "seam.exe"
            exe.write_bytes(b"MZ" + b"\0" * 64 + b"PCDECK_TEST_CALENDAR_BUILD" + b"\0" * 16)
            code, out = run("check_forbidden_calls.py", "--exe", str(exe))
            self.assertEqual(code, 1, out)
            self.assertIn("[실패] 결과물에 test-calendar 흔적", out)
        finally:
            hygiene.release(work)

    def test_missing_root_is_tool_error(self):
        code, _ = run("check_forbidden_calls.py", "--root", str(FIX / "no-such-dir"))
        self.assertEqual(code, 2)


class NetworkRules(unittest.TestCase):
    """R7 S4 — 밖으로 나가는 네트워크 호출(WinHTTP·WinINet·URLMon)은 calendar/fetch.rs·(R6 S4) update/fetch.rs 두 곳, 소켓 만들기는
    내 기기 전송 폴더에만(03 F-00.6 ①·③, SPEC-R7 §4.5·SPEC-R6 §4.1). 음성 대조군: 같은 호출을 다른 파일에 두면 검출."""

    def scan(self, files):
        with tempfile.TemporaryDirectory(prefix="pcdeck-tooltest-netunit-") as tmp:
            root = pathlib.Path(tmp)
            for rel, body in files.items():
                path = root / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(body, encoding="utf-8", newline="\n")
            r = check_forbidden_calls.scan_network([root], root)
        names, socks = r[0], r[1]
        self.last_callers, self.last_features = r[3], r[4]
        allowed = {(p, n) for p, n, _ in check_forbidden_calls.NETWORK_ALLOWED}
        return [h for h in names if (h[0], h[2]) not in allowed], socks

    def test_exactly_two_allowed_locations(self):
        # R7 S4 캘린더 + R6 S4 업데이트 — 앱이 스스로 하는 통신(F-00.6 ①·③)마다 한 파일
        self.assertEqual([p for p, _, _ in check_forbidden_calls.NETWORK_ALLOWED],
                         ["crates/pcdeck-core/src/calendar/fetch.rs", "crates/pcdeck-core/src/update/fetch.rs"])
        bad, _ = self.scan({"crates/pcdeck-core/src/update/fetch.rs": "fn f() { WinHttpConnect(s, h, 443, 0); }\n",
                            "crates/pcdeck-core/src/update/service.rs": "// WinHttpOpen 은 fetch.rs 에만\n"})
        self.assertEqual([h[0] for h in bad], ["crates/pcdeck-core/src/update/service.rs"], "업데이트 폴더 안이어도 fetch.rs 밖은 검출")

    def test_same_call_in_another_file_is_detected(self):
        call = "fn f() { let s = unsafe { WinHttpOpen(w!(\"pcdeck\"), A, N, N, 0) }; }\n"
        bad, _ = self.scan({"crates/pcdeck-core/src/calendar/service.rs": call})
        self.assertEqual([h[2] for h in bad], ["WinHTTP"])
        bad, _ = self.scan({"crates/pcdeck-core/src/calendar/fetch.rs": call})
        self.assertEqual(bad, [], "허용 위치는 통과")
        bad, _ = self.scan({"crates/pcdeck/tests/probe.rs": "// WinHttpSendRequest 를 부른다\n"})
        self.assertEqual(len(bad), 1, "시험 파일·주석도 본다")
        bad, _ = self.scan({"ui/dashboard/x.js": "InternetOpenUrlW(); URLDownloadToFileW();"})
        self.assertEqual(sorted(h[2] for h in bad), ["URLMon", "WinINet"])

    def test_socket_creation_outside_peers_net_is_detected(self):
        _, socks = self.scan({"crates/pcdeck-core/src/calendar/raw.rs": "let s = TcpStream::connect(a);\n"})
        self.assertEqual(len(socks), 1)
        _, socks = self.scan({"crates/pcdeck-core/src/peers/net/tcp.rs": "let s = TcpStream::connect_timeout(&a, t);\n",
                              "crates/pcdeck-core/tests/h.rs": "let u = UdpSocket::bind(a);\n"})
        self.assertEqual(socks, [], "내 기기 전송 폴더·시험은 통과")

    def test_lookalikes_pass(self):
        bad, socks = self.scan({"crates/pcdeck/src/a.rs": "// WinHTTP 글, Win32_Networking_WinHttp 기능 이름\nfn MyWinHttpOpen() {}\n",
                                "crates/pcdeck-core/Cargo.toml": '"Win32_Networking_WinHttp",\n'})
        self.assertEqual((bad, socks), ([], []))

    def test_network_controls_command(self):
        code, out = run("check_forbidden_calls.py", "--network-controls")
        self.assertEqual(code, 0, out)
        # 13 + S4-12·S4-08 대조군 4(DLL 이름 문자열·허용 밖 기능·캘린더 밖 운영 가져오기·주석 안 기능 이름 통과) = 17
        # + R6 S4 5(업데이트 fetch.rs 제자리 통과·다른 폴더 검출·업데이트 밖 운영 전송자 검출·안 통과·허용 파일 쓰임 1곳 더) = 22
        self.assertIn("[통과] 네트워크 대조군 22/22", out)
        for case in ("allowed-update: 기대=통과", "moved-update: 기대=검출", "bad-caller-update: 기대=검출"):
            self.assertIn(f"[통과] 네트워크 {case}", out, case)

    def test_s4_12_other_network_paths_are_detected(self):
        # 동적 적재 DLL 이름·COM·WinRT·이름 풀이 — 허용 위치 0곳(캘린더 fetch.rs 안이어도)
        for body in ['LoadLibraryW(w!("wininet.dll"))', "let r: IWinHttpRequest;", 'CLSIDFromProgID("MSXML2.ServerXMLHTTP")',
                     "use windows::Web::Http::HttpClient;", "IBackgroundCopyManager", "DnsQuery_W(name)", "getaddrinfo(h)"]:
            bad, _ = self.scan({"crates/pcdeck-core/src/calendar/fetch.rs": body + "\n"})
            self.assertEqual([h[2] for h in bad], ["그 밖 네트워크 길"], body)
        # 웹 페이지의 XMLHttpRequest 글자(대소문자 다름)는 COM 이름이 아니다
        bad, _ = self.scan({"crates/pcdeck/src/dashboard/assets.rs": '"XMLHttpRequest", "fetch("\n'})
        self.assertEqual(bad, [])

    def test_s4_12_network_feature_allow_list(self):
        self.scan({"crates/x/Cargo.toml": 'windows = { features = [\n  "Win32_Networking_WinInet",\n  "Networking_Sockets", # 소켓\n] }\n'})
        self.assertEqual(sorted(f for _, _, f in self.last_features), ["Networking_Sockets", "Win32_Networking_WinInet"])
        self.scan({"crates/x/Cargo.toml": 'windows = { features = [\n  "Win32_Networking_WinHttp",\n  "Win32_NetworkManagement_IpHelper",\n] }\n'
                                          '# "Web_Http" 는 기능 묶음 밖 주석\n'})
        self.assertEqual(self.last_features, [])

    def test_s4_08_production_fetcher_only_inside_calendar(self):
        self.scan({"crates/pcdeck/src/app/cal.rs": "let f = SystemFetcher;\n"})
        self.assertEqual(len(self.last_callers), 1)
        self.scan({"crates/pcdeck-core/src/calendar/service.rs": "Box::new(super::fetch::SystemFetcher)\n",
                   "crates/pcdeck-core/tests/t.rs": "let f = SystemFetcher;\n"})
        self.assertEqual(self.last_callers, [], "캘린더 폴더·시험은 통과")
        # R6 S4: 업데이트 운영 전송자는 업데이트 폴더 안에만
        self.scan({"crates/pcdeck/src/app/startup.rs": "let t = pcdeck_core::update::fetch::SystemTransport::new();\n",
                   "crates/pcdeck-core/src/calendar/x.rs": "let t = SystemTransport::new();\n"})
        self.assertEqual(len(self.last_callers), 2)
        self.scan({"crates/pcdeck-core/src/update/service.rs": "Box::new(super::fetch::SystemTransport::new())\n"})
        self.assertEqual(self.last_callers, [], "업데이트 폴더는 통과")

    def test_strict_exe_missing_or_stale_fails(self):
        # S4-12 배포 게이트: --exe 로 준 결과물이 없거나 소스보다 낡으면 실패(주지 않으면 지금처럼 경고만)
        work = WORK / "strict-exe"
        hygiene.own_if_new(work)
        try:
            work.mkdir(parents=True, exist_ok=True)
            code, out = run("check_forbidden_calls.py", "--exe", str(work / "no-such.exe"))
            self.assertEqual(code, 1, out)
            self.assertIn("[실패] --exe 결과물이 없습니다", out)
            stale = work / "stale.exe"
            stale.write_bytes(b"MZ" + b"\0" * 64)
            import os
            os.utime(stale, (1_000_000_000, 1_000_000_000))  # 2001 년 — 어떤 소스보다 오래됨
            code, out = run("check_forbidden_calls.py", "--exe", str(stale))
            self.assertEqual(code, 1, out)
            self.assertIn("[실패] --exe 결과물이 소스보다 오래됐습니다", out)
            fresh = work / "fresh.exe"
            fresh.write_bytes(b"MZ" + b"\0" * 64 + b"PCDECK_REAL_BUILD")
            code, out = run("check_forbidden_calls.py", "--exe", str(fresh))
            self.assertEqual(code, 0, out)
            self.assertIn("[통과] --exe 결과물 1개는 있고 소스보다 새것", out)
            code, out = run("check_forbidden_calls.py")
            self.assertEqual(code, 0, out)
            self.assertNotIn("--exe 결과물", out, "--exe 를 안 주면 엄격 검사 없음")
            # 시험 파일만 새것이면 낡음이 아니다(시험만 고치면 release 가 exe 를 다시 링크하지 않는다)
            root = work / "mtime"
            (root / "crates/x/src").mkdir(parents=True, exist_ok=True)
            (root / "crates/x/tests").mkdir(parents=True, exist_ok=True)
            src, tst = root / "crates/x/src/a.rs", root / "crates/x/tests/t.rs"
            src.write_text("fn a() {}\n", encoding="utf-8")
            tst.write_text("fn t() {}\n", encoding="utf-8")
            os.utime(src, (1_100_000_000, 1_100_000_000))
            os.utime(tst, (1_900_000_000, 1_900_000_000))
            self.assertLess(check_forbidden_calls.newest_source_mtime([root / "crates"]), 1_900_000_000, "시험 파일 수정 시각은 보지 않는다")
        finally:
            hygiene.release(work)

    def test_repo_network_rules_pass(self):
        code, out = run("check_forbidden_calls.py")
        self.assertEqual(code, 0, out)
        self.assertIn("[통과] 네트워크 호출(WinHTTP·WinINet·URLMon)은 허용 위치에만 (밖 0건)", out)
        self.assertIn("[통과] 제품 소스의 소켓 만들기는 내 기기 전송 폴더에만 (밖 0건)", out)
        self.assertNotIn("쓰이지 않는 네트워크 허용 항목", out)
        self.assertIn("[통과] 운영 가져오기(SystemFetcher)는 캘린더 폴더 안에만 (밖 0건)", out)
        self.assertIn("[통과] 업데이트 운영 전송자(SystemTransport)는 업데이트 폴더 안에만 (밖 0건)", out)
        self.assertIn("[통과] 네트워크 계열 windows 기능은 허용 목록", out)


class PeersRules(unittest.TestCase):
    """R5-T8b: 내 기기 경로 규칙(G-6 화면 캡처·입력 주입·프로세스 생성, AC-37 하드웨어 식별 조회) — tests/r5/t8_static.py 에서 옮긴 규칙의
    음성·양성 대조군(T8-RESULT §8 발견 5). 고정 입력 = tools/fixtures/forbidden_calls/peers_bad·peers_clean(허구)."""

    def test_negative_controls_catch_every_rule(self):
        code, out = run("check_forbidden_calls.py", "--root", str(FIX / "forbidden_calls" / "peers_bad"))
        self.assertEqual(code, 1, out)
        for name, _, _ in check_forbidden_calls.PEERS_PATTERNS:
            self.assertIn(f"crates/pcdeck-core/src/peers/grab.rs:", out)
            self.assertRegex(out, r"peers/grab\.rs:\d+  " + name + r" \(", f"{name} 를 잡지 못함")
        # 앱 쪽 내 기기 소스(app/startup/peer*.rs)도 같은 규칙
        self.assertRegex(out, r"app/startup/peer_extra\.rs:\d+  화면 캡처")
        # 하드웨어 조회: 내 기기 소스(볼륨 일련번호) + 내 기기 밖 허용 파일 아님(WMI 보드) 둘 다
        self.assertRegex(out, r"peers/grab\.rs:\d+  하드웨어 식별 조회")
        self.assertRegex(out, r"sysinfo/board\.rs:\d+  하드웨어 식별 조회")
        self.assertRegex(out, r"peers/grab\.rs:\d+  허용 파일 호출")

    def test_positive_controls_lookalikes_and_scope_pass(self):
        # 비슷한 이름, 내 기기 밖의 BitBlt(막대), 허용 파일의 조회, 시험 폴더 — 모두 통과
        code, out = run("check_forbidden_calls.py", "--root", str(FIX / "forbidden_calls" / "peers_clean"))
        self.assertEqual(code, 0, out)
        self.assertIn("[통과] 내 기기 소스의 화면 캡처·입력 주입·프로세스 생성 0건", out)
        self.assertIn("[통과] 하드웨어 식별 조회는 허용 파일에만 (내 기기 소스 0건)", out)
        # 이 고정 입력은 volume.rs 만 갖는다 — 그 항목이 "쓰임" 으로 잡히는지만 본다(R12-T4 로 실제 저장소 허용 항목이 늘어도 무관)
        self.assertNotIn("[경고] 쓰이지 않는 하드웨어 허용 항목: crates/pcdeck-core/src/storage/fsops/volume.rs", out)

    def test_reach_catches_pcinfo_from_peers(self):
        # R12-T4: 내 기기 소스가 이 PC 정보 모듈을 부르면 허용 파일 호출로 잡힌다
        code, out = run("check_forbidden_calls.py", "--root", str(FIX / "forbidden_calls" / "peers_bad"))
        self.assertEqual(code, 1, out)
        self.assertRegex(out, r"peers/grab\.rs:7  허용 파일 호출")

    def test_repo_peers_sources_pass(self):
        code, out = run("check_forbidden_calls.py")
        self.assertEqual(code, 0, out)
        m = __import__("re").search(r"내 기기 소스 (\d+)개 / 제품 Rust 소스 (\d+)개", out)
        self.assertIsNotNone(m, out)
        self.assertGreaterEqual(int(m.group(1)), 25, "내 기기 소스를 실제로 본다(코어 peers/**·ipc·앱 쪽)")
        self.assertIn("[통과] 내 기기 소스는 하드웨어 허용 파일을 부르지 않음", out)

    def test_scope_matches_the_peers_sources(self):
        yes = ["crates/pcdeck-core/src/peers/mod.rs", "crates/pcdeck-core/src/peers/net/tcp.rs", "crates/pcdeck-core/src/ipc/peers.rs",
               "crates/pcdeck/src/dashboard/peers_job.rs", "crates/pcdeck/src/notify/peers_model.rs",
               "crates/pcdeck/src/app/startup/peer_slot.rs", "crates/pcdeck/src/app/startup/peers_loopback.rs"]
        no = ["crates/pcdeck/src/bar/paint.rs", "crates/pcdeck-core/src/ipc/peersx.rs", "crates/pcdeck/src/dashboard/webview.rs",
              "crates/pcdeck-core/tests/peers_net.rs", "crates/pcdeck/src/app/startup.rs"]
        for p in yes:
            self.assertTrue(check_forbidden_calls.is_peers_source(p), p)
        for p in no:
            self.assertFalse(check_forbidden_calls.is_peers_source(p), p)


class ToolsRules(unittest.TestCase):
    """R12-T1b: 도구 소스 규칙(SPEC-R12 불변식 1·10, L-4·M-9·M-2) — 코어 tools/ 아래 제품 소스에 실행·권한 상승·서명 확인·바로 가기 대상
    찾기·계정 조회 이름 0. 고정 입력 = tools/fixtures/forbidden_calls/tools_bad·tools_clean(허구)."""

    def test_negative_controls_catch_every_rule(self):
        code, out = run("check_forbidden_calls.py", "--root", str(FIX / "forbidden_calls" / "tools_bad"))
        self.assertEqual(code, 1, out)
        for name, _, _ in check_forbidden_calls.TOOLS_PATTERNS:
            self.assertRegex(out, r"tools/startup/launch_bad\.rs:\d+  " + name + r" \(", f"{name} 를 잡지 못함")
        # 대소문자 무시 두 규칙(RunAs·ShellExecuteW)과 경로 이름 꼴 IShellLinkW::Resolve, tools/ 바로 아래 파일
        self.assertRegex(out, r"launch_bad\.rs:7  runas \(")
        self.assertRegex(out, r"src/tools/apps\.rs:3  Resolve \(")
        # launch_bad.rs 11건(7번 줄은 SHELLEXECUTEINFOW·RunAs 두 규칙, R12-T3 RemoveForAllUsers·RemovePackageWithOptions 각 1,
        # R12-T2 RunEx·DeleteFolder 각 1) + apps.rs 1건
        self.assertRegex(out, r"launch_bad\.rs:28  RemoveForAllUsers \(")
        self.assertRegex(out, r"launch_bad\.rs:29  RemovePackageWithOptions \(")
        self.assertRegex(out, r"launch_bad\.rs:34  RunEx \(")
        self.assertRegex(out, r"launch_bad\.rs:35  DeleteFolder \(")
        # R12-T8 (구현 검토 R12I-L3): 코어 tools/ 밖 R12 자리 4곳 + 문자열 속 `//` 뒤 코드 1곳 — 고치기 전 검사기는 이 5건을 놓쳤다(12건)
        self.assertRegex(out, r"storage/exec/recycle\.rs:3  ShellExecute \(")
        self.assertRegex(out, r"protect/static_judge\.rs:3  LookupAccountName \(")
        self.assertRegex(out, r"dashboard/apps_job\.rs:3  ShellExecute \(")
        self.assertRegex(out, r"dashboard/capture_view\.rs:3  WinVerifyTrust \(")
        self.assertRegex(out, r"tools/apps/store_bad\.rs:3  CreateProcess \(")
        self.assertIn("[실패] 도구 소스의 금지 호출 17건", out)

    def test_positive_controls_comments_lookalikes_and_scope_pass(self):
        # 주석 안 이름, 비슷한 이름, 도구 밖 CreateProcessW(앱 launch.rs), 시험 폴더 — 모두 통과
        code, out = run("check_forbidden_calls.py", "--root", str(FIX / "forbidden_calls" / "tools_clean"))
        self.assertEqual(code, 0, out)
        self.assertIn("[통과] 도구 소스의 실행·권한 상승·서명 확인·바로 가기 대상 찾기·계정 조회 0건", out)
        # R12-T8: 범위 안 앱 파일(주석·블록 주석·문자열 속 `//`·글자 하나 '"') 1개 더, 범위 밖 update_job.rs 의 CreateProcessW 는 통과
        self.assertIn("도구 소스 2개", out)

    def test_scope_is_the_tools_folder_and_the_r12_os_call_sites(self):
        yes = ["crates/pcdeck-core/src/tools/startup/service.rs", "crates/pcdeck-core/src/tools/mod.rs", "crates/pcdeck-core/src/tools/pcinfo.rs",
               # R12-T8 (R12I-L3) — 코어 tools/ 밖 R12 OS 호출 자리
               "crates/pcdeck-core/src/ipc/tools.rs", "crates/pcdeck-core/src/ipc/tools/gate.rs",
               "crates/pcdeck-core/src/storage/exec/recycle.rs", "crates/pcdeck-core/src/protect/static_judge.rs",
               "crates/pcdeck/src/dashboard/startup_job.rs", "crates/pcdeck/src/dashboard/apps_job.rs", "crates/pcdeck/src/dashboard/tasks_job.rs",
               "crates/pcdeck/src/dashboard/capture_view.rs"]
        no = ["crates/pcdeck/src/dashboard/launch.rs", "crates/pcdeck/src/dashboard/update_job.rs", "crates/pcdeck-core/src/toolsx/a.rs",
              "crates/pcdeck-core/src/tools/readme.md", "crates/pcdeck-core/src/storage/exec/regenerable.rs", "crates/pcdeck-core/src/protect/judge.rs"]
        for p in yes:
            self.assertTrue(check_forbidden_calls.is_tools_source(p), p)
        for p in no:
            self.assertFalse(check_forbidden_calls.is_tools_source(p), p)

    def test_comments_are_cut_only_outside_string_literals(self):
        # R12-T8 (R12I-L3): 문자열 속 `//` 는 주석이 아니다 — 고치기 전에는 `line.split("//")` 로 뒤 코드를 버렸다
        lines = check_forbidden_calls.rust_code_lines(
            'let u = "ms-windows-store://x"; ShellExecuteW(u); // 주석 CreateProcessW\n'
            "let c = '\"'; let s = \"\\\"//\"; RunEx(); /* DeleteFolder */ let k = 1;\n"
            "let r = r#\"a // b \"# ; WinVerifyTrust(); // x\n"
            "fn f<'a>(x: &'a str) {} // LookupAccountNameW\n"
            "/* 여러 줄\nShellExecuteW\n*/ let z = 0;\n")
        self.assertEqual(len(lines), 8)
        self.assertIn("ShellExecuteW(u);", lines[0])
        self.assertNotIn("CreateProcessW", lines[0])
        self.assertIn("RunEx();", lines[1])
        self.assertNotIn("DeleteFolder", lines[1])
        self.assertIn("let k = 1;", lines[1])
        self.assertIn("WinVerifyTrust();", lines[2])
        self.assertNotIn("LookupAccountNameW", lines[3])
        self.assertEqual((lines[5].strip(), lines[6].strip()), ("", "let z = 0;"))

    def test_repo_tools_sources_pass(self):
        code, out = run("check_forbidden_calls.py")
        self.assertEqual(code, 0, out)
        m = __import__("re").search(r"도구 소스 (\d+)개", out)
        self.assertIsNotNone(m, out)
        self.assertGreaterEqual(int(m.group(1)), 12, "실제 도구 소스(startup/**·pcinfo/**)를 본다")
        self.assertIn("[통과] 도구 소스의 실행·권한 상승·서명 확인·바로 가기 대상 찾기·계정 조회 0건", out)


class CleanupPaths(unittest.TestCase):
    """R3-T6 정리 경로 검사기(MASTERPLAN-R3 D-9). 고정 입력 = tools/fixtures/cleanup/."""

    CLEANUP = FIX / "cleanup"

    def check_control(self, name, want_rules):
        code, out = run("check_cleanup_paths.py", "--root", str(self.CLEANUP / "controls" / name))
        self.assertEqual(code, 1, f"{name}: 위반을 잡지 못함\n{out}")
        for rule in want_rules:
            self.assertIn(f"  {rule}: ", out, f"{name}: 규칙 '{rule}' 미검출\n{out}")

    def test_core_negative_controls_seven_of_seven(self):
        # D-9 가 정한 필수 음성 대조군 ⓐ~ⓖ — 하나씩 따로 돌려 전량 검출
        self.assertEqual(len(check_cleanup_paths.CORE_CONTROLS), 7)
        for name, want, _label in check_cleanup_paths.CORE_CONTROLS:
            with self.subTest(control=name):
                self.check_control(name, want)

    def test_extra_negative_controls(self):
        # 보강: 허용 밖 이동·속성 쓰기·호출자·별칭 import·#[cfg(test)] 위장·문자열 이름·매크로·증서 impl·건수 초과
        for name, want, _label in check_cleanup_paths.EXTRA_CONTROLS:
            with self.subTest(control=name):
                self.check_control(name, want)

    def test_every_pattern_is_exercised_by_some_control(self):
        # 패턴 이름 전부가 대조군 또는 양성 입력 어딘가에서 한 번은 실제로 걸리는지(죽은 패턴 방지)
        seen = set()
        everything = [self.CLEANUP / "controls" / n for n, _w, _l in
                      check_cleanup_paths.CORE_CONTROLS + check_cleanup_paths.EXTRA_CONTROLS]
        everything.append(self.CLEANUP / "clean")
        for d in everything:
            for p in check_cleanup_paths.iter_files(d):
                rel = p.relative_to(d).as_posix()
                # 허용 목록을 적용하기 전의 후보(허용 위치 안의 사용도 포함)
                seen |= {h.name for h in check_cleanup_paths.analyze_file(rel, p.read_text(encoding="utf-8"))[0]}
        missing = [n for _f, n, _rx, _w in check_cleanup_paths.PATTERNS if n not in seen]
        self.assertEqual(missing, [], f"어떤 입력도 걸리지 않는 패턴: {missing}")

    def test_positive_control_clean_passes(self):
        code, out = run("check_cleanup_paths.py", "--root", str(self.CLEANUP / "clean"))
        self.assertEqual(code, 0, out)
        self.assertIn("[통과]", out)

    def test_controls_command_passes(self):
        code, out = run("check_cleanup_paths.py", "--controls")
        self.assertEqual(code, 0, out)
        self.assertIn("필수 7/7", out)
        self.assertIn("양성 1/1", out)

    def test_repo_product_sources(self):
        # 실제 저장소(crates/, ui/) — 허용 목록 밖 삭제·이동·속성 쓰기, 호출 그래프·증서·원격 처리기 위반이 없어야 한다
        code, out = run("check_cleanup_paths.py")
        self.assertEqual(code, 0, out)
        self.assertIn("[통과]", out)

    def test_missing_root_is_tool_error(self):
        code, _ = run("check_cleanup_paths.py", "--root", str(FIX / "no-such-dir"))
        self.assertEqual(code, 2)


class HardcodedText(unittest.TestCase):
    """R13 T-A1a 하드코딩 화면 문자열 검사기(SPEC-R13 D-11). 가짜 저장소 트리를 저장소 temp/ 아래에 만들고 시험 끝에 정리한다."""

    REPO_TEMP = HERE.parent / "temp"

    def setUp(self):
        self.REPO_TEMP.mkdir(exist_ok=True)
        self._tmp = tempfile.TemporaryDirectory(prefix="hardcoded-text-", dir=self.REPO_TEMP)
        self.root = pathlib.Path(self._tmp.name)
        for folder, _exts in check_hardcoded_text.SCOPES:
            (self.root / folder).mkdir(parents=True, exist_ok=True)
        (self.root / "tools").mkdir(exist_ok=True)

    def tearDown(self):
        self._tmp.cleanup()  # 성공·실패와 관계없이 이 시험이 만든 폴더만 정리(R-018)

    def put(self, rel, text):
        p = self.root / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text, encoding="utf-8", newline="\n")
        return p

    def counts(self):
        allow = check_hardcoded_text.load_allow(self.root / "tools" / "text_allow.txt")
        return check_hardcoded_text.counts_of(check_hardcoded_text.collect(self.root, allow))

    def tool(self, *args):
        return run("check_hardcoded_text.py", "--root", str(self.root), *args)

    def test_negative_control_planted_korean_literals_are_caught(self):
        self.put("crates/pcdeck/src/bar.rs", 'fn a() -> &\'static str { "메모리" }\nfn b() { let r = r#"원시 "글자""#; let s = "plain"; }\n')
        self.put("crates/pcdeck-setup/src/ui.rs", 'const T: &str = "설치";\n')
        self.put("crates/pcdeck-core/src/ipc/x.rs", 'fn e() { Err(CoreError::invalid("잘못된 요청")) }\n')
        self.put("ui/dashboard/home.js", "const a = '홈';\nconst b = \"두 번째\";\nconst c = `${n}개 남음`;\nconst d = `${'안쪽'}`;\nconst re = /[가-힣]/g;\nconst x = 1 / 2; const y = '끝';\n")
        self.put("ui/dashboard/index.html", '<button title="닫기" class="x">닫기</button>\n<input placeholder="검색" value="ok">\n<span data-x="데이터">ok</span>\n<script>const s = \'스크립트\';</script>\n<style>.a::after { content: "꾸밈"; }</style>\n')
        got = self.counts()
        self.assertEqual(got.get("crates/pcdeck/src/bar.rs"), 2, got)  # "메모리" + 원시 문자열
        self.assertEqual(got.get("crates/pcdeck-setup/src/ui.rs"), 1, got)
        self.assertEqual(got.get("crates/pcdeck-core/src/ipc/x.rs"), 1, got)
        # '홈' "두 번째" `…개 남음` `${'안쪽'}` 의 '안쪽' '끝' = 5 (정규식 리터럴 /[가-힣]/ 은 문자열이 아님)
        self.assertEqual(got.get("ui/dashboard/home.js"), 5, got)
        # title 닫기 + 글자 노드 닫기 + placeholder 검색 + <script> 안 '스크립트' = 4 (data-* 속성·<style> 은 범위 밖)
        self.assertEqual(got.get("ui/dashboard/index.html"), 4, got)

    def test_comments_tables_tests_and_exempt_pass(self):
        self.put("crates/pcdeck/src/a.rs", "\n".join([
            "//! 머리말 \"한글\"",
            "/// 문서 \"한글\"",
            "// 주석 \"한글\"",
            "/* 블록 \"한글\" /* 중첩 \"한글\" */ */",
            'fn log() { app::log("시작"); } // text-exempt: 시험 모드 기록 파일에만 쓴다',
            'fn n() { let c = \'"\'; let s = "ok"; }',
            "#[cfg(test)]",
            "mod tests {",
            '    #[test] fn t() { assert_eq!(f(), "시험"); }',
            "}",
            "#[test]",
            'fn lone() { let _ = "단독 시험"; }',
            "#[cfg(test)]",
            "mod a_side;",
            'fn after() -> &\'static str { "ok" }',
            "",
        ]))
        self.put("crates/pcdeck/src/a/a_side.rs", 'pub const X: &str = "시험 모듈 파일";\n')
        self.put("crates/pcdeck/src/bar/tests.rs", 'const X: &str = "시험 파일";\n')
        self.put("crates/pcdeck/src/dashboard/bridge/calendar_tests.rs", 'const X: &str = "시험 파일";\n')
        self.put("crates/pcdeck-core/tests/it.rs", 'const X: &str = "통합 시험";\n')
        self.put("crates/pcdeck-core/src/i18n/table/dash_x.rs", 'pub const ENTRIES: &[Text] = &[t("a.b", "표", "Table")];\n')
        # 설치기 두 언어 표(R13 T-B5)도 표 파일이다
        self.put("crates/pcdeck-setup/src/text.rs", 'pub const T: Msg = Msg { key: "setup.a", ko: "설치", en: "Install" };\n')
        self.put("ui/dashboard/c.js", "// 주석 '한글'\n/* 블록 '한글' */\nconst a = '예외'; // text-exempt: 고유 이름 예시\nconst b = 'ok';\n")
        self.put("ui/dashboard/index.html", "<!-- 주석 \"한글\" -->\n<p>파일 탐색기</p>\n<p>예외 글자</p><!-- text-exempt: 시험 -->\n<p>ok</p>\n")
        self.put("tools/text_allow.txt", "# 고유 이름(값 전체 일치)\n파일 탐색기\n")
        self.assertEqual(self.counts(), {})
        # 이유 없는 표시는 표시가 아니다
        self.put("ui/dashboard/c.js", "const a = '예외'; // text-exempt:\n")
        self.assertEqual(self.counts(), {"ui/dashboard/c.js": 1})
        # 허용 목록은 부분 일치가 아니다
        self.put("ui/dashboard/c.js", "const a = '파일 탐색기 열기';\n")
        self.assertEqual(self.counts(), {"ui/dashboard/c.js": 1})
        # 옛 화면 보충 표(R13 T-A1b 에서 비웠고 T-B3 에서 격리했다)는 더 이상 문구 표가 아니다 - 같은 이름으로 다시 만들어 한글 문구를 넣으면 센다
        self.put("ui/dashboard/winset-strings.js", "global.PC.wsStrings = { 'a.b': ['표', 'Table'] };\n")
        self.assertEqual(self.counts(), {"ui/dashboard/c.js": 1, "ui/dashboard/winset-strings.js": 1})
        # 설치기 표 파일 밖(ui.rs 등)의 한글은 센다 - 표 파일 하나만 면제다
        self.put("crates/pcdeck-setup/src/ui.rs", 'const T: &str = "설치";\n')
        self.assertEqual(self.counts().get("crates/pcdeck-setup/src/ui.rs"), 1)
        self.assertNotIn("crates/pcdeck-setup/src/text.rs", self.counts())

    def write_baseline(self, files):
        self.put("tools/hardcoded_text_baseline.json", json.dumps({"files": files}, ensure_ascii=False))

    def test_baseline_increase_fails_decrease_passes_and_raise_is_refused(self):
        self.put("crates/pcdeck/src/a.rs", 'fn a() { f("하나"); f("둘"); }\n')
        # 기준선이 없으면 도구 오류(조용히 통과하지 않음)
        code, out = self.tool()
        self.assertEqual(code, 2, out)
        # 처음 한 번 --init-baseline, 두 번째는 거부
        code, out = self.tool("--init-baseline")
        self.assertEqual(code, 0, out)
        self.assertEqual(json.loads((self.root / "tools/hardcoded_text_baseline.json").read_text(encoding="utf-8"))["files"],
                         {"crates/pcdeck/src/a.rs": 2})
        code, out = self.tool("--init-baseline")
        self.assertEqual(code, 1, out)
        # 같으면 통과
        code, out = self.tool()
        self.assertEqual(code, 0, out)
        # 늘면 실패(지적 줄에 파일·줄 표시) — 기준선에 없는 새 파일도 늘어난 것
        self.put("crates/pcdeck/src/a.rs", 'fn a() { f("하나"); f("둘"); f("셋"); }\n')
        self.put("ui/dashboard/new.js", "const a = '새 글자';\n")
        code, out = self.tool()
        self.assertEqual(code, 1, out)
        self.assertIn("crates/pcdeck/src/a.rs: 3개 > 기준선 2개", out)
        self.assertIn("ui/dashboard/new.js: 1개 > 기준선 0개", out)
        # 늘어난 채로 --update-baseline = 거부, 기준선 그대로
        code, out = self.tool("--update-baseline")
        self.assertEqual(code, 1, out)
        self.assertIn("[거부]", out)
        self.assertEqual(json.loads((self.root / "tools/hardcoded_text_baseline.json").read_text(encoding="utf-8"))["files"],
                         {"crates/pcdeck/src/a.rs": 2})
        # 줄면 통과 + 안내, --update-baseline 으로 낮춤
        (self.root / "ui/dashboard/new.js").write_text("const a = 'new';\n", encoding="utf-8")
        self.put("crates/pcdeck/src/a.rs", 'fn a() { f("하나"); }\n')
        code, out = self.tool()
        self.assertEqual(code, 0, out)
        self.assertIn("기준선을 낮추세요", out)
        code, out = self.tool("--update-baseline")
        self.assertEqual(code, 0, out)
        self.assertEqual(json.loads((self.root / "tools/hardcoded_text_baseline.json").read_text(encoding="utf-8"))["files"],
                         {"crates/pcdeck/src/a.rs": 1})
        # 게이트 모드는 기준선과 무관하게 0 이어야 통과
        code, out = self.tool("--gate")
        self.assertEqual(code, 1, out)
        self.put("crates/pcdeck/src/a.rs", 'fn a() { f("one"); }\n')
        code, out = self.tool("--gate")
        self.assertEqual(code, 0, out)

    def test_missing_scope_folder_is_tool_error(self):
        code, out = run("check_hardcoded_text.py", "--root", str(FIX / "no-such-dir"))
        self.assertEqual(code, 2, out)

    def test_repo_is_within_baseline(self):
        # 실제 저장소: 기준선 파일이 있고, 어느 파일도 기준선을 넘지 않는다(이전 중 — 게이트에서는 0)
        code, out = run("check_hardcoded_text.py")
        self.assertEqual(code, 0, out)
        self.assertIn("통과", out)


class ThemeCheck(unittest.TestCase):
    """R13-T-A2a 테마 검사기(SPEC-R13 D-6·D-9). 실제 표·CSS 를 복사한 가짜 저장소 트리를 저장소 temp/ 아래에 만들고 시험 끝에 정리한다."""

    REPO_TEMP = HERE.parent / "temp"
    REAL_TABLE = HERE.parent / check_theme.TABLE

    def setUp(self):
        self.REPO_TEMP.mkdir(exist_ok=True)
        self._tmp = tempfile.TemporaryDirectory(prefix="theme-check-", dir=self.REPO_TEMP)
        self.root = pathlib.Path(self._tmp.name)
        self.table = self.REAL_TABLE.read_text(encoding="utf-8")
        self.put(check_theme.TABLE, self.table)
        self.put("crates/pcdeck/src/main.rs", "mod theme;\nfn main() {}\n")
        self.put("crates/pcdeck-setup/src/main.rs", "fn main() {}\n")
        self.put(check_theme.CSS, (HERE.parent / check_theme.CSS).read_text(encoding="utf-8"))

    def tearDown(self):
        self._tmp.cleanup()  # 성공·실패와 관계없이 이 시험이 만든 폴더만 정리(R-018)

    def put(self, rel, text):
        p = self.root / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text, encoding="utf-8", newline="\n")
        return p

    def tool(self, *args):
        return run("check_theme.py", "--root", str(self.root), *args)

    def test_copy_of_the_real_tree_passes(self):
        code, out = self.tool()
        self.assertEqual(code, 0, out)
        self.assertIn("미달 0", out)

    def test_negative_control_low_contrast_pair_fails(self):
        # 밝은 테마 보조 글자를 바탕과 거의 같은 색으로 → Muted/Bg·Muted/Card 등 본문 짝이 미달
        bad = self.table.replace('e(Color::Muted, "muted", 0x8f9bb3, 0x4f5a67,', 'e(Color::Muted, "muted", 0x8f9bb3, 0xd0d4da,')
        self.assertNotEqual(bad, self.table, "표 줄 모양이 바뀌었으면 이 시험을 고칠 것")
        self.put(check_theme.TABLE, bad)
        code, out = self.tool()
        self.assertEqual(code, 1, out)
        self.assertIn("light Muted on Bg", out)
        # 순수 함수도 같은 결과
        entries, pairs = check_theme.read_table(bad)
        _, problems = check_theme.check_pairs(entries, pairs)
        self.assertTrue(any("Muted on Card" in p for p in problems), problems)

    def test_contrast_formula_known_values(self):
        self.assertAlmostEqual(check_theme.contrast((0, 0, 0), (255, 255, 255)), 21.0, places=6)
        self.assertAlmostEqual(check_theme.contrast((0x77, 0x77, 0x77), (255, 255, 255)), 4.48, places=2)

    def test_negative_control_color_literal_outside_the_table_is_caught(self):
        self.put("crates/pcdeck/src/bar/paint.rs", "\n".join([
            "fn a() -> (u8, u8, u8) { (0x12, 0x34, 0x56) }",
            "fn b() -> u32 { gfx::argb((255, 255, 255), 0x14) }",
            "fn c() -> COLORREF { rgb(12, 14, 22) }",
            "fn d() -> COLORREF { COLORREF(0x00161922) }",
            "",
        ]))
        code, out = self.tool()
        self.assertEqual(code, 1, out)
        found, _ = check_theme.color_literals((self.root / "crates/pcdeck/src/bar/paint.rs").read_text(encoding="utf-8"))
        kinds = sorted({k for _, k, _ in found})
        self.assertEqual(kinds, ["0x00bbggrr", "colorref-literal", "dec-tuple-in-color-call", "hex-tuple", "rgb-call"], found)
        self.assertEqual(len({ln for ln, _, _ in found}), 4, found)

    def test_comments_strings_tests_and_exempt_pass(self):
        self.put("crates/pcdeck/src/a.rs", "\n".join([
            "//! 머리말 (0x12, 0x34, 0x56)",
            "// 주석 rgb(1, 2, 3)",
            "/* 블록 COLORREF(5) /* 중첩 (0x01, 0x02, 0x03) */ */",
            'fn s() -> &\'static str { "(0x12, 0x34, 0x56)" }',
            "fn k() { SetLayeredWindowAttributes(h, COLORREF(0), a, LWA_ALPHA); } // theme-exempt: 색 키 안 씀",
            "fn ok() -> (u8, u8, u8) { theme::get(Color::Text) }",
            "#[cfg(test)]",
            "mod tests {",
            "    #[test] fn t() { assert_eq!(f(), (0xff, 0x00, 0x00)); }",
            "}",
            "#[test]",
            "fn lone() { let _ = gfx::argb((1, 2, 3), 9); }",
            "#[cfg(test)]",
            "mod a_side;",
            "",
        ]))
        self.put("crates/pcdeck/src/a/a_side.rs", "pub const X: (u8, u8, u8) = (0x01, 0x02, 0x03);\n")
        self.put("crates/pcdeck/src/bar/tests.rs", "const X: (u8, u8, u8) = (0x01, 0x02, 0x03);\n")
        code, out = self.tool()
        self.assertEqual(code, 0, out)
        # 이유 없는 표시는 표시가 아니다
        self.put("crates/pcdeck/src/b.rs", "fn k() { f(COLORREF(0)); } // theme-exempt:\n")
        code, out = self.tool()
        self.assertEqual(code, 1, out)
        self.assertIn("crates/pcdeck/src/b.rs:1", out)

    def test_setup_baseline_is_zero(self):
        # R13 T-B5: 설치기가 앱의 테마 표를 #[path] 로 읽게 되어 기준선이 0 이다 - 설치기 소스에 표 밖 색이 한 곳이라도 있으면 실패
        self.assertEqual(check_theme.SETUP_BASELINE, {})
        self.put("crates/pcdeck-setup/src/ui.rs", "fn draw() { let _ = 1; }\n")
        code, out = self.tool()
        self.assertEqual(code, 0, out)
        self.put("crates/pcdeck-setup/src/ui.rs", "const MORE: (u8, u8, u8) = (0x01, 0x02, 0x03);\n")
        code, out = self.tool()
        self.assertEqual(code, 1, out)
        self.assertIn("늘어남", out)
        self.assertIn("crates/pcdeck-setup/src/ui.rs", out)
        # 같은 줄 theme-exempt(이유 있음)와 시험 항목은 센다고 하지 않는다
        self.put("crates/pcdeck-setup/src/ui.rs", "const MORE: (u8, u8, u8) = (0x01, 0x02, 0x03); // theme-exempt: 시험 색\n#[cfg(test)]\nmod tests { const T: (u8, u8, u8) = (0x01, 0x02, 0x03); }\n")
        code, out = self.tool()
        self.assertEqual(code, 0, out)
        # 다른 파일의 색도 마찬가지
        self.put("crates/pcdeck-setup/src/other.rs", "const X: (u8, u8, u8) = (0x01, 0x02, 0x03);\n")
        code, out = self.tool()
        self.assertEqual(code, 1, "기준선에 없는 파일 = 0")

    def test_css_mismatch_is_report_only_unless_strict(self):
        css = (HERE.parent / check_theme.CSS).read_text(encoding="utf-8")
        renamed = css.replace("--muted:", "--muted-text:")
        self.assertNotEqual(renamed, css)
        self.put(check_theme.CSS, renamed)
        code, out = self.tool()
        self.assertEqual(code, 0, out)
        self.assertIn("CSS 에만: --muted-text", out)
        self.assertIn("표에만: muted", out)  # 밝은·어두운 둘 다 이름이 바뀌어 표에만 남는다
        code, out = self.tool("--strict")
        self.assertEqual(code, 1, out)
        light, dark = check_theme.read_css(":root { --text: #FFF; --x: 1px; }\n@media (prefers-color-scheme: dark) { :root { --text: #000000; } }\n")
        self.assertEqual((light, dark), ({"text": "#ffffff"}, {"text": "#000000"}))

    def test_theme_attribute_css_blocks_are_read(self):
        css = (
            ':root, :root[data-theme="dark"] { --text: #FFF; --derived: color-mix(in srgb, var(--text) 9%, transparent); }\n'
            ':root[data-theme="light"] { --text: #000000; }\n'
            ':root[data-theme="high_contrast"] { --text: CanvasText; --bg: Canvas; --accent: LinkText; --x: 1px; }\n'
        )
        light, dark = check_theme.read_css(css)
        self.assertEqual((light, dark), ({"text": "#000000"}, {"text": "#ffffff"}), "16진 값인 변수만, 섞어 만든 값은 읽지 않는다")
        self.assertEqual(check_theme.read_css_hc(css), {"text": "CanvasText", "bg": "Canvas", "accent": "LinkText"})
        self.assertIsNone(check_theme.read_css_hc(":root { --text: #fff; }"))

    def test_high_contrast_system_color_must_match_the_table(self):
        css = (HERE.parent / check_theme.CSS).read_text(encoding="utf-8")
        # 표의 accent 고대비 칸 = HotLight(→ LinkText). 다른 시스템 색으로 바꾸면 --strict 가 잡는다
        bad = css.replace("--accent: LinkText;", "--accent: Highlight;", 1)
        self.assertNotEqual(bad, css)
        self.put(check_theme.CSS, bad)
        code, out = self.tool()
        self.assertEqual(code, 0, "기본 모드는 보고만\n" + out)
        self.assertIn("고대비 값 다름: accent", out)
        code, out = self.tool("--strict")
        self.assertEqual(code, 1, out)
        # 고대비 블록이 통째로 없으면 29개 전부 빠진 것으로 센다
        gone = css.replace(':root[data-theme="high_contrast"]', ':root[data-theme="unused"]')
        self.put(check_theme.CSS, gone)
        code, out = self.tool("--strict")
        self.assertEqual(code, 1, out)
        self.assertIn("고대비 CSS 에 없음: --bg", out)

    def test_table_must_stay_self_contained(self):
        self.put(check_theme.TABLE, "use crate::win::rgb;\n" + self.table)
        code, out = self.tool()
        self.assertEqual(code, 1, out)
        self.assertIn("기대는 줄 1", out)

    def test_missing_table_is_tool_error(self):
        code, out = run("check_theme.py", "--root", str(FIX / "no-such-dir"))
        self.assertEqual(code, 2, out)

    def test_repo_passes(self):
        code, out = run("check_theme.py")
        self.assertEqual(code, 0, out)
        self.assertIn("통과", out)


if __name__ == "__main__":
    unittest.main(verbosity=2)
