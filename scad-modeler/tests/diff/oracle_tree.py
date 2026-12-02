"""Build a disposable checkout of the exact Python behavior oracle."""

from __future__ import annotations

from importlib.metadata import PackageNotFoundError, version
import os
from pathlib import Path
import subprocess
import sys


def baseline_commit(skill: Path, contract: Path | None = None):
    if contract is not None:
        commit_file = contract / "commit.txt"
        commit = commit_file.read_text(encoding="utf-8").strip()
        if len(commit) != 40 or set(commit) - set("0123456789abcdef"):
            raise ValueError(f"{commit_file}: expected a full commit SHA")
        return commit
    config = skill / "contract/oracle_env.txt"
    for line in config.read_text(encoding="utf-8").splitlines():
        key, _, value = line.partition(" ")
        if key == "baseline_commit" and 7 <= len(value) <= 40 and set(value) <= set("0123456789abcdef"):
            return value
    raise ValueError(f"{config}: missing or malformed baseline_commit")


def checkout_oracle(root: Path, skill: Path, commit: str, repository: Path | None = None):
    archive = root / "oracle.tar"
    with archive.open("wb") as stream:
        subprocess.run(
            ["git", "-c", "core.autocrlf=false", "-C", str(repository if repository is not None else skill.parent),
             "archive", commit],
            stdout=stream, check=True, timeout=60,
        )
    oracle = root / "oracle"
    oracle.mkdir()
    subprocess.run(["tar", "-xf", str(archive), "-C", str(oracle)], check=True, timeout=60)
    return oracle / "scad-modeler"


def verify_oracle_environment(skill: Path, contract: Path | None = None):
    config = (contract if contract is not None else skill / "contract") / "oracle_env.txt"
    openscad = os.environ.get("OPENSCAD", "openscad")
    release = subprocess.check_output([openscad, "--version"], stderr=subprocess.STDOUT,
                                      text=True, timeout=15).strip()
    for line in config.read_text(encoding="utf-8").splitlines():
        if line.startswith("python "):
            expected = line[7:]
            if expected.startswith("Python "):
                actual = subprocess.check_output([sys.executable, "--version"], text=True, timeout=15).strip()
                if actual != expected:
                    raise ValueError(f"Python version changed: {actual!r}, expected {expected!r}")
            else:
                executable = Path(os.environ.get("SCAD_PYTHON") or expected).absolute()
                if executable != Path(sys.executable).absolute():
                    raise ValueError(f"run with the pinned interpreter: {executable}")
        if line.startswith("openscad ") and line[9:] != release:
            raise ValueError(f"OpenSCAD version changed: {release!r}, expected {line[9:]!r}")
        name, separator, expected = line.partition("==")
        if separator:
            try:
                actual = version(name)
            except PackageNotFoundError as error:
                raise ValueError(f"oracle dependency missing: {name}") from error
            if actual != expected:
                raise ValueError(f"oracle dependency changed: {name} {actual}, expected {expected}")
