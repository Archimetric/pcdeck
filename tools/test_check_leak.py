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


if __name__ == "__main__":
    unittest.main(verbosity=2)
