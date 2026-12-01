#!/usr/bin/env python3
"""Record observed checker exit codes from a pinned fixture suite.

Usage: gen_contract.py exit-codes [--baseline PATH] [--fixture NAME ...] [-o PATH]
The recorder runs each selected original run_test.sh and intercepts its python3
checker invocations. Fixture test status is not substituted for checker status.
By default all original fixtures run; --fixture selects a reproducible subset.
"""
from __future__ import annotations

import argparse
import csv
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[2]
KNOWN = {
    "acceptance", "bore_candidates", "check_assumptions", "check_attachment",
    "check_behavior", "check_bore_reachability", "check_collisions",
    "check_connectivity", "check_dependencies", "check_dimensions",
    "check_fasteners", "check_features", "check_intake", "check_joint_graph",
    "check_limits", "check_margin_provenance", "check_param_context", "check_plan",
    "check_printability", "check_proportions", "check_rules", "check_scad_lint",
    "check_sensitivity", "check_service_envelope", "check_silhouette",
    "check_strength", "check_subfeature_overlap", "check_topology", "doctor",
    "env_gate", "incidents", "motion_sweep", "selftest", "stl_extent",
    "validation_log",
}

RELEASE_CHECKERS = {
    "check_assembly_sequence", "check_fits", "check_metal_strength",
    "check_relations", "check_stackup", "receipt_sign", "slicer_oracle",
}

# Executed by the python3 shim. Non-checker Python calls still use the pinned
# interpreter but are deliberately not written as exit-code contract rows.
RECORDER = r'''#!/usr/bin/env python3
import json, os, subprocess, sys
from pathlib import Path
args = sys.argv[1:]
# Keep sys.executable equal to the wrapper path (argv[0]) for fixtures that
# assert which interpreter the validation script selected, while executing the
# pinned oracle binary via Popen's explicit executable.
child_env = os.environ.copy()
invoked = Path(sys.argv[0])
inside_venv = (invoked.parent.parent / "pyvenv.cfg").is_file()
if inside_venv:
    # Preserve deliberately isolated test interpreters (e.g. env-gate tests).
    child_env.pop("PYTHONHOME", None)
    child_env.pop("PYTHONPATH", None)
else:
    child_env["PYTHONHOME"] = os.environ["SCAD_ORACLE_BASE_PREFIX"]
    extra_pythonpath = child_env.get("PYTHONPATH", "")
    child_env["PYTHONPATH"] = os.pathsep.join(
        part for part in (extra_pythonpath, os.environ["SCAD_ORACLE_SITECUSTOMIZE"],
                          os.environ["SCAD_ORACLE_SITE"]) if part
    )
    child_env["SCAD_ORACLE_VENV_PREFIX"] = os.environ["SCAD_ORACLE_VENV_PREFIX"]
    child_env["SCAD_ORACLE_BASE_PREFIX"] = os.environ["SCAD_ORACLE_BASE_PREFIX"]
    child_env["SCAD_ORACLE_PY"] = os.environ["SCAD_ORACLE_PY"]
rc = subprocess.run([sys.argv[0], *args], executable=os.environ["SCAD_ORACLE_PY"],
                    env=child_env).returncode
script = args[0] if args else ""
base = os.environ["SCAD_ORACLE_SCRIPTS"]
try:
    full = os.path.realpath(script)
    root = os.path.realpath(base) + os.sep
    rel = os.path.relpath(full, root)
except Exception:
    rel = ""
if rel.startswith("../") or not rel.endswith(".py"):
    sys.exit(rc)
name = os.path.basename(rel)[:-3]
known = set(os.environ["SCAD_CONTRACT_COMPONENTS"].split())
if name in known:
    with open(os.environ["SCAD_EXIT_LOG"], "a", encoding="utf-8") as f:
        f.write(json.dumps({"checker": name, "args": args[1:], "exit": rc,
                            "cwd": os.getcwd()}, ensure_ascii=False) + "\n")
sys.exit(rc)
'''


def oracle_paths(baseline_arg: Path, expected: str) -> tuple[Path, str]:
    parent = baseline_arg.expanduser().resolve()
    if parent.name == "scad-modeler":
        modeler = parent
        parent = parent.parent
    else:
        modeler = parent / "scad-modeler"
    if not modeler.is_dir():
        raise SystemExit(f"baseline scad-modeler missing: {modeler}")
    rev = subprocess.check_output(
        ["git", "-C", str(parent), "rev-parse", "HEAD"], text=True
    ).strip()
    if not rev.startswith(expected):
        raise SystemExit(f"expected pinned baseline {expected}, got {rev} at {parent}")
    return modeler, rev


def python_from_manifest() -> str:
    first = (ROOT / "contract/oracle_env.txt").read_text(encoding="utf-8").splitlines()[0]
    key, _, value = first.partition(" ")
    if key != "python" or not value or not Path(value).is_file():
        raise SystemExit("contract/oracle_env.txt must start with an available 'python <path>'")
    return value


def fixtures(modeler: Path, names: list[str] | None) -> list[Path]:
    all_dirs = sorted(p for p in (modeler / "tests/fixtures").iterdir()
                      if p.is_dir() and (p / "run_test.sh").is_file())
    if not all_dirs:
        raise SystemExit(f"no runnable fixtures in {modeler}")
    if not names:
        return all_dirs
    by_name = {p.name: p for p in all_dirs}
    missing = sorted(set(names) - set(by_name))
    if missing:
        raise SystemExit("fixture(s) without run_test.sh: " + ", ".join(missing))
    # Preserve user selection order; repeated selections do not duplicate work.
    return [by_name[n] for n in dict.fromkeys(names)]


def normalize_args(
    args: list[str], cwd: Path, fixture_root: Path, oracle_root: Path | None = None
) -> str:
    normalized = []
    roots = [(cwd.resolve(), "<fixture>"), (fixture_root.resolve(), "<fixtures>")]
    if oracle_root is not None:
        roots.append((oracle_root.resolve(), "<oracle>"))
    for arg in args:
        # mktemp roots are deliberately variable between generator runs. Keep
        # their internal relative suffix while removing the host/random prefix.
        arg = re.sub(r"^/(?:private/)?var/folders/[^/]+/[^/]+/T/tmp\.[^/]+",
                     "<tmp>", arg)
        arg = re.sub(r"^/tmp/tmp[^/]+", "<tmp>", arg)
        temp_root = re.escape(str(Path(tempfile.gettempdir()).resolve()))
        arg = re.sub(rf"^{temp_root}/tmp\.[^/]+", "<tmp>", arg)
        p = Path(arg)
        if p.is_absolute():
            resolved = p.resolve()
            for root, tag in roots:
                if resolved.is_relative_to(root):
                    arg = tag + "/" + resolved.relative_to(root).as_posix()
                    break
        normalized.append(arg)
    return shlex.join(normalized)


def build_coverage(modeler: Path, runs_path: Path) -> list[dict[str, str]]:
    """Separate fixture harness results from helpers and generated fake commands."""
    rows: list[dict[str, str]] = []
    with runs_path.open(encoding="utf-8", newline="") as f:
        runs = list(csv.DictReader(f, delimiter="\t"))
    run_by_name = {row["fixture"]: row for row in runs}
    for run in runs:
        rows.append({
            "fixture": run["fixture"],
            "subject": "",
            "kind": "fixture-harness",
            "result": run["status"],
            "evidence": f"run_test.sh; harness_exit={run['harness_exit']}; "
                        f"recorded_checker_cli_calls={run['checker_cli_calls']}",
        })
        if run["checker_cli_calls"] == "0":
            rows.append({
                "fixture": run["fixture"], "subject": "", "kind": "no-checker-cli",
                "result": "NO_PROCESS_EXIT_OBSERVED",
                "evidence": "fixture completed without a recorded checker script invocation",
            })

    # This fixture intentionally writes these invalid commands into a temporary
    # documentation copy and asks docs_match_code.py to reject the references.
    # They are generated references, not subprocess invocations or exit codes.
    generated = {
        "check_nonexistent": "generated fake script reference; docs_match_code.py must reject it",
        "check_dimensions --no-such-flag": "generated fake option reference; docs_match_code.py must reject it",
    }
    name = "skill_docs_match_code"
    fixture_file = modeler / "tests/fixtures" / name / "run_test.sh"
    if fixture_file.is_file() and name in run_by_name:
        lines = fixture_file.read_text(encoding="utf-8", errors="replace").splitlines()
        for subject, explanation in generated.items():
            needle = subject.split()[0]
            matches = [i for i, line in enumerate(lines, 1) if needle in line]
            for lineno in matches:
                rows.append({
                    "fixture": name,
                    "subject": subject,
                    "kind": "generated-documentation-command-reference",
                    "result": "NOT_EXECUTED",
                    "evidence": f"run_test.sh:{lineno}; {explanation}",
                })

    # Some fixtures call a checker helper by importing its module in an inline
    # Python program. Record that exercise separately from a CLI process exit.
    fixture_file = modeler / "tests/fixtures/collisions_tilted_contact/run_test.sh"
    if fixture_file.is_file() and "collisions_tilted_contact" in run_by_name:
        lines = fixture_file.read_text(encoding="utf-8", errors="replace").splitlines()
        for lineno, line in enumerate(lines, 1):
            if re.search(r"\bimport\s+check_collisions\s+as\s+\w+", line):
                run = run_by_name["collisions_tilted_contact"]
                rows.append({
                    "fixture": "collisions_tilted_contact",
                    "subject": "check_collisions.bounded_depth",
                    "kind": "python-import-helper",
                    "result": "FIXTURE_PASS" if run["status"] == "PASS" else "FIXTURE_FAIL",
                    "evidence": f"run_test.sh:{lineno}; inline Python calls imported helper; "
                                "no checker CLI process exit exists",
                })
    rows.sort(key=lambda row: (row["fixture"], row["kind"], row["subject"]))
    return rows


def collect(
    fixtures_to_run: list[Path], scripts: Path, python: str, components: set[str],
    oracle_root: Path | None = None,
) -> tuple[list[dict[str, str]], list[str], list[dict[str, str]]]:
    rows: list[dict[str, str]] = []
    no_cli_calls: list[str] = []
    runs: list[dict[str, str]] = []
    probe = subprocess.check_output(
        [python, "-c", "import site,sys; print(sys.base_prefix); print(sys.prefix); print(site.getsitepackages()[0])"],
        text=True,
    ).splitlines()
    if len(probe) != 3:
        raise RuntimeError("could not resolve oracle base prefix and site-packages")
    with tempfile.TemporaryDirectory(prefix="scad-exit-contract-") as temp:
        temp_path = Path(temp)
        shim = temp_path / "python3"
        shim.write_text(RECORDER.replace("#!/usr/bin/env python3", f"#!{sys.executable}", 1),
                        encoding="utf-8")
        shim.chmod(0o755)
        sitecustomize = temp_path / "oracle-sitecustomize"
        sitecustomize.mkdir()
        (sitecustomize / "sitecustomize.py").write_text(
            "import os, sys\n"
            "sys.prefix = sys.exec_prefix = os.environ['SCAD_ORACLE_VENV_PREFIX']\n"
            "sys.base_prefix = sys.base_exec_prefix = os.environ['SCAD_ORACLE_BASE_PREFIX']\n"
            "sys._base_executable = os.environ['SCAD_ORACLE_PY']\n",
            encoding="utf-8",
        )
        log = temp_path / "calls.jsonl"
        for fixture in fixtures_to_run:
            log.write_text("", encoding="utf-8")
            env = os.environ.copy()
            # semantic_mutants launches many nested fixture runs against copied
            # checker trees. Those are not source-oracle CLI observations, and
            # routing them through the recorder changes Python's environment
            # discovery in subprocesses (causing spurious BASELINE_RED results).
            # Run that harness with the pinned interpreter directly; it has no
            # direct checker invocation to record in exit_codes.tsv.
            python_path = str(temp_path) if fixture.name != "semantic_mutants" else str(Path(python).absolute().parent)
            env.update({
                "PATH": os.pathsep.join((python_path, str(scripts / "bin"), env.get("PATH", ""))),
                "SCAD_MODELER_SCRIPTS": str(scripts),
                # Keep the oracle's own resolver pointing at the real venv.
                # Direct `python3` calls still hit PATH's recorder; resolver-
                # sourced calls intentionally execute the pinned interpreter.
                "SCAD_PYTHON": python,
                "SCAD_ORACLE_PY": python,
                "SCAD_ORACLE_BASE_PREFIX": probe[0],
                "SCAD_ORACLE_VENV_PREFIX": probe[1],
                "SCAD_ORACLE_SITE": probe[2],
                "SCAD_ORACLE_SITECUSTOMIZE": str(sitecustomize),
                "SCAD_ORACLE_SCRIPTS": str(scripts),
                "SCAD_EXIT_LOG": str(log),
                "SCAD_CONTRACT_COMPONENTS": " ".join(sorted(components)),
            })
            proc = subprocess.run(["bash", "run_test.sh"], cwd=fixture, env=env,
                                  text=True, capture_output=True)
            calls = [json.loads(line) for line in log.read_text(encoding="utf-8").splitlines()
                     if line.strip()]
            output = (proc.stdout + proc.stderr).strip()
            if proc.returncode != 0:
                failure_dir = Path(tempfile.gettempdir()) / "scad-exit-contract-failures"
                failure_dir.mkdir(parents=True, exist_ok=True)
                (failure_dir / f"{fixture.name}.log").write_text(output + "\n", encoding="utf-8")
            runs.append({
                "fixture": fixture.name,
                "harness_exit": str(proc.returncode),
                "status": "PASS" if proc.returncode == 0 else "FAIL",
                "checker_cli_calls": str(len(calls)),
                "detail": output.splitlines()[0][:240].rstrip() if output else ("-" if oracle_root else ""),
            })
            if not calls:
                # Some fixtures exercise an imported helper from `python -` or
                # validate shell orchestration. No checker CLI row is invented.
                no_cli_calls.append(fixture.name)
                continue
            for call in calls:
                rows.append({
                    "checker": call["checker"],
                    "fixture": fixture.name,
                    "args": normalize_args(call["args"], fixture, fixture.parent, oracle_root),
                    "exit": str(call["exit"]),
                })
    rows.sort(key=lambda row: (row["checker"], row["fixture"], row["args"], row["exit"]))
    return rows, no_cli_calls, runs


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    sub = ap.add_subparsers(dest="command", required=True)
    ec = sub.add_parser("exit-codes")
    ec.add_argument("--python", help="override the oracle interpreter")
    ec.add_argument("--fixture", action="append", help="run only this fixture; repeatable")
    ec.add_argument("--all-fixtures", action="store_true",
                    help="explicitly run all fixtures (the default when --fixture is omitted)")
    em = sub.add_parser("exit-map", help="summarize observed codes per original Python component")
    em.add_argument("--input", type=Path)
    cv = sub.add_parser("coverage", help="report fixture harnesses and non-CLI/generated references")
    cv.add_argument("--runs", type=Path)
    for parser in (ec, em, cv):
        parser.add_argument("--baseline", type=Path,
                            default=Path.home() / "Github/Claude_Code_SCAD_Skill/claude_skills")
        parser.add_argument("--revision-file", type=Path,
                            help="commit.txt from a release contract, e42df09 when omitted")
        parser.add_argument("-o", "--output", type=Path)
    args = ap.parse_args()
    output_dir = ROOT / "contract"
    expected = "e42df09"
    if args.revision_file:
        revision_file = args.revision_file.resolve()
        expected = revision_file.read_text(encoding="utf-8").strip()
        if not re.fullmatch("[0-9a-f]{40}", expected):
            ap.error("release commit.txt must contain a full commit SHA")
        output_dir = revision_file.parent
    modeler, rev = oracle_paths(args.baseline, expected)
    filenames = {"exit-codes": "exit_codes.tsv", "exit-map": "exit_map.tsv", "coverage": "exit_fixture_coverage.tsv"}
    output = ROOT / args.output if args.output else output_dir / filenames[args.command]
    run_output = output_dir / "exit_fixture_runs.tsv"

    if args.revision_file and args.command in {"exit-map", "coverage"}:
        source = (args.input or output_dir / "exit_codes.tsv") if args.command == "exit-map" else (args.runs or run_output)
        stamp = (ROOT / source).parent / "exit_capture_commit.txt"
        if not stamp.is_file() or stamp.read_text(encoding="utf-8").strip() != rev:
            raise SystemExit(f"exit capture commit missing or invalid: {stamp}")
    if args.command == "coverage":
        runs = ROOT / args.runs if args.runs else run_output
        rows = build_coverage(modeler, runs)
        output.parent.mkdir(parents=True, exist_ok=True)
        with output.open("w", encoding="utf-8", newline="") as f:
            writer = csv.DictWriter(f, fieldnames=["fixture", "subject", "kind", "result", "evidence"],
                                    delimiter="\t", lineterminator="\n")
            writer.writeheader()
            writer.writerows(rows)
        print(f"baseline={rev} coverage_rows={len(rows)} output={output}")
        return 0

    if args.command == "exit-map":
        source = ROOT / args.input if args.input else output_dir / "exit_codes.tsv"
        observed: dict[str, set[str]] = {}
        with source.open(encoding="utf-8", newline="") as f:
            for row in csv.DictReader(f, delimiter="\t"):
                observed.setdefault(row["checker"], set()).add(row["exit"])
        if args.revision_file and not observed:
            raise SystemExit(f"no observed exits in {source}")
        components = sorted({p.stem for p in (modeler / "scripts").rglob("*.py")})
        components.extend(sorted(p.stem for p in (modeler / "gen").glob("*.py")))
        components.extend(sorted(p.stem for p in (modeler / "hooks").glob("*.py")))
        # K2 in 03_Sasajos_kontraktas.md is the classification authority. A
        # code that is observed but not classified there remains explicit UNKNOWN.
        degraded = {"check_collisions", "check_intake", "check_subfeature_overlap",
                    "check_printability", "motion_sweep", "doctor"}
        fail_one = {"check_assumptions", "check_connectivity", "check_dimensions",
                    "check_features", "check_plan", "check_service_envelope"}
        fail_three = {"check_attachment", "check_bore_reachability", "check_collisions",
                      "check_intake", "check_rules", "check_subfeature_overlap"}
        no_data = {"check_metal_strength", "check_relations", "check_stackup"} if args.revision_file else set()
        if args.revision_file:
            degraded.add("check_assembly_sequence")
            fail_three.update(no_data | {"check_assembly_sequence", "check_fits", "slicer_oracle"})
        rows = []
        for component in components:
            codes = sorted(observed.get(component, set()), key=lambda x: int(x) if x.isdigit() else 999)
            labels = []
            for code in codes:
                label = "UNKNOWN"
                if code == "0":
                    label = "PASS"
                elif code == "1" and component in fail_one:
                    label = "FAIL"
                elif code == "3" and component in fail_three:
                    label = "FAIL"
                elif code == "2" and component in no_data:
                    label = "SKIP"
                elif code == "2" and component in degraded:
                    label = "DEGRADED"
                elif code == "4":
                    label = "USAGE_RUNTIME_ERROR"
                elif code == "5" and component == "env_gate":
                    label = "ENV_ERROR"
                labels.append(f"{code}={label}")
            rows.append({
                "checker": component,
                "observed_codes": ",".join(codes) if codes else "-",
                "labels": ";".join(labels) if labels else "UNKNOWN",
                "unknown": "other codes unobserved" if codes else "all behavior unknown",
                "evidence": "exit_codes.tsv fixtures" if codes else "no captured fixture invocation",
            })
        output.parent.mkdir(parents=True, exist_ok=True)
        with output.open("w", encoding="utf-8", newline="") as f:
            writer = csv.DictWriter(f, fieldnames=["checker", "observed_codes", "labels", "unknown", "evidence"],
                                    delimiter="\t", lineterminator="\n")
            writer.writeheader()
            writer.writerows(rows)
        print(f"baseline={rev} components={len(rows)} mapped={sum(bool(r['observed_codes'] != '-') for r in rows)} "
              f"output={output}")
        return 0

    python = args.python or os.environ.get("SCAD_PYTHON") or python_from_manifest()
    selected = fixtures(modeler, args.fixture)
    if args.revision_file:
        for directory in {output.parent, run_output.parent}:
            (directory / "exit_capture_commit.txt").unlink(missing_ok=True)
    components = KNOWN | RELEASE_CHECKERS if args.revision_file else KNOWN
    oracle_root = modeler.parent if args.revision_file else None
    rows, no_cli_calls, runs = collect(selected, modeler / "scripts", python, components, oracle_root)
    if args.revision_file and not rows:
        raise SystemExit("no observed checker exits; release capture is empty")
    output.parent.mkdir(parents=True, exist_ok=True)
    with output.open("w", encoding="utf-8", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=["checker", "fixture", "args", "exit"],
                                delimiter="\t", lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    with run_output.open("w", encoding="utf-8", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=["fixture", "harness_exit", "status",
                                               "checker_cli_calls", "detail"],
                                delimiter="\t", lineterminator="\n")
        writer.writeheader()
        writer.writerows(runs)
    failures = sum(r["status"] == "FAIL" for r in runs)
    if args.revision_file and failures == 0:
        for directory in {output.parent, run_output.parent}:
            (directory / "exit_capture_commit.txt").write_text(f"{rev}\n", encoding="utf-8")
    scope = "selected" if args.fixture else "all"
    print(f"baseline={rev} scope={scope} fixtures={len(selected)} invocations={len(rows)} "
          f"fixtures_without_checker_cli={len(no_cli_calls)} "
          f"fixture_harness_failures={failures} "
          f"output={output}; run-report={run_output}")
    if no_cli_calls:
        print("No direct checker CLI invocation (no row emitted): " + ", ".join(no_cli_calls))
    return int(bool(args.revision_file and failures))


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, RuntimeError, subprocess.SubprocessError) as exc:
        print(f"gen_contract: {exc}", file=sys.stderr)
        raise SystemExit(1)
