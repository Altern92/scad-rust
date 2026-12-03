//! Manufacturing checks for the process declared for each part.

mod cnc;
mod cnc_sections;
mod sheet;
mod weld;

use scad_core::{ExitMap, Outcome, Verdict};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(5),
    usage: 4,
    extra: &[("none", 2)],
};

fn usage(message: impl Into<String>, lines: Vec<String>) -> Outcome {
    let message = message.into();
    Outcome::new(Verdict::Usage(message.clone()), lines)
        .with_stderr(vec![format!("ERROR: {message}")])
}

fn nothing(reason: &str) -> Outcome {
    Outcome::new(
        Verdict::NotApplicable("none".into()),
        vec![format!("SKIP dfm: {reason}")],
    )
}

fn mesh_path(build: &Path, name: &str) -> Result<PathBuf, String> {
    if name.is_empty()
        || matches!(name, "." | "..")
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
    {
        return Err(format!("invalid part name {name:?}"));
    }
    Ok(build.join(format!("{name}.stl")))
}

fn required_meshes(
    name: &str,
    process: &str,
    spec: &Value,
    build: &Path,
) -> Result<Vec<PathBuf>, String> {
    match process {
        "weld" => {
            let parts = spec["parts"]
                .as_array()
                .filter(|v| !v.is_empty())
                .ok_or("parts must be a non-empty list of mesh names")?;
            parts
                .iter()
                .map(|name| mesh_path(build, name.as_str().ok_or("parts must contain mesh names")?))
                .collect()
        }
        "cnc" => Ok(vec![mesh_path(build, name)?]),
        "sheet" => {
            mesh_path(build, name)?;
            Ok(Vec::new())
        }
        _ => Err(format!(
            "process {:?} (cnc, sheet or weld)",
            spec["process"]
        )),
    }
}

pub fn run(project: &Path, dfm: &Path, build: &Path) -> Outcome {
    run_with_artifacts(&project.join(dfm), &project.join(build), None)
}

pub(crate) fn run_with_artifacts(
    dfm: &Path,
    build: &Path,
    rendered: Option<&[PathBuf]>,
) -> Outcome {
    let data = match fs::read(dfm) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return nothing("no dfm.json (no metal process declared)");
        }
        Err(error) => return usage(format!("{}: {error}", dfm.display()), Vec::new()),
    };
    let declaration: Value = match serde_json::from_slice(&data) {
        Ok(value) => value,
        Err(error) => return usage(format!("{}: {error}", dfm.display()), Vec::new()),
    };
    let parts = match declaration.get("parts") {
        Some(Value::Object(parts)) => parts,
        None if declaration.is_object() => return nothing("dfm.json declares no parts"),
        _ => {
            return usage(
                format!("{}: parts must be an object", dfm.display()),
                Vec::new(),
            );
        }
    };
    if parts.is_empty() {
        return nothing("dfm.json declares no parts");
    }
    let mut lines = Vec::new();
    let mut failures = 0;
    let mut unverified = 0;
    for (name, spec) in parts {
        let process = spec["process"].as_str().unwrap_or_default();
        let needed = match required_meshes(name, process, spec, build) {
            Ok(paths) => paths,
            Err(error) => return usage(format!("part {name}: {error}"), lines),
        };
        if let Some(paths) = rendered
            && let Some(missing) = needed.iter().find(|required| !paths.contains(required))
        {
            lines.push(format!(
                "INCONCLUSIVE {name} ({process}): no mesh for {} was rendered by this run",
                missing.display()
            ));
            unverified += 1;
            continue;
        }
        let result = match process {
            "cnc" => cnc::check(name, spec, build),
            "sheet" => {
                sheet::check(name, spec, build).map(|(info, failures)| (info, failures, true))
            }
            "weld" => weld::check(name, spec, build).map(|(info, failures)| (info, failures, true)),
            _ => unreachable!("required_meshes validates the process"),
        };
        let (info, problems, verified) = match result {
            Ok(result) => result,
            Err(error) => return usage(format!("part {name}: {error}"), lines),
        };
        let status = if !problems.is_empty() {
            failures += 1;
            "FAIL"
        } else if verified {
            "OK  "
        } else {
            unverified += 1;
            "INCONCLUSIVE"
        };
        lines.push(format!("{status} {name} ({process}): {}", info.join("; ")));
        lines.extend(problems.into_iter().map(|text| format!("       {text}")));
    }
    let verdict = if failures > 0 {
        Verdict::Fail
    } else if unverified > 0 {
        Verdict::Degraded("unverified manufacturing checks".into())
    } else {
        Verdict::Pass
    };
    let mut summary = format!("DFM: {} part(s), {failures} failure(s)", parts.len());
    if unverified > 0 {
        summary.push_str(&format!(", {unverified} inconclusive"));
    }
    lines.push(summary);
    Outcome::new(verdict, lines)
}
