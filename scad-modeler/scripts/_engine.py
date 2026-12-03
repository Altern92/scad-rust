#!/usr/bin/env python3
"""Standard-library dispatcher for the Python-to-Rust checker migration."""

import json
import os
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path


SCRIPTS = Path(__file__).resolve().parent
SKILL_ROOT = SCRIPTS.parent
RUST_READY = frozenset({"acceptance", "bore_candidates", "check_assembly_sequence", "check_assumptions", "check_attachment", "check_bore_reachability", "check_collisions", "check_connectivity", "check_dependencies", "check_dimensions", "check_features", "check_fits", "check_intake", "check_joint_graph", "check_limits", "check_margin_provenance", "check_metal_strength", "check_param_context", "check_plan", "check_proportions", "check_relations", "check_rules", "check_scad_lint", "check_sensitivity", "check_service_envelope", "check_silhouette", "check_stackup", "check_strength", "check_subfeature_overlap", "check_topology", "env_gate", "incidents", "receipt_sign", "stl_extent", "validation_log"})
# F0-06 pilot only: this checker is read-only. Keep shadow execution off for
# commands that may write files, logs, locks, or generated outputs.
DIFF_SAFE = frozenset({"bore_candidates", "check_assumptions", "check_bore_reachability", "check_dependencies", "check_dimensions", "check_features", "check_intake", "check_joint_graph", "check_margin_provenance", "check_param_context", "check_plan", "check_proportions", "check_relations", "check_scad_lint", "check_sensitivity", "check_service_envelope", "check_silhouette", "check_stackup", "check_strength", "check_topology", "stl_extent"})
RUST_READY |= {"check_drawing", "check_dynamics", "check_fea", "check_metal_dfm", "check_step"}
RUST_READY |= {"check_behavior", "check_fasteners", "check_printability", "gen_emit_part", "hook_scad_stop_gate", "motion_sweep"}


def _rust_bin():
    configured = os.environ.get("SCAD_CHECK_BIN")
    filename = "scad-check.exe" if os.name == "nt" else "scad-check"
    return Path(configured) if configured else SKILL_ROOT / "bin" / filename


def _rust_args(checker, command=None):
    if command is not None:
        return list(command)
    if checker.startswith("check_"):
        return ["check-" + checker.removeprefix("check_").replace("_", "-")]
    return [checker.replace("_", "-")]


def _load_namespace(checker, legacy_path=None, source_path=None, module_name="__main__"):
    legacy = Path(legacy_path) if legacy_path else SCRIPTS / "legacy" / (checker + ".py")
    source = Path(source_path) if source_path else SCRIPTS / (checker + ".py")
    if not legacy.is_file():
        print(f"_engine: Python implementation not found: {legacy}", file=sys.stderr)
        raise SystemExit(5)
    import_dir = str(source.resolve().parent)
    if import_dir not in sys.path:
        sys.path.insert(0, import_dir)
    namespace = {
        "__name__": module_name,
        "__file__": str(source.resolve()),
        "__package__": None,
        "__cached__": None,
        "__builtins__": __builtins__,
    }
    code = compile(legacy.read_bytes(), str(source.resolve()), "exec")
    exec(code, namespace)
    return namespace


def _python(checker, legacy_path=None, source_path=None):
    _load_namespace(checker, legacy_path=legacy_path, source_path=source_path)


def load_module(checker, *, legacy_path=None, source_path=None):
    """Expose a moved implementation as a module for existing internal imports."""
    source = Path(source_path) if source_path else SCRIPTS / (checker + ".py")
    return _load_namespace(checker, legacy_path=legacy_path, source_path=source_path,
                           module_name=source.stem)


def _missing_rust(checker, rust_command=None):
    binary = _rust_bin()
    if not binary.is_file() or not os.access(binary, os.X_OK):
        return f"Rust checker binary not found or not executable: {binary}"
    try:
        probe = subprocess.run([str(binary), "list"], capture_output=True, text=True,
                               check=False)
    except OSError as exc:
        return f"cannot run Rust checker binary: {exc}"
    if probe.returncode != 0:
        return f"Rust checker binary cannot list commands: {binary}"
    command = _rust_args(checker, rust_command)
    listed = probe.stdout.split()
    if any(part not in listed for part in command):
        return f"Rust checker subcommand not found: {' '.join(command)}"
    return None


def _diff_log_path():
    if path := os.environ.get("SCAD_ENGINE_DIFF_LOG"):
        return Path(path)
    if root := os.environ.get("SCAD_DEV_ROOT"):
        return Path(root) / "cache" / "state" / "engine_diff.jsonl"
    return Path.home() / ".claude" / "scad_modeler" / "engine_diff.jsonl"


def _diff(checker, legacy_path=None, source_path=None, rust_command=None):
    binary = _rust_bin()
    source = Path(source_path) if source_path else SCRIPTS / (checker + ".py")
    py_env = os.environ.copy()
    py_env["SCAD_ENGINE"] = "py"
    py = subprocess.run([sys.executable, str(source.resolve()), *sys.argv[1:]],
                        cwd=os.getcwd(), env=py_env, capture_output=True, text=True,
                        encoding="utf-8", errors="replace", check=False)
    try:
        rust = subprocess.run([str(binary), *_rust_args(checker, rust_command), *sys.argv[1:]],
                              cwd=os.getcwd(), env=os.environ.copy(), capture_output=True,
                              text=True, encoding="utf-8", errors="replace", check=False)
    except OSError as exc:
        rust = subprocess.CompletedProcess([], 5, "", f"_engine: {exc}\n")
    py_out = py.stdout
    rust_out = rust.stdout
    py_out = py_out.replace("\r\n", "\n")
    rust_out = rust_out.replace("\r\n", "\n")
    py_err = py.stderr.replace("\r\n", "\n")
    rust_err = rust.stderr.replace("\r\n", "\n")
    match = (py.returncode == rust.returncode and py_out == rust_out
             and py_err == rust_err)
    log_path = _diff_log_path()
    record = {
        "timestamp": datetime.now(timezone.utc).isoformat(),
        "checker": checker,
        "match": match,
        "python_runtime": sys.executable,
        "rust_runtime": str(binary),
        "python_exit": py.returncode,
        "rust_exit": rust.returncode,
        "python_stdout": py_out,
        "rust_stdout": rust_out,
        "python_stderr": py_err,
        "rust_stderr": rust_err,
    }
    try:
        log_path.parent.mkdir(parents=True, exist_ok=True)
        with log_path.open("a", encoding="utf-8") as stream:
            stream.write(json.dumps(record, ensure_ascii=False) + "\n")
    except OSError as exc:
        print(f"_engine: could not write diff record: {exc}", file=sys.stderr)
    sys.stdout.write(py_out)
    sys.stderr.write(py.stderr)
    raise SystemExit(py.returncode)


def dispatch(checker, *, legacy_path=None, source_path=None, rust_command=None):
    mode = os.environ.get("SCAD_ENGINE", "")
    if mode not in ("", "py", "rust", "diff"):
        print("_engine: SCAD_ENGINE must be py, rust, or diff", file=sys.stderr)
        raise SystemExit(4)
    if not mode:
        mode = "rust" if checker in RUST_READY else "py"
    if mode == "py":
        _python(checker, legacy_path=legacy_path, source_path=source_path)
        return
    if mode == "rust":
        missing = _missing_rust(checker, rust_command=rust_command)
        if missing:
            print(f"_engine: {missing}", file=sys.stderr)
            raise SystemExit(5)
        binary = str(_rust_bin())
        if checker in {"check_rules", "incidents"}:
            os.environ["SCAD_MODELER_SKILL_ROOT"] = str(SKILL_ROOT)
        argv = [binary, *_rust_args(checker, rust_command), *sys.argv[1:]]
        if os.name == "nt":
            # subprocess quotes Windows command-line arguments and waits for the exit status.
            raise SystemExit(subprocess.run(argv, check=False).returncode)
        os.execv(binary, argv)
    if checker not in DIFF_SAFE:
        print(f"_engine: diff shadow skipped for {checker}; using Python until outputs are isolated",
              file=sys.stderr)
        _python(checker, legacy_path=legacy_path, source_path=source_path)
        return
    _diff(checker, legacy_path=legacy_path, source_path=source_path,
          rust_command=rust_command)
