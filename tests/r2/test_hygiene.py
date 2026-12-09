"""tests/r2/hygiene.py (R-018) 자체 시험 — 만든 것만 지우는지, 도는 프로세스 앞에서 멈추는지, 남김 표식·최근 5개, 디스크 하한.

실행:  python -I -X utf8 tests/r2/test_hygiene.py   (0 = 전부 통과)
모든 폴더는 %TEMP%\\pcdeck-hygiene-selftest\\ 아래 이 시험이 만든 것뿐이다. 이 파일은 프로세스를 띄우지도 끝내지도 않는다.
"""
import os
import pathlib
import sys
import time
import unittest

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r2 import hygiene  # noqa: E402

GROUP = hygiene.TEMP / "pcdeck-hygiene-selftest"
hygiene.own_container(GROUP)  # 이 시험이 처음 만든 폴더면 끝에 비어 있을 때 치운다
_COUNTER = [0]


def fresh(name):
    _COUNTER[0] += 1
    p = GROUP / ("%s-%d-%d" % (name, os.getpid(), _COUNTER[0]))
    return p


def fill(p):
    (p / "a" / "b").mkdir(parents=True)
    (p / "a" / "b" / "x.bin").write_bytes(b"x" * 4096)
    (p / "root.txt").write_text("x", encoding="utf-8")


class Hygiene(unittest.TestCase):
    def test_release_removes_the_tree_and_unregisters(self):
        p = fresh("rm")
        self.assertTrue(hygiene.own(p))
        fill(p)
        self.assertTrue(hygiene.release(p))
        self.assertFalse(p.exists())

    def test_a_running_process_blocks_removal_with_a_warning_only(self):
        p = fresh("alive")
        state = {"running": True}
        hygiene.own(p, alive=lambda: state["running"])
        fill(p)
        self.assertFalse(hygiene.release(p), "프로세스가 도는 동안은 지우지 않는다")
        self.assertTrue(p.exists())
        state["running"] = False
        self.assertTrue(hygiene.release(p), "끝나면 지운다")
        self.assertFalse(p.exists())

    def test_unregistered_path_is_never_removed(self):
        p = fresh("stranger")
        fill(p)
        self.assertFalse(hygiene.release(p))
        self.assertTrue((p / "root.txt").exists())
        hygiene.own(p)
        self.assertTrue(hygiene.release(p))  # 뒷정리

    def test_shape_rules(self):
        t = hygiene.TEMP
        self.assertTrue(hygiene.is_removable_shape(t / "pcdeck-r3" / "x"))
        self.assertTrue(hygiene.is_removable_shape(t / "PCDECK-Foo"))
        self.assertFalse(hygiene.is_removable_shape(t), "%TEMP% 자신")
        self.assertFalse(hygiene.is_removable_shape(t / "other" / "pcdeck-r3"), "첫 조각이 pcdeck 가 아님")
        self.assertFalse(hygiene.is_removable_shape(REPO), "저장소")
        self.assertFalse(hygiene.is_removable_shape(pathlib.Path.home() / ".claude"), "실제 ~/.claude")
        self.assertFalse(hygiene.own(t / "other" / "x"), "모양이 틀린 경로는 등록 자체를 거부")
        self.assertFalse(hygiene.own(REPO / "crates"), "저장소 안은 등록 거부")

    def test_keep_leaves_marker_and_only_recent_five_marked_mates_remain(self):
        stamps = ["20261101-000001", "20261101-000002", "20261101-000003", "20261101-000004", "20261101-000005",
                  "20261101-000006", "20261101-000007"]
        made = []
        for i, s in enumerate(stamps):
            p = GROUP / ("kept-%s" % s)
            hygiene.own(p)
            fill(p)
            made.append(p)
        unmarked = GROUP / "kept-20261101-000000"  # 이 하네스가 남기지 않은 같은 접두어 폴더(표식 없음) — 건드리면 안 된다
        hygiene.own(unmarked)
        (unmarked).mkdir()
        hygiene._owned.pop(str(unmarked.resolve()).lower())  # 등록을 풀어 "예전 실행이 만든 폴더" 로 만든다
        for i, p in enumerate(made):
            self.assertTrue(hygiene.release(p, force_keep=True))
            self.assertTrue((p / hygiene.MARKER).is_file())
            os.utime(p / hygiene.MARKER, (1_800_000_000 + i, 1_800_000_000 + i))  # 표식 시각 = 남긴 순서
        hygiene.prune_kept(made[-1])
        left = sorted(p.name for p in made if p.exists())
        self.assertEqual(left, ["kept-" + s for s in stamps[2:]], "표식 있는 것 중 오래된 2개만 사라진다")
        self.assertTrue(unmarked.exists(), "표식 없는 같은 접두어 폴더는 그대로")
        for p in made:  # 뒷정리: 남은 것을 다시 등록해 지운다
            if p.exists():
                hygiene.own(p)
                hygiene.release(p, force_keep=False)
        hygiene.own(unmarked)
        hygiene.release(unmarked, force_keep=False)

    def test_disk_floor_refuses_below_twenty_gib(self):
        real = hygiene.free_gib
        try:
            hygiene.free_gib = lambda path=None: 19.9
            with self.assertRaises(SystemExit) as cm:
                hygiene.require_free_disk(what="시험")
            self.assertEqual(cm.exception.code, 2)
            hygiene.free_gib = lambda path=None: 25.0
            self.assertEqual(hygiene.require_free_disk(what="시험"), 25.0)
            with self.assertRaises(SystemExit):
                hygiene.require_free_disk(extra_gib=6.0, what="큰 시험")  # 25 < 20 + 6
        finally:
            hygiene.free_gib = real

    def test_an_exception_inside_try_finally_still_cleans_up(self):
        p = fresh("exc")
        hygiene.own(p)
        try:
            fill(p)
            raise RuntimeError("시험 중 예외(의도)")
        except RuntimeError:
            pass
        finally:
            hygiene.release(p)
        self.assertFalse(p.exists())


def _old(path, days=29):
    """폴더든 파일이든 마지막 수정을 `days` 일 전으로."""
    t = os.stat(path).st_mtime - days * 86400
    os.utime(path, (t, t))


def old_folder(prefix, stamp="20261101-000001", with_file=True):
    """`<prefix>-<오래된 시각>` 폴더(안의 파일·폴더 모두 오래됨)."""
    p = GROUP / ("%s-%s" % (prefix, stamp))
    p.mkdir(parents=True)
    if with_file:
        f = p / "data.bin"
        f.write_bytes(b"x" * 1024)
        _old(f)
    _old(p)
    return p


class StaleSweep(unittest.TestCase):
    """시작 때 낡은 폴더 청소 — 같은 부모·같은 접두어 + 시각 조각 이름이고 활동이 30분 넘게 없는 것만."""

    def test_removes_old_and_spares_young_busy_marked_owned_unstamped_and_other_prefix(self):
        gone = old_folder("sw1")
        busy = old_folder("sw1", "20261101-000002")
        (busy / "fresh.log").write_text("now", encoding="utf-8")  # 안에 방금 쓴 파일 — 폴더 mtime 이 아니라 항목 mtime 이 최근
        _old(busy)
        marked = old_folder("sw1", "20261101-000003")
        (marked / hygiene.MARKER).write_text("1", encoding="utf-8")
        _old(marked)
        unstamped = GROUP / "sw1-results"
        unstamped.mkdir()
        (unstamped / "r.json").write_text("{}", encoding="utf-8")
        _old(unstamped / "r.json")
        _old(unstamped)
        other = old_folder("sw1other")
        young = GROUP / ("sw1-" + time.strftime("%Y%m%d-%H%M%S"))
        young.mkdir()
        mine = old_folder("sw1", "20261101-000004")
        hygiene._owned[str(mine.resolve()).lower()] = (mine.resolve(), None)  # 이 프로세스가 등록한 폴더
        try:
            removed = hygiene.sweep_stale(GROUP, "sw1")
            self.assertEqual([p.name for p in removed], [gone.name])
            self.assertFalse(gone.exists())
            for kept in (busy, marked, unstamped, other, young, mine):
                self.assertTrue(kept.exists(), "건드리지 않는다: %s" % kept)
        finally:
            hygiene._owned.pop(str(mine.resolve()).lower(), None)
            for p in (busy, marked, unstamped, other, young, mine):
                hygiene.own(p)
                hygiene.release(p, force_keep=False)

    def test_first_own_in_a_prefix_triggers_the_sweep_once(self):
        gone = old_folder("sw2")
        later_old = None
        mine = GROUP / ("sw2-" + time.strftime("%Y%m%d-%H%M%S"))
        try:
            self.assertTrue(hygiene.own(mine))
            self.assertFalse(gone.exists(), "첫 own 이 같은 접두어의 낡은 폴더를 치운다")
            later_old = old_folder("sw2", "20261101-000009")
            hygiene.own(GROUP / "sw2-20261130-235959")
            self.assertTrue(later_old.exists(), "같은 (부모, 접두어) 는 프로세스당 한 번만 청소한다")
        finally:
            for p in (mine, GROUP / "sw2-20261130-235959", later_old):
                if p is not None:
                    hygiene.own(p)
                    hygiene.release(p, force_keep=False)

    def test_keep_mode_does_not_sweep(self):
        gone = old_folder("sw3")
        os.environ[hygiene.KEEP_ENV] = "1"
        try:
            self.assertTrue(hygiene.own(GROUP / "sw3-20261130-000001"))
            self.assertTrue(gone.exists(), "PCDECK_KEEP_TEST_DIRS=1 이면 시작 청소를 하지 않는다")
        finally:
            os.environ.pop(hygiene.KEEP_ENV, None)
            hygiene._owned.pop(str((GROUP / "sw3-20261130-000001").resolve()).lower(), None)
            hygiene.own(gone)
            hygiene.release(gone, force_keep=False)

    def test_sweep_refuses_a_parent_outside_the_pcdeck_temp_area(self):
        self.assertEqual(hygiene.sweep_stale(REPO, "x"), [], "저장소")
        self.assertEqual(hygiene.sweep_stale(pathlib.Path.home() / ".claude", "x"), [], "실제 ~/.claude")
        self.assertEqual(hygiene.sweep_stale(hygiene.TEMP / "other", "x"), [], "접두어 pcdeck- 밖")
        self.assertFalse(hygiene.is_removable_shape(hygiene.TEMP / "pcdeckfoo" / "x"), "하이픈 없는 pcdeckfoo")

    def test_a_junction_is_never_followed(self):
        import subprocess
        decoy = GROUP / "sw4-decoy"
        decoy.mkdir()
        (decoy / "precious.txt").write_text("keep me", encoding="utf-8")
        link = old_folder("sw4", with_file=False)
        link.rmdir()  # 같은 이름 자리에 정션을 만든다(폴더를 비워 두었다가 지움)
        r = subprocess.run(["cmd", "/C", "mklink", "/J", str(link), str(decoy)], capture_output=True)
        self.assertEqual(r.returncode, 0, r.stdout)
        try:
            self.assertTrue(hygiene.is_reparse(link))
            self.assertEqual(hygiene.sweep_stale(GROUP, "sw4"), [], "정션 항목은 낡아 보여도 건드리지 않는다")
            self.assertTrue(link.exists() and (decoy / "precious.txt").exists())
        finally:
            os.rmdir(link)  # 정션 자체만 걷는다(표적은 안 건드림)
            hygiene.own(decoy)
            hygiene.release(decoy, force_keep=False)
        self.assertFalse(link.exists())


if __name__ == "__main__":
    unittest.main(verbosity=2)
