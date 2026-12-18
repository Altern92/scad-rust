# Sandboxed validator

Build the shared OpenSCAD/BOSL2/Gmsh runtime once, then build the validator image:

```sh
docker build -t scad-rust-validator-runtime --target runtime -f scripts/linux-runner/Dockerfile .
docker build -t scad-rust-validator:local -f scripts/validator/Dockerfile .
scripts/validator/run.sh ./project --key /secure/validator/receipt.key --out ./validator-out
```

The operator who controls the validator host holds the receipt key. Keep it in a host file with mode `0400`, outside
the submitted project and outside the agent's environment. The first container has no key mount and no access to the
shared output directory. The host creates a mode-`0700` private staging directory and mounts it at `/private`. The
container refuses any symlink or multiply-linked regular file anywhere in the submitted project, copies the regular
files into `/scratch/project`, removes any copied project `build/`, creates a fresh real `/scratch/project/build`,
then creates a scratch-only throwaway receipt key and runs validation there. It copies result JSON and any validation
state from `/scratch/project/build/.validation_state.json` into `/private`; a project-supplied state file cannot reach
this step. If a state file is present, the second container refuses it unless it is a regular non-symlink file in
`/private`, then signs it with the real key. Only after signing are the state and results moved into the shared output
directory. If validation produced no state file, nothing is signed. That step runs only
`scad-check receipt-sign sign` and does not execute project code. The key is mounted read-only only in this signing
step. The agent can submit a project
directory and receive result JSON and signed receipt; it cannot read the key or run networked code during validation.

The wrapper runs the container as the invoking non-root host UID/GID so that the mode-`0400` key and output folder
remain usable without broadening their permissions. The image also defines a non-root `validator` account. Never pass
`--allow-shell-gates` to the first, untrusted validation step.

The signed receipt is verified by the existing `scad-check receipt-sign verify` command, implemented in
`scad-modeler/rust/crates/scad-checks/src/receipt_sign.rs`. The validator's `--all` run also checks its receipt
when it consumes prior validation state.

| Limit | Default | Control |
|---|---:|---|
| Network | Disabled | Fixed: `--network none` |
| CPU | 2 cores | `VALIDATOR_CPUS` |
| RAM | 4 GiB | `VALIDATOR_MEMORY` |
| Processes | 256 pids | `VALIDATOR_PIDS` |
| Container filesystem | Read-only | Fixed: `--read-only` |
| Scratch | 4 GiB tmpfs | Fixed: `/scratch` tmpfs |
| Temp | 64 MiB tmpfs, noexec | Fixed: `/tmp` (xvfb-run needs it); `HOME=/scratch` |

Results are copied to the host `--out` directory (default `./validator-out`). Docker bind mount for this output
directory is writable so the result JSON and receipt can leave the container. A compromised validator host or access
to its Docker daemon defeats these protections; Docker daemon access is effectively root access.

This setup also does not protect against bugs in the kernel, Docker, OpenSCAD, Gmsh, or `scad-check`, nor against
resource use within the configured limits. Keep the validator host and its Docker installation under operator control.
