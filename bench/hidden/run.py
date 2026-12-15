#!/usr/bin/env python3
"""Hidden planted-defect benchmark (AC-R30.3): run it, print aggregate counts only.

The cases and their expected.json live outside the repository and were written by a different model
family, so the model that writes scad-check never sees them. This runner never prints or records a
case name, gate or validator output: only counts. See bench/hidden/README.md.
"""
import argparse
import datetime
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
# The owner's machine; other machines pass --dir or HIDDEN_BENCH_DIR.
DEFAULT_DIR = os.environ.get("HIDDEN_BENCH_DIR", "/Volumes/SSD_1TB/hidden-bench")
DEFAULT_RECORD = REPO / "bench/hidden/last-run.json"
VALIDATOR = REPO / "scad-modeler/scripts/validate_scad.sh"
EXIT = {"FAIL": 3, "INCONCLUSIVE": 5}
LEGACY = {1: 3, 2: 5}  # validate_scad.sh still returns 1/2; the CLI contract is 3/5.
NAME = re.compile(r"^[A-Za-z0-9_.-]+$")


def load_cases(bench_dir):
    cases = json.loads((bench_dir / "expected.json").read_text())["cases"]
    for c in cases:
        ok = isinstance(c.get("name"), str) and NAME.match(c["name"]) and c["name"] not in (".", "..")
        ok = ok and (c.get("kind") == "control" or (c.get("kind") == "defect" and c.get("status") in EXIT and c.get("gate")))
        if not ok or not (bench_dir / "cases" / c["name"]).is_dir():
            raise ValueError("malformed case entry in expected.json")
    return cases


def run_case(case_dir, scad_bin, validator):
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp) / "project"
        shutil.copytree(case_dir, work)
        env = {**os.environ, "SCAD_CHECK_BIN": str(scad_bin)}
        p = subprocess.run([str(validator), "--all"], cwd=work, env=env, capture_output=True, text=True, timeout=1800)
    results = {}
    for line in (p.stdout + "\n" + p.stderr).splitlines():
        m = re.match(r"^CHECK_RESULT ([A-Za-z0-9_]+)=([A-Z]+)$", line.strip())
        if m:
            results[m.group(1)] = m.group(2)
    return LEGACY.get(p.returncode, p.returncode), results


def score(cases, run):
    n = dict(defects=0, caught=0, flagged_by_other_gate=0, missed=0, controls=0, controls_passed=0, false_alarms=0, errors=0)
    for c in cases:
        try:
            rc, results = run(c["name"])
        except Exception:  # a crash or timeout is counted, never shown: the message could name the case
            n["errors"] += 1
            continue
        if c["kind"] == "control":
            n["controls"] += 1
            n["controls_passed" if rc == 0 else "false_alarms"] += 1
            continue
        n["defects"] += 1
        if results.get(c["gate"]) == c["status"] and rc == EXIT[c["status"]]:
            n["caught"] += 1
        elif rc != 0:
            n["flagged_by_other_gate"] += 1
        else:
            n["missed"] += 1
    return n


def check_release(tag, record):
    """Exit 0 only if the recorded hidden run was made with the binary version being released."""
    if not record.is_file():
        return f"no hidden benchmark record at {record.name}: run bench/hidden/run.py --record before tagging"
    version = json.loads(record.read_text()).get("scad_check_version", "")
    if tag.removeprefix("v") not in version.split():
        return f"hidden benchmark record is for '{version}', not {tag}: rerun bench/hidden/run.py --record"
    return None


def selftest():
    with tempfile.TemporaryDirectory() as tmp:
        t = Path(tmp)
        stub = t / "validate.sh"
        # The stub reads the case's verdict from a file, as the real validator would compute it.
        stub.write_text('#!/bin/sh\nread -r rc line < verdict\n[ "$line" = - ] || echo "$line"\nexit "$rc"\n')
        stub.chmod(0o755)
        cases = [
            ("caught", "defect", "collisions", "FAIL", "1 CHECK_RESULT collisions=FAIL"),
            ("other_gate", "defect", "joints", "FAIL", "1 CHECK_RESULT render=FAIL"),
            ("missed", "defect", "topology", "INCONCLUSIVE", "0 -"),
            ("wrong_exit", "defect", "limits", "INCONCLUSIVE", "1 CHECK_RESULT limits=INCONCLUSIVE"),
            ("ok", "control", "-", "PASS", "0 -"),
            ("alarm", "control", "-", "PASS", "2 CHECK_RESULT strength=INCONCLUSIVE"),
        ]
        for name, kind, gate, status, verdict in cases:
            (t / "cases" / name).mkdir(parents=True)
            (t / "cases" / name / "verdict").write_text(verdict + "\n")
        (t / "expected.json").write_text(json.dumps({"cases": [
            {"name": a, "kind": b, "gate": c, "status": d} for a, b, c, d, _ in cases]}))
        got = score(load_cases(t), lambda name: run_case(t / "cases" / name, "unused", stub))
        want = dict(defects=4, caught=1, flagged_by_other_gate=2, missed=1, controls=2, controls_passed=1, false_alarms=1, errors=0)
        assert got == want, got
        (t / "expected.json").write_text(json.dumps({"cases": [{"name": "../x", "kind": "control"}]}))
        try:
            load_cases(t)
            raise AssertionError("path traversal in a case name was accepted")
        except ValueError:
            pass
        rec = t / "last-run.json"
        assert check_release("v2.0.0", rec) is not None
        rec.write_text(json.dumps({"scad_check_version": "scad-check 2.0.0"}))
        assert check_release("v2.0.0", rec) is None
        assert check_release("v2.0.1", rec) is not None
        assert inside_repo(REPO / "bench") and not inside_repo(t)
    print("selftest ok")


def inside_repo(path):
    return Path(path).resolve().is_relative_to(REPO)


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--dir", default=DEFAULT_DIR, help="hidden benchmark directory (outside the repository)")
    ap.add_argument("--bin", default=os.environ.get("SCAD_CHECK_BIN", "scad-check"), help="scad-check executable")
    ap.add_argument("--record", nargs="?", const=str(DEFAULT_RECORD), help="write the counts and binary version here")
    ap.add_argument("--check-release", metavar="TAG", help="exit 1 unless the record matches this release tag")
    ap.add_argument("--selftest", action="store_true")
    a = ap.parse_args()
    if a.selftest:
        return selftest()
    if a.check_release:
        err = check_release(a.check_release, Path(a.record or DEFAULT_RECORD))
        if err:
            sys.exit(f"AC-R30.3: {err}")
        return print(f"AC-R30.3: hidden benchmark was run with {a.check_release}")
    bench = Path(a.dir)
    if inside_repo(bench):
        sys.exit("the hidden benchmark must live outside the repository")
    try:
        cases = load_cases(bench)
    except (OSError, ValueError, KeyError, TypeError):
        sys.exit("cannot read the hidden benchmark's expected.json")
    counts = score(cases, lambda name: run_case(bench / "cases" / name, a.bin, VALIDATOR))
    print(" ".join(f"{k}={v}" for k, v in counts.items()))
    if a.record:
        version = subprocess.run([a.bin, "--version"], capture_output=True, text=True).stdout.strip()
        commit = subprocess.run(["git", "rev-parse", "HEAD"], cwd=REPO, capture_output=True, text=True).stdout.strip()
        Path(a.record).write_text(json.dumps({
            "date": datetime.date.today().isoformat(), "commit": commit, "scad_check_version": version,
            "expected_sha256": hashlib.sha256((bench / "expected.json").read_bytes()).hexdigest(), "counts": counts,
        }, indent=1) + "\n")
    sys.exit(2 if counts["errors"] else 0)


if __name__ == "__main__":
    main()
