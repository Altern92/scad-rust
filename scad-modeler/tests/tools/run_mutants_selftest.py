#!/usr/bin/env python3
"""Prove the mutant gate rejects a disabled fixture and a broken legacy checker."""

import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path


def copy(src, dst):
    Path(dst).parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(src, dst)


def run(command, cwd, env):
    return subprocess.run(command, cwd=cwd, env=env, capture_output=True,
                          text=True, check=False)


def main(root):
    root = Path(root).resolve()
    with tempfile.TemporaryDirectory(prefix="scad-mutant-selftest-") as td:
        tmp = Path(td)
        paths = (
            ("scripts/_engine.py", "scripts/_engine.py"),
            ("scripts/check_plan.py", "scripts/check_plan.py"),
            ("scripts/legacy/check_plan.py", "scripts/legacy/check_plan.py"),
            ("templates/plan.md", "templates/plan.md"),
            ("tests/fixtures/plan_no_decision_fail/run_test.sh",
             "tests/fixtures/plan_no_decision_fail/run_test.sh"),
            ("tests/fixtures/mutant_coverage/run_test.sh",
             "tests/fixtures/mutant_coverage/run_test.sh"),
        )
        for source, destination in paths:
            copy(root / source, tmp / destination)
        (tmp / "tests/mutants.tsv").write_text(
            "check_plan\tplan_no_decision_fail\n", encoding="utf-8")

        legacy = tmp / "scripts/legacy/check_plan.py"
        source = legacy.read_text(encoding="utf-8")
        needle = "return EXIT_MISMATCH"
        if source.count(needle) != 1:
            raise SystemExit("selftest: check_plan mutation anchor changed")
        legacy.write_text(source.replace(needle, "return EXIT_OK", 1), encoding="utf-8")

        env = dict(os.environ, SCAD_ENGINE="py",
                   SCAD_MODELER_SCRIPTS=str(tmp / "scripts"))
        fixture_dir = tmp / "tests/fixtures/plan_no_decision_fail"
        broken = run(["bash", "run_test.sh"], fixture_dir, env)
        if broken.returncode == 0:
            raise SystemExit("selftest: the disabled legacy check_plan was not caught")

        (fixture_dir / "run_test.sh").write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
        harness_dir = tmp / "tests/fixtures/mutant_coverage"
        harness = run(["bash", "run_test.sh"], harness_dir, env)
        expected = "still PASSES with check_plan stubbed to exit 0"
        if harness.returncode == 0 or expected not in harness.stderr:
            raise SystemExit("selftest: mutation gate did not reject the disabled fixture\n"
                             + harness.stdout + harness.stderr)

    print("PASS: corrupted legacy checker and disabled fixture were detected")
    return 0


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("Usage: run_mutants_selftest.py <skill-root>")
    raise SystemExit(main(sys.argv[1]))
