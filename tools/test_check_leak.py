"""check_leak.py 음성 대조군 시험.

임시 폴더(저장소 밖)에 가짜 값 목록과 가짜 값이 든 파일을 만들어
- 값이 있으면 검출하는지(양성 대조), 없으면 통과하는지(음성 대조)
- 인코딩 3종·zip 안·경로 이름·청크 경계·출력에 값이 새지 않는지
를 확인한다. 가짜 값은 전부 허구이고 개인 고유 값이 아니다.

실행:  python tools/test_check_leak.py        (0 = 전부 통과)
임시 폴더는 매번 같은 이름을 덮어써서 쓴다 (파일을 지우지 않는다).
"""

import io
import pathlib
import subprocess
import sys
import tempfile
import unittest
import zipfile

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import check_leak  # noqa: E402

FAKE_ASCII = "FAKE-HOST-77"
FAKE_IP = "10.250.9.9"
FAKE_KO = "가짜기기명"
FAKE_MAC = "aa:bb:cc:11:22:33"
WORK = pathlib.Path(tempfile.gettempdir()) / "pcdeck-leaktest"


def write(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)
    return path


def labels(hits):
    return {(h[1], h[2]) for h in hits}


class LeakCheckTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.values = write(WORK / "values.txt",
                           f"# 가짜 값 목록\n{FAKE_ASCII}\n{FAKE_IP}\n\n{FAKE_KO}\n{FAKE_MAC}\n".encode("utf-8"))

    def scan(self, folder, chunk=check_leak.CHUNK):
        return check_leak.run(self.values, [folder], chunk_size=chunk)

    def test_utf8_and_case_insensitive(self):
        d = WORK / "t_utf8"
        write(d / "a.txt", f"host={FAKE_ASCII.lower()} ok".encode("utf-8"))
        _, _, hits = self.scan(d)
        self.assertIn((2, "utf-8"), labels(hits))  # 줄 2 = FAKE_ASCII

    def test_utf16le_binary(self):
        d = WORK / "t_u16"
        write(d / "a.bin", b"\x00\x01" + FAKE_IP.encode("utf-16-le") + b"\xff")
        self.assertIn((3, "utf-16le"), labels(self.scan(d)[2]))

    def test_cp949_korean(self):
        d = WORK / "t_cp949"
        write(d / "a.dat", b"xx" + FAKE_KO.encode("cp949") + b"yy")
        self.assertIn((5, "cp949"), labels(self.scan(d)[2]))

    def test_mac_value(self):
        d = WORK / "t_mac"
        write(d / "a.txt", b"id AA:BB:CC:11:22:33 end")
        self.assertTrue(labels(self.scan(d)[2]))

    def test_zip_member_and_nested_zip(self):
        d = WORK / "t_zip"
        inner = io.BytesIO()
        with zipfile.ZipFile(inner, "w", zipfile.ZIP_DEFLATED) as z:
            z.writestr("deep.txt", FAKE_ASCII)
        outer = io.BytesIO()
        with zipfile.ZipFile(outer, "w", zipfile.ZIP_DEFLATED) as z:
            z.writestr("readme.txt", "clean")
            z.writestr("nested.zip", inner.getvalue())
        write(d / "pkg.msix", outer.getvalue())
        hits = self.scan(d)[2]
        self.assertTrue(any("nested.zip!deep.txt" in h[0] for h in hits), hits)

    def test_zip_member_name(self):
        d = WORK / "t_zipname"
        buf = io.BytesIO()
        with zipfile.ZipFile(buf, "w") as z:
            z.writestr(f"{FAKE_ASCII}/x.txt", "clean")
        write(d / "pkg.zip", buf.getvalue())
        self.assertTrue(any("[이름]" in h[0] for h in self.scan(d)[2]))

    def test_path_name(self):
        d = WORK / "t_path"
        write(d / FAKE_ASCII / "clean.txt", b"nothing here")
        self.assertTrue(any("[경로]" in h[0] for h in self.scan(d)[2]))

    def test_chunk_boundary(self):
        d = WORK / "t_chunk"
        # 7바이트 청크, 값 12바이트가 경계 두 군데를 걸치도록 오프셋 5 에 배치
        write(d / "a.txt", b"12345" + FAKE_ASCII.encode("ascii") + b"6789")
        self.assertIn((2, "utf-8"), labels(self.scan(d, chunk=7)[2]))

    def test_clean_passes(self):
        d = WORK / "t_clean"
        write(d / "a.txt", b"nothing special")
        write(d / "sub" / "b.bin", bytes(range(256)))
        scanned, nvalues, hits = self.scan(d)
        self.assertEqual((scanned, nvalues, hits), (2, 4, []))

    def test_usage_errors(self):
        with self.assertRaises(check_leak.UsageError):  # 값 목록이 저장소 안
            check_leak.load_values(HERE / "check_leak.py")
        empty = write(WORK / "empty.txt", "# 주석만\n\n".encode("utf-8"))
        with self.assertRaises(check_leak.UsageError):
            check_leak.load_values(empty)
        with self.assertRaises(check_leak.UsageError):  # 없는 대상
            check_leak.run(self.values, [WORK / "no-such-dir"])
        (WORK / "t_emptydir").mkdir(exist_ok=True)
        with self.assertRaises(check_leak.UsageError):  # 빈 폴더
            check_leak.run(self.values, [WORK / "t_emptydir"])

    def test_cli_exit_codes_and_no_value_echo(self):
        script = str(HERE / "check_leak.py")
        dirty, clean = WORK / "t_utf8", WORK / "t_clean"
        write(dirty / "a.txt", f"host={FAKE_ASCII.lower()} ok".encode("utf-8"))
        run = lambda target: subprocess.run(
            [sys.executable, script, "--values-file", str(self.values), str(target)],
            capture_output=True, encoding="utf-8", errors="replace")
        r_dirty, r_clean = run(dirty), run(clean)
        self.assertEqual(r_dirty.returncode, 1)
        self.assertEqual(r_clean.returncode, 0)
        out = r_dirty.stdout + r_dirty.stderr
        for secret in (FAKE_ASCII, FAKE_ASCII.lower(), FAKE_IP, FAKE_KO, FAKE_MAC):
            self.assertNotIn(secret, out, "출력에 값이 그대로 나옴")
        r_usage = subprocess.run([sys.executable, script, "--values-file", script, str(clean)],
                                 capture_output=True, encoding="utf-8", errors="replace")
        self.assertEqual(r_usage.returncode, 2)

    def _with_unreadable(self, name):
        """name 으로 끝나는 파일만 읽기 실패(OSError)로 만드는 scan_file 바꿔치기."""
        real = check_leak.scan_file

        def fake(path, rel, patterns, chunk_size=check_leak.CHUNK):
            if path.name == name:
                raise PermissionError(13, "locked")
            return real(path, rel, patterns, chunk_size)

        check_leak.scan_file = fake
        self.addCleanup(setattr, check_leak, "scan_file", real)

    def test_unreadable_file_is_not_a_pass(self):
        # 못 읽은 파일이 있으면 '누출 0' 이 아니다 - 사용 오류(2)로 끝나야 한다(fail-closed).
        d = WORK / "t_unreadable"
        write(d / "a.txt", b"nothing special")
        write(d / "locked.bin", b"also clean")
        self._with_unreadable("locked.bin")
        with self.assertRaises(check_leak.UsageError):
            self.scan(d)
        self.assertEqual(check_leak.main(["--values-file", str(self.values), str(d)]), 2)

    def test_unreadable_file_with_hits_reports_leak_first(self):
        # 누출이 이미 잡혔으면 누출(1)이 우선이다.
        d = WORK / "t_unreadable_dirty"
        write(d / "a.txt", f"host={FAKE_ASCII} ok".encode("utf-8"))
        write(d / "locked.bin", b"also clean")
        self._with_unreadable("locked.bin")
        self.assertIn((2, "utf-8"), labels(self.scan(d)[2]))
        self.assertEqual(check_leak.main(["--values-file", str(self.values), str(d)]), 1)

    @unittest.skipUnless(sys.platform == "win32", "공유 0 잠금은 윈도 전용")
    def test_cli_exit_code_for_really_locked_file(self):
        # 다른 프로세스가 공유 없이 연 파일(백신 등) - 실제 하위 프로세스 종료 코드가 2 여야 한다.
        import ctypes
        from ctypes import wintypes
        d = WORK / "t_locked_cli"
        write(d / "a.txt", b"nothing special")
        target = write(d / "held.bin", b"clean")
        k32 = ctypes.WinDLL("kernel32", use_last_error=True)
        k32.CreateFileW.restype = wintypes.HANDLE
        k32.CreateFileW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, wintypes.LPVOID,
                                    wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE]
        k32.CloseHandle.argtypes = [wintypes.HANDLE]
        generic_read, open_existing = 0x80000000, 3
        handle = k32.CreateFileW(str(target), generic_read, 0, None, open_existing, 0x80, None)
        self.assertNotEqual(handle, wintypes.HANDLE(-1).value, ctypes.get_last_error())
        self.addCleanup(k32.CloseHandle, handle)
        r = subprocess.run([sys.executable, str(HERE / "check_leak.py"), "--values-file", str(self.values), str(d)],
                           capture_output=True, encoding="utf-8", errors="replace")
        self.assertEqual(r.returncode, 2, r.stdout + r.stderr)


if __name__ == "__main__":
    unittest.main(verbosity=2)
