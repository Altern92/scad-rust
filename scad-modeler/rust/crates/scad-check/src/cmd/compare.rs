use crate::output::CliOutput;
use clap::Args;
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf};

#[derive(Debug, Args)]
#[command(
    after_help = "Also accepts --result-json <PATH> to write the comparison result envelope."
)]
pub(crate) struct Compare {
    #[arg(long)]
    result: PathBuf,
    #[arg(long)]
    reference: PathBuf,
    #[arg(long)]
    spec: PathBuf,
    /// Unit system of a CalculiX .dat reference (the file states none). Only `N-mm-s` (MPa, mm, N, Hz).
    #[arg(long)]
    ccx_units: Option<String>,
}

impl Compare {
    pub(crate) fn run(self) -> CliOutput {
        let run = || -> Result<CliOutput, String> {
            let result_text = fs::read_to_string(&self.result)
                .map_err(|e| format!("{}: {e}", self.result.display()))?;
            let result: serde_json::Value = serde_json::from_str(&result_text)
                .map_err(|e| format!("invalid result JSON: {e}"))?;
            let spec_text = fs::read_to_string(&self.spec)
                .map_err(|e| format!("{}: {e}", self.spec.display()))?;
            let entries = scad_checks::compare::parse_spec(&spec_text)?;
            let ref_bytes = fs::read(&self.reference)
                .map_err(|e| format!("{}: {e}", self.reference.display()))?;
            let hash = format!("{:x}", Sha256::digest(&ref_bytes));
            let ref_text =
                String::from_utf8(ref_bytes).map_err(|e| format!("reference is not UTF-8: {e}"))?;
            let refs = if self
                .reference
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| x.eq_ignore_ascii_case("dat"))
            {
                if self.ccx_units.as_deref() != Some("N-mm-s") {
                    return Err(
                        "a CalculiX .dat states no units: pass --ccx-units N-mm-s (the only supported system)"
                            .into(),
                    );
                }
                scad_checks::compare::parse_calculix_dat(&ref_text)?
            } else {
                scad_checks::compare::parse_csv(&ref_text)?
            };
            // A reduction tag identifies the quantity being compared. Treat a disagreement as
            // invalid input (exit 4), rather than producing a misleading INCONCLUSIVE result.
            for entry in &entries {
                if let Some(expected) = entry.reduction.as_deref() {
                    if let Some(reference) = refs.get(&entry.reference_key)
                        && reference
                            .reduction
                            .as_deref()
                            .is_some_and(|got| got != expected)
                    {
                        return Err(format!(
                            "reduction mismatch for {}: reference is {}, spec requires {expected}",
                            entry.reference_key,
                            reference.reduction.as_deref().unwrap_or("unspecified")
                        ));
                    }
                    if let Some(source) = result
                        .get("records")
                        .and_then(serde_json::Value::as_array)
                        .and_then(|records| {
                            records
                                .iter()
                                .find(|r| r["id"].as_str() == Some(&entry.record_id))
                        })
                        && source["resolve"]["reduction"]
                            .as_str()
                            .is_some_and(|got| got != expected)
                    {
                        return Err(format!(
                            "reduction mismatch for {}: result is {}, spec requires {expected}",
                            entry.record_id,
                            source["resolve"]["reduction"]
                                .as_str()
                                .unwrap_or("unspecified")
                        ));
                    }
                }
            }
            let out = scad_checks::compare::compare(
                &result,
                &entries,
                &refs,
                &self.reference.display().to_string(),
                Some(hash),
            )?;
            let text = out
                .records
                .iter()
                .map(|r| {
                    format!(
                        "{} {}",
                        r["id"].as_str().unwrap_or("compare"),
                        r["verdict"].as_str().unwrap_or("INCONCLUSIVE")
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            Ok(CliOutput {
                stdout: text,
                exit_code: out.exit_code,
                verdict: (&out.verdict).into(),
                records: out.records,
                ..Default::default()
            })
        };
        run().unwrap_or_else(|e| CliOutput {
            stderr: format!("ERROR: {e}\n"),
            exit_code: 4,
            verdict: (&scad_core::Verdict::Usage(e.to_string())).into(),
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Compare;

    #[test]
    fn compare_usage_error_has_usage_verdict() {
        let output = Compare {
            result: "missing-result.json".into(),
            reference: "missing.csv".into(),
            spec: "missing-spec.json".into(),
            ccx_units: None,
        }
        .run();
        assert_eq!(output.exit_code, 4);
        assert_eq!(output.verdict.name(), Some("USAGE"));
    }
}
