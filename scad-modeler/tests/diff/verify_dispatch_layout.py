"""Check routed CLI paths and preserve pure shared Python helpers."""

import ast
from pathlib import Path
import re
import subprocess

SKILL = Path(__file__).resolve().parents[2]
ROOT = SKILL.parent
HELPERS = {"markers.py", "mesh_python.py", "scad_tessellation.py"}


def git(*args):
    return subprocess.check_output(["git", "-C", str(ROOT), *args])


manifest = (SKILL / "contract/oracle_env.txt").read_text(encoding="utf-8")
match = re.search(r"^baseline_commit ([a-f0-9]{7,40})$", manifest, re.MULTILINE)
if match is None:
    raise SystemExit("missing oracle commit")
ref = match[1]
names = git("ls-tree", "-r", "--name-only", ref, *[
    f"scad-modeler/{group}" for group in ("scripts", "gen", "hooks")
]).decode().splitlines()
names = [name for name in names if name.endswith(".py") and len(Path(name).parts) == 3]
shared = set()
routed = 0
for name in names:
    path = ROOT / name
    data = path.read_bytes()
    if path.name in HELPERS:
        if data != git("show", f"{ref}:{name}"):
            raise SystemExit(f"pure helper differs from oracle: {name}")
        shared.add(path.name)
    else:
        commands = [node.func.id for node in ast.walk(ast.parse(data))
                    if isinstance(node, ast.Call) and isinstance(node.func, ast.Name)]
        legacy = path.parent / "legacy" / path.name
        if len(data.splitlines()) > 10 or "dispatch" not in commands or not legacy.is_file():
            raise SystemExit(f"missing or malformed dispatcher: {name}")
        routed += 1
if shared != HELPERS or routed == 0:
    raise SystemExit("incomplete dispatcher inventory")
print(f"{routed} routed commands, {len(shared)} unchanged pure helpers.")
