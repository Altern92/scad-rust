# Agent repair loop example

This example shows a small loop in which a model writes one OpenSCAD part, `scad-check validate --all` checks the resulting project, and the next model request receives only compact failure, inconclusive, or unverified lines and checker hints. It is an example workflow; it does not add a `scad-check` command.

The current 11 tasks are all cylindrical pin and bore fit exercises based on the repository's `minimal_fit` contract. Different diameters and lengths do not make them different mechanical categories: they do not check gear meshing, bearing standards, snap retention, screw strength, box walls, or bracket hole placement. Five hand-written sources (`shaft_guide.scad`, `screw_pilot.scad`, `hinge_pin.scad`, `bracket_boss.scad`, and `alignment_dowel.scad`) are checked against the fit contract; each must pass, and its 99 mm broken variant must fail. This task set is too repetitive to support a broad benchmark claim.

## Run one task

Requirements: POSIX `sh`, `curl` for a remote endpoint, `jq`, `scad-check`, and OpenSCAD. Set the checker path if needed:

```sh
export SCAD_CHECK_BIN=/path/to/scad-check
export LLM_API_KEY='...'
export LLM_BASE_URL='https://your-openai-compatible-endpoint.example/v1'
export LLM_MODEL='your-model-name'
./agent-loop.sh tasks/shaft_guide
```

`LLM_BASE_URL` is the API base URL without `/chat/completions`. Nebius Token Factory is one example of an OpenAI-compatible endpoint; its base URL is intentionally a placeholder and no account details are included. The API key is read only from `LLM_API_KEY` and is not placed in prompts, output, or `run.json`.

For offline use, set `LLM_CMD` to a local command that reads the chat-completions request JSON from stdin and writes a compatible response JSON to stdout. This is how the regression test exercises FAIL → feedback → PASS without a network request. `AGENT_LOOP_MAX_ROUNDS` defaults to 4 and is capped at 8. `AGENT_LOOP_MAX_REQUESTS` defaults to 8 and is capped at 16; retry attempts consume that same cap. `--no-feedback` makes one model request, then checks the result as the benchmark baseline. Each task writes `agent-loop-out/<task>/run.json` by default (or under `AGENT_LOOP_OUT_DIR`) with rounds, verdict findings, returned usage tokens, elapsed wall time, and request count. Task files are copied to a temporary work directory and remain unchanged.

## Benchmark and cost cap

```sh
./bench.sh --output /tmp/agent-loop-bench
```

Before doing any work, the benchmark prints its maximum number of requests using the per-run `AGENT_LOOP_MAX_REQUESTS` cap (default 8), including retries, for both baseline and repair runs. A real endpoint is refused unless `--i-accept-api-cost` is present. `LLM_CMD` is suitable for a free offline benchmark. The output directory receives Markdown and JSON summary tables and each run's JSON and log. Review the endpoint's own billing terms; token prices vary by provider and model.

No real endpoint has been run for this example. This is a small, repetitive curated set and a single-model loop, not evidence that LLMs generally improve CAD designs. The Markdown table reports each task's one-shot baseline verdict, repaired-loop verdict, and rounds used; `summary.json` contains the same values. A pass means the included checker gates passed for this project and geometry; it does not establish printability, real-world fit, strength, or performance beyond those checks.
