"""check_text_keys.py 의 음성·양성 대조군 시험 (03 §8 "문구 표" 행 - 키 한 언어에서 지움·자리 표시자 불일치·경고 키 빈 값).

실행:  python -I -X utf8 tools/test_check_text_keys.py     (0 = 전부 통과)
이 시험이 만드는 가짜 표·가짜 항목 소스는 시험 하나가 끝나면 자동으로 지워지는 임시 폴더(TemporaryDirectory)에만 쓴다.
실제 저장소의 문구 표는 읽기만 한다. 같은 폴더의 모듈을 import 하므로 -I 대신 `python tools/test_check_text_keys.py` 도 된다.
"""

import pathlib
import subprocess
import sys
import tempfile
import unittest

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import check_text_keys as ctk  # noqa: E402

CLEAN = '''
//! 시험 표 — 주석 안의 t("가짜", "가짜", "가짜") 는 건너뛴다.
use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    // t("comment.only", "x") 도 건너뛴다
    t("a.one", "하나", "One"),
    t("a.two", "{n}개 적용됨", "{n} applied"),
    t("warn.x.on", "이 항목을 켜면 '보안'을 잃습니다", "Turning this on loses 'security'"),
    t("a.multi",
      "여러 줄 문구",
      "A multi-line entry"),
];
'''


class Workspace:
    """시험마다 새 임시 폴더 — 끝나면 지워진다(자기가 만든 것만)."""

    def __init__(self, table_files, items_files=None):
        self._tmp = tempfile.TemporaryDirectory(prefix="pcdeck-textkeys-")
        root = pathlib.Path(self._tmp.name)
        self.table = root / "table"
        self.items = root / "items"
        self.table.mkdir()
        self.items.mkdir()
        for name, body in table_files.items():
            (self.table / name).write_text(body, encoding="utf-8")
        for name, body in (items_files or {}).items():
            (self.items / name).write_text(body, encoding="utf-8")

    def cleanup(self):
        self._tmp.cleanup()

    def run(self):
        proc = subprocess.run(
            [sys.executable, "-X", "utf8", str(HERE / "check_text_keys.py"), "--table-dir", str(self.table), "--items-dir", str(self.items)],
            capture_output=True, encoding="utf-8", errors="replace", check=False)
        return proc.returncode, proc.stdout + proc.stderr


class TextKeysCheck(unittest.TestCase):
    def check(self, table, items=None):
        ws = Workspace({"t.rs": table}, items)
        self.addCleanup(ws.cleanup)
        return ws.run()

    def test_missing_items_dir_is_an_error(self):
        # 항목 폴더가 옮겨져 없어지면 "0개 검사 통과" 로 조용히 넘어가지 않고 오류(종료 2) — 2026-11-30 R10-T2a 에서 드러난 허점
        ws = Workspace({"t.rs": CLEAN})
        self.addCleanup(ws.cleanup)
        ws.items.rename(ws.items.with_name("items-moved"))
        code, out = ws.run()
        self.assertEqual(code, 2, out)
        self.assertIn("항목 폴더가 없음", out)

    def test_clean_table_passes(self):
        code, out = self.check(CLEAN)
        self.assertEqual(code, 0, out)
        self.assertIn("4줄", out)  # 주석 안 호출·fn 정의는 세지 않는다

    def test_key_missing_in_one_language_fails(self):
        for bad, word in (('t("z.only_ko", "하나"),', "영어 없음"), ('t("z.only_key"),', "둘 다 없음")):
            code, out = self.check(CLEAN + "\n" + bad)
            self.assertEqual(code, 1, out)
            self.assertIn(word, out)

    def test_double_quote_in_text_fails(self):
        # R13 T-B2: i18n.table 응답은 JSON 이라 큰따옴표가 역슬래시 + 따옴표가 되어 위치 문자열 검사(winset_ipc)에 걸린다 — 작은따옴표를 쓴다
        for ko, en in (('"\\"예\\" 입니다"', '"Yes"'), ('"예"', '"Say \\"yes\\""')):
            code, out = self.check(f't("q.x", {ko}, {en}),')
            self.assertEqual(code, 1, out)
            self.assertIn("큰따옴표", out)
        code, out = self.check('t("q.ok", "\'예\' 입니다", "Say \'yes\'"),')
        self.assertEqual(code, 0, out)

    def test_empty_strings_fail(self):
        for ko, en in (('""', '"One"'), ('"하나"', '""'), ('"  "', '"One"')):
            code, out = self.check(f't("warn.empty", {ko}, {en}),')
            self.assertEqual(code, 1, out)
            self.assertIn("비어", out)

    def test_placeholder_mismatch_fails(self):
        for ko, en in (('"{n}개"', '"{count} items"'), ('"{n}개"', '"items"'), ('"개"', '"{n} items"'), ('"{a}{b}"', '"{a}"')):
            code, out = self.check(f't("p.x", {ko}, {en}),')
            self.assertEqual(code, 1, out)
            self.assertIn("자리 표시자", out)

    def test_stray_braces_fail(self):
        for ko, en in (('"{n"', '"{n"'), ('"n}"', '"n}"'), ('"{}"', '"{}"'), ('"{N}"', '"{N}"'), ('"{a b}"', '"{a b}"')):
            code, out = self.check(f't("p.y", {ko}, {en}),')
            self.assertEqual(code, 1, (ko, out))

    def test_same_placeholders_in_any_order_pass(self):
        code, out = self.check('t("p.z", "{a}와 {b}", "{b} and {a}"),')
        self.assertEqual(code, 0, out)

    def test_key_format_and_duplicates_fail(self):
        for key in ("Bad.Key", "has space", "", "한글", "x" * 81):
            code, out = self.check(f't("{key}", "하나", "One"),')
            self.assertEqual(code, 1, (key, out))
        code, out = self.check('t("d.k", "하나", "One"),\nt("d.k", "둘", "Two"),')
        self.assertEqual(code, 1, out)
        self.assertIn("두 번", out)

    def test_nonliteral_argument_fails(self):
        code, out = self.check('t(KEY, "하나", "One"),')
        self.assertEqual(code, 1, out)

    def test_too_many_arguments_fail(self):
        code, out = self.check('t("a.b", "하나", "One", "Two"),')
        self.assertEqual(code, 1, out)

    def test_catalog_keys_must_be_in_table(self):
        items_ok = '''
        Item {
            text: TextKeys { name_key: "a.one", desc_key: "a.two", loss_key: Some("a.one"), revert_key: "a.two" },
            directions: &[Direction { warn_key: Some("warn.x.on"), .. }],
        }
        '''
        code, out = self.check(CLEAN, {"custom_x.rs": items_ok})
        self.assertEqual(code, 0, out)
        self.assertIn("키 5개", out)
        for field, value in (
            ("name_key", '"no.such.key"'),
            ("loss_key", 'Some("no.such.key")'),
            ("warn_key", 'Some("warn.not.there")'),
            ("revert_key", '""'),
        ):
            items_bad = f"Item {{ text: TextKeys {{ {field}: {value} }} }}"
            code, out = self.check(CLEAN, {"custom_x.rs": items_bad})
            self.assertEqual(code, 1, (field, out))

    def test_catalog_none_and_comments_are_skipped(self):
        items = 'TextKeys { loss_key: None, name_key: "a.one" } // name_key: "no.such.key"\n/* warn_key: Some("x.y") */'
        code, out = self.check(CLEAN, {"i.rs": items})
        self.assertEqual(code, 0, out)

    def test_char_literal_quote_does_not_open_a_string(self):
        code, out = self.check(CLEAN + "\nconst Q: char = '\"';\n")
        self.assertEqual(code, 0, out)

    def test_missing_directory_is_error_2(self):
        proc = subprocess.run(
            [sys.executable, "-X", "utf8", str(HERE / "check_text_keys.py"), "--table-dir", str(HERE / "no-such-dir-xyz")],
            capture_output=True, encoding="utf-8", errors="replace", check=False)
        self.assertEqual(proc.returncode, 2)

    def test_real_table_passes(self):
        proc = subprocess.run([sys.executable, "-X", "utf8", str(HERE / "check_text_keys.py")],
                              capture_output=True, encoding="utf-8", errors="replace", check=False)
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)

    def test_real_table_with_one_language_removed_fails(self):
        """실제 표를 복사한 뒤 줄 하나에서 영어를 지우면 잡는다 (복사본은 임시 폴더에만)."""
        real = ctk.DEFAULT_TABLE_DIR / "errors.rs"
        text = real.read_text(encoding="utf-8")
        target = 't("error.busy", "지금 다른 작업을 하는 중입니다", "Another task is running right now"),'
        self.assertIn(target, text)
        broken = text.replace(target, 't("error.busy", "지금 다른 작업을 하는 중입니다"),')
        ws = Workspace({"errors.rs": broken})
        self.addCleanup(ws.cleanup)
        code, out = ws.run()
        self.assertEqual(code, 1, out)
        self.assertIn("error.busy", out)


if __name__ == "__main__":
    unittest.main()
