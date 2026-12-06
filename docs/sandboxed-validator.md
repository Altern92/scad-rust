# Sandboxed validator

Build the shared OpenSCAD/BOSL2/Gmsh runtime once, then build the validator image:

```sh
docker build -t scad-rust-validator-runtime --target runtime -f scripts/linux-runner/Dockerfile .
docker build -t scad-rust-validator:local -f scripts/validator/Dockerfile .
scripts/validator/run.sh ./project --key /secure/validator/receipt.key --out ./validator-out
```

The operator who controls the validator host holds the receipt key. Keep it in a host file with mode `0400`, outside
the submitted project and outside the agent's environment. Supply it with `--key`; the container sees it read-only at
`/run/secrets/receipt.key`, exposed to `scad-check` as `SCAD_RECEIPT_KEY`. The agent can submit a project directory
and receive the result JSON and signed receipt. It cannot read the key, alter the image's validation limits, or run
networked code during validation. The project is mounted read-only and copied to scratch before validation.

The wrapper runs the container as the invoking non-root host UID/GID so that the mode-`0400` key and output folder
remain usable without broadening their permissions. The image also defines a non-root `validator` account.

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
