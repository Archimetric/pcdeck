"""export_public.py 시험 - 임시 git 저장소(%TEMP%\\pcdeck-exporttest-*)를 만들어 내보내기 규칙을 확인한다 (R-043 A).

확인하는 것:
 1. 제외 규칙(docs/r13/legal 예외 포함)·대소문자·이름 접두사 오탐 없음
 2. 커밋된 HEAD 만 나온다(작업 사본의 미커밋 변경·CRLF·추적 안 하는 파일이 섞이지 않는다)
 3. 저장소 안 --out 거부  4. 비어 있지 않은 --out 거부, .git 하나만 있으면 허용, 파일이면 거부
 5. 흔적 패턴 양성·음성(예외 파일 포함), 출력에 줄 내용이 없다
 6. 누출 검사: 값 파일 생성을 가짜로 바꿔 양성·음성, 출력에 값이 없다, 값 파일은 끝에 지워진다
 7. 이 도구 자신의 소스는 자기 흔적 검사에 걸리지 않는다(공개 트리에 그대로 들어가도 되도록)
 8. 실제 하위 프로세스로 한 번 끝까지(진짜 leak_values 로) 돌린다

시험이 만든 폴더는 성공·실패와 관계없이 addCleanup 으로 지운다(자기가 만든 임시 폴더만 - BUILD-TEST-HYGIENE §2).
시작할 때 C: 여유가 20 GiB 미만이면 거부한다(§4). 시험 값은 전부 허구다.

실행: python -I -X utf8 tools/test_export_public.py
"""

import contextlib
import io
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest

TOOLS = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))

import export_public  # noqa: E402

TEMP_PREFIX = "pcdeck-exporttest-"
MIN_FREE_GIB = 20

# 흔적 단어는 이 파일에 글자 그대로 쓰지 않는다(공개 트리에 들어가도 자기 검사에 걸리지 않게) - 조각을 이어 붙여 만든다.
J = "".join
W_DEV1 = J(("jun", "dt"))
W_DEV2 = J(("jun", "2"))
W_DRIVE = J(("C:", "\\", "mas", "ter", "\\x"))
W_DIR = J(("h", "q/notes"))
W_ABBR = J(("H", "Q"))
W_RULE = J(("정", "관"))
W_NAME = J(("To", "m"))
W_SESSION = J(("Claude-", "Session"))
W_MAIL = J(("a@gm", "ail.com"))
# TRACE_PATTERNS 와 같은 순서의 양성 문장. 두 번째 항목은 한글 조사가 바로 붙은 형태(re.ASCII 경계 확인).
POSITIVE = (
    f"// dev box {W_DEV1} here",
    f"// dev box {W_DEV2} here",
    f"path {W_DRIVE} here",
    f"see {W_DIR} for details",
    f"// {W_RULE} 에 따라",
    f"// {W_NAME}이 정했다",
    f"Co-Authored: {W_SESSION}: abc",
    f"contact {W_MAIL}",
)
NEGATIVE = (
    "plain text without anything special",
    "Tomato Atomic customer " + J(("To", "mcat")),
    J(("H", "Qx")) + " " + J(("xH", "Q")) + " " + J(("s", "h", "q/y")),
    "jun3 june junk gmail.com",
    "C:/mast-less and C:/mas and D:/" + J(("mas", "ter")),
    "정가 정리 관리",
)


def require_free_disk():
    free = shutil.disk_usage(tempfile.gettempdir()).free / float(1 << 30)
    if free < MIN_FREE_GIB:
        raise RuntimeError(f"디스크 여유 부족으로 시험을 시작하지 않습니다: 여유 {free:.1f} GiB < 하한 {MIN_FREE_GIB} GiB")


def setUpModule():
    require_free_disk()


def rmtree_force(path):
    """읽기 전용 파일(.git 안)이 있어도 지운다. 자기가 만든 임시 폴더에만 쓴다."""
    def onerr(func, p, _exc):
        os.chmod(p, 0o700)
        func(p)
    if sys.version_info >= (3, 12):
        shutil.rmtree(path, onexc=onerr, ignore_errors=False)
    else:
        shutil.rmtree(path, onerror=onerr)


GIT_ENV = dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
GIT_BASE = ["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "core.autocrlf=false",
            "-c", "commit.gpgsign=false"]


def git(repo, *args):
    proc = subprocess.run([*GIT_BASE, "-C", str(repo), *args], capture_output=True, env=GIT_ENV)
    if proc.returncode != 0:
        raise AssertionError(f"git {args[0]} 실패: {proc.stderr.decode('utf-8', 'replace')}")


def put(base, rel, data):
    path = pathlib.Path(base, *rel.split("/"))
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data.encode("utf-8") if isinstance(data, str) else data)
    return path


def listing(base):
    """base 아래 파일의 상대 경로(슬래시) 집합. .git 은 뺀다."""
    base = pathlib.Path(base)
    return {p.relative_to(base).as_posix() for p in base.rglob("*") if p.is_file() and ".git" not in p.relative_to(base).parts}


def fake_values(lines, seen=None):
    """check_leak 에 넘길 가짜 값 파일을 쓰는 make_values. seen 에 값 파일 경로를 기록한다."""
    def make(path):
        if seen is not None:
            seen.append(path)
        pathlib.Path(path).write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
        return True
    return make


NO_MATCH = fake_values(["ZZ-NO-SUCH-VALUE-31337"])


class ExportTestCase(unittest.TestCase):
    def setUp(self):
        self.root = pathlib.Path(tempfile.mkdtemp(prefix=TEMP_PREFIX))
        self.addCleanup(rmtree_force, self.root)  # 성공·실패와 관계없이 실행된다
        self.repo = self.root / "repo"
        self.out = self.root / "out"

    def make_repo(self, files):
        self.repo.mkdir()
        git(self.repo, "init", "-q", "-b", "main")
        for rel, data in files.items():
            put(self.repo, rel, data)
        git(self.repo, "add", "-A")
        git(self.repo, "commit", "-q", "-m", "init")

    def run_main(self, out=None, make_values=NO_MATCH, temp_dir=None):
        buf_out, buf_err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(buf_out), contextlib.redirect_stderr(buf_err):
            rc = export_public.main(["--repo", str(self.repo), "--out", str(out or self.out)],
                                    make_values=make_values, temp_dir=temp_dir or self.root)
        return rc, buf_out.getvalue(), buf_err.getvalue()


class PathRuleTests(unittest.TestCase):
    def test_is_excluded_table(self):
        excluded = ["HANDOFF.md", "CLAUDE.md", "docs/a.md", "docs/plan/x/y.md", "docs/r13/other.md", "spikes/s/main.rs",
                    "_quarantine/q.txt", "temp/t.txt", "DOCS/upper.md", "Handoff.md",
                    "docs/r13/legal/sub/x.md", "docs/r13/legal/QUESTIONS.md", "docs/r13/legal/F006-MATCH.md"]
        kept = ["README.md", "docs/r13/legal/TERMS.en.md", "docs/r13/legal/DISCLAIMER.ko.md", "docs/r13/legal/PRIVACY.en.md",
                "crates/docs/a.md", "sub/HANDOFF.md",
                "template/x.txt", "docs2/x.md", "tools/export_public.py", "THIRD_PARTY_NOTICES"]
        for name in excluded:
            self.assertTrue(export_public.is_excluded(name), name)
        for name in kept:
            self.assertFalse(export_public.is_excluded(name), name)

    def test_unsafe_member_names_rejected(self):
        out = pathlib.Path(tempfile.gettempdir()) / "unused-out"
        for bad in ("../x", "a/../../x", "/abs", "C:/x", "a\\b", "a//b", "./a"):
            with self.assertRaises(export_public.ExportError, msg=bad):
                export_public.safe_member_path(out, bad)
        self.assertEqual(export_public.safe_member_path(out, "a/b.txt"), out / "a" / "b.txt")


class ExportRulesTests(ExportTestCase):
    def test_exclusions_and_legal_exception(self):
        self.make_repo({
            "HANDOFF.md": "x", "CLAUDE.md": "x", "README.md": "readme",
            "docs/a.md": "x", "docs/r13/other.md": "x", "docs/r13/legal/TERMS.en.md": "terms", "docs/r13/legal/sub/P.md": "p",
            "spikes/s1/main.rs": "x", "_quarantine/q.txt": "x", "temp/t.txt": "x",
            "crates/core/src/lib.rs": "pub fn f() {}\n", "crates/docs/keep.md": "k", "sub/HANDOFF.md": "kept",
            "THIRD_PARTY_NOTICES": "notices",
        })
        rc, out, err = self.run_main()
        self.assertEqual(rc, 0, out + err)
        self.assertEqual(listing(self.out), {
            "README.md", "docs/r13/legal/TERMS.en.md", "crates/core/src/lib.rs",
            "crates/docs/keep.md", "sub/HANDOFF.md", "THIRD_PARTY_NOTICES",
        })
        self.assertIn("내보낸 파일 6개, 누출 0건, 흔적 0건", out)

    def test_only_committed_head_not_working_copy(self):
        self.make_repo({"src/a.txt": "committed line\n", "src/b.txt": "b\n"})
        put(self.repo, "src/a.txt", b"edited\r\nuncommitted\r\n")  # 미커밋 수정 + CRLF
        put(self.repo, "src/untracked.txt", "never committed")      # 추적 안 하는 파일
        (self.repo / "src" / "b.txt").write_bytes(b"b\r\n")        # CRLF 로만 달라진 파일
        rc, out, err = self.run_main()
        self.assertEqual(rc, 0, out + err)
        self.assertEqual(listing(self.out), {"src/a.txt", "src/b.txt"})
        self.assertEqual((self.out / "src" / "a.txt").read_bytes(), b"committed line\n")
        self.assertEqual((self.out / "src" / "b.txt").read_bytes(), b"b\n")

    def test_git_failure_is_exit_2(self):
        self.repo.mkdir()  # git 저장소가 아님
        rc, out, err = self.run_main()
        self.assertEqual(rc, 2, out + err)
        self.assertIn("[오류]", err)

    def test_everything_excluded_is_exit_2(self):
        self.make_repo({"docs/a.md": "x", "HANDOFF.md": "x"})
        rc, _out, err = self.run_main()
        self.assertEqual(rc, 2)
        self.assertIn("0개", err)


class OutDirTests(ExportTestCase):
    def setUp(self):
        super().setUp()
        self.make_repo({"README.md": "hello\n"})

    def test_out_inside_repo_rejected(self):
        inside = self.repo / "build" / "pub"
        for target in (inside, self.repo, self.repo / "build"):
            rc, out, err = self.run_main(out=target)
            self.assertEqual(rc, 2, out + err)
            self.assertIn("저장소 안", err)
        self.assertFalse(inside.exists(), "거부했는데 폴더를 만들었다")
        self.assertFalse((self.repo / "build").exists())

    def test_nonempty_out_rejected_and_untouched(self):
        self.out.mkdir()
        keep = put(self.out, "mine.txt", "do not touch")
        rc, out, err = self.run_main()
        self.assertEqual(rc, 2, out + err)
        self.assertEqual(keep.read_bytes(), b"do not touch")
        self.assertEqual(listing(self.out), {"mine.txt"})
        # .git 말고 다른 것도 든 경우
        self.out2 = self.root / "out2"
        (self.out2 / ".git").mkdir(parents=True)
        put(self.out2, "x.txt", "x")
        rc, _out, _err = self.run_main(out=self.out2)
        self.assertEqual(rc, 2)

    def test_out_that_is_a_file_rejected(self):
        put(self.root, "afile", "x")
        rc, _out, err = self.run_main(out=self.root / "afile")
        self.assertEqual(rc, 2)
        self.assertIn("폴더가 아닙니다", err)

    def test_out_with_only_dot_git_allowed(self):
        (self.out / ".git").mkdir(parents=True)
        put(self.out / ".git", "HEAD", "ref: refs/heads/main\n")
        rc, out, err = self.run_main()
        self.assertEqual(rc, 0, out + err)
        self.assertEqual(listing(self.out), {"README.md"})
        self.assertEqual((self.out / ".git" / "HEAD").read_bytes(), b"ref: refs/heads/main\n")  # 건드리지 않음

    def test_empty_out_and_missing_out_allowed(self):
        empty = self.root / "empty"
        empty.mkdir()
        rc, out, err = self.run_main(out=empty)
        self.assertEqual(rc, 0, out + err)
        rc, out, err = self.run_main(out=self.root / "new" / "deep")
        self.assertEqual(rc, 0, out + err)
        self.assertEqual(listing(self.root / "new" / "deep"), {"README.md"})


class TraceTests(ExportTestCase):
    def scan_one(self, text, rel="src/a.txt"):
        put(self.out, rel, text)
        return export_public.scan_traces(self.out, [rel])[0]

    def test_each_pattern_positive(self):
        self.assertEqual(len(POSITIVE), len(export_public.TRACE_PATTERNS))
        for index, sample in enumerate(POSITIVE):
            name = export_public.TRACE_PATTERNS[index][0]
            self.out.mkdir(exist_ok=True)
            hits = self.scan_one(f"clean first line\n{sample}\nclean\n", rel=f"src/p{index}.txt")
            self.assertIn((f"src/p{index}.txt", 2, name), hits, f"패턴 {index} 가 자기 양성 문장을 놓침")

    def test_negatives_pass(self):
        self.out.mkdir()
        for index, sample in enumerate(NEGATIVE):
            self.assertEqual(self.scan_one(sample, rel=f"src/n{index}.txt"), [], sample)

    def test_notices_file_exempt_only_for_mail(self):
        self.out.mkdir()
        self.assertEqual(self.scan_one(f"Author: {W_MAIL}\n", rel="THIRD_PARTY_NOTICES"), [])
        hits = self.scan_one(f"Author: {W_MAIL}\nmaintained by {W_NAME}\n", rel="THIRD_PARTY_NOTICES")
        self.assertEqual([(h[1], h[2]) for h in hits], [(2, export_public.TRACE_PATTERNS[5][0])])
        hits = self.scan_one(f"Author: {W_MAIL}\n", rel="src/other.txt")  # 다른 파일은 예외 아님
        self.assertEqual(len(hits), 1)

    def test_path_name_scanned_and_binary_skipped(self):
        self.out.mkdir()
        hits = self.scan_one("clean", rel=f"{W_DIR}/x.txt".replace("/notes", ""))  # 폴더 이름에 흔적
        self.assertEqual([h[1] for h in hits], ["경로"])
        put(self.out, "bin/a.dat", b"\x00\x01" + W_NAME.encode() + b"\x00")
        put(self.out, "bin/b.txt", b"\xff\xfe" + W_NAME.encode())  # UTF-8 아님
        hits, skipped = export_public.scan_traces(self.out, ["bin/a.dat", "bin/b.txt"])
        self.assertEqual((hits, skipped), ([], 2))

    def test_cli_reports_file_line_name_without_line_content(self):
        marker = "CONTENT-MARKER-DO-NOT-ECHO"
        self.make_repo({"src/ok.rs": "fn main() {}\n", "src/a.rs": f"one\ntwo\n// {W_NAME} {marker}\nfour\n"})
        rc, out, err = self.run_main()
        self.assertEqual(rc, 1, out + err)
        self.assertIn(f"흔적: src/a.rs:3 {export_public.TRACE_PATTERNS[5][0]}", out)
        self.assertIn("누출 0건, 흔적 1건", out)
        for text in (out, err):
            self.assertNotIn(marker, text)
            self.assertNotIn(W_NAME, text)

    def test_cli_exempt_notices_only_passes(self):
        self.make_repo({"THIRD_PARTY_NOTICES": f"lib by {W_MAIL}\n", "src/a.rs": "fn a() {}\n"})
        rc, out, err = self.run_main()
        self.assertEqual(rc, 0, out + err)


class LeakTests(ExportTestCase):
    FAKE = "FAKE-HOST-77"

    def test_positive_content_hit(self):
        self.make_repo({"src/a.txt": f"host={self.FAKE.lower()} ok\n", "src/b.txt": "clean\n"})
        seen = []
        rc, out, err = self.run_main(make_values=fake_values(["# 가짜", self.FAKE], seen), temp_dir=self.root)
        self.assertEqual(rc, 1, out + err)
        self.assertIn("누출 1건, 흔적 0건", out)
        self.assertIn("누출: src/a.txt <- 값 목록 2번째 줄 (utf-8)", out.replace("\\", "/"))
        for text in (out, err):
            self.assertNotIn(self.FAKE, text)
            self.assertNotIn(self.FAKE.lower(), text)

    def test_positive_file_name_hit_does_not_echo_name(self):
        self.make_repo({f"{self.FAKE.lower()}.txt": "clean\n", "ok.txt": "clean\n"})
        rc, out, err = self.run_main(make_values=fake_values([self.FAKE]))
        self.assertEqual(rc, 1, out + err)
        self.assertIn("누출 1건", out)
        for text in (out, err):
            self.assertNotIn(self.FAKE.lower(), text.lower())

    def test_file_name_hit_with_content_hit_hides_path_on_every_line(self):
        # 이름에 값이 든 파일은 내용 지적 줄에도 같은 경로가 찍힌다 - 그 줄도 위치를 가려야 한다.
        self.make_repo({f"src/{self.FAKE.lower()}.txt": f"host={self.FAKE} here\n", "ok.txt": "clean\n"})
        rc, out, err = self.run_main(make_values=fake_values([self.FAKE]))
        self.assertEqual(rc, 1, out + err)
        self.assertIn("누출 2건", out)
        self.assertIn("(파일 경로·이름 자체)", out)
        self.assertIn("(경로·이름에 값이 든 파일의 내용)", out)
        for text in (out, err):
            self.assertNotIn(self.FAKE.lower(), text.lower())

    def test_trace_line_hides_path_of_file_whose_name_holds_a_value(self):
        # 이름에 값이 든 파일에 흔적도 있으면, 흔적 줄도 그 경로를 그대로 찍지 않고 가려야 한다.
        tainted_rel = f"src/{self.FAKE.lower()}.rs"
        self.make_repo({tainted_rel: f"one\n// {W_NAME}이 정했다\n", "src/ok.rs": f"// {W_NAME}이 정했다\n"})
        rc, out, err = self.run_main(make_values=fake_values([self.FAKE]))
        self.assertEqual(rc, 1, out + err)
        self.assertIn("누출 1건, 흔적 2건", out)
        pname = export_public.TRACE_PATTERNS[5][0]
        self.assertIn(f"흔적: (경로·이름에 값이 든 파일):2 {pname}", out)
        self.assertIn(f"흔적: src/ok.rs:1 {pname}", out)  # 값이 없는 파일은 그대로
        for text in (out, err):
            self.assertNotIn(self.FAKE.lower(), text.lower())

    def test_negative_passes(self):
        self.make_repo({"src/a.txt": "nothing here\n"})
        rc, out, err = self.run_main(make_values=fake_values([self.FAKE, "10.250.9.9"]))
        self.assertEqual(rc, 0, out + err)
        self.assertIn("내보낸 파일 1개, 누출 0건, 흔적 0건", out)

    def test_dot_git_in_out_is_not_scanned(self):
        self.make_repo({"src/a.txt": "clean\n"})
        (self.out / ".git").mkdir(parents=True)
        put(self.out / ".git", "config", f"name = {self.FAKE}\n")
        rc, out, err = self.run_main(make_values=fake_values([self.FAKE]))
        self.assertEqual(rc, 0, out + err)

    def test_values_file_removed_after_run_success_and_failure(self):
        self.make_repo({"src/a.txt": f"{self.FAKE}\n"})
        for values, out_dir in ((["ZZ-NO-SUCH"], self.out), ([self.FAKE], self.root / "out2")):
            seen = []
            self.run_main(out=out_dir, make_values=fake_values(values, seen), temp_dir=self.root)
            self.assertEqual(len(seen), 1)
            self.assertEqual(seen[0].parent, self.root)
            self.assertTrue(seen[0].name.startswith("pcdeck-exportvals-"))
            self.assertFalse(seen[0].exists(), "값 파일이 남았다")

    def test_values_generation_failure_is_exit_2(self):
        self.make_repo({"src/a.txt": "x\n"})
        rc, _out, err = self.run_main(make_values=lambda path: False)
        self.assertEqual(rc, 2)
        self.assertIn("통과가 아닙니다", err)

    def test_checker_error_is_exit_2(self):
        self.make_repo({"src/a.txt": "x\n"})
        empty_values = fake_values([])  # 값이 0개면 check_leak 이 사용 오류(2)
        rc, _out, err = self.run_main(make_values=empty_values)
        self.assertEqual(rc, 2)
        self.assertIn("누출 검사기 오류", err)


class SelfAndEndToEndTests(ExportTestCase):
    def test_own_sources_have_no_traces(self):
        names = ["export_public.py", "test_export_public.py"]
        hits, skipped = export_public.scan_traces(TOOLS, names)
        self.assertEqual((hits, skipped), ([], 0))

    def test_cli_end_to_end_with_real_leak_values(self):
        self.make_repo({"README.md": "hello\n", "docs/skip.md": "x\n", "src/main.rs": "fn main() {}\n"})
        proc = subprocess.run([sys.executable, "-I", "-X", "utf8", str(TOOLS / "export_public.py"),
                               "--repo", str(self.repo), "--out", str(self.out)],
                              capture_output=True, encoding="utf-8", errors="replace", timeout=300)
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        self.assertIn("내보낸 파일 2개, 누출 0건, 흔적 0건", proc.stdout)
        self.assertEqual(listing(self.out), {"README.md", "src/main.rs"})

    def test_cli_usage_error_exit_code(self):
        proc = subprocess.run([sys.executable, "-I", "-X", "utf8", str(TOOLS / "export_public.py")],
                              capture_output=True, encoding="utf-8", errors="replace", timeout=60)
        self.assertEqual(proc.returncode, 2)  # argparse: --out 필수


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")
    unittest.main(verbosity=2)
