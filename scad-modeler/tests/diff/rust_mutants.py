"""Build native Rust mutants and require existing fixtures to reject them."""

from pathlib import Path
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile


SKILL = Path(__file__).resolve().parents[2]
TESTS = SKILL / "tests"


def rows(path):
    for line in path.read_text(encoding="utf-8").splitlines():
        if line and not line.startswith("#"):
            yield line.split("\t")


def build(workspace, target):
    subprocess.run(["cargo", "build", "--locked", "-q", "-p", "scad-check",
                    "--manifest-path", str(workspace / "Cargo.toml"), "--target-dir", str(target)],
                   check=True, timeout=900)
    return target / "debug/scad-check"


def wrapper(path, binary, command, call_log, stub=None):
    stub_actions = ""
    if stub is not None:
        if stub == 1:
            stub_actions += "  echo 'FAIL: stub rejects everything'\n"
        stub_actions += f"  exit {stub}\n"
    path.write_text(
        "#!/bin/sh\n"
        f"if [ \"${{1:-}}\" = {shlex.quote(command)} ]; then\n"
        f"  echo called >> {shlex.quote(str(call_log))}\n"
        f"{stub_actions}"
        "fi\n"
        f"exec {shlex.quote(str(binary))} \"$@\"\n",
        encoding="utf-8",
    )
    path.chmod(0o700)


def fixture(root, name, binary, command, stub=None):
    original = TESTS / "fixtures" / name
    if not (original / "run_test.sh").is_file():
        original = TESTS / "diff/mutation_fixtures" / name
    copied = root / "skill/tests/fixtures" / name
    if copied.exists():
        shutil.rmtree(copied)
    shutil.copytree(original, copied)
    executable, calls = root / "checker", root / "calls"
    calls.unlink(missing_ok=True)
    wrapper(executable, binary, command, calls, stub)
    script_root = root / "skill/scripts"
    engine_source = (SKILL / "scripts/_engine.py").read_text(encoding="utf-8")
    target = command.replace("-", "_")
    selected, count = re.subn(r"^RUST_READY = [^\n]+$", f"RUST_READY = frozenset({{{target!r}}})",
                              engine_source, count=1, flags=re.MULTILINE)
    if count != 1:
        raise ValueError("could not select the target checker in the isolated dispatcher")
    (script_root / "_engine.py").write_text(selected, encoding="utf-8")
    env = {**os.environ, "SCAD_ENGINE": "", "SCAD_MODELER_SCRIPTS": str(script_root),
           "SCAD_CHECK_BIN": str(executable), "SCAD_MUTANT_INNER": "1", "PYTHONDONTWRITEBYTECODE": "1"}
    env["PATH"] = str(Path(sys.executable).parent) + os.pathsep + env.get("PATH", "")
    run = subprocess.run(["bash", "run_test.sh"], cwd=copied, env=env,
                         capture_output=True, text=True, errors="replace", timeout=900)
    return run, calls.is_file()


def check_mutant(root, identifier, name, binary, command, baseline, stub=None):
    original, executed = fixture(root, name, baseline, command)
    if original.returncode != 0 or not executed:
        print(f"BASELINE_RED    {identifier} -> {name}", file=sys.stderr)
        sys.stderr.write(original.stdout + original.stderr)
        return False
    result, executed = fixture(root, name, binary, command, stub)
    output = result.stdout + result.stderr
    if not executed:
        verdict = "NOT_EXECUTED"
    elif result.returncode < 0 or any(marker in output for marker in (
        "panicked at", "command not found", "Rust checker subcommand not found",
    )):
        verdict = "CRASH"
    elif result.returncode == 0:
        verdict = "SURVIVED"
    else:
        verdict = "KILLED"
    print(f"{verdict:15s} {identifier} -> {name}", flush=True)
    return verdict == "KILLED"


def main(selector):
    stubs = list(rows(TESTS / "mutants.tsv"))
    native_stubs = TESTS / "diff/stub_mutants_rust.tsv"
    if native_stubs.is_file():
        for checker, fixture_name, *positive in rows(native_stubs):
            if positive:
                stubs.remove([checker, positive[0]])
            stubs.append([checker, fixture_name])
    semantics = list(rows(TESTS / "diff/semantic_mutants_rust.tsv"))
    commands = sorted({row[0] for row in stubs} | {row[1] for row in semantics})
    selected = commands if selector == "--all" else [selector]
    if set(selected) - set(commands):
        raise ValueError(f"no Rust mutation cases registered for {selector}")
    with tempfile.TemporaryDirectory(prefix="scad-rust-mutants-") as directory:
        root = Path(directory)
        target = root / "target"
        workspace = SKILL / "rust"
        baseline = root / "scad-check-baseline"
        shutil.copy2(build(workspace, target), baseline)
        implemented = set(subprocess.check_output([str(baseline), "list"], text=True, timeout=15).splitlines())
        names = {checker: checker.replace("_", "-") for checker in selected}
        missing = set(names.values()) - implemented
        if missing:
            raise ValueError(f"checker ports required: {', '.join(sorted(missing))}")
        shutil.copytree(SKILL, root / "skill", ignore=shutil.ignore_patterns(
            "baseline", "report", "__pycache__", "target", ".git", ".harness-git", "rust", "bin", "build",
        ))
        all_killed = []
        seen = set()
        for checker, name, *positive in stubs:
            if checker not in names:
                continue
            command = names[checker]
            all_killed.append(check_mutant(root, f"{checker}/stub-exit-0", name, baseline, command, baseline, 0))
            if checker not in seen:
                all_killed.append(check_mutant(root, f"{checker}/stub-exit-1", (positive or [name])[0],
                                               baseline, command, baseline, 1))
                seen.add(checker)
        for identifier, checker, relative, find, replace, name in semantics:
            if checker not in names:
                continue
            source = (workspace / relative).resolve()
            if not source.is_relative_to(workspace):
                raise ValueError(f"{identifier}: source is outside the Rust workspace")
            original = source.read_text(encoding="utf-8")
            if original.count(find) != 1:
                raise ValueError(f"{identifier}: expected a unique mutation site in {relative}")
            mutant = root / "mutant"
            if mutant.exists():
                shutil.rmtree(mutant)
            shutil.copytree(workspace, mutant, ignore=shutil.ignore_patterns("target", ".harness-git"))
            (mutant / relative).write_text(original.replace(find, replace, 1), encoding="utf-8")
            artifact = build(mutant, target)
            all_killed.append(check_mutant(root, identifier, name, artifact, names[checker], baseline))
        if not all_killed:
            raise ValueError("no mutation case ran")
        return int(not all(all_killed))


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1]))
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"rust_mutants: {error}", file=sys.stderr)
        sys.exit(2)
