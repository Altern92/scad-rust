//! Job 188: the test suite itself must not pass for the wrong reason.
//! - render tests that skip when a tool is missing honour `SCAD_TEST_REQUIRE_TOOLS=1` (item 1),
//! - the `fast` CI job, which installs OpenSCAD, sets `SCAD_TEST_REQUIRE_TOOLS=1` (item 2),
//! - no wall-time ratio assertion in the warm validate test (item 3),
//! - shell fixtures require the exact FAIL exit code and a specific message, pass fixtures grep PASS (items 4, 5),
//! - scratch directories are not named by the process id alone (item 6).
//!
//! Every contract is checked on the real file and on a snippet of the old shape that must be rejected.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn fixtures_dir() -> PathBuf {
    repo_root().join("scad-modeler/tests/fixtures")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

// ---------------------------------------------------------------------------------------------
// Rust source scanning
// ---------------------------------------------------------------------------------------------

struct RustFn {
    name: String,
    is_test: bool,
    /// Lines of the function, from its `fn` line to its closing brace (inclusive).
    lines: Vec<String>,
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Functions of a rustfmt-formatted file: a function ends at the first `}` line with the `fn` line's indent.
fn functions(source: &str) -> Vec<RustFn> {
    let lines: Vec<&str> = source.lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        let rest = trimmed
            .strip_prefix("pub(crate) fn ")
            .or_else(|| trimmed.strip_prefix("pub fn "))
            .or_else(|| trimmed.strip_prefix("fn "));
        let Some(rest) = rest else { continue };
        let name: String = rest.chars().take_while(|c| is_ident(*c)).collect();
        if name.is_empty() {
            continue;
        }
        let indent = &line[..line.len() - trimmed.len()];
        let close = format!("{indent}}}");
        let end = lines[i..]
            .iter()
            .position(|l| l.trim_end() == close)
            .map_or(lines.len() - 1, |p| i + p);
        let mut is_test = false;
        let mut j = i;
        while j > 0 {
            j -= 1;
            let attr = lines[j].trim();
            if attr.starts_with("#[") || attr.starts_with("///") || attr.starts_with("//") {
                if attr == "#[test]" {
                    is_test = true;
                }
            } else {
                break;
            }
        }
        out.push(RustFn {
            name,
            is_test,
            lines: lines[i..=end].iter().map(|l| (*l).to_owned()).collect(),
        });
    }
    out
}

/// Lookups that decide whether an external tool (or the BOSL2 library) is present.
const TOOL_PROBES: &[&str] = &[
    "var_os(\"OPENSCAD\")",
    "var_os(\"GMSH\")",
    "var_os(\"SCAD_TEST_BOSL2\")",
    "Command::new(\"gmsh\")",
    "Command::new(\"openscad\")",
];

fn is_skip_return(line: &str) -> bool {
    let t = line.trim();
    t == "return;"
        || t == "return Ok(());"
        || t.ends_with("{ return; }")
        || t.contains("else { return")
}

fn calls(text: &str, name: &str) -> bool {
    let needle = format!("{name}(");
    text.match_indices(&needle).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(is_ident)
            && !text[..at].trim_end().ends_with("fn")
    })
}

/// Names of functions (from `sources`) whose body consults `SCAD_TEST_REQUIRE_TOOLS`.
fn require_tools_helpers(sources: &[String]) -> Vec<String> {
    sources
        .iter()
        .flat_map(|s| functions(s.as_str()))
        .filter(|f| {
            !f.is_test
                && f.lines
                    .iter()
                    .any(|l| l.contains("SCAD_TEST_REQUIRE_TOOLS"))
        })
        .map(|f| f.name)
        .collect()
}

/// Tests in `source` that probe for a tool and then `return` (skip) without consulting
/// `SCAD_TEST_REQUIRE_TOOLS`, directly or through one of `helpers`, before that return.
fn silent_tool_skips(source: &str, helpers: &[String]) -> Vec<String> {
    let mut silent = Vec::new();
    for test in functions(source).into_iter().filter(|f| f.is_test) {
        let Some(probe) = test
            .lines
            .iter()
            .position(|l| TOOL_PROBES.iter().any(|p| l.contains(p)))
        else {
            continue;
        };
        for (k, line) in test.lines.iter().enumerate().skip(probe) {
            if !is_skip_return(line) {
                continue;
            }
            let prefix = test.lines[..=k].join("\n");
            let gated = prefix.contains("SCAD_TEST_REQUIRE_TOOLS")
                || helpers.iter().any(|h| *h != test.name && calls(&prefix, h));
            if !gated {
                silent.push(test.name.clone());
                break;
            }
        }
    }
    silent
}

fn rs_files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path
                .file_name()
                .is_some_and(|n| n != "fixtures" && n != "data")
            {
                rs_files_under(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// (file relative to the crates dir, tests the task names at that site and that must keep their names)
const SKIP_SITES: &[(&str, &[&str])] = &[
    (
        "scad-check/tests/validate_cli.rs",
        &[
            "warm_gear_reduction_reuses_assembly_verdicts_and_preserves_records",
            "motion_sweep_cache_misses_when_the_resolved_bosl2_changes",
            "example_gear_reduction_validates_in_a_path_with_spaces",
            "since_plan_never_misses_changed_gear_reduction_checks",
        ],
    ),
    ("scad-check/tests/upstream_diagnostics_cli.rs", &[]),
    (
        "scad-check/tests/measurement_parity_cli.rs",
        &[
            "coarse_hole_fails_as_inscribed_polygon_and_fine_hole_passes",
            "localized_seat_obstruction_fails_and_clean_or_stepped_bores_pass",
            "rotated_plain_slab_is_not_accepted_as_attachment_feature",
        ],
    ),
    ("scad-check/tests/cswa_mass_cli.rs", &[]),
    ("scad-check/tests/repair_cli.rs", &[]),
    (
        "scad-checks/src/feature_discovery.rs",
        &["gear_reduction_keeps_its_two_five_mm_through_holes"],
    ),
    (
        "scad-check/tests/fea_gmsh.rs",
        &["check_fea_real_beam_when_gmsh_is_available"],
    ),
    (
        "scad-check/tests/exit_pairs_a.rs",
        &["selftest_pass_with_real_openscad_and_patterns"],
    ),
];

#[test]
fn tool_gated_render_tests_honour_scad_test_require_tools() {
    // Negative cases: the old shapes are reported, a helper-routed or asserted skip is not.
    let helper = "fn openscad_available() -> bool {\n    let banner = probe();\n    assert!(\n        banner || std::env::var(\"SCAD_TEST_REQUIRE_TOOLS\").as_deref() != Ok(\"1\"),\n        \"required\"\n    );\n    banner\n}\n".to_owned();
    let helpers = require_tools_helpers(std::slice::from_ref(&helper));
    assert_eq!(helpers, ["openscad_available"]);
    let old = "#[test]\nfn renders_a_part() {\n    let Some(openscad) = env::var_os(\"OPENSCAD\") else {\n        return;\n    };\n    run(openscad);\n}\n\n#[test]\nfn renders_with_bosl2() {\n    let (Some(openscad), Some(_libraries)) =\n        (env::var_os(\"OPENSCAD\"), env::var_os(\"SCAD_TEST_BOSL2\"))\n    else {\n        return;\n    };\n    run(openscad);\n}\n\n#[test]\nfn renders_with_gmsh() {\n    if !Command::new(\"gmsh\")\n        .arg(\"--version\")\n        .output()\n        .is_ok_and(|o| o.status.success())\n    {\n        eprintln!(\"SKIP\");\n        return;\n    }\n}\n";
    assert_eq!(
        silent_tool_skips(old, &helpers),
        ["renders_a_part", "renders_with_bosl2", "renders_with_gmsh"]
    );
    let new = "#[test]\nfn renders_a_part() {\n    if !openscad_available() {\n        return;\n    }\n    let openscad = env::var_os(\"OPENSCAD\").unwrap_or_else(|| \"openscad\".into());\n    run(openscad);\n}\n\n#[test]\nfn renders_with_gmsh() {\n    let gmsh = std::env::var_os(\"GMSH\").unwrap_or_else(|| \"gmsh\".into());\n    if !Command::new(&gmsh).arg(\"--version\").output().is_ok_and(|o| o.status.success()) {\n        assert!(\n            std::env::var(\"SCAD_TEST_REQUIRE_TOOLS\").as_deref() != Ok(\"1\"),\n            \"gmsh is required\"\n        );\n        return;\n    }\n}\n";
    assert!(silent_tool_skips(new, &helpers).is_empty());

    let crates = crates_dir();
    let mut problems = Vec::new();
    for (file, kept_names) in SKIP_SITES {
        let path = crates.join(file);
        let source = read(&path);
        let mut neighbours = Vec::new();
        rs_files_under(path.parent().unwrap(), &mut neighbours);
        let mut sources: Vec<String> = neighbours.iter().map(|p| read(p.as_path())).collect();
        sources.push(source.clone());
        let helpers = require_tools_helpers(&sources);
        for name in silent_tool_skips(&source, &helpers) {
            problems.push(format!(
                "{file}: {name} skips without SCAD_TEST_REQUIRE_TOOLS"
            ));
        }
        let tests: Vec<String> = functions(&source)
            .into_iter()
            .filter(|f| f.is_test)
            .map(|f| f.name)
            .collect();
        for name in *kept_names {
            if !tests.iter().any(|t| t == name) {
                problems.push(format!(
                    "{file}: test {name} is missing (tests must not be renamed)"
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

// ---------------------------------------------------------------------------------------------
// CI workflow
// ---------------------------------------------------------------------------------------------

/// The `fast` job installs OpenSCAD and sets `SCAD_TEST_REQUIRE_TOOLS` to 1 in its env.
fn fast_job_requires_tools(workflow_text: &str) -> Result<(), String> {
    let workflow: serde_norway::Value =
        serde_norway::from_str(workflow_text).map_err(|e| format!("YAML: {e}"))?;
    let job = workflow
        .get("jobs")
        .and_then(|j| j.get("fast"))
        .ok_or("no `fast` job")?;
    let runs = job
        .get("steps")
        .and_then(serde_norway::Value::as_sequence)
        .ok_or("`fast` has no steps")?
        .iter()
        .filter_map(|s| s.get("run").and_then(serde_norway::Value::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    if !runs.contains("openscad") {
        return Err("`fast` does not install OpenSCAD".into());
    }
    let value = job
        .get("env")
        .and_then(|e| e.get("SCAD_TEST_REQUIRE_TOOLS"))
        .ok_or("`fast` env has no SCAD_TEST_REQUIRE_TOOLS")?;
    let is_one = match value {
        serde_norway::Value::String(s) => s == "1",
        serde_norway::Value::Number(n) => n.as_u64() == Some(1),
        _ => false,
    };
    if is_one {
        Ok(())
    } else {
        Err(format!("SCAD_TEST_REQUIRE_TOOLS is {value:?}, not 1"))
    }
}

#[test]
fn ci_fast_job_sets_scad_test_require_tools() {
    let text = read(&repo_root().join(".github/workflows/ci-fast.yml"));
    let without = "jobs:\n  fast:\n    runs-on: ubuntu-latest\n    env:\n      SCAD_TEST_BOSL2: \"1\"\n    steps:\n      - run: ./openscad.AppImage --appimage-extract\n";
    assert!(
        fast_job_requires_tools(without).is_err(),
        "a fast job without the flag must be rejected"
    );
    let off = "jobs:\n  fast:\n    env:\n      SCAD_TEST_REQUIRE_TOOLS: \"0\"\n    steps:\n      - run: ./openscad.AppImage --appimage-extract\n";
    assert!(
        fast_job_requires_tools(off).is_err(),
        "SCAD_TEST_REQUIRE_TOOLS=0 must be rejected"
    );
    let with = "jobs:\n  fast:\n    env:\n      SCAD_TEST_REQUIRE_TOOLS: \"1\"\n    steps:\n      - run: ./openscad.AppImage --appimage-extract\n";
    assert_eq!(fast_job_requires_tools(with), Ok(()));
    assert_eq!(
        fast_job_requires_tools(&text),
        Ok(()),
        ".github/workflows/ci-fast.yml"
    );
}

// ---------------------------------------------------------------------------------------------
// Wall-time assertion in the warm validate test
// ---------------------------------------------------------------------------------------------

fn warm_test_problems(source: &str) -> Vec<&'static str> {
    let name = "warm_gear_reduction_reuses_assembly_verdicts_and_preserves_records";
    let Some(test) = functions(source)
        .into_iter()
        .find(|f| f.is_test && f.name == name)
    else {
        return vec![
            "test warm_gear_reduction_reuses_assembly_verdicts_and_preserves_records is missing",
        ];
    };
    let body = test.lines.join("\n");
    let mut problems = Vec::new();
    if body.contains("0.4 * cold_s") || body.contains("warm_s <=") {
        problems.push("wall-time ratio assertion warm_s <= 0.4 * cold_s is still present");
    }
    if !body.contains("VERDICT CACHED") {
        problems.push("the VERDICT CACHED reuse assertion was removed");
    }
    if !body.contains("assert_eq!(cold_result[\"records\"], warm_result[\"records\"])") {
        problems.push("the equal-records assertion was removed");
    }
    problems
}

#[test]
fn warm_validate_test_has_no_wall_time_ratio_assert_but_keeps_reuse_checks() {
    let old = "#[test]\nfn warm_gear_reduction_reuses_assembly_verdicts_and_preserves_records() {\n    assert!(warm_stdout.contains(&format!(\"VERDICT CACHED: {check} (assembly)\")));\n    assert_eq!(cold_result[\"records\"], warm_result[\"records\"]);\n    assert!(\n        warm_s <= 0.4 * cold_s,\n        \"slow\"\n    );\n}\n";
    assert_eq!(
        warm_test_problems(old).len(),
        1,
        "the old ratio assert must be reported"
    );
    let stripped = "#[test]\nfn warm_gear_reduction_reuses_assembly_verdicts_and_preserves_records() {\n    let x = 1;\n}\n";
    assert_eq!(
        warm_test_problems(stripped).len(),
        2,
        "dropping the reuse checks must be reported"
    );
    let source = read(&crates_dir().join("scad-check/tests/validate_cli.rs"));
    let problems = warm_test_problems(&source);
    assert!(problems.is_empty(), "validate_cli.rs: {problems:?}");
}

// ---------------------------------------------------------------------------------------------
// Shell fixtures
// ---------------------------------------------------------------------------------------------

/// Words that hold an exit status in the fixture scripts.
const STATUS_VARS: &[&str] = &[
    "$r ",
    "\"$r\" ",
    "$rc ",
    "\"$rc\" ",
    "$? ",
    "\"$?\" ",
    "$actual ",
    "\"$actual\" ",
];

/// Lines that accept any non-zero exit as the expected failure without grepping a message on that line.
fn any_nonzero_checks(script: &str) -> Vec<String> {
    script
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter(|line| {
            STATUS_VARS.iter().any(|v| {
                ["-ne 0", "-gt 0", "!= 0", "-ge 1"]
                    .iter()
                    .any(|op| line.contains(&format!("{v}{op}")))
            }) && !line.contains("grep")
        })
        .map(str::to_owned)
        .collect()
}

/// Lines that require exit 3 but grep no message on that line or the next two.
fn code_without_message(script: &str) -> Vec<String> {
    let lines: Vec<&str> = script.lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let requires_three = STATUS_VARS
            .iter()
            .any(|v| line.contains(&format!("{v}-eq 3")) || line.contains(&format!("{v}== 3")));
        if requires_three
            && !lines[i..lines.len().min(i + 3)]
                .iter()
                .any(|l| l.contains("grep"))
        {
            out.push((*line).to_owned());
        }
    }
    out
}

const STRICT_FAIL_FIXTURES: &[&str] = &[
    "p27_motion",
    "p27_features_dims",
    "p27_fasteners",
    "p27_behavior",
    "motion_declared_pair_still_swept",
    "motion_entry_without_drivers",
    "cache_attack_library_swap",
    "cache_attack_clock_skew",
];

#[test]
fn fail_fixtures_require_the_exact_exit_code_and_a_message() {
    let old = "run c3.json a.stl; [ $r -ne 0 ] || { echo \"AC-4b\" >&2; fail=1; }\n\
               j 1;  out=$(\"$SCAD_CHECK_BIN\" \"$M\" x 2>&1); [ $? -ne 0 ] || die \"PASS\"\n\
               [ \"$rc\" -ne 0 ] || { echo \"exited 0\" >&2; exit 1; }\n\
               fasten; [ \"$r\" -ne 0 ] || die \"fasteners\"\n";
    assert_eq!(
        any_nonzero_checks(old).len(),
        4,
        "the old any-non-zero shapes must be reported"
    );
    let with_message =
        "run desc.json a.stl; [ $r -ne 0 ] && grep -q \"interference\" <<< \"$o\" || fail=1\n";
    assert!(any_nonzero_checks(with_message).is_empty());
    assert_eq!(
        code_without_message("[ $r -eq 3 ] || { fail=1; }\n").len(),
        1
    );
    assert!(
        code_without_message("[ $r -eq 3 ] && grep -q \"clearance\" <<< \"$o\" || fail=1\n")
            .is_empty()
    );

    let mut problems = Vec::new();
    for fixture in STRICT_FAIL_FIXTURES {
        let script = read(&fixtures_dir().join(fixture).join("run_test.sh"));
        for line in any_nonzero_checks(&script) {
            problems.push(format!("{fixture}: accepts any non-zero exit: {line}"));
        }
        for line in code_without_message(&script) {
            problems.push(format!("{fixture}: exit 3 without a message grep: {line}"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Quoted patterns of grep lines; a pattern alternative that is a bare FAIL matches any failing check.
fn bare_fail_greps(script: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in script.lines().filter(|l| l.contains("grep")) {
        let mut quoted = Vec::new();
        for quote in ['"', '\''] {
            let parts: Vec<&str> = line.split(quote).collect();
            quoted.extend(parts.iter().skip(1).step_by(2).map(|s| (*s).to_owned()));
        }
        let bare = quoted.iter().any(|pattern| {
            pattern
                .split("\\|")
                .flat_map(|alt| alt.split('|'))
                .any(|alt| alt.trim().eq_ignore_ascii_case("FAIL"))
        });
        if bare {
            out.push(line.to_owned());
        }
    }
    out
}

#[test]
fn fail_fixture_greps_match_the_specific_check_line_not_a_bare_fail() {
    assert_eq!(
        bare_fail_greps("if ! grep -qi <<< \"$out\" \"undersiz\\|across.flat\\|FAIL\"; then\n")
            .len(),
        1
    );
    assert_eq!(
        bare_fail_greps("if ! grep -qiE <<< \"$out\" \"FAIL|mismatch\"; then\n").len(),
        1
    );
    assert!(bare_fail_greps("if ! grep -q <<< \"$out\" \"dimensions: FAIL\"; then\n").is_empty());

    let mut problems = Vec::new();
    for fixture in ["features_coarse_fn_fail", "dimensions_bbox_fail"] {
        let script = read(&fixtures_dir().join(fixture).join("run_test.sh"));
        if !script
            .lines()
            .any(|l| l.contains("grep") && l.contains("$out"))
        {
            problems.push(format!("{fixture}: no longer greps the output"));
        }
        for line in bare_fail_greps(&script) {
            problems.push(format!("{fixture}: grep matches a bare FAIL: {line}"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn greps_pass_line(script: &str) -> bool {
    script
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .any(|l| l.contains("grep") && l.contains("PASS"))
}

#[test]
fn pass_fixtures_grep_the_pass_line_not_only_exit_zero() {
    assert!(!greps_pass_line(
        "[ \"$actual\" -eq 0 ] || exit 1\nexit 0\n"
    ));
    assert!(greps_pass_line("grep -q <<< \"$out\" \"PASS\" || exit 1\n"));

    let missing: Vec<&str> = [
        "bore_reachability_open_pass",
        "connectivity_declared_bodies_pass",
        "dimensions_bbox_pass",
        "features_fine_fn_pass",
        "fasteners_pass",
        "subfeature_overlap_pass",
    ]
    .into_iter()
    .filter(|f| !greps_pass_line(&read(&fixtures_dir().join(f).join("run_test.sh"))))
    .collect();
    assert!(
        missing.is_empty(),
        "pass fixtures that do not grep a PASS line: {missing:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// Scratch directory names
// ---------------------------------------------------------------------------------------------

/// `format!` calls whose only interpolated value is the process id (a name shared by every test
/// thread of the binary and left stale when a later run reuses the pid).
fn pid_only_names(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = source;
    while let Some(at) = rest.find("format!(") {
        let call = &rest[at + "format!(".len()..];
        let mut depth = 1usize;
        let mut end = call.len();
        for (i, c) in call.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let args = &call[..end];
        let compact: String = args.chars().filter(|c| !c.is_whitespace()).collect();
        if let Some((fmt, values)) = compact.split_once("\",") {
            let placeholders = fmt.matches('{').count();
            let values = values.trim_end_matches(',');
            if placeholders == 1 && (values == "std::process::id()" || values == "process::id()") {
                out.push(args.trim().to_owned());
            }
        }
        rest = &call[end.min(call.len())..];
    }
    out
}

#[test]
fn scratch_dirs_are_unique_per_test_not_pid_only() {
    assert_eq!(
        pid_only_names("let path = std::env::temp_dir().join(format!(\"scad-diff-cli-{}\", std::process::id()));").len(),
        1
    );
    assert_eq!(
        pid_only_names(
            "Scratch(std::env::temp_dir().join(format!(\"scad-section-{}\", std::process::id())));"
        )
        .len(),
        1
    );
    assert!(pid_only_names("temp_dir().join(format!(\"scad-diff-cli-{}-{}\", std::process::id(), N.fetch_add(1, SeqCst)))").is_empty());
    assert!(
        pid_only_names(
            "temp_dir().join(format!(\"scad-repair-cli-{}\", scad_core::unique_suffix()))"
        )
        .is_empty()
    );

    let mut problems = Vec::new();
    for file in [
        "scad-check/tests/diff_cli.rs",
        "scad-mesh/tests/golden_section.rs",
    ] {
        for name in pid_only_names(&read(&crates_dir().join(file))) {
            problems.push(format!("{file}: pid-only scratch name format!({name})"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
