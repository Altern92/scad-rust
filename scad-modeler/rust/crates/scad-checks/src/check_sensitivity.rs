use crate::scad_render::{RenderError, Scratch, general_six};
use regex::Regex;
use scad_core::model::PartId;
use scad_core::record::{EvidenceClass, Geometry, Judged, Parametric, Record};
use scad_core::{Checked, ExitMap, Outcome, Verdict, markers};
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("none", 0)],
};

pub(crate) static DECLARATION: LazyLock<Regex> = LazyLock::new(|| {
    crate::static_regex(r"(?m)^[ \t]*//[ \t]*SENSITIVE_TO[ \t]*:[ \t]*([A-Za-z_]\w*)")
});
pub(crate) static INCLUDE: LazyLock<Regex> =
    LazyLock::new(|| crate::static_regex(r"(?m)^\s*(?:include|use)\s*<([^>]+)>"));

pub fn value_of(name: &str, source: &str, includes: &[String]) -> Option<f64> {
    let matches = Regex::new(&format!(
        r"{}\s*=\s*(-?(?:[0-9]+\.?[0-9]*|\.[0-9]+))\s*;",
        regex::escape(name),
    ))
    .ok()?;
    let mut last = None;
    for text in std::iter::once(source).chain(includes.iter().map(String::as_str)) {
        for capture in matches.captures_iter(text) {
            let (Some(assignment), Some(value)) = (capture.get(0), capture.get(1)) else {
                continue;
            };
            if text[..assignment.start()]
                .chars()
                .next_back()
                .is_some_and(|ch| ch == '_' || ch == '.' || ch == '$' || ch.is_alphanumeric())
            {
                continue;
            }
            last = value.as_str().parse().ok();
        }
    }
    last
}

const QUANTITIES: [&str; 6] = ["x", "y", "z", "volume", "area", "diagonal"];

fn judged_count(names: &[&str]) -> Option<Checked> {
    Checked::new(names.len())
}

fn signature(path: &Path) -> std::io::Result<[f64; 6]> {
    let metrics = scad_mesh::load(path)?.metrics();
    let [low, high] = metrics
        .bounds
        .ok_or_else(|| std::io::Error::other("empty STL"))?;
    let x = high[0] - low[0];
    let y = high[1] - low[1];
    let z = high[2] - low[2];
    Ok([
        x,
        y,
        z,
        metrics.volume.abs(),
        metrics.area,
        (x * x + y * y + z * z).sqrt(),
    ])
}

/// Existing mesh equality threshold, also recorded as the uncertainty for each sensitivity
/// quantity so downstream requirements cannot claim a direction inside the render tolerance.
fn mesh_tolerance(value: f64) -> f64 {
    1e-6 * value.abs().max(1.0)
}

fn error(message: impl std::fmt::Display) -> Outcome {
    let message = format!("ERROR: {message}");
    Outcome::new(Verdict::Usage(message.clone()), Vec::new()).with_stderr(vec![message])
}

fn text(path: &Path) -> std::io::Result<String> {
    let bytes = fs::read(path)?;
    Ok(String::from_utf8_lossy(&bytes)
        .replace("\r\n", "\n")
        .replace('\r', "\n"))
}

pub fn run(scad: &Path, stl: &Path) -> Outcome {
    for path in [scad, stl] {
        if !path.is_file() {
            return error(format!("file not found: {}", path.display()));
        }
    }
    let unparsed = match markers::unparsed(scad, "SENSITIVE_TO", &DECLARATION) {
        Ok(lines) => lines,
        Err(failure) => return error(failure),
    };
    if !unparsed.is_empty() {
        return Outcome::new(Verdict::Fail, unparsed.into_iter().map(|line| format!(
            "FAIL: cannot read declaration `{line}` in {} -- write it as the documented form (numbers, not placeholders); an unreadable declaration is not a measured one -- Hint: write the declaration as `// SENSITIVE_TO: <param>` naming a numeric parameter",
            scad.display()
        )).collect());
    }
    let source = match text(scad) {
        Ok(source) => source,
        Err(failure) => return error(failure),
    };
    let mut seen = HashSet::new();
    let names: Vec<_> = DECLARATION
        .captures_iter(&source)
        .map(|capture| capture.extract::<1>().1[0])
        .filter(|name| seen.insert(*name))
        .collect();
    if names.is_empty() {
        return Outcome::new(
            Verdict::NotApplicable("none".into()),
            vec![format!(
                "SKIP: sensitivity, {} declares no // SENSITIVE_TO: <param>",
                scad.display()
            )],
        );
    }
    let base = match signature(stl) {
        Ok(base) => base,
        Err(failure) => return error(failure),
    };
    let parent = scad.parent().unwrap_or_else(|| Path::new("."));
    let mut includes = Vec::new();
    let mut include_paths = Vec::new();
    for capture in INCLUDE.captures_iter(&source) {
        let relative = capture.extract::<1>().1[0];
        let path = parent.join(relative);
        if path.is_file() {
            match text(&path) {
                Ok(source) => includes.push(source),
                Err(failure) => return error(failure),
            }
            include_paths.push(path);
        }
    }
    let stl_sha256 = crate::validate::hash(stl);
    let mut records = Vec::new();
    let scratch = match Scratch::new() {
        Ok(scratch) => scratch,
        Err(failure) => return error(failure),
    };
    let mut failures = Vec::new();
    for name in &names {
        let Some(value) = value_of(name, &source, &includes) else {
            failures.push(format!(
                "{name}: no numeric `{name} = <number>;` in {} or its includes -- Hint: define `{name} = <number>;` in the scad (or its include), or fix the name in SENSITIVE_TO",
                scad.display()
            ));
            continue;
        };
        let changed = if value != 0.0 { value * 1.5 } else { 1.0 };
        let output = scratch.join(format!("{name}.stl"));
        let define = format!("{name}={changed:?}");
        if let Err(failure) = scratch.render(scad, &output, Some(&define), Duration::from_secs(600))
        {
            let cause = match failure {
                RenderError::Io(failure) => failure.to_string(),
                RenderError::TimedOut => "OpenSCAD timed out".into(),
                RenderError::Failed(stderr) => stderr,
            };
            return error(format!(
                "render with {name}={} failed: {cause}",
                general_six(changed)
            ));
        }
        let got = match signature(&output) {
            Ok(got) => got,
            Err(failure) => return error(failure),
        };
        let unchanged = got
            .into_iter()
            .zip(base)
            .all(|(x, y)| (x - y).abs() <= mesh_tolerance(y));
        let sources: Vec<&Path> = std::iter::once(scad)
            .chain(include_paths.iter().map(PathBuf::as_path))
            .collect();
        let record = sensitivity_record(SensitivityRecordInput {
            scad,
            stl,
            stl_sha256: stl_sha256.as_ref(),
            name,
            value,
            sources: &sources,
            before: base,
            after: got,
            unchanged,
        });
        if unchanged {
            failures.push(format!("{name}: {} -> {} left bbox and volume unchanged -- the part does not use {name} (a hard-coded number where {name} was meant?) -- Hint: use {name} in the geometry in place of the literal",
                general_six(value), general_six(changed)));
        }
        records.extend(record.to_value().ok());
    }
    if failures.is_empty() {
        let outcome = Outcome::new(
            judged_count(&names).map_or(Verdict::Done, Verdict::Pass),
            vec![format!(
                "PASS: sensitivity, {} follows {}",
                scad.display(),
                names.join(", ")
            )],
        );
        Outcome {
            json: Some(serde_json::json!({"records": records})),
            ..outcome
        }
    } else {
        let outcome = Outcome::new(
            Verdict::Fail,
            failures
                .into_iter()
                .map(|failure| format!("FAIL: sensitivity, {}: {failure}", scad.display()))
                .collect(),
        );
        Outcome {
            json: Some(serde_json::json!({ "records": records })),
            ..outcome
        }
    }
}

/// The measured record for one SENSITIVE_TO parameter: before/after re-render quantities always;
/// on FAIL (the part ignores the parameter) also the parametric diagnostic naming the part and
/// the parts beside it that use the parameter (dependencies::affected), like check_fits a PASS
/// carries no diagnostic. No allowed range: re-rendering only shows whether the geometry follows.
struct SensitivityRecordInput<'a> {
    scad: &'a Path,
    stl: &'a Path,
    stl_sha256: Option<&'a String>,
    name: &'a str,
    value: f64,
    sources: &'a [&'a Path],
    before: [f64; 6],
    after: [f64; 6],
    unchanged: bool,
}

fn sensitivity_record(input: SensitivityRecordInput<'_>) -> Record {
    let SensitivityRecordInput {
        scad,
        stl,
        stl_sha256,
        name,
        value,
        sources,
        before,
        after,
        unchanged,
    } = input;
    let parent = scad.parent().unwrap_or_else(|| Path::new("."));
    let stem = |path: &Path| path.file_stem().and_then(|s| s.to_str()).map(str::to_owned);
    let mut parts: BTreeSet<String> = stem(scad).into_iter().collect();
    for source in sources {
        parts.extend(crate::dependencies::affected(source, name, Some(parent)).unwrap_or_default());
    }
    // An included parameter file that defines the name is not a part that depends on it.
    for include in sources.iter().filter(|source| **source != scad) {
        if let Some(stem) = stem(include) {
            parts.remove(&stem);
        }
    }
    let mut record = Record::new(
        format!("{} SENSITIVE_TO[{name}]", scad.display()),
        "sensitivity",
        env!("CARGO_PKG_VERSION"),
        if unchanged {
            Judged::Fail
        } else {
            Judged::Pass
        },
        EvidenceClass::Measured,
    );
    record.derived_from.geometry = vec![Geometry {
        path: stl.display().to_string(),
        sha256: stl_sha256.cloned(),
        repaired: false,
    }];
    record.derived_from.solver = Some("OpenSCAD re-render at value x1.5".into());
    record.parametric = unchanged.then(|| Parametric {
        parameter: name.to_owned(),
        value: Some(value),
        allowed: None,
        dependent_parts: parts.into_iter().map(PartId).collect(),
        declared_by: format!("// SENSITIVE_TO in {}", scad.display()),
        gain_source: None,
        next_render: None,
        diagnostic: None,
        gain: None,
        delta: None,
    });
    record.resolve = serde_json::json!({
        "measured": {
            "quantities": QUANTITIES.iter().enumerate().map(|(index, quantity)| {
                let uncertainty = mesh_tolerance(before[index]);
                (*quantity, serde_json::json!({
                    "before": before[index], "after": after[index],
                    "change": after[index] - before[index],
                    "uncertainty": uncertainty, "render_tolerance": uncertainty,
                }))
            }).collect::<std::collections::BTreeMap<_, _>>()
        }
    });
    record
}

#[cfg(test)]
mod tests {
    use super::{EXIT_MAP, run};
    use std::path::Path;

    fn openscad_available() -> bool {
        let banner = std::process::Command::new(crate::process::openscad())
            .arg("--version")
            .output()
            .is_ok_and(|output| {
                format!(
                    "{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                )
                .contains("OpenSCAD")
            });
        assert!(
            banner || std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
            "SCAD_TEST_REQUIRE_TOOLS=1 but OpenSCAD version banner was not found"
        );
        banner
    }

    #[test]
    fn missing_source_is_usage_error() {
        let scad = Path::new("unavailable/sensitivity.scad");
        let output = run(scad, Path::new("model.stl"));
        assert_eq!(EXIT_MAP.code_for(&output.verdict), 4);
        assert_eq!(
            output.stderr_lines,
            ["ERROR: file not found: unavailable/sensitivity.scad"]
        );
    }

    #[test]
    fn pass_count_is_number_of_parameters_judged() {
        if !openscad_available() {
            eprintln!("SKIP: OpenSCAD unavailable");
            return;
        }
        let root = std::env::temp_dir().join(format!(
            "sensitivity-run-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let scad = root.join("part.scad");
        let stl = root.join("part.stl");
        std::fs::write(
            &scad,
            "// SENSITIVE_TO: width\n// SENSITIVE_TO: height\nwidth = 10;\nheight = 8;\ncube([width, height, 2]);\n",
        )
        .unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/fixtures/fea_real/cantilever.stl");
        std::fs::copy(fixture, &stl).unwrap();
        let output = run(&scad, &stl);
        assert_eq!(
            output.verdict,
            scad_core::Verdict::Pass(scad_core::Checked::new(2).unwrap()),
            "{}",
            output.lines.join("\n")
        );
        let _ = std::fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod formula_registry_tests {
    fn relative_change(value: f64, reference: f64, floor: f64) -> f64 {
        (value - reference).abs() / reference.abs().max(floor)
    }
    #[test]
    fn formula_num_004_reference_relative_change() {
        let relative = relative_change(10.02, 10.0, 1e-12);
        assert!((relative - 0.002).abs() < 1e-12);
    }
    #[test]
    fn formula_num_004_negative_relative_tolerance_fails() {
        let relative = relative_change(10.02, 10.0, 1e-12);
        assert!(relative > 1e-3);
    }
}

#[cfg(test)]
mod judged_count_tests {
    use super::judged_count;

    #[test]
    fn judged_count_returns_exact_nonzero_count_and_none_for_empty_input() {
        assert_eq!(
            judged_count(&["width", "height"]),
            Some(scad_core::Checked::new(2).unwrap())
        );
        assert_eq!(judged_count(&[]), None);
    }
}
