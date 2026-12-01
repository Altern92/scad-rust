#!/usr/bin/env python3
"""P11 (2026-11-01): every script a skill doc names must exist, and every --flag
given after a `scripts/X` reference must appear in X's source. Uber's MCP registry
measured 9.93% of tool descriptions out of step with their code; this is that
check for our SKILL.md + references. Usage: docs_match_code.py REPO_ROOT"""
import glob, os, re, sys

root = sys.argv[1]
# Only this repo's skills: installed, ROOT is the shared skills dir with dozens of others.
SKILLS = ("openscad-cad", "scad-modeler", "openscad-organic", "insert-from-photo")
dirs = [os.path.join(root, s) for s in SKILLS if os.path.isdir(os.path.join(root, s))]
docs = [p for d in dirs for p in [os.path.join(d, "SKILL.md")] + glob.glob(os.path.join(d, "references", "*.md")) if os.path.isfile(p)]
code = {}
def implementation_path(path):
    """Inspect the implementation behind an entrypoint shim when it exists."""
    directory = os.path.dirname(path)
    if os.path.basename(directory) in ("scripts", "gen", "hooks"):
        legacy = os.path.join(directory, "legacy", os.path.basename(path))
        if os.path.isfile(legacy):
            return legacy
    return path

for d in dirs:
    for p in glob.glob(os.path.join(d, "**", "*.py"), recursive=True) + glob.glob(os.path.join(d, "**", "*.sh"), recursive=True):
        code.setdefault(os.path.basename(p), implementation_path(p))
for p in glob.glob(os.path.join(root, "scad-modeler", "scripts", "*")):  # the canonical copy wins
    code[os.path.basename(p)] = implementation_path(p)

bad = []
for d in docs:
    rel = os.path.relpath(d, root)
    for n, line in enumerate(open(d, encoding="utf-8"), 1):
        line = line.replace("\\n", " ")  # mermaid labels carry a literal \n
        for s in re.findall(r"(?<![\w/.-])([A-Za-z0-9_]+\.(?:py|sh))\b", line):
            if s not in code:
                bad.append(f"{rel}:{n}: names {s}, which is not in the repo")
        for m in re.finditer(r"scripts/([A-Za-z0-9_]+\.(?:py|sh))", line):
            if m.group(1) not in code:
                bad.append(f"{rel}:{n}: names scripts/{m.group(1)}, which is not in the repo")
                continue
            tail = re.split(r"[`|#;)]|&&|scripts/", line[m.end():])[0]  # up to the next command
            src = open(code[m.group(1)], encoding="utf-8").read()
            for f in re.findall(r"(?<![\w-])(--[a-z][a-z0-9-]*)", tail):
                if f not in src:
                    bad.append(f"{rel}:{n}: {m.group(1)} {f} -- flag not in {os.path.relpath(code[m.group(1)], root)}")
print("\n".join(bad) if bad else f"OK: {len(docs)} docs match the code")
sys.exit(1 if bad else 0)
