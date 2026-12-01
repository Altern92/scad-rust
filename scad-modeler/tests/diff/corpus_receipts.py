"""Compare completed corpus receipts without claiming how they were produced."""

import json
from pathlib import Path
import re


GATE = re.compile(rb"^CHECK_RESULT [a-zA-Z0-9_]+=(?:PASS|FAIL|SKIP|INCONCLUSIVE|ADVISORY)$", re.M)
VERDICTS = {"PASS", "FAIL", "INCONCLUSIVE"}
COVERAGE = {"passed", "failed", "not_applicable", "inconclusive", "advisory"}


def read_json(path):
    value = json.loads(path.read_bytes())
    if not isinstance(value, dict):
        raise ValueError(f"{path}: expected an object")
    return value


def fingerprints(root):
    manifest = read_json(root / "MANIFEST")
    try:
        commit, digest = (manifest[key] for key in ("baseline_commit", "oracle_env_sha256"))
    except KeyError as error:
        raise ValueError(f"{root}: missing manifest field {error}") from error
    if not isinstance(commit, str) or not re.fullmatch(r"[0-9a-f]{7,40}", commit):
        raise ValueError(f"{root}: invalid baseline commit")
    if not isinstance(digest, str) or not re.fullmatch(r"[0-9a-f]{64}", digest):
        raise ValueError(f"{root}: invalid oracle environment digest")
    return commit, digest


def receipt(directory):
    summary = read_json(directory / "result.json")
    code = summary.get("exit")
    if not isinstance(code, int) or isinstance(code, bool) or code not in (0, 1, 2):
        raise ValueError(f"{directory}: unexpected validator exit {code!r}")
    if summary.get("timed_out") is not False or summary.get("new_validation_state") is not True:
        raise ValueError(f"{directory}: expected a completed, fresh validation receipt")
    state = read_json(directory / "validation_state.json")
    verdict = state.get("verdict")
    if not isinstance(verdict, str) or verdict not in VERDICTS:
        raise ValueError(f"{directory}: unknown validation verdict {verdict!r}")
    coverage = state.get("coverage")
    if not isinstance(coverage, dict) or set(coverage) != COVERAGE or any(
        type(count) is not int or count < 0 for count in coverage.values()
    ):
        raise ValueError(f"{directory}: invalid coverage counts")
    declarations = state.get("declarations")
    if not isinstance(declarations, dict) or any(
        not isinstance(value, str) or not re.fullmatch(r"[0-9a-f]{64}", value)
        for value in declarations.values()
    ):
        raise ValueError(f"{directory}: invalid declaration digests")
    output = (directory / "stdout").read_bytes().replace(b"\r\n", b"\n")
    lines = [line for line in output.splitlines() if line.startswith(b"CHECK_RESULT ")]
    if not lines or any(not GATE.fullmatch(line) for line in lines):
        raise ValueError(f"{directory}: missing or malformed CHECK_RESULT lines")
    gates = [line.decode("ascii") for line in lines]
    return {"exit": code, "verdict": verdict, "coverage": coverage,
            "declarations": declarations, "gates": gates}


def corpus_names(root):
    return {child.name for child in (root / "corpus").iterdir() if child.is_dir()}



def compare_receipts(name, oracle, candidate):
    differences = []
    for field in oracle:
        if oracle[field] != candidate[field]:
            before = json.dumps(oracle[field], ensure_ascii=False, sort_keys=True)
            after = json.dumps(candidate[field], ensure_ascii=False, sort_keys=True)
            differences.append((name, field, before, after))
    return differences


def compare_corpus(oracle: Path, candidate: Path):
    """Compare exit, verdict, coverage, declaration hashes and ordered gate output."""
    if oracle.resolve() == candidate.resolve():
        raise ValueError("oracle and candidate must be separate receipt sets")
    if fingerprints(oracle) != fingerprints(candidate):
        raise ValueError("receipt sets use different oracle commits or environments")
    names = corpus_names(oracle)
    if not names or names != corpus_names(candidate):
        raise ValueError("receipt sets must contain the same nonempty corpus")
    differences = []
    for name in sorted(names):
        left = receipt(oracle / "corpus" / name)
        right = receipt(candidate / "corpus" / name)
        differences.extend(compare_receipts(name, left, right))
    return len(names), differences
