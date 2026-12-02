from decimal import Decimal
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

from normalize import extent_stdout_matches, json_stdout_matches, tolerances
from run_diff import compare, rust_command


class RunnerTests(unittest.TestCase):
    def test_identical_and_mutated_stdout(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            cases = [("count", (), {}, 0)]
            original = [sys.executable, "-c", "print('R-27: 1 part')"]
            identical = (original, os.environ.copy())
            mutated = ([sys.executable, "-c", "print('R-28: 1 part')"], os.environ.copy())
            (root / "same").mkdir()
            (root / "changed").mkdir()
            self.assertEqual(list(compare(original, identical, cases, root / "same")), [])
            self.assertEqual(
                list(compare(original, mutated, cases, root / "changed")),
                [("count", "stdout", "R-27: 1 part\n", "R-28: 1 part\n")],
            )

    def test_windows_line_endings_match_on_both_streams(self):
        with tempfile.TemporaryDirectory() as temp:
            oracle = [sys.executable, "-c", "import os; os.write(1, b'out\\r\\n'); os.write(2, b'err\\r\\n')"]
            candidate = [sys.executable, "-c", "import os; os.write(1, b'out\\n'); os.write(2, b'err\\n')"]
            cases = [("line-endings", (), {}, 0)]
            self.assertEqual(list(compare(oracle, (candidate, os.environ.copy()), cases, Path(temp))), [])

    def test_extent_tolerance_applies_only_to_complete_numeric_rows(self):
        oracle = b"1.000000 0.000000 20.000000\n"
        self.assertTrue(extent_stdout_matches(oracle, b"1.000001 0.000001 20.000020\n"))
        self.assertFalse(extent_stdout_matches(oracle, b"1.000003 0.000000 20.000000\n"))
        self.assertFalse(extent_stdout_matches(oracle, b"1.000000 0.000000 20.000000"))
        self.assertFalse(extent_stdout_matches(oracle, oracle + oracle))
        self.assertFalse(extent_stdout_matches(b"R-27: 1 part\n", b"R-28: 1 part\n"))

    def test_json_objects_are_order_independent_but_types_and_arrays_matter(self):
        tolerance = Decimal("1e-6"), Decimal("1e-6")
        left = b'{"dimensions":[1,2],"pass":true}'
        self.assertTrue(json_stdout_matches(left, b'{"pass":true,"dimensions":[1.000001,2]}', tolerance))
        self.assertFalse(json_stdout_matches(left, b'{"dimensions":[2,1],"pass":true}', tolerance))
        self.assertFalse(json_stdout_matches(left, b'{"dimensions":[1,2],"pass":1}', tolerance))
        self.assertFalse(json_stdout_matches(left, b'{"dimensions":[1,2],"pass":', tolerance))

    def test_tolerances_prefer_checker_and_pattern(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "tolerance.tsv"
            path.write_text("checker\tpattern\tabs\trel\n*\t*\t1e-6\t1e-6\nmesh\tjson\t0.01\t0\n")
            self.assertEqual(tolerances(path, "mesh", "json"), (Decimal("0.01"), Decimal(0)))
            self.assertEqual(tolerances(path, "mesh", "extent"), (Decimal("1e-6"), Decimal("1e-6")))

    def test_empty_selection_is_error(self):
        with self.assertRaisesRegex(ValueError, "no registered"):
            list(compare([], ([], {}), [], Path(".")))

    def test_python_cannot_be_a_rust_shell_wrapper(self):
        with tempfile.TemporaryDirectory() as temp:
            wrapper = Path(temp) / "scad-check"
            wrapper.write_text("#!/bin/sh\nexec python3 \"$@\"\n", encoding="utf-8")
            wrapper.chmod(0o755)
            with self.assertRaisesRegex(ValueError, "compiled Rust"):
                rust_command(wrapper, "check-plan")

    def test_windows_pe_is_recognized(self):
        with tempfile.TemporaryDirectory() as temp:
            binary = Path(temp) / "scad-check.exe"
            header = b"MZ" + bytes(58) + (64).to_bytes(4, "little")
            binary.write_bytes(header)
            with self.assertRaisesRegex(ValueError, "compiled Rust"):
                rust_command(binary, "check-plan")

            binary.write_bytes(header + b"PE\0\0")
            with patch("run_diff.subprocess.check_output", side_effect=["scad-check 0.1.0\n", "check-plan\n"]):
                self.assertEqual(
                    rust_command(binary, "check-plan"),
                    ([str(binary.resolve()), "check-plan"], "scad-check 0.1.0"),
                )


if __name__ == "__main__":
    unittest.main()
