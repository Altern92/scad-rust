#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Audit 08 (F-06 to F-10): acceptance tests that could not fail. Source contracts for the
//! tool-skip branches, a pinned CI fact for the X4 test, the conformance lower-limit cases and
//! an inventory of every `parse::<f64>` outside scad-core/src/num.rs and test code.

use regex::Regex;
use scad_checks::metrology::conformance::{Decision, assess};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const REQUIRE: &str = "SCAD_TEST_REQUIRE_TOOLS";

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn crates_dir() -> PathBuf {
    crate_dir().join("..")
}

fn repo_root() -> PathBuf {
    crate_dir().join("../../../..")
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The text of `fn <name>(` up to the next `#[test]` (or the end of the file).
fn test_fn_text<'a>(source: &'a str, name: &str) -> &'a str {
    let start = source
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("test {name} not found (tests must not be renamed)"));
    let rest = &source[start..];
    let end = rest[1..].find("#[test]").map_or(rest.len(), |at| at + 1);
    &rest[..end]
}

/// The text of every `fn <helper>(` called in `segment` and defined in `source`.
fn called_helper_bodies<'a>(source: &'a str, segment: &str) -> Vec<&'a str> {
    let call = Regex::new(r"\b([a-z_][a-z0-9_]*)\s*\(").unwrap();
    call.captures_iter(segment)
        .filter_map(|capture| {
            let name = capture.get(1)?.as_str();
            let start = source.find(&format!("fn {name}("))?;
            let rest = &source[start..];
            let end = rest.find("\n    }\n").or_else(|| rest.find("\n}\n"))?;
            Some(&rest[..end])
        })
        .collect()
}

/// True when every early `return;` in a test's tool-probe prefix sits behind a check of
/// SCAD_TEST_REQUIRE_TOOLS (inline, or inside a helper the branch calls), so the test fails
/// instead of skipping when tools are required.
fn skips_honour_require_tools(source: &str, prefix: &str) -> bool {
    let segments: Vec<&str> = prefix.split("return;").collect();
    segments[..segments.len() - 1].iter().all(|segment| {
        segment.contains(REQUIRE)
            || called_helper_bodies(source, segment)
                .iter()
                .any(|body| body.contains(REQUIRE))
    })
}

/// The skip code these tests had before audit 08, as the negative control.
const OLD_OPENSCAD_SKIP: &str = r#"
        if let Ok(output) = Command::new(crate::process::openscad())
            .arg("--version")
            .output()
        {
            if !output.status.success() {
                eprintln!("SKIP: measured fit gain needs working OpenSCAD");
                return;
            }
        } else {
            eprintln!("SKIP: measured fit gain needs OpenSCAD, but it is unavailable");
            return;
        }
"#;

const OLD_ENV_SKIP: &str = r#"
        if std::env::var_os("OPENSCAD").is_none() {
            eprintln!("skipping: OPENSCAD is not set");
            return;
        }
"#;

#[test]
fn skip_contract_rejects_the_pre_audit_skip_code() {
    assert!(!skips_honour_require_tools("", OLD_OPENSCAD_SKIP));
    assert!(!skips_honour_require_tools("", OLD_ENV_SKIP));
    let fixed = OLD_ENV_SKIP.replace(
        "eprintln!(\"skipping",
        "assert!(std::env::var(\"SCAD_TEST_REQUIRE_TOOLS\").as_deref() != Ok(\"1\"));\n eprintln!(\"skipping",
    );
    assert!(skips_honour_require_tools("", &fixed));
    let helper_source = "fn openscad_or_skip() -> bool {\n        assert!(std::env::var(\"SCAD_TEST_REQUIRE_TOOLS\").as_deref() != Ok(\"1\"));\n        false\n    }\n";
    assert!(skips_honour_require_tools(
        helper_source,
        "if !openscad_or_skip() {\n return;\n }\n"
    ));
}

// F-06: the measured-gain test must fail, not skip, when SCAD_TEST_REQUIRE_TOOLS=1 and OpenSCAD
// is missing or broken (both skip branches).
#[test]
fn measured_gain_fit_test_fails_instead_of_skipping_when_tools_are_required() {
    let source = read(&crate_dir().join("src/check_fits.rs"));
    let body = test_fn_text(
        &source,
        "failing_fit_measures_gain_from_a_positioned_rerender_when_openscad_is_available",
    );
    let prefix = &body[..body
        .find("let root")
        .expect("the fixture setup starts with `let root`")];
    assert!(
        prefix.contains("return;"),
        "the test must still skip without OpenSCAD when tools are not required:\n{prefix}"
    );
    assert!(
        skips_honour_require_tools(&source, prefix),
        "every skip branch must check {REQUIRE}=1 and fail:\n{prefix}"
    );
}

// F-07: the two audit.rs tests that returned when OPENSCAD was unset honour
// SCAD_TEST_REQUIRE_TOOLS=1 and accept openscad from PATH (no OPENSCAD-variable gate).
#[test]
fn audit_openscad_tests_honour_require_tools_and_accept_openscad_on_path() {
    let source = read(&crate_dir().join("src/audit.rs"));
    for name in [
        "fmea_requires_fresh_signed_receipt_for_pass_and_rejects_edited_sources",
        "scenario_worst_case_and_verdict_come_from_a_fresh_signed_receipt",
    ] {
        let body = test_fn_text(&source, name);
        let prefix = &body[..body
            .find("let dir = project();")
            .unwrap_or_else(|| panic!("{name}: project setup not found"))];
        assert!(
            !prefix.contains("var_os(\"OPENSCAD\")"),
            "{name}: must not skip only because OPENSCAD is unset; openscad on PATH counts:\n{prefix}"
        );
        assert!(
            skips_honour_require_tools(&source, prefix),
            "{name}: every skip branch must check {REQUIRE}=1 and fail:\n{prefix}"
        );
    }
}

// F-08: ci-fast job `fast` sets SCAD_TEST_REQUIRE_TOOLS=1 without SCAD_X4_DIR and runs the whole
// workspace, x4_ct_end_to_end included. So the X4 test keeps skipping when SCAD_X4_DIR is unset,
// even with tools required (the item's answer is to report this job, not to change behaviour).
#[test]
fn x4_dataset_skip_stays_because_ci_fast_requires_tools_without_x4_data() {
    let workflow_text = read(&repo_root().join(".github/workflows/ci-fast.yml"));
    let workflow: serde_norway::Value = serde_norway::from_str(&workflow_text).unwrap();
    let fast = &workflow["jobs"]["fast"];
    assert_eq!(
        fast["env"][REQUIRE].as_str(),
        Some("1"),
        "ci-fast job `fast` env: {:?}",
        fast["env"]
    );
    let job_text = serde_norway::to_string(fast).unwrap();
    assert!(!job_text.contains("SCAD_X4_DIR"), "{job_text}");
    assert!(
        job_text.contains("nextest run --workspace"),
        "the job runs the whole workspace: {job_text}"
    );
    let x4 = read(&crates_dir().join("scad-check/tests/x4_ct_end_to_end.rs"));
    let body = test_fn_text(&x4, "nist_ammt_x4_surface_registers_and_compares_to_cad");
    let unset = &body[..body
        .find("let cad")
        .expect("X4 test reads the CAD mesh after the dataset check")];
    assert!(
        unset.contains("SCAD_X4_DIR") && unset.contains("return;") && !unset.contains(REQUIRE),
        "with SCAD_X4_DIR unset the X4 test must keep skipping, also when tools are required:\n{unset}"
    );
}

// F-09: the lower-limit cases beside combined_uncertainty_and_decisions. -0.09 is inside the
// limits but close to -0.1 (Inconclusive); -0.15 is well below it (Fail).
#[test]
fn conformance_lower_limit_cases_are_inconclusive_and_fail() {
    let u = vec![("x".to_owned(), 0.02)];
    let near = assess(-0.09, Some(-0.1), Some(0.1), &u, 0.95, 0.95).unwrap();
    assert_eq!(near.decision, Decision::Inconclusive, "{near:?}");
    let below = assess(-0.15, Some(-0.1), Some(0.1), &u, 0.95, 0.95).unwrap();
    assert_eq!(below.decision, Decision::Fail, "{below:?}");
    // The mirrored upper-limit cases stay as combined_uncertainty_and_decisions has them.
    let upper_near = assess(0.09, Some(-0.1), Some(0.1), &u, 0.95, 0.95).unwrap();
    assert_eq!(upper_near.decision, Decision::Inconclusive);
    let upper_above = assess(0.15, Some(-0.1), Some(0.1), &u, 0.95, 0.95).unwrap();
    assert_eq!(upper_above.decision, Decision::Fail);
}

// ---------------------------------------------------------------------------------------------
// F-10: every `parse::<f64>` outside scad-core/src/num.rs and test code, with a reason each.
// Test code is: any `tests` directory, any file named tests.rs, and any item that follows
// `#[cfg(test)]` (a test module, function, block or statement). Sites are keyed by crate-relative
// path and trimmed line text, never by line number. This search does not see `.parse()` with an
// inferred type or `f64::from_str`.
// ---------------------------------------------------------------------------------------------

/// (crate-relative path, trimmed line, reason). A line listed twice occurs twice in the file.
const ALLOWED: &[(&str, &str, &str)] = &[
    (
        "scad-check/src/cmd/conformance.rs",
        "Some((n.to_owned(), v.parse::<f64>().ok()?))",
        "CLI --u NAME=VALUE argument; conformance::assess rejects non-finite values",
    ),
    (
        "scad-check/src/cmd/conformance.rs",
        "Some((n.to_owned(), v.parse::<f64>().ok()?))",
        "CLI expanded-component NAME=VALUE argument; conformance::assess rejects non-finite values",
    ),
    (
        "scad-check/src/cmd/validate.rs",
        "let valid_number = value.parse::<f64>().is_ok_and(f64::is_finite);",
        "CLI --define VALUE; non-finite values are refused",
    ),
    (
        "scad-checks/src/acceptance.rs",
        ".map(|s| s.trim().parse::<f64>().ok())",
        "OpenSCAD ECHO bounding-box vector; compared componentwise against measured bounds",
    ),
    (
        "scad-checks/src/behavior.rs",
        "let numeric = |value: &str| value.trim().parse::<f64>().is_ok_and(f64::is_finite);",
        "declared behaviour parameter; finite check classifies numeric arguments",
    ),
    (
        "scad-checks/src/behavior.rs",
        "&& let Ok(value) = v.trim().trim_end_matches(';').parse::<f64>()",
        "OpenSCAD ECHO output of a declared behaviour parameter",
    ),
    (
        "scad-checks/src/behavior.rs",
        "&& let Ok(x) = v.trim().trim_end_matches(';').parse::<f64>()",
        "OpenSCAD ECHO output of a declared angle",
    ),
    (
        "scad-checks/src/check_connectivity.rs",
        "Some(extents.map(|value| format!(\"{value:.3}\").parse::<f64>().unwrap_or(value)))",
        "rounds a measured extent through its own formatted text",
    ),
    (
        "scad-checks/src/check_limits.rs",
        "vec![json!(cap[1].parse::<f64>().unwrap_or(f64::NAN)); 3]",
        "EXPECTED_BBOX axis limit; numeric regex capture parsed into validation bounds",
    ),
    (
        "scad-checks/src/check_limits.rs",
        ".parse::<f64>()",
        "EXPECTED_VOLUME numeric limit; capture parsed into validation volume bounds",
    ),
    (
        "scad-checks/src/check_limits.rs",
        "if let Ok(value) = cap[2].parse::<f64>() {",
        "EXPECTED_RESOLUTION numeric limit; capture parsed into resolution bounds",
    ),
    (
        "scad-checks/src/check_proportions.rs",
        "let (Ok(value), Ok(tolerance)) = (value.parse::<f64>(), tolerance.parse::<f64>()) else {",
        "PROPORTION expected ratio and tolerance; infinity is rejected right after the parse",
    ),
    (
        "scad-checks/src/check_silhouette.rs",
        ".parse::<f64>()",
        "silhouette threshold declaration; regex captures decimal digits only",
    ),
    (
        "scad-checks/src/check_stackup.rs",
        ".parse::<f64>()",
        "project samples file token; explicit finite check rejects infinity and NaN",
    ),
    (
        "scad-checks/src/check_stackup.rs",
        "let rounded = |value: f64| format!(\"{value:.9}\").parse::<f64>().unwrap_or(value) + 0.0;",
        "rounds a computed finite gap through its own formatted text",
    ),
    (
        "scad-checks/src/compare.rs",
        ".parse::<f64>()",
        "solver result file number (parse_finite rejects non-finite)",
    ),
    (
        "scad-checks/src/compare.rs",
        ".parse::<f64>()",
        "solver result file time stamp, used only as a block key",
    ),
    (
        "scad-checks/src/dimensions.rs",
        ".map(|v| v.trim().parse::<f64>().ok())",
        "EXPECTED_BBOX comma-separated dimensions; feeds declared bounds comparison",
    ),
    (
        "scad-checks/src/dimensions.rs",
        "c.get(2).and_then(|m| m.as_str().parse::<f64>().ok()),",
        "EXPECTED_THROUGH_HOLES numeric declaration captured by a numeric regex",
    ),
    (
        "scad-checks/src/dimensions.rs",
        "if let Ok(v) = t.parse::<f64>() {",
        "dimension annotation numeric token; feeds expected dimension comparison",
    ),
    (
        "scad-checks/src/dimensions.rs",
        "Ok(value.parse::<f64>().ok().map(|x| [x; 3]))",
        "dimension label numeric declaration; feeds drawing text comparison",
    ),
    (
        "scad-checks/src/drawing.rs",
        ".and_then(|m| m.as_str().parse::<f64>().ok())",
        "EXPECTED_HOLE numeric declaration; finite filter rejects infinity and NaN",
    ),
    (
        "scad-checks/src/drawing.rs",
        ".and_then(|v| v.parse::<f64>().ok());",
        "dimension label text read back from a drawing",
    ),
    (
        "scad-checks/src/gcode.rs",
        "&& let Ok(value) = v.trim().parse::<f64>()",
        "G-code file header value",
    ),
    (
        "scad-checks/src/gcode.rs",
        "if value.parse::<f64>().is_ok_and(|number| !number.is_finite()) {",
        "G-code word, used to reject non-finite numbers",
    ),
    (
        "scad-checks/src/gcode.rs",
        "let number = value.parse::<f64>().ok()?;",
        "G-code word value",
    ),
    (
        "scad-checks/src/metrology/fit.rs",
        ".map(str::parse::<f64>)",
        "measured point file",
    ),
    (
        "scad-checks/src/metrology/fit.rs",
        ".map(str::parse::<f64>)",
        "reference fit file",
    ),
    (
        "scad-checks/src/metrology/scan.rs",
        "if token.parse::<f64>().is_ok_and(|value| !value.is_finite())",
        "ASCII scan token, used to reject non-finite coordinates",
    ),
    (
        "scad-checks/src/metrology/scan.rs",
        "column.parse::<f64>().map_err(|_| {",
        "XYZ scan file column",
    ),
    (
        "scad-checks/src/motion_sweep.rs",
        "&& let Ok(n) = v.trim().trim_end_matches(')').parse::<f64>()",
        "OpenSCAD ECHO output (P29_DIST)",
    ),
    (
        "scad-checks/src/receipt_sign.rs",
        "let Ok(value) = spelling.parse::<f64>() else {",
        "canonical spelling of a JSON number for the receipt signature",
    ),
    (
        "scad-checks/src/scad_lint.rs",
        ".parse::<f64>()",
        "SCAD lint numeric keyword argument; numeric regex excludes inf and nan spellings",
    ),
    (
        "scad-checks/src/scad_lint.rs",
        "let val = cap[2].parse::<f64>().unwrap_or(f64::NAN);",
        "SCAD lint standard dimension declaration; huge digit strings cannot match finite standard values",
    ),
    (
        "scad-checks/src/step.rs",
        ".filter_map(|n| n.parse::<f64>().ok())",
        "STEP file CARTESIAN_POINT coordinates",
    ),
    (
        "scad-checks/src/step.rs",
        ".and_then(|value| value.parse::<f64>().ok())",
        "OpenCASCADE child process output",
    ),
    (
        "scad-checks/src/step.rs",
        "&& values[1..].iter().all(|value| value.parse::<f64>().is_ok())",
        "OpenCASCADE child process output",
    ),
    (
        "scad-checks/src/step.rs",
        ".parse::<f64>()",
        "OpenCASCADE child process output",
    ),
    (
        "scad-checks/src/step.rs",
        "fields[1].parse::<f64>(),",
        "OpenCASCADE child process output",
    ),
    (
        "scad-checks/src/step.rs",
        "fields[2].parse::<f64>(),",
        "OpenCASCADE child process output",
    ),
    (
        "scad-checks/src/step.rs",
        "fields[3].parse::<f64>(),",
        "OpenCASCADE child process output",
    ),
    (
        "scad-checks/src/validate.rs",
        "|| value.parse::<f64>().is_ok()",
        "project text, only to classify a value for the render cache key",
    ),
    (
        "scad-checks/src/validate.rs",
        "value.parse::<f64>().is_ok()",
        "project text rands() seed; digits-only filter excludes inf and nan",
    ),
    (
        "scad-checks/src/volume_formula.rs",
        ".parse::<f64>()",
        "volume formula numeric literal; parser tokenizes decimal digits before parsing",
    ),
    (
        "scad-checks/src/volume_formula.rs",
        "&& let Ok(value) = c[2].parse::<f64>()",
        "volume formula expected volume declaration; numeric capture parsed for comparison",
    ),
    (
        "scad-checks/src/volume_formula.rs",
        "c[3].parse::<f64>().unwrap_or(f64::NAN),",
        "volume formula mass declaration; invalid numeric values become NaN and are reported malformed",
    ),
    (
        "scad-checks/src/volume_formula.rs",
        "let grams = declared.parse::<f64>().unwrap_or(f64::NAN);",
        "volume formula expected mass declaration; malformed values are rejected before comparison",
    ),
    (
        "scad-mesh/src/lib.rs",
        ".parse::<f64>()",
        "ASCII STL vertex coordinate",
    ),
];

/// 1-based line numbers covered by an item that follows `#[cfg(test)]`. A small lexer skips
/// comments, strings, raw strings and char literals so braces inside them do not count.
fn cfg_test_lines(source: &str) -> BTreeSet<usize> {
    let chars: Vec<char> = source.chars().collect();
    let at = |i: usize, text: &str| {
        text.chars()
            .enumerate()
            .all(|(k, c)| chars.get(i + k) == Some(&c))
    };
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let mut lines = BTreeSet::new();
    let mut line = 1usize;
    let mut depth = 0i64;
    // (depth at the attribute, first line, item body opened)
    let mut region: Option<(i64, usize, bool)> = None;
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            line += 1;
            i += 1;
            continue;
        }
        if at(i, "//") {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if at(i, "/*") {
            let mut nest = 0usize;
            while i < chars.len() {
                if at(i, "/*") {
                    nest += 1;
                    i += 2;
                } else if at(i, "*/") {
                    nest -= 1;
                    i += 2;
                    if nest == 0 {
                        break;
                    }
                } else {
                    if chars[i] == '\n' {
                        line += 1;
                    }
                    i += 1;
                }
            }
            continue;
        }
        let prev_ident = i > 0 && ident(chars[i - 1]);
        let raw_start = if !prev_ident && c == 'r' {
            Some(i + 1)
        } else if !prev_ident && c == 'b' && chars.get(i + 1) == Some(&'r') {
            Some(i + 2)
        } else {
            None
        };
        if let Some(mut j) = raw_start {
            let mut hashes = 0usize;
            while chars.get(j) == Some(&'#') {
                hashes += 1;
                j += 1;
            }
            if chars.get(j) == Some(&'"') {
                j += 1;
                while j < chars.len() {
                    if chars[j] == '"' && (1..=hashes).all(|k| chars.get(j + k) == Some(&'#')) {
                        j += 1 + hashes;
                        break;
                    }
                    if chars[j] == '\n' {
                        line += 1;
                    }
                    j += 1;
                }
                i = j;
                continue;
            }
        }
        if c == '"' {
            i += 1;
            while let Some(&d) = chars.get(i) {
                if d == '"' {
                    break;
                }
                if d == '\\' {
                    i += 1;
                }
                if chars.get(i) == Some(&'\n') {
                    line += 1;
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        if c == '\'' {
            if chars.get(i + 1) == Some(&'\\') {
                let mut j = i + 3;
                while j < chars.len() && chars[j] != '\'' {
                    j += 1;
                }
                i = j + 1;
            } else if chars.get(i + 2) == Some(&'\'') {
                i += 3;
            } else {
                i += 1; // a lifetime
            }
            continue;
        }
        if region.is_none() && at(i, "#[cfg(test)]") {
            region = Some((depth, line, false));
            i += "#[cfg(test)]".len();
            continue;
        }
        match c {
            '{' => {
                depth += 1;
                if let Some((base, _, opened)) = region.as_mut()
                    && !*opened
                    && depth == *base + 1
                {
                    *opened = true;
                }
            }
            '}' => {
                depth -= 1;
                if let Some((base, start, true)) = region
                    && depth == base
                {
                    lines.extend(start..=line);
                    region = None;
                }
            }
            ';' => {
                if let Some((base, start, false)) = region
                    && depth == base
                {
                    lines.extend(start..=line);
                    region = None;
                }
            }
            _ => {}
        }
        i += 1;
    }
    lines
}

/// (line number, trimmed text) of each production line containing `parse::<f64>`.
fn production_sites(source: &str) -> Vec<(usize, String)> {
    let test = cfg_test_lines(source);
    source
        .lines()
        .enumerate()
        .map(|(index, text)| (index + 1, text))
        .filter(|(number, text)| text.contains("parse::<f64>") && !test.contains(number))
        .map(|(number, text)| (number, text.trim().to_owned()))
        .collect()
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if name != "tests" && name != "target" && !name.starts_with('.') {
                rust_files(&path, out);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" {
            out.push(path);
        }
    }
}

type SiteCounts = BTreeMap<(String, String), usize>;

fn scanned_sites(crates: &Path) -> SiteCounts {
    let mut files = Vec::new();
    rust_files(crates, &mut files);
    let mut counts = SiteCounts::new();
    for file in files {
        let relative = file
            .strip_prefix(crates)
            .unwrap()
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        if relative == "scad-core/src/num.rs" {
            continue;
        }
        for (_, text) in production_sites(&read(&file)) {
            *counts.entry((relative.clone(), text)).or_default() += 1;
        }
    }
    counts
}

fn allowed_sites(allowed: &[(&str, &str, &str)]) -> SiteCounts {
    let mut counts = SiteCounts::new();
    for (path, text, _) in allowed {
        *counts
            .entry(((*path).to_owned(), (*text).to_owned()))
            .or_default() += 1;
    }
    counts
}

/// Differences between the scan and the allow list, one line each.
fn inventory_differences(scanned: &SiteCounts, allowed: &SiteCounts) -> Vec<String> {
    let keys: BTreeSet<_> = scanned.keys().chain(allowed.keys()).collect();
    keys.into_iter()
        .filter_map(|key| {
            let found = scanned.get(key).copied().unwrap_or(0);
            let listed = allowed.get(key).copied().unwrap_or(0);
            (found != listed).then(|| {
                format!(
                    "{}: `{}` found {found} time(s), allow list has {listed}",
                    key.0, key.1
                )
            })
        })
        .collect()
}

#[test]
fn every_f64_parse_outside_num_rs_and_tests_is_listed_with_a_reason() {
    for (path, text, reason) in ALLOWED {
        assert!(
            !reason.trim().is_empty() && !reason.contains('\n'),
            "{path}: `{text}` needs a one-line reason"
        );
    }
    let differences = inventory_differences(&scanned_sites(&crates_dir()), &allowed_sites(ALLOWED));
    assert!(
        differences.is_empty(),
        "parse::<f64> sites differ from the allow list (add a one-line reason, or use \
         scad_core::num):\n{}",
        differences.join("\n")
    );
}

#[test]
fn f64_parse_inventory_ignores_test_code_and_reports_new_or_stale_sites() {
    let source = r##"fn read(text: &str) -> f64 { text.parse::<f64>().unwrap_or(0.0) }
#[cfg(test)]
mod tests {
    const BRACE: &str = "}";
    const RAW: &str = r#"{"a":"}"}"#;
    const CH: char = '}';
    fn life<'a>(s: &'a str) -> &'a str { s }
    #[test]
    fn t() { let _ = "1".parse::<f64>(); }
}
#[cfg(test)]
fn helper() -> f64 { "2".parse::<f64>().unwrap() }
#[cfg(test)]
const LIMIT: f64 = 1.0;
fn after() -> f64 { "3".parse::<f64>().unwrap_or(0.0) }
"##;
    let sites = production_sites(source);
    let numbers: Vec<usize> = sites.iter().map(|(number, _)| *number).collect();
    assert_eq!(numbers, vec![1, 15], "{sites:?}");

    let scanned: SiteCounts = sites
        .into_iter()
        .map(|(_, text)| (("x.rs".to_owned(), text), 1))
        .collect();
    let complete = [
        (
            "x.rs",
            "fn read(text: &str) -> f64 { text.parse::<f64>().unwrap_or(0.0) }",
            "r",
        ),
        (
            "x.rs",
            "fn after() -> f64 { \"3\".parse::<f64>().unwrap_or(0.0) }",
            "r",
        ),
    ];
    assert!(inventory_differences(&scanned, &allowed_sites(&complete)).is_empty());
    // A site missing from the list and a stale entry are both reported.
    assert_eq!(
        inventory_differences(&scanned, &allowed_sites(&complete[..1])).len(),
        1
    );
    let stale = [
        complete[0],
        complete[1],
        ("x.rs", "gone.parse::<f64>()", "r"),
    ];
    assert_eq!(
        inventory_differences(&scanned, &allowed_sites(&stale)).len(),
        1
    );
}
