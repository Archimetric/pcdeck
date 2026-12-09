"""tools/publish_release.py 자기 시험 (R6 S7) - **빌드 없이**(가짜 실행기), 네트워크 0, `gh` 실행 0.

  python -I -X utf8 tools/test_publish_release.py

가짜 실행기가 build_release·cargo·서명 도구 호출을 받아 결과 파일만 흉내 낸다. 가짜 저장소·묶음 폴더는 이 시험이 만든
임시 폴더(%TEMP%/pcdeck-r6-s7-pub-*, TemporaryDirectory - 끝나면 표준 라이브러리가 정리) 안에만 있다.
"""

import contextlib
import hashlib
import io
import pathlib
import re
import sys
import tempfile
import types
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import publish_release as pr  # noqa: E402

REAL_ROOT = pathlib.Path(__file__).resolve().parent.parent
OWNER, REPO = "futurelabinvest", "pcdeck-app"


class FakeRun:
    """subprocess.run 대역 - 명령을 적고 결과 파일을 흉내 낸다."""

    def __init__(self, root, *, build_rc=0, marker=False, info="test-pass: off", sign_rc=0, verify_rc=0, bad_sha=False):
        self.root = root
        self.calls = []
        self.envs = []
        self.build_rc, self.marker, self.info = build_rc, marker, info
        self.sign_rc, self.verify_rc, self.bad_sha = sign_rc, verify_rc, bad_sha

    def __call__(self, cmd, **kw):
        cmd = [str(c) for c in cmd]
        self.calls.append(cmd)
        self.envs.append(kw.get("env"))
        joined = " ".join(cmd)
        if any(pathlib.Path(c).name.lower() in ("gh", "gh.exe") for c in cmd):
            raise AssertionError("gh 를 실행하면 안 된다")
        ok = types.SimpleNamespace(returncode=0, stdout="", stderr="")
        if "build_release.py" in joined:
            rel = self.root / "target" / "release"
            rel.mkdir(parents=True, exist_ok=True)
            data = b"MZ fake installer " * 100
            (rel / "pcdeck-setup.exe").write_bytes(data)
            digest = hashlib.sha256(b"other" if self.bad_sha else data).hexdigest()
            (rel / "RELEASE-SHA256.txt").write_text(f"{digest}  pcdeck-setup.exe\n", encoding="utf-8")
            return types.SimpleNamespace(returncode=self.build_rc)
        if cmd[:2] == ["cargo", "build"]:
            dbg = self.root / "target" / "debug"
            dbg.mkdir(parents=True, exist_ok=True)
            (dbg / "pcdeck-release.exe").write_bytes(b"MZ tool" + (pr.TEST_MARKER if self.marker else b""))
            return ok
        if cmd[0].endswith("pcdeck-release.exe"):
            sub = cmd[1]
            if sub == "build-info":
                return types.SimpleNamespace(returncode=0, stdout=f"pcdeck-release 0.1.0\n{self.info}\n")
            if sub == "sign":
                if self.sign_rc == 0:
                    out = pathlib.Path(cmd[cmd.index("--out") + 1])
                    out.write_bytes(b'{"format":1,"payload":"e30=","signature":"AA=="}')
                return types.SimpleNamespace(returncode=self.sign_rc)
            if sub == "verify":
                return types.SimpleNamespace(returncode=self.verify_rc)
        raise AssertionError(f"모르는 명령: {joined}")

    def names(self):
        out = []
        for c in self.calls:
            j = " ".join(c)
            if "build_release.py" in j:
                out.append("build_release")
            elif c[:2] == ["cargo", "build"]:
                out.append("cargo")
            else:
                out.append(c[1])
        return out


class PublishTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="pcdeck-r6-s7-pub-")
        base = pathlib.Path(self._tmp.name)
        self.root = base / "repo"
        self.temp = base / "temp"
        (self.root / "crates/pcdeck-core/src/update").mkdir(parents=True)
        self.temp.mkdir()
        (self.root / "Cargo.toml").write_text('[workspace]\nmembers = []\n\n[workspace.package]\nversion = "1.2.3"\nedition = "2024"\n\n[profile.release]\n', encoding="utf-8")
        # 배포처 SSOT 는 실제 파일 그대로 복사(상수 읽기 규칙이 실제 파일 모양과 맞는지)
        real = (REAL_ROOT / pr.SOURCE_RS).read_text(encoding="utf-8")
        (self.root / pr.SOURCE_RS).write_text(real, encoding="utf-8")
        self.notes = base / "notes.txt"
        self.notes.write_text("﻿고친 것: 막대 깜박임\r\n", encoding="utf-8")
        self.key = base / "current.key"
        self.key.write_text("PCDECK_UPDATE_KEY_FORMAT=1\n", encoding="utf-8")
        self.cur = base / "current.key.pub"
        self.nxt = base / "next.key.pub"
        self.cur.write_text("04" + "11" * 64 + "\n", encoding="utf-8")
        self.nxt.write_text("04" + "22" * 64 + "\n", encoding="utf-8")

    def tearDown(self):
        self._tmp.cleanup()

    def go(self, fake, version="1.2.3", env=None, extra=()):
        argv = ["--version", version, "--notes", str(self.notes), "--key", str(self.key),
                "--pub-current", str(self.cur), "--pub-next", str(self.nxt), *extra]
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            rc = pr.main(argv, run=fake, repo_root=self.root, temp_dir=self.temp,
                         now=pr.datetime.datetime(2026, 11, 20, 9, 30, 0), env=env or {"PATH": "x"})
        return rc, out.getvalue(), err.getvalue()

    def test_real_source_constants_are_the_release_target(self):
        self.assertEqual(pr.release_source(REAL_ROOT), (OWNER, REPO))
        self.assertEqual(pr.download_url(OWNER, REPO, "1.2.3"),
                         "https://github.com/futurelabinvest/pcdeck-app/releases/download/v1.2.3/pcdeck-setup.exe")

    def test_happy_path_builds_signs_bundles_and_only_prints_gh(self):
        fake = FakeRun(self.root)
        rc, out, err = self.go(fake, env={"PATH": "x", "PCDECK_RELEASE_TEST_PASS": "leak?"})
        self.assertEqual(rc, 0, err)
        self.assertEqual(fake.names(), ["build_release", "cargo", "build-info", "sign", "verify"])
        self.assertIn("--setup", fake.calls[0])
        self.assertEqual(fake.calls[1], ["cargo", "build", "-j", "1", "-p", "pcdeck-release"], "기능 없이(기본 빌드)")
        sign = fake.calls[3]
        self.assertEqual(sign[sign.index("--url") + 1],
                         "https://github.com/futurelabinvest/pcdeck-app/releases/download/v1.2.3/pcdeck-setup.exe")
        self.assertEqual(sign[sign.index("--min-os-build") + 1], pr.DEFAULT_MIN_OS_BUILD)
        self.assertEqual([sign[i + 1] for i, a in enumerate(sign) if a == "--pub"], [str(self.cur.resolve()), str(self.nxt.resolve())])
        for e in fake.envs:
            self.assertTrue(e is None or "PCDECK_RELEASE_TEST_PASS" not in e, "시험 암호 변수는 넘기지 않는다")
        bundle = self.temp / "pcdeck-release-1.2.3-20261120-093000"
        self.assertEqual(sorted(p.name for p in bundle.iterdir()),
                         ["RELEASE-NOTES.md", "SHA256SUMS.txt", "pcdeck-setup.exe", "update.json"])
        sums = (bundle / "SHA256SUMS.txt").read_text(encoding="utf-8").splitlines()
        self.assertEqual(sums, [f"{pr.sha256_file(bundle / n)}  {n}" for n in ("pcdeck-setup.exe", "update.json")])
        notes = (bundle / "RELEASE-NOTES.md").read_text(encoding="utf-8")
        self.assertTrue(notes.startswith("# pcdeck 1.2.3\n\n고친 것: 막대 깜박임\n"))
        self.assertNotIn("\r", notes)
        # 게시 명령은 출력만 - 초안 → 확인 → 게시, 자산 이름 고정
        self.assertIn("gh release create v1.2.3 --repo futurelabinvest/pcdeck-app --draft", out)
        self.assertIn(f'"{bundle / "pcdeck-setup.exe"}" "{bundle / "update.json"}"', out)
        self.assertIn("gh release edit v1.2.3 --repo futurelabinvest/pcdeck-app --draft=false --latest", out)
        self.assertFalse(any("gh" == pathlib.Path(c[0]).stem for c in fake.calls), "gh 실행 0")

    def test_rotation_flag_passes_through_only_when_given(self):
        fake = FakeRun(self.root)
        self.assertEqual(self.go(fake)[0], 0)
        self.assertNotIn("--rotation", fake.calls[3])
        self.tearDown()
        self.setUp()
        fake = FakeRun(self.root)
        self.assertEqual(self.go(fake, extra=["--rotation"])[0], 0)
        self.assertEqual(fake.calls[3][-1], "--rotation")

    def test_version_mismatch_stops_before_any_command(self):
        fake = FakeRun(self.root)
        rc, _, err = self.go(fake, version="1.2.4")
        self.assertEqual(rc, 2)
        self.assertIn("워크스페이스 버전", err)
        self.assertEqual(fake.calls, [])
        rc, _, _ = self.go(fake, version="1.02.3")
        self.assertEqual((rc, fake.calls), (2, []))

    def test_build_failure_stops(self):
        fake = FakeRun(self.root, build_rc=1)
        rc, _, _ = self.go(fake)
        self.assertEqual(rc, 1)
        self.assertEqual(fake.names(), ["build_release"])
        fake = FakeRun(self.root, build_rc=3)
        self.assertEqual(self.go(fake)[0], 3)

    def test_sha_list_mismatch_stops(self):
        fake = FakeRun(self.root, bad_sha=True)
        rc, _, err = self.go(fake)
        self.assertEqual(rc, 1, err)
        self.assertEqual(fake.names(), ["build_release"])

    def test_test_build_signing_tool_is_refused(self):
        fake = FakeRun(self.root, marker=True)
        rc, _, err = self.go(fake)
        self.assertEqual(rc, 1)
        self.assertIn("test-pass", err)
        self.assertNotIn("sign", fake.names())
        fake = FakeRun(self.root, info="test-pass: on (PCDECK_RELEASE_TEST_PASS_BUILD)")
        rc, _, _ = self.go(fake)
        self.assertEqual(rc, 1)
        self.assertNotIn("sign", fake.names())

    def test_sign_or_verify_failure_prints_no_gh(self):
        for kw in ({"sign_rc": 1}, {"verify_rc": 1}):
            # 경우마다 새 가짜 저장소·임시 폴더(묶음 폴더 이름이 겹치지 않게 — 이전 것은 TemporaryDirectory 가 정리)
            self.tearDown()
            self.setUp()
            fake = FakeRun(self.root, **kw)
            rc, out, _ = self.go(fake)
            self.assertEqual(rc, 1, kw)
            self.assertNotIn("gh release", out)

    def test_empty_source_constants_refused(self):
        p = self.root / pr.SOURCE_RS
        p.write_text(re.sub(r'pub const OWNER: &str = "[^"]*";', 'pub const OWNER: &str = "";', p.read_text(encoding="utf-8")), encoding="utf-8")
        fake = FakeRun(self.root)
        rc, _, err = self.go(fake)
        self.assertEqual(rc, 2)
        self.assertIn("비어", err)
        self.assertEqual(fake.calls, [])

    def test_target_dir_override_refused(self):
        fake = FakeRun(self.root)
        rc, _, _ = self.go(fake, env={"CARGO_TARGET_DIR": "x"})
        self.assertEqual((rc, fake.calls), (2, []))

    def test_script_has_no_network_or_gh_execution(self):
        text = (pathlib.Path(pr.__file__)).read_text(encoding="utf-8")
        for bad in ("import urllib", "import http", "import socket", "import requests"):
            self.assertNotIn(bad, text)
        # gh 는 출력 문자열로만 나온다(run([...]) 인자 목록에 "gh" 원소 없음)
        self.assertNotRegex(text, r'run\(\s*\[\s*"gh"')


if __name__ == "__main__":
    unittest.main(verbosity=2)
