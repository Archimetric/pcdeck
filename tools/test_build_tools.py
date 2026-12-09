"""leak_values.py · build_release.py · check_ui_comments.py · check_pe_pdb.py 자기 시험 - 빌드 없이.

가짜 환경·가짜 cargo(주입한 run 함수)로 확인한다:
- leak_values: 저장소 안 출력 거부 · 값을 stdout/stderr 에 내지 않음 · ipconfig 파싱(IPv4·IPv6·MAC 3형식) ·
  Tailscale·추가 파일·빌드 경로 수집 · 중복 제거
- build_release: RUSTFLAGS(CARGO_ENCODED_RUSTFLAGS) 조립 · remap 순서(겹치는 접두사) · 경로 값이 로그에 안 나옴 ·
  값 파일 정리 · 발견이면 RELEASE-SHA256.txt 없음 · 기능 스위치 거부 · 시험 기능 검사 ·
  --setup(S5): 앱 다음 설치기 빌드(같은 remap + 담을 파일 경로·해시 환경 변수) · 설치기도 기능·누출·PDB 검사 · 시험 표식 바이너리 검사 ·
  담긴 앱 바이트 확인 · 설치기 PE 검사(실제 산출물로 DependentLoadFlags·asInvoker·가져오기 허용 목록 + 앱 = 음성 대조)
- check_ui_comments: 개발자 경로·이름 패턴 검출, 값(줄 내용) 미출력
- check_pe_pdb: 합성 PE 의 RSDS 경로 해석 + (있으면) 실제 release exe

가짜 값은 전부 허구다. 시험이 만든 임시 폴더는 성공·실패와 관계없이 끝에 정리한다(TemporaryDirectory).

실행:  python -I -X utf8 tools/test_build_tools.py        (0 = 전부 통과)
"""

import contextlib
import io
import json
import os
import pathlib
import struct
import subprocess
import sys
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import build_release  # noqa: E402
import check_pe_pdb  # noqa: E402
import check_ui_comments  # noqa: E402
import leak_values  # noqa: E402

REPO_ROOT = HERE.parent

FAKE_USER = "fakeuser-q7"
FAKE_HOST = "FAKE-PC-77"
FAKE_HOME = f"C:\\Users\\{FAKE_USER}"
FAKE_CARGO_HOME = f"C:\\Users\\{FAKE_USER} space\\.cargo"  # 공백 포함 - RUSTFLAGS 로는 깨지는 경우
FAKE_SYSROOT = f"C:\\Users\\{FAKE_USER}\\.rustup\\toolchains\\fake-toolchain"
FAKE_IPCONFIG = (
    "Windows IP 구성\n"
    "   호스트 이름 . . . . . . . . : FAKE-PC-77\n"
    "이더넷 어댑터 이더넷:\n"
    "   물리적 주소 . . . . . . . . : AA-BB-CC-11-22-33\n"
    "   IPv6 주소 . . . . . . . . . : 2001:db8:aa:bb::42\n"
    "   임시 IPv6 주소. . . . . . . : 2001:db8:aa:bb:1111:2222:3333:4444\n"
    "   링크-로컬 IPv6 주소 . . . . : fe80::1234:5678%12(기본 설정)\n"
    "   IPv4 주소 . . . . . . . . . : 10.250.9.9(기본 설정)\n"
    "   IPv4 주소 . . . . . . . . . : 127.0.0.1\n"
    "   서브넷 마스크 . . . . . . . : 255.255.255.0\n"
    "터널 어댑터:\n"
    "   물리적 주소 . . . . . . . . : 00-00-00-00-00-00-00-E0\n"
    "   물리적 주소 . . . . . . . . : 00-00-00-00-00-00\n"
)
FAKE_TAILSCALE = json.dumps({
    "Self": {"HostName": "fake-ts-host", "DNSName": "fake-ts-host.tail-fake1.ts.net."},
    "MagicDNSSuffix": "tail-fake1.ts.net",
})
FAKE_BUILD_PATHS = ["C:\\fake-repo-q7", "C:\\fake-repo-q7\\target", FAKE_CARGO_HOME, "C:\\Users\\fakeuser-q7\\AppData\\Local\\Temp"]


def fake_groups():
    env = {
        "USERNAME": FAKE_USER,
        "USERPROFILE": FAKE_HOME,
        "COMPUTERNAME": FAKE_HOST,
        "USERDOMAIN": FAKE_HOST,  # COMPUTERNAME 과 같음 -> 중복 제거 대상
        "LOCALAPPDATA": FAKE_HOME + "\\AppData\\Local",
        "APPDATA": "",  # 비어 있으면 건너뜀
    }
    return leak_values.collect_values(
        env, FAKE_HOST, FAKE_IPCONFIG, [" Fake Name ", "fake@example.invalid"], ["FAKEVOL", ""],
        path_values=FAKE_BUILD_PATHS, gh_login="fake-gh-login\n", tailscale_json=FAKE_TAILSCALE,
        extra_lines=["FAKE-DEV-ROOT-Q7", ""],
    )


def run_main(func, argv, **kwargs):
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        rc = func(argv, **kwargs)
    return rc, out.getvalue(), err.getvalue()


class LeakValuesTests(unittest.TestCase):
    def test_rejects_output_inside_repo(self):
        target = REPO_ROOT / "_leakvals_test_must_not_exist.txt"
        self.assertFalse(target.exists())
        rc, _out, err = run_main(leak_values.main, [str(target)], gather=fake_groups)
        self.assertEqual(rc, 2)
        self.assertIn("저장소 안", err)
        self.assertFalse(target.exists(), "저장소 안 거부인데 파일이 만들어짐")

    def test_rejects_inside_repo_subfolder_via_dotdot(self):
        target = REPO_ROOT / "tools" / ".." / "_leakvals_test_must_not_exist.txt"
        rc, _out, _err = run_main(leak_values.main, [str(target)], gather=fake_groups)
        self.assertEqual(rc, 2)
        self.assertFalse((REPO_ROOT / "_leakvals_test_must_not_exist.txt").exists())

    def test_rejects_missing_parent_and_directory(self):
        with tempfile.TemporaryDirectory(prefix="pcdeck-buildtest-") as tmp:
            rc, _o, _e = run_main(leak_values.main, [str(pathlib.Path(tmp) / "no" / "such" / "v.txt")], gather=fake_groups)
            self.assertEqual(rc, 2)
            rc, _o, _e = run_main(leak_values.main, [tmp], gather=fake_groups)
            self.assertEqual(rc, 2)

    def test_values_never_on_stdout_or_stderr(self):
        groups = fake_groups()
        values = [v for vs in groups.values() for v in vs]
        self.assertGreaterEqual(len(values), 25)
        with tempfile.TemporaryDirectory(prefix="pcdeck-buildtest-") as tmp:
            path = pathlib.Path(tmp) / "vals.txt"
            rc, out, err = run_main(leak_values.main, [str(path)], gather=fake_groups)
            self.assertEqual(rc, 0)
            text = path.read_text(encoding="utf-8")
            for value in values:
                self.assertIn(value, text.splitlines())
                self.assertNotIn(value.lower(), (out + err).lower(), "값이 출력에 샜다")
            self.assertIn(f"값 {len(values)}개 저장", out)

    def test_empty_collection_fails_without_file(self):
        empty = {"환경 변수": [], "호스트 이름": []}
        with tempfile.TemporaryDirectory(prefix="pcdeck-buildtest-") as tmp:
            path = pathlib.Path(tmp) / "vals.txt"
            rc, _o, _e = run_main(leak_values.main, [str(path)], gather=lambda: empty)
            self.assertEqual(rc, 1)
            self.assertFalse(path.exists())

    def test_collect_values_shapes(self):
        groups = fake_groups()
        env_values = groups["환경 변수"]
        self.assertIn(FAKE_USER, env_values)
        self.assertIn(FAKE_HOME, env_values)
        self.assertIn(FAKE_HOME.replace("\\", "/"), env_values)  # 슬래시 변형
        self.assertEqual(groups["호스트 이름"], [], "COMPUTERNAME 과 같은 호스트 이름은 중복 제거")
        self.assertEqual(groups["IPv4"], ["10.250.9.9"], "127./255. 제외")
        self.assertEqual(groups["IPv6"], ["2001:db8:aa:bb::42", "2001:db8:aa:bb:1111:2222:3333:4444"], "fe80:: 제외")
        self.assertEqual(groups["MAC"], ["AA-BB-CC-11-22-33", "AA:BB:CC:11:22:33", "AABBCC112233"])
        self.assertEqual(groups["git"], ["Fake Name", "fake@example.invalid"])
        self.assertEqual(groups["GitHub"], ["fake-gh-login"])
        self.assertEqual(groups["Tailscale"], ["fake-ts-host", "fake-ts-host.tail-fake1.ts.net", "tail-fake1.ts.net"])
        self.assertEqual(groups["볼륨 이름"], ["FAKEVOL"])
        self.assertEqual(groups["추가 파일"], ["FAKE-DEV-ROOT-Q7"])
        paths = groups["빌드 경로"]
        for expected in FAKE_BUILD_PATHS[:2] + [FAKE_BUILD_PATHS[2]]:
            self.assertIn(expected, paths)
            self.assertIn(expected.replace("\\", "/"), paths, "슬래시 변형")

    def test_optional_sources_missing_are_skipped(self):
        groups = leak_values.collect_values({}, "", "", [], [])
        self.assertTrue(all(v == [] for v in groups.values()))

    def test_parse_ipv4_skips_prefixes(self):
        text = "IPv4 Address. . . : 0.0.0.0\nIPv4 Address. . . : 127.1.1.1\nIPv4 Address. . . : 192.0.2.7(Preferred)\n"
        self.assertEqual(leak_values.parse_ipv4(text), ["192.0.2.7"])

    def test_parse_ipv6_variants(self):
        text = (
            "   IPv6 Address. . . . . . . . . . . : 2001:db8::7\n"
            "   Temporary IPv6 Address. . . . . . : 2001:DB8::8(Preferred)\n"
            "   Link-local IPv6 Address . . . . . : FE80::abcd%5(Preferred)\n"
            "   IPv6 Address. . . . . . . . . . . : ::1\n"
            "   Default Gateway . . . . . . . . . : fe80::1%5\n"
        )
        self.assertEqual(leak_values.parse_ipv6(text), ["2001:db8::7", "2001:DB8::8"])

    def test_parse_tailscale(self):
        self.assertEqual(leak_values.parse_tailscale("not json"), [])
        self.assertEqual(leak_values.parse_tailscale("[]"), [])
        self.assertEqual(leak_values.parse_tailscale("{}"), [])
        nested = json.dumps({"Self": {"HostName": "h1"}, "CurrentTailnet": {"MagicDNSSuffix": "x.ts.net"}})
        self.assertEqual(leak_values.parse_tailscale(nested), ["h1", "x.ts.net"])

    def test_read_extra_lines(self):
        with tempfile.TemporaryDirectory(prefix="pcdeck-buildtest-") as tmp:
            path = pathlib.Path(tmp) / "extra.txt"
            path.write_text("\ufeff# 주석\nFAKE-ONE\n\n  FAKE-TWO  \n", encoding="utf-8")
            self.assertEqual(leak_values.read_extra_lines(path), ["FAKE-ONE", "FAKE-TWO"])
            self.assertEqual(leak_values.read_extra_lines(pathlib.Path(tmp) / "none.txt"), [])

    def test_cargo_home_rule_matches_build_release(self):
        for env in ({}, {"CARGO_HOME": "A:/x/.cargo"}, {"CARGO_HOME": FAKE_CARGO_HOME}):
            self.assertEqual(leak_values.cargo_home_path(env), build_release.cargo_home_path(env))

    def test_build_paths_cover_every_remapped_path(self):
        """remap 하는 바로 그 경로(저장소·CARGO_HOME·sysroot)가 값 목록에 들어가야 음성 대조가 된다."""
        env = {"CARGO_HOME": FAKE_CARGO_HOME}
        values = leak_values.build_path_values(env)
        self.assertIn(str(REPO_ROOT), values)
        self.assertIn(str(REPO_ROOT / "target"), values)
        self.assertIn(build_release.cargo_home_path(env), values)
        self.assertIn(tempfile.gettempdir(), values)
        sysroot = subprocess.run(["rustc", "--print", "sysroot"], capture_output=True, text=True, encoding="utf-8").stdout.strip()
        if sysroot:
            self.assertIn(os.path.normpath(sysroot), values)
        # build_release 가 만드는 remap 의 FROM 이 모두 값 목록에 있다
        flags = build_release.remap_flags(build_release.cargo_home_path(env), os.path.normpath(str(REPO_ROOT)), os.path.normpath(sysroot or "A:\\sys"))
        for flag in flags:
            from_path = flag[len("--remap-path-prefix="):].rsplit("=", 1)[0]
            self.assertIn(from_path, values + ["A:\\sys"])

    def test_real_run_prints_no_real_values(self):
        """이 PC 에서 실제로 돌려서(ipconfig·git·gh·볼륨·경로) 값이 출력에 안 새는지. 값은 메모리에서만 대조한다."""
        with tempfile.TemporaryDirectory(prefix="pcdeck-buildtest-") as tmp:
            path = pathlib.Path(tmp) / "vals.txt"
            proc = subprocess.run(
                [sys.executable, "-I", "-X", "utf8", str(HERE / "leak_values.py"), str(path)],
                capture_output=True, timeout=180,
            )
            shown = (proc.stdout + proc.stderr).decode("utf-8", errors="replace").lower()
            self.assertEqual(proc.returncode, 0)
            written = [v for v in path.read_text(encoding="utf-8").splitlines() if v and not v.startswith("#")]
            self.assertGreater(len(written), 0)
            self.assertIn(str(REPO_ROOT).lower(), [w.lower() for w in written], "저장소 루트가 값 목록에 있어야 한다")
            for value in written:
                if len(value) >= 4:  # 한두 글자 값은 "값 3개" 같은 문구와 우연히 겹친다
                    self.assertNotIn(value.lower(), shown, "실제 값이 출력에 샜다")


class UiCommentsTests(unittest.TestCase):
    def test_patterns(self):
        hits = check_ui_comments.scan_text(
            "ok line\n"
            "// see C:\\dev\\master\\docs\\x.md\n"
            "// see D:/work/thing\n"
            "fetch('https://example.invalid/a')\n"
            "// 확인 \x54om 이 했다\n"
            "// \x54om이 했다\n"
            "// Atom Tomorrow\n"
            "path = '/master/docs'\n"
        )
        self.assertEqual([n for n, _p in hits], [2, 2, 3, 5, 6, 8])
        self.assertEqual(sorted({p for _n, p in hits}), ["개발자 이름", "개발자 폴더 master", "드라이브 절대 경로"])

    def test_real_ui_folder_is_clean(self):
        scanned, found = check_ui_comments.scan_dir(REPO_ROOT / "ui")
        self.assertGreater(scanned, 10)
        self.assertEqual(found, [], "ui/ 에 개발자 경로·이름이 남아 있다")

    def test_main_reports_without_line_content(self):
        with tempfile.TemporaryDirectory(prefix="pcdeck-buildtest-") as tmp:
            ui = pathlib.Path(tmp) / "ui"
            (ui / "sub").mkdir(parents=True)
            (ui / "sub" / "a.js").write_text("// 위치 C:\\Users\\fakeuser-q7\\x\nok\n", encoding="utf-8")
            (ui / "b.css").write_text("/* fine */\n", encoding="utf-8")
            rc, out, err = run_main(check_ui_comments.main, [str(ui)])
            self.assertEqual(rc, 1)
            self.assertIn("sub/a.js:1", out)
            self.assertNotIn("fakeuser-q7", out + err, "줄 내용이 출력에 샜다")

    def test_main_clean_and_usage_errors(self):
        with tempfile.TemporaryDirectory(prefix="pcdeck-buildtest-") as tmp:
            ui = pathlib.Path(tmp) / "ui"
            ui.mkdir()
            rc, _o, _e = run_main(check_ui_comments.main, [str(ui)])
            self.assertEqual(rc, 2, "빈 폴더는 통과가 아니다")
            (ui / "a.js").write_text("// clean\n", encoding="utf-8")
            rc, _o, _e = run_main(check_ui_comments.main, [str(ui)])
            self.assertEqual(rc, 0)
            rc, _o, _e = run_main(check_ui_comments.main, [str(ui / "missing")])
            self.assertEqual(rc, 2)


def make_pe(pdb_name, with_debug=True):
    """RSDS 기록 1개를 가진 최소 PE32+ 바이트열(합성)."""
    dos = bytearray(0x80)
    dos[0:2] = b"MZ"
    struct.pack_into("<I", dos, 0x3C, 0x80)
    file_header = struct.pack("<HHIIIHH", 0x8664, 1, 0, 0, 0, 240, 0x22)
    opt = bytearray(240)
    struct.pack_into("<H", opt, 0, 0x20B)
    struct.pack_into("<I", opt, 108, 16)
    if with_debug:
        struct.pack_into("<II", opt, 112 + 8 * 6, 0x1000, 28)
    section = bytearray(40)
    section[:6] = b".rdata"
    struct.pack_into("<IIII", section, 8, 0x200, 0x1000, 0x200, 0x400)
    blob = b"RSDS" + bytes(16) + struct.pack("<I", 1) + pdb_name.encode("utf-8") + b"\0"
    entry = struct.pack("<IIHHIIII", 0, 0, 0, 0, 2, len(blob), 0x1040, 0x440)
    image = bytearray(dos + b"PE\0\0" + file_header + opt + section)
    image.extend(bytes(0x400 - len(image)))
    image.extend(entry)
    image.extend(bytes(0x440 - len(image)))
    image.extend(blob)
    return bytes(image)


class PePdbTests(unittest.TestCase):
    def test_filename_only(self):
        paths = check_pe_pdb.rsds_paths(make_pe("pcdeck.pdb"))
        self.assertEqual(paths, ["pcdeck.pdb"])
        self.assertFalse(check_pe_pdb.has_directory_part(paths[0]))

    def test_absolute_path_is_flagged(self):
        for bad in ("C:\\fake\\target\\release\\deps\\pcdeck.pdb", "rel/dir/pcdeck.pdb", "D:pcdeck.pdb"):
            paths = check_pe_pdb.rsds_paths(make_pe(bad))
            self.assertEqual(paths, [bad])
            self.assertTrue(check_pe_pdb.has_directory_part(paths[0]), bad)

    def test_no_debug_directory_is_empty(self):
        self.assertEqual(check_pe_pdb.rsds_paths(make_pe("x.pdb", with_debug=False)), [])

    def test_not_pe_raises(self):
        for data in (b"", b"not a pe", b"MZ" + bytes(10), bytes(0x100)):
            with self.assertRaises(check_pe_pdb.NotPeError):
                check_pe_pdb.rsds_paths(data)

    def test_main_exit_codes(self):
        with tempfile.TemporaryDirectory(prefix="pcdeck-buildtest-") as tmp:
            good = pathlib.Path(tmp) / "good.exe"
            bad = pathlib.Path(tmp) / "bad.exe"
            junk = pathlib.Path(tmp) / "junk.exe"
            good.write_bytes(make_pe("g.pdb"))
            bad.write_bytes(make_pe("C:\\fake-dir-q7\\b.pdb"))
            junk.write_bytes(b"hello")
            self.assertEqual(run_main(check_pe_pdb.main, [str(good)])[0], 0)
            rc, out, err = run_main(check_pe_pdb.main, [str(good), str(bad)])
            self.assertEqual(rc, 1)
            self.assertNotIn("fake-dir-q7", out + err, "PDB 경로 값이 출력에 샜다")
            self.assertEqual(run_main(check_pe_pdb.main, [str(junk)])[0], 2)
            self.assertEqual(run_main(check_pe_pdb.main, [str(pathlib.Path(tmp) / "none.exe")])[0], 2)
            self.assertEqual(run_main(check_pe_pdb.main, [])[0], 2)

    def test_real_release_exes_if_built(self):
        found = 0
        for name in build_release.ARTIFACTS:
            exe = REPO_ROOT / "target" / "release" / name
            if exe.is_file():
                found += 1
                paths = check_pe_pdb.rsds_paths(exe.read_bytes())
                self.assertTrue(paths, "release exe 에 RSDS 기록이 있어야 파서가 실제로 검증된 것")
                for p in paths:
                    self.assertFalse(check_pe_pdb.has_directory_part(p), "PDB 경로에 폴더가 있다")
        if not found:
            self.skipTest("target/release 에 exe 없음")


class SetupPeTests(unittest.TestCase):
    """설치기 PE 검사(build_release.check_setup_pe) — PE 아님 거부 + 실제 산출물(있을 때): 설치기 = 통과 모양, 앱 = 음성 대조."""

    def test_not_pe(self):
        with tempfile.TemporaryDirectory(prefix="pcdeck-buildtest-") as d:
            p = pathlib.Path(d) / "x.exe"
            p.write_bytes(b"not a pe at all" * 10)
            with self.assertRaises(build_release.PeError):
                build_release.check_setup_pe(p)

    def test_real_setup_debug_if_built(self):
        p = REPO_ROOT / "target" / "debug" / "pcdeck-setup.exe"
        if not p.is_file():
            self.skipTest("debug 설치기 없음")
        data = p.read_bytes()
        self.assertEqual(build_release.pe_dependent_load_flags(data), 0x800)
        self.assertTrue(any(b'level="asInvoker"' in m for m in build_release.pe_manifests(data)))
        self.assertIn("kernel32.dll", build_release.pe_imports(data))

    def test_real_app_is_negative_control(self):
        p = REPO_ROOT / "target" / "release" / "pcdeck.exe"
        if not p.is_file():
            self.skipTest("release 앱 없음")
        problems = build_release.check_setup_pe(p)
        self.assertTrue(any("DependentLoadFlags" in x for x in problems), problems)
        self.assertTrue(any("asInvoker" in x for x in problems), problems)
        self.assertTrue(any("가져오기" in x for x in problems), problems)

    def test_real_release_setup_if_listed(self):
        sha = REPO_ROOT / "target" / "release" / "RELEASE-SHA256.txt"
        p = REPO_ROOT / "target" / "release" / "pcdeck-setup.exe"
        if not (sha.is_file() and p.is_file() and "pcdeck-setup.exe" in sha.read_text(encoding="utf-8")):
            self.skipTest("build_release --setup 산출물 없음")
        self.assertEqual(build_release.check_setup_pe(p), [])


class Proc:
    def __init__(self, returncode=0, stdout=""):
        self.returncode = returncode
        self.stdout = stdout


class FakeRun:
    """subprocess.run 대역 - cargo·rustc·python 도구 호출을 기록하고 흉내 낸다."""

    def __init__(self, release_dir, cargo_rc=0, leak_values_rc=0, check_rc=0, ui_rc=0, pdb_rc=0,
                 tree_text="", tree_rc=0, setup_rc=0, setup_body=None, artifact_extra=None):
        self.release_dir = release_dir
        # 앱·훅 산출물에 덧붙일 바이트(이름 → 바이트) - 시험 표식·시험 공개 키가 --setup 없이도 잡히는지 확인용
        self.artifact_extra = artifact_extra or {}
        self.cargo_rc, self.leak_values_rc, self.check_rc = cargo_rc, leak_values_rc, check_rc
        self.ui_rc, self.pdb_rc, self.tree_text, self.tree_rc = ui_rc, pdb_rc, tree_text, tree_rc
        self.setup_rc = setup_rc
        # 설치기 내용 만들기(앱·훅 바이트를 받아 설치기 바이트를 돌려줌) — 기본 = 둘을 그대로 담음
        self.setup_body = setup_body or (lambda app, hook: b"MZ fake setup " + app + hook)
        self.calls = []
        self.values_file = None
        self.values_existed_at_check = None
        self.cargo_env = None
        self.setup_env = None

    def __call__(self, cmd, **kwargs):
        self.calls.append(list(cmd))
        if cmd[0] == "rustc":
            return Proc(0, FAKE_SYSROOT + "\n")
        if cmd[0] == "cargo" and cmd[1] == "tree":
            return Proc(self.tree_rc, self.tree_text)
        if cmd[0] == "cargo" and build_release.SETUP_PACKAGE in cmd:
            self.setup_env = kwargs.get("env")
            if self.setup_rc == 0:
                app = (self.release_dir / "pcdeck.exe").read_bytes()
                hook = (self.release_dir / "pcdeck-hook.exe").read_bytes()
                (self.release_dir / build_release.SETUP_EXE).write_bytes(self.setup_body(app, hook))
            return Proc(self.setup_rc)
        if cmd[0] == "cargo":
            self.cargo_env = kwargs.get("env")
            if self.cargo_rc == 0:
                self.release_dir.mkdir(parents=True, exist_ok=True)
                for name in build_release.ARTIFACTS:
                    (self.release_dir / name).write_bytes(b"MZ fake " + name.encode() + self.artifact_extra.get(name, b""))
            return Proc(self.cargo_rc)
        script = pathlib.Path(cmd[4]).name
        if script == "check_ui_comments.py":
            return Proc(self.ui_rc)
        if script == "leak_values.py":
            self.values_file = pathlib.Path(cmd[5])
            self.values_file.write_text("fake-value\n", encoding="utf-8")
            return Proc(self.leak_values_rc)
        if script == "check_leak.py":
            self.values_existed_at_check = pathlib.Path(cmd[cmd.index("--values-file") + 1]).is_file()
            return Proc(self.check_rc)
        if script == "check_pe_pdb.py":
            return Proc(self.pdb_rc)
        raise AssertionError(f"예상 밖 호출: {cmd[:5]}")

    def names(self):
        """호출 순서 요약(검사 순서 확인용)."""
        out = []
        for c in self.calls:
            if c[0] in ("rustc",):
                out.append("rustc")
            elif c[0] == "cargo":
                out.append("cargo-" + c[1])
            else:
                out.append(pathlib.Path(c[4]).name)
        return out


class StaticCrtTests(unittest.TestCase):
    """C 런타임 정적 링크(CTO 결정 2026-11-20): 플래그가 들어가고, VC++ 재배포 DLL 가져오기를 잡는다(음성 대조 포함)."""

    def test_flag_constant(self):
        self.assertEqual(build_release.STATIC_CRT_FLAG, "-Ctarget-feature=+crt-static")

    def test_detects_vcruntime_import_case_insensitive(self):
        self.assertEqual(build_release.forbidden_imports(b"\x00KERNEL32.dll\x00VCRUNTIME140.dll\x00"), ["vcruntime140"])

    def test_clean_binary_has_none(self):
        self.assertEqual(build_release.forbidden_imports(b"\x00KERNEL32.dll\x00USER32.dll\x00bcrypt.dll\x00"), [])


class BuildReleaseTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="pcdeck-buildtest-")
        self.addCleanup(self._tmp.cleanup)
        self.root = pathlib.Path(self._tmp.name)
        self.release_dir = self.root / "repo" / "target" / "release"
        self.temp_dir = self.root / "temp"
        self.temp_dir.mkdir()
        self.env = {"CARGO_HOME": FAKE_CARGO_HOME, "PATH": "x"}

    def run_build(self, argv=(), fake=None, env=None, pe_check=None):
        fake = fake or FakeRun(self.release_dir)
        rc, out, err = run_main(
            build_release.main, list(argv), run=fake, base_env=self.env if env is None else env,
            release_dir=self.release_dir, temp_dir=self.temp_dir, repo_root=self.root / "repo",
            pe_check=pe_check or (lambda _p: []),
        )
        return fake, rc, out, err

    def sha_file(self):
        return self.release_dir / "RELEASE-SHA256.txt"

    # ---- 순수 함수 ----
    def test_remap_flags_three_with_generic_names(self):
        flags = build_release.remap_flags("A:\\h\\.cargo", "A:\\repo", "A:\\sys")
        self.assertEqual(flags, [
            "--remap-path-prefix=A:\\h\\.cargo=cargo",
            "--remap-path-prefix=A:\\repo=pcdeck",
            "--remap-path-prefix=A:\\sys=rust",
        ])

    def test_remap_order_general_prefix_first(self):
        """rustc 는 마지막으로 맞은 규칙을 쓴다 - 겹치면 더 구체적인 것이 뒤."""
        # CARGO_HOME 이 저장소 안
        flags = build_release.remap_flags("A:\\repo\\.cargo", "A:\\repo", "A:\\sys")
        self.assertEqual([f.rsplit("=", 1)[1] for f in flags], ["pcdeck", "cargo", "rust"])
        # 저장소·CARGO_HOME 이 sysroot 안(대소문자 달라도)
        flags = build_release.remap_flags("a:\\SYS\\cargo", "A:\\sys\\repo", "A:\\sys")
        self.assertEqual([f.rsplit("=", 1)[1] for f in flags], ["rust", "cargo", "pcdeck"])
        # 겹침 없으면 입력 순서(cargo, pcdeck, rust) 그대로
        flags = build_release.remap_flags("A:\\a", "A:\\b", "A:\\c")
        self.assertEqual([f.rsplit("=", 1)[1] for f in flags], ["cargo", "pcdeck", "rust"])

    def test_build_env_appends_after_existing_rustflags(self):
        flags = build_release.remap_flags(FAKE_CARGO_HOME, "A:\\repo", FAKE_SYSROOT)
        env = build_release.build_env({"RUSTFLAGS": "-C target-cpu=native -D warnings", "X": "1"}, flags)
        self.assertNotIn("RUSTFLAGS", env)
        self.assertEqual(env["X"], "1")
        parts = env["CARGO_ENCODED_RUSTFLAGS"].split("\x1f")
        self.assertEqual(parts[:3], ["-C", "target-cpu=native", "-D"])
        self.assertEqual(parts[3], "warnings")
        self.assertEqual(parts[4:], flags, "기존 플래그 뒤에 3개가 그대로")
        self.assertTrue(any(" space" in p for p in parts[4:]), "공백 든 경로가 한 인자로 남아야 한다")

    def test_build_env_prefers_existing_encoded(self):
        env = build_release.build_env({"CARGO_ENCODED_RUSTFLAGS": "-Cfoo\x1f-Cbar", "RUSTFLAGS": "-Cignored"}, ["--x=1"])
        self.assertEqual(env["CARGO_ENCODED_RUSTFLAGS"], "-Cfoo\x1f-Cbar\x1f--x=1")

    def test_build_env_without_existing(self):
        env = build_release.build_env({}, ["--a", "--b"])
        self.assertEqual(env["CARGO_ENCODED_RUSTFLAGS"], "--a\x1f--b")

    def test_cargo_home_path(self):
        self.assertEqual(build_release.cargo_home_path({"CARGO_HOME": "A:/x/.cargo"}), os.path.normpath("A:/x/.cargo"))
        fallback = build_release.cargo_home_path({})
        self.assertEqual(pathlib.Path(fallback), pathlib.Path.home() / ".cargo")

    def test_feature_switch_reasons(self):
        reasons = build_release.feature_switch_reasons(
            ["--features", "test-loopback", "--all-features", "--no-default-features", "-Ftest-x", "--features=a,b", "-F", "x"],
            {"CARGO_FEATURE_FOO": "1", "PATH": "x"},
        )
        for expect in ("인자 --features", "인자 --all-features", "인자 --no-default-features", "인자 -Ftest-x", "인자 -F", "환경 변수 CARGO_FEATURE_FOO"):
            self.assertIn(expect, reasons)
        self.assertNotIn("a,b", " ".join(reasons), "=값은 담지 않는다")
        self.assertEqual(build_release.feature_switch_reasons([], {"PATH": "x"}), [])
        cfg = build_release.feature_switch_reasons([], {"RUSTFLAGS": '--cfg feature="test-loopback"'})
        self.assertEqual(cfg, ["기존 rustc 플래그의 feature= cfg"])
        self.assertEqual(build_release.feature_switch_reasons([], {"RUSTFLAGS": "-C target-cpu=native"}), [])

    def test_enabled_test_features(self):
        tree = (
            'pcdeck v0.1.0 (X)\n├── pcdeck-core feature "default"\n'
            '├── pcdeck feature "test-loopback" (command-line)\n'
            '├── pcdeck-core feature "fake-judge"\n├── x feature "test_vectors"\n'
            '├── windows feature "Win32_System_Com"\n├── y feature "testing-tools-lite"\n'
        )
        self.assertEqual(build_release.enabled_test_features(tree), ["fake-judge", "test-loopback", "test_vectors"])
        self.assertEqual(build_release.enabled_test_features('a feature "default"\n'), [])

    def test_tree_commands_cover_both_packages_and_core(self):
        cmds = build_release.tree_commands()
        self.assertTrue(all(c[:2] == ["cargo", "tree"] and "--offline" in c and "features,no-dev" in c for c in cmds))
        pairs = {(c[c.index("-p") + 1], c[c.index("-i") + 1] if "-i" in c else None) for c in cmds}
        self.assertEqual(pairs, {
            ("pcdeck", None), ("pcdeck", "pcdeck-core"), ("pcdeck", "pcdeck"),
            ("pcdeck-hook", None), ("pcdeck-hook", "pcdeck-core"), ("pcdeck-hook", "pcdeck-hook"),
        })

    # ---- main 흐름 ----
    def test_success_flow_writes_sha_and_removes_values(self):
        fake, rc, out, err = self.run_build()
        self.assertEqual(rc, 0, out + err)
        names = fake.names()
        self.assertEqual(names[:3], ["check_ui_comments.py", "rustc", "cargo-build"], "소스 검사가 빌드보다 먼저")
        self.assertEqual(names[3:9], ["cargo-tree"] * 6)
        self.assertEqual(names[9:], ["leak_values.py", "check_leak.py", "check_pe_pdb.py"])
        cargo = [c for c in fake.calls if c[0] == "cargo"][0]
        self.assertEqual(cargo, ["cargo", "build", "--release", "-j", "2", "-p", "pcdeck", "-p", "pcdeck-hook"])
        parts = fake.cargo_env["CARGO_ENCODED_RUSTFLAGS"].split("\x1f")
        self.assertEqual(len(parts), 4)  # remap 3 + C 런타임 정적 1
        self.assertEqual(parts[-1], build_release.STATIC_CRT_FLAG)
        self.assertTrue(parts[0].startswith("--remap-path-prefix=" + os.path.normpath(FAKE_CARGO_HOME) + "=cargo"))
        self.assertTrue(parts[1].endswith("=pcdeck"))
        self.assertTrue(parts[2].startswith("--remap-path-prefix=" + os.path.normpath(FAKE_SYSROOT) + "=rust"))
        self.assertNotIn("CARGO_TARGET_DIR", fake.cargo_env)
        self.assertTrue(fake.values_existed_at_check, "검사 시점에 값 파일이 있어야 한다")
        self.assertFalse(fake.values_file.exists(), "값 파일은 끝에 지운다")
        self.assertTrue(fake.values_file.parent == self.temp_dir and fake.values_file.name.startswith("pcdeck-leakvals-"))
        lines = self.sha_file().read_text(encoding="utf-8").splitlines()
        self.assertEqual([l.split("  ")[1] for l in lines], list(build_release.ARTIFACTS))
        self.assertTrue(all(len(l.split("  ")[0]) == 64 for l in lines))
        check = [c for c in fake.calls if c[0] != "cargo" and c[0] != "rustc" and c[4].endswith("check_leak.py")][0]
        self.assertEqual([pathlib.Path(p).name for p in check[-2:]], list(build_release.ARTIFACTS))
        pdb = [c for c in fake.calls if c[0] != "cargo" and c[0] != "rustc" and c[4].endswith("check_pe_pdb.py")][0]
        self.assertEqual([pathlib.Path(p).name for p in pdb[5:]], list(build_release.ARTIFACTS))
        self.assertIn("켜진 시험 기능 0", out)
        self.assertIn("시험 표식 0", out, "--setup 이 없어도 표식 검사가 돈다")
        self.assertIn("× 산출물 2개", out)

    def test_markers_and_test_public_key_checked_without_setup(self):
        """발견 7: --setup 없이도 앱·훅 산출물 전부에 대해 시험 표식·시험 공개 키 65바이트·시험 키 빌드 표식 검사."""
        key_markers = build_release.test_key_markers()
        self.assertEqual(len(key_markers[0]), 65)
        payloads = [(m.decode("ascii"), m) for m in build_release.TEST_MARKERS]
        payloads += [("시험 공개 키", key_markers[0]), ("시험 키 빌드 표식", key_markers[1])]
        for label, body in payloads:
            for name in build_release.ARTIFACTS:
                with self.subTest(marker=label, artifact=name):
                    fake = FakeRun(self.release_dir, artifact_extra={name: b" ..." + body + b"... "})
                    _f, rc, out, err = self.run_build(fake=fake)
                    self.assertEqual(rc, 1, out + err)
                    self.assertIn("시험 표식", err)
                    self.assertIn(name, err)
                    self.assertFalse(self.sha_file().exists())
        # 깨끗한 산출물은 통과(대조군) - 표식과 비슷한 글자("test-roo", 시험 키 64바이트)는 걸리지 않는다
        near = {"pcdeck.exe": b" test-roo /test-re " + key_markers[0][:64]}
        _f, rc, out, err = self.run_build(fake=FakeRun(self.release_dir, artifact_extra=near))
        self.assertEqual(rc, 0, out + err)
        self.assertTrue(self.sha_file().exists())

    def test_marker_check_failure_to_find_key_definition_is_not_pass(self):
        """시험 공개 키 정의를 못 읽으면(검사 못 함) 통과가 아니라 오류(2) - --setup 없이도."""
        from unittest import mock

        def broken(*_a, **_k):
            raise build_release.ToolError("시험 공개 키 정의를 찾지 못함")

        with mock.patch.object(build_release, "test_key_markers", broken):
            _f, rc, _out, err = self.run_build()
        self.assertEqual(rc, 2)
        self.assertIn("시험 공개 키 정의", err)
        self.assertFalse(self.sha_file().exists())

    def test_log_has_no_path_values(self):
        _fake, rc, out, err = self.run_build()
        self.assertEqual(rc, 0)
        shown = (out + err).lower()
        for secret in (FAKE_CARGO_HOME, FAKE_SYSROOT, FAKE_USER, str(self.root / "repo"), self.temp_dir.name, str(self.root)):
            self.assertNotIn(secret.lower(), shown, "경로 값이 로그에 샜다")
        self.assertIn("경로 3개 바꿈", out)

    def test_leak_found_fails_without_sha_and_removes_stale_one(self):
        self.release_dir.mkdir(parents=True)
        self.sha_file().write_text("stale\n", encoding="utf-8")
        fake, rc, _out, err = self.run_build(fake=FakeRun(self.release_dir, check_rc=1))
        self.assertEqual(rc, 1)
        self.assertIn("누출 발견", err)
        self.assertFalse(self.sha_file().exists(), "발견이면 RELEASE-SHA256.txt 가 없어야 한다(이전 것 포함)")
        self.assertFalse(fake.values_file.exists(), "실패해도 값 파일은 지운다")
        self.assertNotIn("check_pe_pdb.py", fake.names(), "누출이 나오면 거기서 멈춘다")

    def test_checker_usage_error_is_not_pass(self):
        fake, rc, _out, _err = self.run_build(fake=FakeRun(self.release_dir, check_rc=2))
        self.assertEqual(rc, 2)
        self.assertFalse(self.sha_file().exists())
        self.assertFalse(fake.values_file.exists())

    def test_leak_values_failure_is_not_pass(self):
        fake, rc, _out, _err = self.run_build(fake=FakeRun(self.release_dir, leak_values_rc=1))
        self.assertEqual(rc, 2)
        self.assertFalse(self.sha_file().exists())
        self.assertFalse(fake.values_file.exists())

    def test_cargo_failure(self):
        fake, rc, _out, err = self.run_build(fake=FakeRun(self.release_dir, cargo_rc=101))
        self.assertEqual(rc, 3)
        self.assertIn("cargo 빌드 실패", err)
        self.assertIsNone(fake.values_file, "빌드가 실패하면 검사 단계로 가지 않는다")
        self.assertFalse(self.sha_file().exists())

    def test_ui_check_failure_stops_before_build(self):
        fake, rc, _out, err = self.run_build(fake=FakeRun(self.release_dir, ui_rc=1))
        self.assertEqual(rc, 1)
        self.assertIn("ui/", err)
        self.assertEqual(fake.names(), ["check_ui_comments.py"], "소스 검사가 실패하면 cargo 를 부르지 않는다")
        self.assertFalse(self.sha_file().exists())

    def test_ui_check_tool_error_is_not_pass(self):
        fake, rc, _out, _err = self.run_build(fake=FakeRun(self.release_dir, ui_rc=2))
        self.assertEqual(rc, 2)
        self.assertEqual(fake.names(), ["check_ui_comments.py"])

    def test_test_feature_enabled_fails(self):
        tree = 'pcdeck-core feature "test-loopback"\n└── pcdeck feature "test-loopback" (command-line)\n'
        fake, rc, _out, err = self.run_build(fake=FakeRun(self.release_dir, tree_text=tree))
        self.assertEqual(rc, 1)
        self.assertIn("test-loopback", err)
        self.assertFalse(self.sha_file().exists())
        self.assertIsNone(fake.values_file, "시험 기능이 켜져 있으면 누출 검사까지 가지 않는다")

    def test_tree_failure_is_not_pass(self):
        fake, rc, _out, err = self.run_build(fake=FakeRun(self.release_dir, tree_rc=101))
        self.assertEqual(rc, 2)
        self.assertIn("기능 검사를 하지 못", err)
        self.assertFalse(self.sha_file().exists())
        self.assertIsNone(fake.values_file)

    def test_pdb_path_with_folder_fails(self):
        self.release_dir.mkdir(parents=True)
        self.sha_file().write_text("stale\n", encoding="utf-8")
        fake, rc, _out, err = self.run_build(fake=FakeRun(self.release_dir, pdb_rc=1))
        self.assertEqual(rc, 1)
        self.assertIn("PDB", err)
        self.assertFalse(self.sha_file().exists())
        self.assertFalse(fake.values_file.exists())

    def test_pdb_checker_error_is_not_pass(self):
        _fake, rc, _out, _err = self.run_build(fake=FakeRun(self.release_dir, pdb_rc=2))
        self.assertEqual(rc, 2)
        self.assertFalse(self.sha_file().exists())

    def test_keep_values(self):
        fake, rc, out, _err = self.run_build(argv=["--keep-values"])
        self.assertEqual(rc, 0)
        self.assertTrue(fake.values_file.exists())
        self.assertIn(fake.values_file.name, out)
        self.assertNotIn(str(self.temp_dir).lower(), out.lower(), "폴더 경로는 찍지 않고 파일 이름만")

    def test_keep_values_still_kept_on_failure(self):
        fake, rc, _out, _err = self.run_build(argv=["--keep-values"], fake=FakeRun(self.release_dir, check_rc=1))
        self.assertEqual(rc, 1)
        self.assertTrue(fake.values_file.exists())

    # ---- --setup (S5) ----
    def test_setup_success_flow(self):
        fake, rc, out, err = self.run_build(argv=["--setup"])
        self.assertEqual(rc, 0, out + err)
        names = fake.names()
        self.assertEqual(names[:4], ["check_ui_comments.py", "rustc", "cargo-build", "cargo-build"], "앱 다음에 설치기")
        self.assertEqual(names[4:12], ["cargo-tree"] * 8, "설치기 패키지도 기능 검사")
        self.assertEqual(names[12:], ["leak_values.py", "check_leak.py", "check_pe_pdb.py"])
        setup_cmd = [c for c in fake.calls if c[0] == "cargo" and c[1] == "build"][1]
        self.assertEqual(setup_cmd, ["cargo", "build", "--release", "-j", "2", "-p", "pcdeck-setup"])
        # 같은 remap 플래그 + 담을 파일의 경로·해시
        self.assertEqual(fake.setup_env["CARGO_ENCODED_RUSTFLAGS"], fake.cargo_env["CARGO_ENCODED_RUSTFLAGS"])
        for path_var, hash_var, name in build_release.SETUP_PAYLOAD_ENV:
            p = pathlib.Path(fake.setup_env[path_var])
            self.assertTrue(p.is_absolute() and p.name == name)
            self.assertEqual(fake.setup_env[hash_var], build_release.sha256_file(self.release_dir / name))
        check = [c for c in fake.calls if c[0] not in ("cargo", "rustc") and c[4].endswith("check_leak.py")][0]
        self.assertEqual([pathlib.Path(p).name for p in check[-3:]], ["pcdeck.exe", "pcdeck-hook.exe", "pcdeck-setup.exe"])
        pdb = [c for c in fake.calls if c[0] not in ("cargo", "rustc") and c[4].endswith("check_pe_pdb.py")][0]
        self.assertEqual([pathlib.Path(p).name for p in pdb[5:]], ["pcdeck.exe", "pcdeck-hook.exe", "pcdeck-setup.exe"])
        lines = self.sha_file().read_text(encoding="utf-8").splitlines()
        self.assertEqual([l.split("  ")[1] for l in lines], ["pcdeck.exe", "pcdeck-hook.exe", "pcdeck-setup.exe"])
        self.assertIn("시험 표식 0", out)
        shown = (out + err).lower()
        for secret in (str(self.root / "repo"), str(self.release_dir), FAKE_CARGO_HOME):
            self.assertNotIn(secret.lower(), shown, "경로 값이 로그에 샜다")
        for _p, hash_var, _n in build_release.SETUP_PAYLOAD_ENV:
            self.assertNotIn(fake.setup_env[hash_var], shown, "해시 값도 출력하지 않는다")

    def test_setup_markers_fail(self):
        for marker in build_release.TEST_MARKERS:
            fake = FakeRun(self.release_dir, setup_body=lambda app, hook, m=marker: b"MZ " + app + hook + m)
            _f, rc, _out, err = self.run_build(argv=["--setup"], fake=fake)
            self.assertEqual(rc, 1, marker)
            self.assertIn("시험 표식", err)
            self.assertFalse(self.sha_file().exists())

    def test_setup_without_app_bytes_fails(self):
        fake = FakeRun(self.release_dir, setup_body=lambda app, hook: b"MZ no payload " + hook)
        _f, rc, _out, err = self.run_build(argv=["--setup"], fake=fake)
        self.assertEqual(rc, 1)
        self.assertIn("pcdeck.exe", err)
        self.assertFalse(self.sha_file().exists())

    def test_setup_pe_problem_fails_and_unreadable_is_not_pass(self):
        _f, rc, _out, err = self.run_build(argv=["--setup"], pe_check=lambda _p: ["DependentLoadFlags 가 0x800 이 아님(0x0)"])
        self.assertEqual(rc, 1)
        self.assertIn("DependentLoadFlags", err)
        self.assertFalse(self.sha_file().exists())

        def broken(_p):
            raise build_release.PeError("PE 아님")

        _f, rc, _out, _err = self.run_build(argv=["--setup"], pe_check=broken)
        self.assertEqual(rc, 2)
        self.assertFalse(self.sha_file().exists())

    def test_setup_cargo_failure(self):
        fake, rc, _out, _err = self.run_build(argv=["--setup"], fake=FakeRun(self.release_dir, setup_rc=101))
        self.assertEqual(rc, 3)
        self.assertNotIn("check_leak.py", fake.names())
        self.assertFalse(self.sha_file().exists())

    def test_setup_feature_switch_still_refused(self):
        fake, rc, _out, _err = self.run_build(argv=["--setup", "--features", "test-root"])
        self.assertEqual(rc, 2)
        self.assertEqual(fake.calls, [])

    def test_tree_commands_with_setup(self):
        cmds = build_release.tree_commands(setup=True)
        self.assertEqual(len(cmds), 8)
        self.assertIn(["cargo", "tree", "--offline", "-e", "features,no-dev", "-p", "pcdeck-setup", "-i", "pcdeck-setup"], cmds)
        self.assertEqual(build_release.enabled_test_features('pcdeck-setup feature "test-root" (command-line)'), ["test-root"])

    def test_marker_hits(self):
        a = self.root / "a.exe"
        b = self.root / "b.exe"
        a.write_bytes(b"MZ clean")
        b.write_bytes(b"MZ ... /test-root x")
        self.assertEqual(build_release.marker_hits([a]), [])
        self.assertEqual(build_release.marker_hits([a, b]), [("b.exe", "test-root")])

    def test_refuses_cargo_target_dir(self):
        fake, rc, _out, err = self.run_build(env={"CARGO_TARGET_DIR": "X:\\t", "CARGO_HOME": FAKE_CARGO_HOME})
        self.assertEqual(rc, 2)
        self.assertEqual(fake.calls, [])
        self.assertNotIn("X:\\t", err)

    def test_refuses_feature_switches_before_running_anything(self):
        for argv in (["--features", "test-loopback"], ["--all-features"], ["--features=test-calendar"], ["-Ftest-root"], ["--no-default-features"]):
            fake, rc, _out, err = self.run_build(argv=argv)
            self.assertEqual(rc, 2, argv)
            self.assertIn("기능을 켤 수 없다", err)
            self.assertEqual(fake.calls, [], argv)
            self.assertNotIn("test-calendar", err, "=값은 출력하지 않는다")

    def test_refuses_feature_env(self):
        fake, rc, _out, err = self.run_build(env={"CARGO_FEATURE_TEST_KEYS": "1", "CARGO_HOME": FAKE_CARGO_HOME})
        self.assertEqual(rc, 2)
        self.assertIn("CARGO_FEATURE_TEST_KEYS", err)
        self.assertEqual(fake.calls, [])

    def test_refuses_feature_cfg_in_existing_rustflags(self):
        env = dict(self.env, RUSTFLAGS='--cfg feature="test-root"')
        fake, rc, _out, _err = self.run_build(env=env)
        self.assertEqual(rc, 2)
        self.assertEqual(fake.calls, [])

    def test_unknown_arg_is_usage_error(self):
        fake, rc, _out, err = self.run_build(argv=["--whatever"])
        self.assertEqual(rc, 2)
        self.assertEqual(fake.calls, [])

    def test_existing_rustflags_kept_in_main(self):
        env = dict(self.env, RUSTFLAGS="-C target-cpu=native")
        fake, rc, _o, _e = self.run_build(env=env)
        self.assertEqual(rc, 0)
        parts = fake.cargo_env["CARGO_ENCODED_RUSTFLAGS"].split("\x1f")
        self.assertEqual(parts[:2], ["-C", "target-cpu=native"])
        self.assertEqual(len(parts), 6)  # 기존 2 + remap 3 + C 런타임 정적 1
        self.assertNotIn("RUSTFLAGS", fake.cargo_env)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")
    unittest.main(verbosity=1)
