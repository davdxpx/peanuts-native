"""Unit tests for scripts/check_portability.py."""

from __future__ import annotations

import contextlib
import io
import re
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import check_portability as cp  # noqa: E402


class CheckPortabilityTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.tmp = Path(self._tmp.name)

    def write(self, rel: str, text: str) -> str:
        path = self.tmp / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        return rel

    def add_anchors(self, root: Path) -> None:
        script = root / "scripts" / "testlab.py"
        script.parent.mkdir(parents=True, exist_ok=True)
        script.write_text("", encoding="utf-8")
        (root / "crates" / "conformance" / "tests" / "golden").mkdir(
            parents=True, exist_ok=True
        )

    def rule_ids(self, hits: list[str]) -> list[str]:
        out = []
        for hit in hits:
            match = re.match(r"^.*?:\d+: ([a-z-]+): ", hit)
            if match:
                out.append(match.group(1))
        return out

    def test_ndk_host_tag_positive_uses_helper_literal_outside_it_is_flagged(self):
        self.write(
            "tests/test_testlab_ndk.py",
            'TAG = "linux-x86_64"\n',
        )
        self.assertIn("ndk-host-tag", self.rule_ids(cp.hits(self.tmp)))

    def test_ndk_host_tag_negative_helper_definition_is_allowed(self):
        self.write(
            "scripts/testlab/doctor.py",
            "import platform\n"
            "def _ndk_host_tag():\n"
            '    if platform.system() == "Windows":\n'
            '        return "windows-x86_64"\n'
            '    return "linux-x86_64"\n',
        )
        self.write(
            "tests/test_testlab_ndk.py",
            "import testlab\nTAG = testlab._ndk_host_tag()\n",
        )
        self.assertNotIn("ndk-host-tag", self.rule_ids(cp.hits(self.tmp)))

    def test_posix_abs_path_positive_unskipped_test_is_flagged(self):
        self.write(
            "tests/test_testlab_posix.py",
            "import unittest\n"
            "class T(unittest.TestCase):\n"
            "    def test_x(self):\n"
            '        self.assertIn("/usr/bin/adb", "x")\n',
        )
        self.assertIn("posix-abs-path", self.rule_ids(cp.hits(self.tmp)))

    def test_posix_abs_path_negative_skipped_on_nt_and_android_tmp_are_clean(self):
        self.write(
            "tests/test_testlab_posix.py",
            "import os\n"
            "import unittest\n"
            "class T(unittest.TestCase):\n"
            '    @unittest.skipIf(os.name == "nt", "POSIX shell shim")\n'
            "    def test_x(self):\n"
            '        self.assertIn("/usr/bin/adb", "x")\n'
            "    def test_y(self):\n"
            '        self.assertIn("--out /data/local/tmp/testlab/report.json", "x")\n',
        )
        self.assertNotIn("posix-abs-path", self.rule_ids(cp.hits(self.tmp)))

    def test_posix_abs_path_rust_positive_unskipped_test_is_flagged(self):
        self.write(
            "crates/conformance/tests/judging.rs",
            "#[test]\n"
            "fn t() {\n"
            '    let _ = "/usr/bin/rustbin";\n'
            "}\n",
        )
        self.assertIn("posix-abs-path", self.rule_ids(cp.hits(self.tmp)))

    def test_posix_abs_path_rust_negative_skipped_or_comment_is_clean(self):
        self.write(
            "crates/conformance/tests/judging.rs",
            "#[cfg(not(windows))]\n"
            "#[test]\n"
            "fn t() {\n"
            '    let _ = "/usr/bin/rustbin";\n'
            "}\n"
            '#[ignore = "unix only"]\n'
            "#[test]\n"
            "fn u() {\n"
            '    let _ = "/tmp/scratch";\n'
            "}\n"
            '// "/bin/sh is only a comment"\n',
        )
        self.assertNotIn("posix-abs-path", self.rule_ids(cp.hits(self.tmp)))

    def test_venv_bin_compare_positive_raw_string_endswith_is_flagged(self):
        self.write(
            "tests/test_testlab_venv.py",
            "def f(py):\n"
            '    return py.endswith(".venv/bin/python3")\n',
        )
        self.assertIn("venv-bin-compare", self.rule_ids(cp.hits(self.tmp)))

    def test_venv_bin_compare_negative_as_posix_and_help_text_are_clean(self):
        self.write(
            "tests/test_testlab_venv.py",
            "from pathlib import Path\n"
            "def f(py):\n"
            '    return Path(py).as_posix().endswith(".venv/bin/python3")\n'
            'HELP = "create .venv/bin/pip or use /path/to/venv/bin/python3"\n',
        )
        self.assertNotIn("venv-bin-compare", self.rule_ids(cp.hits(self.tmp)))

    def test_golden_os_text_positive_backslash_and_error_wording(self):
        self.write(
            "crates/conformance/tests/golden/expected.json",
            '[\n  "C:\\\\Users\\\\x\\n",\n'
            '  "testlab: cannot read report <tmp>/x: No such file or directory (os error 2)\\n"\n]\n',
        )
        hits = self.rule_ids(cp.hits(self.tmp))
        self.assertGreaterEqual(hits.count("golden-os-text"), 2)

    def test_golden_os_text_negative_normal_paths_and_rust_code_are_clean(self):
        self.write(
            "crates/conformance/tests/golden/expected.json",
            '[\n  "testlab: cannot read report <tmp>/x: <not found>\\n"\n]\n',
        )
        self.write(
            "crates/conformance/tests/golden.rs",
            '// No such file or directory (os error 2)\nfn normalize() {}\n',
        )
        self.assertNotIn("golden-os-text", self.rule_ids(cp.hits(self.tmp)))

    def test_literal_count_positive_strings_and_known_len_are_flagged(self):
        self.write(
            "tests/test_testlab_counts.py",
            "import unittest\n"
            "class T(unittest.TestCase):\n"
            "    def test_x(self):\n"
            '        self.assertIn("32 host-known", summary)\n'
            '        self.assertIn("NOT-RUN=6", out)\n'
            "        self.assertEqual(len(known), 32)\n",
        )
        hits = self.rule_ids(cp.hits(self.tmp))
        self.assertGreaterEqual(hits.count("literal-count"), 3)

    def test_literal_count_negative_derived_counts_are_clean(self):
        self.write(
            "tests/test_testlab_counts.py",
            "import unittest\n"
            "class T(unittest.TestCase):\n"
            "    def test_x(self):\n"
            '        self.assertIn(f"{len(known)} host-known", summary)\n'
            '        self.assertIn(f"PASS={total}", out)\n'
            "        self.assertEqual(len(lines), 3)\n",
        )
        self.write(
            "crates/conformance/tests/judging.rs",
            'fn x() { let _ = format!("NOT-RUN={}", count); assert_eq!(items.len(), 3); }\n',
        )
        self.assertNotIn("literal-count", self.rule_ids(cp.hits(self.tmp)))

    def test_allow_marker_suppresses_same_line_and_file_scoped(self):
        self.write(
            "tests/test_testlab_allowed.py",
            'TAG = "linux-x86_64"  # portability: allow ndk-host-tag fixture copies the helper value\n',
        )
        self.write(
            "crates/conformance/tests/golden/x.json",
            '[\n  "testlab: cannot read report <tmp>/x: No such file or directory (os error 2)\\n"\n]\n',
        )
        self.write(
            "crates/conformance/tests/golden.rs",
            "// portability: allow golden-os-text file=crates/conformance/tests/golden/x.json normalize_windows_golden_text rewrites the Windows wording\n",
        )
        self.assertEqual(cp.hits(self.tmp), [])

    def test_allow_marker_negative_bad_markers_fail_closed(self):
        self.add_anchors(self.tmp)
        self.write(
            "tests/test_testlab_allowed.py",
            'TAG = "linux-x86_64"  # portability: allow ndk-host-tag\n'
            'OTHER = "darwin-x86_64"  # portability: allow bogus-rule because\n',
        )
        hits = cp.hits(self.tmp)
        self.assertGreaterEqual(self.rule_ids(hits).count("allow"), 2)
        self.assertIn("ndk-host-tag", self.rule_ids(hits))
        stderr = io.StringIO()
        with contextlib.redirect_stderr(stderr):
            rc = cp.main(["--root", str(self.tmp)])
        self.assertEqual(rc, 1)
        self.assertIn(": allow: ", stderr.getvalue())

    def test_main_reports_file_line_rule_and_fails_closed(self):
        clean = self.tmp / "clean"
        clean.mkdir()
        self.add_anchors(clean)
        clean_file = clean / "tests" / "test_testlab_ok.py"
        clean_file.parent.mkdir(parents=True)
        clean_file.write_text("x = 1\n", encoding="utf-8")
        stdout = io.StringIO()
        stderr = io.StringIO()
        with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
            rc = cp.main(["--root", str(clean)])
        self.assertEqual(rc, 0, stderr.getvalue())
        self.assertIn("check_portability: ok", stdout.getvalue())

        bad = self.tmp / "bad"
        self.add_anchors(bad)
        bad_file = bad / "tests" / "test_testlab_bad.py"
        bad_file.parent.mkdir(parents=True)
        bad_file.write_text(
            'def test_x():\n    return "/usr/bin/adb"\n', encoding="utf-8"
        )
        stdout = io.StringIO()
        stderr = io.StringIO()
        with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
            rc = cp.main(["--root", str(bad)])
        self.assertEqual(rc, 1)
        self.assertRegex(
            stderr.getvalue(),
            r"tests/test_testlab_bad\.py:2: posix-abs-path: ",
        )

        stderr = io.StringIO()
        with contextlib.redirect_stderr(stderr):
            rc = cp.main(["--root", str(self.tmp / "missing")])
        self.assertEqual(rc, 1)
        self.assertIn("not a directory", stderr.getvalue())

    def test_main_fails_on_empty_scope(self):
        empty = self.tmp / "empty"
        empty.mkdir()
        stdout = io.StringIO()
        stderr = io.StringIO()
        with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
            rc = cp.main(["--root", str(empty)])
        self.assertNotEqual(rc, 0)
        self.assertIn("scope is empty", stderr.getvalue())
        self.assertIn("scripts/testlab.py", stderr.getvalue())
        self.assertIn("crates/conformance/tests/golden/", stderr.getvalue())
        self.assertNotIn("ok", stdout.getvalue())

    def test_main_fails_on_missing_anchor(self):
        for name, missing in (
            ("missing-script", "scripts/testlab.py"),
            ("missing-golden", "crates/conformance/tests/golden/"),
        ):
            with self.subTest(anchor=missing):
                root = self.tmp / name
                root.mkdir()
                if missing != "scripts/testlab.py":
                    script = root / "scripts" / "testlab.py"
                    script.parent.mkdir(parents=True)
                    script.write_text("", encoding="utf-8")
                if missing != "crates/conformance/tests/golden/":
                    (root / "crates" / "conformance" / "tests" / "golden").mkdir(
                        parents=True
                    )
                test_file = root / "tests" / "test_testlab_x.py"
                test_file.parent.mkdir(parents=True)
                test_file.write_text("x = 1\n", encoding="utf-8")
                stderr = io.StringIO()
                with contextlib.redirect_stderr(stderr):
                    rc = cp.main(["--root", str(root)])
                self.assertNotEqual(rc, 0)
                self.assertIn("missing expected anchor(s)", stderr.getvalue())
                self.assertIn(missing, stderr.getvalue())

    def test_unparseable_python_fails_closed(self):
        self.write("tests/test_testlab_broken.py", "def broken(:\n")
        hits = cp.hits(self.tmp)
        self.assertTrue(any(rule == "check" for rule in self.rule_ids(hits)), hits)

    def test_repository_is_clean(self):
        self.assertEqual(cp.hits(ROOT), [])


if __name__ == "__main__":
    unittest.main()
