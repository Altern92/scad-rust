"""Measure exit verdicts at seeds 0 to 19 in a disposable Python oracle tree."""

from argparse import ArgumentParser
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import csv
import json
import os
from pathlib import Path
import runpy
import shlex
import subprocess
import sys
import tempfile

from oracle_tree import baseline_commit, checkout_oracle, verify_oracle_environment


CHECKERS = {
    "check_fasteners", "check_joint_graph", "check_printability", "motion_sweep",
}
SEEDS = range(20)


def seeded_run(seed, script, args):
    import numpy as np

    original = np.random.default_rng

    def default_rng(value=None):
        if isinstance(value, (int, np.integer)) and value == 0:
            value = seed
        return original(value)

    np.random.default_rng = default_rng
    sys.argv = [script, *args]
    sys.path[0] = str(Path(script).resolve().parent)
    runpy.run_path(script, run_name="__main__")


def replay(receipts, fixture, script, args):
    checker = Path(script).stem
    command = [sys.executable, "-B", __file__, "--seeded"]
    verdicts = {}
    for seed in (*SEEDS[1:], 0):
        proc = subprocess.run(
            [*command, str(seed), script, *args], capture_output=True, timeout=300,
        )
        verdicts[seed] = proc.returncode
    key = f"{fixture}:{checker}"
    with Path(receipts).open("a", encoding="utf-8") as handle:
        handle.write(json.dumps({"key": key, "checker": checker, "fixture": fixture,
                                 "exit": [verdicts[seed] for seed in SEEDS]}) + "\n")
    # Leave any checker output file and the fixture-visible messages at seed zero.
    sys.stdout.buffer.write(proc.stdout)
    sys.stderr.buffer.write(proc.stderr)
    return proc.returncode


def interpreter(args):
    script = Path(args[0]) if args else None
    if (script is not None and script.suffix == ".py" and script.stem in CHECKERS
            and script.resolve().parent == Path(os.environ["SCAD_SEED_SCRIPTS"])
            and (script.stem != "check_joint_graph" or "--geometry" in args[1:])):
        return replay(os.environ["SCAD_SEED_RECEIPTS"], os.environ["SCAD_SEED_FIXTURE"],
                      str(script), args[1:])
    os.execv(sys.executable, [sys.executable, "-B", *args])


def collect(oracle, wrapper, work, jobs, selected):
    scripts = oracle / "scripts"
    fixtures = []
    terms = [checker + ".py" for checker in CHECKERS] + ["contact_geometry"]
    for script in sorted(oracle.glob("tests/fixtures/*/run_test.sh")):
        name = script.parent.name
        if selected and name not in selected:
            continue
        if any(term in script.read_text(encoding="utf-8") for term in terms):
            fixtures.append(script)
    if not fixtures:
        raise ValueError("no matching fixtures")

    def execute(script):
        name = script.parent.name
        receipts = work / (name + ".jsonl")
        env = {
            **os.environ,
            "SCAD_SEED_FIXTURE": name,
            "SCAD_SEED_SCRIPTS": str(scripts),
            "SCAD_SEED_RECEIPTS": str(receipts),
            "SCAD_MODELER_SCRIPTS": str(scripts),
            "SCAD_PYTHON": str(wrapper),
            "SCAD_ENGINE": "py",
            "PATH": str(wrapper.parent) + os.pathsep + os.environ["PATH"],
            "OPENBLAS_NUM_THREADS": "1",
            "OMP_NUM_THREADS": "1",
        }
        run = subprocess.run(["bash", str(script)], cwd=script.parent, env=env,
                             capture_output=True, timeout=3600, text=True)
        if run.returncode:
            raise RuntimeError(f"{name} exited {run.returncode}\n{run.stdout}\n{run.stderr}")
        rows = [json.loads(line) for line in receipts.read_text().splitlines()] if receipts.is_file() else []
        print(f"{name}: {len(rows)} seed-swept calls", flush=True)
        return rows

    with ThreadPoolExecutor(max_workers=jobs) as pool:
        return [row for rows in pool.map(execute, fixtures) for row in rows]


def write_contract(output, rows, incidents):
    with output.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.writer(stream, delimiter="\t", lineterminator="\n")
        writer.writerow(["checker", "fixture", "sensitive", "incident", "seed_zero", "majority", "exits_0_to_19"])
        count = Counter()
        for row in rows:
            key, exits = row["key"], row["exit"]
            count[key] += 1
            case = f"{row['fixture']}#{count[key]}"
            sensitive = int(len(set(exits)) > 1)
            incident = incidents.get(f"{row['checker']}/{case}", "")
            writer.writerow([row["checker"], case, sensitive, incident, exits[0],
                             Counter(exits).most_common(1)[0][0], ",".join(map(str, exits))])


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("--oracle-repo", type=Path, required=True)
    parser.add_argument("--contract", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--incidents", type=Path, help="JSON mapping checker/fixture#call to incident ID")
    parser.add_argument("--jobs", type=int, default=2)
    parser.add_argument("fixtures", nargs="*")
    args = parser.parse_args()
    skill = Path(__file__).resolve().parents[2]
    verify_oracle_environment(skill, args.contract)
    with tempfile.TemporaryDirectory(prefix="scad-seed-audit-") as directory:
        work = Path(directory)
        oracle = checkout_oracle(work, skill, baseline_commit(skill, args.contract), args.oracle_repo)
        shim = work / "bin"
        shim.mkdir()
        python = shim / "python3"
        entry = shlex.join([sys.executable, "-B", str(Path(__file__).resolve()), "--interpreter"])
        python.write_text('#!/bin/sh\nexec ' + entry + ' "$@"\n', encoding="utf-8")
        python.chmod(0o755)
        (shim / "python").symlink_to(python.name)
        rows = collect(oracle, python, work, args.jobs, set(args.fixtures))
    incidents = json.loads(args.incidents.read_text()) if args.incidents else {}
    if not args.fixtures and {row["checker"] for row in rows} != CHECKERS:
        raise ValueError("coverage is missing one or more sampled checkers")
    write_contract(args.output, rows, incidents)


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "--seeded":
        seeded_run(int(sys.argv[2]), sys.argv[3], sys.argv[4:])
    elif len(sys.argv) > 1 and sys.argv[1] == "--interpreter":
        raise SystemExit(interpreter(sys.argv[2:]))
    else:
        main()
