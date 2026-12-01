#!/usr/bin/env python3
"""Regenerate the initial CLI/stdout/numeric contract from the pinned Python oracle.

Usage: python3 tests/tools/generate_contract.py --baseline PATH_TO_E42DF09_CLAUDE_SKILLS
Use --revision-file for a release contract. The baseline must contain
scad-modeler/ at the selected commit. No packages are installed or modified.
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


ROOT = Path(__file__).resolve().parents[2]
COMPONENTS = {
    "acceptance": "scripts/acceptance.py",
    "bore_candidates": "scripts/bore_candidates.py",
    **{name: f"scripts/{name}.py" for name in (
        "check_assumptions check_attachment check_behavior check_bore_reachability "
        "check_collisions check_connectivity check_dependencies check_dimensions "
        "check_fasteners check_features check_intake check_joint_graph check_limits "
        "check_margin_provenance check_param_context check_plan check_printability "
        "check_proportions check_rules check_scad_lint check_sensitivity "
        "check_service_envelope check_silhouette check_strength "
        "check_subfeature_overlap check_topology doctor env_gate incidents "
        "motion_sweep selftest validation_log"
    ).split()},
    "emit_part": "gen/emit_part.py",
}
CHILD = r'''
import argparse, json, runpy, sys
from pathlib import Path
sys.path.insert(0, str(Path(sys.argv[1]).resolve().parent))
class StopAtParse(Exception): pass
def collect(parser):
    rows=[]
    for a in parser._actions:
        choices = list(a.choices) if isinstance(a,argparse._SubParsersAction) else a.choices
        rows.append({"opts":a.option_strings, "dest":a.dest, "nargs":a.nargs,
          "default":a.default, "required":a.required, "choices":choices,
          "type":getattr(a.type,"__name__",None), "action":a.__class__.__name__})
        if isinstance(a,argparse._SubParsersAction):
            for name, child in a.choices.items():
                rows.extend({**r,"subcommand":name} for r in collect(child))
    return rows
def stop(self,*args,**kwargs):
    print(json.dumps(collect(self), default=str))
    raise StopAtParse
argparse.ArgumentParser.parse_args=stop
argparse.ArgumentParser.parse_known_args=stop
try: runpy.run_path(sys.argv[1],run_name="__main__")
except StopAtParse: pass
'''


def write_tsv(path: Path, columns: list[str], rows: list[dict[str, object]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=columns, delimiter="\t", lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def cli_rows(baseline: Path, python: str, components: dict[str, str]) -> list[dict[str, object]]:
    out = []
    for component, rel in components.items():
        script = baseline / rel
        if not script.is_file():
            raise RuntimeError(f"baseline script missing: {script}")
        proc = subprocess.run([python, "-c", CHILD, str(script)], text=True, capture_output=True,
                              cwd=script.parent)
        if proc.returncode or not proc.stdout.strip():
            raise RuntimeError(f"argparse introspection failed for {component}: {proc.stderr[-1200:]}")
        actions = json.loads(proc.stdout.splitlines()[-1])
        if not actions:
            raise RuntimeError(f"no argparse actions found for {component}")
        for a in actions:
            options = a["opts"] or [a["dest"]]
            for option in options:
                default = a["default"]
                out.append({
                    "component": component,
                    "option": option,
                    "dest": a["dest"],
                    "type": a["type"] or "",
                    "action": a["action"],
                    "nargs": json.dumps(a["nargs"]),
                    "default": json.dumps(
                        "<scad-modeler>" + default[len(str(baseline)):] if isinstance(default, str) and default.startswith(str(baseline)) else default,
                        ensure_ascii=False, sort_keys=True),
                    "required": str(bool(a["required"])).lower(),
                    "choices": json.dumps(a["choices"], ensure_ascii=False, sort_keys=True),
                    "subcommand": a.get("subcommand", ""),
                })
    return out


def grep_patterns(baseline: Path) -> tuple[list[dict[str, object]], list[str]]:
    """Extract constant grep patterns from test shell scripts, retaining source/mode.

    This is intentionally a narrow shell-token parser. Dynamic patterns, -f/-e
    forms, and multiline commands are reported as uncovered instead of guessed.
    Numeric identifiers stay literal; this table is never fed to number masking.
    """
    rows, uncovered = [], []
    tests = baseline / "tests"
    for file in sorted(tests.rglob("*.sh")):
        rel = file.relative_to(baseline).as_posix()
        for lineno, line in enumerate(file.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
            try:
                tokens = shlex.split(line, comments=True, posix=True)
            except ValueError:
                continue
            for i, token in enumerate(tokens):
                if token != "grep":
                    continue
                flags, j, pattern = "", i + 1, None
                while j < len(tokens):
                    cur = tokens[j]
                    if cur == "<<<":
                        # A here-string supplies grep input; it is not the pattern.
                        j += 2
                        continue
                    if cur == "--":
                        j += 1
                        break
                    if cur.startswith("-") and cur != "-":
                        if cur in ("-e", "--regexp", "-f", "--file"):
                            uncovered.append(f"{rel}:{lineno}: grep {cur} form")
                            pattern = None
                            break
                        if cur.startswith("--regexp="):
                            pattern = cur.partition("=")[2]
                            break
                        flags += cur[1:]
                        j += 1
                        continue
                    break
                if pattern is None and j < len(tokens) and not (tokens[j].startswith("-") and tokens[j] != "-"):
                    pattern = tokens[j]
                if pattern is None:
                    continue
                if "`" in pattern or re.search(r"\$(?:[A-Za-z_{(])", pattern):
                    uncovered.append(f"{rel}:{lineno}: dynamic grep pattern")
                    continue
                mode = "E" if "E" in flags else "F" if "F" in flags else "BRE"
                review = "preserve_numeric_tokens" if any(s in pattern for s in ("R-", "P[0-9", "[0-9]", "\\d")) else "literal_assertion"
                rows.append({"source": rel, "line": lineno, "mode": mode, "flags": flags,
                             "ignore_case": str("i" in flags).lower(),
                             "pattern": pattern, "review": review})
    # Preserve test occurrence order deterministically; duplicate assertions can
    # signal distinct fixture intent and are therefore not collapsed.
    if uncovered:
        print("Unparsed grep forms (inspect before extending extraction):", file=sys.stderr)
        print("\n".join(uncovered[:80]), file=sys.stderr)
    return rows, uncovered


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--baseline", type=Path, default=Path.home() / "Github/Claude_Code_SCAD_Skill/claude_skills")
    ap.add_argument("--python", help="override interpreter recorded in contract/oracle_env.txt")
    ap.add_argument("--revision-file", type=Path, help="commit.txt from a release contract")
    args = ap.parse_args()
    output_dir = ROOT / "contract"
    components = COMPONENTS.copy()
    expected = "e42df09"
    if args.revision_file:
        revision = args.revision_file.resolve()
        expected = revision.read_text(encoding="utf-8").strip()
        if not re.fullmatch("[0-9a-f]{40}", expected):
            ap.error("release commit.txt must contain a full commit SHA")
        output_dir = revision.parent
        for name in ("check_assembly_sequence", "check_fits", "check_metal_strength",
                     "check_relations", "check_stackup", "slicer_oracle"):
            components[name] = f"scripts/{name}.py"
    baseline = args.baseline.expanduser().resolve() / "scad-modeler"
    rev = subprocess.check_output(["git", "-C", str(baseline.parent), "rev-parse", "HEAD"], text=True).strip()
    if not rev.startswith(expected):
        raise SystemExit(f"expected pinned baseline {expected}, got {rev} at {baseline.parent}")
    dirty = subprocess.check_output(
        ["git", "-C", str(baseline.parent), "status", "--porcelain", "--", "scad-modeler"],
        text=True,
    )
    if dirty.strip():
        raise SystemExit("oracle has modified or untracked scad-modeler files; use a clean pinned checkout")
    python = args.python or os.environ.get("SCAD_PYTHON")
    if not python:
        first = (ROOT / "contract/oracle_env.txt").read_text(encoding="utf-8").splitlines()[0]
        key, _, value = first.partition(" ")
        if key != "python" or not value:
            raise SystemExit("contract/oracle_env.txt must start with 'python <path>'")
        python = value
    cli = cli_rows(baseline, python, components)
    patterns, uncovered = grep_patterns(baseline)
    write_tsv(output_dir / "cli_defaults.tsv",
              ["component", "option", "subcommand", "dest", "type", "action", "nargs", "default", "required", "choices"], cli)
    write_tsv(output_dir / "stdout_patterns.tsv",
              ["source", "line", "mode", "flags", "ignore_case", "pattern", "review"], patterns)
    # The extraction intentionally refuses dynamic patterns; keep their locations
    # in-tree so a later reviewer can add a hand-reviewed assertion if needed.
    write_tsv(output_dir / "stdout_patterns_uncovered.tsv",
              ["source", "reason"],
              [{"source": line.split(": ", 1)[0], "reason": line.split(": ", 1)[1]}
               for line in uncovered])
    write_tsv(output_dir / "numeric_tol.tsv",
              ["checker", "pattern", "abs", "rel"],
              [{"checker": "*", "pattern": "*", "abs": "1e-6", "rel": "1e-6"}])
    print(f"baseline={rev} cli_rows={len(cli)} stdout_assertions={len(patterns)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
