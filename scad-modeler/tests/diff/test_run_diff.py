from decimal import Decimal
import os
from pathlib import Path
import sys
import tempfile
import unittest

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


if __name__ == "__main__":
    unittest.main()
