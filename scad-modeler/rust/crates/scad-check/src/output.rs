//! What a command returns ([`CliOutput`]), how it is printed, and the `--result-json` envelope.

use scad_core::{ExitMap, Outcome, Verdict};
use std::path::PathBuf;

pub(crate) const RESULT_SCHEMA_VERSION: &str = "1.3";

#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) struct CliOutput {
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) exit_code: i32,
    /// Verdict name and Validation Records for `--result-json`; only `from_outcome` sets them.
    pub(crate) verdict: Option<&'static str>,
    pub(crate) records: Vec<serde_json::Value>,
    /// Requirement coverage rows (coverage, test, release-gate) for `--result-json`.
    pub(crate) requirements: Option<serde_json::Value>,
    /// Command measurements for the envelope's optional `data` (e.g. stl-extent extents).
    pub(crate) data: Option<serde_json::Value>,
    /// Validate wall-clock timings, excluded from receipts and signatures.
    pub(crate) timings: Option<serde_json::Value>,
    /// Optional per-check input hashes.
    pub(crate) inputs: Option<serde_json::Value>,
    pub(crate) scad_check_version: Option<String>,
    pub(crate) openscad_version: Option<String>,
}

impl CliOutput {
    pub(crate) fn from_outcome(outcome: Outcome, exit_map: ExitMap) -> Self {
        let stdout = lines_to_text(outcome.lines);
        let stderr = lines_to_text(outcome.stderr_lines);
        let exit_code = exit_map.code_for(&outcome.verdict);
        let verdict = Some(match outcome.verdict {
            Verdict::Pass => "PASS",
            Verdict::Fail => "FAIL",
            Verdict::Degraded(_) => "DEGRADED",
            Verdict::Inconclusive(_) => "INCONCLUSIVE",
            Verdict::NotApplicable(_) => "NOT_APPLICABLE",
            Verdict::Usage(_) => "USAGE",
        });
        let records = outcome
            .json
            .as_ref()
            .and_then(|json| json.get("records"))
            .and_then(serde_json::Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|mut record| {
                // checker_version is the binary's version, not the library crate's.
                if let Some(object) = record.as_object_mut() {
                    object.insert(
                        "checker_version".into(),
                        scad_checks::checker_version().into(),
                    );
                }
                record
            })
            .collect();
        let requirements = outcome
            .json
            .as_ref()
            .and_then(|json| json.get("requirements"))
            .cloned();
        let data = outcome
            .json
            .as_ref()
            .and_then(|json| json.get("data"))
            .cloned();
        let timings = outcome
            .json
            .as_ref()
            .and_then(|json| json.get("timings"))
            .cloned();
        let inputs = outcome
            .json
            .as_ref()
            .and_then(|json| json.get("inputs"))
            .cloned();
        let scad_check_version = outcome
            .json
            .as_ref()
            .and_then(|json| json.get("scad_check_version"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let openscad_version = outcome
            .json
            .as_ref()
            .and_then(|json| json.get("openscad_version"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        Self {
            stdout,
            stderr,
            exit_code,
            verdict,
            records,
            requirements,
            data,
            timings,
            inputs,
            scad_check_version,
            openscad_version,
        }
    }

    /// The `--result-json` envelope (scad-modeler/schema/result.schema.json); never on stdout.
    fn write_result(&self, path: &std::path::Path, command: &str) -> std::io::Result<()> {
        let mut doc = serde_json::json!({
            "schema_version": RESULT_SCHEMA_VERSION, "command": command,
            "exit_code": self.exit_code, "verdict": self.verdict, "records": self.records,
        });
        if let Some(rows) = &self.requirements {
            doc["requirements"] = rows.clone();
        }
        if let Some(inputs) = &self.inputs {
            doc["inputs"] = inputs.clone();
        }
        if let Some(version) = &self.scad_check_version {
            doc["scad_check_version"] = version.as_str().into();
        }
        if let Some(version) = &self.openscad_version {
            doc["openscad_version"] = version.as_str().into();
        }
        if let (Some(data), Some(object)) = (&self.data, doc.as_object_mut()) {
            object.insert("data".into(), data.clone());
        }
        if let (Some(timings), Some(object)) = (&self.timings, doc.as_object_mut()) {
            object.insert("timings".into(), timings.clone());
        }
        std::fs::write(path, format!("{doc:#}\n"))
    }
}

fn lines_to_text(lines: Vec<String>) -> String {
    if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    }
}

pub(crate) fn emit(output: CliOutput) -> i32 {
    print!("{}", output.stdout);
    eprint!("{}", output.stderr);
    output.exit_code
}

/// Print the output and write the `--result-json` envelope; an unwritable path is exit 4.
pub(crate) fn emit_with_result(output: CliOutput, result_json: Option<PathBuf>, name: &str) -> i32 {
    let written = result_json
        .as_ref()
        .map(|path| (path, output.write_result(path, name)));
    let code = emit(output);
    match written {
        Some((path, Err(error))) => {
            eprintln!("ERROR: --result-json {}: {error}", path.display());
            4
        }
        _ => code,
    }
}
