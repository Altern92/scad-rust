#!/usr/bin/env python3
"""Semantic mutants (P25 / AC-8, 2026-11-18): apply each plausible logic error from a TSV to a copy of
scripts/ and run the named fixture. Verdicts (Stryker / PIT taxonomy):
  KILLED          the fixture failed and no checker crashed: an assertion saw the wrong behaviour
  CRASH           the fixture failed only because something raised (Traceback) -- not credited
  SURVIVED        the fixture still passes: it does not test this logic
  NOT_APPLICABLE  the `find` text is not in the checker exactly once: the catalogue is stale
  BASELINE_RED    the fixture fails WITHOUT the mutant (environment, missing module): nothing is proven
Usage: semantic_mutants.py <scripts_dir> <fixtures_dir> <mutants.tsv> [--legacy-dir DIR]
       exit 0 only if all KILLED.
Run it where the suite runs (tests/run_all.sh puts the mesh venv first on PATH)."""
import os
import shutil
import subprocess
import sys
import tempfile


def run_fixture(scripts, fixtures, name):
    # The mutation is in Python source even when the surrounding suite uses Rust.
    env = dict(os.environ, SCAD_ENGINE="py", SCAD_MODELER_SCRIPTS=scripts, SCAD_MUTANT_INNER="1")
    r = subprocess.run(["bash", "run_test.sh"], cwd=os.path.join(fixtures, name), env=env,
                       capture_output=True, text=True, timeout=900)
    return r.returncode, r.stdout + r.stderr


def main(scripts, fixtures, tsv, legacy_dir=None):
    scripts = os.path.abspath(scripts)
    legacy_dir = os.path.abspath(legacy_dir) if legacy_dir else scripts
    skill_root = os.path.dirname(scripts)
    legacy_rel = os.path.relpath(legacy_dir, skill_root)
    rows = [l.rstrip("\n").split("\t") for l in open(tsv, encoding="utf-8") if l.strip() and not l.startswith("#")]
    green, bad = {}, 0
    for mid, checker, find, repl, fx in rows:
        if fx not in green:
            green[fx] = run_fixture(scripts, fixtures, fx)[0] == 0
        p = os.path.join(legacy_dir, checker + ".py")
        src = open(p, encoding="utf-8").read() if os.path.isfile(p) else ""
        if src.count(find) != 1:
            verdict = "NOT_APPLICABLE"
        elif not green[fx]:
            verdict = "BASELINE_RED"
        else:
            with tempfile.TemporaryDirectory() as t:
                # the whole skill, not scripts/ alone: checkers read ../references (a scripts-only copy
                # crashed every check_strength mutant -- a CRASH, correctly not credited)
                shutil.copytree(os.path.dirname(os.path.abspath(scripts)), os.path.join(t, "k"),
                                ignore=shutil.ignore_patterns("tests", "build", "target", "bin", "__pycache__", ".git"))
                skill_copy = os.path.join(t, "k")
                s = os.path.join(skill_copy, os.path.basename(scripts))
                target_dir = os.path.join(skill_copy, legacy_rel)
                with open(os.path.join(target_dir, checker + ".py"), "w", encoding="utf-8") as f:
                    # P27: the replacement keeps its own indentation (strip() made every indented one an
                    # IndentationError, which prints no Traceback and was scored KILLED); blank = delete
                    f.write(src.replace(find, repl if repl.strip() else "", 1))
                rc, out = run_fixture(s, fixtures, fx)
            crashed = any(w in out for w in ("Traceback (most recent call last)", "SyntaxError", "IndentationError"))
            verdict = "SURVIVED" if rc == 0 else "CRASH" if crashed else "KILLED"
        print(f"{verdict:15s} {mid}  ({checker} -> {fx})")
        bad += verdict != "KILLED"
    return 1 if bad else 0


if __name__ == "__main__":
    argv = list(sys.argv[1:])
    legacy_dir = None
    if "--legacy-dir" in argv:
        index = argv.index("--legacy-dir")
        try:
            legacy_dir = argv[index + 1]
        except IndexError:
            raise SystemExit("--legacy-dir requires a directory")
        del argv[index:index + 2]
    if len(argv) != 3:
        raise SystemExit(__doc__.split("Usage:", 1)[1].split("\nRun it", 1)[0].strip())
    sys.exit(main(*argv, legacy_dir=legacy_dir))
