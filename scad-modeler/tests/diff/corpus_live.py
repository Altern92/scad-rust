"""Run both validators on writable copies of a single corpus snapshot."""

from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import shlex
import signal
import subprocess
import sys

from corpus_receipts import compare_receipts, receipt


HERE = Path(__file__).resolve().parent


def capture_corpus_case(command, case, output, env, timeout):
    output.mkdir(parents=True)
    state = case / "build/.validation_state.json"
    before = state.read_bytes() if state.is_file() else None
    with (output / "stdout").open("wb") as stdout, (output / "stderr").open("wb") as stderr:
        with subprocess.Popen(command, cwd=case, env=env, stdout=stdout, stderr=stderr,
                              start_new_session=True) as process:
            try:
                code = process.wait(timeout=timeout)
            except subprocess.TimeoutExpired:
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                process.wait()
                code = None
    after = state.read_bytes() if state.is_file() else None
    fresh = after is not None and after != before
    if fresh:
        (output / "validation_state.json").write_bytes(after)
    metadata = {"exit": code, "timed_out": code is None, "new_validation_state": fresh}
    (output / "result.json").write_text(json.dumps(metadata) + "\n", encoding="utf-8")
    return metadata


def compare_live(root, oracle_skill, candidate_skill, candidate_engine, candidate_binary, jobs, timeout):
    snapshot = root / "corpus-snapshot"
    manifest = Path(os.environ.get("CORPUS_MANIFEST", HERE / "corpus.tsv"))
    sources = []
    for line in manifest.read_text(encoding="utf-8").splitlines():
        if not line or line.startswith("#"):
            continue
        path, mode = line.split("\t")
        sources.append((Path(path).expanduser().resolve().name, shlex.split(mode)))
    if not sources:
        raise ValueError("no corpus projects selected")
    subprocess.run(["bash", str(HERE / "corpus_sync.sh"), "--dest", str(snapshot)],
                   check=True, stdout=sys.stderr, timeout=timeout)
    candidate_cases = root / "corpus-candidate"
    candidate_cases.mkdir()
    subprocess.run(["rsync", "-a", f"{snapshot}/", f"{candidate_cases}/"], check=True, timeout=timeout)

    def run_side(name, args, label, trees, skill, engine, binary):
        env = {**os.environ, "SCAD_ENGINE": engine, "SCAD_PYTHON": sys.executable,
               "SCAD_MODELER_SCRIPTS": str(skill / "scripts"),
               "SCAD_MODELER_LOG_DIR": str(root / f"{label}-log" / name),
               "SCAD_INCIDENTS_LOCAL": str(root / f"{label}-incidents" / f"{name}.json")}
        env["PATH"] = str(Path(sys.executable).parent) + os.pathsep + env.get("PATH", "")
        env.pop("SCAD_CHECK_BIN", None)
        if binary is not None:
            env["SCAD_CHECK_BIN"] = str(binary)
        output = root / f"{label}-receipts" / name
        command = ["bash", str(skill / "scripts/validate_scad.sh"), *args]
        metadata = capture_corpus_case(command, trees / name, output, env, timeout)
        return output, metadata

    def pair(entry):
        name, args = entry
        left_dir, left_meta = run_side(name, args, "oracle", snapshot, oracle_skill, "py", None)
        right_dir, right_meta = run_side(name, args, "candidate", candidate_cases, candidate_skill,
                                         candidate_engine, candidate_binary)
        print(f"corpus/{name}: oracle={left_meta['exit']} candidate={right_meta['exit']}", file=sys.stderr)
        left = receipt(left_dir)
        try:
            right = receipt(right_dir)
        except (OSError, ValueError) as error:
            stderr = (right_dir / "stderr").read_text(encoding="utf-8", errors="replace")
            hint = next((line for line in stderr.splitlines() if line.startswith("_engine:")), "")
            return [(name, "candidate_receipt", repr(left_meta), f"{right_meta!r}: {error} {hint}".rstrip())]
        return compare_receipts(name, left, right)

    with ThreadPoolExecutor(max_workers=jobs) as pool:
        differences = [difference for group in pool.map(pair, sources) for difference in group]
    return len(sources), differences
