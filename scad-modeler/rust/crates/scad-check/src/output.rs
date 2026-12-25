//! What a command returns ([`CliOutput`]), how it is printed, and the `--result-json` envelope.

use scad_core::{ExitMap, Outcome, Verdict};
use std::path::PathBuf;

pub(crate) const RESULT_SCHEMA_VERSION: &str = "1.3";

/// Envelope verdict name. The inner field is private: outside this module it can only come from a `Verdict`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct VerdictName {
    name: Option<&'static str>,
    #[cfg(test)]
    checked: Option<usize>,
}

impl From<&Verdict> for VerdictName {
    fn from(verdict: &Verdict) -> Self {
        Self {
            name: Some(match verdict {
                Verdict::Pass | Verdict::Passed(_) | Verdict::Done => "PASS",
                Verdict::Fail => "FAIL",
                Verdict::Degraded(_) => "DEGRADED",
                Verdict::Inconclusive(_) => "INCONCLUSIVE",
                Verdict::NotApplicable(_) => "NOT_APPLICABLE",
                Verdict::Usage(_) => "USAGE",
            }),
            #[cfg(test)]
            checked: match verdict {
                Verdict::Passed(checked) => Some(checked.get()),
                _ => None,
            },
        }
    }
}

impl VerdictName {
    pub(crate) fn name(self) -> Option<&'static str> {
        self.name
    }

    #[cfg(test)]
    pub(crate) fn checked(self) -> Option<usize> {
        self.checked
    }
}

#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) struct CliOutput {
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) exit_code: i32,
    /// Verdict name and Validation Records for `--result-json`; `from_outcome` sets them, and hand-built
    /// outputs of judging commands set `verdict` so the exit log (AC-R27.1) can check their exit.
    pub(crate) verdict: VerdictName,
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
            verdict: (&outcome.verdict).into(),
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
            "exit_code": self.exit_code, "verdict": self.verdict.name(), "records": self.records,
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
    use std::io::Write;
    // A reader that closed the pipe early (`| head`) must not turn the verdict into a crash.
    let _ = std::io::stdout().write_all(output.stdout.as_bytes());
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().write_all(output.stderr.as_bytes());
    output.exit_code
}

/// Print the output and write the `--result-json` envelope; an unwritable path is exit 4.
pub(crate) fn emit_with_result(output: CliOutput, result_json: Option<PathBuf>, name: &str) -> i32 {
    let written = result_json
        .as_ref()
        .map(|path| (path, output.write_result(path, name)));
    let verdict = output.verdict.name();
    let code = emit(output);
    match written {
        Some((path, Err(error))) => {
            eprintln!("ERROR: --result-json {}: {error}", path.display());
            // A usage error now, not the verdict's exit.
            log_exit(name, None, 4);
            4
        }
        _ => {
            log_exit(name, verdict, code);
            code
        }
    }
}

/// One `command<TAB>verdict<TAB>exit` line for the exit-map evidence run (AC-R27.1).
pub(crate) fn exit_log_line(name: &str, verdict: Option<&str>, code: i32) -> String {
    format!("{name}\t{}\t{code}\n", verdict.unwrap_or("-"))
}

/// Appends to `$SCAD_CHECK_EXIT_LOG` when it is set; a short O_APPEND write is atomic across processes.
pub(crate) fn log_exit(name: &str, verdict: Option<&str>, code: i32) {
    use std::io::Write;
    let Some(path) = std::env::var_os("SCAD_CHECK_EXIT_LOG") else {
        return;
    };
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = file.write_all(exit_log_line(name, verdict, code).as_bytes());
    }
}

#[cfg(test)]
mod exit_log_tests {
    use scad_core::{Checked, ExitMap, Outcome, Verdict};

    #[test]
    fn passed_and_done_use_pass_exit_and_envelope_verdict() {
        let map = ExitMap {
            pass: 0,
            fail: 3,
            degraded: None,
            usage: 4,
            extra: &[],
        };
        for verdict in [Verdict::Passed(Checked::new(4).unwrap()), Verdict::Done] {
            let output = super::CliOutput::from_outcome(Outcome::new(verdict, Vec::new()), map);
            assert_eq!(output.exit_code, 0);
            assert_eq!(output.verdict.name(), Some("PASS"));
        }
    }

    #[test]
    fn exit_log_line_names_command_verdict_and_code() {
        assert_eq!(
            super::exit_log_line("check-fits", Some("FAIL"), 3),
            "check-fits\tFAIL\t3\n"
        );
        assert_eq!(super::exit_log_line("doctor", None, 0), "doctor\t-\t0\n");
    }

    #[test]
    fn every_verdict_has_its_envelope_name_and_default_is_unset() {
        let checked = Checked::new(1).unwrap();
        let cases = [
            (Verdict::Pass, Some("PASS")),
            (Verdict::Passed(checked), Some("PASS")),
            (Verdict::Done, Some("PASS")),
            (Verdict::Fail, Some("FAIL")),
            (Verdict::Degraded(String::new()), Some("DEGRADED")),
            (Verdict::Inconclusive(String::new()), Some("INCONCLUSIVE")),
            (
                Verdict::NotApplicable(String::new()),
                Some("NOT_APPLICABLE"),
            ),
            (Verdict::Usage(String::new()), Some("USAGE")),
        ];
        for (verdict, expected) in cases {
            assert_eq!(super::VerdictName::from(&verdict).name(), expected);
        }
        let one = super::VerdictName::from(&Verdict::Passed(Checked::new(1).unwrap()));
        let two = super::VerdictName::from(&Verdict::Passed(Checked::new(2).unwrap()));
        assert_ne!(one, two);
        assert_eq!(one.checked(), Some(1));
        assert_eq!(two.checked(), Some(2));
        assert_eq!(super::CliOutput::default().verdict.name(), None);
    }
}
