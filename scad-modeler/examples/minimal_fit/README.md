# minimal_fit

The smallest project that `scad-check validate --all` passes with exit 0 and no FAIL: a Ø10 peg in a hole with a
0.5 mm diametral clearance. Start new test or benchmark projects from a copy of it. The test
`example_minimal_fit_is_clean_and_each_agents_md_rule_is_load_bearing` (scad-check/tests/validate_cli.rs) keeps it
clean and shows that breaking any of rules 1-5 in the repository's AGENTS.md makes validate fail.
