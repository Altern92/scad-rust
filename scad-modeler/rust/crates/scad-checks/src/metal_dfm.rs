//! Manufacturing checks for the process declared for each part.

mod cnc;
mod cnc_sections;
mod sheet;
mod weld;

use scad_core::{Checked, ExitMap, Outcome, Verdict};
use serde_json::Value;
use std::path::{Path, PathBuf};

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
    let read = scad_mesh::open_regular(dfm).and_then(|mut file| {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut bytes).map(|_| bytes)
    });
    let data = match read {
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
        Checked::new(parts.len()).map_or(Verdict::Done, Verdict::Passed)
    };
    let mut summary = format!("DFM: {} part(s), {failures} failure(s)", parts.len());
    if unverified > 0 {
        summary.push_str(&format!(", {unverified} inconclusive"));
    }
    lines.push(summary);
    Outcome::new(verdict, lines)
}

#[cfg(test)]
mod verdict_count_tests {
    use super::*;

    #[test]
    fn two_sheet_parts_produce_a_counted_pass() {
        let root = std::env::temp_dir().join(format!("dfm-count-{}", scad_core::unique_suffix()));
        assert!(std::fs::create_dir_all(&root).is_ok());
        let dfm = root.join("dfm.json");
        let build = root.join("build");
        let part = serde_json::json!({
            "process":"sheet", "thickness_mm":1.0, "min_bend_radius_mm":1.0,
            "width_mm":20.0, "k_factor":0.3, "flats_mm":[10.0]
        });
        assert!(
            std::fs::write(
                &dfm,
                serde_json::json!({"parts":{"a":part,"b":part}}).to_string()
            )
            .is_ok()
        );
        let outcome = run_with_artifacts(&dfm, &build, None);
        assert_eq!(
            outcome.verdict,
            Checked::new(2).map_or(Verdict::Done, Verdict::Passed)
        );
        let _ = std::fs::remove_dir_all(root);
    }
}

#[cfg(all(test, unix))]
mod fifo_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "scad-dfm-{tag}-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        assert!(std::fs::create_dir_all(&dir).is_ok());
        dir
    }

    // F-06: a `dfm.json` that is a FIFO must be a usage error, not a blocked read.
    #[test]
    fn a_fifo_dfm_json_is_a_usage_error_and_does_not_block() {
        let dir = scratch("fifo");
        let fifo = dir.join("dfm.json");
        let made = std::process::Command::new("mkfifo").arg(&fifo).status();
        assert!(made.is_ok_and(|s| s.success()));
        let (tx, rx) = mpsc::channel();
        let build = dir.clone();
        std::thread::spawn(move || {
            let outcome = run_with_artifacts(&fifo, &build, None);
            let _ = tx.send(matches!(outcome.verdict, Verdict::Usage(_)));
        });
        let got = rx.recv_timeout(Duration::from_secs(8));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(got, Ok(true), "a FIFO dfm.json must give a usage verdict");
    }

    // Negative control: a missing dfm.json keeps its "nothing declared" result.
    #[test]
    fn a_missing_dfm_json_is_still_not_a_usage_error() {
        let dir = scratch("missing");
        let outcome = run_with_artifacts(&dir.join("dfm.json"), &dir, None);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!matches!(outcome.verdict, Verdict::Usage(_)));
    }
}
