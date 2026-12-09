"""build_release.py 시험 표식 — `test-winset`(R9-T1b)·`test-real-hkcu`(R9-T5) 대조군.

확인하는 것(표식마다 같은 세 가지):
1. `TEST_MARKERS` 에 코어 시험 기능 빌드 표식이 있고, 그 글자가 코어 소스의 상수와 같다(이름이 갈라지면 검사가 헛돈다).
2. 코어 소스에서 그 상수 정의와 늘 링크되는 자리의 참조가 모두 `#[cfg(feature = "<기능>")]` 문지기 바로 아래에 있다.
3. 양성 대조군: 표식이 든 가짜 산출물을 `marker_hits`·`check_markers` 가 잡는다(종료 코드 1). 음성 대조군: 깨끗한 파일은 0건.
   임시 파일은 시험이 끝나면(성공·실패 무관) 정리된다(tempfile.TemporaryDirectory).
또 `test-real-hkcu` 는 실측 실행 파일 전용 기능이라 코어 Cargo.toml 의 dev-dependency 기능 목록에 없어야 한다(cargo test 에서도 꺼짐).

실행: python -I -X utf8 tools/test_build_release.py
"""

import pathlib
import re
import sys
import tempfile
import unittest

TOOLS = pathlib.Path(__file__).resolve().parent
REPO = TOOLS.parent
sys.path.insert(0, str(TOOLS))

import build_release  # noqa: E402

WINSET_MOD = REPO / "crates" / "pcdeck-core" / "src" / "winset" / "mod.rs"
DEFS = REPO / "crates" / "pcdeck-core" / "src" / "settings" / "defs.rs"
CORE_TOML = REPO / "crates" / "pcdeck-core" / "Cargo.toml"

# (기능 이름, 상수 이름, 표식 바이트, 한 글자 모자란 음성 대조 글자)
CASES = [
    ("test-winset", "TEST_WINSET_BUILD_MARKER", b"PCDECK_TEST_WINSET_BUILD", b"PCDECK_TEST_WINSE_BUILD"),
    ("test-real-hkcu", "TEST_REAL_HKCU_BUILD_MARKER", b"PCDECK_TEST_REAL_HKCU_BUILD", b"PCDECK_TEST_REAL_HKC_BUILD"),
]


def gated_lines(path, needle, gate):
    """`needle` 을 포함한 코드 줄마다 (바로 윗줄이 문지기인가). 주석 줄은 뺀다."""
    lines = path.read_text(encoding="utf-8").splitlines()
    out = []
    for i, line in enumerate(lines):
        if needle in line and not line.lstrip().startswith("//"):
            out.append(i > 0 and lines[i - 1].strip() == gate)
    return out


class Markers(unittest.TestCase):
    def test_marker_is_listed_and_matches_core_source(self):
        src = WINSET_MOD.read_text(encoding="utf-8")
        for feature, const, marker, _ in CASES:
            with self.subTest(feature=feature):
                self.assertIn(marker, build_release.TEST_MARKERS)
                self.assertIn(f'pub const {const}: &str = "{marker.decode()}";', src)

    def test_definition_and_linked_reference_are_feature_gated(self):
        for feature, const, _, _ in CASES:
            gate = f'#[cfg(feature = "{feature}")]'
            with self.subTest(feature=feature):
                self.assertEqual(gated_lines(WINSET_MOD, f"{const}: &str", gate), [True], "상수 정의는 문지기 아래 한 곳")
                self.assertEqual(gated_lines(DEFS, const, gate), [True], "늘 링크되는 자리의 참조도 문지기 아래 한 곳")

    def test_positive_and_negative_controls(self):
        with tempfile.TemporaryDirectory(prefix="pcdeck-test-build-release-") as d:
            for feature, _, marker, near_miss in CASES:
                with self.subTest(feature=feature):
                    dirty = pathlib.Path(d) / f"dirty-{feature}.exe"
                    clean = pathlib.Path(d) / f"clean-{feature}.exe"
                    dirty.write_bytes(b"MZ\x00junk" + marker + b"\x00tail")
                    clean.write_bytes(b"MZ\x00junk " + near_miss + b" tail")  # 한 글자 모자란 글자 — 잡히면 안 된다
                    self.assertEqual(build_release.marker_hits([dirty]), [(dirty.name, marker.decode())])
                    self.assertEqual(build_release.marker_hits([clean]), [])
                    self.assertEqual(build_release.check_markers([dirty]), 1, "표식이 있으면 실패")
                    self.assertEqual(build_release.check_markers([clean]), 0, "깨끗하면 통과")

    def test_real_hkcu_feature_is_not_enabled_by_dev_dependency(self):
        toml = CORE_TOML.read_text(encoding="utf-8")
        # 주석 안의 "[dev-dependencies]" 글자가 아니라 줄 머리의 표 머리말에서 자른다
        dev = re.split(r"(?m)^\[dev-dependencies\]\s*$", toml, maxsplit=1)[1]
        self.assertNotIn("test-real-hkcu", dev, "실측 기능은 cargo test 에서도 켜지면 안 된다")
        self.assertRegex(toml, re.compile(r'required-features\s*=\s*\["test-real-hkcu"\]'), "실측 실행 파일은 그 기능으로만 빌드")
        self.assertTrue(build_release.TEST_FEATURE_RE.match("test-real-hkcu"), "release 기능 트리 검사가 이 이름을 시험 기능으로 본다")


if __name__ == "__main__":
    unittest.main()
