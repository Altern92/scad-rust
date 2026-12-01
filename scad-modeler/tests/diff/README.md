# F0-07 migration notes

The routed entrypoints live in `scripts/legacy/`, `gen/legacy/`, and
`hooks/legacy/`. Their small original-path wrappers keep CLI names stable.
The dispatcher compiles legacy source with the original entrypoint as
`__file__`, so relative references to `references/`, `gen/schema.json`,
`kit/`, and the sibling `scripts/` tree keep their pre-migration meaning.

Three pure `scripts/` helper modules remain in place: `markers.py`,
`mesh_python.py`, and `scad_tessellation.py`. Existing checkers import their
functions directly; relocating them would require a separate compatibility
surface. Moved CLI modules that are also imported, such as `doctor` and
`validation_log`, export their legacy module namespace when imported and
dispatch only when run as a script. This is the intentional exception to the literal “every
`scripts/*.py` is a shim” wording in F0-07 AC-1.

`SCAD_ENGINE=diff` currently shadows only read-only `check_plan`. Other
commands use Python only in diff mode until the runner can isolate output files,
logs, and locks. Explicit `SCAD_ENGINE=rust` still fails with exit 5 when the
binary or command is unavailable. Automatic routing keeps unported commands on
Python because their IDs are not in `RUST_READY`.

Run `tests/diff/run_mutants.sh --all --engine py` for the 34 checker stub rows
and 31 semantic mutations. `semantic_mutants.py --legacy-dir` patches copied
legacy implementations while executing the public wrappers. The separate
`mutation_test.py` checks answer graders and does not patch checker sources, so
it does not need a legacy path.
