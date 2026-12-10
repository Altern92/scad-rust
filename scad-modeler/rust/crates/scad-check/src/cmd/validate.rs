//! Project validation and GenKit: validate, validate-schema, emit-part, env-gate.

use crate::output::CliOutput;
use scad_checks::{env_gate, genkit, validate};
use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub(crate) struct Validate {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long, conflicts_with = "part")]
    all: bool,
    part: Option<PathBuf>,
    #[arg(long, requires = "plan")]
    since: Option<PathBuf>,
    #[arg(long)]
    plan: bool,
    /// OpenSCAD parameter override, repeatable (NAME=number|boolean|quoted string).
    #[arg(long = "define", value_name = "NAME=VALUE")]
    defines: Vec<String>,
}

impl Validate {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            project_dir,
            part,
            since,
            plan,
            defines,
            ..
        } = self;
        for define in &defines {
            if let Err(error) = validate_define(define) {
                return CliOutput {
                    stderr: format!("ERROR: {error}\n"),
                    exit_code: 5,
                    ..CliOutput::default()
                };
            }
        }
        let mut outcome = match validate::run_with_defines(&project_dir, part.as_deref(), &defines)
        {
            Ok(outcome) => outcome,
            Err(error) => {
                return CliOutput {
                    stderr: format!("ERROR: {error}\n"),
                    exit_code: 4,
                    ..CliOutput::default()
                };
            }
        };
        if plan {
            let current = outcome.json.as_ref().and_then(|v| v.get("inputs"));
            let prior: Option<serde_json::Value> = since
                .as_ref()
                .and_then(|p| std::fs::read(p).ok())
                .and_then(|b| serde_json::from_slice(&b).ok());
            let current_openscad = outcome
                .json
                .as_ref()
                .and_then(|v| v.get("openscad_version"))
                .and_then(serde_json::Value::as_str);
            let safe = prior.as_ref().is_some_and(|p| {
                p.get("scad_check_version")
                    .and_then(serde_json::Value::as_str)
                    == Some(scad_checks::checker_version())
                    && versions_match(
                        p.get("openscad_version")
                            .and_then(serde_json::Value::as_str),
                        current_openscad,
                    )
                    && p.get("inputs")
                        .and_then(serde_json::Value::as_object)
                        .is_some()
                    && current.and_then(serde_json::Value::as_object).is_some()
            });
            let now = current.and_then(serde_json::Value::as_object);
            let old = prior
                .as_ref()
                .and_then(|p| p.get("inputs"))
                .and_then(serde_json::Value::as_object);
            outcome
                .lines
                .push("RERUN PLAN (full validation still runs):".into());
            if let Some(now) = now {
                for (check, hashes) in now {
                    let unchanged = safe && check_inputs_unchanged(old, check, hashes);
                    outcome.lines.push(format!(
                        "  {} {check}",
                        if unchanged { "REUSE" } else { "RERUN" }
                    ));
                }
                if safe && let Some(old) = old {
                    for check in old.keys().filter(|check| !now.contains_key(*check)) {
                        outcome.lines.push(format!("  RERUN {check} (removed)"));
                    }
                }
            } else {
                // Without a complete current input map, the result cannot support reuse.
                // Fall back to the checks announced by this full validation run.
                let reruns = unavailable_input_reruns(&outcome.lines);
                outcome.lines.extend(reruns);
            }
        }
        CliOutput::from_outcome(outcome, validate::EXIT_MAP)
    }
}

pub(crate) fn validate_define(input: &str) -> Result<(), String> {
    let (name, value) = input.split_once('=').ok_or("expected NAME=VALUE")?;
    let mut chars = name.chars();
    let first = chars.next().ok_or("NAME must be an OpenSCAD identifier")?;
    if !(first.is_ascii_alphabetic() || first == '_')
        || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err("NAME must be an OpenSCAD identifier".into());
    }
    let value = value.trim();
    let valid_number = value.parse::<f64>().is_ok_and(f64::is_finite);
    let valid_string = value.starts_with('"') && serde_json::from_str::<String>(value).is_ok();
    if !(valid_number || matches!(value, "true" | "false") || valid_string) {
        return Err("VALUE must be a number, true, false, or a quoted string".into());
    }
    Ok(())
}

#[cfg(test)]
mod define_tests {
    use super::validate_define;
    #[test]
    fn accepts_openscad_literals_and_rejects_expressions() {
        for value in ["wall=1.5", "enabled=true", "label=\"part A\""] {
            assert!(validate_define(value).is_ok(), "{value}");
        }
        for value in ["bad-name=1", "x=1+2", "x=undef", "x=\"unterminated"] {
            assert!(validate_define(value).is_err(), "{value}");
        }
    }
}

fn check_inputs_unchanged(
    prior: Option<&serde_json::Map<String, serde_json::Value>>,
    check: &str,
    current: &serde_json::Value,
) -> bool {
    prior.and_then(|map| map.get(check)) == Some(current)
}

fn versions_match(prior: Option<&str>, current: Option<&str>) -> bool {
    prior.is_some() && prior == current
}

fn unavailable_input_reruns(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter_map(|line| line.strip_prefix("CHECK_RESULT "))
        .filter_map(|check| check.split_once('=').map(|(check, _)| check))
        .map(|check| format!("  RERUN {check} (input map unavailable)"))
        .collect()
}

#[cfg(test)]
mod incremental_plan_tests {
    use super::{check_inputs_unchanged, unavailable_input_reruns, versions_match};
    use serde_json::{Map, json};

    #[test]
    fn unchanged_check_inputs_are_reusable_but_dropping_an_input_forces_rerun() {
        let current = json!({"parts/pinion.scad":"abc", "joints.json":"def"});
        let mut prior = Map::new();
        prior.insert("dimensions".into(), current.clone());
        assert!(check_inputs_unchanged(Some(&prior), "dimensions", &current));

        // Simulates the negative soundness case: if an input disappears from the saved map,
        // even unchanged remaining values must make the check enter the rerun set.
        prior.insert("dimensions".into(), json!({"parts/pinion.scad":"abc"}));
        assert!(!check_inputs_unchanged(
            Some(&prior),
            "dimensions",
            &current
        ));
    }

    #[test]
    fn missing_current_input_map_reruns_every_announced_check() {
        let lines = vec![
            "CHECK_RESULT dimensions=PASS".into(),
            "CHECK_RESULT collisions=FAIL".into(),
            "COVERAGE: 1 passed".into(),
        ];
        assert_eq!(
            unavailable_input_reruns(&lines),
            [
                "  RERUN dimensions (input map unavailable)",
                "  RERUN collisions (input map unavailable)"
            ]
        );
    }

    #[test]
    fn missing_or_different_openscad_version_prevents_reuse() {
        assert!(versions_match(
            Some("OpenSCAD 2026.01"),
            Some("OpenSCAD 2026.01")
        ));
        assert!(!versions_match(None, None));
        assert!(!versions_match(
            Some("OpenSCAD 2026.01"),
            Some("OpenSCAD 2026.02")
        ));
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct ValidateSchema {
    requirements: PathBuf,
}

impl ValidateSchema {
    pub(crate) fn run(self) -> CliOutput {
        let Self { requirements } = self;
        CliOutput::from_outcome(genkit::run(&requirements, None, None), genkit::EXIT_MAP)
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct EmitPart {
    requirements: PathBuf,
    #[arg(short, long, required_unless_present = "check")]
    output: Option<PathBuf>,
    #[arg(long)]
    check: bool,
    #[arg(long)]
    kit_root: Option<PathBuf>,
}

impl EmitPart {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            requirements,
            output,
            check,
            kit_root,
        } = self;
        CliOutput::from_outcome(
            genkit::run(
                &requirements,
                if check { None } else { output.as_deref() },
                kit_root.as_deref(),
            ),
            genkit::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct EnvGate {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long)]
    openscad: Option<OsString>,
    #[arg(long, conflicts_with = "libs_json")]
    write_lock: bool,
    #[arg(long)]
    libs_json: bool,
}

impl EnvGate {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            project_dir,
            openscad,
            write_lock,
            libs_json,
        } = self;
        let mode = if libs_json {
            env_gate::Mode::LibrariesJson
        } else if write_lock {
            env_gate::Mode::WriteLock
        } else {
            env_gate::Mode::Check
        };
        CliOutput::from_outcome(
            env_gate::run(&project_dir, openscad, mode),
            env_gate::EXIT_MAP,
        )
    }
}
