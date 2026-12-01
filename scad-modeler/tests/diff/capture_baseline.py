"""Capture raw Python oracle receipts without writing to source projects."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import secrets
import shlex
import subprocess
import sys
import tempfile

from oracle_tree import baseline_commit, checkout_oracle, verify_oracle_environment


HERE = Path(__file__).resolve().parent
SKILL = HERE.parents[1]


def output_record(output, identifier, case, command, env, timeout):
    location = output / identifier
    location.mkdir()
    state = case / "build/.validation_state.json"
    initial = state.read_bytes() if state.is_file() else None
    with (location / "stdout").open("wb") as stdout, (location / "stderr").open("wb") as stderr:
        timed_out = False
        try:
            run = subprocess.run(command, cwd=case, env=env, stdout=stdout, stderr=stderr,
                                 timeout=timeout)
            exit_code = run.returncode
        except subprocess.TimeoutExpired:
            timed_out, exit_code = True, None
    updated = state.read_bytes() if state.is_file() else None
    fresh = updated is not None and updated != initial
    if fresh:
        (location / "validation_state.json").write_bytes(updated)
    metadata = {"exit": exit_code, "timed_out": timed_out, "new_validation_state": fresh}
    (location / "result.json").write_text(json.dumps(metadata, sort_keys=True) + "\n", encoding="utf-8")
    print(f"{output.name}/{identifier}: {metadata}", flush=True)
    return metadata


def fixture_jobs(oracle, output, names):
    fixtures = {p.parent.name: p.parent for p in (oracle / "tests/fixtures").glob("*/run_test.sh")}
    selected = sorted(fixtures) if not names else names
    unknown = set(selected) - fixtures.keys()
    if unknown:
        raise ValueError(f"unknown fixtures: {', '.join(sorted(unknown))}")
    return [(output, name, fixtures[name], ["bash", "run_test.sh"]) for name in selected]


def corpus_jobs(oracle, root, output, copy_tool):
    copy_target = root / "corpus"
    subprocess.run(["bash", str(copy_tool), "--dest", str(copy_target)], check=True,
                   stdout=subprocess.DEVNULL)
    manifest = Path(os.environ.get("CORPUS_MANIFEST", HERE / "corpus.tsv"))
    jobs = []
    for line in manifest.read_text(encoding="utf-8").splitlines():
        if not line or line.startswith("#"):
            continue
        source, mode = line.split("\t")
        name = Path(source).expanduser().resolve().name
        case = copy_target / name
        jobs.append((output, name, case, ["bash", str(oracle / "scripts/validate_scad.sh"), *shlex.split(mode)]))
    return jobs


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True, help="new directory for raw local receipts")
    parser.add_argument("--suite", choices=("fixtures", "corpus", "all"), default="all")
    parser.add_argument("--fixture", action="append", default=[], help="limit fixtures to named cases")
    parser.add_argument("--jobs", type=int, choices=range(1, 5), default=2)
    parser.add_argument("--timeout", type=int, default=1200)
    parser.add_argument("--oracle-contract", type=Path, help="release contract directory containing commit.txt")
    parser.add_argument("--oracle-repo", type=Path, help="Git repository containing the pinned release commit")
    args = parser.parse_args()
    if args.timeout <= 0:
        parser.error("--timeout must be positive")
    if len(set(args.fixture)) != len(args.fixture):
        parser.error("--fixture may only name each case once")
    if bool(args.oracle_contract) != bool(args.oracle_repo):
        parser.error("--oracle-contract and --oracle-repo must be supplied together")
    verify_oracle_environment(SKILL, args.oracle_contract)
    commit = baseline_commit(SKILL, args.oracle_contract)
    contract = args.oracle_contract or SKILL / "contract"
    oracle_sha = hashlib.sha256((contract / "oracle_env.txt").read_bytes()).hexdigest()
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="scad-oracle-") as temp:
        root = Path(temp)
        oracle = checkout_oracle(root, SKILL, commit, args.oracle_repo)
        key = root / "receipt.key"
        with os.fdopen(os.open(key, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as stream:
            stream.write(secrets.token_hex(32))
        env = dict(os.environ, SCAD_ENGINE="py", SCAD_PYTHON=sys.executable,
                   SCAD_MODELER_SCRIPTS=str(oracle / "scripts"),
                   SCAD_RECEIPT_KEY=str(key),
                   SCAD_MODELER_LOG_DIR=str(root / "validation-log"),
                   SCAD_INCIDENTS_LOCAL=str(root / "INCIDENTS.local.json"))
        env["PATH"] = os.pathsep.join((str(Path(sys.executable).parent), str(oracle / "scripts/bin"), env.get("PATH", "")))
        cases = []
        if args.suite in ("fixtures", "all"):
            (out / "fixtures").mkdir()
            cases.extend(fixture_jobs(oracle, out / "fixtures", args.fixture))
        if args.suite in ("corpus", "all"):
            (out / "corpus").mkdir()
            cases.extend(corpus_jobs(oracle, root, out / "corpus", HERE / "corpus_sync.sh"))
        if not cases:
            raise ValueError("no oracle cases selected")
        with ThreadPoolExecutor(max_workers=args.jobs) as pool:
            results = list(pool.map(lambda case: output_record(*case, env, args.timeout), cases))
    manifest = {
        "baseline_commit": commit, "oracle_env_sha256": oracle_sha,
        "when": datetime.now(timezone.utc).isoformat(), "cases": len(cases),
    }
    (out / "MANIFEST").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    for case, record in zip(cases, results):
        if record["timed_out"]:
            return 1
        if case[0].name == "fixtures" and record["exit"] != 0:
            return 1
        if case[0].name == "corpus" and (
            record["exit"] not in (0, 1, 2) or not record["new_validation_state"]
        ):
            return 1
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"capture_baseline: {error}", file=sys.stderr)
        sys.exit(2)
